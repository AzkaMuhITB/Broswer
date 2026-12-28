"""Gate Fase 2B di Windows: ekstensi pendamping, jembatan Rust, sinkronisasi, dan
pelepasan tab. Bukti mentah ditulis ke results/gate2b.json.
"""
import argparse, functools, json, os, pathlib, shutil, sys, tempfile, time, traceback

sys.path.insert(0, str(pathlib.Path(__file__).parents[1] / "gate2a"))
from gate import OUT, WEB, Browser, memory, serve, shot, uia_buttons  # noqa: E402

ID = "phkibihidabomfigidpgcijlhnmdeicf"
PAGE = f"chrome-extension://{ID}/sync.html"
PASS = "kata sandi untuk uji"
TREE = """chrome.bookmarks.getTree().then(([t]) => { const out = [];
  const walk = (n, d) => { out.push([d, n.title, n.url ?? null]); n.children?.forEach(c => walk(c, d + 1)); };
  t.children.forEach(c => walk(c, 0)); return out; })"""
PREFS = {"bookmark_bar.show_on_all_tabs": True, "webkit.webprefs.default_font_size": 21, "homepage": "https://beranda.test/"}
READ = "chrome.readingList.query({}).then(l => l.map(e => [e.url, e.title, e.hasBeenRead]))"
report = {}
only = []  # kosong berarti semua gate


def gate(name):
    def deco(fn):
        @functools.wraps(fn)
        def run(*a):
            if only and name not in only:
                return
            print(f"== {name}", flush=True)
            evidence = {}
            try:
                status = "lulus" if fn(evidence, *a) else "gagal"
            except Exception:
                status = "gagal"
                evidence["galat"] = traceback.format_exc()[-1500:]
            report[name] = {"status": status, "bukti": evidence}
            print(json.dumps(report[name], ensure_ascii=False)[:5000], flush=True)
            shot(f"2b_{name}")
        return run
    return deco


def new_profile():
    return pathlib.Path(tempfile.mkdtemp(prefix="gate2b-"))


def companion(b):
    """Halaman pengaturan. Tepat setelah browser terbuka, ekstensinya mungkin belum dimuat."""
    t = b.new_tab(PAGE)
    for _ in range(10):
        time.sleep(2)
        if b.js(t, "!!document.getElementById('memory')"):
            return t
        b.cdp(t, ("Page.navigate", {"url": PAGE}))
    raise RuntimeError("halaman pengaturan tidak terbuka: " + b.js(t, "document.body.innerText.slice(0, 300)"))


def close(b, profile, name):
    b.close()
    for log in (profile / "app.log", profile / "broswer.log"):
        if log.exists():
            print(f"-- {name} {log.name}\n" + log.read_text(encoding="utf-8", errors="replace")[-1500:], flush=True)


@gate("jembatan")
def check_bridge(ev, app):
    profile = new_profile()
    b = Browser(app, profile)
    try:
        t = companion(b)
        ev["dari_ekstensi"] = b.js(t, "chrome.runtime.sendMessage({call: 'config'})")
        ev["ekstensi"] = b.js(t, "chrome.management ? null : [chrome.runtime.id, chrome.runtime.getManifest().version]")
        # Halaman web: kirim diam-diam, baca, dan sebagai navigasi.
        web = b.goto(f"http://localhost:{WEB}/p.html")
        ev["dari_web"] = b.js(web, """Promise.all([{}, {method: "POST", body: "{}"}].map(o =>
            fetch("https://broswer.internal/config", o).then(r => r.text(), e => String(e))))""")
        nav = b.goto("https://broswer.internal/config", 3)
        ev["navigasi"] = b.js(nav, "document.documentElement.innerText.slice(0, 200)")
        web_blocked = all("sync" not in x for x in [*ev["dari_web"], ev["navigasi"]])
        return ev["dari_ekstensi"] == {"result": {"sync": False, "memory": True}} and web_blocked
    finally:
        close(b, profile, "jembatan")


def prefs(b, values=None):
    """Mengatur bila diberi nilai, lalu membaca balik."""
    t = b.new_tab("chrome://settings/")
    time.sleep(3)
    script = f"""(async () => {{ const s = chrome.settingsPrivate, v = {json.dumps(values)}, out = {{}};
        for (const k of {json.dumps(list(PREFS))}) {{ if (v) await s.setPref(k, v[k]); out[k] = (await s.getPref(k)).value; }}
        return out; }})()"""
    return b.js(t, script)


@gate("mesin")
def check_engine(ev, app):
    """Yang berjalan benar-benar mesin di packaging/mesin.json."""
    pin = json.loads((pathlib.Path(__file__).parents[2] / "packaging" / "mesin.json").read_text(encoding="utf-8"))
    profile = new_profile()
    b = Browser(app, profile)
    try:
        ev["berjalan"], ev["diminta"] = b.version["Browser"], pin["chromium"]
        return ev["berjalan"].split("/")[1] == ev["diminta"]
    finally:
        close(b, profile, "mesin")


