//! Windows-specific helpers: network interface discovery, wake timers, sleep/shutdown.

use chrono::{DateTime, Local, Utc};
use std::ffi::c_void;
use std::net::Ipv4Addr;
use std::sync::atomic::{AtomicBool, AtomicIsize, Ordering};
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

use crate::engine::Engine;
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

/// Enables "allow wake timers" on the active power plan so a scheduled Time window can wake
/// the PC from sleep. Best effort: failing here never blocks the schedule.
pub fn enable_wake_timers() {
    let _ = run_hidden("powercfg", &["/SETACVALUEINDEX", "SCHEME_CURRENT", "SUB_SLEEP", "RTCWAKE", "1"]);
    let _ = run_hidden("powercfg", &["/SETDCVALUEINDEX", "SCHEME_CURRENT", "SUB_SLEEP", "RTCWAKE", "1"]);
    let _ = run_hidden("powercfg", &["/SETACTIVE", "SCHEME_CURRENT"]);
}

impl WakeTimer {
    /// Arms a timer that wakes the PC from sleep at `when` and calls `on_fire` on a
    /// dedicated thread. Requires the SE_SHUTDOWN_NAME privilege (admin).
    pub fn arm<F: FnOnce() + Send + 'static>(when: DateTime<Local>, on_fire: F) -> Result<WakeTimer, String> {
        enable_privilege("SeShutdownPrivilege")
            .map_err(|_| "Administrator rights are required to wake the PC from sleep. Use \"Restart as administrator\" and arm the timer again.".to_string())?;
        // Make sure the active power plan actually allows timers to wake the PC.
        enable_wake_timers();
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

// Minimal ITaskbarList vtable (shell32). Winit uses the same shell interface internally.
#[repr(C)]
struct ITaskbarListVtbl {
    query_interface:
        unsafe extern "system" fn(*mut std::ffi::c_void, *const windows_sys::core::GUID, *mut *mut std::ffi::c_void) -> i32,
    add_ref: unsafe extern "system" fn(*mut std::ffi::c_void) -> u32,
    release: unsafe extern "system" fn(*mut std::ffi::c_void) -> u32,
    hr_init: unsafe extern "system" fn(*mut std::ffi::c_void) -> i32,
    add_tab: unsafe extern "system" fn(*mut std::ffi::c_void, windows_sys::Win32::Foundation::HWND) -> i32,
    delete_tab: unsafe extern "system" fn(*mut std::ffi::c_void, windows_sys::Win32::Foundation::HWND) -> i32,
    activate_tab: unsafe extern "system" fn(*mut std::ffi::c_void, windows_sys::Win32::Foundation::HWND) -> i32,
    set_active_alt: unsafe extern "system" fn(*mut std::ffi::c_void, windows_sys::Win32::Foundation::HWND) -> i32,
}

#[repr(C)]
struct ITaskbarList {
    vtbl: *const ITaskbarListVtbl,
}

/// Adds or removes the window's taskbar button through the shell's ITaskbarList. Unlike
/// WS_EX_TOOLWINDOW this leaves the normal title bar alone (minimize, maximize and a full-size
/// close button all keep working). Safe to call repeatedly.
fn set_taskbar_button(hwnd: windows_sys::Win32::Foundation::HWND, show: bool) {
    use windows_sys::core::GUID;
    use windows_sys::Win32::System::Com::{
        CoCreateInstance, CoInitializeEx, CoUninitialize, CLSCTX_ALL, COINIT_APARTMENTTHREADED,
    };
    unsafe {
        let init = CoInitializeEx(std::ptr::null(), COINIT_APARTMENTTHREADED as u32);
        let clsid = GUID::from_u128(0x56fdf344_fd6d_11d0_958a_006097c9a090);
        let iid = GUID::from_u128(0x56fdf342_fd6d_11d0_958a_006097c9a090);
        let mut obj: *mut std::ffi::c_void = std::ptr::null_mut();
        let hr = CoCreateInstance(&clsid, std::ptr::null_mut(), CLSCTX_ALL, &iid, &mut obj);
        if hr >= 0 && !obj.is_null() {
            let list = obj as *mut ITaskbarList;
            let vtbl = (*list).vtbl;
            if ((*vtbl).hr_init)(obj) >= 0 {
                if show {
                    ((*vtbl).add_tab)(obj, hwnd);
                } else {
                    ((*vtbl).delete_tab)(obj, hwnd);
                }
            }
            ((*vtbl).release)(obj);
        }
        if init >= 0 {
            CoUninitialize();
        }
    }
}

/// Starts tray mode for `--startup`: the first UI frame asks winit/egui to minimize the window
/// (never the other way around), and the taskbar watcher keeps its button out of the taskbar so
/// only the tray icon is left. The window is never hidden, because a hidden window stops
/// repainting and leaves the event loop spinning.
pub fn start_hidden_in_tray() {
    STARTUP_MINIMIZE.store(true, Ordering::SeqCst);
    ensure_tray_watcher();
}

/// True exactly once when the UI should start minimized in the tray (autostart at sign-in).
pub fn take_startup_minimize() -> bool {
    STARTUP_MINIMIZE.swap(false, Ordering::SeqCst)
}

/// Keeps the taskbar button removed while TaKaDL sits in the tray. Winit/egui own the real
/// minimized state; this thread only calls ITaskbarList, which leaves winit's window styles and
/// restore position untouched. If the window is restored by the shell (taskbar, Alt+Tab, ...),
/// tray mode ends and its taskbar button is put back.
fn ensure_tray_watcher() {
    if TRAY_WATCH_STARTED.swap(true, Ordering::SeqCst) {
        return;
    }
    std::thread::spawn(|| {
        use windows_sys::Win32::UI::WindowsAndMessaging::{IsIconic, IsWindowVisible};
        // Check often right after entering tray mode (the shell creates the button when the
        // window minimizes and Explorer may still be starting at sign-in), then slow down so
        // sitting in the tray stays cheap while still undoing an Explorer restart.
        let mut fast_until: Option<std::time::Instant> = None;
        loop {
            let sleep_ms = {
                let _guard = match TRAY_LOCK.lock() {
                    Ok(g) => g,
                    Err(e) => e.into_inner(),
                };
                if !TRAY_MIN.load(Ordering::SeqCst) {
                    fast_until = None;
                    1000
                } else {
                    let now = std::time::Instant::now();
                    let until = *fast_until
                        .get_or_insert_with(|| now + std::time::Duration::from_secs(2));
                    if let Some(hwnd) = own_main_window() {
                        unsafe {
                            if IsWindowVisible(hwnd) != 0 && IsIconic(hwnd) == 0 {
                                // Restored some other way (taskbar, Alt+Tab, ...): leave tray mode.
                                TRAY_MIN.store(false, Ordering::SeqCst);
                                set_taskbar_button(hwnd, true);
                            } else {
                                set_taskbar_button(hwnd, false);
                            }
                        }
                    }
                    if now < until {
                        150
                    } else {
                        750
                    }
                }
            };
            std::thread::sleep(std::time::Duration::from_millis(sleep_ms));
        }
    });
}

/// Handle of TaKaDL's own top-level window, as long as it belongs to this process.
fn own_main_window() -> Option<windows_sys::Win32::Foundation::HWND> {
    use windows_sys::Win32::UI::WindowsAndMessaging::{FindWindowW, GetWindowThreadProcessId};
    let title: Vec<u16> = "TaKaDL\0".encode_utf16().collect();
    let my_pid = std::process::id();
    unsafe {
        let hwnd = FindWindowW(std::ptr::null(), title.as_ptr());
        if hwnd.is_null() {
            return None;
        }
        let mut pid: u32 = 0;
        GetWindowThreadProcessId(hwnd, &mut pid);
        if pid != my_pid {
            return None;
        }
        Some(hwnd)
    }
}

/// Puts the window away for "close to tray": it is minimized through winit/egui and its taskbar
/// button is removed, so only the tray icon is left behind. The window is deliberately never
/// fully hidden — a hidden window receives no paint messages at all, which stops the UI thread
/// for good and leaves its event loop spinning at full speed, so neither the tray menu nor the
/// extension could wake the app up again. A minimized window still paints, so the app keeps
/// running normally in the background. Returns false when the window could not be found.
pub fn minimize_to_tray() -> bool {
    ensure_tray_watcher();
    let hwnd = own_main_window();
    let _guard = TRAY_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    TRAY_MIN.store(true, Ordering::SeqCst);
    if let Some(h) = hwnd {
        set_taskbar_button(h, false);
    }
    hwnd.is_some()
}

/// Leaves tray mode and puts the taskbar button back. Called by the UI thread right before it
/// sends the viewport commands that restore the window.
pub fn mark_window_shown() {
    let _guard = TRAY_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    TRAY_MIN.store(false, Ordering::SeqCst);
    if let Some(hwnd) = own_main_window() {
        set_taskbar_button(hwnd, true);
    }
}

/// Is TaKaDL's own window on screen (minimized counts as on screen)?
///
/// Fails open: when the window cannot be looked up we assume it is visible, so the UI keeps
/// repainting instead of silently going quiet.
pub fn main_window_visible() -> bool {
    use windows_sys::Win32::UI::WindowsAndMessaging::IsWindowVisible;
    match own_main_window() {
        Some(hwnd) => unsafe { IsWindowVisible(hwnd) != 0 },
        None => true,
    }
}

/// Is TaKaDL's own window currently minimized (i.e. sitting in the tray)?
pub fn main_window_minimized() -> bool {
    use windows_sys::Win32::UI::WindowsAndMessaging::IsIconic;
    own_main_window()
        .map(|hwnd| unsafe { IsIconic(hwnd) != 0 })
        .unwrap_or(false)
}

/// Asks the UI thread to bring TaKaDL's own window back on screen and give it the focus. The
/// actual restore is done by the UI thread with winit/egui `ViewportCommand`s: calling Win32
/// `ShowWindow` from another thread bypasses winit's window state and corrupts the restore
/// position of a minimized (or hidden) window. Returns false when the window was not found.
pub fn show_main_window() -> bool {
    if own_main_window().is_none() {
        return false;
    }
    SHOW_REQUESTED.store(true, Ordering::SeqCst);
    if let Ok(w) = TRAY_WAKE.lock() {
        if let Some(f) = w.as_ref() {
            f();
        }
    }
    true
}

/// True exactly once for a pending `show_main_window` request; the UI thread then restores the
/// window through egui viewport commands.
pub fn take_show_request() -> bool {
    SHOW_REQUESTED.swap(false, Ordering::SeqCst)
}

// ---------------------------------------------------------------------------
// System tray icon (Shell_NotifyIcon). TaKaDL can keep running with its window
// hidden: only the tray icon stays visible until the user reopens or exits it.
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, Debug)]
pub enum TrayCommand {
    Show,
    PauseAll,
    ResumeAll,
    Exit,
}

