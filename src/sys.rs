//! Windows-specific helpers: network interface discovery, wake timers, sleep/shutdown.

use chrono::{DateTime, Local, Utc};
use std::ffi::c_void;
use std::net::Ipv4Addr;
use std::sync::atomic::{AtomicIsize, Ordering};
use std::sync::Arc;

use windows_sys::Win32::Foundation::{CloseHandle, GetLastError, FILETIME, HANDLE};
use windows_sys::Win32::NetworkManagement::IpHelper::{
    GetAdaptersAddresses, GAA_FLAG_INCLUDE_GATEWAYS, IP_ADAPTER_ADDRESSES_LH,
};
use windows_sys::Win32::Networking::WinSock::{AF_INET, AF_UNSPEC, SOCKADDR_IN};
use windows_sys::Win32::Security::{
    AdjustTokenPrivileges, GetTokenInformation, LookupPrivilegeValueW, SE_PRIVILEGE_ENABLED,
    TOKEN_ADJUST_PRIVILEGES, TOKEN_ELEVATION, TOKEN_PRIVILEGES, TOKEN_QUERY,
};
use windows_sys::Win32::System::Power::SetSuspendState;
use windows_sys::Win32::System::Shutdown::ExitWindowsEx;
use windows_sys::Win32::System::Threading::{
    CreateWaitableTimerExW, GetCurrentProcess, OpenProcessToken, SetWaitableTimer,
    WaitForSingleObject, CREATE_WAITABLE_TIMER_MANUAL_RESET,
};

use crate::model::PowerAction;

#[derive(Clone, Debug)]
pub struct NetInterface {
    pub name: String,
    pub description: String,
    pub ip: Ipv4Addr,
    pub kind: &'static str,
}

fn kind_name(if_type: u32) -> &'static str {
    match if_type {
        6 => "Ethernet",
        71 => "Wi-Fi",
        23 => "PPP",
        131 => "VPN / Tunnel",
        243 | 244 => "Cellular",
        24 => "Loopback",
        _ => "Network",
    }
}

fn read_wide(p: *const u16) -> String {
    if p.is_null() {
        return String::new();
    }
    unsafe {
        let mut len = 0usize;
        while *p.add(len) != 0 {
            len += 1;
            if len > 1024 {
                break;
            }
        }
        String::from_utf16_lossy(std::slice::from_raw_parts(p, len))
    }
}

/// Enumerates active IPv4 network interfaces that have a default gateway (Wi-Fi, Ethernet,
/// USB tethering, VPN tunnels, ...). Interfaces without a gateway are skipped so virtual
/// switches do not slow down downloads, unless no gateway interface exists at all.
pub fn list_interfaces() -> Vec<NetInterface> {
    let mut all: Vec<(NetInterface, bool)> = Vec::new();
    let flags = GAA_FLAG_INCLUDE_GATEWAYS;
    let mut size: u32 = 16 * 1024;
    let mut buf: Vec<u8> = Vec::new();
    let mut ok = false;
    for _ in 0..4 {
        buf = vec![0u8; size as usize];
        let ret = unsafe {
            GetAdaptersAddresses(
                AF_UNSPEC as u32,
                flags,
                std::ptr::null_mut(),
                buf.as_mut_ptr() as *mut IP_ADAPTER_ADDRESSES_LH,
                &mut size,
            )
        };
        if ret == 0 {
            ok = true;
            break;
        }
        if ret == 111 {
            // ERROR_BUFFER_OVERFLOW: `size` now holds the required size.
            continue;
        }
        break;
    }
    if !ok {
        return Vec::new();
    }
    unsafe {
        let mut p = buf.as_ptr() as *mut IP_ADAPTER_ADDRESSES_LH;
        while !p.is_null() {
            let a = &*p;
            let up = a.OperStatus as i32 == 1; // IfOperStatusUp
            let if_type = a.IfType;
            if up && if_type != 24 {
                let mut u = a.FirstUnicastAddress;
                let mut ip: Option<Ipv4Addr> = None;
                while !u.is_null() {
                    let ua = &*u;
                    let sa = ua.Address.lpSockaddr;
                    if !sa.is_null() && (*sa).sa_family == AF_INET {
                        let sin = &*(sa as *const SOCKADDR_IN);
                        let raw = sin.sin_addr.S_un.S_addr;
                        let addr = Ipv4Addr::from(raw.to_ne_bytes());
                        let oct = addr.octets();
                        let loopback = oct[0] == 127;
                        let link_local = oct[0] == 169 && oct[1] == 254;
                        if !loopback && !link_local {
                            ip = Some(addr);
                            break;
                        }
                    }
                    u = ua.Next;
                }
                if let Some(ip) = ip {
                    let name = read_wide(a.FriendlyName as *const u16);
                    let description = read_wide(a.Description as *const u16);
                    let has_gateway = !a.FirstGatewayAddress.is_null();
                    let iface = NetInterface {
                        name: if name.is_empty() { ip.to_string() } else { name },
                        description,
                        ip,
                        kind: kind_name(if_type),
                    };
                    if !all.iter().any(|(x, _)| x.name == iface.name) {
                        all.push((iface, has_gateway));
                    }
                }
            }
            p = a.Next;
        }
    }
    let mut with_gw: Vec<NetInterface> = all.iter().filter(|(_, gw)| *gw).map(|(i, _)| i.clone()).collect();
    if with_gw.is_empty() {
        with_gw = all.into_iter().map(|(i, _)| i).collect();
    }
    // Stable order: Wi-Fi, Ethernet, others.
    with_gw.sort_by_key(|i| match i.kind {
        "Wi-Fi" => 0,
        "Ethernet" => 1,
        _ => 2,
    });
    with_gw
}

