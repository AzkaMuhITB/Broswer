//! Layanan Rust yang dipanggil ekstensi pendamping lewat jembatan.

use std::{
    collections::HashMap,
    path::PathBuf,
    sync::{Arc, Mutex},
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use browser_sync::{Snapshot, Sync};
use chromium_integration::Handler;
use memory_manager::{Policy, Tab, to_discard};
use serde::{Deserialize, de::DeserializeOwned};
use serde_json::{Value, json};

use crate::{
    import,
    passwords::Passwords,
    settings::{Settings, Values},
    update::Updater,
    vault::SystemVault,
};

#[derive(Deserialize)]
struct Enable {
    folder: PathBuf,
    passphrase: String,
    name: String,
}

#[derive(Deserialize)]
struct Memory {
    tabs: Vec<Tab>,
    free_ram: f64,
}

/// Profil pertama Chromium. Keadaan sinkronisasinya langsung di folder sinkronisasi.
pub const FIRST_PROFILE: &str = "Default";

const PREF: &str = "pref:";

/// `<tab hidup>,<detik menganggur>`, untuk pengujian.
pub fn parse_policy(value: &str) -> Result<Policy, String> {
    let parse = || {
        let (keep, seconds) = value.split_once(',')?;
        let idle_ms = u64::from(seconds.parse::<u32>().ok()?) * 1000;
        Some(Policy { keep: keep.parse().ok()?, idle_ms, sites: Vec::new() })
    };
    parse().ok_or_else(|| format!("--memory-manager: '{value}' bukan <tab>,<detik>"))
}

/// Preferensi browser yang ikut disinkronkan. Hanya kenyamanan: setelan
/// keamanan dan privasi sengaja diatur sendiri di tiap perangkat.
pub const SHARED_PREFS: [&str; 16] = [
    "bookmark_bar.show_on_all_tabs",
    "browser.enable_spellchecking",
    "browser.show_forward_button",
    "browser.show_home_button",
    "browser.theme.color_scheme2",
    "download.prompt_for_download",
    "homepage",
    "homepage_is_newtabpage",
    "intl.selected_languages",
    "session.restore_on_startup",
    "side_panel.is_right_aligned",
    "spellcheck.dictionaries",
    "translate.enabled",
    "webkit.webprefs.default_fixed_font_size",
    "webkit.webprefs.default_font_size",
    "webkit.webprefs.minimum_font_size",
];

/// Preferensi Chromium milik satu profil, sebagai JSON.
pub trait Preferences: Send + std::marker::Sync {
    fn read(&self, profile: &str, names: &[&str]) -> Result<Vec<(String, Value)>, String>;
    fn write(&self, profile: &str, name: &str, value: &Value) -> Result<(), String>;
    /// Jawaban `Runtime.evaluate` dari halaman bawaan Chromium yang sedang terbuka.
    fn run_in_page(&self, profile: &str, url: &str, script: &str, limit: Duration) -> Result<Value, String>;
}

pub fn handler(
    sync_dir: PathBuf,
    settings: Settings,
    policy: Option<Policy>,
    prefs: Arc<dyn Preferences>,
    updater: Option<Arc<Updater>>,
) -> Handler {
    // Tiap profil punya bookmark sendiri, jadi keadaan sinkronisasinya juga
    // terpisah. Kalau dicampur, bookmark profil lain terbaca sebagai terhapus.
    let profiles = Mutex::new(HashMap::<String, Arc<SyncState>>::new());
    let sync_of = move |profile: &str| {
        let mut open = profiles.lock().map_err(|_| BROKEN)?;
        let state = open.entry(profile.into()).or_insert_with(|| {
            let dir = if profile == FIRST_PROFILE { sync_dir.clone() } else { sync_dir.join(profile) };
            Arc::new(Mutex::new(Sync::open(dir, Box::new(SystemVault))))
        });
        Ok::<_, String>(state.clone())
    };
    let settings = Mutex::new(settings);
    let passwords = Passwords::default();
    Arc::new(move |profile, path, body| {
        if let Some(action) = path.strip_prefix("update/") {
            let updater = updater.as_ref().ok_or("folder Broswer tidak dapat ditulisi, jadi tidak bisa diperbarui")?;
            if action == "check" {
                updater.check_now();
            }
            return write(json!(updater.status()));
        }
        let sync = sync_of(profile)?;
        match path {
            "passwords/start" => return write(passwords.start(profile, sync, prefs.clone())?),
            "passwords/status" => return write(passwords.status(profile)?),
            _ => {}
        }
        write(answer(path, body, &sync, &settings, &policy, &Prefs { profile, all: &*prefs })?)
    })
}

pub const BROKEN: &str = "layanan berhenti karena galat internal";

pub type SyncState = Mutex<Result<Sync, String>>;

/// Preferensi profil yang sedang dilayani.
struct Prefs<'a> {
    profile: &'a str,
    all: &'a dyn Preferences,
}

