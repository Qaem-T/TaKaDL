use crate::model::*;
use crate::sys::{self, NetInterface};
use chrono::{DateTime, Local};
use futures_util::future::join_all;
use futures_util::{FutureExt, StreamExt};
use reqwest::header::{ACCEPT_ENCODING, CONTENT_DISPOSITION, CONTENT_LENGTH, CONTENT_RANGE, RANGE};
use std::collections::{HashMap, HashSet, VecDeque};
use std::future::Future;
use std::io;
use std::net::IpAddr;
use std::os::windows::fs::FileExt;
use std::path::PathBuf;
use std::pin::Pin;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tokio::io::AsyncWriteExt;
use tokio_util::sync::CancellationToken;

pub struct JobShared {
    /// Smooth display value: completed bytes at start + bytes of finished chunks.
    pub live: AtomicU64,
    pub speed: AtomicU64,
    pub conns: AtomicU32,
}

impl Default for JobShared {
    fn default() -> Self {
        JobShared {
            live: AtomicU64::new(0),
            speed: AtomicU64::new(0),
            conns: AtomicU32::new(0),
        }
    }
}

struct Running {
    cancel: CancellationToken,
    shared: Arc<JobShared>,
}

pub struct Engine {
    pub state: Arc<Mutex<State>>,
    pub ifaces: Arc<Mutex<Vec<NetInterface>>>,
    running: Arc<Mutex<HashMap<u64, Running>>>,
    wake: Mutex<Option<sys::WakeTimer>>,
    wake_flag: Arc<AtomicBool>,
    dirty: Arc<AtomicBool>,
    pub rt: tokio::runtime::Runtime,
    last_sample: Mutex<HashMap<u64, (u64, Instant)>>,
    prev_iface: Mutex<Instant>,
    pending_power: Mutex<Option<(PowerAction, Instant)>>,
    pending_delete: Mutex<Vec<(u64, PathBuf)>>,
    tick_count: Mutex<u64>,
}

impl Engine {
    pub fn start() -> Arc<Engine> {
        let rt = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .thread_name("takadl-net")
            .enable_all()
            .build()
            .expect("failed to start network runtime");
        let state = Arc::new(Mutex::new(load_state()));
        let ifaces = Arc::new(Mutex::new(sys::list_interfaces()));
        let engine = Arc::new(Engine {
            state,
            ifaces,
            running: Arc::new(Mutex::new(HashMap::new())),
            wake: Mutex::new(None),
            wake_flag: Arc::new(AtomicBool::new(false)),
            dirty: Arc::new(AtomicBool::new(false)),
            rt,
            last_sample: Mutex::new(HashMap::new()),
            prev_iface: Mutex::new(Instant::now()),
            pending_power: Mutex::new(None),
            pending_delete: Mutex::new(Vec::new()),
            tick_count: Mutex::new(0),
        });
        let weak = Arc::downgrade(&engine);
        engine.rt.spawn(async move {
            loop {
                tokio::time::sleep(Duration::from_millis(200)).await;
                match weak.upgrade() {
                    Some(e) => e.tick(),
                    None => break,
                }
            }
        });
        engine
    }

    pub fn mark_dirty(&self) {
        self.dirty.store(true, Ordering::SeqCst);
    }

    pub fn save_now(&self) {
        let st = self.state.lock().unwrap();
        save_state(&st);
        self.dirty.store(false, Ordering::SeqCst);
    }

    pub fn add_links(&self, text: &str) -> usize {
        let links = extract_links(text);
        if links.is_empty() {
            return 0;
        }
        let mut st = self.state.lock().unwrap();
        let auto = st.config.auto_start;
        let added = links.len();
        for url in links {
            let id = st.next_id;
            st.next_id += 1;
            st.jobs.push(Job {
                id,
                url: url.clone(),
                filename: filename_from_url(&url),
                final_path: None,
                total: None,
                chunk_size: 0,
                chunks_total: 0,
                done_chunks: Vec::new(),
                range_supported: false,
                status: if auto { Status::Queued } else { Status::Paused },
                added_at: now_ts(),
                completed_at: None,
                downloaded: 0,
                speed: 0,
                active_conns: 0,
            });
        }
        st.set_notice(format!("Added {} link(s) to the queue.", added));
        drop(st);
        self.mark_dirty();
        added
    }

    pub fn pause_job(&self, id: u64) {
        let mut st = self.state.lock().unwrap();
        if let Some(j) = st.jobs.iter_mut().find(|j| j.id == id) {
            if j.status.is_active() || j.status == Status::Queued {
                j.status = Status::Paused;
            }
        }
        drop(st);
        self.mark_dirty();
    }

