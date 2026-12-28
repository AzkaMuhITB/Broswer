//! Sinkronisasi bookmark, pengaturan, daftar bacaan, tab, dan daftar ekstensi antar perangkat, tanpa server Broswer.
//!
//! Pengguna memilih folder yang sudah disinkronkan layanan lain (Google Drive,
//! OneDrive, Syncthing). Tiap perangkat hanya menulis berkasnya sendiri, jadi
//! tidak ada konflik tulis, dan isinya terenkripsi dengan kata sandi pengguna.

mod crypto;
mod items;
mod merge;

use std::{
    fs,
    io::{ErrorKind, Write},
    path::{Path, PathBuf},
};

pub use items::{Change, Values};
use items::{Items, Shared};
use crypto::{Keys, random};
use merge::{Records, State};
pub use merge::{Child, Node, Op};
use serde::{Deserialize, Serialize};

const EXTENSION: &str = "broswersync";
/// Kata sandi dipisah, supaya hanya dibuka saat pengguna memintanya.
const PASSWORDS: &str = "broswersandi";
/// Keadaan kata sandi di perangkat ini, dilindungi `Vault`.
const LOCAL_PASSWORDS: &str = "sandi.dat";
const MAX_FILE: u64 = 64 << 20;
const MIN_PASSPHRASE: usize = 10;
/// Penghapusan sebanyak ini dalam satu putaran didahului cadangan.
const BACKUP_THRESHOLD: usize = 10;

/// Pelindung kata sandi di disk perangkat ini (DPAPI di Windows).
pub trait Vault: Send {
    fn protect(&self, plain: &[u8]) -> Result<Vec<u8>, String>;
    fn unprotect(&self, sealed: &[u8]) -> Result<Vec<u8>, String>;
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq)]
pub struct Tab {
    pub title: String,
    pub url: String,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq)]
pub struct Extension {
    pub id: String,
    pub name: String,
}

/// Hanya ditampilkan di perangkat lain, tidak digabungkan.
#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq)]
pub struct Lists {
    #[serde(default)]
    pub tabs: Vec<Tab>,
    #[serde(default)]
    pub extensions: Vec<Extension>,
}

/// Keadaan browser saat ini.
#[derive(Deserialize)]
pub struct Snapshot {
    pub bookmarks: Vec<Node>,
    #[serde(flatten)]
    pub lists: Lists,
    /// Pengaturan dan daftar bacaan.
    #[serde(default)]
    pub values: Values,
}

/// Yang harus diubah di browser ini.
#[derive(Debug, Default, Serialize)]
pub struct Changes {
    pub ops: Vec<Op>,
    pub values: Vec<Change>,
}

#[derive(Clone, Debug, Serialize)]
pub struct RemoteDevice {
    pub name: String,
    pub updated: u64,
    #[serde(flatten)]
    pub lists: Lists,
}

#[derive(Debug, Default, Serialize)]
pub struct Status {
    pub enabled: bool,
    pub folder: Option<PathBuf>,
    pub device: Option<String>,
    pub last_sync: u64,
    pub devices: Vec<RemoteDevice>,
    /// Berkas perangkat lain yang tidak dapat dibaca pada putaran terakhir.
    pub problems: Vec<String>,
}

/// Isi berkas satu perangkat.
#[derive(Deserialize, Serialize)]
struct DeviceFile {
    device: String,
    name: String,
    updated: u64,
    #[serde(flatten)]
    lists: Lists,
    records: Records,
    #[serde(default)]
    items: Items,
}

#[derive(Deserialize, Serialize)]
struct Saved {
    device: String,
    name: String,
    folder: PathBuf,
    salt: [u8; 16],
    passphrase: Vec<u8>,
    state: State,
    #[serde(default)]
    shared: Shared,
}

struct Active {
    saved: Saved,
    keys: Keys,
    /// Yang terakhir ditulis, supaya layanan cloud tidak mengunggah tanpa perlu.
    written: Option<(Lists, Records, Items)>,
    status: Status,
}

pub struct Sync {
    dir: PathBuf,
    vault: Box<dyn Vault>,
    active: Option<Active>,
}

