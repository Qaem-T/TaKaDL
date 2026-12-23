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
- **Add to Time queue** — every paused (or failed) download has an **Add to Time queue** button. Files placed there stay paused and are downloaded only inside the armed **Time** window, so something you started with **Download now** and paused by mistake can wait for the scheduled time instead of running now. Use **Remove from Time** to take it out again. Paused downloads that are not in the Time queue never start on their own and do not keep the PC awake.
- **Time window** — the **Time** section in Settings takes a date (or **Every day**) plus **Start time** and **End time**, chosen from 24-hour hour and minute select boxes (00:00 is midnight, 03:00 is 3 AM, 17:00 is 5 PM). The app uses a Windows waitable timer with resume support, enables "Allow wake timers" on the active power plan, starts the Time queue at the start time, stops at the end time, and runs the chosen power action when the Time queue finishes inside that window or when the end time is reached. If Windows does not wake the PC on time, the scheduled downloads start as soon as the PC is running again. Settings start hidden; use **Settings** / **Hide settings** in the header to show or hide the panel.
- **Tray icon** — closing the window hides TaKaDL from the taskbar into a tray icon while downloads or the Time schedule keep running. Click the tray icon to reopen the window; right-click it for **Open App** / **Pause All** / **Resume All** / **Exit App**. **Exit App** quits for real.
- **File details and tidy names** — long file names are cut off with "..." instead of covering the action buttons (hover to see the full name). Every card has a **Details** button that opens a box with the file name, type, size, status, date added, finish date, bytes downloaded, folder, full path and link.
- **Start with Windows** — the **General** panel has a toggle that starts TaKaDL automatically when you sign in, minimized to the tray icon with no taskbar button so the window does not pop up. It can be switched off at any time.
- **Light and dark theme** — the moon/sun button in the header switches between the dark theme and a light theme. The choice is saved immediately, so the app opens in the theme you left it in.
- **Settings that save themselves** — every change (theme, download folder, concurrency, adapters, Windows startup, Time schedule form) is written to `state.json` right away and restored on the next launch. There is no Save button.
- **Installer with folder and shortcut choices** — `TaKaDL-Setup-<version>.exe` installs the whole app into one clean `TaKaDL` folder. It lets you choose the install folder and whether to create a Start Menu shortcut and a Desktop shortcut.
- **Chrome extension** — the installer also ships a small Chrome extension in the `extension` folder. Load it once in Chrome, and every download link you click opens a small centered window that sends the link to TaKaDL (auto-filled file name, **Save to** folder with a **Browse...** button, **Add to queue**, **Download now**, or **Let Chrome download**). **Add to queue** really leaves the file paused in TaKaDL until you press Start, even when auto-start is on. TaKaDL remembers links it already handled, so reopened Chrome does not ask about old downloads again (a new click on the same link still opens the window). The app shows a short first-run card that explains how to install it.
- **Elevation without repeated prompts** — the first launch asks Windows once to register a Scheduled Task with highest privileges. Every later launch, and the optional sign-in autostart, runs through that task, so no further administrator prompt appears. No manifest `requireAdministrator` flag is used.
- **Small and fast** — Rust + `eframe`/`egui` (OpenGL), `reqwest` + `tokio`, JSON persistence instead of SQLite. Release builds use fat LTO and are stripped. The network runtime uses a single worker thread with a 1 MiB stack to keep memory use low.

## Usage

1. Download **`TaKaDL-Setup-<version>.exe`** from the [latest release](../../releases/latest) and run it. Choose where to install (TaKaDL always keeps its files inside one folder named `TaKaDL`), tick or clear the Start Menu and Desktop shortcut boxes, and finish. Prefer a portable copy? Download `TaKaDL.exe` instead and run it from anywhere. The very first launch asks for administrator approval once; after that TaKaDL starts without prompts.
2. Paste one or more links into **Add links** and press **Add link** (it reads **Add all links (N)** when several are detected), or just Start if auto-start is on. **Download now** adds the pasted links to the top of the queue and starts them immediately even when auto-start is off.
3. Optional: use **Change folder** beside the buttons to choose where new downloads are saved.
4. Watch progress per job: status, speed, percentage, and action buttons (Open, Open folder, Pause, Resume, Remove, Details). If you pressed **Download now** but changed your mind, press **Pause** and then **Add to Time queue** on that card; it will download only during the Time window you set.
5. Optional: open the right-hand panel with **Settings** and pick the download folder, concurrency, which adapters to use, Windows startup, and the **Time** schedule. Press **Hide settings** to close it again. Everything you change is saved at once; the moon/sun button in the header flips the theme.

### Chrome extension

TaKaDL can take over the downloads you start in Google Chrome:

