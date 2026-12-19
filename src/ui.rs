use crate::engine::Engine;
use crate::model::*;
use crate::sys;
use chrono::{DateTime, Local, NaiveDateTime, TimeZone};
use eframe::egui;
use egui::{Align, Color32, CornerRadius, FontFamily, FontId, Layout, Margin, RichText, Stroke, TextStyle};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

const BG: Color32 = Color32::from_rgb(13, 16, 22);
const CARD: Color32 = Color32::from_rgb(22, 27, 36);
const BORDER: Color32 = Color32::from_rgb(36, 44, 58);
const INPUT_BG: Color32 = Color32::from_rgb(15, 19, 26);
const ACCENT: Color32 = Color32::from_rgb(98, 134, 255);
const GREEN: Color32 = Color32::from_rgb(61, 220, 151);
const AMBER: Color32 = Color32::from_rgb(246, 190, 84);
const RED: Color32 = Color32::from_rgb(255, 107, 107);
const TEXT: Color32 = Color32::from_rgb(232, 236, 244);
const TEXT_DIM: Color32 = Color32::from_rgb(147, 160, 180);
const TEXT_MUTED: Color32 = Color32::from_rgb(102, 112, 133);

#[derive(Clone)]
enum UiAction {
    AddLinks(String),
    StartAll,
    PauseAll,
    Pause(u64),
    Resume(u64),
    Remove(u64),
    Open(PathBuf, bool),
    Arm(DateTime<Local>, PowerAction, Option<u32>),
    Disarm,
    StartNow(PowerAction, Option<u32>),
    CancelSession,
    SetConfig(Config),
    RelaunchAdmin,
}

#[derive(Clone, Copy, PartialEq)]
enum BtnKind {
    Primary,
    Secondary,
    Ghost,
    Danger,
}

pub struct UiApp {
    engine: Arc<Engine>,
    input: String,
    settings_open: bool,
    sched_date: String,
    sched_time: String,
    power_action: PowerAction,
    limit_enabled: bool,
    limit_minutes: u32,
    sched_error: Option<String>,
    allow_close: bool,
    ifaces: Vec<sys::NetInterface>,
    ifaces_refresh: std::time::Instant,
    config: Config,
    folder_input: String,
    last_sent_config: Config,
}

impl UiApp {
    pub fn new(cc: &eframe::CreationContext<'_>, engine: Arc<Engine>) -> Self {
        style(&cc.egui_ctx);
        let now = Local::now();
        let tomorrow = now + chrono::Duration::days(1);
        let ifaces = engine.ifaces.lock().unwrap().clone();
        let config = engine.state.lock().unwrap().config.clone();
        let folder_input = config.download_dir.to_string_lossy().to_string();
        UiApp {
            engine,
            input: String::new(),
            settings_open: true,
            sched_date: tomorrow.format("%Y-%m-%d").to_string(),
            sched_time: "02:00".to_string(),
            power_action: PowerAction::Sleep,
            limit_enabled: false,
            limit_minutes: 120,
            sched_error: None,
            allow_close: false,
            ifaces,
            ifaces_refresh: std::time::Instant::now(),
            last_sent_config: config.clone(),
            config,
            folder_input,
        }
    }

    fn parse_schedule(&self) -> Result<DateTime<Local>, String> {
        let raw = format!("{} {}", self.sched_date.trim(), self.sched_time.trim());
        let naive = NaiveDateTime::parse_from_str(&raw, "%Y-%m-%d %H:%M")
            .map_err(|_| "Use date YYYY-MM-DD and time HH:MM (24-hour), e.g. 2026-12-20 02:00.".to_string())?;
        let local = Local
            .from_local_datetime(&naive)
            .single()
            .ok_or_else(|| "That local time is invalid or ambiguous. Pick another time.".to_string())?;
        if local <= Local::now() + chrono::Duration::seconds(2) {
            return Err("Choose a time in the future.".to_string());
        }
        Ok(local)
    }

