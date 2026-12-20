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

/// Opens the native Windows folder picker and returns the chosen directory.
pub fn pick_folder(initial: &std::path::Path) -> Option<std::path::PathBuf> {
    use windows_sys::Win32::System::Com::{CoInitializeEx, CoTaskMemFree, COINIT_APARTMENTTHREADED};
    use windows_sys::Win32::UI::Shell::{SHBrowseForFolderW, SHGetPathFromIDListW, BROWSEINFOW};
    use windows_sys::Win32::UI::WindowsAndMessaging::SendMessageW;

    const BIF_RETURNONLYFSDIRS: u32 = 0x0001;
    const BIF_EDITBOX: u32 = 0x0010;
    const BIF_NEWDIALOGSTYLE: u32 = 0x0040;
    const BFFM_INITIALIZED: i32 = 1;
    const BFFM_SETSELECTIONW: u32 = 0x0400 + 103;

    unsafe extern "system" fn callback(hwnd: *mut c_void, msg: u32, _lparam: isize, data: isize) -> i32 {
        if msg == BFFM_INITIALIZED as u32 {
            SendMessageW(hwnd, BFFM_SETSELECTIONW, 1, data);
        }
        0
    }

    let to_wide = |s: &std::ffi::OsStr| -> Vec<u16> {
        use std::os::windows::ffi::OsStrExt;
        s.encode_wide().chain(std::iter::once(0)).collect()
    };
    let initial_w = to_wide(initial.as_os_str());
    let title_w = to_wide(std::ffi::OsStr::new("Choose download folder"));

    unsafe {
        let _ = CoInitializeEx(std::ptr::null(), COINIT_APARTMENTTHREADED as u32);
        let mut display = [0u16; 260];
        let bi = BROWSEINFOW {
            hwndOwner: std::ptr::null_mut(),
            pidlRoot: std::ptr::null_mut(),
            pszDisplayName: display.as_mut_ptr(),
            lpszTitle: title_w.as_ptr(),
            ulFlags: BIF_RETURNONLYFSDIRS | BIF_EDITBOX | BIF_NEWDIALOGSTYLE,
            lpfn: Some(callback),
            lParam: initial_w.as_ptr() as isize,
            iImage: 0,
        };
        let pidl = SHBrowseForFolderW(&bi);
        if pidl.is_null() {
            return None;
        }
        let mut buf = [0u16; 32768];
        let ok = SHGetPathFromIDListW(pidl, buf.as_mut_ptr()) != 0;
        CoTaskMemFree(pidl as *const c_void);
        if !ok {
            return None;
        }
        let len = buf.iter().position(|&c| c == 0).unwrap_or(0);
        if len == 0 {
            return None;
        }
        Some(std::path::PathBuf::from(String::from_utf16_lossy(&buf[..len])))
    }
}

/// Opens a file, folder or URL with the Windows shell (default browser for http links).
pub fn open_with_shell(target: &str) -> Result<(), String> {
    use windows_sys::Win32::UI::Shell::ShellExecuteW;
    let to_wide = |s: &str| -> Vec<u16> { s.encode_utf16().chain(std::iter::once(0)).collect() };
    let op = to_wide("open");
    let file = to_wide(target);
    let h = unsafe {
        ShellExecuteW(
            std::ptr::null_mut(),
            op.as_ptr(),
            file.as_ptr(),
            std::ptr::null(),
            std::ptr::null(),
            1,
        )
    };
    if h as isize > 32 {
        Ok(())
    } else {
        Err(format!("Windows could not open {}", target))
    }
}

/// Folder with the bundled Chrome extension, when TaKaDL was installed by the installer.
pub fn extension_dir() -> Option<std::path::PathBuf> {
    let exe = std::env::current_exe().ok()?;
    let dir = exe.parent()?.join("extension");
    if dir.join("manifest.json").exists() {
        Some(dir)
    } else {
        None
    }
}

/// Opens `chrome://extensions` in Google Chrome, falling back to the shell.
pub fn open_chrome_extensions() -> Result<(), String> {
    let mut candidates: Vec<std::path::PathBuf> = Vec::new();
    for key in ["ProgramFiles", "ProgramFiles(x86)", "LOCALAPPDATA"] {
        if let Some(base) = std::env::var_os(key) {
            candidates.push(std::path::PathBuf::from(base).join("Google/Chrome/Application/chrome.exe"));
        }
    }
    for c in candidates {
        if c.exists() {
            if std::process::Command::new(&c).arg("chrome://extensions").spawn().is_ok() {
                return Ok(());
            }
        }
    }
    open_with_shell("chrome://extensions")
}

const NO_WINDOW: u32 = 0x0800_0000;

fn ps_quote(s: &str) -> String {
    format!("'{}'", s.replace('\'', "''"))
}

fn run_hidden(program: &str, args: &[&str]) -> Result<String, String> {
    use std::os::windows::process::CommandExt;
    let out = std::process::Command::new(program)
        .args(args)
        .creation_flags(NO_WINDOW)
        .output()
        .map_err(|e| format!("could not start {}: {}", program, e))?;
    let text = format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    if out.status.success() {
        Ok(text)
    } else {
        let msg = text.trim().to_string();
        Err(if msg.is_empty() { format!("{} exited with {}", program, out.status) } else { msg })
    }
}