    pub fn resume_job(&self, id: u64) {
        let mut st = self.state.lock().unwrap();
        if let Some(j) = st.jobs.iter_mut().find(|j| j.id == id) {
            if !j.status.is_active() && j.status != Status::Completed && j.status != Status::Queued {
                j.status = Status::Queued;
            }
        }
        drop(st);
        self.mark_dirty();
    }

    pub fn start_all(&self) {
        let mut st = self.state.lock().unwrap();
        let mut n = 0;
        for j in st.jobs.iter_mut() {
            if j.status != Status::Completed && j.status != Status::Queued {
                j.status = Status::Queued;
                n += 1;
            }
        }
        if n > 0 {
            st.set_notice(format!("Started {} item(s).", n));
        }
        drop(st);
        self.mark_dirty();
    }

    pub fn pause_all(&self) {
        let mut st = self.state.lock().unwrap();
        for j in st.jobs.iter_mut() {
            if j.status.is_active() || j.status == Status::Queued {
                j.status = Status::Paused;
            }
        }
        drop(st);
        self.mark_dirty();
    }

    pub fn remove_job(&self, id: u64) {
        let mut st = self.state.lock().unwrap();
        let was_completed = st.jobs.iter().find(|j| j.id == id).map(|j| j.status == Status::Completed).unwrap_or(false);
        let mut temp = None;
        if let Some(pos) = st.jobs.iter().position(|j| j.id == id) {
            let j = st.jobs.remove(pos);
            if !was_completed {
                temp = j.temp_path();
            }
        }
        drop(st);
        if let Some(p) = temp {
            // The temp file is removed in `tick` once the worker for this job has exited.
            self.pending_delete.lock().unwrap().push((id, p));
        }
        self.mark_dirty();
    }

    pub fn set_config(&self, mut cfg: Config) {
        cfg.max_concurrent = cfg.max_concurrent.clamp(1, 8);
        cfg.connections_per_network = cfg.connections_per_network.clamp(1, 16);
        cfg.disabled_interfaces.sort();
        cfg.disabled_interfaces.dedup();
        let mut st = self.state.lock().unwrap();
        st.config = cfg;
        drop(st);
        self.mark_dirty();
    }

    pub fn refresh_ifaces(&self) {
        let list = sys::list_interfaces();
        *self.ifaces.lock().unwrap() = list;
        *self.prev_iface.lock().unwrap() = Instant::now();
    }

    pub fn arm_schedule(&self, when: DateTime<Local>, action: PowerAction, stop_after: Option<u32>) -> Result<(), String> {
        let flag = self.wake_flag.clone();
        let timer = sys::WakeTimer::arm(when, move || {
            flag.store(true, Ordering::SeqCst);
        })?;
        *self.wake.lock().unwrap() = Some(timer);
        let mut st = self.state.lock().unwrap();
        st.armed_for = Some(when);
        st.armed_action = action;
        st.armed_stop_after = stop_after;
        st.set_notice(format!(
            "Wake timer armed for {}. Keep TaKaDL running (minimized is fine).",
            when.format("%Y-%m-%d %H:%M:%S")
        ));
        drop(st);
        self.save_now();
        Ok(())
    }

    pub fn disarm_schedule(&self) {
        // Drop the timer first, then ignore any wake signal that raced with cancellation.
        self.wake.lock().unwrap().take();
        self.wake_flag.store(false, Ordering::SeqCst);
        let mut st = self.state.lock().unwrap();
        st.armed_for = None;
        st.set_notice("Wake timer cancelled.");
        drop(st);
        self.save_now();
    }

    /// Starts the whole queue immediately and applies the chosen power action once it finishes.
    pub fn start_now(&self, action: PowerAction, stop_after: Option<u32>) {
        let mut st = self.state.lock().unwrap();
        if !st.jobs.iter().any(|j| j.status != Status::Completed) {
            st.set_error("Nothing to start: the queue has no unfinished downloads.");
            return;
        }
        for j in st.jobs.iter_mut() {
            if j.status != Status::Completed {
                j.status = Status::Queued;
            }
        }
        st.session = Some(Session {
            started: Local::now(),
            action,
            stop_after_minutes: stop_after,
        });
        st.set_notice(format!("Queue started. Power action when finished: {}.", action.label()));
        drop(st);
        self.mark_dirty();
    }

    pub fn cancel_session(&self) {
        *self.pending_power.lock().unwrap() = None;
        let mut st = self.state.lock().unwrap();
        st.session = None;
        st.set_notice("Automatic power action cancelled.");
        drop(st);
        self.mark_dirty();
    }