fn enable_privilege(name: &str) -> Result<(), String> {
    unsafe {
        let mut token: HANDLE = std::ptr::null_mut();
        if OpenProcessToken(
            GetCurrentProcess(),
            TOKEN_ADJUST_PRIVILEGES | TOKEN_QUERY,
            &mut token,
        ) == 0
        {
            return Err("OpenProcessToken failed".into());
        }
        let wide: Vec<u16> = name.encode_utf16().chain(std::iter::once(0)).collect();
        let mut luid = windows_sys::Win32::Foundation::LUID {
            LowPart: 0,
            HighPart: 0,
        };
        let lookup_ok = LookupPrivilegeValueW(std::ptr::null(), wide.as_ptr(), &mut luid) != 0;
        let mut tp: TOKEN_PRIVILEGES = std::mem::zeroed();
        tp.PrivilegeCount = 1;
        tp.Privileges[0].Luid = luid;
        tp.Privileges[0].Attributes = SE_PRIVILEGE_ENABLED;
        let adjusted = lookup_ok
            && AdjustTokenPrivileges(token, 0, &tp, 0, std::ptr::null_mut(), std::ptr::null_mut()) != 0
            && GetLastError() == 0;
        CloseHandle(token);
        if adjusted {
            Ok(())
        } else {
            Err(format!("Privilege {} is not available", name))
        }
    }
}

pub fn is_elevated() -> bool {
    unsafe {
        let mut token: HANDLE = std::ptr::null_mut();
        if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) == 0 {
            return false;
        }
        let mut elev: TOKEN_ELEVATION = std::mem::zeroed();
        let mut len: u32 = 0;
        let ok = GetTokenInformation(
            token,
            20, // TokenElevation
            &mut elev as *mut _ as *mut c_void,
            std::mem::size_of::<TOKEN_ELEVATION>() as u32,
            &mut len,
        ) != 0;
        CloseHandle(token);
        ok && elev.TokenIsElevated != 0
    }
}

/// Handle to an armed wake timer. Dropping or cancelling it disarms the timer.
pub struct WakeTimer {
    handle: Arc<AtomicIsize>,
}

fn handle_to_isize(h: HANDLE) -> isize {
    h as isize
}
fn isize_to_handle(v: isize) -> HANDLE {
    v as *mut c_void
}

