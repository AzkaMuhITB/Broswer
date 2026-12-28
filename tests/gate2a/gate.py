"""Gate Fase 2A di Windows: sandbox, codec, Web Store, popup ekstensi, RAM.

Tidak ada hasil yang diasumsikan: tiap pemeriksaan mencatat bukti mentah ke
results/gate.json dan tangkapan layar ke results/*.png. Status yang mungkin:
lulus, gagal, atau tidak_terbukti (pemeriksaan tidak dapat dijalankan).
"""
import argparse, functools, http.server, json, os, pathlib, shutil, statistics
import subprocess, sys, tempfile, threading, time, traceback, urllib.parse, urllib.request

import psutil, websocket
from PIL import ImageGrab

HERE = pathlib.Path(__file__).parent
OUT = pathlib.Path("results")
# uBlock Origin Lite: Manifest V3, sumber terbuka, punya popup.
EXT_ID = "ddkjiahejlhfcafbddmgiahcphecmpfh"
STORE = f"https://chromewebstore.google.com/detail/{EXT_ID}?hl=en"
PORT, WEB = 9333, 8099
report = {}


def shot(name):
    try:
        ImageGrab.grab(all_screens=True).save(OUT / f"{name}.png")
    except Exception as e:
        print("tangkapan layar gagal:", e)


class Browser:
    def __init__(self, exe, profile, extra=(), profile_switch="--profile-dir", relaunches=False):
        self.args = [str(exe), f"{profile_switch}={profile}", f"--remote-debugging-port={PORT}",
                     "--remote-allow-origins=*", "--lang=en-US", *extra]
        self.start = time.time()
        self.proc = subprocess.Popen(self.args)
        for _ in range(120):
            try:
                self.version = self.http("version")
                if self.pages():
                    break
            except OSError:
                pass
            if self.proc.poll() is not None and not relaunches:
                raise RuntimeError(f"browser berhenti, kode {self.proc.returncode}")
            time.sleep(0.25)
        else:
            raise RuntimeError("DevTools tidak merespons dalam 30 detik")
        self.ready = time.time() - self.start
        if relaunches:  # setelah memasang pembaruan, Broswer berjalan sebagai proses baru
            self.proc = next(p for p in psutil.process_iter(["exe", "cmdline"]) if (p.info["exe"] or "").endswith("broswer.exe")
                             and os.path.samefile(p.info["exe"], exe) and not any("--type=" in a for a in p.info["cmdline"]))

    def http(self, path, method="GET"):
        r = urllib.request.Request(f"http://127.0.0.1:{PORT}/json/{path}", method=method)
        with urllib.request.urlopen(r, timeout=20) as f:
            return json.load(f)

    def targets(self):
        return self.http("list")

    def pages(self):
        return [t for t in self.targets() if t["type"] == "page"]

    def cdp(self, target, *calls):
        ws = websocket.create_connection(target["webSocketDebuggerUrl"], timeout=40, suppress_origin=True)
        out = []
        try:
            for i, (method, params) in enumerate(calls, 1):
                ws.send(json.dumps({"id": i, "method": method, "params": params}))
                while (m := json.loads(ws.recv())).get("id") != i:
                    pass
                out.append(m.get("result", m))
        finally:
            ws.close()
        return out

    def js(self, target, expr):
        r = self.cdp(target, ("Runtime.evaluate", {"expression": expr, "awaitPromise": True,
                                                   "returnByValue": True, "userGesture": True}))[0]
        if "exceptionDetails" in r or "result" not in r:
            raise RuntimeError(json.dumps(r)[:600])
        return r["result"].get("value")

    def goto(self, url, wait=4):
        t = self.pages()[0]
        self.cdp(t, ("Page.navigate", {"url": url}))
        time.sleep(wait)
        return next(p for p in self.pages() if p["id"] == t["id"])

    def new_tab(self, url):
        q = urllib.parse.quote(url, safe=":/?=&")
        return self.http(f"new?{q}", "PUT")

    def tree(self):
        try:
            root = psutil.Process(self.proc.pid)
            return [root, *root.children(recursive=True)]
        except psutil.NoSuchProcess:
            return []

    def close(self):
        procs = self.tree()
        try:
            ws = websocket.create_connection(self.version["webSocketDebuggerUrl"], timeout=10, suppress_origin=True)
            ws.send(json.dumps({"id": 1, "method": "Browser.close"}))
            time.sleep(1)
        except Exception as e:
            print("Browser.close:", e)
        _, alive = psutil.wait_procs(procs, timeout=10)
        for p in alive:  # hanya pohon proses yang dijalankan skrip ini
            try:
                p.kill()
            except psutil.NoSuchProcess:
                pass
        psutil.wait_procs(alive, timeout=10)
        self.clean_exit = not alive


