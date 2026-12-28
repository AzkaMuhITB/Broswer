import { call } from "./bridge.js";
import { applyLite, liteScripts, videoScripts } from "./lite.js";

// Tanpa ini, versi baru menunggu selama halaman pengaturan terbuka di versi lama.
self.addEventListener("install", () => self.skipWaiting());

const ROOTS = { "bookmarks-bar": "bar", other: "other", mobile: "mobile" };
const ROOT_IDS = { 1: "bar", 2: "other", 3: "mobile" }; // Chromium tanpa `folderType`
const READ = "read:";
const isWeb = (url) => /^https?:/.test(url ?? "");

// --- Sinkronisasi ---

async function snapshot() {
  const bookmarks = [];
  const walk = (node, top) => {
    if (node.unmodifiable) return; // folder terkelola
    const root = top ? (ROOTS[node.folderType] ?? ROOT_IDS[node.id] ?? null) : null;
    if (top && !root) return;
    bookmarks.push({ id: node.id, parent: node.parentId ?? null, title: node.title, url: node.url ?? null, root });
    node.children?.forEach((child) => walk(child, false));
  };
  const [tree] = await chrome.bookmarks.getTree();
  tree.children.forEach((child) => walk(child, true));
  const tabs = (await chrome.tabs.query({}))
    .filter((t) => !t.incognito && isWeb(t.url))
    .map((t) => ({ title: t.title ?? "", url: t.url }));
  const extensions = (await chrome.management.getAll())
    .filter((e) => e.type === "extension" && e.id !== chrome.runtime.id && e.installType === "normal")
    .map((e) => ({ id: e.id, name: e.name }));
  const values = {};
  for (const { url, title, hasBeenRead } of await chrome.readingList.query({})) {
    values[READ + url] = { title, read: hasBeenRead };
  }
  return { bookmarks, tabs, extensions, values };
}

async function applyValue({ key, value }) {
  if (!key.startsWith(READ)) return;
  const url = key.slice(READ.length);
  if (!value) return chrome.readingList.removeEntry({ url });
  if (!isWeb(url)) return;
  const entry = { url, title: value.title, hasBeenRead: value.read };
  const [now] = await chrome.readingList.query({ url });
  await (now ? chrome.readingList.updateEntry(entry) : chrome.readingList.addEntry(entry));
}

async function apply(op) {
  if (op.op === "remove") return chrome.bookmarks.remove(op.id);
  if (op.op === "update") {
    return chrome.bookmarks.update(op.id, op.url === null ? { title: op.title } : { title: op.title, url: op.url });
  }
  for (const [index, child] of op.children.entries()) {
    if (!child.id) {
      await chrome.bookmarks.create({ parentId: op.parent, index, title: child.title, url: child.url ?? undefined });
      continue;
    }
    const [now] = await chrome.bookmarks.get(child.id);
    if (now.parentId !== op.parent || now.index !== index) {
      await chrome.bookmarks.move(child.id, { parentId: op.parent, index });
    }
  }
}

let running = null;
let again = false;

function sync() {
  if (running) {
    again = true;
    return running;
  }
  running = (async () => {
    do {
      again = false;
      // Tiap putaran mengisi folder satu tingkat lebih dalam. Batas ini hanya
      // pengaman; sisanya dilanjutkan pada jadwal berikutnya.
      for (let round = 0; round < 100; round++) {
        const { ops, values, problems } = await call("sync/round", await snapshot());
        problems.forEach((p) => console.warn("pengaturan:", p));
        for (const change of values) {
          await applyValue(change).catch((e) => console.warn("daftar bacaan:", e.message));
        }
        if (!ops.length) break;
        for (const op of ops) {
          // Satu perintah gagal (misalnya bookmark baru saja dihapus pengguna)
          // tidak menghentikan yang lain; putaran berikutnya menghitung ulang.
          await apply(op).catch((e) => console.warn("bookmark:", op.op, e.message));
        }
      }
    } while (again);
    await chrome.storage.session.remove("syncError");
  })()
    .catch((e) => {
      console.error("sinkronisasi:", e.message);
      return chrome.storage.session.set({ syncError: e.message });
    })
    .finally(() => (running = null));
  return running;
}

let timer;
async function changed() {
  const { config } = await chrome.storage.session.get("config");
  if (!config?.sync || running) return; // perubahan dari kita sendiri
  clearTimeout(timer);
  timer = setTimeout(sync, 3000);
}
for (const event of ["onCreated", "onRemoved", "onChanged", "onMoved", "onChildrenReordered"]) {
  chrome.bookmarks[event].addListener(changed);
}
for (const event of ["onEntryAdded", "onEntryRemoved", "onEntryUpdated"]) {
  chrome.readingList[event].addListener(changed);
}

// --- Manajer memori ---

const dirtyKey = (id) => `dirty:${id}`;