    fn tick(self: &Arc<Self>) {
        let now = Instant::now();

        // Refresh the network interface list every 2 seconds.
        {
            let mut prev = self.prev_iface.lock().unwrap();
            if now.duration_since(*prev) >= Duration::from_secs(2) {
                *prev = now;
                let list = sys::list_interfaces();
                *self.ifaces.lock().unwrap() = list;
            }
        }

        // Wake timer fired.
        if self.wake_flag.swap(false, Ordering::SeqCst) {
            self.wake.lock().unwrap().take();
            let mut st = self.state.lock().unwrap();
            let action = st.armed_action;
            let stop_after = st.armed_stop_after;
            st.armed_for = None;
            for j in st.jobs.iter_mut() {
                if j.status != Status::Completed {
                    j.status = Status::Queued;
                }
            }
            let n = st.jobs.iter().filter(|j| j.status == Status::Queued).count();
            st.session = Some(Session {
                started: Local::now(),
                action,
                stop_after_minutes: stop_after,
            });
            st.set_notice(format!("Wake timer fired at {}. Starting {} download(s).", Local::now().format("%H:%M:%S"), n));
            drop(st);
            self.mark_dirty();
        }

        // Cancel workers whose job is no longer active (paused, removed, ...).
        {
            let running = self.running.lock().unwrap();
            let st = self.state.lock().unwrap();
            for (id, r) in running.iter() {
                let active = st
                    .jobs
                    .iter()
                    .find(|j| j.id == *id)
                    .map(|j| j.status.is_active())
                    .unwrap_or(false);
                if !active {
                    r.cancel.cancel();
                }
            }
        }

        // Spawn queued jobs up to the concurrency limit.
        let mut spawned: Vec<(u64, CancellationToken, Arc<JobShared>)> = Vec::new();
        {
            let mut st = self.state.lock().unwrap();
            let mut running = self.running.lock().unwrap();
            let limit = st.config.max_concurrent.max(1);
            while running.len() < limit {
                let Some(job) = st
                    .jobs
                    .iter_mut()
                    .find(|j| j.status == Status::Queued && !running.contains_key(&j.id))
                else {
                    break;
                };
                let id = job.id;
                job.status = Status::Probing;
                job.speed = 0;
                job.active_conns = 0;
                let cancel = CancellationToken::new();
                let shared = Arc::new(JobShared::default());
                shared.live.store(job.downloaded, Ordering::Relaxed);
                running.insert(
                    id,
                    Running {
                        cancel: cancel.clone(),
                        shared: shared.clone(),
                    },
                );
                spawned.push((id, cancel, shared));
            }
        }
        for (id, cancel, shared) in spawned {
            self.spawn_job(id, cancel, shared);
        }

        // Speed sampling + live values.
        {
            let running = self.running.lock().unwrap();
            let mut samples = self.last_sample.lock().unwrap();
            let mut st = self.state.lock().unwrap();
            for (id, r) in running.iter() {
                let live = r.shared.live.load(Ordering::Relaxed);
                let entry = samples.get(id).copied();
                match entry {
                    Some((prev_bytes, prev_t)) => {
                        let dt = now.duration_since(prev_t).as_secs_f64();
                        if dt >= 0.2 {
                            let sp = (live.saturating_sub(prev_bytes) as f64 / dt) as u64;
                            r.shared.speed.store(sp, Ordering::Relaxed);
                            samples.insert(*id, (live, now));
                        }
                    }
                    None => {
                        samples.insert(*id, (live, now));
                    }
                }
                if let Some(j) = st.jobs.iter_mut().find(|j| j.id == *id) {
                    j.speed = r.shared.speed.load(Ordering::Relaxed);
                    j.downloaded = live;
                    j.active_conns = r.shared.conns.load(Ordering::Relaxed);
                }
            }
            samples.retain(|id, _| running.contains_key(id));
            for j in st.jobs.iter_mut() {
                if !running.contains_key(&j.id) {
                    j.speed = 0;
                    j.active_conns = 0;
                }
            }
        }

        // Session completion / time limit -> power action.
        {
            let mut st = self.state.lock().unwrap();
            let mut trigger: Option<(PowerAction, String)> = None;
            if let Some(session) = st.session.clone() {
                let elapsed = Local::now().signed_duration_since(session.started).num_seconds();
                if let Some(limit) = session.stop_after_minutes {
                    if elapsed >= limit as i64 * 60 {
                        for j in st.jobs.iter_mut() {
                            if j.status.is_pending() {
                                j.status = Status::Paused;
                            }
                        }
                        trigger = Some((session.action, format!("Time limit of {} minute(s) reached. Queue paused.", limit)));
                    }
                }
                if trigger.is_none() {
                    // A paused or pending item blocks completion. Failed items count as finished
                    // attempts so a broken link cannot stop the PC from sleeping forever.
                    let blocked = st.jobs.iter().any(|j| j.status.is_pending() || j.status == Status::Paused);
                    if !st.jobs.is_empty() && !blocked {
                        let completed = st.jobs.iter().filter(|j| j.status == Status::Completed).count();
                        let failed = st.jobs.iter().filter(|j| matches!(j.status, Status::Error(_))).count();
                        let reason = if failed > 0 {
                            format!("Queue finished ({} completed, {} failed).", completed, failed)
                        } else {
                            format!("Queue finished ({} completed).", completed)
                        };
                        trigger = Some((session.action, reason));
                    }
                }
            }
            if let Some((action, reason)) = trigger {
                st.session = None;
                let tail = if action == PowerAction::None {
                    String::new()
                } else {
                    format!(" PC will {}.", action.label().to_lowercase())
                };
                st.set_notice(format!("{}{}", reason, tail));
                drop(st);
                if action != PowerAction::None {
                    *self.pending_power.lock().unwrap() = Some((action, Instant::now()));
                }
                self.mark_dirty();
            }
        }

        // Perform a pending power action after workers had time to flush state.
        let due = {
            let mut pp = self.pending_power.lock().unwrap();
            match pp.as_ref() {
                Some((action, since)) if since.elapsed() >= Duration::from_millis(1500) => {
                    let a = *action;
                    *pp = None;
                    Some(a)
                }
                _ => None,
            }
        };
        if let Some(action) = due {
            self.save_now();
            if let Err(e) = sys::perform_power_action(action) {
                let mut st = self.state.lock().unwrap();
                st.set_error(e);
            }
        }

        // Delete temp files of removed jobs once their worker has exited.
        {
            let mut pd = self.pending_delete.lock().unwrap();
            let running = self.running.lock().unwrap();
            pd.retain(|(id, p)| {
                if !running.contains_key(id) {
                    let _ = std::fs::remove_file(p);
                    false
                } else {
                    true
                }
            });
        }

        // Periodic persistence (at most ~once per second).
        let mut tc = self.tick_count.lock().unwrap();
        *tc = tc.wrapping_add(1);
        if *tc % 5 == 0 && self.dirty.swap(false, Ordering::SeqCst) {
            let st = self.state.lock().unwrap();
            save_state(&st);
        }
    }

