#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod engine;
mod model;
mod sys;
mod ui;

fn main() {
    let args: Vec<String> = std::env::args().collect();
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

    let engine = engine::Engine::start();
    let options = eframe::NativeOptions {
        viewport: eframe::egui::ViewportBuilder::default()
            .with_inner_size([1080.0, 720.0])
            .with_min_inner_size([880.0, 580.0])
            .with_title("TaKaDL"),
        ..Default::default()
    };
    let eng = engine.clone();
    let result = eframe::run_native(
        "TaKaDL",
        options,
        Box::new(move |cc| Ok(Box::new(ui::UiApp::new(cc, eng)))),
    );
    if let Err(e) = result {
        eprintln!("TaKaDL failed to start: {e}");
    }
    engine.save_now();
}