@gate("identitas")
def check_identity(ev, app):
    """Task Manager memakai FileDescription dan ikon dari berkas program."""
    import ctypes
    import win32api, win32con, win32gui
    class_icon = ctypes.windll.user32.GetClassLongPtrW
    class_icon.argtypes, class_icon.restype = (ctypes.c_void_p, ctypes.c_int), ctypes.c_size_t
    profile = new_profile()
    b = Browser(app, profile)
    try:
        time.sleep(3)
        ev["proses"] = sorted({(p.name(), win32api.GetFileVersionInfo(p.exe(), "\\StringFileInfo\\040904b0\\FileDescription"))
                               for p in b.tree()})
        ev["jumlah_proses"] = len(b.tree())
        pids, found = {p.pid for p in b.tree()}, []
        def visit(h, _):
            import win32process
            if win32gui.IsWindowVisible(h) and win32process.GetWindowThreadProcessId(h)[1] in pids and win32gui.GetWindowText(h):
                # Seperti taskbar: ikon jendela, lalu ikon kelasnya.
                icon = win32gui.SendMessage(h, win32con.WM_GETICON, win32con.ICON_BIG, 0) or class_icon(h, win32con.GCL_HICON)
                found.append((win32gui.GetWindowText(h), icon))
        win32gui.EnumWindows(visit, None)
        ev["jendela"] = [t for t, _ in found]
        ev["warna_ikon_jendela"] = [icon_color(i) for _, i in found if i]
        large, small = win32gui.ExtractIconEx(str(app), 0)
        ev["warna_ikon_berkas"] = icon_color(large[0])
        orange = lambda c: c[0] > 200 and 60 < c[1] < 170 and c[2] < 80
        return (ev["proses"] == [("broswer.exe", "Broswer")] and orange(ev["warna_ikon_berkas"])
                and bool(ev["warna_ikon_jendela"]) and all(map(orange, ev["warna_ikon_jendela"])))
    finally:
        close(b, profile, "identitas")


def icon_color(icon):
    """Warna di sisi kiri tengah: jingga pada ikon Broswer."""
    import win32gui, win32ui
    screen = win32ui.CreateDCFromHandle(win32gui.GetDC(0))
    dc, bitmap = screen.CreateCompatibleDC(), win32ui.CreateBitmap()
    bitmap.CreateCompatibleBitmap(screen, 32, 32)
    dc.SelectObject(bitmap)
    win32gui.DrawIconEx(dc.GetSafeHdc(), 0, 0, icon, 32, 32, 0, 0, 3)
    c = dc.GetPixel(5, 16)
    return [c & 255, c >> 8 & 255, c >> 16 & 255]


def enable(b, folder, name, passphrase):
    t = companion(b)
    b.js(t, f"""(() => {{ const s = (i, v) => document.getElementById(i).value = v;
        s("folder", {json.dumps(str(folder))}); s("passphrase", {json.dumps(passphrase)}); s("name", "{name}");
        document.querySelector("#setup button").click(); }})()""")
    time.sleep(5)
    return t


@gate("sinkronisasi")
def check_sync(ev, app):
    pa, pb, cloud = new_profile(), new_profile(), new_profile()
    b = Browser(app, pa)
    try:
        t = companion(b)
        b.js(t, """(async () => { const c = chrome.bookmarks.create;
            const f = await c({parentId: "1", title: "Kerja"}); const g = await c({parentId: f.id, title: "Dalam"});
            await c({parentId: g.id, title: "jauh", url: "https://jauh.test/"});
            await c({parentId: "1", title: "rahasiaku", url: "https://rahasiaku.test/"}); })()""")
        ev["setelan_a"] = prefs(b, PREFS)
        b.js(t, "chrome.readingList.addEntry({url: 'https://baca.test/', title: 'bacaanku', hasBeenRead: false})")
        t = enable(b, cloud, "A", PASS)
        ev["ringkasan_a"] = b.js(t, "document.body.innerText")
        shot("2b_halaman_sinkronisasi")
        first = b.js(t, TREE)
    finally:
        close(b, pa, "A")
    files = list(cloud.iterdir())
    ev["berkas"] = [(f.name, f.stat().st_size) for f in files]
    ev["bocor_di_folder"] = any(word in f.read_bytes() for f in files for word in (b"rahasiaku", b"bacaanku", b"beranda.test"))
    ev["sandi_bocor_di_profil"] = PASS.encode() in (pa / "Broswer Sync" / "state.json").read_bytes()

    b = Browser(app, pb)
    try:
        t = enable(b, cloud, "B", "kata sandi yang keliru")
        ev["sandi_salah"] = b.js(t, "document.getElementById('error').textContent")
        t = enable(b, cloud, "B", PASS)
        ev["galat_b"] = b.js(t, "document.getElementById('error').textContent")
        ev["sampai_di_b"] = b.js(t, TREE) == first
        ev["bacaan_b"] = b.js(t, READ)
        ev["setelan_b"] = prefs(b)
        # Tanpa menekan tombol: perubahan harus terkirim sendiri.
        b.js(t, """(async () => { const [r] = await chrome.bookmarks.search({title: "rahasiaku"});
            await chrome.bookmarks.update(r.id, {title: "diubah B"}); await chrome.bookmarks.move(r.id, {parentId: "1", index: 0});
            const [j] = await chrome.bookmarks.search({title: "jauh"}); await chrome.bookmarks.remove(j.id); })()""")
        b.js(t, "chrome.readingList.updateEntry({url: 'https://baca.test/', hasBeenRead: true})")
        time.sleep(7)
        second = b.js(t, TREE)
    finally:
        close(b, pb, "B")

    # Buka ulang A: kata sandi dibaca dari DPAPI dan sinkron berjalan saat startup.
    b = Browser(app, pa)
    try:
        time.sleep(5)
        t = companion(b)
        ev["pohon_a"], ev["pohon_b"] = b.js(t, TREE), second
        ev["bacaan_a"] = b.js(t, READ)
        ev["galat_a"] = b.js(t, "document.getElementById('error').textContent")
    finally:
        close(b, pa, "A2")
    return (ev["sampai_di_b"] and "kata sandi salah" in ev["sandi_salah"] and ev["pohon_a"] == second and second != first
            and ev["setelan_a"] == ev["setelan_b"] == PREFS and ev["bacaan_b"] == [["https://baca.test/", "bacaanku", False]]
            and ev["bacaan_a"] == [["https://baca.test/", "bacaanku", True]]
            and not (ev["bocor_di_folder"] or ev["sandi_bocor_di_profil"] or ev["galat_a"] or ev["galat_b"]))