    fn spawn_job(self: &Arc<Self>, id: u64, cancel: CancellationToken, shared: Arc<JobShared>) {
        let engine = self.clone();
        self.rt.spawn(async move {
            let res = std::panic::AssertUnwindSafe(run_job(engine.clone(), id, cancel.clone(), shared.clone()))
                .catch_unwind()
                .await;
            if res.is_err() {
                let mut st = engine.state.lock().unwrap();
                if let Some(j) = st.jobs.iter_mut().find(|j| j.id == id) {
                    if j.status.is_active() {
                        j.status = Status::Error("Internal error while downloading".into());
                    }
                    j.speed = 0;
                    j.active_conns = 0;
                }
                drop(st);
                engine.mark_dirty();
            }
            engine.running.lock().unwrap().remove(&id);
        });
    }
}

fn short_err(s: &str) -> String {
    let one_line: String = s.chars().map(|c| if c == '\n' || c == '\r' { ' ' } else { c }).collect();
    let clean = one_line.split(": ").last().unwrap_or(&one_line).trim().to_string();
    let base = if clean.is_empty() { one_line.trim().to_string() } else { clean };
    if base.chars().count() > 150 {
        format!("{}...", base.chars().take(147).collect::<String>())
    } else {
        base
    }
}

fn targets_for(engine: &Engine) -> Vec<(String, Option<IpAddr>)> {
    let disabled = engine.state.lock().unwrap().config.disabled_interfaces.clone();
    let ifaces = engine.ifaces.lock().unwrap().clone();
    let mut t: Vec<(String, Option<IpAddr>)> = ifaces
        .into_iter()
        .filter(|i| !disabled.contains(&i.name))
        .map(|i| (format!("{} ({})", i.name, i.kind), Some(IpAddr::V4(i.ip))))
        .collect();
    if t.is_empty() {
        t.push(("Default route".to_string(), None));
    }
    t
}

fn build_client(ip: Option<IpAddr>) -> Result<reqwest::Client, String> {
    let mut b = reqwest::Client::builder()
        .connect_timeout(Duration::from_secs(10))
        .pool_idle_timeout(Duration::from_secs(20))
        .user_agent("Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36 TaKaDL/0.1")
        .redirect(reqwest::redirect::Policy::limited(10));
    if let Some(ip) = ip {
        b = b.local_address(ip);
    }
    b.build().map_err(|e| short_err(&e.to_string()))
}