    fn apply(&mut self, a: UiAction, ctx: &egui::Context) {
        match a {
            UiAction::AddLinks(text) => {
                let n = self.engine.add_links(&text);
                if n == 0 {
                    self.engine.state.lock().unwrap().set_error("No valid http(s) links found in the pasted text.");
                }
            }
            UiAction::StartAll => self.engine.start_all(),
            UiAction::PauseAll => self.engine.pause_all(),
            UiAction::Pause(id) => self.engine.pause_job(id),
            UiAction::Resume(id) => self.engine.resume_job(id),
            UiAction::Remove(id) => self.engine.remove_job(id),
            UiAction::Open(path, select) => {
                if select {
                    let _ = std::process::Command::new("explorer").arg(format!("/select,\"{}\"", path.display())).spawn();
                } else {
                    let _ = std::process::Command::new("explorer").arg(&path).spawn();
                }
            }
            UiAction::Arm(when, action, limit) => match self.engine.arm_schedule(when, action, limit) {
                Ok(()) => self.sched_error = None,
                Err(e) => self.sched_error = Some(e),
            },
            UiAction::Disarm => {
                self.engine.disarm_schedule();
                self.sched_error = None;
            }
            UiAction::StartNow(action, limit) => self.engine.start_now(action, limit),
            UiAction::CancelSession => self.engine.cancel_session(),
            UiAction::SetConfig(cfg) => self.engine.set_config(cfg),
            UiAction::RelaunchAdmin => {
                if let Ok(exe) = std::env::current_exe() {
                    let ps = format!(
                        "Start-Process -FilePath '{}' -Verb RunAs",
                        exe.to_string_lossy().replace('\'', "''")
                    );
                    let _ = std::process::Command::new("powershell")
                        .args(["-NoProfile", "-WindowStyle", "Hidden", "-Command", &ps])
                        .spawn();
                    self.allow_close = true;
                    self.engine.save_now();
                    ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                }
            }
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

    let mut v = egui::Visuals::dark();
    v.override_text_color = Some(TEXT);
    v.panel_fill = BG;
    v.window_fill = BG;
    v.extreme_bg_color = INPUT_BG;
    v.faint_bg_color = CARD;
    v.code_bg_color = CARD;
    v.hyperlink_color = ACCENT;
    v.window_stroke = Stroke::new(1.0, BORDER);
    v.window_corner_radius = CornerRadius::same(14);
    v.selection = egui::style::Selection {
        bg_fill: Color32::from_rgba_unmultiplied(98, 134, 255, 90),
        stroke: Stroke::new(1.0, ACCENT),
    };
    v.widgets.noninteractive.bg_fill = CARD;
    v.widgets.noninteractive.weak_bg_fill = CARD;
    v.widgets.noninteractive.bg_stroke = Stroke::new(1.0, BORDER);
    v.widgets.noninteractive.fg_stroke = Stroke::new(1.0, TEXT);
    v.widgets.inactive.bg_fill = Color32::from_rgb(33, 41, 55);
    v.widgets.inactive.weak_bg_fill = Color32::from_rgb(33, 41, 55);
    v.widgets.inactive.bg_stroke = Stroke::new(1.0, Color32::from_rgb(48, 58, 76));
    v.widgets.inactive.fg_stroke = Stroke::new(1.0, TEXT);
    v.widgets.hovered.bg_fill = Color32::from_rgb(44, 55, 74);
    v.widgets.hovered.weak_bg_fill = Color32::from_rgb(44, 55, 74);
    v.widgets.hovered.bg_stroke = Stroke::new(1.0, ACCENT);
    v.widgets.hovered.fg_stroke = Stroke::new(1.0, Color32::WHITE);
    v.widgets.active.bg_fill = ACCENT.gamma_multiply(0.8);
    v.widgets.active.weak_bg_fill = ACCENT.gamma_multiply(0.8);
    v.widgets.active.bg_stroke = Stroke::new(1.0, ACCENT);
    v.widgets.active.fg_stroke = Stroke::new(1.0, Color32::WHITE);
    v.widgets.open.bg_fill = Color32::from_rgb(44, 55, 74);
    v.widgets.open.weak_bg_fill = Color32::from_rgb(44, 55, 74);
    ctx.set_visuals(v);
}

fn btn(ui: &mut egui::Ui, label: &str, kind: BtnKind, enabled: bool) -> egui::Response {
    let (fill, stroke, text) = match kind {
        BtnKind::Primary => (ACCENT, ACCENT, Color32::WHITE),
        BtnKind::Secondary => (Color32::from_rgb(34, 42, 56), Color32::from_rgb(54, 65, 84), TEXT),
        BtnKind::Ghost => (Color32::TRANSPARENT, Color32::TRANSPARENT, TEXT_DIM),
        BtnKind::Danger => (Color32::TRANSPARENT, Color32::TRANSPARENT, RED),
    };
    let b = egui::Button::new(RichText::new(label).size(12.5).color(text))
        .fill(fill)
        .stroke(Stroke::new(1.0, stroke))
        .corner_radius(CornerRadius::same(8))
        .min_size(egui::vec2(0.0, 28.0));
    ui.add_enabled(enabled, b)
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

fn status_color(s: &Status) -> Color32 {
    match s {
        Status::Queued => TEXT_DIM,
        Status::Probing => AMBER,
        Status::Downloading => ACCENT,
        Status::Paused => TEXT_MUTED,
        Status::Completed => GREEN,
        Status::Error(_) => RED,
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
    painter.rect_filled(rect, CornerRadius::same((height / 2.0) as u8), Color32::from_rgb(32, 39, 52));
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

fn section_title(ui: &mut egui::Ui, text: &str) {
    ui.add_space(8.0);
    ui.label(RichText::new(text).size(10.5).strong().color(TEXT_MUTED));
    ui.add_space(1.0);
}

impl eframe::App for UiApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        if self.ifaces_refresh.elapsed() >= Duration::from_millis(1500) {
            self.ifaces_refresh = std::time::Instant::now();
            self.ifaces = self.engine.ifaces.lock().unwrap().clone();
        }

        let snap: State = self.engine.state.lock().unwrap().clone();
        let busy = snap.jobs.iter().any(|j| j.status.is_active() || j.status == Status::Queued)
            || snap.armed_for.is_some()
            || snap.session.is_some();

        // Closing the window while busy minimizes it instead of killing active downloads
        // or an armed wake timer. "Exit" in the header really quits.
        if ctx.input(|i| i.viewport().close_requested()) && !self.allow_close && busy {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(true));
            self.engine
                .state
                .lock()
                .unwrap()
                .set_notice("TaKaDL keeps running in the taskbar while downloads or the wake timer are active. Use Exit to quit.");
        }

        let mut actions: Vec<UiAction> = Vec::new();

        // ---------------- Header ----------------
        egui::TopBottomPanel::top("top")
            .frame(egui::Frame::NONE.fill(Color32::from_rgb(16, 20, 28)).inner_margin(Margin::symmetric(18, 12)))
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
                    let (rect, _) = ui.allocate_exact_size(egui::vec2(40.0, 40.0), egui::Sense::hover());
                    let painter = ui.painter();
                    painter.rect_filled(rect, CornerRadius::same(12), ACCENT);
                    let c = rect.center();
                    painter.line_segment([c + egui::vec2(0.0, -10.0), c + egui::vec2(0.0, 9.0)], Stroke::new(3.2, Color32::WHITE));
                    painter.line_segment([c + egui::vec2(-6.5, 3.0), c + egui::vec2(0.0, 9.5)], Stroke::new(3.2, Color32::WHITE));
                    painter.line_segment([c + egui::vec2(6.5, 3.0), c + egui::vec2(0.0, 9.5)], Stroke::new(3.2, Color32::WHITE));
                    ui.add_space(8.0);
                    ui.vertical(|ui| {
                        ui.label(RichText::new("TaKaDL").size(21.0).strong().color(TEXT));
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
                            .color(TEXT_DIM),
                        );
                    });
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if btn(ui, "Exit", BtnKind::Ghost, true).clicked() {
                            self.allow_close = true;
                            self.engine.save_now();
                            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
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
                                        .color(if total_speed > 0 { GREEN } else { TEXT_DIM }),
                                );
                            });
                            ui.with_layout(Layout::right_to_left(Align::Min), |ui| {
                                ui.label(RichText::new("TOTAL SPEED").size(10.0).color(TEXT_MUTED));
                            });
                        });
                    });
                });
            });

        // ---------------- Bottom bar ----------------
        egui::TopBottomPanel::bottom("bottom")
            .frame(egui::Frame::NONE.fill(Color32::from_rgb(16, 20, 28)).inner_margin(Margin::symmetric(18, 7)))
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    let color = if snap.notice_is_error { RED } else { TEXT_DIM };
                    let text = snap
                        .notice
                        .clone()
                        .unwrap_or_else(|| "Ready. Keep TaKaDL open or minimized for scheduled downloads.".to_string());
                    ui.add(egui::Label::new(RichText::new(text).size(11.5).color(color)).truncate());
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.label(RichText::new(format!("TaKaDL v{}  ·  github.com/Qaem-T/TaKaDL", APP_VERSION)).size(11.0).color(TEXT_MUTED));
                        if sys::is_elevated() {
                            ui.label(RichText::new("Administrator").size(11.0).color(GREEN));
                        } else {
                            ui.label(RichText::new("Standard user").size(11.0).color(TEXT_MUTED));
                        }
                    });
                });
            });

        // ---------------- Settings side panel ----------------
        if self.settings_open {
            egui::SidePanel::right("settings")
                .resizable(false)
                .exact_width(340.0)
                .frame(egui::Frame::NONE.fill(Color32::from_rgb(15, 19, 26)).inner_margin(Margin::symmetric(16, 12)))
                .show(ctx, |ui| {
                    egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
                        ui.spacing_mut().item_spacing.y = 5.0;
                        section_title(ui, "GENERAL");
                        ui.label(RichText::new("Download folder").size(12.0).color(TEXT_DIM));
                        ui.horizontal(|ui| {
                            let w = (ui.available_width() - 58.0).max(120.0);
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
                        ui.label(RichText::new("New downloads are saved here. Existing items keep their path.").size(11.0).color(TEXT_MUTED));

                        ui.add_space(4.0);
                        ui.horizontal(|ui| {
                            ui.label(RichText::new("Active downloads at once").size(12.5).color(TEXT_DIM));
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                ui.add(egui::DragValue::new(&mut self.config.max_concurrent).range(1..=5));
                            });
                        });
                        ui.horizontal(|ui| {
                            ui.label(RichText::new("Connections per network").size(12.5).color(TEXT_DIM));
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                ui.add(egui::DragValue::new(&mut self.config.connections_per_network).range(1..=12));
                            });
                        });
                        ui.checkbox(&mut self.config.auto_start, RichText::new("Start new links automatically").size(12.5));
                        ui.label(
                            RichText::new("Each enabled adapter gets its own connections; parts are shared across all of them, so faster links take more work.")
                                .size(11.0)
                                .color(TEXT_MUTED),
                        );

                        section_title(ui, "NETWORKS");
                        if self.ifaces.is_empty() {
                            ui.label(RichText::new("No active adapter with a gateway was found. Falling back to the Windows default route.").size(11.5).color(AMBER));
                        }
                        for iface in self.ifaces.clone() {
                            let mut enabled = !self.config.disabled_interfaces.contains(&iface.name);
                            egui::Frame::NONE
                                .fill(Color32::from_rgb(21, 26, 35))
                                .stroke(Stroke::new(1.0, BORDER))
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
                                        dot(ui, if enabled { GREEN } else { TEXT_MUTED });
                                        ui.vertical(|ui| {
                                            ui.label(RichText::new(&iface.name).size(12.5).strong().color(if enabled { TEXT } else { TEXT_MUTED }));
                                            ui.label(RichText::new(format!("{}  ·  {}", iface.kind, iface.ip)).size(11.0).color(TEXT_DIM));
                                        });
                                    });
                                });
                            ui.add_space(4.0);
                        }
                        if btn(ui, "Refresh adapters", BtnKind::Ghost, true).clicked() {
                            self.engine.refresh_ifaces();
                            self.ifaces = self.engine.ifaces.lock().unwrap().clone();
                        }

                        section_title(ui, "WAKE FROM SLEEP & POWER");
                        ui.label(
                            RichText::new("The PC wakes at the chosen local time, starts every unfinished item, then runs the power action when the queue ends or the time limit is reached.")
                                .size(11.0)
                                .color(TEXT_MUTED),
                        );
                        ui.horizontal(|ui| {
                            ui.label(RichText::new("Date").size(12.0).color(TEXT_DIM));
                            ui.add(egui::TextEdit::singleline(&mut self.sched_date).desired_width(96.0).font(FontId::new(12.5, FontFamily::Monospace)));
                            ui.label(RichText::new("Time").size(12.0).color(TEXT_DIM));
                            ui.add(egui::TextEdit::singleline(&mut self.sched_time).desired_width(56.0).font(FontId::new(12.5, FontFamily::Monospace)));
                        });
                        ui.horizontal(|ui| {
                            ui.label(RichText::new("After finishing").size(12.0).color(TEXT_DIM));
                            egui::ComboBox::from_id_salt("power_action")
                                .selected_text(self.power_action.label())
                                .show_ui(ui, |ui| {
                                    for a in [PowerAction::None, PowerAction::Sleep, PowerAction::Shutdown, PowerAction::Hibernate] {
                                        ui.selectable_value(&mut self.power_action, a, a.label());
                                    }
                                });
                        });
                        ui.horizontal(|ui| {
                            ui.checkbox(&mut self.limit_enabled, RichText::new("Stop after").size(12.5));
                            ui.add_enabled(
                                self.limit_enabled,
                                egui::DragValue::new(&mut self.limit_minutes).range(1..=1440).suffix(" min"),
                            );
                        });

                        let limit = if self.limit_enabled { Some(self.limit_minutes.max(1)) } else { None };
                        ui.add_space(2.0);
                        if let Some(armed) = snap.armed_for {
                            let remain = (armed - Local::now()).num_seconds().max(0) as u64;
                            ui.label(
                                RichText::new(format!("Armed for {}  (in {})", armed.format("%Y-%m-%d %H:%M"), format_duration(remain)))
                                    .size(12.0)
                                    .color(GREEN),
                            );
                            if btn(ui, "Cancel wake timer", BtnKind::Secondary, true).clicked() {
                                actions.push(UiAction::Disarm);
                            }
                        } else {
                            if btn(ui, "Arm wake timer", BtnKind::Primary, true).clicked() {
                                match self.parse_schedule() {
                                    Ok(when) => actions.push(UiAction::Arm(when, self.power_action, limit)),
                                    Err(e) => self.sched_error = Some(e),
                                }
                            }
                        }
                        if let Some(session) = &snap.session {
                            ui.add_space(2.0);
                            ui.label(
                                RichText::new(format!(
                                    "Queue session running since {}  ·  power action: {}",
                                    session.started.format("%H:%M:%S"),
                                    session.action.label()
                                ))
                                .size(11.5)
                                .color(AMBER),
                            );
                            if btn(ui, "Cancel automatic power", BtnKind::Ghost, true).clicked() {
                                actions.push(UiAction::CancelSession);
                            }
                        }
                        ui.add_space(2.0);
                        if btn(ui, "Start queue now (apply power action)", BtnKind::Secondary, true).clicked() {
                            actions.push(UiAction::StartNow(self.power_action, limit));
                        }
                        if let Some(err) = &self.sched_error {
                            ui.label(RichText::new(err).size(11.5).color(RED));
                        }
                        if !sys::is_elevated() {
                            ui.add_space(4.0);
                            ui.label(RichText::new("Waking the PC from sleep needs administrator rights.").size(11.0).color(AMBER));
                            if btn(ui, "Restart as administrator", BtnKind::Secondary, true).clicked() {
                                actions.push(UiAction::RelaunchAdmin);
                            }
                        }
                        ui.add_space(14.0);
                    });
                });
        }

        // ---------------- Central area ----------------
        egui::CentralPanel::default()
            .frame(egui::Frame::NONE.fill(BG).inner_margin(Margin::symmetric(18, 12)))
            .show(ctx, |ui| {
                egui::Frame::NONE
                    .fill(CARD)
                    .stroke(Stroke::new(1.0, BORDER))
                    .corner_radius(CornerRadius::same(14))
                    .inner_margin(Margin::symmetric(14, 12))
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.label(RichText::new("Add links").size(14.0).strong().color(TEXT));
                            ui.label(RichText::new("Paste text with one or many links; every http(s) link is detected at once.").size(11.5).color(TEXT_DIM));
                        });
                        ui.add_space(4.0);
                        egui::Frame::NONE
                            .fill(INPUT_BG)
                            .stroke(Stroke::new(1.0, Color32::from_rgb(40, 49, 65)))
                            .corner_radius(CornerRadius::same(10))
                            .inner_margin(Margin::symmetric(10, 8))
                            .show(ui, |ui| {
                                ui.add(
                                    egui::TextEdit::multiline(&mut self.input)
                                        .hint_text("https://example.com/file1.zip\nhttps://example.com/file2.zip   (one per line, or all in one line / any text)")
                                        .desired_rows(3)
                                        .desired_width(f32::INFINITY)
                                        .frame(false),
                                );
                            });
                        ui.add_space(6.0);
                        let count = extract_links(&self.input).len();
                        ui.horizontal(|ui| {
                            let label = if count > 0 { format!("Add all links ({})", count) } else { "Add all links".to_string() };
                            if btn(ui, &label, BtnKind::Primary, count > 0).clicked() {
                                actions.push(UiAction::AddLinks(std::mem::take(&mut self.input)));
                            }
                            if btn(ui, "Clear", BtnKind::Ghost, !self.input.is_empty()).clicked() {
                                self.input.clear();
                            }
                            ui.label(RichText::new("Tip: paste with Ctrl+V.").size(11.5).color(TEXT_MUTED));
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

        if self.config != self.last_sent_config {
            self.last_sent_config = self.config.clone();
            actions.push(UiAction::SetConfig(self.config.clone()));
        }
        for a in actions {
            self.apply(a, ctx);
        }
        ctx.request_repaint_after(Duration::from_millis(if busy { 200 } else { 1000 }));
    }
}

