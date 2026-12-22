use percent_encoding::percent_decode_str;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use url::Url;

pub const APP_NAME: &str = "TaKaDL";
pub const APP_VERSION: &str = env!("CARGO_PKG_VERSION");

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub enum Status {
    Queued,
    Probing,
    Downloading,
    Paused,
    Completed,
    Error(String),
}

impl Default for Status {
    fn default() -> Self {
        Status::Queued
    }
}

impl Status {
    pub fn is_active(&self) -> bool {
        matches!(self, Status::Probing | Status::Downloading)
    }
    pub fn is_pending(&self) -> bool {
        matches!(self, Status::Queued | Status::Probing | Status::Downloading)
    }
    pub fn label(&self) -> &'static str {
        match self {
            Status::Queued => "Queued",
            Status::Probing => "Connecting",
            Status::Downloading => "Downloading",
            Status::Paused => "Paused",
            Status::Completed => "Completed",
            Status::Error(_) => "Error",
        }
    }
}

#[derive(Copy, Clone, Debug, Serialize, Deserialize, PartialEq)]
pub enum PowerAction {
    None,
    Sleep,
    Shutdown,
    Hibernate,
}

impl Default for PowerAction {
    fn default() -> Self {
        PowerAction::None
    }
}

impl PowerAction {
    pub fn label(&self) -> &'static str {
        match self {
            PowerAction::None => "Do nothing",
            PowerAction::Sleep => "Sleep",
            PowerAction::Shutdown => "Shut down",
            PowerAction::Hibernate => "Hibernate",
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Job {
    pub id: u64,
    pub url: String,
    #[serde(default)]
    pub filename: String,
    #[serde(default)]
    pub final_path: Option<PathBuf>,
    /// Folder chosen for this one job in the Chrome extension window (falls back to the global
    /// download folder when unset).
    #[serde(default)]
    pub save_dir: Option<PathBuf>,
    #[serde(default)]
    pub total: Option<u64>,
    #[serde(default)]
    pub chunk_size: u64,
    #[serde(default)]
    pub chunks_total: u32,
    /// Indices of fully downloaded chunks (only for range-capable downloads).
    #[serde(default)]
    pub done_chunks: Vec<u32>,
    #[serde(default)]
    pub range_supported: bool,
    #[serde(default)]
    pub status: Status,
    /// Waiting for the scheduled Time window instead of downloading right away.
    #[serde(default)]
    pub time_queue: bool,
    #[serde(default)]
    pub added_at: i64,
    #[serde(default)]
    pub completed_at: Option<i64>,
    #[serde(default)]
    pub downloaded: u64,
    /// Runtime-only values (never persisted).
    #[serde(skip)]
    pub speed: u64,
    #[serde(skip)]
    pub active_conns: u32,
}

impl Job {
    pub fn chunk_len(&self, idx: u32) -> u64 {
        if self.chunk_size == 0 {
            return 0;
        }
        let start = idx as u64 * self.chunk_size;
        let total = self.total.unwrap_or(0);
        if start >= total {
            return 0;
        }
        (total - start).min(self.chunk_size)
    }

    pub fn completed_bytes(&self) -> u64 {
        if self.range_supported {
            self.done_chunks.iter().map(|&i| self.chunk_len(i)).sum()
        } else {
            0
        }
    }

    pub fn temp_path(&self) -> Option<PathBuf> {
        self.final_path.as_ref().map(|p| temp_path_for(p))
    }
}

pub fn temp_path_for(final_path: &Path) -> PathBuf {
    let mut s = final_path.as_os_str().to_os_string();
    s.push(".takadl");
    PathBuf::from(s)
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Config {
    pub download_dir: PathBuf,
    pub max_concurrent: usize,
    pub connections_per_network: usize,
    pub disabled_interfaces: Vec<String>,
    pub auto_start: bool,
    /// Launch TaKaDL minimized when Windows signs in (stored as a scheduled task).
    #[serde(default)]
    pub autostart: bool,
    /// Light theme selected with the moon/sun button.
    #[serde(default)]
    pub light_theme: bool,
    /// Time section open state and its saved form values.
    #[serde(default)]
    pub wake_open: bool,
    #[serde(default)]
    pub sched_date: String,
    #[serde(default)]
    pub sched_start: String,
    #[serde(default)]
    pub sched_end: String,
    #[serde(default)]
    pub sched_daily: bool,
    #[serde(default = "default_schedule_power_action")]
    pub power_action: PowerAction,
    /// The first-run card that suggests installing the Chrome extension was dismissed.
    #[serde(default)]
    pub extension_prompt_seen: bool,
}

fn default_schedule_power_action() -> PowerAction {
    PowerAction::Sleep
}

impl Default for Config {
    fn default() -> Self {
        Config {
            download_dir: default_download_dir(),
            max_concurrent: 2,
            connections_per_network: 4,
            disabled_interfaces: Vec::new(),
            auto_start: true,
            autostart: false,
            light_theme: false,
            wake_open: false,
            sched_date: String::new(),
            sched_start: String::new(),
            sched_end: String::new(),
            sched_daily: false,
            power_action: PowerAction::Sleep,
            extension_prompt_seen: false,
        }
    }
}

pub fn default_download_dir() -> PathBuf {
    match std::env::var_os("USERPROFILE") {
        Some(p) => PathBuf::from(p).join("Downloads").join(APP_NAME),
        None => PathBuf::from("downloads"),
    }
}

pub fn data_dir() -> PathBuf {
    match std::env::var_os("APPDATA") {
        Some(p) => PathBuf::from(p).join(APP_NAME),
        None => PathBuf::from(".").join(APP_NAME),
    }
}

pub fn state_file() -> PathBuf {
    data_dir().join("state.json")
}

#[derive(Clone, Debug, Serialize, Deserialize, Default)]
pub struct Persisted {
    #[serde(default)]
    pub jobs: Vec<Job>,
    #[serde(default)]
    pub next_id: u64,
    #[serde(default)]
    pub config: Config,
    /// Armed Time schedule, restored automatically the next time TaKaDL opens.
    #[serde(default)]
    pub armed_for: Option<chrono::DateTime<chrono::Local>>,
    #[serde(default)]
    pub armed_end: Option<chrono::DateTime<chrono::Local>>,
    #[serde(default)]
    pub armed_action: PowerAction,
    #[serde(default)]
    pub armed_daily: bool,
}

#[derive(Clone, Debug)]
pub struct Session {
    pub started: chrono::DateTime<chrono::Local>,
    pub action: PowerAction,
    /// The session stops downloading and applies the power action at this local time.
    pub end_at: Option<chrono::DateTime<chrono::Local>>,
}

#[derive(Clone)]
pub struct State {
    pub jobs: Vec<Job>,
    pub next_id: u64,
    pub config: Config,
    // Runtime-only UI/engine state
    pub armed_for: Option<chrono::DateTime<chrono::Local>>,
    pub armed_end: Option<chrono::DateTime<chrono::Local>>,
    pub armed_daily: bool,
    pub armed_action: PowerAction,
    pub session: Option<Session>,
    pub notice: Option<String>,
    pub notice_is_error: bool,
    // Chrome extension bridge (runtime only)
    pub extension_port: u16,
    pub extension_last_seen: Option<chrono::DateTime<chrono::Local>>,
    pub extension_added: u64,
    pub extension_focus_requested: bool,
    /// Links Chrome handed over so TaKaDL can show its own "Add link" window. Runtime only.
    pub pending_adds: Vec<PendingAdd>,
}

/// One link the Chrome extension passed to the app instead of showing a page in Chrome.
/// TaKaDL opens its own small "Add link" window for it and the user decides what happens.
#[derive(Clone, Debug)]
pub struct PendingAdd {
    pub url: String,
    pub filename: String,
}

impl Default for State {
    fn default() -> Self {
        State {
            jobs: Vec::new(),
            next_id: 1,
            config: Config::default(),
            armed_for: None,
            armed_end: None,
            armed_daily: false,
            armed_action: PowerAction::None,
            session: None,
            notice: None,
            notice_is_error: false,
            extension_port: 0,
            extension_last_seen: None,
            extension_added: 0,
            extension_focus_requested: false,
            pending_adds: Vec::new(),
        }
    }
}

impl State {
    pub fn to_persisted(&self) -> Persisted {
        Persisted {
            jobs: self.jobs.clone(),
            next_id: self.next_id,
            config: self.config.clone(),
            armed_for: self.armed_for,
            armed_end: self.armed_end,
            armed_action: self.armed_action,
            armed_daily: self.armed_daily,
        }
    }

    pub fn set_notice(&mut self, msg: impl Into<String>) {
        self.notice = Some(msg.into());
        self.notice_is_error = false;
    }

    pub fn set_error(&mut self, msg: impl Into<String>) {
        self.notice = Some(msg.into());
        self.notice_is_error = true;
    }
}

pub fn load_state() -> State {
    let path = state_file();
    let mut persisted: Option<Persisted> = None;
    for candidate in [path.clone(), data_dir().join("state.json.bak")] {
        if let Ok(text) = std::fs::read_to_string(&candidate) {
            if let Ok(p) = serde_json::from_str::<Persisted>(&text) {
                persisted = Some(p);
                break;
            }
        }
    }
    let Some(p) = persisted else {
        return State::default();
    };
    let mut state = State {
        jobs: p.jobs,
        next_id: p.next_id.max(1),
        config: p.config,
        armed_for: p.armed_for,
        armed_end: p.armed_end,
        armed_action: p.armed_action,
        armed_daily: p.armed_daily && p.armed_for.is_some(),
        ..Default::default()
    };
    if state.jobs.iter().any(|j| j.id >= state.next_id) {
        state.next_id = state.jobs.iter().map(|j| j.id + 1).max().unwrap_or(1);
    }
    // Jobs that were mid-flight when the app last closed become queued again.
    for j in &mut state.jobs {
        j.speed = 0;
        j.active_conns = 0;
        if j.status.is_active() {
            j.status = Status::Queued;
        }
        if j.status == Status::Completed {
            if let Some(total) = j.total {
                j.downloaded = total;
            }
        } else if j.range_supported {
            j.downloaded = j.completed_bytes();
        } else {
            j.downloaded = 0;
        }
    }
    state
}

pub fn save_state(state: &State) {
    let dir = data_dir();
    let _ = std::fs::create_dir_all(&dir);
    let path = state_file();
    if path.exists() {
        let _ = std::fs::copy(&path, dir.join("state.json.bak"));
    }
    let persisted = state.to_persisted();
    if let Ok(json) = serde_json::to_string(&persisted) {
        let tmp = dir.join("state.json.tmp");
        if std::fs::write(&tmp, json).is_ok() {
            let _ = std::fs::rename(&tmp, &path);
        }
    }
}

/// Finds every http(s) link inside arbitrary pasted text.
pub fn extract_links(text: &str) -> Vec<String> {
    let mut links: Vec<String> = Vec::new();
    for raw in text.split_whitespace() {
        // Peel surrounding punctuation (quotes, brackets, sentence punctuation) until stable,
        // e.g. "(https://example.org/b.bin)!" or "<https://example.net/c>.".
        let mut tok = raw;
        loop {
            let before = tok;
            tok = tok.trim_matches(|c: char| {
                matches!(
                    c,
                    '"' | '\'' | '<' | '>' | '(' | ')' | '[' | ']' | '{' | '}' | ',' | ';' | '.' | '!' | '،'
                )
            });
            if tok == before {
                break;
            }
        }
        if !(tok.starts_with("http://") || tok.starts_with("https://")) {
            continue;
        }
        let Ok(url) = Url::parse(tok) else {
            continue;
        };
        // Reject stray fragments such as "https://word" that are not real web hosts.
        match url.host_str() {
            Some(host) if host.contains('.') || host.eq_ignore_ascii_case("localhost") => {}
            _ => continue,
        }
        if !links.iter().any(|l| l == tok) {
            links.push(tok.to_string());
        }
    }
    links
}

pub fn filename_from_url(url: &str) -> String {
    if let Ok(u) = Url::parse(url) {
        if let Some(seg) = u.path_segments().and_then(|s| s.filter(|x| !x.is_empty()).last()) {
            let decoded = percent_decode_str(seg).decode_utf8_lossy().to_string();
            return sanitize_filename(&decoded);
        }
    }
    "download.bin".to_string()
}

pub fn filename_from_disposition(header: &str) -> Option<String> {
    let lower = header.to_ascii_lowercase();
    if let Some(i) = lower.find("filename*=") {
        let rest = &header[i + 10..];
        let val = rest.split(';').next()?.trim().trim_matches('"');
        if let Some(first) = val.find('\'') {
            let after = &val[first + 1..];
            if let Some(second) = after.find('\'') {
                let enc = &after[second + 1..];
                return Some(percent_decode_str(enc).decode_utf8_lossy().to_string());
            }
        }
    }
    if let Some(i) = lower.find("filename=") {
        let rest = &header[i + 9..];
        let val = rest.split(';').next()?.trim().trim_matches('"');
        if !val.is_empty() {
            return Some(val.to_string());
        }
    }
    None
}

pub fn sanitize_filename(name: &str) -> String {
    let cleaned: String = name
        .chars()
        .map(|c| {
            if c.is_control() || matches!(c, '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*') {
                '_'
            } else {
                c
            }
        })
        .collect();
    let mut s = cleaned.trim().trim_end_matches(|c| c == '.' || c == ' ').trim().to_string();
    if s.is_empty() {
        s = "download.bin".to_string();
    }
    let stem = s.split('.').next().unwrap_or("").to_ascii_uppercase();
    let reserved = ["CON", "PRN", "AUX", "NUL", "COM1", "COM2", "COM3", "COM4", "COM5", "COM6", "COM7", "COM8", "COM9", "LPT1", "LPT2", "LPT3", "LPT4", "LPT5", "LPT6", "LPT7", "LPT8", "LPT9"];
    if reserved.contains(&stem.as_str()) {
        s.insert(0, '_');
    }
    // Keep the filename well under Windows' path limits (reserve room for ".takadl" and the directory).
    if s.chars().count() > 150 {
        let ext = Path::new(&s).extension().and_then(|e| e.to_str()).map(|e| format!(".{}", e)).unwrap_or_default();
        let stem_len = 150usize.saturating_sub(ext.chars().count());
        let stem: String = s.chars().take(stem_len).collect();
        s = format!("{}{}", stem, ext);
    }
    s
}

pub fn unique_path(dir: &Path, filename: &str) -> PathBuf {
    unique_path_avoiding(dir, filename, &std::collections::HashSet::new())
}

/// Like `unique_path`, but also avoids paths that other queued jobs have already reserved
/// (their files may not exist on disk yet).
pub fn unique_path_avoiding(dir: &Path, filename: &str, reserved: &std::collections::HashSet<PathBuf>) -> PathBuf {
    let free = |c: &PathBuf| {
        !c.exists()
            && !temp_path_for(c).exists()
            && !reserved.contains(c)
            && !reserved.contains(&temp_path_for(c))
    };
    let candidate = dir.join(filename);
    if free(&candidate) {
        return candidate;
    }
    let p = Path::new(filename);
    let stem = p.file_stem().and_then(|s| s.to_str()).unwrap_or(filename);
    let ext = p.extension().and_then(|s| s.to_str()).map(|e| format!(".{}", e)).unwrap_or_default();
    for n in 1..10000u32 {
        let c = dir.join(format!("{} ({}){}", stem, n, ext));
        if free(&c) {
            return c;
        }
    }
    dir.join(format!("{}-{}{}", stem, chrono::Local::now().timestamp(), ext))
}

pub fn now_ts() -> i64 {
    chrono::Local::now().timestamp()
}

/// Splits a stored "HH:MM" value into (hour, minute), clamping anything invalid.
pub fn hhmm_parts(value: &str) -> (u32, u32) {
    let mut it = value.trim().split(':');
    let h = it.next().and_then(|s| s.trim().parse::<u32>().ok()).unwrap_or(0).min(23);
    let m = it.next().and_then(|s| s.trim().parse::<u32>().ok()).unwrap_or(0).min(59);
    (h, m)
}

/// Joins an hour and minute into the stored "HH:MM" (24-hour) form.
pub fn hhmm_string(hour: u32, minute: u32) -> String {
    format!("{:02}:{:02}", hour.min(23), minute.min(59))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extracts_multiple_links_from_messy_text() {
        let text = "First: https://example.com/a.zip, then (http://example.org/b.bin)! \
                    again https://example.com/a.zip\n\
                    <https://example.net/c?x=1&y=2>.\n\
                    not-a-link ftp://example.com/d.zip https://bad url";
        let links = extract_links(text);
        assert_eq!(
            links,
            vec![
                "https://example.com/a.zip",
                "http://example.org/b.bin",
                "https://example.net/c?x=1&y=2",
            ]
        );
    }

    #[test]
    fn decodes_percent_encoded_filenames() {
        assert_eq!(
            filename_from_url("https://example.com/files/My%20File%20%231.zip?dl=1"),
            "My File #1.zip"
        );
        assert_eq!(
            filename_from_url("https://raw.githubusercontent.com/google/fonts/main/ofl/notosans/NotoSans%5Bwdth%2Cwght%5D.ttf"),
            "NotoSans[wdth,wght].ttf"
        );
        assert_eq!(filename_from_url("https://example.com/"), "download.bin");
        assert_eq!(filename_from_url("https://example.com/dir/"), "dir");
    }

    #[test]
    fn reads_content_disposition_variants() {
        assert_eq!(
            filename_from_disposition("attachment; filename=\"report final.pdf\""),
            Some("report final.pdf".to_string())
        );
        assert_eq!(
            filename_from_disposition("attachment; filename*=UTF-8''na%C3%AFve%20file.txt"),
            Some("naïve file.txt".to_string())
        );
        assert_eq!(
            filename_from_disposition("inline; filename=plain.bin; size=10"),
            Some("plain.bin".to_string())
        );
        assert_eq!(filename_from_disposition("inline"), None);
    }

    #[test]
    fn sanitizes_windows_unsafe_names() {
        assert_eq!(sanitize_filename("a<b>c:d\"e/f\\g|h?i*j.txt"), "a_b_c_d_e_f_g_h_i_j.txt");
        assert_eq!(sanitize_filename("  ..dots..  "), "..dots");
        assert_eq!(sanitize_filename("CON.txt"), "_CON.txt");
        assert_eq!(sanitize_filename("   "), "download.bin");
        let long = format!("{}.zip", "x".repeat(400));
        let fixed = sanitize_filename(&long);
        assert_eq!(fixed.chars().count(), 150);
        assert!(fixed.ends_with(".zip"));
    }

    #[test]
    fn unique_path_avoids_existing_and_reserved_files() {
        let dir = std::env::temp_dir().join(format!("takadl-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        assert_eq!(unique_path(&dir, "file.zip"), dir.join("file.zip"));
        std::fs::write(dir.join("file.zip"), b"x").unwrap();
        assert_eq!(unique_path(&dir, "file.zip"), dir.join("file (1).zip"));
        // A leftover .takadl temp file also blocks the final name.
        std::fs::write(dir.join("file (1).zip.takadl"), b"x").unwrap();
        assert_eq!(unique_path(&dir, "file.zip"), dir.join("file (2).zip"));
        // Names reserved by other queued jobs are skipped even though nothing exists on disk yet.
        let mut reserved = std::collections::HashSet::new();
        reserved.insert(dir.join("file (2).zip"));
        assert_eq!(unique_path_avoiding(&dir, "file.zip", &reserved), dir.join("file (3).zip"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn old_saved_jobs_default_to_not_in_time_queue() {
        let job: Job = serde_json::from_str(r#"{"id":7,"url":"https://example.com/a.bin"}"#).unwrap();
        assert!(!job.time_queue);
        assert_eq!(job.status, Status::Queued);
        let flagged: Job =
            serde_json::from_str(r#"{"id":8,"url":"https://example.com/b.bin","time_queue":true}"#).unwrap();
        assert!(flagged.time_queue);
    }

    #[test]
    fn config_round_trips_theme_and_time_preferences() {
        let old = r#"{"download_dir":"C:\\Downloads\\TaKaDL","max_concurrent":2,"connections_per_network":4,"disabled_interfaces":[],"auto_start":true}"#;
        let mut cfg: Config = serde_json::from_str(old).unwrap();
        assert!(!cfg.light_theme);
        assert!(!cfg.wake_open);
        assert_eq!(cfg.power_action, PowerAction::Sleep);

        cfg.light_theme = true;
        cfg.wake_open = true;
        cfg.sched_date = "2026-12-25".into();
        cfg.sched_start = "01:30".into();
        cfg.sched_end = "05:45".into();
        cfg.sched_daily = true;
        cfg.power_action = PowerAction::Shutdown;
        let back: Config = serde_json::from_str(&serde_json::to_string(&cfg).unwrap()).unwrap();
        assert_eq!(back, cfg);
    }

    #[test]
    fn temp_path_appends_suffix() {
        let final_path = PathBuf::from(r"C:\Downloads\archive.tar.gz");
        assert_eq!(temp_path_for(&final_path), PathBuf::from(r"C:\Downloads\archive.tar.gz.takadl"));
    }

    #[test]
    fn hhmm_helpers_use_24_hour_time() {
        assert_eq!(hhmm_parts("03:07"), (3, 7));
        assert_eq!(hhmm_parts("17:30"), (17, 30));
        assert_eq!(hhmm_parts("00:00"), (0, 0));
        assert_eq!(hhmm_parts("bogus"), (0, 0));
        assert_eq!(hhmm_string(3, 0), "03:00");
        assert_eq!(hhmm_string(15, 5), "15:05");
    }
}
