// Small window shown when Chrome starts a download while TaKaDL is running.

const params = new URLSearchParams(location.search);
const urlField = document.getElementById("url");
const nameField = document.getElementById("filename");
const folderField = document.getElementById("folder");
const statusEl = document.getElementById("status");
const addBtn = document.getElementById("add");
const nowBtn = document.getElementById("now");
const keepBtn = document.getElementById("keep");
const browseBtn = document.getElementById("browse");

urlField.value = params.get("url") || "";
nameField.value = (params.get("filename") || "").split(/[\\/]/).pop() || "";

function setStatus(text, kind) {
  statusEl.textContent = text;
  statusEl.className = "status" + (kind ? " " + kind : "");
}

function busy(on) {
  addBtn.disabled = on;
  nowBtn.disabled = on;
  browseBtn.disabled = on;
}

chrome.runtime.sendMessage({ type: "status" }, (res) => {
  if (res && res.ok) {
    if (res.download_dir) folderField.placeholder = res.download_dir;
    setStatus(`TaKaDL is running on port ${res.port}.`, "ok");
  } else {
    setStatus("TaKaDL is not running. Open TaKaDL first, then try again.", "err");
  }
});

browseBtn.addEventListener("click", () => {
  busy(true);
  setStatus("Pick a folder in the folder dialog...");
  chrome.runtime.sendMessage({ type: "pick-folder" }, (res) => {
    busy(false);
    if (res && res.ok && res.path) {
      folderField.value = res.path;
      setStatus("Folder selected.", "ok");
    } else if (res && res.error === "not-running") {
      setStatus("TaKaDL is not running. Open it, then try again.", "err");
    } else {
      setStatus("No folder chosen. The default folder will be used.", "err");
    }
  });
});

async function add(startNow) {
  const url = urlField.value.trim();
  if (!/^https?:/i.test(url)) {
    setStatus("Enter a valid http(s) link.", "err");
    return;
  }
  busy(true);
  setStatus("Sending to TaKaDL...");
  chrome.runtime.sendMessage(
    {
      type: "add",
      payload: {
        url: url,
        filename: nameField.value.trim(),
        folder: folderField.value.trim(),
        start_now: startNow,
        // "Add to queue" must not start the download, even if TaKaDL auto-starts new links.
        queue: !startNow,
      },
    },
    (res) => {
      busy(false);
      if (res && res.ok) {
        setStatus(startNow ? "Downloading in TaKaDL." : "Added to the queue in TaKaDL.", "ok");
        setTimeout(() => window.close(), 900);
      } else if (res && res.error === "not-running") {
        setStatus("TaKaDL is not running. Open it, then try again.", "err");
      } else {
        setStatus("TaKaDL did not accept the link. Try again.", "err");
      }
    }
  );
}

addBtn.addEventListener("click", () => add(false));
nowBtn.addEventListener("click", () => add(true));

keepBtn.addEventListener("click", () => {
  const url = urlField.value.trim();
  if (/^https?:/i.test(url)) {
    chrome.runtime.sendMessage({ type: "chrome-download", url: url });
  }
  window.close();
});

urlField.focus();
urlField.select();
