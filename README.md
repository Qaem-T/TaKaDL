# TaKaDL

A lightweight, native Windows download manager written in Rust. Small footprint, no WebView, no Electron, no runtime to install — just one `TaKaDL.exe`.

![platform](https://img.shields.io/badge/platform-Windows%2010%2F11%20x64-blue) ![language](https://img.shields.io/badge/language-Rust-orange)

## Features

- **Multi-network aggregation** — every active adapter that has a default gateway (Wi-Fi, Ethernet, USB-tethered phone, etc.) gets its own set of connections, and a single file is split into byte-range chunks that all adapters download together. More connected networks = more combined speed. Enable or disable each adapter from the **Networks** panel.
- **Parallel chunked downloads** — files are split into 512 KB–16 MB chunks (target ~128 chunks) with automatic size probing from `Content-Range`. Chunks are fetched by a work-stealing pool and written in place, so partial progress is never lost.
- **Resume, pause, retry** — unfinished downloads survive app restarts via `.%APPDATA%\TaKaDL\state.json`; the partial file lives next to the target as `<name>.takadl` and is renamed atomically when complete.
- **Graceful fallback** — servers that ignore `Range` (e.g. some CDN speed-test endpoints) are downloaded as a single stream; flaky adapters retry 5 times and drop out while the others keep going.
- **One-paste bulk links** — paste any text with one or many links; every `http(s)` URL is detected at once (duplicates and surrounding punctuation are handled).
- **Queue controls** — sequential or concurrent downloads (1–5 at a time), per-network connection count (1–12), auto-start toggle, Start all / Pause all.
- **Wake from sleep, then Sleep / Hibernate / Shut down** — arm a local date + time; the app uses a Windows waitable timer with resume support, starts the whole queue, then runs the chosen power action when the queue finishes or a time limit is reached. It runs as standard user; arming the timer and performing power actions need elevation, and the UI has a **Restart as administrator** button.
- **Small and fast** — Rust + `eframe`/`egui` (OpenGL), `reqwest` + `tokio`, JSON persistence instead of SQLite. Release builds use fat LTO and are stripped.

## Usage

1. Download `TaKaDL.exe` from the [latest release](../../releases/latest) and run it. No installer is required.
2. Paste one or more links into **Add links** and press **Add all links** (or just Start if auto-start is on).
3. Watch progress per job: status, speed, percentage, and action buttons (Open, Open folder, Remove, Retry).
4. Optional: pick the download folder, concurrency, which adapters to use, and a wake schedule in the right-hand panel.

### Command line

```
TaKaDL.exe --version            # print version
TaKaDL.exe --list-interfaces    # list adapters currently usable for aggregation
```

### Where things are stored

| What | Where |
| --- | --- |
| Settings, queue, wake schedule | `%APPDATA%\TaKaDL\state.json` (plus `.bak`) |
| Downloads | `%USERPROFILE%\Downloads\TaKaDL` by default (configurable) |
| Partial downloads | `<target>.takadl` next to the final file, removed on completion/removal |

## Wake timer notes

- Wake timers rely on the Windows firmware/OS supporting wake from sleep. Hibernation wake works through the same timer; some laptops need "Allow wake timers" enabled in Power Options.
- Arming the timer requires administrator rights (the app enables `SeShutdownPrivilege` in its own elevated process). Use **Restart as administrator** in the app.
- Windows cannot wake a fully shut-down machine with this timer. Use **Sleep** or **Hibernate** as the action before leaving.
- After waking, the queue is started automatically; when every job is finished (and none is paused) the chosen power action runs. Failed jobs count as finished attempts and are reported in the status message, so one broken link does not keep the PC awake forever. If a time limit is set, pending jobs are paused and the action runs after the time limit elapses.
- Closing the window while downloads are active or a schedule is armed minimizes the app to the taskbar; use **Exit** to really quit.

## Build from source

Requirements: Rust (stable, GNU toolchain `x86_64-pc-windows-gnu` works without admin) and binutils (`dlltool.exe`, `as.exe`, `ld.exe`) on `PATH`.

```powershell
cargo build --release
# output: target\release\TaKaDL.exe
```

If `dlltool` fails to start because of the rustup self-contained binutils, point Cargo at a working copy:

```powershell
$env:RUSTFLAGS = "-C dlltool=D:\path\to\bin\dlltool.exe"
cargo build --release
```

Run unit tests with `cargo test`.

## Limitations

- Windows 10/11 x64 only.
- A network adapter is only used for aggregation when it is `Up` and has an IPv4 default gateway. Interfaces without a gateway (for example a tunnel that is not the default route) are ignored. Wi-Fi, wired Ethernet and USB-tethered phones that received a DHCP lease from Windows all qualify.
- HTTPS uses the system-native TLS stack through `native-tls`. Servers that do not support byte ranges are downloaded with a single connection.
- The wake timer cannot be tested in CI; verify it once on your own laptop.

## License

MIT — see [LICENSE](LICENSE).
