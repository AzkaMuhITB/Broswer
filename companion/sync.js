/**
 * Tepat setelah pembaruan, service worker lama masih terdaftar sesaat. Pesan
 * yang dikirim saat itu membuatnya macet sampai browser dibuka ulang.
 */
async function workerReady() {
  const current = chrome.runtime.getURL(chrome.runtime.getManifest().background.service_worker);
  for (;;) {
    const registration = await navigator.serviceWorker.getRegistration();
    if (registration?.active?.scriptURL === current) return;
    await new Promise((done) => setTimeout(done, 200));
  }
}
const ready = workerReady();

async function call(path, body) {
  const late = new Promise((_, fail) =>
    setTimeout(() => fail(new Error("Broswer tidak menjawab. Tutup dan buka lagi Broswer, lalu coba lagi")), 15000));
  const answer = ready.then(() => chrome.runtime.sendMessage({ call: path, body }));
  const { result, error } = await Promise.race([answer, late]);
  if (error) throw new Error(`${error} (${path})`);
  return result;
}

const showError = (e) => ($("error").textContent = `Gagal: ${e.message}`);
const $ = (id) => document.getElementById(id);
const add = (parent, tag, text) => {
  const element = parent.appendChild(document.createElement(tag));
  if (text !== undefined) element.textContent = text;
  return element;
};
const time = (ms) => (ms ? new Date(ms).toLocaleString("id") : "belum pernah");

/** Pemasangan tetap lewat Web Store dan persetujuan pengguna. */
async function showMissing(parent, extensions, title) {
  const installed = new Set((await chrome.management.getAll()).map((e) => e.id));
  const missing = extensions.filter((e) => /^[a-p]{32}$/.test(e.id) && !installed.has(e.id));
  if (!missing.length) return;
  add(parent, "h2", title);
  const list = add(parent, "ul");
  for (const extension of missing) {
    const link = add(add(list, "li"), "a", extension.name);
    link.href = webStore(extension.id);
    link.target = "_blank";
  }
}

function limits() {
  $("max").disabled = !$("on").checked;
  $("keep").disabled = $("idle").disabled = $("max").checked || !$("on").checked;
}

async function show() {
  const settings = await call("settings/get");
  $("lite").checked = settings.lite;
  $("video").value = settings.video_height;
  $("liteOff").value = settings.lite_off_sites.join("\n");
  $("on").checked = settings.memory;
  $("max").checked = settings.max_saving;
  limits();
  $("keep").value = settings.keep_tabs;
  $("idle").value = settings.idle_minutes;
  $("sites").value = settings.keep_sites.join("\n");
  const { status, suggestions } = await call("sync/status");
  const { syncError } = await chrome.storage.session.get("syncError");
  // Tidak dikosongkan di sini: pemuatan awal bisa selesai setelah galat dari tombol muncul.
  if (syncError) $("error").textContent = syncError;
  $("setup").hidden = status.enabled;
  $("active").hidden = !status.enabled;
  $("suggestions").replaceChildren(...suggestions.map((s) => new Option(s, s)));
  if (!status.enabled) return;
  $("summary").textContent = `${status.device}: aktif di ${status.folder}. Terakhir: ${time(status.last_sync)}.`;
  $("problems").replaceChildren();
  status.problems.forEach((p) => add($("problems"), "li", p));
  $("devices").replaceChildren();
  for (const device of status.devices) {
    const tabs = device.tabs.filter((t) => /^https?:/.test(t.url));
    if (tabs.length) add($("devices"), "h2", `Tab di ${device.name} (${time(device.updated)})`);
    const list = add($("devices"), "ul");
    for (const tab of tabs) {
      const link = add(add(list, "li"), "a", tab.title || tab.url);
      link.href = tab.url;
      link.target = "_blank";
      link.rel = "noreferrer";
    }
    await showMissing($("devices"), device.extensions, `Ekstensi di ${device.name} yang belum ada di sini`);
  }
}

