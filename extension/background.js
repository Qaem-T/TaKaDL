// TaKaDL Chrome extension: talks to the TaKaDL desktop app over a loopback HTTP bridge.
// The app listens on 127.0.0.1 starting at port 37127 and the extension probes the same list.

const PORTS = Array.from({ length: 12 }, (_, i) => 37127 + i);
const CLIENT_HEADER = { "X-TaKaDL-Client": "extension" };

let cachedPort = null;
// Downloads that Chrome started because the user asked to keep them there, so they are not
// intercepted again by the downloads.onCreated listener.
const selfDownloads = new Set();

async function ping(port) {
  try {
    const r = await fetch(`http://127.0.0.1:${port}/api/ping`, {
      headers: CLIENT_HEADER,
      cache: "no-store",
    });
    if (!r.ok) return false;
    const j = await r.json();
    return !!(j && j.app === "TaKaDL");
  } catch (e) {
    return false;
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

function promptUrl(url, filename) {
  const base = chrome.runtime.getURL("prompt.html");
  const q = `url=${encodeURIComponent(url || "")}&filename=${encodeURIComponent(filename || "")}`;
  return `${base}?${q}`;
}

function openPrompt(url, filename) {
  chrome.windows.create({
    url: promptUrl(url, filename),
    type: "popup",
    width: 440,
    height: 340,
    focused: true,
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
  if (selfDownloads.has(item.url)) {
    selfDownloads.delete(item.url);
    return;
  }
  if (!(await interceptionEnabled())) return;
  // Only take over when TaKaDL is actually running; otherwise let Chrome download normally.
  const port = await findPort();
  if (!port) return;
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
  openPrompt(item.url, item.filename || "");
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
chrome.runtime.onStartup.addListener(buildMenus);

chrome.contextMenus.onClicked.addListener((info) => {
  const url = info.linkUrl || info.srcUrl || info.pageUrl;
  if (url) openPrompt(url, "");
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
      findPort().then((port) => sendResponse({ ok: !!port, port: port }));
      return true;
    case "chrome-download":
      downloadInChrome(msg.url);
      sendResponse({ ok: true });
      return false;
    case "open-prompt":
      openPrompt(msg.url || "", msg.filename || "");
      sendResponse({ ok: true });
      return false;
    default:
      return false;
  }
});