def open_tabs(b, n):
    for i in range(1, n + 1):
        b.new_tab(f"http://s{i}.localhost:{WEB}/p.html?{i}")
        time.sleep(0.4)
    time.sleep(12)


@gate("impor_chrome")
def check_import(ev, app, chrome):
    """Bookmark dibuat di Chrome asli, lalu diimpor dengan menekan tombolnya."""
    if not chrome:
        ev["alasan"] = "Chrome tidak ada"
        return False
    local = new_profile()
    data = local / "Google" / "Chrome" / "User Data"
    data.mkdir(parents=True)
    b = Browser(chrome, data, ["--no-first-run", "--no-default-browser-check"], "--user-data-dir")
    try:
        t = b.goto("chrome://bookmarks/", 3)
        b.js(t, """(async () => { const c = chrome.bookmarks.create; const f = await c({parentId: "1", title: "Kerja"});
            await c({parentId: f.id, title: "dalam", url: "https://dalam.test/"});
            await c({parentId: "2", title: "lain", url: "https://lain.test/"}); })()""")
        time.sleep(4)
        expected = b.js(t, TREE)
    finally:
        b.close()
    ext = "d" * 32
    folder = data / "Default" / "Extensions" / ext / "1_0"
    folder.mkdir(parents=True)
    (folder / "manifest.json").write_text(json.dumps(
        {"name": "Ekstensi Uji", "update_url": "https://clients2.google.com/service/update2/crx"}), encoding="utf-8")

    profile, before = new_profile(), os.environ["LOCALAPPDATA"]
    os.environ["LOCALAPPDATA"] = str(local)
    try:
        b = Browser(app, profile)
    finally:
        os.environ["LOCALAPPDATA"] = before
    try:
        t = companion(b)
        for turn in ("pertama", "kedua"):
            b.js(t, "document.getElementById('importNow').click()")
            time.sleep(3)
            ev[turn] = b.js(t, "document.getElementById('imported').textContent")
        ev["tawaran"] = b.js(t, "[...document.querySelectorAll('#importExtensions li')].map(r => [r.innerText.trim(), r.dataset.id])")
        ev["galat"] = b.js(t, "document.getElementById('error').textContent")
        ev["pohon"], ev["pohon_chrome"] = b.js(t, TREE), expected
        shot("2b_halaman_impor")
        urls = lambda tree: sorted(x for x in tree if x[2] or x[1] == "Kerja")
        return (urls(ev["pohon"]) == urls(expected) and len(urls(expected)) == 3 and ev["pertama"].startswith("2 bookmark disalin")
                and ev["kedua"].startswith("0 bookmark disalin, 2 sudah ada") and not ev["galat"]
                and ["Ekstensi Uji", ext] in ev["tawaran"])
    finally:
        close(b, profile, "impor")


@gate("mode_lite")
def check_lite(ev, app):
    """Iklan diblokir dan animasi berhenti, kecuali di situs yang dikecualikan."""
    look = """(async () => { document.body.animate([{opacity: 1}, {opacity: .5}], 9000);
        const s = document.head.appendChild(document.createElement('style'));
        s.textContent = '@keyframes k{to{opacity:.5}} h1{animation:k 9s infinite}';
        document.body.appendChild(document.createElement('h1')).textContent = 'uji';
        await new Promise(r => setTimeout(r, 300));
        const load = (u) => fetch(u, {mode: 'no-cors'}).then(() => true, () => false);
        return {animasi: document.getAnimations().filter(a => a.animationName === 'k').length,
          iklan: await load('https://securepubads.g.doubleclick.net/tag/js/gpt.js'),
          biasa: await load('https://www.gstatic.com/generate_204')}; })()"""
    profile = new_profile()
    b = Browser(app, profile)
    try:
        t = companion(b)
        for name, on, off in (("mati", False, ""), ("nyala", True, ""), ("dikecualikan", True, "s1.localhost")):
            b.js(t, f"""document.getElementById('lite').checked = {json.dumps(on)};
                document.getElementById('liteOff').value = {json.dumps(off)}; document.querySelector('#liteForm button').click()""")
            time.sleep(3)
            page = b.new_tab(f"http://s1.localhost:{WEB}/p.html?1")
            time.sleep(2)
            ev[name] = b.js(page, look)
        full, lite = ({"animasi": 1, "iklan": True, "biasa": True}, {"animasi": 0, "iklan": False, "biasa": True})
        return ev["mati"] == full and ev["nyala"] == lite and ev["dikecualikan"] == full
    finally:
        close(b, profile, "lite")