/// Daftar pemasangan awal milik Chromium, per profil. Chromium mengunduhnya dari
/// Web Store dan membiarkannya nonaktif sampai pengguna menyetujui.
const INSTALL_LIST: &str = "extensions.install.initiallist";

/// Menambah ekstensi ke daftar itu. Yang sudah ada tidak boleh dibuang dari
/// daftar, karena Chromium akan mencopot ekstensinya.
fn install(ids: Vec<String>, prefs: &Prefs) -> Result<Value, String> {
    if ids.len() > 200 || !ids.iter().all(|id| import::is_extension_id(id)) {
        return Err("ID ekstensi tidak valid".into());
    }
    let found = prefs.all.read(prefs.profile, &[INSTALL_LIST])?;
    let Some((_, Value::Array(mut list))) = found.into_iter().find(|(name, _)| name == INSTALL_LIST) else {
        return Err("Chromium ini tidak mendukung pemasangan dari daftar".into());
    };
    for id in ids.into_iter().map(Value::from) {
        if !list.contains(&id) {
            list.push(id);
        }
    }
    prefs.all.write(prefs.profile, INSTALL_LIST, &Value::Array(list))?;
    Ok(json!({}))
}

/// Satu putaran. Preferensi diurus di sini, sisanya oleh ekstensi pendamping.
fn round(sync: &mut Sync, mut snapshot: Snapshot, prefs: &Prefs) -> Result<Value, String> {
    snapshot.values.retain(|key, _| !key.starts_with(PREF));
    for (name, value) in prefs.all.read(prefs.profile, &SHARED_PREFS)? {
        snapshot.values.insert(format!("{PREF}{name}"), value);
    }
    let mut changes = sync.round(now(), snapshot)?;
    let mut problems = Vec::new();
    changes.values.retain(|change| {
        let Some(name) = change.key.strip_prefix(PREF) else { return true };
        // Nama dan nilai dari perangkat lain tidak dipercaya begitu saja.
        if let Some(value) = change.value.as_ref().filter(|v| allowed(name, v)) {
            problems.extend(prefs.all.write(prefs.profile, name, value).err());
        }
        false
    });
    Ok(json!({ "ops": changes.ops, "values": changes.values, "problems": problems }))
}

fn allowed(name: &str, value: &Value) -> bool {
    let url = value.as_str().unwrap_or_default();
    let web = url.is_empty() || url.starts_with("https://") || url.starts_with("http://");
    SHARED_PREFS.contains(&name) && (name != "homepage" || web)
}

fn answer(
    path: &str,
    body: &[u8],
    sync: &SyncState,
    settings: &Mutex<Settings>,
    policy: &Option<Policy>,
    prefs: &Prefs,
) -> Result<Value, String> {
    let mut settings = settings.lock().map_err(|_| BROKEN)?;
    match path {
        "memory/decide" => {
            let input: Memory = read(body)?;
            if policy.is_none() && !settings.values.memory {
                return Err("manajer memori tidak aktif".into());
            }
            let policy = policy.clone().unwrap_or_else(|| settings.values.policy());
            return Ok(json!(to_discard(&input.tabs, input.free_ram, &policy)));
        }
        "settings/get" => return Ok(json!(settings.values)),
        "settings/set" => {
            settings.update(read::<Values>(body)?)?;
            return Ok(json!(settings.values));
        }
        "import/profiles" => {
            let path: String = read(body)?;
            return Ok(json!(if path.is_empty() { import::find() } else { import::find_in(&path)? }));
        }
        "import/load" => {
            let (folder, id): (PathBuf, String) = read(body)?;
            return Ok(json!(import::load(&folder, &id)?));
        }
        _ => {}
    }
    let memory = policy.is_some() || settings.values.memory;
    drop(settings); // sinkronisasi bisa lama; jangan menahan manajer memori
    if path == "extensions/install" {
        return install(read(body)?, prefs);
    }
    let mut guard = sync.lock().map_err(|_| BROKEN)?;
    let sync = guard.as_mut().map_err(|e| e.clone())?;
    Ok(match path {
        "config" => json!({ "sync": sync.status().enabled, "memory": memory }),
        "sync/status" => json!({ "status": sync.status(), "suggestions": cloud_folders() }),
        "sync/enable" => {
            let input: Enable = read(body)?;
            sync.enable(input.folder, input.passphrase, input.name)?;
            json!({})
        }
        "sync/disable" => {
            sync.disable()?;
            json!({})
        }
        "sync/round" => round(sync, read(body)?, prefs)?,
        _ => return Err(format!("jalur tidak dikenal: {path}")),
    })
}

fn read<T: DeserializeOwned>(body: &[u8]) -> Result<T, String> {
    serde_json::from_slice(body).map_err(|e| format!("permintaan tidak valid: {e}"))
}

fn write(value: Value) -> Result<Vec<u8>, String> {
    serde_json::to_vec(&value).map_err(|e| e.to_string())
}

pub fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or(Duration::ZERO).as_millis() as u64
}

