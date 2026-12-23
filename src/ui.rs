use crate::engine::Engine;
use crate::model::*;
use crate::sys;
use chrono::{DateTime, Local, NaiveTime, TimeZone};
use eframe::egui;
use egui::{Align, Color32, CornerRadius, FontFamily, FontId, Layout, Margin, RichText, Stroke, TextStyle};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;

static LIGHT_THEME: AtomicBool = AtomicBool::new(false);

fn is_light() -> bool {
    LIGHT_THEME.load(Ordering::Relaxed)
}

// Palette helpers read the active theme, so every panel and card follows the moon/sun toggle.
fn bg() -> Color32 {
    if is_light() { Color32::from_rgb(243, 245, 249) } else { Color32::from_rgb(13, 16, 22) }
}
fn card() -> Color32 {
    if is_light() { Color32::from_rgb(255, 255, 255) } else { Color32::from_rgb(22, 27, 36) }
}
fn border() -> Color32 {
    if is_light() { Color32::from_rgb(216, 223, 234) } else { Color32::from_rgb(36, 44, 58) }
}
fn input_bg() -> Color32 {
    if is_light() { Color32::from_rgb(246, 248, 252) } else { Color32::from_rgb(15, 19, 26) }
}
fn accent() -> Color32 {
    if is_light() { Color32::from_rgb(56, 103, 226) } else { Color32::from_rgb(98, 134, 255) }
}
fn green() -> Color32 {
    if is_light() { Color32::from_rgb(14, 140, 94) } else { Color32::from_rgb(61, 220, 151) }
}
fn amber() -> Color32 {
    if is_light() { Color32::from_rgb(178, 120, 18) } else { Color32::from_rgb(246, 190, 84) }
}
fn red() -> Color32 {
    if is_light() { Color32::from_rgb(206, 60, 60) } else { Color32::from_rgb(255, 107, 107) }
}
fn fg() -> Color32 {
    if is_light() { Color32::from_rgb(24, 32, 46) } else { Color32::from_rgb(232, 236, 244) }
}
fn fg_dim() -> Color32 {
    if is_light() { Color32::from_rgb(84, 97, 120) } else { Color32::from_rgb(147, 160, 180) }
}
fn fg_muted() -> Color32 {
    if is_light() { Color32::from_rgb(116, 128, 148) } else { Color32::from_rgb(102, 112, 133) }
}
fn header_bg() -> Color32 {
    if is_light() { Color32::from_rgb(255, 255, 255) } else { Color32::from_rgb(16, 20, 28) }
}
fn side_bg() -> Color32 {
    if is_light() { Color32::from_rgb(248, 250, 253) } else { Color32::from_rgb(15, 19, 26) }
}
fn inset_bg() -> Color32 {
    if is_light() { Color32::from_rgb(244, 247, 252) } else { Color32::from_rgb(21, 26, 35) }
}
fn input_stroke() -> Color32 {
    if is_light() { Color32::from_rgb(203, 212, 226) } else { Color32::from_rgb(40, 49, 65) }
}
fn track_bg() -> Color32 {
    if is_light() { Color32::from_rgb(224, 230, 240) } else { Color32::from_rgb(32, 39, 52) }
}
fn secondary_fill() -> Color32 {
    if is_light() { Color32::from_rgb(234, 239, 247) } else { Color32::from_rgb(34, 42, 56) }
}
fn secondary_stroke() -> Color32 {
    if is_light() { Color32::from_rgb(203, 212, 226) } else { Color32::from_rgb(54, 65, 84) }
}
fn widget_bg() -> Color32 {
    if is_light() { Color32::from_rgb(233, 238, 246) } else { Color32::from_rgb(33, 41, 55) }
}
fn widget_stroke() -> Color32 {
    if is_light() { Color32::from_rgb(200, 209, 223) } else { Color32::from_rgb(48, 58, 76) }
}
fn widget_hover() -> Color32 {
    if is_light() { Color32::from_rgb(219, 226, 240) } else { Color32::from_rgb(44, 55, 74) }
}
fn selection_bg() -> Color32 {
    if is_light() { Color32::from_rgba_unmultiplied(56, 103, 226, 60) } else { Color32::from_rgba_unmultiplied(98, 134, 255, 90) }
}
fn empty_circle_fill() -> Color32 {
    if is_light() { Color32::from_rgb(232, 238, 248) } else { Color32::from_rgb(22, 28, 40) }
}
fn empty_circle_stroke() -> Color32 {
    if is_light() { Color32::from_rgb(190, 203, 224) } else { Color32::from_rgb(40, 51, 72) }
}

#[derive(Clone)]
enum UiAction {
    AddLinks(String, bool),
    StartAll,
    PauseAll,
    Pause(u64),
    Resume(u64),
    ScheduleInTime(u64),
    UnscheduleFromTime(u64),
    Remove(u64),
    Open(PathBuf, bool),
    Arm(DateTime<Local>, DateTime<Local>, PowerAction, bool),
    Disarm,
    SetConfig(Config),
    OpenExtensionFolder,
    OpenChromeExtensions,
    ShowExtensionIntro,
    DismissExtensionIntro,
    ShowDetails(u64),
    /// Adds the link shown in the "Add link" window and closes it.
    AddPending {
        url: String,
        name: String,
        folder: String,
        start_now: bool,
        time_queue: bool,
    },
    /// Closes the "Add link" window and drops the link.
    CancelPending,
}

#[derive(Clone, Copy, PartialEq)]
enum BtnKind {
    Primary,
    Secondary,
    Ghost,
    Danger,
}

/// The "Add link" window TaKaDL shows for links handed over by the Chrome extension, so the
/// user decides inside the app instead of in a page inside Chrome.
struct AddDialog {
    url: String,
    name: String,
    folder: String,
    error: Option<String>,
}

/// Explanations shown in the small help box when a "?" in Settings is clicked.
const HELP_GENERAL: &str = "GENERAL — everyday behavior of TaKaDL.";
const HELP_FOLDER: &str = "Download folder — new downloads are saved here. Files you already added keep their old folder.";
const HELP_ACTIVE: &str = "Active downloads at once — how many files download at the same time. Higher is faster overall but uses more of your networks.";
const HELP_CONN: &str = "Connections per network — how many connections each enabled adapter gets. One file's parts are shared across all adapters, so faster links take more connections.";
const HELP_AUTO_DL: &str = "Start new links automatically — links you add start downloading right away. Turn it off to add them paused and start them yourself.";
const HELP_WIN: &str = "Start with Windows — TaKaDL starts by itself when you sign in to Windows, hidden in the tray.";
const HELP_NETS: &str = "NETWORKS — each adapter downloads parts of the same file at the same time. Turn off any adapter you do not want TaKaDL to use.";
const HELP_EXT: &str = "CHROME EXTENSION — the extension sends download links from Chrome to TaKaDL. Load it unpacked from the extension folder in chrome://extensions.";
const HELP_TIME: &str = "TIME — only files you add to the Time queue download inside this window. Start arms the window, Stop ends it early. After finishing lets the PC sleep or shut down when the window ends.";
const HELP_DATE: &str = "Date — pick the day the window runs, or choose Every day to repeat it daily.";
const HELP_START: &str = "Start — when the window opens. The clock is 12-hour with AM/PM, e.g. 2:00 PM.";
const HELP_END: &str = "End — when the window closes. If it comes before Start, the window runs until that time the next day.";
const HELP_POWER: &str = "After finishing — what the PC does when the window ends: nothing, sleep, shut down or hibernate.";

pub struct UiApp {
    engine: Arc<Engine>,
    input: String,
    settings_open: bool,
    sched_error: Option<String>,
    allow_close: bool,
    ifaces: Vec<sys::NetInterface>,
    ifaces_refresh: std::time::Instant,
    config: Config,
    folder_input: String,
    last_sent_config: Config,
    icon_tex: egui::TextureHandle,
    tray_rx: Option<std::sync::mpsc::Receiver<sys::TrayCommand>>,
    /// Job whose details window is open, if any.
    details_job: Option<u64>,
    /// Explanation text of the open Settings help box, if any.
    help_open: Option<&'static str>,
    /// The "Add link" window opened for a link handed over by the Chrome extension.
    add_dialog: Option<AddDialog>,
    /// Center the window on the screen once it is first visible and not minimized.
    center_once: bool,
}