async function trimMemory() {
  const [tabs, dirty, memory] = await Promise.all([
    chrome.tabs.query({}),
    chrome.storage.session.get(null),
    chrome.system.memory.getInfo(),
  ]);
  const { discard, next_minutes } = await call("memory/decide", {
    free_ram: memory.availableCapacity / memory.capacity,
    tabs: tabs.map((t) => ({
      id: t.id,
      active: t.active,
      pinned: t.pinned,
      audible: !!t.audible,
      discarded: t.discarded || t.status === "unloaded",
      dirty: dirtyKey(t.id) in dirty,
      web: isWeb(t.url),
      host: isWeb(t.url) ? new URL(t.url).hostname : "",
      idleMs: Math.max(0, Math.round(Date.now() - (t.lastAccessed ?? Date.now()))),
    })),
  });
  await chrome.alarms.create("memory", { delayInMinutes: next_minutes, periodInMinutes: 5 });
  for (const id of discard) {
    // Keadaan bisa berubah sejak keputusan dibuat.
    const tab = await chrome.tabs.get(id).catch(() => null);
    const busy = !tab || tab.active || tab.audible || dirtyKey(id) in (await chrome.storage.session.get(dirtyKey(id)));
    if (!busy) await chrome.tabs.discard(id).catch((e) => console.warn("tab:", e.message));
  }
}

chrome.runtime.onMessage.addListener((message, sender, reply) => {
  if (message === "dirty" && sender.tab) chrome.storage.session.set({ [dirtyKey(sender.tab.id)]: 1 });
  // Sisanya hanya untuk halaman ekstensi ini. Hanya service worker yang pasti
  // tersambung ke jembatan, dari jendela mana pun halaman itu dibuka.
  if (!sender.url?.startsWith(chrome.runtime.getURL(""))) return;
  if (message.call) {
    call(message.call, message.body).then((result) => reply({ result }), (e) => reply({ error: e.message }));
    return true;
  }
  if (message === "sync") {
    configure().then((config) => config.sync && sync()).then(() => reply(true), (e) => reply({ error: e.message }));
    return true;
  }
});
chrome.tabs.onUpdated.addListener((id, change) => {
  if (change.status === "loading" && change.url) chrome.storage.session.remove(dirtyKey(id));
});
chrome.tabs.onRemoved.addListener((id) => chrome.storage.session.remove(dirtyKey(id)));

// --- Jadwal ---

// Bergiliran: penerapan saat mulai bisa bersamaan dengan pengguna menekan
// Simpan, dan yang membawa setelan lama tidak boleh selesai belakangan.
let queue = Promise.resolve();
const configure = () => (queue = queue.catch(() => {}).then(applySettings));

async function applySettings() {
  const config = await call("config");
  const settings = await call("settings/get");
  await chrome.storage.session.set({ config });
  const schedule = (name, on, periodInMinutes) =>
    on ? chrome.alarms.create(name, { periodInMinutes }) : chrome.alarms.clear(name);
  await schedule("sync", config.sync, 5);
  await schedule("memory", config.memory, 1);
  await applyLite(settings);
  await chrome.contextMenus.removeAll();
  chrome.contextMenus.create({ id: "lite", title: "Mode Lite di situs ini: nyalakan/matikan", contexts: ["action", "page"] });
  await chrome.scripting.unregisterContentScripts();
  const scripts = [...liteScripts(settings), ...videoScripts(settings)];
  if (config.memory) {
    scripts.push(
      { id: "dirty", js: ["dirty.js"], matches: ["<all_urls>"], allFrames: true, runAt: "document_start", persistAcrossSessions: false },
    );
  }
  if (scripts.length) await chrome.scripting.registerContentScripts(scripts);
  return config;
}

chrome.alarms.onAlarm.addListener(({ name }) => (name === "sync" ? sync() : trimMemory().catch((e) => console.error("memori:", e.message))));
chrome.action.onClicked.addListener(() => chrome.runtime.openOptionsPage());

chrome.contextMenus.onClicked.addListener(async (_, tab) => {
  if (!isWeb(tab?.url)) return;
  try {
    const settings = await call("settings/get");
    const site = new URL(tab.url).hostname.replace(/^www\./, "");
    const off = settings.lite_off_sites.filter((s) => s !== site && !site.endsWith(`.${s}`));
    // Menyala di semua situs kecuali yang dikecualikan; bila belum menyala, nyalakan.
    if (settings.lite && off.length === settings.lite_off_sites.length) off.push(site);
    await call("settings/set", { ...settings, lite: true, lite_off_sites: off });
    await configure();
    await chrome.tabs.reload(tab.id);
  } catch (e) {
    console.error("mode Lite:", e.message);
  }
});

async function start() {
  // `session` kosong berarti browser baru dibuka, bukan service worker yang bangun lagi.
  const { config } = await chrome.storage.session.get("config");
  if (!config && (await configure()).sync) await sync();
}

/** Di profil tambahan, service worker bisa bangun sebelum jembatannya tersambung. */
async function startWithRetry() {
  for (let attempt = 1; ; attempt++) {
    try {
      return await start();
    } catch (e) {
      console.warn("jembatan Broswer:", e.message);
      if (attempt === 10) return;
      await new Promise((done) => setTimeout(done, 1000));
    }
  }
}
startWithRetry();