/// Folder layanan cloud yang terpasang di komputer ini.
fn cloud_folders() -> Vec<PathBuf> {
    let home = std::env::var_os("USERPROFILE").or_else(|| std::env::var_os("HOME")).map(PathBuf::from);
    let mut found: Vec<PathBuf> = std::env::var_os("OneDrive").map(PathBuf::from).into_iter().collect();
    for name in ["OneDrive", "My Drive", "Google Drive", "Dropbox"] {
        found.extend(home.as_ref().map(|h| h.join(name)));
    }
    found.push("G:\\My Drive".into());
    found.retain(|p| p.is_dir());
    found.sort();
    found.dedup();
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn policy_switch_is_validated() {
        let p = parse_policy("2,30").unwrap();
        assert_eq!((p.keep, p.idle_ms), (2, 30_000));
        assert!(parse_policy("").is_err() && parse_policy("2").is_err() && parse_policy("a,b").is_err());
    }

    #[derive(Clone, Default)]
    struct Fake(Arc<Mutex<std::collections::BTreeMap<String, Value>>>);

    impl Preferences for Fake {
        fn read(&self, _: &str, _: &[&str]) -> Result<Vec<(String, Value)>, String> {
            Ok(self.0.lock().unwrap().clone().into_iter().collect())
        }
        fn write(&self, _: &str, name: &str, value: &Value) -> Result<(), String> {
            self.0.lock().unwrap().insert(name.into(), value.clone());
            Ok(())
        }
        fn run_in_page(&self, _: &str, _: &str, _: &str, _: Duration) -> Result<Value, String> {
            Err("tidak ada halaman".into())
        }
    }

    #[test]
    fn memory_manager_follows_the_saved_setting() {
        let dir = std::env::temp_dir().join(format!("broswer-layanan-{}", std::process::id()));
        let (settings, _) = Settings::open(dir.join("settings.json"));
        let handler = handler(dir.join("sync"), settings, None, Arc::new(Fake::default()), None);
        let call = |path: &str, body: &str| handler(FIRST_PROFILE, path, body.as_bytes());
        let tabs = r#"{"free_ram":0.5,"tabs":[{"id":7,"active":false,"pinned":false,"audible":false,
            "discarded":false,"dirty":false,"web":true,"host":"a.test","idleMs":600000}]}"#;
        assert_eq!(call("memory/decide", tabs).unwrap(), br#"{"discard":[],"next_minutes":5}"#);
        call("settings/set", r#"{"keep_tabs":0,"idle_minutes":5}"#).unwrap();
        assert_eq!(call("memory/decide", tabs).unwrap(), br#"{"discard":[7],"next_minutes":5}"#);
        call("settings/set", r#"{"memory":false}"#).unwrap();
        assert!(call("memory/decide", tabs).is_err());
        assert!(call("lain", "{}").is_err());
        assert!(!Settings::open(dir.join("settings.json")).0.values.memory);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn each_profile_has_its_own_sync() {
        let dir = std::env::temp_dir().join(format!("broswer-profil-{}", std::process::id()));
        let cloud = dir.join("cloud");
        std::fs::create_dir_all(&cloud).unwrap();
        let (settings, _) = Settings::open(dir.join("settings.json"));
        let handler = handler(dir.join("sync"), settings, None, Arc::new(Fake::default()), None);
        let enable = json!({ "folder": cloud, "passphrase": "kata sandi untuk uji", "name": "A" }).to_string();
        handler("Profile 3", "sync/enable", enable.as_bytes()).unwrap();
        let enabled = |profile: &str| {
            let config: Value = serde_json::from_slice(&handler(profile, "config", b"{}").unwrap()).unwrap();
            config["sync"].as_bool().unwrap()
        };
        assert!(enabled("Profile 3") && !enabled(FIRST_PROFILE) && !enabled("Profile 4"));
        assert!(dir.join("sync").join("Profile 3").join("state.json").is_file());
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn install_list_only_grows_and_rejects_bad_ids() {
        let fake = Fake::default();
        let prefs = Prefs { profile: FIRST_PROFILE, all: &fake };
        let (a, b) = ("a".repeat(32), "b".repeat(32));
        assert!(install(vec![a.clone()], &prefs).is_err(), "preferensi tidak dikenal");
        fake.write(FIRST_PROFILE, INSTALL_LIST, &json!([a])).unwrap();
        install(vec![b.clone(), a.clone()], &prefs).unwrap();
        assert_eq!(fake.0.lock().unwrap()[INSTALL_LIST], json!([a, b]));
        assert!(install(vec!["../x".into()], &prefs).is_err());
        assert!(install(vec!["z".repeat(32)], &prefs).is_err());
    }

    #[test]
    fn only_harmless_homepages_are_accepted() {
        assert!(allowed("homepage", &json!("https://a.test/")));
        assert!(!allowed("homepage", &json!("javascript:alert(1)")));
        assert!(!allowed("homepage", &json!("file:///C:/x.html")));
        assert!(!allowed("safebrowsing.enabled", &json!(false)));
    }
}