@gate("profil_kedua")
def check_second_profile(ev, app):
    """Profil tambahan yang dibuka dari menu profil Chromium ikut dilayani, dengan data terpisah."""
    profile = new_profile()
    (profile / "Profile 1").mkdir()
    (profile / "Local State").write_text(json.dumps({"profile": {"info_cache": {
        "Default": {"name": "Utama"}, "Profile 1": {"name": "Kedua"}}}}), encoding="utf-8")
    cloud = new_profile()
    b = Browser(app, profile)
    try:
        main = companion(b)
        old = {p["id"] for p in b.pages()}
        for name in ("Utama", "Kedua"):  # tombol avatar, lalu profil di menunya
            buttons = uia_buttons(b)
            ev[f"tombol_{name}"] = sorted({n for n, _ in buttons if n})[:60]
            next(c for n, c in buttons if name in n).click_input()
            time.sleep(4)
        time.sleep(5)
        fresh = [p for p in b.pages() if p["id"] not in old]
        ev["halaman_baru"] = [p["url"] for p in fresh]
        t = fresh[0]
        b.cdp(t, ("Page.navigate", {"url": PAGE}))
        time.sleep(4)
        ev["layanan"] = b.js(t, "chrome.runtime.sendMessage({call: 'config'})")
        b.js(t, "document.getElementById('lite').checked = true; document.querySelector('#liteForm button').click()")
        time.sleep(3)
        ev["aturan_lite"] = b.js(t, "chrome.declarativeNetRequest.getSessionRules().then(r => r.length)")
        ev["alarm_memori"] = b.js(t, "chrome.alarms.getAll().then(a => a.map(x => x.name))")
        # Sinkronisasi menyala hanya di profil kedua, dan bookmark-nya tidak masuk ke profil utama.
        b.js(t, "chrome.bookmarks.create({parentId: '1', title: 'milik kedua', url: 'https://kedua.test/'})")
        ev["nyalakan"] = b.js(t, "chrome.runtime.sendMessage({call: 'sync/enable', body: "
                              + json.dumps({"folder": str(cloud), "passphrase": PASS, "name": "Kedua"}) + "})")
        b.js(t, "chrome.runtime.sendMessage('sync')")
        time.sleep(4)
        ev["sinkron"] = [b.js(p, "chrome.runtime.sendMessage({call: 'config'}).then(r => r.result.sync)") for p in (main, t)]
        ev["bookmark"] = [[x[1] for x in b.js(p, TREE) if x[2]] for p in (main, t)]
        ev["berkas_awan"] = len(list(cloud.iterdir()))
        ev["galat_halaman"] = b.js(t, "document.getElementById('error').textContent")
        return (ev["layanan"] == {"result": {"sync": False, "memory": True}} and ev["aturan_lite"] == 3
                and "memory" in ev["alarm_memori"] and ev["sinkron"] == [False, True]
                and ev["bookmark"] == [[], ["milik kedua"]] and ev["berkas_awan"] == 1)
    finally:
        close(b, profile, "profil kedua")
        ev["keluar_bersih"] = b.clean_exit


@gate("hanya_profile_3")
def check_only_profile_3(ev, app):
    """Satu-satunya profil bukan "Default": Broswer mulai di situ dan impornya jalan."""
    profile, local = new_profile(), new_profile()
    (profile / "Profile 3").mkdir()
    (profile / "Local State").write_text(json.dumps({"profile": {
        "last_used": "Profile 3", "info_cache": {"Profile 3": {"name": "Saya"}}}}), encoding="utf-8")
    source = local / "Google" / "Chrome" / "User Data" / "Default"
    source.mkdir(parents=True)
    (source / "Preferences").write_text("{}", encoding="utf-8")
    (source / "Bookmarks").write_text(json.dumps({"roots": {"bookmark_bar": {"name": "b", "children": [
        {"type": "url", "name": "satu", "url": "https://satu.test/"}]}}}), encoding="utf-8")
    before, os.environ["LOCALAPPDATA"] = os.environ["LOCALAPPDATA"], str(local)
    try:
        b = Browser(app, profile)
    finally:
        os.environ["LOCALAPPDATA"] = before
    try:
        t = companion(b)
        time.sleep(2)
        ev["pilihan"] = b.js(t, "document.getElementById('profile').innerText")
        b.js(t, "document.getElementById('importNow').click()")
        time.sleep(3)
        ev["impor"] = b.js(t, "document.getElementById('imported').textContent")
        ev["galat"] = b.js(t, "document.getElementById('error').textContent")
        b.cdp(t, ("Page.navigate", {"url": "chrome://version/"}))
        time.sleep(3)
        ev["profil"] = b.js(t, "document.getElementById('profile_path').textContent.trim().split('\\\\').pop()")
        ev["default_dimuat"] = (profile / "Default" / "Preferences").exists()
        return (ev["impor"].startswith("1 bookmark disalin") and ev["profil"] == "Profile 3"
                and not ev["default_dimuat"] and not ev["galat"])
    finally:
        close(b, profile, "hanya profile 3")