impl Sync {
    /// `dir` adalah folder khusus di dalam profil browser.
    pub fn open(dir: PathBuf, vault: Box<dyn Vault>) -> Result<Self, String> {
        let mut sync = Self { dir, vault, active: None };
        let text = match fs::read(sync.dir.join("state.json")) {
            Ok(text) => text,
            Err(e) if e.kind() == ErrorKind::NotFound => return Ok(sync),
            Err(e) => return Err(format!("keadaan sinkronisasi: {e}")),
        };
        let saved: Saved =
            serde_json::from_slice(&text).map_err(|e| format!("keadaan sinkronisasi rusak: {e}"))?;
        let passphrase = String::from_utf8(sync.vault.unprotect(&saved.passphrase)?)
            .map_err(|_| "kata sandi tersimpan rusak")?;
        sync.active = Some(Active::new(saved, passphrase));
        Ok(sync)
    }

    /// Menyalakan sinkronisasi. Gagal bila folder sudah berisi data yang tidak
    /// terbuka dengan kata sandi ini.
    pub fn enable(&mut self, folder: PathBuf, passphrase: String, name: String) -> Result<(), String> {
        if self.active.is_some() {
            return Err("sinkronisasi sudah aktif".into());
        }
        if passphrase.chars().count() < MIN_PASSPHRASE {
            return Err(format!("kata sandi minimal {MIN_PASSPHRASE} karakter"));
        }
        if !folder.is_absolute() || !folder.is_dir() {
            return Err(format!("folder tidak ditemukan: {}", folder.display()));
        }
        let mut keys = Keys::new(passphrase.clone());
        for path in sync_files(&folder, EXTENSION)? {
            read_device(&path, &mut keys).map_err(|e| format!("{}: {e}", path.display()))?;
        }
        let saved = Saved {
            device: random::<16>()?.iter().map(|b| format!("{b:02x}")).collect(),
            name: if name.trim().is_empty() { "Broswer".into() } else { name.trim().into() },
            folder,
            salt: random()?,
            passphrase: self.vault.protect(passphrase.as_bytes())?,
            state: State::default(),
            shared: Shared::default(),
        };
        let active = Active::new(saved, passphrase);
        fs::create_dir_all(&self.dir).map_err(|e| format!("{}: {e}", self.dir.display()))?;
        self.save(&active)?;
        self.active = Some(active);
        Ok(())
    }

    /// Mematikan di perangkat ini dan menghapus berkasnya dari folder. Bookmark
    /// di browser dan data perangkat lain tidak disentuh.
    pub fn disable(&mut self) -> Result<(), String> {
        let Some(active) = &self.active else { return Ok(()) };
        let passwords = [active.passwords_file(), self.dir.join(LOCAL_PASSWORDS)];
        for path in passwords.into_iter().chain([active.file(), self.dir.join("state.json")]) {
            match fs::remove_file(&path) {
                Err(e) if e.kind() != ErrorKind::NotFound => {
                    return Err(format!("{}: {e}", path.display()));
                }
                _ => {}
            }
        }
        self.active = None;
        Ok(())
    }

    pub fn status(&self) -> &Status {
        static OFF: Status = Status {
            enabled: false,
            folder: None,
            device: None,
            last_sync: 0,
            devices: Vec::new(),
            problems: Vec::new(),
        };
        self.active.as_ref().map_or(&OFF, |a| &a.status)
    }

    /// Satu putaran. Panggil lagi dengan snapshot baru selama hasilnya tidak kosong.
    pub fn round(&mut self, now: u64, snapshot: Snapshot) -> Result<Changes, String> {
        let Some(mut active) = self.active.take() else { return Ok(Changes::default()) };
        let result = self.round_active(&mut active, now, snapshot);
        self.active = Some(active);
        result
    }

