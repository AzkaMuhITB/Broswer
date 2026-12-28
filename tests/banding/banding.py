"""Perbandingan adil dengan Chrome: halaman, urutan, dan waktu diam yang sama.

Tiap browser memakai profil baru dan nilai bawaannya. `chrome_hemat` adalah
Chrome dengan Memory Saver pada tingkat paling agresif. Yang diukur: RAM tepat
setelah tab dibuka, RAM setelah ditinggal diam, dan waktu CPU selama diam
(pengganti baterai, karena mesin CI tidak punya baterai).
"""
import argparse, json, pathlib, shutil, sys, tempfile, time

import psutil

sys.path.insert(0, str(pathlib.Path(__file__).parents[1] / "gate2a"))
from gate import OUT, WEB, Browser, memory, serve  # noqa: E402

FIRST = ["--no-first-run", "--no-default-browser-check"]
SAVER = {"performance_tuning": {"high_efficiency_mode": {"state": 2, "aggressiveness": 2}}}


def breakdown(b):
    """RAM (USS, MB) per jenis proses, untuk mencari bagian yang bisa dihemat."""
    out = {}
    for p in b.tree():
        try:
            args = p.cmdline()
            kind = next((a[7:] for a in args if a.startswith("--type=")), "browser")
            if "--extension-process" in args:
                kind = "ekstensi"
            elif kind == "utility":
                kind = next((a.split("=")[1] for a in args if a.startswith("--utility-sub-type=")), kind)
            out.setdefault(kind, []).append(round(p.memory_full_info().uss / 2**20))
        except psutil.NoSuchProcess:
            pass
    return out


def cpu(b):
    times = {}
    for p in b.tree():
        try:
            t = p.cpu_times()
            times[p.pid, p.create_time()] = t.user + t.system
        except psutil.NoSuchProcess:
            pass
    return times


def used(before, after):
    """Proses yang berakhir di tengah jalan hanya terhitung sampai sampel awal."""
    return round(sum(t - before.get(k, 0) for k, t in after.items()), 2)


def measure(exe, switch, tabs, idle, state=None, extra=()):
    profile = pathlib.Path(tempfile.mkdtemp(prefix="banding-"))
    if state:
        (profile / "Local State").write_text(json.dumps(state), encoding="utf-8")
    b = Browser(exe, profile, [*FIRST, *extra], switch)
    try:
        row = {"versi": b.version["Browser"], "siap_detik": round(b.ready, 2)}
        b.goto(f"http://s1.localhost:{WEB}/p.html?1", 1)
        for i in range(2, tabs + 1):
            b.new_tab(f"http://s{i}.localhost:{WEB}/p.html?{i}")
            time.sleep(0.5)
        time.sleep(15)
        row["awal"], row["rincian_awal"] = memory(b), breakdown(b)
        start = cpu(b)
        time.sleep(idle - 60)
        late = cpu(b)
        time.sleep(60)
        end = cpu(b)
        row["diam"], row["rincian_diam"] = memory(b), breakdown(b)
        row["cpu_menit_terakhir"] = used(late, end)
        row["cpu_selama_diam"] = used(start, end)
        saved = json.loads((profile / "Local State").read_text(encoding="utf-8")).get("performance_tuning", {})
        row["memory_saver"] = saved.get("high_efficiency_mode")
        return row
    finally:
        b.close()
        shutil.rmtree(profile, ignore_errors=True)


def main():
    p = argparse.ArgumentParser()
    p.add_argument("--app", required=True)
    p.add_argument("--chrome", required=True)
    p.add_argument("--tabs", type=int, required=True)
    p.add_argument("--rep", type=int, required=True)
    p.add_argument("--idle", type=int, default=480)
    a = p.parse_args()
    OUT.mkdir(exist_ok=True)
    serve()
    app, chrome = str(pathlib.Path(a.app).resolve()), a.chrome
    runs = [("broswer", app, "--profile-dir", None, ()), ("broswer_maksimal", app, "--profile-dir", None, ["--max-saving"]),
            ("chrome_bawaan", chrome, "--user-data-dir", None, ()),
            ("chrome_hemat", chrome, "--user-data-dir", SAVER, ())]
    turn = a.rep % len(runs)
    out = {"tab": a.tabs, "ram_mesin_gb": round(psutil.virtual_memory().total / 2**30, 1)}
    for name, exe, switch, state, extra in runs[turn:] + runs[:turn]:  # urutan berputar tiap ulangan
        out[name] = measure(exe, switch, a.tabs, a.idle, state, extra)
        print(name, json.dumps(out[name]), flush=True)
    print("BANDING " + json.dumps(out), flush=True)
    (OUT / f"banding-{a.tabs}-{a.rep}.json").write_text(json.dumps(out, indent=1), encoding="utf-8")


if __name__ == "__main__":
    main()