impl UiApp {
    pub fn new(cc: &eframe::CreationContext<'_>, engine: Arc<Engine>) -> Self {
        let now = Local::now();
        let tomorrow = now + chrono::Duration::days(1);
        let ifaces = engine.ifaces.lock().unwrap().clone();
        let mut config = engine.state.lock().unwrap().config.clone();
        // First run or an older state file: fill in the saved Time form defaults once, then
        // keep whatever the user changes from then on.
        let mut normalized = false;
        if config.sched_date.trim().is_empty() {
            config.sched_date = tomorrow.format("%Y-%m-%d").to_string();
            normalized = true;
        }
        if config.sched_start.trim().is_empty() {
            config.sched_start = "02:00".to_string();
            normalized = true;
        }
        if config.sched_end.trim().is_empty() {
            config.sched_end = "06:00".to_string();
            normalized = true;
        }
        LIGHT_THEME.store(config.light_theme, Ordering::Relaxed);
        style(&cc.egui_ctx);
        if config.autostart {
            // Keep the logon task pointing at the current exe (e.g. after the app was moved).
            let _ = sys::set_autostart_enabled(true);
        }
        if normalized {
            engine.set_config(config.clone());
        }
        let folder_input = config.download_dir.to_string_lossy().to_string();
        let icon_tex = cc.egui_ctx.load_texture(
            "takadl-app-icon",
            egui::ColorImage::from_rgba_unmultiplied(
                [crate::ICON_SIZE as usize, crate::ICON_SIZE as usize],
                crate::ICON_RGBA,
            ),
            egui::TextureOptions::LINEAR,
        );
        let tray_rx = {
            let wake_ctx = cc.egui_ctx.clone();
            sys::start_tray(engine.clone(), move || {
                // Never poke the event loop while the window is hidden: the repaint could not
                // be delivered and would leave it polling at full speed.
                if sys::main_window_visible() {
                    wake_ctx.request_repaint();
                }
            })
            .ok()
        };
        UiApp {
            engine,
            input: String::new(),
            settings_open: false,
            sched_error: None,
            allow_close: false,
            ifaces,
            ifaces_refresh: std::time::Instant::now(),
            last_sent_config: config.clone(),
            config,
            folder_input,
            icon_tex,
            tray_rx,
            details_job: None,
            help_open: None,
            add_dialog: None,
            center_once: true,
        }
    }

    fn parse_schedule(&self) -> Result<(DateTime<Local>, DateTime<Local>, bool), String> {
        let start_t = NaiveTime::parse_from_str(self.config.sched_start.trim(), "%H:%M")
            .map_err(|_| "Start time could not be read. Pick it again from the list.".to_string())?;
        let end_t = NaiveTime::parse_from_str(self.config.sched_end.trim(), "%H:%M")
            .map_err(|_| "End time could not be read. Pick it again from the list.".to_string())?;
        let now = Local::now();
        let start_naive = if self.config.sched_daily {
            let today = now.date_naive();
            let mut cand = today.and_time(start_t);
            let too_soon = Local
                .from_local_datetime(&cand)
                .earliest()
                .map(|d| d <= now + chrono::Duration::seconds(2))
                .unwrap_or(true);
            if too_soon {
                cand = (today + chrono::Duration::days(1)).and_time(start_t);
            }
            cand
        } else {
            let date = chrono::NaiveDate::parse_from_str(self.config.sched_date.trim(), "%Y-%m-%d")
                .map_err(|_| "Date must be YYYY-MM-DD, e.g. 2026-12-20.".to_string())?;
            date.and_time(start_t)
        };
        let start = Local
            .from_local_datetime(&start_naive)
            .single()
            .ok_or_else(|| "That local start time is invalid or ambiguous. Pick another time.".to_string())?;
        if !self.config.sched_daily && start <= now + chrono::Duration::seconds(2) {
            return Err("Start time must be in the future.".to_string());
        }
        let mut end_naive = start_naive.date().and_time(end_t);
        if end_t <= start_t {
            end_naive = (start_naive.date() + chrono::Duration::days(1)).and_time(end_t);
        }
        let end = Local
            .from_local_datetime(&end_naive)
            .single()
            .ok_or_else(|| "That local end time is invalid or ambiguous. Pick another time.".to_string())?;
        Ok((start, end, self.config.sched_daily))
    }

    fn apply(&mut self, a: UiAction, ctx: &egui::Context) {
        match a {
            UiAction::AddLinks(text, download_now) => {
                let n = self.engine.add_links(&text, download_now);
                if n == 0 {
                    self.engine.state.lock().unwrap().set_error("No valid http(s) links found in the pasted text.");
                }
            }
            UiAction::StartAll => self.engine.start_all(),
            UiAction::PauseAll => self.engine.pause_all(),
            UiAction::Pause(id) => self.engine.pause_job(id),
            UiAction::Resume(id) => self.engine.resume_job(id),
            UiAction::ScheduleInTime(id) => self.engine.add_to_time_queue(id),
            UiAction::UnscheduleFromTime(id) => self.engine.remove_from_time_queue(id),
            UiAction::Remove(id) => self.engine.remove_job(id),
            UiAction::Open(path, select) => {
                if select {
                    let _ = std::process::Command::new("explorer").arg(format!("/select,\"{}\"", path.display())).spawn();
                } else {
                    let _ = std::process::Command::new("explorer").arg(&path).spawn();
                }
            }
            UiAction::Arm(when, end_at, action, daily) => {
                match self.engine.arm_schedule(when, end_at, action, daily) {
                    Ok(()) => self.sched_error = None,
                    Err(e) => self.sched_error = Some(e),
                }
            }
            UiAction::Disarm => {
                self.engine.disarm_schedule();
                self.sched_error = None;
            }
            UiAction::SetConfig(cfg) => self.engine.set_config(cfg),
            UiAction::OpenExtensionFolder => match sys::extension_dir() {
                Some(dir) => {
                    let _ = std::process::Command::new("explorer").arg(&dir).spawn();
                }
                None => {
                    self.engine.state.lock().unwrap().set_error(
                        "The extension folder ships next to TaKaDL.exe in the installer package. Use the installer, or download the extension from the release page.",
                    );
                }
            },
            UiAction::OpenChromeExtensions => {
                if let Err(e) = sys::open_chrome_extensions() {
                    self.engine
                        .state
                        .lock()
                        .unwrap()
                        .set_error(format!("Could not open Google Chrome: {}", e));
                }
            }
            UiAction::ShowExtensionIntro => {
                self.config.extension_prompt_seen = false;
                ctx.request_repaint();
            }
            UiAction::DismissExtensionIntro => {
                self.config.extension_prompt_seen = true;
                ctx.request_repaint();
            }
            UiAction::ShowDetails(id) => {
                self.details_job = Some(id);
            }
            UiAction::AddPending {
                url,
                name,
                folder,
                start_now,
                time_queue,
            } => {
                let name = name.trim().to_string();
                let folder = folder.trim().to_string();
                let dir = if folder.is_empty() { None } else { Some(PathBuf::from(&folder)) };
                match self.engine.add_link_named(
                    &url,
                    if name.is_empty() { None } else { Some(name.as_str()) },
                    start_now,
                    false,
                    dir,
                ) {
                    Some(id) => {
                        if time_queue {
                            self.engine.add_to_time_queue(id);
                        } else {
                            let mut st = self.engine.state.lock().unwrap();
                            st.set_notice(if start_now {
                                "Downloading the link from Chrome now."
                            } else {
                                "Link from Chrome added to the queue."
                            });
                        }
                        self.take_pending_add();
                        self.add_dialog = None;
                    }
                    None => {
                        if let Some(d) = self.add_dialog.as_mut() {
                            d.error = Some("That is not a valid http(s) link.".to_string());
                        }
                    }
                }
            }
            UiAction::CancelPending => {
                self.take_pending_add();
                self.add_dialog = None;
            }
        }
    }

    /// Drops the request the "Add link" window was showing, so the next link in line can open.
    fn take_pending_add(&self) {
        let mut st = self.engine.state.lock().unwrap();
        if !st.pending_adds.is_empty() {
            st.pending_adds.remove(0);
        }
    }