    fn round_active(&self, a: &mut Active, now: u64, snapshot: Snapshot) -> Result<Changes, String> {
        if !snapshot.bookmarks.iter().any(|n| n.root.is_some()) {
            // Tanpa penjagaan ini, snapshot rusak akan menghapus semuanya.
            return Err("snapshot bookmark tidak lengkap".into());
        }
        if !self.dir.join("backup-awal.json").exists() {
            self.backup("backup-awal.json", &snapshot.bookmarks)?;
        }
        let (mut devices, mut problems) = (Vec::new(), Vec::new());
        for path in sync_files(&a.saved.folder, EXTENSION)? {
            match read_device(&path, &mut a.keys) {
                Ok(file) => {
                    a.saved.state.absorb(file.records);
                    a.saved.shared.absorb(file.items);
                    if file.device != a.saved.device {
                        devices.push(RemoteDevice { name: file.name, updated: file.updated, lists: file.lists });
                    }
                }
                Err(e) => problems.push(format!("{}: {e}", path.display())),
            }
        }
        let ops = a.saved.state.step(&snapshot.bookmarks, &a.saved.device, now);
        let values = a.saved.shared.step(&snapshot.values, &a.saved.device, now);
        if ops.iter().filter(|op| matches!(op, Op::Remove { .. })).count() >= BACKUP_THRESHOLD {
            self.backup("backup-sebelum-hapus.json", &snapshot.bookmarks)?;
        }

        // Keadaan lokal disimpan dulu: bila penulisan ke folder gagal, putaran
        // berikutnya mengirim ulang.
        self.save(a)?;
        let content = (snapshot.lists, a.saved.state.records.clone(), a.saved.shared.items.clone());
        if a.written.as_ref() != Some(&content) || !a.file().exists() {
            let file = DeviceFile {
                device: a.saved.device.clone(),
                name: a.saved.name.clone(),
                updated: now,
                lists: content.0.clone(),
                records: content.1.clone(),
                items: content.2.clone(),
            };
            let plain = serde_json::to_vec(&file).map_err(|e| e.to_string())?;
            write_atomic(&a.file(), &a.keys.seal(a.saved.salt, &plain)?)?;
            a.written = Some(content);
        }
        a.status.last_sync = now;
        a.status.devices = devices;
        a.status.problems = problems;
        Ok(Changes { ops, values })
    }

    /// Satu putaran kata sandi: yang ada di browser ini, lalu yang harus diubah
    /// di sini. Tidak pernah ditulis tanpa enkripsi.
    pub fn passwords(&mut self, now: u64, current: &Values) -> Result<Vec<Change>, String> {
        let Some(a) = &mut self.active else { return Err("nyalakan sinkronisasi dulu".into()) };
        let local = self.dir.join(LOCAL_PASSWORDS);
        let mut shared: Shared = match fs::read(&local) {
            Ok(sealed) => serde_json::from_slice(&self.vault.unprotect(&sealed)?)
                .map_err(|_| "keadaan kata sandi rusak")?,
            Err(e) if e.kind() == ErrorKind::NotFound => Shared::default(),
            Err(e) => return Err(format!("{}: {e}", local.display())),
        };
        if current.is_empty() && shared.had_values() {
            // Tanpa penjagaan ini, penyimpanan yang rusak menghapus kata sandi di semua laptop.
            return Err("semua kata sandi di browser ini hilang, jadi tidak disinkronkan supaya yang di laptop lain aman".into());
        }
        for path in sync_files(&a.saved.folder, PASSWORDS)? {
            // Berkas yang tidak terbaca menghentikan putaran: melanjutkan bisa mengembalikan sandi lama.
            let plain = read_sealed(&path, &mut a.keys).map_err(|e| format!("{}: {e}", path.display()))?;
            shared.absorb(serde_json::from_slice(&plain).map_err(|_| format!("{}: isi tidak dikenal", path.display()))?);
        }
        let changes = shared.step(current, &a.saved.device, now);
        let state = serde_json::to_vec(&shared).map_err(|e| e.to_string())?;
        write_atomic(&local, &self.vault.protect(&state)?)?;
        let items = serde_json::to_vec(&shared.items).map_err(|e| e.to_string())?;
        write_atomic(&a.passwords_file(), &a.keys.seal(a.saved.salt, &items)?)?;
        Ok(changes)
    }

    fn backup(&self, name: &str, bookmarks: &[Node]) -> Result<(), String> {
        let json = serde_json::to_vec_pretty(bookmarks).map_err(|e| e.to_string())?;
        write_atomic(&self.dir.join(name), &json)
    }

    fn save(&self, active: &Active) -> Result<(), String> {
        let json = serde_json::to_vec(&active.saved).map_err(|e| e.to_string())?;
        write_atomic(&self.dir.join("state.json"), &json)
    }
}

