// TaKaDL Chrome extension: talks to the TaKaDL desktop app over a loopback HTTP bridge.
// The app listens on 127.0.0.1 starting at port 37127 and the extension probes the same list.

const PORTS = Array.from({ length: 12 }, (_, i) => 37127 + i);
const CLIENT_HEADER = { "X-TaKaDL-Client": "extension" };

let cachedPort = null;
// Downloads that Chrome started because the user asked to keep them there, so they are not
// intercepted again by the downloads.onCreated listener.
const selfDownloads = new Set();

// URLs we already handled. Chrome can re-create an unfinished download when it restarts,
// which used to reopen a prompt for every old link. Remembering them for a while stops that.
const HANDLED_KEY = "handledUrls";
const HANDLED_TTL_MS = 6 * 60 * 60 * 1000; // 6 hours
const HANDLED_MAX = 300;
// Chrome re-creates unfinished downloads right after it starts. Only during this short
// window after startup do we quietly drop links we already handled; later on, downloading
// the same link again by hand should open the prompt as usual.
const STARTUP_GRACE_MS = 30 * 1000;
let startupGraceUntil = 0;

async function ping(port) {
  try {
    const r = await fetch(`http://127.0.0.1:${port}/api/ping`, {
      headers: CLIENT_HEADER,
      cache: "no-store",
    });
    if (!r.ok) return null;
    const j = await r.json();
    return j && j.app === "TaKaDL" ? j : null;
  } catch (e) {
    return null;
  }
}

async function findPort() {
  if (cachedPort && (await ping(cachedPort))) return cachedPort;
  cachedPort = null;
  const stored = await chrome.storage.local.get("takadlPort");
  const saved = stored && stored.takadlPort;
  if (saved && (await ping(saved))) {
    cachedPort = saved;
    return cachedPort;
  }
  for (const p of PORTS) {
    if (await ping(p)) {
      cachedPort = p;
      await chrome.storage.local.set({ takadlPort: p });
      return p;
    }
  }
  return null;
}

async function sendToApp(payload) {
  const port = await findPort();
  if (!port) return { ok: false, error: "not-running" };
  try {
    const r = await fetch(`http://127.0.0.1:${port}/api/add`, {
      method: "POST",
      headers: { "Content-Type": "application/json", ...CLIENT_HEADER },
      body: JSON.stringify(payload),
    });
    return await r.json();
  } catch (e) {
    cachedPort = null;
    return { ok: false, error: String(e) };
  }
}

async function pickFolder() {
  const port = await findPort();
  if (!port) return { ok: false, error: "not-running" };
  try {
    const r = await fetch(`http://127.0.0.1:${port}/api/pick-folder`, {
      method: "POST",
      headers: CLIENT_HEADER,
    });
    return await r.json();
  } catch (e) {
    cachedPort = null;
    return { ok: false, error: String(e) };
  }
}

async function showApp() {
  const port = await findPort();
  if (!port) return { ok: false, error: "not-running" };
  try {
    await fetch(`http://127.0.0.1:${port}/api/show`, {
      method: "POST",
      headers: CLIENT_HEADER,
    });
    return { ok: true };
  } catch (e) {
    cachedPort = null;
    return { ok: false, error: String(e) };
  }
}

// Hands a link to the running app so TaKaDL shows its own "Add link" window. The extension
// only falls back to its own page inside Chrome when the app cannot take the link.
async function askApp(url, filename) {
  const port = await findPort();
  if (!port) return { ok: false, error: "not-running" };
  try {
    const r = await fetch(`http://127.0.0.1:${port}/api/prompt`, {
      method: "POST",
      headers: { "Content-Type": "application/json", ...CLIENT_HEADER },
      body: JSON.stringify({ url: url, filename: filename || "" }),
    });
    return await r.json();
  } catch (e) {
    cachedPort = null;
    return { ok: false, error: String(e) };
  }
}

async function handToApp(url, filename) {
  const res = await askApp(url, filename);
  if (res && res.ok) return true;
  openPrompt(url, filename);
  return false;
}

// ---- Handled-URL memory (prevents replay after a Chrome restart) ----
async function loadHandled() {
  const stored = await chrome.storage.local.get(HANDLED_KEY);
  const map = stored && stored[HANDLED_KEY];
  return map && typeof map === "object" ? map : {};
}

async function rememberHandled(url) {
  const map = await loadHandled();
  const now = Date.now();
  map[url] = now;
  // Drop old entries and cap the size so storage never grows without limit.
  const entries = Object.entries(map)
    .filter(([, t]) => now - t < HANDLED_TTL_MS)
    .sort((a, b) => b[1] - a[1])
    .slice(0, HANDLED_MAX);
  const fresh = {};
  for (const [u, t] of entries) fresh[u] = t;
  await chrome.storage.local.set({ [HANDLED_KEY]: fresh });
}

async function wasHandledRecently(url) {
  const map = await loadHandled();
  const t = map[url];
  return typeof t === "number" && Date.now() - t < HANDLED_TTL_MS;
}