@gate("pembaruan")
def check_update(ev, app):
    """Profil yang pernah memakai versi lama harus memakai service worker baru setelah diperbarui."""
    folder = pathlib.Path(app).resolve().parent / "companion"
    kept = new_profile() / "companion"
    shutil.copytree(folder, kept)
    profile = new_profile()
    try:
        manifest = json.loads((folder / "manifest.json").read_text(encoding="utf-8"))
        ev["service_worker"] = manifest["background"]["service_worker"]
        for name, version in (("background.js", "0.1.0"), (ev["service_worker"], None)):
            if version:  # tiruan versi pertama: menerima pesan, tetapi tidak mengenal `call`
                manifest["background"]["service_worker"], manifest["version"] = name, version
                (folder / "manifest.json").write_text(json.dumps(manifest), encoding="utf-8")
                (folder / name).write_text("chrome.runtime.onMessage.addListener(() => {});", encoding="utf-8")
            else:
                shutil.rmtree(folder)
                shutil.copytree(kept, folder)
            b = Browser(app, profile)
            try:
                t = companion(b)
                time.sleep(2)
                ev["lama" if version else "baru"] = b.js(
                    t, "chrome.runtime.sendMessage({call: 'config'}).then(r => r ?? null)")
            finally:
                close(b, profile, "pembaruan")
        return ev["lama"] is None and ev["baru"] == {"result": {"sync": False, "memory": True}}
    finally:
        shutil.rmtree(folder, ignore_errors=True)
        shutil.copytree(kept, folder)


@gate("impor_ekstensi")
def check_import_extensions(ev, app):
    """Ekstensi asli dari Web Store: terpasang nonaktif dengan izin terlihat, lalu aktif hanya setelah tombolnya ditekan."""
    wanted = {"ddkjiahejlhfcafbddmgiahcphecmpfh": "uBlock Origin Lite", "eimadpbcbfnmbkopoojfekhnkhdbieeh": "Dark Reader"}
    profile, local = new_profile(), new_profile()
    source = local / "Google" / "Chrome" / "User Data" / "Default"
    for ext, name in wanted.items():
        folder = source / "Extensions" / ext / "1_0"
        folder.mkdir(parents=True)
        (folder / "manifest.json").write_text(json.dumps(
            {"name": name, "update_url": "https://clients2.google.com/service/update2/crx"}), encoding="utf-8")
    (source / "Preferences").write_text("{}", encoding="utf-8")
    state = f"""Promise.all({json.dumps(list(wanted))}.map(id => chrome.management.get(id)
        .then(e => [e.name, e.enabled, e.installType], () => null)))"""
    rows = "[...document.querySelectorAll('#importExtensions li')].map(r => r.innerText.replace(/\\s+/g, ' ').trim())"

    before, os.environ["LOCALAPPDATA"] = os.environ["LOCALAPPDATA"], str(local)
    try:
        b = Browser(app, profile)
    finally:
        os.environ["LOCALAPPDATA"] = before
    try:
        t = companion(b)
        time.sleep(2)
        b.js(t, "document.getElementById('importNow').click()")
        time.sleep(3)
        ev["ditawarkan"] = b.js(t, rows)
        b.js(t, "document.getElementById('install').click()")
        for second in range(0, 75, 3):
            time.sleep(3)
            ev["terpasang"] = b.js(t, state)
            if all(ev["terpasang"]):
                break
        ev["detik"] = second + 3
        time.sleep(3)
        shot("2b_ekstensi_terpasang")
        ev["baris"] = b.js(t, rows)
        ev["galat"] = b.js(t, "document.getElementById('error').textContent")
        for ext in wanted:
            b.js(t, f"document.querySelector('[data-id={ext}] button').click()")
        time.sleep(4)
        ev["setelah_disetujui"] = b.js(t, state)
        ev["baris_akhir"] = b.js(t, rows)
    finally:
        close(b, profile, "impor ekstensi")
    b = Browser(app, profile)
    try:
        t = companion(b)
        time.sleep(5)
        ev["setelah_buka_ulang"] = b.js(t, state)
    finally:
        close(b, profile, "impor ekstensi 2")
    return (all("Izin: " in row for row in ev["baris"]) and all(x and not x[1] for x in ev["terpasang"]) and all(x and x[1] for x in ev["setelah_disetujui"])
            and all(x and x[1] for x in ev["setelah_buka_ulang"]) and not ev["galat"])


