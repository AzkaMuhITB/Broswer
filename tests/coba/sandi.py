import json, pathlib, subprocess, sys, tempfile, threading, time
sys.path.insert(0, "tests/gate2a")
from gate import OUT, Browser
OUT.mkdir(exist_ok=True)
import psutil
from pywinauto import Desktop
b = Browser(pathlib.Path(sys.argv[1]).resolve(), tempfile.mkdtemp())
t = b.goto("chrome://password-manager/passwords", 4)
P = "chrome.passwordsPrivate"
def js(e):
    try: r = b.js(t, e)
    except Exception as x: r = "GALAT " + str(x)[:500]
    print(e[:90], "=>", json.dumps(r)[:900], flush=True); return r
js(f"typeof {P}")
add = lambda u, n, p: js(f"{P}.addPassword({{url:'{u}',username:'{n}',password:'{p}',note:'',useAccountStore:false}}).then(()=>'ok')")
add("https://satu.test/login", "saya", "rahasia1"); add("https://satu.test/login", "saya", "rahasia1"); add("https://dua.test/", "", "rahasia2")
time.sleep(1)
js(f"{P}.getSavedPasswordList()")
def windows():
    for w in Desktop(backend="uia").windows():
        try: print("  jendela:", psutil.Process(w.process_id()).name(), repr(w.window_text()), w.class_name(), [c.window_text() for c in w.descendants() if c.window_text()][:12] if w.class_name() != "Chrome_WidgetWin_1" else "", flush=True)
        except Exception as x: print("  ?", x)
result = []
E = f"{P}.getSavedPasswordList().then(l => {P}.requestCredentialsDetails(l.map(e=>e.id)))"
threading.Thread(target=lambda: result.append(js(E)), daemon=True).start()
time.sleep(6)
if not result: windows()
print("hasil", bool(result))
b.close()
