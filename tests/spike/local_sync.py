"""Uji kelayakan: sinkronisasi lokal bawaan Chromium (roaming profile).

Dua profil memakai folder yang sama, bergantian. Chrome diuji dengan cara yang
sama sebagai kontrol, supaya kegagalan bisa dibedakan: khusus CEF atau umum.
"""
import json, pathlib, sys, tempfile, time, traceback

sys.path.insert(0, str(pathlib.Path(__file__).parents[1] / "gate2a"))
from gate import OUT, Browser, shot  # noqa: E402

SECRET = "sandi-uji-lokal"
TEXT = """(() => { const o = []; const w = n => { if (n.nodeName == 'STYLE' || n.nodeName == 'SCRIPT') return;
  if (n.nodeType == 3 && n.data.trim()) o.push(n.data.trim()); if (n.shadowRoot) w(n.shadowRoot); n.childNodes.forEach(w); };
  w(document.body); return o.join(' | '); })()"""


def ask(b, page, script, ev, key):
    try:
        ev[key] = b.js(b.goto(page, 4), script)
    except Exception as e:
        ev[key] = f"GALAT {str(e)[:400]}"


def use(exe, switch, profile, folder, first, ev):
    b = Browser(exe, profile, ["--no-first-run", "--no-default-browser-check", "--enable-local-sync-backend",
                               f"--local-sync-backend-dir={folder}"], switch)
    try:
        time.sleep(8)
        if first:
            ask(b, "chrome://bookmarks/", """chrome.bookmarks.create({parentId: '1', title: 'DARI_A', url: 'https://a.test/'})
                .then(x => x.title)""", ev, "buat_bookmark")
            ask(b, "chrome://password-manager/passwords", f"""chrome.passwordsPrivate.addPassword({{url: 'https://a.test/',
                username: 'u', password: '{SECRET}', note: '', useAccountStore: false}}).then(() => 'ok')""", ev, "buat_sandi")
            ask(b, "chrome://settings/", """chrome.settingsPrivate.setPref('bookmark_bar.show_on_all_tabs', true)""", ev, "ubah_setelan")
            time.sleep(8)
        ask(b, "chrome://bookmarks/", "chrome.bookmarks.search({title: 'DARI_A'}).then(l => l.length)", ev, "bookmark")
        ask(b, "chrome://password-manager/passwords", """chrome.passwordsPrivate.getCredentialGroups()
            .then(l => l.map(g => g.name))""", ev, "sandi")
        ask(b, "chrome://settings/", "chrome.settingsPrivate.getPref('bookmark_bar.show_on_all_tabs').then(p => p.value)", ev, "setelan")
        ask(b, "chrome://sync-internals/", TEXT, ev, "internal")
        ev["internal"] = str(ev["internal"])[:6000]
        shot(f"lokal_{exe.stem}_{'a' if first else 'b'}")
    finally:
        b.close()


def main():
    OUT.mkdir(exist_ok=True)
    out = {}
    for name, exe, switch in [("lincah", sys.argv[1], "--profile-dir"), ("chrome", sys.argv[2], "--user-data-dir")]:
        out[name] = ev = {"a": {}, "b": {}}
        base = pathlib.Path(tempfile.mkdtemp(prefix="lokal-"))
        folder = base / "bersama"
        folder.mkdir()
        try:
            exe = pathlib.Path(exe).resolve()
            use(exe, switch, base / "a", folder, True, ev["a"])
            ev["berkas"] = [[str(p.relative_to(folder)), p.stat().st_size, b"DARI_A" in p.read_bytes(),
                             SECRET.encode() in p.read_bytes()] for p in folder.rglob("*") if p.is_file()]
            use(exe, switch, base / "b", folder, False, ev["b"])
        except Exception:
            ev["galat"] = traceback.format_exc()[-1500:]
        print(f"HASIL {name} " + json.dumps(ev, ensure_ascii=False), flush=True)
    (OUT / "local_sync.json").write_text(json.dumps(out, indent=1, ensure_ascii=False), encoding="utf-8")


main()