fn empty_state(ui: &mut egui::Ui) {
    ui.add_space(70.0);
    ui.vertical_centered(|ui| {
        let (rect, _) = ui.allocate_exact_size(egui::vec2(74.0, 74.0), egui::Sense::hover());
        let painter = ui.painter();
        painter.circle_filled(rect.center(), 36.0, Color32::from_rgb(22, 28, 40));
        painter.circle_stroke(rect.center(), 36.0, Stroke::new(1.5, Color32::from_rgb(40, 51, 72)));
        let c = rect.center();
        painter.line_segment([c + egui::vec2(0.0, -17.0), c + egui::vec2(0.0, 15.0)], Stroke::new(4.0, ACCENT));
        painter.line_segment([c + egui::vec2(-11.0, 4.0), c + egui::vec2(0.0, 16.0)], Stroke::new(4.0, ACCENT));
        painter.line_segment([c + egui::vec2(11.0, 4.0), c + egui::vec2(0.0, 16.0)], Stroke::new(4.0, ACCENT));
        ui.add_space(14.0);
        ui.label(RichText::new("No downloads yet").size(17.0).strong().color(TEXT));
        ui.add_space(2.0);
        ui.label(RichText::new("Paste your links above and press Add all links. They will be split into parts and downloaded across every enabled network.").size(12.0).color(TEXT_DIM));
    });
}

