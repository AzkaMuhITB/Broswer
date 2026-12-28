//! Sinkronisasi kata sandi, selalu atas permintaan pengguna.
//!
//! Isinya hanya bisa dibaca lewat halaman Pengelola Sandi milik Chromium, yang
//! meminta PIN, sidik jari, atau kata sandi Windows dulu. Ekstensi pendamping
//! hanya melihat jumlahnya, tidak pernah isinya.

use std::{
    collections::BTreeMap,
    sync::{Arc, Mutex},
    thread,
    time::Duration,
};

use browser_sync::{Change, Values};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use serde_json::{Value, json};

use crate::services::{BROKEN, Preferences, SyncState, now};

const PAGE: &str = "chrome://password-manager/";
/// Dialog Windows boleh dibiarkan terbuka selama ini.
const PATIENCE: Duration = Duration::from_secs(180);

const COLLECT: &str = "(async () => {
  const api = chrome.passwordsPrivate;
  const list = (await api.getSavedPasswordList()).filter(e => !e.isPasskey && !e.federationText);
  const full = list.length ? await api.requestCredentialsDetails(list.map(e => e.id)) : [];
  if (full.length !== list.length) throw new Error('daftar kata sandi tidak lengkap');
  return JSON.stringify(full.map(e => ({
    sites: e.affiliatedDomains.map(d => d.signonRealm), username: e.username, password: e.password, note: e.note ?? '' })));
})()";

const APPLY: &str = "(async (changes) => {
  const api = chrome.passwordsPrivate;
  const entries = new Map(), done = { added: 0, changed: 0, removed: 0, failed: [] };
  for (const e of await api.getSavedPasswordList())
    if (!e.isPasskey && !e.federationText)
      for (const d of e.affiliatedDomains) entries.set(d.signonRealm + '\\n' + e.username, e);
  const removed = new Set(changes.filter(c => !c.value).map(c => c.key)), gone = new Set();
  for (const { key, value } of changes) {
    const entry = entries.get(key), [url, username] = key.split('\\n');
    try {
      if (value && entry) {
        await api.changeCredential({ ...entry, password: value.password, note: value.note });
        done.changed++;
      } else if (value) {
        await api.addPassword({ url, username, password: value.password, note: value.note, useAccountStore: false });
        done.added++;
      } else if (entry && !gone.has(entry.id)) {
        // Satu entri bisa mencakup beberapa alamat; hanya dihapus kalau semuanya dihapus.
        if (!entry.affiliatedDomains.every(d => removed.has(d.signonRealm + '\\n' + username))) throw new Error();
        await api.removeCredential(entry.id, entry.storedIn);
        gone.add(entry.id);
        done.removed++;
      }
    } catch { done.failed.push(key); }
  }
  return JSON.stringify(done);
})";

#[derive(Deserialize)]
struct Entry {
    sites: Vec<String>,
    username: String,
    password: String,
    note: String,
}

/// Yang dilakukan halaman; `failed` berisi kunci yang tidak berubah.
#[derive(Deserialize)]
struct Applied {
    added: usize,
    changed: usize,
    removed: usize,
    failed: Vec<String>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize)]
struct Done {
    added: usize,
    changed: usize,
    removed: usize,
    failed: usize,
}

#[derive(Clone, Default, Serialize)]
#[serde(tag = "state", rename_all = "lowercase")]
enum Status {
    #[default]
    Idle,
    Running,
    Done(Done),
    Failed {
        reason: String,
    },
}

/// Keadaan tiap profil.
#[derive(Clone, Default)]
pub struct Passwords(Arc<Mutex<BTreeMap<String, Status>>>);

impl Passwords {
    pub fn status(&self, profile: &str) -> Result<Value, String> {
        Ok(json!(self.0.lock().map_err(|_| BROKEN)?.get(profile).cloned().unwrap_or_default()))
    }