    /// Small "Add link" window for a link handed over by the Chrome extension. It matches the
    /// app's own add card, so no page has to open inside Chrome.
    fn add_link_window(&mut self, ctx: &egui::Context, actions: &mut Vec<UiAction>) {
        let default_dir = self.config.download_dir.display().to_string();
        let start_dir = self.config.download_dir.clone();
        let Some(d) = self.add_dialog.as_mut() else {
            return;
        };
        let mut open = true;
        egui::Window::new("Add link")
            .order(egui::Order::Foreground)
            .collapsible(false)
            .resizable(false)
            .anchor(egui::Align2::CENTER_CENTER, egui::Vec2::ZERO)
            .open(&mut open)
            .frame(
                egui::Frame::NONE
                    .fill(side_bg())
                    .stroke(Stroke::new(1.0, border()))
                    .corner_radius(CornerRadius::same(12))
                    .inner_margin(Margin::symmetric(16, 14)),
            )
            .show(ctx, |ui| {
                ui.set_min_width(408.0);
                ui.label(
                    RichText::new("TaKaDL received this link from Chrome. Choose what to do with it.")
                        .size(12.0)
                        .color(fg_dim()),
                );
                ui.add_space(10.0);
                ui.label(RichText::new("Link").size(11.5).color(fg_dim()));
                ui.add(
                    egui::TextEdit::singleline(&mut d.url)
                        .desired_width(f32::INFINITY)
                        .font(FontId::new(12.0, FontFamily::Proportional)),
                );
                ui.add_space(8.0);
                ui.label(RichText::new("File name").size(11.5).color(fg_dim()));
                ui.add(
                    egui::TextEdit::singleline(&mut d.name)
                        .hint_text("Automatic")
                        .desired_width(f32::INFINITY)
                        .font(FontId::new(12.0, FontFamily::Proportional)),
                );
                ui.add_space(8.0);
                ui.label(RichText::new("Save to").size(11.5).color(fg_dim()));
                ui.horizontal(|ui| {
                    let w = (ui.available_width() - 74.0).max(90.0);
                    ui.add(
                        egui::TextEdit::singleline(&mut d.folder)
                            .hint_text(default_dir.clone())
                            .desired_width(w)
                            .font(FontId::new(12.0, FontFamily::Proportional)),
                    );
                    if btn(ui, "Browse...", BtnKind::Ghost, true).clicked() {
                        if let Some(picked) = sys::pick_folder(&start_dir) {
                            d.folder = picked.to_string_lossy().to_string();
                        }
                    }
                });
                if let Some(err) = &d.error {
                    ui.add_space(8.0);
                    ui.label(RichText::new(err.clone()).size(11.5).color(Color32::from_rgb(0xe0, 0x6a, 0x5a)));
                }
                ui.add_space(12.0);
                ui.horizontal_wrapped(|ui| {
                    if btn(ui, "Add link", BtnKind::Primary, true).clicked() {
                        actions.push(UiAction::AddPending {
                            url: d.url.clone(),
                            name: d.name.clone(),
                            folder: d.folder.clone(),
                            start_now: false,
                            time_queue: false,
                        });
                    }
                    if btn(ui, "Download now", BtnKind::Secondary, true).clicked() {
                        actions.push(UiAction::AddPending {
                            url: d.url.clone(),
                            name: d.name.clone(),
                            folder: d.folder.clone(),
                            start_now: true,
                            time_queue: false,
                        });
                    }
                    if btn(ui, "Add to time queue", BtnKind::Secondary, true).clicked() {
                        actions.push(UiAction::AddPending {
                            url: d.url.clone(),
                            name: d.name.clone(),
                            folder: d.folder.clone(),
                            start_now: false,
                            time_queue: true,
                        });
                    }
                    if btn(ui, "Cancel", BtnKind::Ghost, true).clicked() {
                        actions.push(UiAction::CancelPending);
                    }
                });
            });
        if !open {
            actions.push(UiAction::CancelPending);
        }
    }
}

fn style(ctx: &egui::Context) {
    let mut st = (*ctx.style()).clone();
    st.text_styles = [
        (TextStyle::Heading, FontId::new(22.0, FontFamily::Proportional)),
        (TextStyle::Body, FontId::new(14.0, FontFamily::Proportional)),
        (TextStyle::Button, FontId::new(13.0, FontFamily::Proportional)),
        (TextStyle::Small, FontId::new(11.5, FontFamily::Proportional)),
        (TextStyle::Monospace, FontId::new(12.5, FontFamily::Monospace)),
    ]
    .into();
    st.spacing.item_spacing = egui::vec2(8.0, 8.0);
    st.spacing.button_padding = egui::vec2(12.0, 6.0);
    st.spacing.interact_size.y = 28.0;
    ctx.set_style(st);

    let mut v = if is_light() { egui::Visuals::light() } else { egui::Visuals::dark() };
    v.override_text_color = Some(fg());
    v.panel_fill = bg();
    v.window_fill = bg();
    v.extreme_bg_color = input_bg();
    v.faint_bg_color = card();
    v.code_bg_color = card();
    v.hyperlink_color = accent();
    v.window_stroke = Stroke::new(1.0, border());
    v.window_corner_radius = CornerRadius::same(14);
    v.selection = egui::style::Selection {
        bg_fill: selection_bg(),
        stroke: Stroke::new(1.0, accent()),
    };
    v.widgets.noninteractive.bg_fill = card();
    v.widgets.noninteractive.weak_bg_fill = card();
    v.widgets.noninteractive.bg_stroke = Stroke::new(1.0, border());
    v.widgets.noninteractive.fg_stroke = Stroke::new(1.0, fg());
    v.widgets.inactive.bg_fill = widget_bg();
    v.widgets.inactive.weak_bg_fill = widget_bg();
    v.widgets.inactive.bg_stroke = Stroke::new(1.0, widget_stroke());
    v.widgets.inactive.fg_stroke = Stroke::new(1.0, fg());
    v.widgets.hovered.bg_fill = widget_hover();
    v.widgets.hovered.weak_bg_fill = widget_hover();
    v.widgets.hovered.bg_stroke = Stroke::new(1.0, accent());
    v.widgets.hovered.fg_stroke = Stroke::new(1.0, Color32::WHITE);
    v.widgets.active.bg_fill = accent().gamma_multiply(0.8);
    v.widgets.active.weak_bg_fill = accent().gamma_multiply(0.8);
    v.widgets.active.bg_stroke = Stroke::new(1.0, accent());
    v.widgets.active.fg_stroke = Stroke::new(1.0, Color32::WHITE);
    v.widgets.open.bg_fill = widget_hover();
    v.widgets.open.weak_bg_fill = widget_hover();
    ctx.set_visuals(v);
}

fn btn(ui: &mut egui::Ui, label: &str, kind: BtnKind, enabled: bool) -> egui::Response {
    let (fill, stroke, text) = match kind {
        BtnKind::Primary => (accent(), accent(), Color32::WHITE),
        BtnKind::Secondary => (secondary_fill(), secondary_stroke(), fg()),
        BtnKind::Ghost => (Color32::TRANSPARENT, Color32::TRANSPARENT, fg_dim()),
        BtnKind::Danger => (Color32::TRANSPARENT, Color32::TRANSPARENT, red()),
    };
    let b = egui::Button::new(RichText::new(label).size(12.5).color(text))
        .fill(fill)
        .stroke(Stroke::new(1.0, stroke))
        .corner_radius(CornerRadius::same(8))
        .min_size(egui::vec2(0.0, 28.0));
    ui.add_enabled(enabled, b)
}

fn theme_toggle(ui: &mut egui::Ui, light: bool) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(34.0, 34.0), egui::Sense::click());
    let hovered = resp.hovered();
    let painter = ui.painter();
    if hovered {
        painter.rect_filled(rect, CornerRadius::same(9), widget_hover());
    }
    let c = rect.center();
    if light {
        // Light theme is active: show a crescent moon (click for dark).
        painter.circle_filled(c + egui::vec2(-1.0, 0.0), 8.5, accent());
        let cut = if hovered { widget_hover() } else { header_bg() };
        painter.circle_filled(c + egui::vec2(3.2, -2.4), 7.4, cut);
    } else {
        // Dark theme is active: show a sun (click for light).
        let sun = amber();
        painter.circle_filled(c, 4.4, sun);
        for i in 0..8 {
            let a = i as f32 * std::f32::consts::TAU / 8.0;
            let dir = egui::vec2(a.cos(), a.sin());
            painter.line_segment([c + dir * 6.6, c + dir * 9.6], Stroke::new(1.8, sun));
        }
    }
    resp
}