fn update_job<R>(engine: &Engine, id: u64, f: impl FnOnce(&mut Job) -> R) -> Option<R> {
    let mut st = engine.state.lock().unwrap();
    st.jobs.iter_mut().find(|j| j.id == id).map(|j| f(j))
}

fn write_all_at(file: &std::fs::File, mut data: &[u8], mut offset: u64) -> io::Result<()> {
    while !data.is_empty() {
        match file.seek_write(data, offset) {
            Ok(0) => return Err(io::Error::new(io::ErrorKind::WriteZero, "disk write returned 0")),
            Ok(n) => {
                offset += n as u64;
                data = &data[n..];
            }
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            Err(e) => return Err(e),
        }
    }
    Ok(())
}

enum ChunkErr {
    Cancelled,
    Failed(String),
}

async fn probe_target(client: &reqwest::Client, url: &str, cancel: &CancellationToken) -> Result<(bool, Option<u64>, Option<String>), ChunkErr> {
    let req = client
        .get(url)
        .header(RANGE, "bytes=0-0")
        .header(ACCEPT_ENCODING, "identity");
    let resp = tokio::select! {
        _ = cancel.cancelled() => return Err(ChunkErr::Cancelled),
        r = tokio::time::timeout(Duration::from_secs(20), req.send()) => match r {
            Ok(Ok(resp)) => resp,
            Ok(Err(e)) => return Err(ChunkErr::Failed(short_err(&e.to_string()))),
            Err(_) => return Err(ChunkErr::Failed("Connection timed out".into())),
        }
    };
    let status = resp.status();
    if !status.is_success() {
        return Err(ChunkErr::Failed(format!("Server returned HTTP {}", status.as_u16())));
    }
    let headers = resp.headers().clone();
    let fname = headers
        .get(CONTENT_DISPOSITION)
        .and_then(|v| v.to_str().ok())
        .and_then(filename_from_disposition)
        .map(|s| sanitize_filename(&s));
    if status.as_u16() == 206 {
        let total = headers
            .get(CONTENT_RANGE)
            .and_then(|v| v.to_str().ok())
            .and_then(|s| s.rsplit('/').next())
            .and_then(|s| s.trim().parse::<u64>().ok());
        drop(resp);
        Ok((total.is_some(), total, fname))
    } else {
        let total = headers
            .get(CONTENT_LENGTH)
            .and_then(|v| v.to_str().ok())
            .and_then(|s| s.trim().parse::<u64>().ok());
        drop(resp);
        Ok((false, total, fname))
    }
}

async fn fetch_chunk(
    client: &reqwest::Client,
    url: &str,
    file: &std::fs::File,
    start: u64,
    end: u64,
    cancel: &CancellationToken,
) -> Result<(), ChunkErr> {
    let req = client
        .get(url)
        .header(RANGE, format!("bytes={}-{}", start, end))
        .header(ACCEPT_ENCODING, "identity");
    let resp = tokio::select! {
        _ = cancel.cancelled() => return Err(ChunkErr::Cancelled),
        r = tokio::time::timeout(Duration::from_secs(40), req.send()) => match r {
            Ok(Ok(resp)) => resp,
            Ok(Err(e)) => return Err(ChunkErr::Failed(short_err(&e.to_string()))),
            Err(_) => return Err(ChunkErr::Failed("Connection timed out".into())),
        }
    };
    if resp.status().as_u16() != 206 {
        return Err(ChunkErr::Failed(format!("Server returned HTTP {}", resp.status().as_u16())));
    }
    let mut stream = resp.bytes_stream();
    let mut pos = start;
    while pos <= end {
        let next = tokio::select! {
            _ = cancel.cancelled() => return Err(ChunkErr::Cancelled),
            r = tokio::time::timeout(Duration::from_secs(60), stream.next()) => match r {
                Ok(v) => v,
                Err(_) => return Err(ChunkErr::Failed("Transfer stalled".into())),
            }
        };
        let Some(item) = next else {
            break;
        };
        let bytes = item.map_err(|e| ChunkErr::Failed(short_err(&e.to_string())))?;
        if bytes.is_empty() {
            continue;
        }
        let remain = (end - pos + 1) as usize;
        let slice = if bytes.len() > remain { &bytes[..remain] } else { &bytes[..] };
        write_all_at(file, slice, pos).map_err(|e| ChunkErr::Failed(format!("Disk write failed: {}", short_err(&e.to_string()))))?;
        pos += slice.len() as u64;
    }
    if pos <= end {
        return Err(ChunkErr::Failed("Connection closed before the part finished".into()));
    }
    Ok(())
}