@gate("pembaruan_otomatis")
def check_auto_update(ev, app):
    """Dari unduhan bertanda tangan sampai terpasang, dan pulih sendiri bila versi barunya rusak."""
    import http.server, subprocess, threading
    root = pathlib.Path(__file__).parents[2]
    base, profile = new_profile(), new_profile()
    old, server = base / "Broswer-windows-x64 (1)", base / "server"
    new_version = json.loads((app.parent / "companion" / "manifest.json").read_text(encoding="utf-8"))["version"]
    shutil.copytree(app.parent, old)
    manifest = old / "companion" / "manifest.json"
    manifest.write_text(manifest.read_text(encoding="utf-8").replace(f'"{new_version}"', '"0.0.1"'), encoding="utf-8")
    subprocess.run(["pwsh", "-File", str(root / "packaging" / "rilis.ps1"), "-App", str(app.parent), "-Out", str(server)], check=True)
    listing, package = server / "pembaruan.txt", next(server.glob("*.zip"))
    good = listing.read_bytes()
    handler = functools.partial(http.server.SimpleHTTPRequestHandler, directory=str(server))
    web = http.server.ThreadingHTTPServer(("127.0.0.1", 0), handler)
    threading.Thread(target=web.serve_forever, daemon=True).start()
    exe, args = old / "broswer.exe", [f"--update-url=http://127.0.0.1:{web.server_port}"]
    version = "chrome.runtime.getManifest().version"

    def check(t):
        b.js(t, "chrome.runtime.sendMessage({call: 'update/check'}).then(() => null)")
        for _ in range(90):
            time.sleep(1)
            r = b.js(t, "chrome.runtime.sendMessage({call: 'update/status'})")["result"]
            if r["state"] not in ("menunggu", "memeriksa", "mengunduh"):
                return [r["state"], r["detail"]]
        return ["terlalu lama", r]

    b = Browser(exe, profile, args)
    try:
        t = companion(b)
        time.sleep(1)
        ev["versi_awal"] = b.js(t, version)
        listing.write_bytes(good.replace(new_version.encode(), b"9" + new_version.encode()))
        ev["keterangan_diubah"] = check(t)
        listing.write_bytes(good)
        with package.open("r+b") as f:
            f.seek(1000)
            byte = f.read(1)
            f.seek(1000)
            f.write(bytes([byte[0] ^ 1]))
        ev["paket_diubah"] = check(t)
        ev["tidak_disiapkan"] = not (old / ".pembaruan" / "siap").exists()
        with package.open("r+b") as f:
            f.seek(1000)
            f.write(byte)
        start = time.time()
        ev["asli"] = check(t)
        ev["detik"] = round(time.time() - start, 1)
        b.js(t, "document.getElementById('checkUpdate').click()")
        time.sleep(3)
        ev["halaman"] = b.js(t, "document.getElementById('update').textContent")
        shot("2b_pembaruan_siap")
        b.js(t, "chrome.bookmarks.create({parentId: '1', title: 'tetap', url: 'https://tetap.test/'}).then(() => null)")
        time.sleep(3)
    finally:
        close(b, profile, "sebelum pembaruan")
    b = Browser(exe, profile, args, relaunches=True)
    try:
        t = companion(b)
        time.sleep(1)
        ev["versi_setelah_dibuka_lagi"] = b.js(t, version)
        ev["bookmark_tetap"] = any(x[1] == "tetap" for x in b.js(t, TREE))
        ev["cek_lagi"] = check(t)
        ev["terbukti_jalan"] = not (old / ".pembaruan" / "coba").exists()
    finally:
        close(b, profile, "setelah pembaruan")

    # Versi baru yang membuat Chromium mati saat mulai.
    broken = old / ".pembaruan" / "siap"
    shutil.copytree(old / "companion", broken / "companion")
    text = (broken / "companion" / "manifest.json").read_text(encoding="utf-8")
    (broken / "companion" / "manifest.json").write_text(text.replace(f'"{new_version}"', '"99.0.0.0"'), encoding="utf-8")
    (broken / "icudtl.dat").write_bytes(b"rusak")
    subprocess.Popen([str(exe), f"--profile-dir={profile}", *args])
    time.sleep(12)
    shot("2b_versi_rusak")
    import psutil
    left = [p for p in psutil.process_iter(["exe"]) if p.info["exe"] and pathlib.Path(p.info["exe"]).is_relative_to(old)]
    ev["proses_versi_rusak"] = len(left)
    for p in left:
        p.kill()
    time.sleep(2)
    b = Browser(exe, profile, args, relaunches=True)
    try:
        t = companion(b)
        time.sleep(1)
        ev["versi_setelah_pulih"] = b.js(t, version)
        ev["ditolak"] = (old / ".pembaruan" / "ditolak").read_text()
    finally:
        close(b, profile, "setelah pulih")
        web.shutdown()
    return (ev["versi_awal"] == "0.0.1" and ev["keterangan_diubah"][0] == "gagal" and "tidak sah" in ev["keterangan_diubah"][1]
            and ev["paket_diubah"][0] == "gagal" and ev["tidak_disiapkan"] and ev["asli"] == ["siap", new_version]
            and ev["versi_setelah_dibuka_lagi"] == new_version and ev["bookmark_tetap"] and ev["cek_lagi"][0] == "terbaru"
            and ev["terbukti_jalan"] and ev["versi_setelah_pulih"] == new_version and ev["ditolak"] == "99.0.0.0")