fn format_bytes(b: u64) -> String {
    const K: f64 = 1024.0;
    let v = b as f64;
    if v >= K * K * K {
        format!("{:.2} GB", v / (K * K * K))
    } else if v >= K * K {
        format!("{:.1} MB", v / (K * K))
    } else if v >= K {
        format!("{:.0} KB", v / K)
    } else {
        format!("{} B", b)
    }
}

fn format_speed(bps: u64) -> String {
    const K: f64 = 1024.0;
    let v = bps as f64;
    if v >= K * K * K {
        format!("{:.2} GB/s", v / (K * K * K))
    } else if v >= K * K {
        format!("{:.1} MB/s", v / (K * K))
    } else if v >= K {
        format!("{:.0} KB/s", v / K)
    } else {
        format!("{:.0} B/s", v)
    }
}

fn format_duration(secs: u64) -> String {
    let h = secs / 3600;
    let m = (secs % 3600) / 60;
    let s = secs % 60;
    if h > 0 {
        format!("{:02}:{:02}:{:02}", h, m, s)
    } else {
        format!("{:02}:{:02}", m, s)
    }
}

/// The hour / minute / AM-PM select boxes of a 12-hour time picker. The stored value stays in
/// the 24-hour "HH:MM" form; only what the user sees is 12-hour. The label is drawn by the
/// TIME table, so every row can put its boxes in the same column.
fn time_controls(ui: &mut egui::Ui, id: &str, value: &mut String) {
    let (h24, m0) = hhmm_parts(value);
    let orig = (h24, m0);
    // 12-hour clock: `h12` runs 0..=11 where 0 stands for 12.
    let mut h12 = h24 % 12;
    let mut pm = h24 >= 12;
    let mut m = m0;
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 6.0;
        // The popup items change `h12`/`m`/`pm` directly, so the stored value is
        // refreshed from the picked values instead of relying on the combo
        // response flags (which do not fire for popup selections).
        let _ = egui::ComboBox::from_id_salt(format!("{}_hour", id))
            .selected_text(format!("{}", if h12 == 0 { 12 } else { h12 }))
            .width(44.0)
            .show_ui(ui, |ui| {
                for hh in 1..=12u32 {
                    ui.selectable_value(&mut h12, hh % 12, format!("{}", hh));
                }
            })
            .response;
        ui.label(RichText::new(":").size(13.0).color(fg_dim()));
        let _ = egui::ComboBox::from_id_salt(format!("{}_minute", id))
            .selected_text(format!("{:02}", m))
            .width(52.0)
            .show_ui(ui, |ui| {
                for mm in 0..60u32 {
                    ui.selectable_value(&mut m, mm, format!("{:02}", mm));
                }
            })
            .response;
        let _ = egui::ComboBox::from_id_salt(format!("{}_ampm", id))
            .selected_text(if pm { "PM" } else { "AM" })
            .width(48.0)
            .show_ui(ui, |ui| {
                ui.selectable_value(&mut pm, false, "AM");
                ui.selectable_value(&mut pm, true, "PM");
            })
            .response;
    });
    let new_h = (h12 % 12) + if pm { 12 } else { 0 };
    if new_h != orig.0 || m != orig.1 {
        *value = hhmm_string(new_h, m);
    }
}

fn status_color(s: &Status) -> Color32 {
    match s {
        Status::Queued => fg_dim(),
        Status::Probing => amber(),
        Status::Downloading => accent(),
        Status::Paused => fg_muted(),
        Status::Completed => green(),
        Status::Error(_) => red(),
    }
}

fn dot(ui: &mut egui::Ui, color: Color32) {
    let (rect, _) = ui.allocate_exact_size(egui::vec2(9.0, 9.0), egui::Sense::hover());
    ui.painter().circle_filled(rect.center(), 3.5, color);
}

fn progress_bar(ui: &mut egui::Ui, frac: f32, color: Color32, height: f32) {
    let width = ui.available_width();
    let (rect, _) = ui.allocate_exact_size(egui::vec2(width, height), egui::Sense::hover());
    let painter = ui.painter();
    painter.rect_filled(rect, CornerRadius::same((height / 2.0) as u8), track_bg());
    let frac = frac.clamp(0.0, 1.0);
    if frac > 0.0 {
        let mut fill = rect;
        fill.set_width((rect.width() * frac).max(height));
        painter.rect_filled(fill, CornerRadius::same((height / 2.0) as u8), color);
    }
}

fn pill(ui: &mut egui::Ui, text: &str, color: Color32) {
    egui::Frame::NONE
        .fill(color.gamma_multiply(0.16))
        .corner_radius(CornerRadius::same(6))
        .inner_margin(Margin::symmetric(7, 2))
        .show(ui, |ui| {
            ui.label(RichText::new(text).size(10.5).strong().color(color));
        });
}

fn section_title(ui: &mut egui::Ui, text: &str, help: &mut Option<&'static str>, help_text: &'static str) {
    ui.add_space(16.0);
    ui.horizontal(|ui| {
        ui.label(RichText::new(text).size(10.5).strong().color(fg_muted()));
        help_btn(ui, help, help_text);
    });
    ui.add_space(3.0);
}

/// Small "?" next to a Settings option; clicking it opens the help box.
fn help_btn(ui: &mut egui::Ui, open: &mut Option<&'static str>, text: &'static str) -> egui::Response {
    let resp = ui
        .add(
            egui::Label::new(RichText::new("?").size(11.0).strong().color(fg_muted()))
                .sense(egui::Sense::click()),
        )
        .on_hover_text("Click for details");
    if resp.clicked() {
        *open = if *open == Some(text) { None } else { Some(text) };
    }
    resp
}