#[allow(clippy::too_many_arguments)]
async fn range_worker(
    client: reqwest::Client,
    url: String,
    file: std::fs::File,
    queue: Arc<Mutex<VecDeque<u32>>>,
    done: Arc<Mutex<HashSet<u32>>>,
    cancel: CancellationToken,
    shared: Arc<JobShared>,
    total: u64,
    chunk_size: u64,
) -> Option<String> {
    let mut failures = 0u32;
    let mut last_err: Option<String> = None;
    loop {
        if cancel.is_cancelled() {
            return last_err;
        }
        let idx = { queue.lock().unwrap().pop_front() };
        let Some(idx) = idx else {
            return last_err;
        };
        let start = idx as u64 * chunk_size;
        let end = (start + chunk_size).min(total) - 1;
        match fetch_chunk(&client, &url, &file, start, end, &cancel).await {
            Ok(()) => {
                done.lock().unwrap().insert(idx);
                failures = 0;
                shared.live.fetch_add(end - start + 1, Ordering::Relaxed);
            }
            Err(ChunkErr::Cancelled) => return last_err,
            Err(ChunkErr::Failed(e)) => {
                if cancel.is_cancelled() {
                    return last_err;
                }
                queue.lock().unwrap().push_front(idx);
                failures += 1;
                last_err = Some(e);
                if failures >= 5 {
                    return last_err;
                }
                tokio::select! {
                    _ = cancel.cancelled() => return last_err,
                    _ = tokio::time::sleep(Duration::from_millis(400 * failures as u64)) => {}
                }
            }
        }
    }
}

fn sync_done(engine: &Engine, id: u64, done: &Arc<Mutex<HashSet<u32>>>) -> u64 {
    let list: Vec<u32> = done.lock().unwrap().iter().copied().collect();
    update_job(engine, id, |j| {
        j.done_chunks = list;
        j.done_chunks.sort_unstable();
        j.downloaded = j.completed_bytes();
        j.downloaded
    })
    .unwrap_or(0)
}