    /// Berjalan di latar, karena pengguna bisa lama menjawab dialog Windows.
    /// Halaman Pengelola Sandi harus sudah dibuka pemanggil.
    pub fn start(&self, profile: &str, sync: Arc<SyncState>, chromium: Arc<dyn Preferences>) -> Result<Value, String> {
        let mut all = self.0.lock().map_err(|_| BROKEN)?;
        if !matches!(all.get(profile), Some(Status::Running)) {
            all.insert(profile.into(), Status::Running);
            let (this, profile) = (self.clone(), profile.to_string());
            thread::spawn(move || {
                let status = match run(&profile, &sync, &*chromium) {
                    Ok(done) => Status::Done(done),
                    Err(reason) => Status::Failed { reason },
                };
                this.0.lock().unwrap_or_else(|e| e.into_inner()).insert(profile, status);
            });
        }
        drop(all);
        self.status(profile)
    }
}

fn run(profile: &str, sync: &SyncState, chromium: &dyn Preferences) -> Result<Done, String> {
    let entries: Vec<Entry> = call(profile, COLLECT, chromium)?;
    let mut current = values(entries);
    let round = |current: &Values| {
        let mut sync = sync.lock().map_err(|_| BROKEN)?;
        sync.as_mut().map_err(|e| e.clone())?.passwords(now(), current)
    };
    let changes: Vec<Change> = round(&current)?.into_iter().filter(|c| syncable(c.key.split('\n').next())).collect();
    if changes.is_empty() {
        return Ok(Done::default());
    }
    let applied: Applied = call(profile, &format!("{APPLY}({})", json!(changes)), chromium)?;
    // Hasilnya dicatat sekarang. Kalau tidak, penghapusan atau perubahan oleh
    // pengguna sebelum sinkronisasi berikutnya dikira belum pernah diterapkan.
    for Change { key, value } in changes.into_iter().filter(|c| !applied.failed.contains(&c.key)) {
        match value {
            Some(value) => current.insert(key, value),
            None => current.remove(&key),
        };
    }
    round(&current)?;
    let Applied { added, changed, removed, failed } = applied;
    Ok(Done { added, changed, removed, failed: failed.len() })
}

/// Hanya situs web biasa: alamat asal saja, seperti yang dibuat Chromium saat
/// kata sandi ditambahkan. Aplikasi Android dan login HTTP dilewati.
fn syncable(site: Option<&str>) -> bool {
    let host = site.and_then(|s| s.strip_prefix("https://").or_else(|| s.strip_prefix("http://")));
    host.and_then(|h| h.strip_suffix('/')).is_some_and(|h| !h.is_empty() && !h.contains(['/', '?', '#', '@']))
}

fn values(entries: Vec<Entry>) -> Values {
    let mut all = Values::new();
    for Entry { sites, username, password, note } in entries {
        for site in sites.iter().filter(|site| syncable(Some(site))) {
            all.insert(format!("{site}\n{username}"), json!({ "password": password, "note": note }));
        }
    }
    all
}