impl eframe::App for UiApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        if self.ifaces_refresh.elapsed() >= Duration::from_millis(1500) {
            self.ifaces_refresh = std::time::Instant::now();
            self.ifaces = self.engine.ifaces.lock().unwrap().clone();
        }

        // Autostart at sign-in: ask winit to minimize the window on the first frame, so winit's
        // own window state stays in sync and a later tray click restores it on screen.
        if sys::take_startup_minimize() {
            let _ = sys::minimize_to_tray();
            ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(true));
        }
        // Requests from the engine's HTTP endpoint (`/api/show`, `/api/prompt`): the calling
        // thread only flags the request, the restore itself must run here on the UI thread.
        if sys::take_show_request() {
            sys::mark_window_shown();
            ctx.send_viewport_cmd(egui::ViewportCommand::Visible(true));
            ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(false));
            ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
        }

        let snap: State = self.engine.state.lock().unwrap().clone();
        // Open the main window in the middle of the screen on a normal launch.
        if self.center_once && sys::main_window_visible() && !sys::main_window_minimized() {
            if let Some(cmd) = egui::ViewportCommand::center_on_screen(ctx) {
                ctx.send_viewport_cmd(cmd);
                self.center_once = false;
            }
        }
        if snap.extension_focus_requested {
            // Also pulls the window out of the tray in case it was closed.
            sys::mark_window_shown();
            ctx.send_viewport_cmd(egui::ViewportCommand::Visible(true));
            ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(false));
            ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
            self.engine.state.lock().unwrap().extension_focus_requested = false;
        }
        let busy = snap.jobs.iter().any(|j| j.status.is_active() || j.status == Status::Queued)
            || snap.armed_for.is_some()
            || snap.session.is_some();

        let mut actions: Vec<UiAction> = Vec::new();

        // A link handed over by the Chrome extension opens TaKaDL's own "Add link" window.
        if self.add_dialog.is_none() {
            if let Some(p) = snap.pending_adds.first() {
                self.add_dialog = Some(AddDialog {
                    url: p.url.clone(),
                    name: p.filename.clone(),
                    folder: String::new(),
                    error: None,
                });
            }
        }

        // Tray icon commands: reopen the window, pause/resume everything or quit for real.
        let mut tray_cmds: Vec<sys::TrayCommand> = Vec::new();
        if let Some(rx) = &self.tray_rx {
            while let Ok(cmd) = rx.try_recv() {
                tray_cmds.push(cmd);
            }
        }
        for cmd in tray_cmds {
            match cmd {
                sys::TrayCommand::Show => {
                    // Restore through winit/egui viewport commands, never Win32 ShowWindow, so
                    // winit's window state and the restore position stay consistent.
                    sys::mark_window_shown();
                    ctx.send_viewport_cmd(egui::ViewportCommand::Visible(true));
                    ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(false));
                    ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
                }
                sys::TrayCommand::PauseAll => actions.push(UiAction::PauseAll),
                sys::TrayCommand::ResumeAll => actions.push(UiAction::StartAll),
                sys::TrayCommand::Exit => {
                    self.allow_close = true;
                    self.engine.save_now();
                    ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                }
            }
        }

        // Closing the window keeps the app alive: it is put away minimized in the tray (out of
        // the taskbar), so a click on the tray icon reopens it. "Exit" in the bottom bar (or
        // the tray menu) really quits.
        if ctx.input(|i| i.viewport().close_requested()) && !self.allow_close {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            // Minimized instead of hidden: a hidden window never repaints, which would freeze
            // the UI thread and spin its event loop at full speed. Minimizing through winit
            // (instead of Win32 ShowWindow) keeps its window state consistent, so restoring
            // from the tray always brings the window back at its old on-screen position.
            let _ = sys::minimize_to_tray();
            ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(true));
            let msg = if busy {
                "TaKaDL is in the tray and keeps downloading. Click the tray icon to reopen it, or use Exit App in the tray menu to quit."
            } else {
                "TaKaDL is in the tray. Click the tray icon to reopen it, or use Exit App in the tray menu to quit."
            };
            self.engine.state.lock().unwrap().set_notice(msg);
        }

        // ---------------- Header ----------------
        egui::TopBottomPanel::top("top")
            .frame(egui::Frame::NONE.fill(header_bg()).inner_margin(Margin::symmetric(18, 12)))
            .show(ctx, |ui| {
                let active = snap.jobs.iter().filter(|j| j.status.is_active()).count();
                let queued = snap.jobs.iter().filter(|j| j.status == Status::Queued).count();
                let completed = snap.jobs.iter().filter(|j| j.status == Status::Completed).count();
                let total_speed: u64 = snap.jobs.iter().filter(|j| j.status.is_active()).map(|j| j.speed).sum();
                let enabled_nets = self
                    .ifaces
                    .iter()
                    .filter(|i| !self.config.disabled_interfaces.contains(&i.name))
                    .count()
                    .max(if self.ifaces.is_empty() { 1 } else { 0 });

                ui.horizontal(|ui| {
                    // Application icon doubles as the header mark.
                    ui.add(
                        egui::Image::new((self.icon_tex.id(), egui::vec2(40.0, 40.0)))
                            .corner_radius(9.0),
                    );
                    ui.add_space(8.0);
                    ui.vertical(|ui| {
                        ui.label(RichText::new("TaKaDL").size(21.0).strong().color(fg()));
                        ui.label(
                            RichText::new(format!(
                                "{} active  ·  {} queued  ·  {} done  ·  {} network{}",
                                active,
                                queued,
                                completed,
                                enabled_nets,
                                if enabled_nets == 1 { "" } else { "s" }
                            ))
                            .size(11.5)
                            .color(fg_dim()),
                        );
                    });
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        let hint = if self.config.light_theme { "Switch to dark theme" } else { "Switch to light theme" };
                        if theme_toggle(ui, self.config.light_theme).on_hover_text(hint).clicked() {
                            self.config.light_theme = !self.config.light_theme;
                            LIGHT_THEME.store(self.config.light_theme, Ordering::Relaxed);
                            style(ctx);
                        }
                        if btn(ui, if self.settings_open { "Hide settings" } else { "Settings" }, BtnKind::Secondary, true).clicked() {
                            self.settings_open = !self.settings_open;
                        }
                        if btn(ui, "Pause all", BtnKind::Secondary, active > 0 || queued > 0).clicked() {
                            actions.push(UiAction::PauseAll);
                        }
                        if btn(ui, "Start all", BtnKind::Primary, snap.jobs.iter().any(|j| j.status != Status::Completed)).clicked() {
                            actions.push(UiAction::StartAll);
                        }
                        ui.add_space(8.0);
                        ui.vertical(|ui| {
                            ui.with_layout(Layout::right_to_left(Align::Min), |ui| {
                                ui.label(
                                    RichText::new(format_speed(total_speed))
                                        .size(17.0)
                                        .strong()
                                        .color(if total_speed > 0 { green() } else { fg_dim() }),
                                );
                            });
                            ui.with_layout(Layout::right_to_left(Align::Min), |ui| {
                                ui.label(RichText::new("TOTAL SPEED").size(10.0).color(fg_muted()));
                            });
                        });
                    });
                });
            });

        // ---------------- Bottom bar ----------------
        egui::TopBottomPanel::bottom("bottom")
            .frame(egui::Frame::NONE.fill(header_bg()).inner_margin(Margin::symmetric(18, 7)))
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    let color = if snap.notice_is_error { red() } else { fg_dim() };
                    let text = snap
                        .notice
                        .clone()
                        .unwrap_or_else(|| "Ready. Keep TaKaDL open or in the tray for scheduled downloads.".to_string());
                    ui.add(egui::Label::new(RichText::new(text).size(11.5).color(color)).truncate());
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if btn(ui, "Exit", BtnKind::Danger, true)
                            .on_hover_text("Quit TaKaDL completely, even if downloads or a schedule are active.")
                            .clicked()
                        {
                            self.allow_close = true;
                            self.engine.save_now();
                            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                        }
                        ui.label(RichText::new(format!("TaKaDL v{}  ·  github.com/Qaem-T/TaKaDL", APP_VERSION)).size(11.0).color(fg_muted()));
                        if sys::is_elevated() {
                            ui.label(RichText::new("Administrator").size(11.0).color(green()));
                        } else {
                            ui.label(RichText::new("Standard user").size(11.0).color(fg_muted()));
                        }
                    });
                });
            });

        // ---------------- Settings side panel ----------------
        if self.settings_open {
            egui::SidePanel::right("settings")
                .resizable(false)
                .exact_width(340.0)
                .frame(egui::Frame::NONE.fill(side_bg()).inner_margin(Margin::symmetric(16, 12)))
                .show(ctx, |ui| {
                    egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
                        ui.spacing_mut().item_spacing.y = 11.0;
                        section_title(ui, "GENERAL", &mut self.help_open, HELP_GENERAL);
                        ui.horizontal(|ui| {
                            ui.label(RichText::new("Download folder").size(12.5).color(fg_dim()));
                            help_btn(ui, &mut self.help_open, HELP_FOLDER);
                            // Label, field and button share one line so the row stays compact.
                            // 64px is reserved for the "Open" button plus the item spacing.
                            let w = (ui.available_width() - 64.0).max(90.0);
                            let resp = ui.add(
                                egui::TextEdit::singleline(&mut self.folder_input)
                                    .desired_width(w)
                                    .font(FontId::new(12.0, FontFamily::Proportional)),
                            );
                            if resp.changed() {
                                let t = self.folder_input.trim();
                                if !t.is_empty() {
                                    self.config.download_dir = PathBuf::from(t);
                                }
                            }
                            if btn(ui, "Open", BtnKind::Ghost, true).clicked() {
                                let _ = std::fs::create_dir_all(&self.config.download_dir);
                                actions.push(UiAction::Open(self.config.download_dir.clone(), false));
                            }
                        });

                        ui.add_space(4.0);
                        ui.horizontal(|ui| {
                            ui.label(RichText::new("Active downloads at once").size(12.5).color(fg_dim()));
                            help_btn(ui, &mut self.help_open, HELP_ACTIVE);
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                ui.add(egui::DragValue::new(&mut self.config.max_concurrent).range(1..=5));
                            });
                        });
                        ui.horizontal(|ui| {
                            ui.label(RichText::new("Connections per network").size(12.5).color(fg_dim()));
                            help_btn(ui, &mut self.help_open, HELP_CONN);
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                ui.add(egui::DragValue::new(&mut self.config.connections_per_network).range(1..=12));
                            });
                        });
                        ui.horizontal(|ui| {
                            ui.checkbox(&mut self.config.auto_start, RichText::new("Start new links automatically").size(12.5));
                            help_btn(ui, &mut self.help_open, HELP_AUTO_DL);
                        });
                        ui.horizontal(|ui| {
                            let resp = ui.checkbox(
                                &mut self.config.autostart,
                                RichText::new("Start with Windows (hidden in tray)").size(12.5),
                            );
                            help_btn(ui, &mut self.help_open, HELP_WIN);
                            if resp.changed() {
                                match sys::set_autostart_enabled(self.config.autostart) {
                                    Ok(()) => {
                                        let msg = if self.config.autostart {
                                            "TaKaDL will start hidden in the tray when you sign in to Windows."
                                        } else {
                                            "TaKaDL will no longer start with Windows."
                                        };
                                        self.engine.state.lock().unwrap().set_notice(msg);
                                    }
                                    Err(e) => {
                                        self.config.autostart = !self.config.autostart;
                                        self.engine
                                            .state
                                            .lock()
                                            .unwrap()
                                            .set_error(format!("Could not update Windows startup: {}", e));
                                    }
                                }
                            }
                        });

                        section_title(ui, "NETWORKS", &mut self.help_open, HELP_NETS);
                        if self.ifaces.is_empty() {
                            ui.label(RichText::new("No active adapter with a gateway was found. Falling back to the Windows default route.").size(11.5).color(amber()));
                        }
                        for iface in self.ifaces.clone() {
                            let mut enabled = !self.config.disabled_interfaces.contains(&iface.name);
                            egui::Frame::NONE
                                .fill(inset_bg())
                                .stroke(Stroke::new(1.0, border()))
                                .corner_radius(CornerRadius::same(9))
                                .inner_margin(Margin::symmetric(9, 6))
                                .show(ui, |ui| {
                                    ui.horizontal(|ui| {
                                        if ui.checkbox(&mut enabled, "").changed() {
                                            if enabled {
                                                self.config.disabled_interfaces.retain(|n| n != &iface.name);
                                            } else if !self.config.disabled_interfaces.contains(&iface.name) {
                                                self.config.disabled_interfaces.push(iface.name.clone());
                                            }
                                        }
                                        dot(ui, if enabled { green() } else { fg_muted() });
                                        ui.vertical(|ui| {
                                            ui.label(RichText::new(&iface.name).size(12.5).strong().color(if enabled { fg() } else { fg_muted() }));
                                            ui.label(RichText::new(format!("{}  ·  {}", iface.kind, iface.ip)).size(11.0).color(fg_dim()));
                                        });
                                    });
                                });
                            ui.add_space(4.0);
                        }
                        if btn(ui, "Refresh adapters", BtnKind::Ghost, true).clicked() {
                            self.engine.refresh_ifaces();
                            self.ifaces = self.engine.ifaces.lock().unwrap().clone();
                        }

                        section_title(ui, "CHROME EXTENSION", &mut self.help_open, HELP_EXT);
                        let ext_port = snap.extension_port;
                        let ext_online = snap
                            .extension_last_seen
                            .map(|t| (Local::now() - t).num_seconds() < 90)
                            .unwrap_or(false);
                        if ext_port == 0 {
                            ui.label(RichText::new("The extension bridge is not running.").size(11.5).color(amber()));
                        } else if ext_online {
                            ui.label(
                                RichText::new(format!("Connected to the extension on 127.0.0.1:{}.", ext_port))
                                    .size(11.5)
                                    .color(green()),
                            );
                        } else {
                            ui.label(
                                RichText::new(format!("Ready for the extension on 127.0.0.1:{}.", ext_port))
                                    .size(11.5)
                                    .color(fg_dim()),
                            );
                        }
                        ui.horizontal(|ui| {
                            if btn(ui, "Extension folder", BtnKind::Secondary, true).clicked() {
                                actions.push(UiAction::OpenExtensionFolder);
                            }
                            if btn(ui, "chrome://extensions", BtnKind::Secondary, true).clicked() {
                                actions.push(UiAction::OpenChromeExtensions);
                            }
                        });
                        if btn(ui, "Show the intro card again", BtnKind::Ghost, true).clicked() {
                            actions.push(UiAction::ShowExtensionIntro);
                        }

                        ui.add_space(8.0);
                        ui.horizontal(|ui| {
                            let arrow = if self.config.wake_open { "▼" } else { "▶" };
                            let header = egui::Button::new(
                                RichText::new(format!("{}  TIME", arrow))
                                    .size(10.5)
                                    .strong()
                                    .color(fg_muted()),
                            )
                            .frame(false);
                            if ui.add(header).clicked() {
                                self.config.wake_open = !self.config.wake_open;
                            }
                            help_btn(ui, &mut self.help_open, HELP_TIME);
                        });
                        if self.config.wake_open {
                            ui.add_space(3.0);
                            // A grid keeps the label and its select boxes in two fixed columns,
                            // so Date, Start, End and After finishing all line up and every box
                            // starts at the same x with the same gap after the text.
                            egui::Grid::new("time_settings_grid")
                                .num_columns(3)
                                .spacing([16.0, 10.0])
                                .show(ui, |ui| {
                                    ui.label(RichText::new("Date").size(12.0).color(fg_dim()));
                                    ui.horizontal(|ui| {
                                        ui.spacing_mut().item_spacing.x = 6.0;
                                        egui::ComboBox::from_id_salt("schedule_mode")
                                            .selected_text(if self.config.sched_daily { "Every day" } else { "Date" })
                                            .width(80.0)
                                            .show_ui(ui, |ui| {
                                                ui.selectable_value(&mut self.config.sched_daily, false, "Date");
                                                ui.selectable_value(&mut self.config.sched_daily, true, "Every day");
                                            });
                                        ui.add_enabled(
                                            !self.config.sched_daily,
                                            egui::TextEdit::singleline(&mut self.config.sched_date)
                                                .desired_width(80.0)
                                                .font(FontId::new(12.5, FontFamily::Monospace)),
                                        );
                                    });
                                    help_btn(ui, &mut self.help_open, HELP_DATE);
                                    ui.end_row();

                                    ui.label(RichText::new("Start").size(12.0).color(fg_dim()));
                                    time_controls(ui, "sched_start", &mut self.config.sched_start);
                                    help_btn(ui, &mut self.help_open, HELP_START);
                                    ui.end_row();

                                    ui.label(RichText::new("End").size(12.0).color(fg_dim()));
                                    time_controls(ui, "sched_end", &mut self.config.sched_end);
                                    help_btn(ui, &mut self.help_open, HELP_END);
                                    ui.end_row();

                                    ui.label(RichText::new("After finishing").size(12.0).color(fg_dim()));
                                    egui::ComboBox::from_id_salt("power_action")
                                        .selected_text(self.config.power_action.label())
                                        .show_ui(ui, |ui| {
                                            for a in [PowerAction::None, PowerAction::Sleep, PowerAction::Shutdown, PowerAction::Hibernate] {
                                                ui.selectable_value(&mut self.config.power_action, a, a.label());
                                            }
                                        });
                                    help_btn(ui, &mut self.help_open, HELP_POWER);
                                    ui.end_row();
                                });
                            ui.add_space(4.0);
                            ui.horizontal(|ui| {
                                if btn(ui, "Start", BtnKind::Primary, true).clicked() {
                                    match self.parse_schedule() {
                                        Ok((when, end_at, daily)) => {
                                            actions.push(UiAction::Arm(when, end_at, self.config.power_action, daily));
                                        }
                                        Err(e) => self.sched_error = Some(e),
                                    }
                                }
                                if btn(
                                    ui,
                                    "Stop",
                                    BtnKind::Secondary,
                                    snap.armed_for.is_some() || snap.session.is_some(),
                                )
                                .clicked()
                                {
                                    actions.push(UiAction::Disarm);
                                }
                            });
                            if let Some(armed) = snap.armed_for {
                                let remain = (armed - Local::now()).num_seconds().max(0) as u64;
                                let until = snap
                                    .armed_end
                                    .map(|e| format!("  ·  until {}", e.format("%Y-%m-%d %H:%M")))
                                    .unwrap_or_default();
                                ui.label(
                                    RichText::new(format!(
                                        "Armed for {}{}  (in {})",
                                        armed.format("%Y-%m-%d %H:%M"),
                                        until,
                                        format_duration(remain)
                                    ))
                                    .size(11.5)
                                    .color(green()),
                                );
                            }
                            if let Some(session) = &snap.session {
                                let end = session
                                    .end_at
                                    .map(|e| format!("  ·  stop time {}", e.format("%H:%M")))
                                    .unwrap_or_default();
                                ui.label(
                                    RichText::new(format!(
                                        "Session running since {}  ·  power action: {}{}",
                                        session.started.format("%H:%M:%S"),
                                        session.action.label(),
                                        end
                                    ))
                                    .size(11.5)
                                    .color(amber()),
                                );
                            }
                            if let Some(err) = &self.sched_error {
                                ui.label(RichText::new(err).size(11.5).color(red()));
                            }
                        }
                        ui.add_space(14.0);
                    });
                });
        }

        // Small help box opened by the "?" buttons in Settings.
        if let Some(text) = self.help_open {
            let mut open = true;
            egui::Window::new("Help")
                .collapsible(false)
                .resizable(false)
                .default_width(300.0)
                .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
                .open(&mut open)
                .show(ctx, |ui| {
                    ui.label(RichText::new(text).size(12.0).color(fg()));
                });
            if !open {
                self.help_open = None;
            }
        }

        // ---------------- Central area ----------------
        egui::CentralPanel::default()
            .frame(egui::Frame::NONE.fill(bg()).inner_margin(Margin::symmetric(18, 12)))
            .show(ctx, |ui| {
                if !self.config.extension_prompt_seen {
                    let port = snap.extension_port;
                    egui::Frame::NONE
                        .fill(card())
                        .stroke(Stroke::new(1.0, accent().gamma_multiply(0.55)))
                        .corner_radius(CornerRadius::same(14))
                        .inner_margin(Margin::symmetric(14, 12))
                        .show(ui, |ui| {
                            ui.horizontal(|ui| {
                                ui.label(RichText::new("Download from Chrome too").size(14.0).strong().color(fg()));
                                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                    if btn(ui, "Later", BtnKind::Ghost, true).clicked() {
                                        actions.push(UiAction::DismissExtensionIntro);
                                    }
                                });
                            });
                            ui.add_space(2.0);
                            ui.label(
                                RichText::new("Install the TaKaDL Chrome extension. When you click a download link in Chrome, a small window opens and sends it here in one click.")
                                    .size(11.5)
                                    .color(fg_dim()),
                            );
                            ui.add_space(6.0);
                            ui.horizontal(|ui| {
                                if btn(ui, "Show extension folder", BtnKind::Secondary, true).clicked() {
                                    actions.push(UiAction::OpenExtensionFolder);
                                }
                                if btn(ui, "Open chrome://extensions", BtnKind::Secondary, true).clicked() {
                                    actions.push(UiAction::OpenChromeExtensions);
                                }
                                if btn(ui, "Don't show again", BtnKind::Ghost, true).clicked() {
                                    actions.push(UiAction::DismissExtensionIntro);
                                }
                            });
                            ui.add_space(4.0);
                            ui.label(
                                RichText::new("In Chrome: open chrome://extensions, turn on Developer mode, click Load unpacked and pick the extension folder. After that, download links you click in Chrome can be sent to TaKaDL.")
                                    .size(11.0)
                                    .color(fg_muted()),
                            );
                            if port != 0 {
                                ui.label(
                                    RichText::new(format!("TaKaDL is listening for the extension on 127.0.0.1:{}.", port))
                                        .size(11.0)
                                        .color(fg_muted()),
                                );
                            }
                        });
                    ui.add_space(10.0);
                }
                egui::Frame::NONE
                    .fill(card())
                    .stroke(Stroke::new(1.0, border()))
                    .corner_radius(CornerRadius::same(14))
                    .inner_margin(Margin::symmetric(14, 12))
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.label(RichText::new("Add links").size(14.0).strong().color(fg()));
                        });
                        ui.add_space(4.0);
                        egui::Frame::NONE
                            .fill(input_bg())
                            .stroke(Stroke::new(1.0, input_stroke()))
                            .corner_radius(CornerRadius::same(10))
                            .inner_margin(Margin::symmetric(10, 8))
                            .show(ui, |ui| {
                                ui.add(
                                    egui::TextEdit::multiline(&mut self.input)
                                        .hint_text("Link:")
                                        .desired_rows(3)
                                        .desired_width(f32::INFINITY)
                                        .frame(false),
                                );
                            });
                        ui.add_space(6.0);
                        let count = extract_links(&self.input).len();
                        ui.horizontal(|ui| {
                            if btn(ui, "Download now", BtnKind::Secondary, count > 0).clicked() {
                                actions.push(UiAction::AddLinks(std::mem::take(&mut self.input), true));
                            }
                            let label = if count > 1 {
                                format!("Add all links ({})", count)
                            } else {
                                "Add link".to_string()
                            };
                            if btn(ui, &label, BtnKind::Primary, count > 0).clicked() {
                                actions.push(UiAction::AddLinks(std::mem::take(&mut self.input), false));
                            }
                            if btn(ui, "Clear", BtnKind::Ghost, !self.input.is_empty()).clicked() {
                                self.input.clear();
                            }
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                let folder = self.config.download_dir.clone();
                                let hint = folder.display().to_string();
                                if btn(ui, "Change folder", BtnKind::Secondary, true)
                                    .on_hover_text(format!("Download folder: {}", hint))
                                    .clicked()
                                {
                                    if let Some(picked) = sys::pick_folder(&self.config.download_dir) {
                                        let _ = std::fs::create_dir_all(&picked);
                                        self.config.download_dir = picked.clone();
                                        self.folder_input = picked.to_string_lossy().to_string();
                                    }
                                }
                                let name = folder
                                    .file_name()
                                    .map(|n| n.to_string_lossy().to_string())
                                    .unwrap_or_else(|| folder.display().to_string());
                                ui.add(
                                    egui::Label::new(RichText::new(format!("Folder: {}", name)).size(11.5).color(fg_dim()))
                                        .truncate(),
                                )
                                .on_hover_text(hint);
                            });
                        });
                    });

                ui.add_space(10.0);
                egui::ScrollArea::vertical()
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        if snap.jobs.is_empty() {
                            empty_state(ui);
                        } else {
                            for job in &snap.jobs {
                                draw_job(ui, job, &mut actions);
                                ui.add_space(8.0);
                            }
                            ui.add_space(6.0);
                        }
                    });
            });

        if let Some(id) = self.details_job {
            if let Some(job) = snap.jobs.iter().find(|j| j.id == id) {
                let mut open = true;
                egui::Window::new("File details")
                    .collapsible(false)
                    .resizable(false)
                    .default_width(430.0)
                    .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
                    .open(&mut open)
                    .show(ctx, |ui| {
                        details_body(ui, job);
                        ui.add_space(10.0);
                        ui.horizontal(|ui| {
                            if btn(ui, "Close", BtnKind::Secondary, true).clicked() {
                                self.details_job = None;
                            }
                            if let Some(p) = &job.final_path {
                                if job.status == Status::Completed && btn(ui, "Open", BtnKind::Primary, true).clicked() {
                                    actions.push(UiAction::Open(p.clone(), true));
                                }
                            }
                        });
                    });
                if !open {
                    self.details_job = None;
                }
            } else {
                self.details_job = None;
            }
        }

        if self.add_dialog.is_some() {
            self.add_link_window(ctx, &mut actions);
        }

        if self.config != self.last_sent_config {
            self.last_sent_config = self.config.clone();
            actions.push(UiAction::SetConfig(self.config.clone()));
        }
        for a in actions {
            self.apply(a, ctx);
        }
        // Repaint cadence follows the real window state: in the tray (minimized) a slow tick is
        // enough, and a hidden window must not be scheduled at all - the paint would never be
        // delivered and the event loop would poll at full speed instead of sleeping.
        if sys::main_window_visible() {
            let ms = if busy { 200 } else { 5000 };
            let ms = if sys::main_window_minimized() { ms.max(1000) } else { ms };
            ctx.request_repaint_after(Duration::from_millis(ms));
        }
    }
}