@gate("sandi")
def check_passwords(ev, app):
    """Kata sandi asli Chromium pindah antar profil, dengan dialog Windows asli yang harus dijawab."""
    import subprocess
    from pywinauto import Desktop
    if os.environ.get("GITHUB_ACTIONS") != "true":
        ev["alasan"] = "mengganti kata sandi akun Windows, jadi hanya di mesin uji sekali pakai"
        return False
    windows_password = "UjiBroswer12345"
    import win32crypt, win32security
    protect = lambda: win32crypt.CryptProtectData(b"uji", None, None, None, None, 0)  # noqa: E731
    before = protect()
    subprocess.run(["net", "user", os.environ["USERNAME"], windows_password], check=True, capture_output=True)
    # Penggantian paksa merusak kunci DPAPI lama. Dicoba sampai Windows memakai kunci baru.
    def readable(blob):
        try:
            return win32crypt.CryptUnprotectData(blob, None, None, None, 0)[1] == b"uji"
        except Exception as e:
            return str(e)
    ev["dpapi"] = []
    for _ in range(6):
        win32security.LogonUser(os.environ["USERNAME"], ".", windows_password, 2, 0).Close()
        blob = protect()
        ev["dpapi"].append([before[24:40].hex()[:8], blob[24:40].hex()[:8], readable(before), readable(blob)])
        time.sleep(5)
    cloud, a, b_dir = new_profile(), new_profile(), new_profile()
    api = "chrome.passwordsPrivate"
    ev["dialog"] = []

    def dialog():
        return next(iter(Desktop(backend="uia").windows(class_name="Credential Dialog Xaml Host")), None)

    def answer(accept=True):
        """Selama dialognya terbuka browser tidak menjawab apa pun, jadi ditunggu dari luar."""
        for _ in range(20):
            time.sleep(0.5)
            if d := dialog():
                break
        else:
            return
        time.sleep(1)
        ev["dialog"].append([c.window_text() for c in d.descendants() if "passwords" in c.window_text()][:1])
        if accept:
            field = d.descendants(control_type="Edit")[0]
            field.click_input()
            field.type_keys(windows_password)
        next(c for c in d.descendants(control_type="Button") if c.window_text() == ("OK" if accept else "Cancel")).click_input()
        time.sleep(2)

    def sync(b, t, accept=True):
        b.js(t, "document.getElementById('passwords').click()")
        answer(accept)
        for _ in range(30):
            time.sleep(1)
            text = b.js(t, "document.getElementById('passwordStatus').textContent + document.getElementById('error').textContent")
            if text and not text.startswith("Menunggu"):
                return text
        shot("2b_sandi_macet")
        return "terlalu lama: " + text

    def read(b):
        """Isi sebenarnya, dibaca dari halaman Pengelola Sandi."""
        t = b.new_tab("chrome://password-manager/passwords")
        time.sleep(3)
        b.js(t, f"""void {api}.getSavedPasswordList().then(l => {api}.requestCredentialsDetails(l.map(e => e.id))).then(
            l => window.isi = l.map(e => [e.affiliatedDomains[0].signonRealm, e.username, e.password]).sort(), e => window.isi = String(e))""")
        answer()
        for _ in range(20):
            time.sleep(1)
            found = b.js(t, "window.isi ?? null")
            if found is not None:
                return t, found
        return t, "tidak terbaca"

    add = lambda url, name, password: (f"{api}.addPassword({{url: '{url}', username: '{name}', password: '{password}',"  # noqa: E731
                                       "note: '', useAccountStore: false}).then(() => null)")
    b = Browser(app, a)
    try:
        t = b.new_tab("chrome://password-manager/passwords")
        time.sleep(3)
        b.js(t, add("https://satu.test/masuk", "saya", "rahasia-satu"))
        b.js(t, add("https://dua.test/", "", "rahasia-dua"))
        b.cdp(t, ("Page.navigate", {"url": "about:blank"}))
        t = enable(b, cloud, "A", PASS)
        ev["A_dibatalkan"] = sync(b, t, accept=False)
        ev["berkas_setelah_batal"] = len(list(cloud.glob("*.broswersandi")))
        ev["A_pertama"] = sync(b, t)
        shot("2b_sandi")
    finally:
        close(b, a, "sandi A")
    b = Browser(app, b_dir)
    try:
        t = enable(b, cloud, "B", PASS)
        ev["B_pertama"] = sync(b, t)
        t, ev["B_isi"] = read(b)
        b.js(t, f"""{api}.getSavedPasswordList().then(async l => {{
            const find = site => l.find(e => e.affiliatedDomains[0].signonRealm === site);
            await {api}.changeCredential({{...find("https://satu.test/"), password: "rahasia-baru", note: ""}});
            const old = find("https://dua.test/");
            await {api}.removeCredential(old.id, old.storedIn); return null; }})""")
        time.sleep(1)
        b.cdp(t, ("Page.navigate", {"url": "about:blank"}))
        ev["B_kedua"] = sync(b, companion(b))
    finally:
        close(b, b_dir, "sandi B")
    ev["dpapi"].append([readable(before), readable(blob), protect()[24:40].hex()[:8]])
    b = Browser(app, a)
    try:
        ev["A_kedua"] = sync(b, companion(b))
        _, ev["A_isi"] = read(b)
    finally:
        close(b, a, "sandi A 2")
    stored = [*cloud.iterdir(), *(p for d in (a, b_dir) for p in (d / "Broswer Sync").iterdir())]
    ev["berkas"] = sorted({p.name.split(".")[-1] for p in stored})
    ev["bocor"] = [p.name for p in stored if b"rahasia-" in p.read_bytes() or b"satu.test" in p.read_bytes()]
    return ("Gagal" in ev["A_dibatalkan"] and ev["berkas_setelah_batal"] == 0 and ev["A_pertama"].startswith("Selesai: 0 ditambahkan")
            and ev["B_pertama"].startswith("Selesai: 2 ditambahkan")
            and ev["B_isi"] == [["https://dua.test/", "", "rahasia-dua"], ["https://satu.test/", "saya", "rahasia-satu"]]
            and "1 diperbarui, 1 dihapus" in ev["A_kedua"] and ev["A_isi"] == [["https://satu.test/", "saya", "rahasia-baru"]]
            and ev["dialog"] and "broswersandi" in ev["berkas"] and not ev["bocor"])