static TRAY_TX: std::sync::Mutex<Option<std::sync::mpsc::Sender<TrayCommand>>> =
    std::sync::Mutex::new(None);
static TRAY_WAKE: std::sync::Mutex<Option<Box<dyn Fn() + Send>>> = std::sync::Mutex::new(None);
/// Engine handle so the tray menu can pause/resume/quit even while the window is hidden
/// and the UI thread is not painting.
static TRAY_ENGINE: std::sync::Mutex<Option<Arc<Engine>>> = std::sync::Mutex::new(None);
/// Handle of the hidden window that owns the tray icon, used to delete it on exit.
static TRAY_HWND: AtomicIsize = AtomicIsize::new(0);
/// Set while the main window sits minimized in the tray with its taskbar button removed.
static TRAY_MIN: AtomicBool = AtomicBool::new(false);
/// Serializes tray-mode transitions with the taskbar watcher's DeleteTab/AddTab calls.
static TRAY_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());
/// Set by `show_main_window` (engine threads); the UI thread performs the actual restore.
static SHOW_REQUESTED: AtomicBool = AtomicBool::new(false);
/// Set for `--startup`; the UI thread minimizes the window on its first frame.
static STARTUP_MINIMIZE: AtomicBool = AtomicBool::new(false);
static TRAY_WATCH_STARTED: AtomicBool = AtomicBool::new(false);

