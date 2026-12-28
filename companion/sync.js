async function call(path, body) {
  const { result, error } = await chrome.runtime.sendMessage({ call: path, body });
  if (error) throw new Error(error);
  return result;
}

const $ = (id) => document.getElementById(id);
const add = (parent, tag, text) => {
  const element = parent.appendChild(document.createElement(tag));
  if (text !== undefined) element.textContent = text;
  return element;
};
const time = (ms) => (ms ? new Date(ms).toLocaleString("id") : "belum pernah");

async function show() {
  const { status, suggestions } = await call("sync/status");
  const { syncError } = await chrome.storage.session.get("syncError");
  $("error").textContent = syncError ?? "";
  $("setup").hidden = status.enabled;
  $("active").hidden = !status.enabled;
  $("suggestions").replaceChildren(...suggestions.map((s) => new Option(s, s)));
  if (!status.enabled) return;
  $("summary").textContent = `${status.device}: aktif di ${status.folder}. Terakhir: ${time(status.last_sync)}.`;
  $("problems").replaceChildren();
  status.problems.forEach((p) => add($("problems"), "li", p));
  $("devices").replaceChildren();
  for (const device of status.devices) {
    add($("devices"), "h2", `Tab di ${device.name} (${time(device.updated)})`);
    const list = add($("devices"), "ul");
    for (const tab of device.tabs.filter((t) => /^https?:/.test(t.url))) {
      const link = add(add(list, "li"), "a", tab.title || tab.url);
      link.href = tab.url;
      link.target = "_blank";
      link.rel = "noreferrer";
    }
  }
}

async function run(action) {
  document.querySelectorAll("button").forEach((b) => (b.disabled = true));
  try {
    await action();
    await chrome.runtime.sendMessage("sync");
    await show();
  } catch (e) {
    $("error").textContent = e.message;
  }
  document.querySelectorAll("button").forEach((b) => (b.disabled = false));
}

$("setup").addEventListener("submit", (event) => {
  event.preventDefault();
  run(async () => {
    await call("sync/enable", { folder: $("folder").value.trim(), passphrase: $("passphrase").value, name: $("name").value });
    $("passphrase").value = "";
  });
});
$("now").addEventListener("click", () => run(async () => {}));
$("off").addEventListener("click", () => {
  if (confirm("Matikan sinkronisasi di perangkat ini? Bookmark di browser ini tetap ada.")) run(() => call("sync/disable"));
});
show().catch((e) => ($("error").textContent = e.message));