@gate("lepas_tab")
def check_discard(ev, app, chrome):
    first = ["--no-first-run", "--no-default-browser-check"]
    if chrome:
        profile = new_profile()
        b = Browser(chrome, profile, first, "--user-data-dir")
        try:
            open_tabs(b, 20)
            ev["chrome_20_tab_hidup"] = {**memory(b), "versi": b.version["Browser"]}
        finally:
            b.close()
    profile = new_profile()
    # Batas dipendekkan supaya bisa diuji: 4 tab latar hidup, menganggur 20 detik.
    b = Browser(app, profile, [*first, "--memory-manager=4,20"])
    try:
        time.sleep(3)
        open_tabs(b, 20)
        form = next(t for t in b.pages() if "//s1." in t["url"])
        b.js(form, "(() => { const i = document.body.appendChild(document.createElement('input')); i.id = 'isi'; i.focus(); })()")
        b.cdp(form, ("Input.insertText", {"text": "penting"}))
        ev["broswer_sebelum"] = memory(b)
        t = companion(b)
        time.sleep(100)  # alarm berjalan tiap menit
        ev["tab"] = b.js(t, "chrome.tabs.query({}).then(l => l.map(t => [t.url, t.discarded, t.active]))")
        ev["broswer_sesudah"] = memory(b)
        web = [x for x in ev["tab"] if ".localhost" in x[0]]
        ev["dilepas"] = sum(x[1] for x in web)
        ev["formulir_aman"] = not next(x for x in web if "//s1." in x[0])[1]
        # Tab yang dilepas harus termuat lagi saat dibuka.
        ev["dibuka_lagi"] = b.js(t, """(async () => { const [d] = (await chrome.tabs.query({discarded: true}));
            await chrome.tabs.update(d.id, {active: true}); await new Promise(r => setTimeout(r, 4000));
            const n = (await chrome.tabs.query({url: d.url}))[0]; return [n.discarded, n.status, n.title]; })()""")
        return (ev["dilepas"] == 15 and ev["formulir_aman"] and ev["dibuka_lagi"][:2] == [False, "complete"]
                and ev["broswer_sesudah"]["uss_mb"] < ev["broswer_sebelum"]["uss_mb"])
    finally:
        close(b, profile, "lepas_tab")


def main():
    p = argparse.ArgumentParser()
    p.add_argument("--app", required=True, type=pathlib.Path)
    p.add_argument("--chrome", type=pathlib.Path)
    p.add_argument("--only", nargs="*", default=[], help="hanya gate ini, saat mendiagnosis")
    a = p.parse_args()
    only.extend(a.only)
    OUT.mkdir(exist_ok=True)
    serve()
    app = a.app.resolve()
    check_engine(app)
    check_identity(app)
    check_bridge(app)
    check_sync(app)
    chrome = a.chrome if a.chrome and a.chrome.exists() else None
    check_import(app, chrome)
    check_lite(app)
    check_second_profile(app)
    check_only_profile_3(app)
    check_update(app)
    check_import_extensions(app)
    check_auto_update(app)
    check_discard(app, chrome)
    check_passwords(app)
    (OUT / "gate2b.json").write_text(json.dumps(report, indent=1, ensure_ascii=False), encoding="utf-8")
    for k, v in report.items():
        print(f"{k:16} {v['status']}")
    sys.exit(any(v["status"] != "lulus" for v in report.values()))


main()