const TRAY_ICON_ID: u32 = 1;
const MENU_OPEN: usize = 1;
const MENU_PAUSE: usize = 2;
const MENU_RESUME: usize = 3;
const MENU_EXIT: usize = 4;

fn to_wide_z(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

fn tray_engine() -> Option<Arc<Engine>> {
    TRAY_ENGINE.lock().ok().and_then(|g| g.clone())
}

/// Deletes the tray icon so no ghost icon stays behind after the process is gone.
fn tray_remove_icon() {
    use windows_sys::Win32::UI::Shell::{Shell_NotifyIconW, NIM_DELETE, NOTIFYICONDATAW};
    let hwnd = TRAY_HWND.load(Ordering::SeqCst) as windows_sys::Win32::Foundation::HWND;
    if hwnd.is_null() {
        return;
    }
    unsafe {
        let mut nid: NOTIFYICONDATAW = std::mem::zeroed();
        nid.cbSize = std::mem::size_of::<NOTIFYICONDATAW>() as u32;
        nid.hWnd = hwnd;
        nid.uID = TRAY_ICON_ID;
        Shell_NotifyIconW(NIM_DELETE, &nid);
    }
}

/// Asks the UI thread for a repaint, e.g. after a link arrived from the Chrome extension.
/// Does nothing when the window is hidden: a repaint that cannot be delivered would leave the
/// event loop polling at full speed.
pub fn wake_ui() {
    if !main_window_visible() {
        return;
    }
    if let Ok(w) = TRAY_WAKE.lock() {
        if let Some(f) = w.as_ref() {
            f();
        }
    }
}

fn tray_send(cmd: TrayCommand) {
    // The UI thread does the actual restore with egui viewport commands once it receives this
    // command; calling Win32 ShowWindow here would fight winit's own window state.
    let quit = match cmd {
        TrayCommand::Show => false,
        TrayCommand::PauseAll => {
            if let Some(e) = tray_engine() {
                e.pause_all();
            }
            false
        }
        TrayCommand::ResumeAll => {
            if let Some(e) = tray_engine() {
                e.start_all();
            }
            false
        }
        TrayCommand::Exit => {
            if let Some(e) = tray_engine() {
                e.save_now();
            }
            tray_remove_icon();
            true
        }
    };
    if quit {
        // Same way eframe itself quits: save first, then leave without waiting for a frame.
        std::process::exit(0);
    }
    if let Ok(g) = TRAY_TX.lock() {
        if let Some(tx) = g.as_ref() {
            let _ = tx.send(cmd);
        }
    }
    // Wake the UI thread so it reacts to the tray click right away.
    if let Ok(w) = TRAY_WAKE.lock() {
        if let Some(f) = w.as_ref() {
            f();
        }
    }
}

unsafe fn tray_show_menu(hwnd: windows_sys::Win32::Foundation::HWND) {
    use windows_sys::Win32::Foundation::POINT;
    use windows_sys::Win32::UI::WindowsAndMessaging::*;
    let menu = CreatePopupMenu();
    if menu.is_null() {
        return;
    }
    let open = to_wide_z("Open App");
    let pause = to_wide_z("Pause All");
    let resume = to_wide_z("Resume All");
    let exit = to_wide_z("Exit App");
    AppendMenuW(menu, MF_STRING, MENU_OPEN, open.as_ptr());
    AppendMenuW(menu, MF_STRING, MENU_PAUSE, pause.as_ptr());
    AppendMenuW(menu, MF_STRING, MENU_RESUME, resume.as_ptr());
    AppendMenuW(menu, MF_STRING, MENU_EXIT, exit.as_ptr());
    let mut pos = POINT { x: 0, y: 0 };
    GetCursorPos(&mut pos);
    SetForegroundWindow(hwnd);
    let cmd = TrackPopupMenu(
        menu,
        TPM_RIGHTBUTTON | TPM_RETURNCMD,
        pos.x,
        pos.y,
        0,
        hwnd,
        std::ptr::null(),
    );
    DestroyMenu(menu);
    // Without this the menu stays around and the next right-click misbehaves.
    PostMessageW(hwnd, WM_NULL, 0, 0);
    match cmd as usize {
        MENU_OPEN => tray_send(TrayCommand::Show),
        MENU_PAUSE => tray_send(TrayCommand::PauseAll),
        MENU_RESUME => tray_send(TrayCommand::ResumeAll),
        MENU_EXIT => tray_send(TrayCommand::Exit),
        _ => {}
    }
}

fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

/// Shows the tray menu, but at most once per right-click: some shells deliver both
/// `WM_RBUTTONUP` and `WM_CONTEXTMENU` for the same click.
unsafe fn tray_show_menu_once(hwnd: windows_sys::Win32::Foundation::HWND) {
    static LAST_MENU_MS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let now = now_ms();
    let last = LAST_MENU_MS.load(Ordering::Relaxed);
    if now.saturating_sub(last) < 500 {
        return;
    }
    LAST_MENU_MS.store(now, Ordering::Relaxed);
    tray_show_menu(hwnd);
}

unsafe extern "system" fn tray_wndproc(
    hwnd: windows_sys::Win32::Foundation::HWND,
    msg: u32,
    wparam: windows_sys::Win32::Foundation::WPARAM,
    lparam: windows_sys::Win32::Foundation::LPARAM,
) -> windows_sys::Win32::Foundation::LRESULT {
    use windows_sys::Win32::UI::WindowsAndMessaging::*;
    const TRAY_WM: u32 = WM_APP + 1;
    match msg {
        TRAY_WM => {
            let _ = wparam;
            // The mouse message is in the low word of lParam (newer shells also put the icon id
            // in the high word), so mask it before comparing.
            match (lparam as u32) & 0xFFFF {
                WM_LBUTTONUP | WM_LBUTTONDBLCLK => tray_send(TrayCommand::Show),
                // Shells differ: some send WM_CONTEXTMENU, others only WM_RBUTTONUP.
                WM_CONTEXTMENU | WM_RBUTTONUP => tray_show_menu_once(hwnd),
                _ => {}
            }
            0
        }
        WM_COMMAND => {
            match (wparam & 0xFFFF) as usize {
                MENU_OPEN => tray_send(TrayCommand::Show),
                MENU_PAUSE => tray_send(TrayCommand::PauseAll),
                MENU_RESUME => tray_send(TrayCommand::ResumeAll),
                MENU_EXIT => tray_send(TrayCommand::Exit),
                _ => {}
            }
            0
        }
        WM_DESTROY => {
            PostQuitMessage(0);
            0
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

unsafe fn tray_thread() {
    use windows_sys::Win32::Foundation::HWND;
    use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows_sys::Win32::UI::Shell::{
        Shell_NotifyIconW, NIF_ICON, NIF_MESSAGE, NIF_TIP, NIM_ADD, NIM_DELETE, NOTIFYICONDATAW,
    };
    use windows_sys::Win32::UI::WindowsAndMessaging::*;

    let hinst = GetModuleHandleW(std::ptr::null());
    let class_name = to_wide_z("TaKaDLTrayWindow");
    let wc = WNDCLASSW {
        style: 0,
        lpfnWndProc: Some(tray_wndproc),
        cbClsExtra: 0,
        cbWndExtra: 0,
        hInstance: hinst,
        hIcon: std::ptr::null_mut(),
        hCursor: std::ptr::null_mut(),
        hbrBackground: std::ptr::null_mut(),
        lpszMenuName: std::ptr::null(),
        lpszClassName: class_name.as_ptr(),
    };
    RegisterClassW(&wc);
    let hwnd: HWND = CreateWindowExW(
        0,
        class_name.as_ptr(),
        class_name.as_ptr(),
        0,
        0,
        0,
        0,
        0,
        std::ptr::null_mut(),
        std::ptr::null_mut(),
        hinst,
        std::ptr::null_mut(),
    );
    if hwnd.is_null() {
        return;
    }
    TRAY_HWND.store(hwnd as isize, Ordering::SeqCst);
    let mut icon = LoadImageW(
        hinst,
        1 as *const u16,
        IMAGE_ICON,
        GetSystemMetrics(SM_CXSMICON),
        GetSystemMetrics(SM_CYSMICON),
        LR_SHARED,
    );
    if icon.is_null() {
        icon = LoadIconW(std::ptr::null_mut(), IDI_APPLICATION);
    }
    let mut nid: NOTIFYICONDATAW = std::mem::zeroed();
    nid.cbSize = std::mem::size_of::<NOTIFYICONDATAW>() as u32;
    nid.hWnd = hwnd;
    nid.uID = TRAY_ICON_ID;
    nid.uFlags = NIF_ICON | NIF_MESSAGE | NIF_TIP;
    nid.uCallbackMessage = WM_APP + 1;
    nid.hIcon = icon;
    let tip = to_wide_z("TaKaDL");
    for (slot, ch) in nid.szTip.iter_mut().zip(tip.iter()) {
        *slot = *ch;
    }
    Shell_NotifyIconW(NIM_ADD, &nid);

    let mut msg: MSG = std::mem::zeroed();
    while GetMessageW(&mut msg, std::ptr::null_mut(), 0, 0) > 0 {
        TranslateMessage(&msg);
        DispatchMessageW(&msg);
    }
    Shell_NotifyIconW(NIM_DELETE, &nid);
    DestroyWindow(hwnd);
}

/// Creates the tray icon on a background thread and returns the receiver the UI polls for
/// "show" and "exit" commands. The icon uses the app icon embedded in the exe. `wake` is called
/// whenever a command arrives so the UI can repaint even while its window is hidden. The engine
/// handle lets the tray menu act on downloads even when no UI frame runs.
pub fn start_tray(
    engine: Arc<Engine>,
    wake: impl Fn() + Send + 'static,
) -> Result<std::sync::mpsc::Receiver<TrayCommand>, String> {
    let (tx, rx) = std::sync::mpsc::channel();
    *TRAY_TX.lock().unwrap() = Some(tx);
    *TRAY_WAKE.lock().unwrap() = Some(Box::new(wake));
    *TRAY_ENGINE.lock().unwrap() = Some(engine);
    std::thread::Builder::new()
        .name("takadl-tray".into())
        .spawn(|| unsafe { tray_thread() })
        .map_err(|e| format!("Could not start the tray icon: {}", e))?;
    Ok(rx)
}