def gate(name):
    def deco(fn):
        @functools.wraps(fn)
        def run(*a):
            print(f"== {name}", flush=True)
            try:
                status, evidence = fn(*a)
            except Exception:
                status, evidence = "tidak_terbukti", {"galat": traceback.format_exc()[-1500:]}
            report[name] = {"status": status, "bukti": evidence}
            print(json.dumps(report[name], ensure_ascii=False)[:3000], flush=True)
            shot(name)
        return run
    return deco


@gate("sandbox")
def check_sandbox(b):
    text = b.js(b.goto("chrome://sandbox/"), "document.body.innerText")
    flags = [a for p in b.tree() for a in p.cmdline() if "no-sandbox" in a or "disable-site-isolation" in a]
    import win32api, win32con, win32security
    levels = {}
    for p in b.tree():
        kind = next((a[7:] for a in p.cmdline() if a.startswith("--type=")), "browser")
        h = win32api.OpenProcess(win32con.PROCESS_QUERY_LIMITED_INFORMATION, False, p.pid)
        tok = win32security.OpenProcessToken(h, win32con.TOKEN_QUERY)
        sid = win32security.GetTokenInformation(tok, win32security.TokenIntegrityLevel)[0]
        levels.setdefault(kind, set()).add(sid.GetSubAuthority(sid.GetSubAuthorityCount() - 1))
    levels = {k: sorted(v) for k, v in levels.items()}
    renderers = levels.get("renderer", [])
    ok = bool(renderers) and max(renderers) < 0x1000 and not flags  # di bawah Low = Untrusted
    return ("lulus" if ok else "gagal"), {"integritas": levels, "flag_berbahaya": flags, "chrome_sandbox": text[:2500]}


@gate("codec")
def check_codec(b):
    t = b.goto(f"http://localhost:{WEB}/p.html")
    r = b.js(t, """(()=>{const m=t=>MediaSource.isTypeSupported(t);return{
      h264:m('video/mp4; codecs="avc1.42E01E"'),aac:m('audio/mp4; codecs="mp4a.40.2"'),
      vp9:m('video/webm; codecs="vp9"'),av1:m('video/mp4; codecs="av01.0.05M.08"'),opus:m('audio/webm; codecs="opus"')}})()""")
    return ("lulus" if r["h264"] and r["aac"] else "gagal"), r


def uia_windows(b):
    from pywinauto import Desktop
    pids = {p.pid for p in b.tree()}
    return [w for w in Desktop(backend="uia").windows() if w.process_id() in pids]


def uia_buttons(b):
    found = []
    for w in uia_windows(b):
        for c in w.descendants():
            try:
                if c.element_info.control_type in ("Button", "MenuItem", "SplitButton"):
                    found.append((c.window_text(), c))
            except Exception:
                pass
    return found


def installed(profile):
    d = profile / "Default" / "Extensions" / EXT_ID
    return sorted(p.name for p in d.iterdir()) if d.is_dir() else []