fn run_powershell(script: &str) -> Result<(), String> {
    run_hidden(
        "powershell",
        &["-NoProfile", "-NonInteractive", "-WindowStyle", "Hidden", "-ExecutionPolicy", "Bypass", "-Command", script],
    )
    .map(|_| ())
}

const LAUNCHER_TASK: &str = "TaKaDL Elevated";
const AUTOSTART_TASK: &str = "TaKaDL Autostart";

fn task_exists(name: &str) -> bool {
    run_hidden("schtasks", &["/Query", "/TN", name]).is_ok()
}

/// True when the hidden elevated-launcher task already exists for this exact exe path, so no
/// UAC prompt is needed. A moved/renamed exe refreshes the task once.
pub fn launcher_task_exists() -> bool {
    let Ok(exe) = std::env::current_exe() else {
        return false;
    };
    let needle = exe.to_string_lossy().to_lowercase();
    match run_hidden("schtasks", &["/Query", "/TN", LAUNCHER_TASK, "/XML"]) {
        Ok(xml) => xml.to_lowercase().contains(&needle),
        Err(_) => false,
    }
}

/// Runs the elevated launcher task. The task has no trigger and starts TaKaDL with the
/// highest privileges available to the signed-in user, without a UAC prompt.
pub fn run_launcher_task() -> Result<(), String> {
    run_hidden("schtasks", &["/Run", "/TN", LAUNCHER_TASK]).map(|_| ())
}

/// Registers (or refreshes) the elevated launcher task. Needs an elevated process; called
/// from the one-time `--setup` helper after the user approves elevation.
pub fn create_launcher_task() -> Result<(), String> {
    let exe = std::env::current_exe().map_err(|e| format!("could not find TaKaDL.exe: {}", e))?;
    let exe = ps_quote(&exe.to_string_lossy());
    let script = format!(
        "$ErrorActionPreference='Stop'; \
         $user=[Security.Principal.WindowsIdentity]::GetCurrent().Name; \
         $action=New-ScheduledTaskAction -Execute {exe} -Argument '--elevated'; \
         $principal=New-ScheduledTaskPrincipal -UserId $user -LogonType Interactive -RunLevel Highest; \
         $settings=New-ScheduledTaskSettingsSet -AllowStartIfOnBatteries -DontStopIfGoingOnBatteries -StartWhenAvailable -ExecutionTimeLimit ([TimeSpan]::Zero) -MultipleInstances IgnoreNew; \
         Register-ScheduledTask -TaskName '{LAUNCHER_TASK}' -Action $action -Principal $principal -Settings $settings -Force | Out-Null"
    );
    run_powershell(&script)
}

/// Creates or removes the elevated logon task that starts TaKaDL minimized in the taskbar.
pub fn set_autostart_enabled(enabled: bool) -> Result<(), String> {
    if !enabled {
        if !task_exists(AUTOSTART_TASK) {
            return Ok(());
        }
        return run_hidden("schtasks", &["/Delete", "/TN", AUTOSTART_TASK, "/F"]).map(|_| ());
    }
    let exe = std::env::current_exe().map_err(|e| format!("could not find TaKaDL.exe: {}", e))?;
    let exe = ps_quote(&exe.to_string_lossy());
    let script = format!(
        "$ErrorActionPreference='Stop'; \
         $user=[Security.Principal.WindowsIdentity]::GetCurrent().Name; \
         $action=New-ScheduledTaskAction -Execute {exe} -Argument '--startup --elevated'; \
         $trigger=New-ScheduledTaskTrigger -AtLogOn -User $user; \
         $principal=New-ScheduledTaskPrincipal -UserId $user -LogonType Interactive -RunLevel Highest; \
         $settings=New-ScheduledTaskSettingsSet -AllowStartIfOnBatteries -DontStopIfGoingOnBatteries -StartWhenAvailable -ExecutionTimeLimit ([TimeSpan]::Zero) -MultipleInstances IgnoreNew; \
         Register-ScheduledTask -TaskName '{AUTOSTART_TASK}' -Action $action -Trigger $trigger -Principal $principal -Settings $settings -Force | Out-Null"
    );
    run_powershell(&script)
}

/// Minimizes TaKaDL's own window straight to a taskbar button, without activating it.
/// Called once during window creation for `--startup` so the normal window position is kept
/// and clicking the taskbar button restores the window on screen.
pub fn minimize_window_now() {
    let title: Vec<u16> = "TaKaDL\0".encode_utf16().collect();
    let my_pid = std::process::id();
    unsafe {
        let hwnd = windows_sys::Win32::UI::WindowsAndMessaging::FindWindowW(
            std::ptr::null(),
            title.as_ptr(),
        );
        if hwnd.is_null() {
            return;
        }
        let mut pid: u32 = 0;
        windows_sys::Win32::UI::WindowsAndMessaging::GetWindowThreadProcessId(hwnd, &mut pid);
        if pid == my_pid {
            windows_sys::Win32::UI::WindowsAndMessaging::ShowWindow(
                hwnd,
                windows_sys::Win32::UI::WindowsAndMessaging::SW_MINIMIZE,
            );
        }
    }
}