impl Active {
    fn new(saved: Saved, passphrase: String) -> Self {
        let status = Status {
            enabled: true,
            folder: Some(saved.folder.clone()),
            device: Some(saved.name.clone()),
            ..Status::default()
        };
        Self { saved, keys: Keys::new(passphrase), written: None, status }
    }

    fn file(&self) -> PathBuf {
        self.saved.folder.join(format!("{}.{EXTENSION}", self.saved.device))
    }

    fn passwords_file(&self) -> PathBuf {
        self.saved.folder.join(format!("{}.{PASSWORDS}", self.saved.device))
    }
}

fn sync_files(folder: &Path, extension: &str) -> Result<Vec<PathBuf>, String> {
    let entries = fs::read_dir(folder).map_err(|e| format!("{}: {e}", folder.display()))?;
    let mut files: Vec<PathBuf> = entries
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|e| e == extension) && p.is_file())
        .collect();
    files.sort();
    Ok(files)
}

fn read_device(path: &Path, keys: &mut Keys) -> Result<DeviceFile, String> {
    serde_json::from_slice(&read_sealed(path, keys)?).map_err(|e| format!("isi tidak dikenal: {e}"))
}

fn read_sealed(path: &Path, keys: &mut Keys) -> Result<Vec<u8>, String> {
    if fs::metadata(path).map_err(|e| e.to_string())?.len() > MAX_FILE {
        return Err("berkas terlalu besar".into());
    }
    keys.open(&fs::read(path).map_err(|e| e.to_string())?)
}