impl WakeTimer {
    /// Arms a timer that wakes the PC from sleep at `when` and calls `on_fire` on a
    /// dedicated thread. Requires the SE_SHUTDOWN_NAME privilege (admin).
    pub fn arm<F: FnOnce() + Send + 'static>(when: DateTime<Local>, on_fire: F) -> Result<WakeTimer, String> {
        enable_privilege("SeShutdownPrivilege")
            .map_err(|_| "Administrator rights are required to wake the PC from sleep. Use \"Restart as administrator\" and arm the timer again.".to_string())?;
        unsafe {
            let handle = CreateWaitableTimerExW(
                std::ptr::null(),
                std::ptr::null(),
                CREATE_WAITABLE_TIMER_MANUAL_RESET,
                0x1F0003, // TIMER_ALL_ACCESS
            );
            if handle.is_null() {
                return Err(format!("CreateWaitableTimerEx failed (error {})", GetLastError()));
            }
            let utc: DateTime<Utc> = when.with_timezone(&Utc);
            let ticks = (utc.timestamp() + 11_644_473_600) * 10_000_000
                + (utc.timestamp_subsec_nanos() as i64) / 100;
            let ft = FILETIME {
                dwLowDateTime: (ticks & 0xFFFF_FFFF) as u32,
                dwHighDateTime: ((ticks >> 32) & 0xFFFF_FFFF) as u32,
            };
            let ok = SetWaitableTimer(handle, &ft as *const FILETIME as *const i64, 0, None, std::ptr::null_mut(), 1);
            if ok == 0 {
                let err = GetLastError();
                CloseHandle(handle);
                return Err(format!(
                    "SetWaitableTimer failed (error {}). Administrator rights are required to wake the PC from sleep.",
                    err
                ));
            }
            let slot = Arc::new(AtomicIsize::new(handle_to_isize(handle)));
            let slot_thread = slot.clone();
            std::thread::Builder::new()
                .name("takadl-wake".into())
                .spawn(move || {
                    let h = isize_to_handle(slot_thread.load(Ordering::SeqCst));
                    if h.is_null() {
                        return;
                    }
                    // Poll with a timeout: `cancel()` zeroes the slot and closes the handle, so
                    // the waiting thread must not block forever on a stale handle.
                    loop {
                        let r = WaitForSingleObject(h, 500);
                        if slot_thread.load(Ordering::SeqCst) == 0 {
                            return;
                        }
                        if r == 0 {
                            // Only the thread that observes the signal closes the handle and fires.
                            let prev = slot_thread.swap(0, Ordering::SeqCst);
                            if prev != 0 {
                                CloseHandle(isize_to_handle(prev));
                                on_fire();
                            }
                            return;
                        }
                    }
                })
                .map_err(|e| format!("Could not start wake thread: {}", e))?;
            Ok(WakeTimer { handle: slot })
        }
    }

    pub fn cancel(&self) {
        let prev = self.handle.swap(0, Ordering::SeqCst);
        if prev != 0 {
            unsafe {
                use windows_sys::Win32::System::Threading::CancelWaitableTimer;
                let h = isize_to_handle(prev);
                CancelWaitableTimer(h);
                CloseHandle(h);
            }
        }
    }
}

impl Drop for WakeTimer {
    fn drop(&mut self) {
        self.cancel();
    }
}

/// Puts the PC to sleep/hibernate or shuts it down. Blocks briefly while Windows processes it.
pub fn perform_power_action(action: PowerAction) -> Result<(), String> {
    let _ = enable_privilege("SeShutdownPrivilege");
    match action {
        PowerAction::None => Ok(()),
        PowerAction::Sleep => unsafe {
            if SetSuspendState(0, 0, 0) != 0 {
                Ok(())
            } else {
                Err("Windows refused to put the PC to sleep".into())
            }
        },
        PowerAction::Hibernate => unsafe {
            if SetSuspendState(1, 0, 0) != 0 {
                Ok(())
            } else {
                Err("Windows refused to hibernate the PC".into())
            }
        },
        PowerAction::Shutdown => unsafe {
            // EWX_SHUTDOWN | EWX_POWEROFF | EWX_FORCEIFHUNG, planned application shutdown reason
            let flags = 0x1 | 0x8 | 0x10;
            let reason = 0x8004_0000u32;
            if ExitWindowsEx(flags, reason) != 0 {
                Ok(())
            } else {
                Err("Windows refused to shut down".into())
            }
        },
    }
}