async fn run_job(engine: Arc<Engine>, id: u64, cancel: CancellationToken, shared: Arc<JobShared>) {
    let Some(job0) = update_job(&engine, id, |j| j.clone()) else {
        return;
    };
    let url = job0.url.clone();

    // ---- Connect & probe (tries every enabled interface until one works) ----
    let targets = targets_for(&engine);
    let mut probe_ok: Option<(String, Option<IpAddr>, reqwest::Client, bool, Option<u64>, Option<String>)> = None;
    let mut last_err = String::from("No usable network interface");
    for (name, ip) in &targets {
        if cancel.is_cancelled() {
            break;
        }
        let client = match build_client(*ip) {
            Ok(c) => c,
            Err(e) => {
                last_err = format!("{}: {}", name, e);
                continue;
            }
        };
        match probe_target(&client, &url, &cancel).await {
            Ok((range, total, fname)) => {
                probe_ok = Some((name.clone(), *ip, client, range, total, fname));
                break;
            }
            Err(ChunkErr::Cancelled) => break,
            Err(ChunkErr::Failed(e)) => {
                last_err = format!("{}: {}", name, e);
            }
        }
    }

    if cancel.is_cancelled() {
        let _ = update_job(&engine, id, |j| {
            if j.status.is_active() {
                j.status = Status::Paused;
            }
        });
        engine.mark_dirty();
        return;
    }
    let Some((first_name, _first_ip, first_client, probe_range, probe_total, probe_fname)) = probe_ok else {
        update_job(&engine, id, |j| {
            j.status = Status::Error(format!("Could not connect: {}", last_err));
            j.speed = 0;
            j.active_conns = 0;
        });
        engine.mark_dirty();
        return;
    };

    // ---- Prepare job parameters ----
    let prep = {
        let mut st = engine.state.lock().unwrap();
        let dir = st.config.download_dir.clone();
        let conns = st.config.connections_per_network.clamp(1, 12);
        // Reserve a path that no other job (including one starting at the same moment) uses.
        let reserved: HashSet<PathBuf> = st
            .jobs
            .iter()
            .filter(|o| o.id != id)
            .filter_map(|o| o.final_path.clone())
            .collect();
        let Some(j) = st.jobs.iter_mut().find(|j| j.id == id) else {
            return;
        };
        if j.status != Status::Probing {
            return;
        }
        let _ = std::fs::create_dir_all(&dir);
        if j.final_path.is_none() {
            let fname = probe_fname.unwrap_or_else(|| filename_from_url(&url));
            let fname = sanitize_filename(&fname);
            let path = unique_path_avoiding(&dir, &fname, &reserved);
            j.final_path = Some(path);
            j.filename = fname;
        }
        let use_range = probe_range && probe_total.map(|t| t > 0).unwrap_or(false);
        let total = probe_total;
        // If the remote file changed since an earlier attempt, discard progress.
        let changed = j.total.is_some() && j.total != total && (j.range_supported || !j.done_chunks.is_empty());
        if changed {
            j.done_chunks.clear();
            j.chunk_size = 0;
            j.chunks_total = 0;
            j.downloaded = 0;
            if let Some(p) = &j.final_path {
                let _ = std::fs::remove_file(temp_path_for(p));
            }
        }
        j.range_supported = use_range;
        j.total = total;
        if use_range {
            let t = total.unwrap();
            if j.chunk_size == 0 || j.chunks_total == 0 || j.chunks_total != ((t + j.chunk_size.max(1) - 1) / j.chunk_size.max(1)) as u32 {
                let raw = (t / 128).clamp(512 * 1024, 16 * 1024 * 1024);
                let cs = ((raw + 65_535) / 65_536).max(1) * 65_536;
                j.chunk_size = cs;
                j.chunks_total = ((t + cs - 1) / cs) as u32;
            }
            let ct = j.chunks_total;
            j.done_chunks.retain(|&i| i < ct);
            j.done_chunks.sort_unstable();
            j.done_chunks.dedup();
            j.downloaded = j.completed_bytes();
        } else {
            j.chunk_size = 0;
            j.chunks_total = 0;
            j.done_chunks.clear();
            j.downloaded = 0;
        }
        j.status = Status::Downloading;
        j.completed_at = None;
        let _ = first_name;
        (j.clone(), conns)
    };
    let (job, conns) = prep;
    shared.live.store(job.downloaded, Ordering::Relaxed);
    engine.mark_dirty();

    let Some(final_path) = job.final_path.clone() else {
        return;
    };
    let temp_path = temp_path_for(&final_path);

    if job.range_supported {
        let total = job.total.unwrap_or(0);
        let chunk_size = job.chunk_size;
        let mut file = match std::fs::OpenOptions::new().create(true).write(true).read(true).open(&temp_path) {
            Ok(f) => f,
            Err(e) => {
                update_job(&engine, id, |j| {
                    j.status = Status::Error(format!("Cannot open temp file: {}", e));
                    j.active_conns = 0;
                });
                engine.mark_dirty();
                return;
            }
        };
        if file.set_len(total).is_err() {
            update_job(&engine, id, |j| {
                j.status = Status::Error("Not enough disk space or the folder is not writable".into());
                j.active_conns = 0;
            });
            engine.mark_dirty();
            return;
        }
        let done_set: HashSet<u32> = job.done_chunks.iter().copied().collect();
        let mut pending: VecDeque<u32> = (0..job.chunks_total).filter(|i| !done_set.contains(i)).collect();
        if pending.is_empty() {
            // Already complete from a previous run (e.g. app closed right before rename).
            drop(file);
            finalize_file(&engine, id, &temp_path, &final_path, total);
            return;
        }
        let queue = Arc::new(Mutex::new(pending.clone()));
        pending.clear();
        let done = Arc::new(Mutex::new(done_set));

        // One client (and `conns` workers) per enabled network interface.
        let mut futs: Vec<Pin<Box<dyn Future<Output = Option<String>> + Send>>> = Vec::new();
        for (name, ip) in &targets {
            let Ok(client) = build_client(*ip) else { continue };
            for _ in 0..conns {
                let Ok(handle) = file.try_clone() else { continue };
                let _ = name;
                futs.push(Box::pin(range_worker(
                    client.clone(),
                    url.clone(),
                    handle,
                    queue.clone(),
                    done.clone(),
                    cancel.clone(),
                    shared.clone(),
                    total,
                    chunk_size,
                )));
            }
        }
        drop(file);
        shared.conns.store(futs.len() as u32, Ordering::Relaxed);
        // While workers run, sync finished chunks to the job state every 2 seconds so progress
        // survives a crash or forced exit.
        let results = {
            let mut join = Box::pin(join_all(futs));
            loop {
                tokio::select! {
                    res = &mut join => break res,
                    _ = tokio::time::sleep(Duration::from_secs(2)) => {
                        sync_done(&engine, id, &done);
                        engine.mark_dirty();
                    }
                }
            }
        };
        shared.conns.store(0, Ordering::Relaxed);
        let completed_bytes = sync_done(&engine, id, &done);
        let remaining = queue.lock().unwrap().len();
        let cancelled = cancel.is_cancelled();
        if cancelled {
            update_job(&engine, id, |j| {
                if j.status.is_active() {
                    j.status = Status::Paused;
                }
                j.downloaded = completed_bytes;
                j.speed = 0;
                j.active_conns = 0;
            });
            if let Some(j) = engine.state.lock().unwrap().jobs.iter().find(|j| j.id == id).cloned() {
                if j.status == Status::Paused {
                    shared.live.store(completed_bytes, Ordering::Relaxed);
                }
            }
            engine.mark_dirty();
            return;
        }
        if remaining == 0 {
            shared.live.store(total, Ordering::Relaxed);
            finalize_file(&engine, id, &temp_path, &final_path, total);
        } else {
            let err = results.into_iter().flatten().next().unwrap_or_else(|| "Download stalled".to_string());
            update_job(&engine, id, |j| {
                j.status = Status::Error(err);
                j.downloaded = completed_bytes;
                j.speed = 0;
                j.active_conns = 0;
            });
            engine.mark_dirty();
        }
    } else {
        // ---- Server does not support byte ranges: single stream to a temp file ----
        shared.conns.store(1, Ordering::Relaxed);
        shared.live.store(0, Ordering::Relaxed);
        let result = stream_single(&first_client, &url, &temp_path, &cancel, &shared).await;
        shared.conns.store(0, Ordering::Relaxed);
        match result {
            Ok(written) => {
                shared.live.store(written, Ordering::Relaxed);
                let _ = update_job(&engine, id, |j| {
                    j.total = Some(written);
                });
                finalize_file(&engine, id, &temp_path, &final_path, written);
            }
            Err(ChunkErr::Cancelled) => {
                let _ = std::fs::remove_file(&temp_path);
                update_job(&engine, id, |j| {
                    if j.status.is_active() {
                        j.status = Status::Paused;
                    }
                    j.downloaded = 0;
                    j.speed = 0;
                    j.active_conns = 0;
                });
                shared.live.store(0, Ordering::Relaxed);
                engine.mark_dirty();
            }
            Err(ChunkErr::Failed(e)) => {
                let _ = std::fs::remove_file(&temp_path);
                update_job(&engine, id, |j| {
                    j.status = Status::Error(e);
                    j.downloaded = 0;
                    j.speed = 0;
                    j.active_conns = 0;
                });
                shared.live.store(0, Ordering::Relaxed);
                engine.mark_dirty();
            }
        }
    }
}

