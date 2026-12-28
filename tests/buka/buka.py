"""Meniru klik ganda di laptop: folder data bawaan, "Profile 3", Hemat maksimal, ekstensi
terpasang, dan versi lama yang dihentikan paksa. Lulus bila jendelanya terlihat.

`--baru` dan `--lama` adalah folder aplikasi. Bukti mentah ditulis ke results/buka.json.
"""
import argparse, json, os, pathlib, shutil, subprocess, sys, tempfile, time, traceback

import psutil, win32con, win32gui, win32process

sys.path.insert(0, str(pathlib.Path(__file__).parents[1] / "gate2a"))
from gate import OUT, Browser, shot  # noqa: E402

PAGE = "chrome-extension://phkibihidabomfigidpgcijlhnmdeicf/sync.html"
EXTENSIONS = ["ddkjiahejlhfcafbddmgiahcphecmpfh", "eimadpbcbfnmbkopoojfekhnkhdbieeh"]
report = {}


def processes(apps):
    """Hanya proses dari folder salinan milik uji ini."""
    found = []
    for p in psutil.process_iter(["exe"]):
        if p.info["exe"] and any(pathlib.Path(p.info["exe"]).is_relative_to(a) for a in apps):
            found.append(p)
    return found


def windows(apps):
    pids, found = {p.pid for p in processes(apps)}, []

    def visit(h, _):
        if win32gui.IsWindowVisible(h) and win32process.GetWindowThreadProcessId(h)[1] in pids:
            found.append((h, win32gui.GetClassName(h), win32gui.GetWindowText(h)))
    win32gui.EnumWindows(visit, None)
    return found


def kill(apps, only_main=False):
    for p in processes(apps):
        try:
            if not only_main or not any("--type=" in a for a in p.cmdline()):
                p.kill()
        except psutil.NoSuchProcess:
            pass
    time.sleep(2)


def double_click(ev, name, app, apps, data):
    """Sebelum ini jendela lama dicatat, supaya yang dihitung hanya jendela baru."""
    before = {h for h, *_ in windows(apps)}
    start, opened = time.time(), []
    p = subprocess.Popen([str(app / "broswer.exe")], cwd=app)
    while time.time() - start < 30 and not opened:
        time.sleep(0.5)
        opened = [w[1:] for w in windows(apps) if w[0] not in before]
    seconds = round(time.time() - start, 1)
    time.sleep(5)  # terbuka lalu hilang juga gagal
    left = [w[1:] for w in windows(apps) if w[0] not in before]
    ev[name] = {"terbuka": opened, "detik": seconds, "setelah_5_detik": left, "kode": p.poll()}
    shot(f"buka_{name}")
    ok = any(c.startswith("Chrome_WidgetWin") for c, _ in left)
    print(name, "lulus" if ok else "GAGAL", json.dumps(ev[name], ensure_ascii=False), flush=True)
    if not ok:
        for log in ("app.log", "broswer.log"):
            if (data / log).exists():
                print(f"-- {log}\n" + (data / log).read_text(encoding="utf-8", errors="replace")[-3000:], flush=True)
    return ok


def run(ev, new, old):
    base = pathlib.Path(tempfile.mkdtemp(prefix="buka-"))
    os.environ["LOCALAPPDATA"] = str(base)
    data = base / "Broswer" / "User Data"
    apps = []
    for source, name in ((old, "Broswer-windows-x64"), (new, "Broswer-windows-x64 (1)")):
        apps.append(base / "Downloads" / "Compressed" / name)
        shutil.copytree(source, apps[-1])
    old, new = apps
    results = []
    click = lambda name, app: results.append(double_click(ev, name, app, apps, data))  # noqa: E731
    try:
        click("profil_baru", new)
        kill(apps)
        shutil.rmtree(base / "Broswer")

        (data / "Profile 3").mkdir(parents=True)
        (data / "Local State").write_text(json.dumps({"profile": {
            "last_used": "Profile 3", "info_cache": {"Profile 3": {"name": "Saya"}}}}), encoding="utf-8")
        (data / "Broswer").mkdir()
        (data / "Broswer" / "settings.json").write_text(json.dumps({"max_saving": True, "lite": True, "video_height": 480}))
        click("versi_lama", old)
        click("lama_masih_berjalan", new)
        kill(apps)
        click("setelah_end_task", new)
        kill(apps, only_main=True)
        click("setelah_proses_utama_mati", new)
        kill(apps)

        # Ekstensi asli dipasang lewat halaman pengaturan, seperti pengguna.
        b = Browser(new / "broswer.exe", data)
        t = b.new_tab(PAGE)
        time.sleep(5)
        b.js(t, f"chrome.runtime.sendMessage({{call: 'extensions/install', body: {json.dumps(EXTENSIONS)}}})")
        time.sleep(15)
        ev["ekstensi"] = b.js(t, f"""Promise.all({json.dumps(EXTENSIONS)}.map(async id => {{
            await chrome.management.setEnabled(id, true); return (await chrome.management.get(id)).enabled; }}))""")
        for url in ("https://www.wikipedia.org/", "https://github.com/", "https://www.google.com/"):
            b.new_tab(url)
        time.sleep(8)
        kill(apps)
        click("ekstensi_lalu_end_task", new)
        for h, *_ in windows(apps):
            win32gui.PostMessage(h, win32con.WM_CLOSE, 0, 0)
        time.sleep(1)
        ev["proses_1_detik_setelah_ditutup"] = len(processes(apps))
        click("buka_lagi_setelah_ditutup", new)
        for h, *_ in windows(apps):
            win32gui.PostMessage(h, win32con.WM_CLOSE, 0, 0)
        time.sleep(15)
        ev["proses_15_detik_setelah_ditutup"] = len(processes(apps))
        click("buka_lagi_15_detik", new)
    finally:
        kill(apps)
    return all(results)


if __name__ == "__main__":
    a = argparse.ArgumentParser()
    a.add_argument("--baru", type=pathlib.Path, required=True)
    a.add_argument("--lama", type=pathlib.Path, required=True)
    a = a.parse_args()
    OUT.mkdir(exist_ok=True)
    ok = False
    try:
        ok = run(report, a.baru.resolve(), a.lama.resolve())
    except Exception:
        report["galat"] = traceback.format_exc()
        print(report["galat"], flush=True)
    (OUT / "buka.json").write_text(json.dumps(report, indent=1, ensure_ascii=False), encoding="utf-8")
    print(json.dumps({k: v for k, v in report.items() if not isinstance(v, dict)}, ensure_ascii=False))
    sys.exit(not ok)