async function run(action) {
  document.querySelectorAll("button").forEach((b) => (b.disabled = true));
  $("error").textContent = "";
  try {
    await action();
    await chrome.runtime.sendMessage("sync");
    await show();
  } catch (e) {
    showError(e);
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
async function showImport(path = "") {
  const profiles = await call("import/profiles", path);
  $("noChrome").hidden = profiles.length > 0;
  if (!profiles.length) $("other").open = true;
  $("profile").disabled = $("importNow").hidden = !profiles.length;
  $("profile").replaceChildren(...profiles.map((p) =>
    new Option(`${p.browser}: ${p.name} (${p.bookmarks} bookmark)`, JSON.stringify([p.folder, p.id]))));
}

$("findPath").addEventListener("click", () => run(() => showImport($("path").value.trim())));

/** Menggabungkan ke folder yang sudah ada, supaya impor ulang tidak menggandakan. */
async function importInto(parentId, nodes, result) {
  const existing = await chrome.bookmarks.getChildren(parentId);
  for (const { title, url, children } of nodes) {
    const same = existing.find((e) => e.title === title && (url ? e.url === url : !e.url));
    if (same && url) {
      result.skipped++;
      continue;
    }
    try {
      const node = same ?? (await chrome.bookmarks.create({ parentId, title, url: url ?? undefined }));
      if (url) result.added++;
      if (!same) existing.push(node);
      if (!url) await importInto(node.id, children, result);
    } catch (e) {
      console.warn("impor:", title, e.message);
      result.failed++;
    }
  }
}

$("importNow").addEventListener("click", () => run(async () => {
  const { bookmarks, extensions } = await call("import/load", JSON.parse($("profile").value));
  const result = { added: 0, skipped: 0, failed: 0 };
  const [tree] = await chrome.bookmarks.getTree();
  const root = (type, id) => tree.children.find((c) => c.folderType === type || c.id === id)?.id;
  const other = root("other", "2");
  const targets = { bar: root("bookmarks-bar", "1"), other, mobile: root("mobile", "3") ?? other };
  for (const [name, nodes] of Object.entries(bookmarks)) await importInto(targets[name], nodes, result);
  $("imported").textContent = `${result.added} bookmark disalin, ${result.skipped} sudah ada`
    + (result.failed ? `, ${result.failed} gagal.` : ".");
  await offerExtensions(extensions);
}));

const webStore = (id) => `https://chromewebstore.google.com/detail/${id}`;

async function offerExtensions(extensions) {
  const enabled = new Set((await chrome.management.getAll()).filter((e) => e.enabled).map((e) => e.id));
  const missing = extensions.filter((e) => /^[a-p]{32}$/.test(e.id) && !enabled.has(e.id));
  $("extensionForm").hidden = !missing.length;
  $("importExtensions").replaceChildren(...missing.map(({ id, name }) => {
    const row = document.createElement("li");
    row.dataset.id = id;
    const label = add(row, "label");
    const box = add(label, "input");
    box.type = "checkbox";
    box.checked = true;
    label.append(name);
    add(row, "span");
    return row;
  }));
}

/** Menampilkan kemajuan satu ekstensi. Mengembalikan true bila tidak perlu ditunggu lagi. */
async function showProgress(row, late) {
  const id = row.dataset.id;
  const found = await chrome.management.get(id).catch(() => null);
  const state = found?.enabled ? "on" : found ? "off" : late ? "none" : "wait";
  if (row.dataset.state === state) return state !== "wait";
  // setEnabled() tidak menampilkan dialog izin untuk pengaktifan pertama, jadi
  // izinnya harus terlihat di sini sebelum tombolnya ada.
  const warnings = state === "off" ? await chrome.management.getPermissionWarningsById(id) : [];
  row.dataset.state = state;
  const status = row.lastElementChild;
  status.replaceChildren({ on: "Aktif", off: "", none: "Tidak bisa otomatis. ", wait: "Mengunduh…" }[state]);
  row.querySelector("small")?.remove();
  if (state === "off") {
    add(row.firstElementChild, "small", warnings.length ? `Izin: ${warnings.join("; ")}` : "Tidak meminta izin khusus.");
    const button = add(status, "button", "Aktifkan");
    button.type = "button";
    button.addEventListener("click", () => chrome.management.setEnabled(id, true).then(
      () => showProgress(row, true),
      (e) => console.warn("aktifkan:", e.message),
    ));
  }
  if (state === "none") {
    const link = add(status, "a", "Buka di Web Store");
    link.href = webStore(id);
    link.target = "_blank";
  }
  return state !== "wait";
}

// Persetujuan juga bisa diberikan lewat dialog Chromium sendiri.
for (const event of ["onInstalled", "onEnabled", "onDisabled"]) {
  chrome.management[event].addListener(({ id }) => {
    const row = $("importExtensions").querySelector(`[data-id="${id}"][data-state]`);
    if (row) showProgress(row, true);
  });
}

$("extensionForm").addEventListener("submit", (event) => {
  event.preventDefault();
  run(async () => {
    const rows = [...$("importExtensions").children].filter((row) => row.querySelector("input").checked);
    if (!rows.length) return;
    await call("extensions/install", rows.map((row) => row.dataset.id));
    for (let second = 0; second <= 60; second += 2) {
      const done = await Promise.all(rows.map((row) => showProgress(row, second >= 60)));
      if (done.every(Boolean)) break;
      await new Promise((next) => setTimeout(next, 2000));
    }
  });
});

const saveSettings = async (change) => call("settings/set", { ...(await call("settings/get")), ...change });

$("liteForm").addEventListener("submit", (event) => {
  event.preventDefault();
  run(() => saveSettings({ lite: $("lite").checked, video_height: Number($("video").value), lite_off_sites: $("liteOff").value.split("\n") }));
});
$("memory").addEventListener("submit", (event) => {
  event.preventDefault();
  run(() => saveSettings({
    memory: $("on").checked,
    max_saving: $("max").checked,
    keep_tabs: Number($("keep").value),
    idle_minutes: Number($("idle").value),
    keep_sites: $("sites").value.split("\n"),
  }));
});
$("on").addEventListener("change", limits);
$("max").addEventListener("change", limits);
$("performance").addEventListener("click", (event) => {
  event.preventDefault();
  chrome.tabs.create({ url: "chrome://settings/performance" });
});
$("now").addEventListener("click", () => run(async () => {}));

$("passwords").addEventListener("click", () => run(async () => {
  $("passwordStatus").textContent = "Menunggu persetujuan Windows…";
  // Hanya halaman ini yang boleh membaca kata sandi, dan hanya selama terbuka.
  const page = await chrome.tabs.create({ url: "chrome://password-manager/passwords" });
  try {
    let result = await call("passwords/start");
    while (result.state === "running") {
      await new Promise((next) => setTimeout(next, 1000));
      result = await call("passwords/status");
    }
    if (result.state === "failed") throw new Error(result.reason);
    const { added, changed, removed, failed } = result;
    $("passwordStatus").textContent = `Selesai: ${added} ditambahkan, ${changed} diperbarui, ${removed} dihapus di laptop ini`
      + (failed ? `, ${failed} gagal.` : ".");
  } catch (e) {
    $("passwordStatus").textContent = "";
    throw e;
  } finally {
    await chrome.tabs.remove(page.id).catch(() => {}); // bisa sudah ditutup pengguna
  }
}));
$("off").addEventListener("click", () => {
  if (confirm("Matikan sinkronisasi di perangkat ini? Bookmark di browser ini tetap ada.")) run(() => call("sync/disable"));
});
$("version").textContent = `Versi ${chrome.runtime.getManifest().version}`;

const UPDATE = {
  menunggu: () => "",
  memeriksa: () => "Memeriksa pembaruan…",
  mengunduh: (version) => `Mengunduh versi ${version}…`,
  terbaru: () => "Sudah versi terbaru.",
  siap: (version) => `Versi ${version} siap. Tutup dan buka lagi Broswer untuk memakainya.`,
  gagal: (reason) => `Pembaruan gagal: ${reason}.`,
};
async function showUpdate(path = "update/status") {
  const { state, detail } = await call(path);
  $("update").textContent = UPDATE[state](detail);
  if (state === "memeriksa" || state === "mengunduh") setTimeout(() => showUpdate().catch(showError), 1000);
}
$("checkUpdate").addEventListener("click", () => showUpdate("update/check").then(
  () => setTimeout(() => showUpdate().catch(showError), 1000), showError));
showUpdate().catch((e) => ($("update").textContent = e.message));
showImport().catch(showError);
show().catch(showError);