fn call<T: DeserializeOwned>(profile: &str, script: &str, chromium: &dyn Preferences) -> Result<T, String> {
    let reply = chromium.run_in_page(profile, PAGE, script, PATIENCE)?;
    if let Some(text) = reply["result"]["value"].as_str().filter(|_| reply.get("exceptionDetails").is_none()) {
        // Isi `text` rahasia, jadi tidak ikut di pesan galat.
        return serde_json::from_str(text).map_err(|_| "jawaban Pengelola Sandi tidak dikenal".into());
    }
    let reason = reply["exceptionDetails"]["exception"]["description"].as_str().unwrap_or("tanpa keterangan");
    let reason = reason.lines().next().unwrap_or_default();
    Err(format!("kata sandi tidak dapat dibaca atau PIN Windows dibatalkan ({reason})"))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Pengelola Sandi tiruan: alamat dan nama pengguna ke kata sandi.
    #[derive(Default)]
    struct Browser(Mutex<BTreeMap<String, String>>);

    impl Preferences for Browser {
        fn read(&self, _: &str, _: &[&str]) -> Result<Vec<(String, Value)>, String> {
            Ok(Vec::new())
        }
        fn write(&self, _: &str, _: &str, _: &Value) -> Result<(), String> {
            Ok(())
        }
        fn run_in_page(&self, _: &str, _: &str, script: &str, _: Duration) -> Result<Value, String> {
            let mut all = self.0.lock().unwrap();
            let reply = if script == COLLECT {
                json!(all.iter().map(|(key, password)| {
                    let (site, username) = key.split_once('\n').unwrap();
                    json!({ "sites": [site], "username": username, "password": password, "note": "" })
                }).collect::<Vec<_>>())
            } else {
                let changes = script.strip_prefix(APPLY).unwrap().trim_matches(['(', ')']);
                let changes: Vec<Value> = serde_json::from_str(changes).unwrap();
                for change in &changes {
                    let key = change["key"].as_str().unwrap().to_string();
                    match change["value"]["password"].as_str() {
                        Some(password) => all.insert(key, password.into()),
                        None => all.remove(&key),
                    };
                }
                json!({ "added": changes.len(), "changed": 0, "removed": 0, "failed": [] })
            };
            Ok(json!({ "result": { "value": reply.to_string() } }))
        }
    }

    struct Plain;
    impl browser_sync::Vault for Plain {
        fn protect(&self, p: &[u8]) -> Result<Vec<u8>, String> {
            Ok(p.into())
        }
        fn unprotect(&self, p: &[u8]) -> Result<Vec<u8>, String> {
            Ok(p.into())
        }
    }

    #[test]
    fn edits_right_after_the_first_sync_are_kept() {
        let base = std::env::temp_dir().join(format!("broswer-sandi-app-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let cloud = base.join("cloud");
        std::fs::create_dir_all(&cloud).unwrap();
        let open = |name: &str| {
            let mut sync = browser_sync::Sync::open(base.join(name), Box::new(Plain)).unwrap();
            sync.enable(cloud.clone(), "kata sandi panjang".into(), name.into()).unwrap();
            SyncState::new(Ok(sync))
        };
        let (a, b) = ((open("a"), Browser::default()), (open("b"), Browser::default()));
        let round = |(sync, browser): &(SyncState, Browser)| {
            thread::sleep(Duration::from_millis(2)); // jam sinkronisasi dalam milidetik
            run("Default", sync, browser).unwrap()
        };
        let (one, two) = ("https://satu.test/\nsaya".to_string(), "https://dua.test/\n".to_string());
        a.1.0.lock().unwrap().extend([(one.clone(), "lama".into()), (two.clone(), "x".into())]);
        round(&a);
        assert_eq!(round(&b).added, 2);
        b.1.0.lock().unwrap().insert(one.clone(), "baru".into());
        b.1.0.lock().unwrap().remove(&two);
        assert_eq!(round(&b), Done::default());
        round(&a);
        assert_eq!(*a.1.0.lock().unwrap(), BTreeMap::from([(one, "baru".to_string())]));
        std::fs::remove_dir_all(base).unwrap();
    }

    #[test]
    fn only_plain_web_logins_are_synced() {
        for ok in ["https://a.test/", "http://localhost:8080/"] {
            assert!(syncable(Some(ok)), "{ok}");
        }
        for bad in ["android://x@app/", "https://a.test/realm", "https://a.test", "https:///", "chrome://x/", "https://u@a.test/"] {
            assert!(!syncable(Some(bad)), "{bad}");
        }
        let entry = |sites: &[&str]| Entry {
            sites: sites.iter().map(|s| (*s).into()).collect(),
            username: "saya".into(),
            password: "p".into(),
            note: String::new(),
        };
        let all = values(vec![entry(&["https://a.test/", "https://m.a.test/", "android://x@app/"])]);
        assert_eq!(all.keys().collect::<Vec<_>>(), ["https://a.test/\nsaya", "https://m.a.test/\nsaya"]);
    }
}