fn draw_job(ui: &mut egui::Ui, job: &Job, actions: &mut Vec<UiAction>) {
    let sc = status_color(&job.status);
    egui::Frame::NONE
        .fill(CARD)
        .stroke(Stroke::new(1.0, BORDER))
        .corner_radius(CornerRadius::same(14))
        .inner_margin(Margin::symmetric(16, 12))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                dot(ui, sc);
                ui.add(egui::Label::new(RichText::new(&job.filename).size(14.5).strong().color(TEXT)).truncate());
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if btn(ui, "Remove", BtnKind::Danger, true).clicked() {
                        actions.push(UiAction::Remove(job.id));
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
                });
            });
            ui.add_space(7.0);
            let total = job.total.unwrap_or(0);
            let downloaded = if job.status == Status::Completed { total.max(job.downloaded) } else { job.downloaded.min(if total > 0 { total } else { job.downloaded }) };
            let frac = if total > 0 { downloaded as f32 / total as f32 } else if job.status == Status::Completed { 1.0 } else { 0.0 };
            let bar_color = match job.status {
                Status::Completed => GREEN,
                Status::Error(_) => RED,
                Status::Paused => TEXT_MUTED,
                Status::Probing => AMBER,
                _ => ACCENT,
            };
            progress_bar(ui, frac, bar_color, 8.0);
            ui.add_space(7.0);
            ui.horizontal(|ui| {
                pill(ui, job.status.label(), sc);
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
                ui.label(RichText::new(meta).size(11.5).color(TEXT_DIM));
            });
            if let Status::Error(e) = &job.status {
                ui.add_space(4.0);
                ui.label(RichText::new(e).size(11.5).color(RED));
            }
        });
}