@gate("web_store")
def check_store(b, profile):
    t = b.goto(STORE, 12)
    shot("store_1_halaman")
    find = """(()=>{const l=[...document.querySelectorAll('button')].map(e=>{const r=e.getBoundingClientRect();
      return{t:e.innerText.trim(),d:e.disabled,x:r.x+r.width/2,y:r.y+r.height/2,w:r.width}}).filter(e=>e.t&&e.w);
      return{ua:navigator.userAgent,merek:JSON.stringify(navigator.userAgentData?.brands),judul:document.title,tombol:l}})()"""
    page = b.js(t, find)
    ev = {"halaman": page}
    add = next((x for x in page["tombol"] if x["t"].startswith("Add to")), None)
    if not add or add["d"]:
        return "gagal", ev
    # Pencatat jawaban API Web Store, supaya kegagalan bisa dijelaskan.
    b.js(t, """(() => { window.__log = []; const p = chrome.webstorePrivate; if (!p) { __log.push('tanpa webstorePrivate'); return; }
        for (const k of ['beginInstallWithManifest3', 'completeInstall']) { const f = p[k]; if (!f) { __log.push('tanpa ' + k); continue; }
          try { p[k] = (...a) => { __log.push('panggil ' + k); const cb = a.pop();
            return f.call(p, ...a, (...r) => { __log.push(k + ': ' + JSON.stringify(r) + ' ' + (chrome.runtime?.lastError?.message ?? '')); cb?.(...r); }); }; }
          catch (e) { __log.push(String(e)); } } })()""")
    confirm = None
    ev["di_titik_klik"] = []
    for turn in range(2):
        # Google kadang menampilkan ajakan memakai Chrome yang bisa menutupi tombolnya.
        promo = next((c for n, c in uia_buttons(b) if n == "Don't use Chrome"), None)
        ev["ajakan_chrome"] = promo is not None
        if promo:
            promo.click_input()
            time.sleep(2)
        add = next((x for x in b.js(t, find)["tombol"] if x["t"].startswith("Add to")), add)
        mouse = {"x": add["x"], "y": add["y"], "button": "left", "clickCount": 1}
        ev["di_titik_klik"].append(b.js(t, f"(e => e && [e.tagName, e.id, (e.innerText ?? '').slice(0, 60)])"
                                           f"(document.elementFromPoint({add['x']}, {add['y']}))"))
        b.cdp(t, ("Page.bringToFront", {}), ("Input.dispatchMouseEvent", {"type": "mousePressed", **mouse}),
              ("Input.dispatchMouseEvent", {"type": "mouseReleased", **mouse}))
        for _ in range(10):
            time.sleep(2)
            names = uia_buttons(b)
            confirm = next((c for n, c in names if n == "Add extension"), None)
            if confirm:
                break
        if confirm:
            break
    ev["klik"] = turn + 1
    shot("store_2_dialog")
    ev["tombol_native"] = [n for n, _ in names if n][:60]
    ev["api_store"] = b.js(t, "window.__log")
    ev["halaman_sesudah"] = b.js(t, "document.body.innerText.slice(0, 500)")
    ev["dialog_izin_muncul"] = confirm is not None
    if confirm:
        confirm.click_input()
    for _ in range(30):
        if installed(profile):
            break
        time.sleep(1)
    time.sleep(3)
    shot("store_3_sesudah")
    ev["versi_terpasang"] = installed(profile)
    return ("lulus" if ev["versi_terpasang"] else "gagal"), ev


@gate("popup_ekstensi")
def check_popup(b, profile):
    if not installed(profile):
        return "tidak_terbukti", {"alasan": "ekstensi tidak terpasang"}
    b.goto(f"http://localhost:{WEB}/p.html")
    ev = {}
    button = next((c for n, c in uia_buttons(b) if n == "Extensions"), None)
    ev["tombol_toolbar"] = button is not None
    if not button:
        ev["tombol_native"] = [n for n, _ in uia_buttons(b) if n][:60]
        return "gagal", ev
    button.click_input()
    time.sleep(3)
    shot("popup_1_menu")
    names = uia_buttons(b)
    ev["menu"] = [n for n, _ in names if n][:60]
    item = next((c for n, c in names if n.startswith("uBlock Origin Lite")), None)
    if not item:
        return "gagal", ev
    item.click_input()
    time.sleep(4)
    ev["target_ekstensi"] = [(t["type"], t["url"]) for t in b.targets() if t["url"].startswith("chrome-extension://")]
    pop = next((t for t in b.targets() if t["url"].endswith("/popup.html")), None)
    tabs = []
    for w in uia_windows(b):
        tabs += [c.window_text() for c in w.descendants(control_type="TabItem")]
    ev["tab"] = tabs
    if pop:
        ev["ukuran_popup"] = b.js(pop, "[innerWidth, innerHeight, document.visibilityState, document.body.innerText.slice(0, 300)]")
        ev["ukuran_halaman"] = b.js(next(t for t in b.pages() if f":{WEB}/" in t["url"]), "[innerWidth, innerHeight]")
    # Popup asli: terlihat, lebih sempit dari halaman, dan tidak menambah tab.
    ok = bool(pop) and len(tabs) == 1 and ev["ukuran_popup"][2] == "visible" and ev["ukuran_popup"][0] < ev["ukuran_halaman"][0]
    return ("lulus" if ok else "gagal"), ev


@gate("buka_ulang")
def check_restart(app, profile):
    """Memory Saver tersimpan dan ekstensi masih aktif setelah browser dibuka ulang."""
    state = json.loads((profile / "Local State").read_text(encoding="utf-8"))
    saver = state.get("performance_tuning", {}).get("high_efficiency_mode", {}).get("state")
    b = Browser(app, profile)
    try:
        t = b.goto("chrome://extensions/", 5)
        exts = b.js(t, "chrome.developerPrivate.getExtensionsInfo().then(l => l.map(e => [e.id, e.state, e.version, e.location]))")
    finally:
        b.close()
    ok = saver == 2 and any(e[0] == EXT_ID and e[1] == "ENABLED" for e in exts)
    return ("lulus" if ok else "gagal"), {
        "memory_saver_state": saver, "performance_tuning": state.get("performance_tuning"), "ekstensi": exts}