fn fmt_local(ts: i64) -> String {
    match Local.timestamp_opt(ts, 0).single() {
        Some(dt) => dt.format("%Y-%m-%d %H:%M").to_string(),
        None => "-".to_string(),
    }
}

fn details_body(ui: &mut egui::Ui, job: &Job) {
    let file_type = PathBuf::from(&job.filename)
        .extension()
        .and_then(|e| e.to_str())
        .map(|e| e.to_ascii_uppercase())
        .unwrap_or_else(|| "-".to_string());
    let size = job.total.map(format_bytes).unwrap_or_else(|| "Unknown".to_string());
    let finished = job.completed_at.map(fmt_local).unwrap_or_else(|| "-".to_string());
    let folder = job
        .save_dir
        .clone()
        .or_else(|| job.final_path.as_ref().and_then(|p| p.parent().map(|x| x.to_path_buf())))
        .map(|d| d.display().to_string())
        .unwrap_or_else(|| "(main download folder)".to_string());
    let full_path = job
        .final_path
        .as_ref()
        .map(|p| p.display().to_string())
        .unwrap_or_else(|| "Not saved yet".to_string());

    egui::Grid::new("job_details_grid")
        .num_columns(2)
        .spacing([14.0, 6.0])
        .show(ui, |ui| {
            let rows: [(&str, String); 10] = [
                ("Name", job.filename.clone()),
                ("Type", file_type),
                ("Size", size),
                ("Status", job.status.label().to_string()),
                ("Added to queue", fmt_local(job.added_at)),
                ("Finished", finished),
                ("Downloaded", format_bytes(job.downloaded)),
                ("Folder", folder),
                ("Full path", full_path),
                ("Link", job.url.clone()),
            ];
            for (k, v) in rows {
                ui.label(RichText::new(k).size(11.5).color(fg_muted()));
                ui.add(egui::Label::new(RichText::new(v).size(12.0).color(fg())).wrap());
                ui.end_row();
            }
        });
    if let Status::Error(e) = &job.status {
        ui.add_space(6.0);
        ui.label(RichText::new(e).size(11.5).color(red()));
    }
}