async function forgetHandled(url) {
  const map = await loadHandled();
  if (!(url in map)) return;
  delete map[url];
  await chrome.storage.local.set({ [HANDLED_KEY]: map });
}

function promptUrl(url, filename) {
  const base = chrome.runtime.getURL("prompt.html");
  const q = `url=${encodeURIComponent(url || "")}&filename=${encodeURIComponent(filename || "")}`;
  return `${base}?${q}`;
}

function openPrompt(url, filename) {
  // Fallback only: used when TaKaDL is not reachable, because then the app cannot show its own
  // window. A popup has no tabs or address bar, so it still reads like a small dialog.
  const type = "popup";
  const w = 660;
  const h = 430;
  chrome.windows.getLastFocused({}, (win) => {
    let left = 120;
    let top = 100;
    if (win && typeof win.left === "number" && typeof win.width === "number") {
      left = Math.max(0, Math.round(win.left + (win.width - w) / 2));
      top = Math.max(0, Math.round(win.top + (win.height - h) / 2));
    }
    chrome.windows.create(
      {
        url: promptUrl(url, filename),
        type: type,
        width: w,
        height: h,
        left,
        top,
        focused: true,
      },
      (created) => {
        // Some Chrome builds ignore the bounds above; enforce them once more so the
        // window always comes out rectangular and centered.
        if (created && typeof created.id === "number") {
          chrome.windows.update(created.id, { left, top, width: w, height: h, focused: true });
        }
      }
    );
  });
}

function downloadInChrome(url) {
  if (!url) return;
  selfDownloads.add(url);
  chrome.downloads.download({ url }, () => {
    // Drop the guard shortly after so the same URL can be intercepted again later.
    setTimeout(() => selfDownloads.delete(url), 15000);
  });
}

async function interceptionEnabled() {
  const s = await chrome.storage.local.get({ interceptDownloads: true });
  return s.interceptDownloads !== false;
}

chrome.downloads.onCreated.addListener(async (item) => {
  if (!item || !item.url || !/^https?:/i.test(item.url)) return;
  const url = item.url;
  if (selfDownloads.has(url)) {
    selfDownloads.delete(url);
    return;
  }
  if (!(await interceptionEnabled())) return;
  // Only take over when TaKaDL is actually running; otherwise let Chrome download normally.
  const port = await findPort();
  if (!port) return;

  // A download Chrome re-creates after a restart for a link we already handled: remove it
  // quietly instead of opening the prompt again. Outside the startup window a new download
  // of the same link is a real user action and gets the prompt normally.
  if (Date.now() < startupGraceUntil && (await wasHandledRecently(url))) {
    try {
      await chrome.downloads.cancel(item.id);
    } catch (e) {}
    try {
      await chrome.downloads.erase({ id: item.id });
    } catch (e) {}
    return;
  }

  await rememberHandled(url);
  try {
    await chrome.downloads.cancel(item.id);
  } catch (e) {
    // Already finished or canceled.
  }
  try {
    await chrome.downloads.erase({ id: item.id });
  } catch (e) {
    // Nothing to erase.
  }
  await handToApp(url, item.filename || "");
});

function buildMenus() {
  chrome.contextMenus.removeAll(() => {
    chrome.contextMenus.create({
      id: "takadl-link",
      title: "Add link to TaKaDL",
      contexts: ["link"],
    });
    chrome.contextMenus.create({
      id: "takadl-media",
      title: "Add this file link to TaKaDL",
      contexts: ["video", "audio", "image"],
    });
    chrome.contextMenus.create({
      id: "takadl-page",
      title: "Add this page link to TaKaDL",
      contexts: ["page"],
    });
  });
}

chrome.runtime.onInstalled.addListener(buildMenus);
chrome.runtime.onStartup.addListener(() => {
  startupGraceUntil = Date.now() + STARTUP_GRACE_MS;
  buildMenus();
});

chrome.contextMenus.onClicked.addListener((info) => {
  const url = info.linkUrl || info.srcUrl || info.pageUrl;
  if (url) handToApp(url, "");
});

chrome.runtime.onMessage.addListener((msg, _sender, sendResponse) => {
  if (!msg || typeof msg.type !== "string") return false;
  switch (msg.type) {
    case "add":
      sendToApp(msg.payload || {}).then(sendResponse);
      return true;
    case "show":
      showApp().then(sendResponse);
      return true;
    case "status":
      pingAny().then(sendResponse);
      return true;
    case "pick-folder":
      pickFolder().then(sendResponse);
      return true;
    case "chrome-download":
      // The user chose Chrome for this link, so a restored copy must not be dropped at startup.
      forgetHandled(msg.url || "");
      downloadInChrome(msg.url);
      sendResponse({ ok: true });
      return false;
    case "open-prompt":
      handToApp(msg.url || "", msg.filename || "");
      sendResponse({ ok: true });
      return false;
    default:
      return false;
  }
});

async function pingAny() {
  const port = await findPort();
  if (!port) return { ok: false };
  const info = await ping(port);
  return { ok: !!info, port: port, download_dir: info ? info.download_dir : "" };
}
