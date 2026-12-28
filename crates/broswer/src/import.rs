//! Membaca bookmark dan daftar ekstensi dari profil Chrome, atau browser lain
//! berbasis Chromium, di komputer ini. Hanya membaca; tidak ada yang diubah. Kata sandi tidak disentuh.

use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
};

use browser_sync::Extension;
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use serde_json::Value;

#[derive(Debug, PartialEq, Serialize)]
pub struct Profile {
    pub browser: String,
    /// Folder `User Data` milik browsernya.
    pub folder: PathBuf,
    /// Nama folder profil, misalnya `Default`.
    pub id: String,
    pub name: String,
    pub bookmarks: usize,
}

#[derive(Debug, Default, Serialize)]
pub struct Data {
    /// Kunci: `bar`, `other`, `mobile`.
    pub bookmarks: BTreeMap<&'static str, Vec<Bookmark>>,
    pub extensions: Vec<Extension>,
}

#[derive(Debug, Deserialize, Serialize)]
pub struct Bookmark {
    #[serde(default, rename(deserialize = "name"))]
    title: String,
    /// Kosong berarti folder.
    url: Option<String>,
    #[serde(default)]
    children: Vec<Bookmark>,
}

impl Bookmark {
    fn count(&self) -> usize {
        usize::from(self.url.is_some()) + self.children.iter().map(Self::count).sum::<usize>()
    }
}

/// Folder `User Data` bawaan, relatif terhadap `%LOCALAPPDATA%`.
const BROWSERS: [(&str, &str); 7] = [
    ("Chrome", "Google/Chrome"),
    ("Chrome Beta", "Google/Chrome Beta"),
    ("Chrome Dev", "Google/Chrome Dev"),
    ("Chrome Canary", "Google/Chrome SxS"),
    ("Edge", "Microsoft/Edge"),
    ("Brave", "BraveSoftware/Brave-Browser"),
    ("Vivaldi", "Vivaldi"),
];

/// Profil di lokasi bawaan semua browser yang dikenal.
pub fn find() -> Vec<Profile> {
    let Some(local) = std::env::var_os("LOCALAPPDATA").map(PathBuf::from) else { return Vec::new() };
    let folder = |path: &str| path.split('/').fold(local.clone(), |dir, part| dir.join(part)).join("User Data");
    BROWSERS.iter().flat_map(|(name, path)| profiles(name, &folder(path))).collect()
}

/// Profil dari lokasi yang ditempel pengguna: "Profile Path" di `chrome://version`,
/// atau folder `User Data`-nya.
pub fn find_in(path: &str) -> Result<Vec<Profile>, String> {
    let path = Path::new(path.trim().trim_matches('"'));
    let (folder, id) = if path.join("Preferences").is_file() {
        (path.parent().unwrap_or(path), path.file_name().and_then(|n| n.to_str()))
    } else {
        (path, None)
    };
    let mut found = profiles("Pilihan sendiri", folder);
    found.retain(|p| id.is_none_or(|id| p.id == id));
    if found.is_empty() {
        let reason = match fs::read_dir(folder) {
            Err(e) => format!("folder tidak bisa dibaca: {e}"),
            Ok(_) => match fs::metadata(path.join("Preferences")) {
                Err(e) => format!("berkas Preferences tidak bisa dibaca: {e}"),
                Ok(_) => "isinya bukan profil browser".into(),
            },
        };
        return Err(format!("tidak ada profil browser di {}: {reason}", path.display()));
    }
    Ok(found)
}

fn profiles(browser: &str, chrome: &Path) -> Vec<Profile> {
    let state: Value = read(&chrome.join("Local State")).unwrap_or_default();
    let entries = fs::read_dir(chrome).into_iter().flatten().flatten();
    let mut found: Vec<_> = entries
        .filter_map(|entry| entry.file_name().into_string().ok())
        .filter(|id| id == "Default" || id.starts_with("Profile "))
        .filter(|id| chrome.join(id).join("Preferences").is_file())
        .map(|id| {
            let name = state["profile"]["info_cache"][&id]["name"].as_str().unwrap_or(&id).into();
            let all = bookmarks(&chrome.join(&id)).unwrap_or_default();
            let bookmarks = all.values().flatten().map(Bookmark::count).sum();
            Profile { browser: browser.into(), folder: chrome.into(), name, bookmarks, id }
        })
        .collect();
    found.sort_by(|a, b| a.id.cmp(&b.id));
    found
}

pub fn load(chrome: &Path, id: &str) -> Result<Data, String> {
    // Hanya profil yang memang ada di daftar, jadi `id` tidak bisa menunjuk ke tempat lain.
    if !profiles("", chrome).iter().any(|p| p.id == id) {
        return Err(format!("profil tidak ditemukan: {id}"));
    }
    let profile = chrome.join(id);
    Ok(Data { bookmarks: bookmarks(&profile)?, extensions: extensions(&profile.join("Extensions")) })
}

fn bookmarks(profile: &Path) -> Result<BTreeMap<&'static str, Vec<Bookmark>>, String> {
    #[derive(Deserialize)]
    struct File {
        roots: BTreeMap<String, Value>,
    }
    let mut out = BTreeMap::<_, Vec<_>>::new();
    // Chrome yang masuk akun bisa menyimpan bookmark akun di berkas terpisah.
    for name in ["Bookmarks", "AccountBookmarks"] {
        let path = profile.join(name);
        if !path.is_file() {
            continue;
        }
        let mut file: File = read(&path)?;
        for (key, root) in [("bookmark_bar", "bar"), ("other", "other"), ("synced", "mobile")] {
            let Some(value) = file.roots.remove(key) else { continue };
            let folder: Bookmark =
                serde_json::from_value(value).map_err(|e| format!("{}: {e}", path.display()))?;
            out.entry(root).or_default().extend(folder.children);
        }
    }
    Ok(out)
}