1. On the first launch, TaKaDL shows a card called **Download from Chrome too**. Press **Show extension folder**, then **Open chrome://extensions**.
2. In Chrome, turn on **Developer mode** (top right), click **Load unpacked**, and choose the `extension` folder that is next to `TaKaDL.exe`. Using the portable exe instead? Download `TaKaDL-extension-<version>.zip` from the release, extract it, and load that folder.
3. Click any download link in Chrome. TaKaDL cancels Chrome's own download and opens a small centered window with the link already filled in: choose or browse a **Save to** folder, then click **Add to queue** (stays paused until you start it in TaKaDL), **Download now**, or **Let Chrome download**. To use a folder other than the main download folder, press **Browse...**; the folder picker opens and the chosen folder applies to that one download.
4. You can also right-click any link or image and choose **Add link to TaKaDL**, or click the TaKaDL toolbar icon to paste several links at once.

The extension talks to TaKaDL over `127.0.0.1` only (ports 37127 and up) and only while TaKaDL is running. The **Chrome extension** section in Settings shows the port and whether the extension is connected, and can show the intro card again.

### Command line

```
TaKaDL.exe --version            # print version
TaKaDL.exe --list-interfaces    # list adapters currently usable for aggregation
```

### Where things are stored

| What | Where |
| --- | --- |
| Jobs, settings, download queue | `%APPDATA%\TaKaDL\state.json` (plus `.bak`); an armed schedule lives in memory while the app runs |
| Elevated launcher and optional sign-in autostart | Windows Task Scheduler tasks `TaKaDL Elevated` and `TaKaDL Autostart` |
| Chrome extension bridge | `127.0.0.1` port 37127 (next free port if busy), while TaKaDL is running |
| Downloads | `%USERPROFILE%\Downloads\TaKaDL` by default (configurable) |
| Partial downloads | `<target>.takadl` next to the final file, removed on completion/removal |

## Wake timer notes

- Wake timers rely on the Windows firmware/OS supporting wake from sleep. Hibernation wake works through the same timer. When a schedule is armed TaKaDL turns on "Allow wake timers" for the active power plan (both plugged in and on battery). If Windows still does not wake the PC at the scheduled moment, the scheduled downloads start as soon as the PC wakes up again (for example when you open the lid).
- TaKaDL always runs elevated. The first launch registers a hidden **TaKaDL Elevated** Scheduled Task (highest privileges, interactive user) through a one-time UAC prompt; direct launches and the optional **TaKaDL Autostart** logon task reuse it, so they never show UAC again. If the exe is moved, the first launch from the new path asks once to refresh the task. **Start** arms the schedule and **Stop** cancels both the timer and any waiting power action.
- Pick **Date** for a one-off night or **Every day** to repeat; with **Every day** the date box is dimmed and the next occurrence is used. End time can be earlier than start time, which means the window runs past midnight.
- Only downloads added to the Time queue start when the Time window opens; plain paused items are left alone. If every Time queue download finishes before the end time (none failed or paused), the chosen power action runs right away. At the end time any unfinished downloads are paused and the power action runs. **Do nothing** keeps the PC on. So the next **Every day** run continues from where downloads were paused.
- In **Every day** mode the next day's timer is armed as soon as the current one fires, so the laptop can wake again after sleeping.
- Closing the window hides TaKaDL into a tray icon only; it does not appear in the taskbar. Click the tray icon to show the window again, or right-click it and choose **Open App**, **Pause All**, **Resume All** or **Exit App** to control or quit it.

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

### Build the installer

The installer is an [Inno Setup](https://jrsoftware.org/isinfo.php) script at `installer\TaKaDL.iss`. After a release build, copy the exe into `dist` and compile:

```powershell
New-Item -ItemType Directory -Force dist | Out-Null
Copy-Item target\release\TaKaDL.exe dist\TaKaDL.exe -Force
& "C:\Program Files (x86)\Inno Setup 6\ISCC.exe" installer\TaKaDL.iss
# output: dist\TaKaDL-Setup-<version>.exe
```

Update `MyAppVersion` in `installer\TaKaDL.iss` when you bump the version in `Cargo.toml`, then attach `TaKaDL-Setup-<version>.exe` to the GitHub release alongside `TaKaDL.exe`. The installer also copies the whole `extension\` folder into `{app}\extension` and uninstalls it again. For portable-exe users, zip the extension too:

```powershell
Compress-Archive -Path extension\* -DestinationPath dist\TaKaDL-extension-<version>.zip -Force
```

## Limitations

- Windows 10/11 x64 only.
- A network adapter is only used for aggregation when it is `Up` and has an IPv4 default gateway. Interfaces without a gateway (for example a tunnel that is not the default route) are ignored. Wi-Fi, wired Ethernet and USB-tethered phones that received a DHCP lease from Windows all qualify.
- HTTPS uses the system-native TLS stack through `native-tls`. Servers that do not support byte ranges are downloaded with a single connection.
- The wake timer cannot be tested in CI; verify it once on your own laptop.

## License

MIT — see [LICENSE](LICENSE).