async fn stream_single(
    client: &reqwest::Client,
    url: &str,
    temp_path: &PathBuf,
    cancel: &CancellationToken,
    shared: &Arc<JobShared>,
) -> Result<u64, ChunkErr> {
    let mut file = tokio::fs::File::create(temp_path)
        .await
        .map_err(|e| ChunkErr::Failed(format!("Cannot create temp file: {}", e)))?;
    let req = client.get(url).header(ACCEPT_ENCODING, "identity");
    let resp = tokio::select! {
        _ = cancel.cancelled() => return Err(ChunkErr::Cancelled),
        r = tokio::time::timeout(Duration::from_secs(40), req.send()) => match r {
            Ok(Ok(resp)) => resp,
            Ok(Err(e)) => return Err(ChunkErr::Failed(short_err(&e.to_string()))),
            Err(_) => return Err(ChunkErr::Failed("Connection timed out".into())),
        }
    };
    if !resp.status().is_success() {
        return Err(ChunkErr::Failed(format!("Server returned HTTP {}", resp.status().as_u16())));
    }
    let mut stream = resp.bytes_stream();
    let mut written: u64 = 0;
    loop {
        let next = tokio::select! {
            _ = cancel.cancelled() => return Err(ChunkErr::Cancelled),
            r = tokio::time::timeout(Duration::from_secs(60), stream.next()) => match r {
                Ok(v) => v,
                Err(_) => return Err(ChunkErr::Failed("Transfer stalled".into())),
            }
        };
        let Some(item) = next else { break };
        let bytes = item.map_err(|e| ChunkErr::Failed(short_err(&e.to_string())))?;
        if bytes.is_empty() {
            continue;
        }
        file.write_all(&bytes)
            .await
            .map_err(|e| ChunkErr::Failed(format!("Disk write failed: {}", e)))?;
        written += bytes.len() as u64;
        shared.live.store(written, Ordering::Relaxed);
    }
    file.flush().await.map_err(|e| ChunkErr::Failed(format!("Disk flush failed: {}", e)))?;
    Ok(written)
}

fn finalize_file(engine: &Engine, id: u64, temp_path: &PathBuf, final_path: &PathBuf, total: u64) {
    if final_path.exists() {
        let _ = std::fs::remove_file(final_path);
    }
    let rename = std::fs::rename(temp_path, final_path);
    update_job(engine, id, |j| {
        j.speed = 0;
        j.active_conns = 0;
        match &rename {
            Ok(()) => {
                j.status = Status::Completed;
                j.completed_at = Some(now_ts());
                j.total = Some(total);
                j.downloaded = total;
            }
            Err(e) => {
                j.status = Status::Error(format!("Could not finish file: {}", e));
            }
        }
    });
    engine.mark_dirty();
}