/// Bentuk ID ekstensi Chromium.
pub fn is_extension_id(id: &str) -> bool {
    id.len() == 32 && id.bytes().all(|b| (b'a'..=b'p').contains(&b))
}

/// Ekstensi dari Web Store. Yang lain tidak bisa dipasang ulang lewat tautan.
fn extensions(dir: &Path) -> Vec<Extension> {
    let entries = fs::read_dir(dir).into_iter().flatten().flatten();
    let mut found: Vec<_> = entries
        .filter_map(|entry| {
            let id = entry.file_name().into_string().ok()?;
            if !is_extension_id(&id) {
                return None;
            }
            let versions = fs::read_dir(entry.path()).ok()?.flatten().map(|v| v.path());
            let version = versions.filter(|v| v.join("manifest.json").is_file()).max()?;
            let manifest: Value = read(&version.join("manifest.json")).ok()?;
            let store = manifest["update_url"].as_str()?.contains("clients2.google.com");
            // Aplikasi Chrome lama dan tema bukan ekstensi.
            let extension = manifest.get("app").is_none() && manifest.get("theme").is_none();
            (store && extension).then(|| Extension { name: display_name(&manifest, &version).unwrap_or(id.clone()), id })
        })
        .collect();
    found.sort_by_key(|e| e.name.to_lowercase());
    found
}

/// Nama di manifest bisa berupa `__MSG_kunci__` yang isinya ada di `_locales`.
fn display_name(manifest: &Value, dir: &Path) -> Option<String> {
    let name = manifest["name"].as_str()?;
    let Some(key) = name.strip_prefix("__MSG_").and_then(|n| n.strip_suffix("__")) else {
        return Some(name.into());
    };
    let locale = manifest["default_locale"].as_str().filter(|l| !l.contains(['/', '\\', '.']))?;
    let messages: BTreeMap<String, Value> =
        read(&dir.join("_locales").join(locale).join("messages.json")).ok()?;
    let (_, message) = messages.iter().find(|(k, _)| k.eq_ignore_ascii_case(key))?;
    message["message"].as_str().map(Into::into)
}

fn read<T: DeserializeOwned>(path: &Path) -> Result<T, String> {
    let data = fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let data = data.strip_prefix(b"\xef\xbb\xbf").unwrap_or(&data);
    serde_json::from_slice(data).map_err(|e| format!("{}: {e}", path.display()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_only_listed_profiles_and_store_extensions() {
        let chrome = std::env::temp_dir().join(format!("broswer-impor-{}", std::process::id()));
        let put = |path: &str, text: &str| {
            let path = chrome.join(path);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, text).unwrap();
        };
        put("Local State", r#"{"profile":{"info_cache":{"Default":{"name":"Kerja","user_name":"x@y"}}}}"#);
        put("Default/Preferences", "{}");
        put("Default/Bookmarks", r#"{"roots":{"bookmark_bar":{"name":"Bar","type":"folder","children":[
            {"type":"folder","name":"F","children":[{"type":"url","name":"a","url":"https://a.test/"}]}]},
            "sync_transaction_version":"1"}}"#);
        put("Default/AccountBookmarks", r#"{"roots":{"other":{"name":"O","children":[{"name":"b","url":"https://b.test/"}]}}}"#);
        put("System Profile/Preferences", "{}");
        let (one, two, three) = ("a".repeat(32), "b".repeat(32), "c".repeat(32));
        let store = "https://clients2.google.com/service/update2/crx";
        put(&format!("Default/Extensions/{one}/1.0_0/manifest.json"),
            &format!(r#"{{"name":"__MSG_Nama__","default_locale":"en","update_url":"{store}"}}"#));
        put(&format!("Default/Extensions/{one}/1.0_0/_locales/en/messages.json"), r#"{"nama":{"message":"Bagus"}}"#);
        put(&format!("Default/Extensions/{two}/1_0/manifest.json"), r#"{"name":"Lokal"}"#);
        put(&format!("Default/Extensions/{three}/1_0/manifest.json"),
            &format!(r#"{{"name":"Tema","theme":{{}},"update_url":"{store}"}}"#));

        let expected = Profile {
            browser: "Pilihan sendiri".into(),
            folder: chrome.clone(),
            id: "Default".into(),
            name: "Kerja".into(),
            bookmarks: 2,
        };
        let pasted = format!(" \"{}\" ", chrome.join("Default").display());
        assert_eq!(find_in(&pasted).unwrap(), [expected]);
        assert_eq!(find_in(chrome.to_str().unwrap()).unwrap().len(), 1);
        let data = load(&chrome, "Default").unwrap();
        assert_eq!(data.bookmarks["bar"][0].children[0].title, "a");
        assert_eq!(data.bookmarks["other"][0].url.as_deref(), Some("https://b.test/"));
        assert_eq!(data.extensions, [Extension { id: one, name: "Bagus".into() }]);
        assert!(load(&chrome, "../Default").is_err() && load(&chrome, "System Profile").is_err());
        assert!(find_in(chrome.join("tidak ada").to_str().unwrap()).is_err() && find_in("").is_err());
        fs::remove_dir_all(chrome).unwrap();
    }
}
