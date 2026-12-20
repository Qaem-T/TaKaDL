// Small window shown when Chrome starts a download while TaKaDL is running.

const params = new URLSearchParams(location.search);
const urlField = document.getElementById("url");
const nameField = document.getElementById("filename");
const statusEl = document.getElementById("status");
const addBtn = document.getElementById("add");
const nowBtn = document.getElementById("now");
const keepBtn = document.getElementById("keep");

urlField.value = params.get("url") || "";
nameField.value = (params.get("filename") || "").split(/[\\/]/).pop() || "";

function setStatus(text, kind) {
  statusEl.textContent = text;
  statusEl.className = "status" + (kind ? " " + kind : "");
}

function busy(on) {
  addBtn.disabled = on;
  nowBtn.disabled = on;
}

chrome.runtime.sendMessage({ type: "status" }, (res) => {
  if (res && res.ok) {
    setStatus(`TaKaDL is running on port ${res.port}.`, "ok");
  } else {
    setStatus("TaKaDL is not running. Open TaKaDL first, then try again.", "err");
  }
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
      payload: { url: url, filename: nameField.value.trim(), start_now: startNow },
    },
    (res) => {
      busy(false);
      if (res && res.ok) {
        setStatus(startNow ? "Downloading in TaKaDL." : "Added to TaKaDL.", "ok");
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