/// Tulis ke berkas sementara lalu ganti nama, supaya tidak ada berkas setengah jadi.
fn write_atomic(path: &Path, data: &[u8]) -> Result<(), String> {
    let temp = path.with_extension("tmp");
    let write = || {
        let mut file = fs::File::create(&temp)?;
        file.write_all(data)?;
        file.sync_all()?;
        fs::rename(&temp, path)
    };
    write().map_err(|e| format!("{}: {e}", path.display()))
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Plain;
    impl Vault for Plain {
        fn protect(&self, p: &[u8]) -> Result<Vec<u8>, String> {
            Ok(p.into())
        }
        fn unprotect(&self, p: &[u8]) -> Result<Vec<u8>, String> {
            Ok(p.into())
        }
    }

    #[test]
    fn passwords_travel_encrypted_and_are_never_wiped_by_an_empty_browser() {
        struct Flip;
        impl Vault for Flip {
            fn protect(&self, p: &[u8]) -> Result<Vec<u8>, String> {
                Ok(p.iter().map(|b| !b).collect())
            }
            fn unprotect(&self, p: &[u8]) -> Result<Vec<u8>, String> {
                self.protect(p)
            }
        }
        let base = std::env::temp_dir().join(format!("broswer-sandi-{}", std::process::id()));
        let _ = fs::remove_dir_all(&base);
        let cloud = base.join("cloud");
        fs::create_dir_all(&cloud).unwrap();
        let open = |n: &str| Sync::open(base.join(n), Box::new(Flip)).unwrap();
        let (mut a, mut b) = (open("a"), open("b"));
        let one = Values::from([("https://satu.test/\nsaya".into(), "rahasia".into())]);
        assert!(a.passwords(1, &one).is_err(), "sinkronisasi belum menyala");
        for (sync, name) in [(&mut a, "A"), (&mut b, "B")] {
            sync.enable(cloud.clone(), "kata sandi panjang".into(), name.into()).unwrap();
        }
        assert!(a.passwords(1, &one).unwrap().is_empty());
        for dir in [&cloud, &base.join("a")] {
            for file in fs::read_dir(dir).unwrap() {
                let raw = fs::read(file.unwrap().path()).unwrap();
                assert!(!raw.windows(7).any(|w| w == b"rahasia"), "kata sandi bocor");
            }
        }
        let changes = b.passwords(2, &Values::new()).unwrap();
        assert_eq!((changes.len(), &changes[0].value), (1, &Some("rahasia".into())));
        assert!(b.passwords(3, &one).unwrap().is_empty());

        // Browser yang tiba-tiba kosong tidak menghapus apa pun.
        assert!(open("b").passwords(4, &Values::new()).is_err());
        assert!(a.passwords(5, &one).unwrap().is_empty());

        // Penghapusan satu kata sandi ikut ke perangkat lain.
        let two = Values::from([("https://dua.test/\n".into(), "lain".into())]);
        let mut both = one.clone();
        both.extend(two.clone());
        a.passwords(6, &both).unwrap();
        assert_eq!(b.passwords(7, &one).unwrap().len(), 1);
        b.passwords(8, &both).unwrap();
        a.passwords(9, &two).unwrap();
        let changes = b.passwords(10, &both).unwrap();
        assert_eq!((changes.len(), &changes[0].value), (1, &None));

        // Mematikan sinkronisasi menghapus salinannya.
        a.disable().unwrap();
        assert_eq!(sync_files(&cloud, PASSWORDS).unwrap().len(), 1);
        assert!(!base.join("a").join(LOCAL_PASSWORDS).exists());
        fs::remove_dir_all(base).unwrap();
    }

    fn snapshot(titles: &[&str]) -> Snapshot {
        let mut bookmarks = vec![Node {
            id: "1".into(),
            parent: Some("0".into()),
            title: "Bar".into(),
            url: None,
            root: Some("bar".into()),
        }];
        bookmarks.extend(titles.iter().enumerate().map(|(i, t)| Node {
            id: (i + 10).to_string(),
            parent: Some("1".into()),
            title: (*t).into(),
            url: Some(format!("https://{t}/")),
            root: None,
        }));
        let tabs = vec![Tab { title: "tab".into(), url: "https://tab/".into() }];
        let values = Values::from([("pref:x".into(), titles.len().into())]);
        Snapshot { bookmarks, lists: Lists { tabs, extensions: vec![] }, values }
    }

    #[test]
    fn two_profiles_share_a_folder_and_survive_restart() {
        let base = std::env::temp_dir().join(format!("broswer-sync-{}", std::process::id()));
        let _ = fs::remove_dir_all(&base);
        let cloud = base.join("cloud");
        fs::create_dir_all(&cloud).unwrap();
        let open = |n: &str| Sync::open(base.join(n), Box::new(Plain)).unwrap();

        let mut a = open("a");
        assert!(a.enable(cloud.clone(), "pendek".into(), "A".into()).is_err());
        a.enable(cloud.clone(), "kata sandi panjang".into(), "A".into()).unwrap();
        assert!(a.round(1, snapshot(&["satu"])).unwrap().ops.is_empty());
        for file in fs::read_dir(&cloud).unwrap() {
            let raw = fs::read(file.unwrap().path()).unwrap();
            assert!(!raw.windows(4).any(|w| w == b"satu"), "bookmark bocor");
        }

        let mut b = open("b");
        let wrong = b.enable(cloud.clone(), "kata sandi keliru".into(), "B".into());
        assert!(wrong.unwrap_err().contains("kata sandi salah") && !b.status().enabled);
        b.enable(cloud.clone(), "kata sandi panjang".into(), "B".into()).unwrap();
        let Changes { ops, values } = b.round(2, snapshot(&[])).unwrap();
        assert_eq!(values, [Change { key: "pref:x".into(), value: Some(1.into()) }]);
        assert!(matches!(&ops[..], [Op::Arrange { children, .. }] if children.len() == 1));
        assert_eq!(b.status().devices[0].lists.tabs[0].url, "https://tab/");

        // Snapshot kosong tanpa folder bawaan tidak boleh dianggap penghapusan.
        let mut a = open("a");
        assert!(a.status().enabled);
        assert!(a.round(3, Snapshot { bookmarks: vec![], lists: Lists::default(), values: Values::new() }).is_err());
        assert!(a.round(4, snapshot(&["satu"])).unwrap().ops.is_empty());

        // Berkas asing yang rusak dilaporkan, tidak menghentikan sinkronisasi.
        fs::write(cloud.join("x.broswersync"), b"rusak").unwrap();
        a.round(5, snapshot(&["satu"])).unwrap();
        assert_eq!(a.status().problems.len(), 1);
        a.disable().unwrap();
        assert!(!open("a").status().enabled);
        fs::remove_dir_all(base).unwrap();
    }
}
