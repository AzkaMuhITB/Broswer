"""Mode Lite di situs sungguhan: RAM halaman dan jumlah berkas yang dimuat,
dengan Lite mati dan menyala, di mesin dan jam yang sama.

Isi situs berubah tiap saat, jadi angkanya per situs lebih kasar daripada
`banding.py`. Situs yang gagal terbuka dicatat, tidak dihitung diam-diam.
"""
import argparse, json, pathlib, statistics, sys, tempfile, time

sys.path.insert(0, str(pathlib.Path(__file__).parents[1] / "gate2a"))
from banding import breakdown, cpu, used  # noqa: E402
from gate import OUT, Browser, shot  # noqa: E402

PAGE = "chrome-extension://phkibihidabomfigidpgcijlhnmdeicf/sync.html"
SITES = ["https://www.detik.com/", "https://www.kompas.com/", "https://www.tribunnews.com/", "https://www.liputan6.com/",
         "https://edition.cnn.com/", "https://www.theguardian.com/international", "https://id.wikipedia.org/wiki/Indonesia"]
INFO = """({judul: document.title, berkas: performance.getEntriesByType('resource').length,
  teks: document.body.innerText.length, tinggi: document.documentElement.scrollHeight})"""


def set_lite(b, on):
    t = b.new_tab(PAGE)
    for _ in range(10):
        time.sleep(2)
        if b.js(t, "!!document.getElementById('liteForm')"):
            break
        b.cdp(t, ("Page.navigate", {"url": PAGE}))
    b.js(t, f"document.getElementById('lite').checked = {json.dumps(on)}; document.querySelector('#liteForm button').click()")
    time.sleep(3)
    state = b.js(t, "chrome.declarativeNetRequest.getSessionRules().then(r => r.length)")
    if bool(state) != on:
        raise RuntimeError(f"mode Lite tidak sesuai: {state}")
    b.cdp(t, ("Page.navigate", {"url": "about:blank"}))


def main():
    p = argparse.ArgumentParser()
    p.add_argument("--app", required=True)
    p.add_argument("--rep", type=int, default=0)
    a = p.parse_args()
    OUT.mkdir(exist_ok=True)
    rows = {s: {} for s in SITES}
    for on in ([False, True] if a.rep % 2 == 0 else [True, False]):
        name = "lite" if on else "biasa"
        for site in SITES:  # profil baru tiap situs, supaya cache dan proses lama tidak ikut
            b = Browser(str(pathlib.Path(a.app).resolve()), pathlib.Path(tempfile.mkdtemp(prefix="lite-")))
            try:
                set_lite(b, on)
                before = cpu(b)
                t = b.goto(site, 25)
                after, ram = cpu(b), breakdown(b)
                rows[site][name] = {"ram_halaman_mb": sum(ram.get("renderer", [])), "ram_total_mb": sum(map(sum, ram.values())),
                                    "cpu_detik": used(before, after), **b.js(t, INFO)}
                shot(f"lite_{SITES.index(site)}_{name}_{a.rep}")
            except Exception as e:
                rows[site][name] = {"galat": str(e)[:300]}
            finally:
                b.close()
            print(site, name, json.dumps(rows[site][name], ensure_ascii=False), flush=True)
    good = [r for r in rows.values() if all("ram_halaman_mb" in r.get(k, {}) for k in ("biasa", "lite"))]
    med = {f: [statistics.median(r[k][f] for r in good) for k in ("biasa", "lite")]
           for f in ("ram_halaman_mb", "ram_total_mb", "cpu_detik", "berkas")} if good else {}
    print("LITE " + json.dumps({"situs_terbuka": len(good), "median_biasa_vs_lite": med}), flush=True)
    (OUT / f"lite-{a.rep}.json").write_text(json.dumps(rows, indent=1, ensure_ascii=False), encoding="utf-8")


if __name__ == "__main__":
    main()
