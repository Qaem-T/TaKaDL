// Toolbar popup: paste links, choose behavior, see TaKaDL status.

const linksEl = document.getElementById("links");
const statusEl = document.getElementById("status");
const addBtn = document.getElementById("add");
const nowBtn = document.getElementById("now");
const openAppBtn = document.getElementById("openApp");
const interceptEl = document.getElementById("intercept");

function setStatus(text, kind) {
  statusEl.textContent = text;
  statusEl.className = "status" + (kind ? " " + kind : "");
}

function refreshStatus() {
  chrome.runtime.sendMessage({ type: "status" }, (res) => {
    if (res && res.ok) {
      setStatus(`TaKaDL is running on port ${res.port}.`, "ok");
    } else {
      setStatus("TaKaDL is not running. Open it to send links.", "err");
    }
  });
}

chrome.storage.local.get({ interceptDownloads: true }, (s) => {
  interceptEl.checked = s.interceptDownloads !== false;
});

interceptEl.addEventListener("change", () => {
  chrome.storage.local.set({ interceptDownloads: interceptEl.checked });
});

function send(startNow) {
  const text = linksEl.value.trim();
  if (!text) {
    setStatus("Paste at least one link first.", "err");
    return;
  }
  addBtn.disabled = true;
  nowBtn.disabled = true;
  setStatus("Sending to TaKaDL...");
  chrome.runtime.sendMessage(
    { type: "add", payload: { text: text, start_now: startNow, queue: !startNow } },
    (res) => {
    addBtn.disabled = false;
    nowBtn.disabled = false;
    if (res && res.ok) {
      const n = res.added || 0;
      setStatus(startNow ? `Started ${n} download(s) in TaKaDL.` : `Added ${n} link(s) to TaKaDL.`, "ok");
      linksEl.value = "";
    } else if (res && res.error === "not-running") {
      setStatus("TaKaDL is not running. Open it, then try again.", "err");
    } else {
      setStatus("TaKaDL did not accept the link. Try again.", "err");
    }
  });
}

addBtn.addEventListener("click", () => send(false));
nowBtn.addEventListener("click", () => send(true));

openAppBtn.addEventListener("click", () => {
  chrome.runtime.sendMessage({ type: "show" }, (res) => {
    if (res && res.ok) {
      setStatus("TaKaDL window brought to the front.", "ok");
    } else {
      setStatus("TaKaDL is not running. Start TaKaDL from the Start Menu.", "err");
    }
  });
});

refreshStatus();
linksEl.focus();