fn empty_state(ui: &mut egui::Ui) {
    ui.add_space(70.0);
    ui.vertical_centered(|ui| {
        let (rect, _) = ui.allocate_exact_size(egui::vec2(74.0, 74.0), egui::Sense::hover());
        let painter = ui.painter();
        painter.circle_filled(rect.center(), 36.0, empty_circle_fill());
        painter.circle_stroke(rect.center(), 36.0, Stroke::new(1.5, empty_circle_stroke()));
        let c = rect.center();
        painter.line_segment([c + egui::vec2(0.0, -17.0), c + egui::vec2(0.0, 15.0)], Stroke::new(4.0, accent()));
        painter.line_segment([c + egui::vec2(-11.0, 4.0), c + egui::vec2(0.0, 16.0)], Stroke::new(4.0, accent()));
        painter.line_segment([c + egui::vec2(11.0, 4.0), c + egui::vec2(0.0, 16.0)], Stroke::new(4.0, accent()));
        ui.add_space(14.0);
        ui.label(RichText::new("No downloads yet").size(17.0).strong().color(fg()));
        ui.add_space(2.0);
        ui.label(RichText::new("Paste your links above and press Add link. They will be split into parts and downloaded across every enabled network.").size(12.0).color(fg_dim()));
    });
}

fn draw_job(ui: &mut egui::Ui, job: &Job, actions: &mut Vec<UiAction>) {
    let sc = status_color(&job.status);
    egui::Frame::NONE
        .fill(card())
        .stroke(Stroke::new(1.0, border()))
        .corner_radius(CornerRadius::same(14))
        .inner_margin(Margin::symmetric(16, 12))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                dot(ui, sc);
                let name_w = (ui.available_width() - 340.0).max(70.0);
                ui.allocate_ui_with_layout(
                    egui::vec2(name_w, 20.0),
                    Layout::left_to_right(Align::Center),
                    |ui| {
                        ui.set_max_width(name_w);
                        ui.add(
                            egui::Label::new(RichText::new(&job.filename).size(14.5).strong().color(fg()))
                                .truncate(),
                        )
                        .on_hover_text(&job.filename);
                    },
                );
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if btn(ui, "Remove", BtnKind::Danger, true).clicked() {
                        actions.push(UiAction::Remove(job.id));
                    }
                    // Time queue toggle for any unfinished job: while a file is in the
                    // Time queue the button reads "Remove from Time queue".
                    if job.status != Status::Completed {
                        if job.time_queue {
                            if btn(ui, "Remove from Time queue", BtnKind::Ghost, true)
                                .on_hover_text("Stop this download from running in the Time window.")
                                .clicked()
                            {
                                actions.push(UiAction::UnscheduleFromTime(job.id));
                            }
                        } else if !job.status.is_active() {
                            if btn(ui, "Add to Time queue", BtnKind::Secondary, true)
                                .on_hover_text("Download this file only during the scheduled Time window.")
                                .clicked()
                            {
                                actions.push(UiAction::ScheduleInTime(job.id));
                            }
                        }
                    }
                    match &job.status {
                        Status::Completed => {
                            if let Some(p) = &job.final_path {
                                if btn(ui, "Open folder", BtnKind::Ghost, true).clicked() {
                                    if let Some(parent) = p.parent() {
                                        actions.push(UiAction::Open(parent.to_path_buf(), false));
                                    }
                                }
                                if btn(ui, "Open", BtnKind::Secondary, true).clicked() {
                                    actions.push(UiAction::Open(p.clone(), true));
                                }
                            }
                        }
                        Status::Queued | Status::Probing | Status::Downloading => {
                            if btn(ui, "Pause", BtnKind::Secondary, true).clicked() {
                                actions.push(UiAction::Pause(job.id));
                            }
                        }
                        Status::Paused | Status::Error(_) => {
                            if btn(ui, "Resume", BtnKind::Secondary, true).clicked() {
                                actions.push(UiAction::Resume(job.id));
                            }
                        }
                    }
                    if btn(ui, "Details", BtnKind::Ghost, true)
                        .on_hover_text("Show size, dates, type and full file name.")
                        .clicked()
                    {
                        actions.push(UiAction::ShowDetails(job.id));
                    }
                });
            });
            ui.add_space(7.0);
            let total = job.total.unwrap_or(0);
            let downloaded = if job.status == Status::Completed { total.max(job.downloaded) } else { job.downloaded.min(if total > 0 { total } else { job.downloaded }) };
            let frac = if total > 0 { downloaded as f32 / total as f32 } else if job.status == Status::Completed { 1.0 } else { 0.0 };
            let bar_color = match job.status {
                Status::Completed => green(),
                Status::Error(_) => red(),
                Status::Paused => fg_muted(),
                Status::Probing => amber(),
                _ => accent(),
            };
            progress_bar(ui, frac, bar_color, 8.0);
            ui.add_space(7.0);
            ui.horizontal(|ui| {
                pill(ui, job.status.label(), sc);
                if job.time_queue && job.status != Status::Completed && !job.status.is_active() {
                    pill(ui, "TIME QUEUE", accent());
                }
                let mut meta = String::new();
                if total > 0 {
                    meta.push_str(&format!(
                        "{} / {}  ·  {:.1}%",
                        format_bytes(downloaded),
                        format_bytes(total),
                        (downloaded as f64 / total as f64 * 100.0).min(100.0)
                    ));
                } else if job.status.is_active() {
                    meta.push_str(&format!("{} received", format_bytes(downloaded)));
                } else {
                    meta.push_str("Waiting for server info");
                }
                if job.status.is_active() && job.speed > 0 {
                    meta.push_str(&format!("  ·  {}", format_speed(job.speed)));
                    if total > downloaded {
                        meta.push_str(&format!("  ·  ETA {}", format_duration((total - downloaded) / job.speed)));
                    }
                }
                if job.active_conns > 0 {
                    meta.push_str(&format!("  ·  {} connection{}", job.active_conns, if job.active_conns == 1 { "" } else { "s" }));
                }
                if job.range_supported && job.total.is_some() && job.status != Status::Completed {
                    meta.push_str("  ·  multi-part");
                }
                ui.label(RichText::new(meta).size(11.5).color(fg_dim()));
            });
            if let Status::Error(e) = &job.status {
                ui.add_space(4.0);
                ui.label(RichText::new(e).size(11.5).color(red()));
            }
        });
}
