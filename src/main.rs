#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod engine;
mod model;
mod sys;
mod ui;

/// RGBA pixels of the application icon at 256x256, generated from `assets/icon.png`.
/// The same data feeds the window/taskbar icon and the logo shown in the app header.
pub const ICON_RGBA: &[u8] = include_bytes!("../assets/icon-256.rgba");
pub const ICON_SIZE: u32 = 256;

fn main() {
    let args: Vec<String> = std::env::args().collect();

    // One-time elevated helper: register the hidden launcher task, then exit.
    if args.iter().any(|a| a == "--setup") {
        let _ = sys::create_launcher_task();
        return;
    }

    if args.iter().any(|a| a == "--list-interfaces") {
        for i in sys::list_interfaces() {
            println!("{} | {} | {} | {}", i.name, i.kind, i.ip, i.description);
        }
        return;
    }
    if args.iter().any(|a| a == "--version") {
        println!("TaKaDL {}", model::APP_VERSION);
        return;
    }

    let startup = args.iter().any(|a| a == "--startup");

    // Always run elevated. On the very first launch Windows asks for administrator approval
    // once to register a Scheduled Task; every later launch (and sign-in autostart) uses that
    // task with highest privileges, so no further elevation prompt appears.
    if !sys::is_elevated() {
        if !sys::launcher_task_exists() {
            if let Ok(exe) = std::env::current_exe() {
                use std::os::windows::process::CommandExt;
                let ps = format!(
                    "Start-Process -FilePath '{}' -ArgumentList '--setup' -Verb RunAs -Wait",
                    exe.to_string_lossy().replace('\'', "''")
                );
                let _ = std::process::Command::new("powershell")
                    .args([
                        "-NoProfile",
                        "-NonInteractive",
                        "-WindowStyle",
                        "Hidden",
                        "-ExecutionPolicy",
                        "Bypass",
                        "-Command",
                        &ps,
                    ])
                    .creation_flags(0x0800_0000)
                    .status();
            }
        }
        if sys::launcher_task_exists() && sys::run_launcher_task().is_ok() {
            return;
        }
        // If the user declined elevation, keep going as a standard user so the window still opens.
    }

    let engine = engine::Engine::start();
    let options = eframe::NativeOptions {
        viewport: eframe::egui::ViewportBuilder::default()
            .with_inner_size([1080.0, 720.0])
            .with_min_inner_size([880.0, 580.0])
            .with_title("TaKaDL")
            // Autostart: the first UI frame asks winit to minimize the window, so it never
            // flashes on screen and only the tray icon shows (and its taskbar button is
            // removed). Normal launches show it right away and the UI centers it on the screen.
            .with_visible(!startup)
            .with_icon(eframe::egui::IconData {
                rgba: ICON_RGBA.to_vec(),
                width: ICON_SIZE,
                height: ICON_SIZE,
            }),
        ..Default::default()
    };
    let eng = engine.clone();
    let result = eframe::run_native(
        "TaKaDL",
        options,
        Box::new(move |cc| {
            // Autostart at sign-in: start minimized through winit/egui so only the tray icon
            // shows; a tray click later restores the window on screen.
            if startup {
                sys::start_hidden_in_tray();
            }
            Ok(Box::new(ui::UiApp::new(cc, eng)))
        }),
    );
    if let Err(e) = result {
        eprintln!("TaKaDL failed to start: {e}");
    }
    engine.save_now();
}