def memory(b):
    uss = private = n = 0
    for p in b.tree():
        try:
            m = p.memory_full_info()
            uss, private, n = uss + m.uss, private + m.private, n + 1
        except psutil.NoSuchProcess:
            pass
    return {"uss_mb": round(uss / 2**20), "commit_mb": round(private / 2**20), "proses": n}


def bench_one(label, exe, counts, switch, extra):
    prof = pathlib.Path(tempfile.mkdtemp(prefix="gate-"))
    b = Browser(exe, prof, extra, switch)
    rows = {}
    try:
        b.goto(f"http://s1.localhost:{WEB}/p.html?1", 1)
        opened = 1
        for n in counts:
            while opened < n:
                opened += 1
                b.new_tab(f"http://s{opened}.localhost:{WEB}/p.html?{opened}")
                time.sleep(0.5)
            time.sleep(15)
            loaded = sum(b.js(t, "document.readyState") == "complete" for t in b.pages() if f":{WEB}/" in t["url"])
            rows[n] = {**memory(b), "tab_termuat": loaded}
        rows["siap_detik"] = round(b.ready, 2)
        rows["versi"] = b.version["Browser"]
        shot(f"ram_{label}")
    finally:
        b.close()
        rows["keluar_bersih"] = b.clean_exit
        shutil.rmtree(prof, ignore_errors=True)
    return rows


@gate("ram")
def check_ram(app, chrome, counts, reps):
    first = ["--no-first-run", "--no-default-browser-check"]
    raw = {"broswer": [], "chrome": []}
    for _ in range(reps):  # bergantian supaya beban mesin merata
        raw["broswer"].append(bench_one("broswer", app, counts, "--profile-dir", first))
        if chrome:
            raw["chrome"].append(bench_one("chrome", chrome, counts, "--user-data-dir", first))
        print(json.dumps({k: v[-1:] for k, v in raw.items()}), flush=True)
    med = {k: {n: {f: statistics.median(r[n][f] for r in runs) for f in ("uss_mb", "commit_mb", "proses")}
               for n in counts} for k, runs in raw.items() if runs}
    full = all(r[n]["tab_termuat"] == n for runs in raw.values() for r in runs for n in counts)
    return ("lulus" if full else "tidak_terbukti"), {"median": med, "mentah": raw,
            "catatan": "lulus = semua tab termuat dan terukur, bukan berarti lebih hemat dari Chrome"}


def serve():
    h = functools.partial(http.server.SimpleHTTPRequestHandler, directory=str(HERE / "www"))
    h.func.log_message = lambda *a: None
    s = http.server.ThreadingHTTPServer(("127.0.0.1", WEB), h)
    threading.Thread(target=s.serve_forever, daemon=True).start()


def main():
    p = argparse.ArgumentParser()
    p.add_argument("--app", required=True, type=pathlib.Path)
    p.add_argument("--chrome", type=pathlib.Path)
    p.add_argument("--reps", type=int, default=3)
    a = p.parse_args()
    OUT.mkdir(exist_ok=True)
    serve()
    app = a.app.resolve()
    chrome = a.chrome if a.chrome and a.chrome.exists() else None
    profile = pathlib.Path(tempfile.mkdtemp(prefix="gate-"))
    b = None
    try:
        b = Browser(app, profile)
        report["start"] = {"status": "lulus", "bukti": {**b.version, "siap_detik": round(b.ready, 2)}}
        shot("start")
        check_sandbox(b)
        check_codec(b)
        check_store(b, profile)
        check_popup(b, profile)
    except Exception:
        report["start"] = {"status": "gagal", "bukti": {"galat": traceback.format_exc()[-1500:]}}
        shot("start_gagal")
    finally:
        if b:
            b.close()
            report["keluar"] = {"status": "lulus" if b.clean_exit else "gagal", "bukti": {}}
        for log in (p for p in (profile / "broswer.log", profile / "app.log") if p.exists()):
            shutil.copy(log, OUT / log.name)
            print(f"== {log.name}\n" + log.read_text(encoding="utf-8", errors="replace")[-4000:], flush=True)
    if report["start"]["status"] == "lulus":
        check_restart(app, profile)
    if report["start"]["status"] == "lulus" and a.reps:
        check_ram(app, chrome, [1, 5, 10, 20], a.reps)
    (OUT / "gate.json").write_text(json.dumps(report, indent=1, ensure_ascii=False), encoding="utf-8")
    for k, v in report.items():
        print(f"{k:16} {v['status']}")
    # Codec H.264/AAC memang belum ada; selain itu harus lulus.
    sys.exit(any(v["status"] != "lulus" for k, v in report.items() if k != "codec"))


if __name__ == "__main__":
    main()
