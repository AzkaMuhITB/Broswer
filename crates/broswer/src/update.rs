//! Pembaruan otomatis.
//!
//! Versi baru diunduh dan diekstrak ke `.pembaruan/siap` di folder aplikasi
//! selagi Broswer berjalan, lalu ditukar saat Broswer dibuka berikutnya, sebelum
//! Chromium dimuat. Bila versi baru tidak berhasil mulai, versi lama dipulihkan
//! saat dibuka lagi. Hanya paket yang ditandatangani pemilik yang diterima.

use std::{
    fs::{self, File, TryLockError},
    io::{self, Write},
    path::{Path, PathBuf},
    process::Command,
    sync::{Arc, Mutex},
    thread,
    time::Duration,
};

use serde::{Deserialize, Serialize};

/// Kunci publik ECDSA P-256 (X lalu Y) dalam hex. Kosong berarti pembaruan mati.
const PUBLIC_KEY: &str = include_str!("../../../packaging/kunci-publik.txt");
const RELEASES: &str = "https://github.com/AzkaMuhITB/Broswer/releases";
const MANIFEST: &str = "pembaruan.txt";
const MAX_MANIFEST: usize = 64 * 1024;
const MAX_PACKAGE: u64 = 1024 * 1024 * 1024;
const FIRST_CHECK: Duration = Duration::from_secs(60);
const INTERVAL: Duration = Duration::from_secs(6 * 60 * 60);

const WORK: &str = ".pembaruan";
const READY: &str = "siap";
const OLD: &str = "lama";
const FAILED: &str = "gagal";
/// Ada selama versi baru belum terbukti bisa mulai: "0" belum dicoba, "1" sudah.
const TRIAL: &str = "coba";
const REJECTED: &str = "ditolak";

pub type Fetch = Box<dyn Fn(&str, &mut dyn FnMut(&[u8]) -> Result<(), String>) -> Result<(), String> + Send + Sync>;

/// Baris kedua `pembaruan.txt`; baris pertamanya tanda tangan baris ini.
#[derive(Deserialize)]
struct Manifest {
    versi: String,
    berkas: String,
    ukuran: u64,
    sha256: String,
}

#[derive(Clone, Serialize)]
pub struct Status {
    version: String,
    /// "menunggu", "memeriksa", "mengunduh", "terbaru", "siap", atau "gagal".
    state: &'static str,
    detail: String,
}

pub struct Updater {
    app: PathBuf,
    /// Pengganti alamat rilis, untuk pengujian. Tanda tangan tetap diperiksa.
    base: Option<String>,
    fetch: Fetch,
    status: Mutex<Status>,
    /// Dipegang selama berjalan, supaya berkas aplikasi tidak ditukar.
    _in_use: File,
}

/// Hasil `prepare`.
pub enum Start {
    Normal(File),
    /// Berkas aplikasi baru saja ditukar; proses ini masih memuat yang lama.
    Relaunch,
}

fn parse_version(text: &str) -> Option<Vec<u32>> {
    text.trim().split('.').map(|part| part.parse().ok()).collect()
}

/// Versi paket di `app`, dari manifest ekstensi pendampingnya.
fn package_version(app: &Path) -> Result<String, String> {
    #[derive(Deserialize)]
    struct Companion {
        version: String,
    }
    let path = app.join("companion").join("manifest.json");
    let text = fs::read(&path).map_err(|e| format!("{}: {e}", path.display()))?;
    let companion: Companion = serde_json::from_slice(&text).map_err(|e| format!("{}: {e}", path.display()))?;
    Ok(companion.version)
}

fn remove_dir(dir: &Path) -> io::Result<()> {
    match fs::remove_dir_all(dir) {
        Err(e) if e.kind() != io::ErrorKind::NotFound => Err(e),
        _ => Ok(()),
    }
}

/// Antivirus kadang memegang berkas baru sesaat.
fn rename(from: &Path, to: &Path) -> io::Result<()> {
    for _ in 0..10 {
        if fs::rename(from, to).is_ok() {
            return Ok(());
        }
        thread::sleep(Duration::from_millis(100));
    }
    fs::rename(from, to)
}

/// Memindahkan isi `new` ke `app`, dan yang digantikannya ke `old`. Semua atau
/// tidak sama sekali. Windows mengizinkan ini untuk program yang sedang dimuat.
fn swap(app: &Path, new: &Path, old: &Path) -> io::Result<()> {
    remove_dir(old)?;
    fs::create_dir_all(old)?;
    let mut moved = Vec::new();
    let result = (|| {
        for entry in fs::read_dir(new)?.collect::<io::Result<Vec<_>>>()? {
            let (new, name) = (entry.path(), entry.file_name());
            let (live, old) = (app.join(&name), old.join(&name));
            if live.exists() {
                rename(&live, &old)?;
                moved.push((old, live.clone()));
            }
            rename(&new, &live)?;
            moved.push((live, new));
        }
        Ok(())
    })();
    if result.is_err() {
        for (now, before) in moved.iter().rev() {
            rename(now, before)?;
        }
    }
    result
}

/// Windows menolak mengunci berkas yang dibuka hanya untuk menambah (`append`).
fn lock_file(path: &Path) -> io::Result<File> {
    File::options().create(true).write(true).truncate(false).open(path)
}

/// Menerapkan atau membatalkan pembaruan yang menunggu. Dipanggil sebelum
/// Chromium dimulai.
pub fn prepare(app: &Path) -> Result<Start, String> {
    let text = |e: io::Error| format!("pembaruan: {e}");
    let work = app.join(WORK);
    fs::create_dir_all(&work).map_err(text)?;
    let lock = lock_file(&work.join("dipakai")).map_err(text)?;
    match lock.try_lock() {
        Ok(()) => {
            let swapped = apply(app, &work);
            lock.unlock().map_err(text)?;
            if swapped.map_err(text)? {
                return Ok(Start::Relaunch);
            }
            lock.lock_shared().map_err(text)?;
        }
        Err(TryLockError::WouldBlock) => match lock.try_lock_shared() {
            Ok(()) => {}
            Err(TryLockError::WouldBlock) => {
                // Proses lain sedang menukar berkas; yang dimuat proses ini sudah usang.
                lock.lock_shared().map_err(text)?;
                return Ok(Start::Relaunch);
            }
            Err(TryLockError::Error(e)) => return Err(text(e)),
        },
        Err(TryLockError::Error(e)) => return Err(text(e)),
    }
    Ok(Start::Normal(lock))
}

fn apply(app: &Path, work: &Path) -> io::Result<bool> {
    let (trial, ready, old) = (work.join(TRIAL), work.join(READY), work.join(OLD));
    match fs::read_to_string(&trial).as_deref() {
        Ok("1") if old.is_dir() => {
            if let Ok(version) = package_version(app) {
                fs::write(work.join(REJECTED), version)?;
            }
            swap(app, &old, &work.join(FAILED))?;
            fs::remove_file(&trial)?;
            Ok(true)
        }
        Ok(_) => fs::write(&trial, "1").map(|()| false),
        Err(_) if ready.is_dir() => {
            swap(app, &ready, &old)?;
            fs::write(&trial, "0")?;
            remove_dir(&ready)?;
            Ok(true)
        }
        Err(_) => Ok(false),
    }
}

impl Updater {
    pub fn new(app: PathBuf, base: Option<String>, fetch: Fetch, in_use: File) -> Result<Arc<Self>, String> {
        let status = Status { version: package_version(&app)?, state: "menunggu", detail: String::new() };
        Ok(Arc::new(Self { app, base, fetch, status: Mutex::new(status), _in_use: in_use }))
    }

    /// Dipanggil setelah jendela pertama dibuat: versi ini terbukti bisa mulai.
    pub fn started(self: &Arc<Self>) {
        let _ = fs::remove_file(self.app.join(WORK).join(TRIAL)); // biasanya memang tidak ada
        if PUBLIC_KEY.trim().is_empty() {
            return self.set("gagal", "pembaruan otomatis belum diaktifkan di versi ini");
        }
        let updater = self.clone();
        thread::spawn(move || {
            thread::sleep(FIRST_CHECK);
            for dir in [OLD, FAILED] {
                let _ = remove_dir(&updater.app.join(WORK).join(dir)); // dicoba lagi lain kali
            }
            loop {
                updater.check();
                thread::sleep(INTERVAL);
            }
        });
    }

    pub fn status(&self) -> Status {
        self.status.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }

    fn set(&self, state: &'static str, detail: &str) {
        let mut status = self.status.lock().unwrap_or_else(|e| e.into_inner());
        (status.state, status.detail) = (state, detail.into());
    }

    pub fn check_now(self: &Arc<Self>) {
        let updater = self.clone();
        thread::spawn(move || updater.check());
    }

    fn check(&self) {
        let work = self.app.join(WORK);
        // Satu pemeriksaan pada satu waktu, juga antar proses dari folder yang sama.
        let Ok(turn) = lock_file(&work.join("giliran")) else {
            return self.set("gagal", "folder aplikasi tidak dapat ditulisi");
        };
        match turn.try_lock() {
            Ok(()) => {}
            Err(TryLockError::WouldBlock) => return,
            Err(TryLockError::Error(e)) => return self.set("gagal", &e.to_string()),
        }
        self.set("memeriksa", "");
        match self.download(&work) {
            Ok(Some(version)) => self.set("siap", &version),
            Ok(None) => self.set("terbaru", ""),
            Err(error) => self.set("gagal", &error),
        }
    }

    /// Versi yang siap dipasang, bila ada.
    fn download(&self, work: &Path) -> Result<Option<String>, String> {
        let text = |e: io::Error| e.to_string();
        let mut raw = Vec::new();
        let url = match &self.base {
            Some(base) => format!("{base}/{MANIFEST}"),
            None => format!("{RELEASES}/latest/download/{MANIFEST}"),
        };
        (self.fetch)(&url, &mut |data| {
            raw.extend_from_slice(data);
            if raw.len() > MAX_MANIFEST { Err("keterangan versi terlalu besar".into()) } else { Ok(()) }
        })?;
        let manifest = verify(&raw, PUBLIC_KEY)?;
        let offered = parse_version(&manifest.versi).ok_or("versi pembaruan tidak valid")?;
        let current = parse_version(&package_version(&self.app)?).ok_or("versi aplikasi tidak valid")?;
        let rejected = fs::read_to_string(work.join(REJECTED)).ok().and_then(|v| parse_version(&v));
        if offered <= current || rejected.is_some_and(|r| r == offered) {
            return Ok(None);
        }
        let ready = work.join(READY);
        if package_version(&ready).is_ok_and(|v| v == manifest.versi) {
            return Ok(Some(manifest.versi));
        }
        let plain = |c: char| c.is_ascii_alphanumeric() || ".-_".contains(c);
        if !manifest.berkas.chars().all(plain) || manifest.ukuran > MAX_PACKAGE {
            return Err("keterangan pembaruan tidak valid".into());
        }

        self.set("mengunduh", &manifest.versi);
        let (archive, partial) = (work.join("unduhan.zip"), work.join("ekstrak"));
        let url = match &self.base {
            Some(base) => format!("{base}/{}", manifest.berkas),
            None => format!("{RELEASES}/download/v{}/{}", manifest.versi, manifest.berkas),
        };
        let mut file = File::create(&archive).map_err(text)?;
        let (mut hash, mut size) = (crypto::Sha256::new()?, 0u64);
        (self.fetch)(&url, &mut |data| {
            size += data.len() as u64;
            if size > manifest.ukuran {
                return Err("ukuran pembaruan tidak cocok".into());
            }
            hash.update(data)?;
            file.write_all(data).map_err(text)
        })?;
        file.sync_all().map_err(text)?;
        drop(file);
        if size != manifest.ukuran || hash.finish()? != manifest.sha256 {
            let _ = fs::remove_file(&archive);
            return Err("isi pembaruan tidak cocok dengan tanda tangannya".into());
        }

        remove_dir(&partial).map_err(text)?;
        fs::create_dir(&partial).map_err(text)?;
        extract(&archive, &partial)?;
        fs::remove_file(&archive).map_err(text)?;
        let complete = ["broswer.exe", "broswer.dll", "libcef.dll"].iter().all(|f| partial.join(f).is_file());
        if !complete || package_version(&partial)? != manifest.versi {
            return Err("paket pembaruan tidak lengkap".into());
        }
        remove_dir(&ready).map_err(text)?;
        rename(&partial, &ready).map_err(text)?;
        Ok(Some(manifest.versi))
    }
}

/// `tar.exe` bawaan Windows 10 ke atas membuka zip.
fn extract(archive: &Path, into: &Path) -> Result<(), String> {
    let root = std::env::var_os("SystemRoot").ok_or("SystemRoot tidak tersedia")?;
    let mut tar = Command::new(Path::new(&root).join("System32").join("tar.exe"));
    tar.arg("-xf").arg(archive).arg("-C").arg(into);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        tar.creation_flags(CREATE_NO_WINDOW);
    }
    match tar.status() {
        Ok(status) if status.success() => Ok(()),
        Ok(status) => Err(format!("paket pembaruan tidak dapat dibuka ({status})")),
        Err(e) => Err(format!("tar.exe: {e}")),
    }
}

fn verify(raw: &[u8], key: &str) -> Result<Manifest, String> {
    let split = raw.iter().position(|b| *b == b'\n').ok_or("keterangan versi rusak")?;
    let (signature, signed) = (&raw[..split], &raw[split + 1..]);
    let signature = std::str::from_utf8(signature).ok().and_then(unhex).ok_or("tanda tangan rusak")?;
    let key = unhex(key).ok_or("kunci publik rusak")?;
    if !crypto::verify(&key, signed, &signature)? {
        return Err("tanda tangan pembaruan tidak sah".into());
    }
    serde_json::from_slice(signed).map_err(|e| format!("keterangan versi: {e}"))
}

fn unhex<const N: usize>(text: &str) -> Option<[u8; N]> {
    let text = text.trim();
    if text.len() != N * 2 || !text.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let mut out = [0; N];
    for (i, byte) in out.iter_mut().enumerate() {
        *byte = u8::from_str_radix(&text[i * 2..i * 2 + 2], 16).ok()?;
    }
    Some(out)
}

/// Kriptografi bawaan Windows (CNG).
#[cfg(windows)]
mod crypto {
    use std::ptr::{null, null_mut};

    use windows_sys::Win32::Security::Cryptography::*;

    fn check(status: i32) -> Result<(), String> {
        if status >= 0 { Ok(()) } else { Err(format!("kriptografi Windows: {status:#x}")) }
    }

    pub struct Sha256(BCRYPT_HASH_HANDLE);

    impl Sha256 {
        pub fn new() -> Result<Self, String> {
            let mut handle = null_mut();
            // SAFETY: `handle` diisi bila berhasil; objek hash dialokasikan Windows.
            check(unsafe { BCryptCreateHash(BCRYPT_SHA256_ALG_HANDLE, &mut handle, null_mut(), 0, null(), 0, 0) })?;
            Ok(Self(handle))
        }
        pub fn update(&mut self, data: &[u8]) -> Result<(), String> {
            let size = u32::try_from(data.len()).map_err(|_| "data terlalu besar")?;
            // SAFETY: `data` hidup dan hanya dibaca selama panggilan.
            check(unsafe { BCryptHashData(self.0, data.as_ptr(), size, 0) })
        }
        fn digest(self) -> Result<[u8; 32], String> {
            let mut out = [0; 32];
            // SAFETY: `out` tepat 32 byte, ukuran SHA-256.
            check(unsafe { BCryptFinishHash(self.0, out.as_mut_ptr(), 32, 0) })?;
            Ok(out)
        }
        /// Hex huruf kecil.
        pub fn finish(self) -> Result<String, String> {
            Ok(self.digest()?.iter().map(|b| format!("{b:02x}")).collect())
        }
    }

    impl Drop for Sha256 {
        fn drop(&mut self) {
            // SAFETY: handle milik kita dan dilepas sekali.
            unsafe { BCryptDestroyHash(self.0) };
        }
    }

    pub fn verify(key: &[u8; 64], message: &[u8], signature: &[u8; 64]) -> Result<bool, String> {
        let mut hash = Sha256::new()?;
        hash.update(message)?;
        let digest = hash.digest()?;
        // BCRYPT_ECCKEY_BLOB: magic, panjang koordinat, X, Y.
        let mut blob = Vec::with_capacity(72);
        blob.extend(BCRYPT_ECDSA_PUBLIC_P256_MAGIC.to_le_bytes());
        blob.extend(32u32.to_le_bytes());
        blob.extend(key);
        let mut handle = null_mut();
        // SAFETY: semua penunjuk menunjuk larik hidup dengan panjang yang disebut,
        // dan kunci dilepas sekali setelah dipakai.
        unsafe {
            check(BCryptImportKeyPair(
                BCRYPT_ECDSA_P256_ALG_HANDLE,
                null_mut(),
                BCRYPT_ECCPUBLIC_BLOB,
                &mut handle,
                blob.as_ptr(),
                blob.len() as u32,
                0,
            ))?;
            let status = BCryptVerifySignature(handle, null(), digest.as_ptr(), 32, signature.as_ptr(), 64, 0);
            BCryptDestroyKey(handle);
            Ok(status == 0)
        }
    }
}

/// Rilis hanya untuk Windows.
#[cfg(not(windows))]
mod crypto {
    const ONLY_WINDOWS: &str = "pembaruan baru tersedia di Windows";

    pub struct Sha256;

    impl Sha256 {
        pub fn new() -> Result<Self, String> {
            Err(ONLY_WINDOWS.into())
        }
        pub fn update(&mut self, _: &[u8]) -> Result<(), String> {
            Err(ONLY_WINDOWS.into())
        }
        pub fn finish(self) -> Result<String, String> {
            Err(ONLY_WINDOWS.into())
        }
    }

    pub fn verify(_: &[u8; 64], _: &[u8], _: &[u8; 64]) -> Result<bool, String> {
        Err(ONLY_WINDOWS.into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn package(dir: &Path, version: &str) {
        fs::create_dir_all(dir.join("companion")).unwrap();
        fs::write(dir.join("companion/manifest.json"), format!(r#"{{"version":"{version}"}}"#)).unwrap();
        fs::write(dir.join("broswer.exe"), version).unwrap();
    }

    fn app(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("broswer-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        package(&dir, "1.0.0.9");
        dir
    }

    fn relaunches(app: &Path) -> bool {
        matches!(prepare(app).unwrap(), Start::Relaunch)
    }

    #[test]
    fn staged_update_is_swapped_in_and_kept_once_it_starts() {
        let app = app("tukar");
        fs::write(app.join("milik-pengguna.txt"), "x").unwrap();
        assert!(!relaunches(&app));
        package(&app.join(WORK).join(READY), "1.0.0.10");
        assert!(relaunches(&app));
        assert_eq!(package_version(&app).unwrap(), "1.0.0.10");
        let Start::Normal(lock) = prepare(&app).unwrap() else { panic!("ditukar dua kali") };
        let updater = Updater::new(app.clone(), None, Box::new(|_, _| Err("tanpa jaringan".into())), lock).unwrap();
        updater.started();
        drop(updater);
        for _ in 0..3 {
            assert!(!relaunches(&app));
        }
        assert_eq!(package_version(&app).unwrap(), "1.0.0.10");
        assert!(app.join("milik-pengguna.txt").exists());
        fs::remove_dir_all(app).unwrap();
    }

    #[test]
    fn update_that_never_starts_is_rolled_back() {
        let app = app("pulih");
        package(&app.join(WORK).join(READY), "2.0.0.0");
        assert!(relaunches(&app));
        assert!(!relaunches(&app)); // dicoba, lalu mati sebelum started()
        assert!(relaunches(&app));
        assert_eq!(package_version(&app).unwrap(), "1.0.0.9");
        assert_eq!(fs::read_to_string(app.join(WORK).join(REJECTED)).unwrap(), "2.0.0.0");
        assert!(!relaunches(&app));
        fs::remove_dir_all(app).unwrap();
    }

    #[test]
    fn files_in_use_are_never_swapped() {
        let app = app("dipakai");
        let Start::Normal(running) = prepare(&app).unwrap() else { panic!() };
        package(&app.join(WORK).join(READY), "2.0.0.0");
        assert!(!relaunches(&app));
        assert_eq!(package_version(&app).unwrap(), "1.0.0.9");
        drop(running);
        assert!(relaunches(&app));
        fs::remove_dir_all(app).unwrap();
    }

    #[test]
    fn versions_compare_as_numbers() {
        let v = |t| parse_version(t).unwrap();
        assert!(v("0.5.0.10") > v("0.5.0.9") && v("0.5.0.9") > v("0.4.1"));
        assert_eq!(parse_version("1.x"), None);
    }

    /// Kunci dan tanda tangan contoh dibuat sekali dengan OpenSSL.
    #[cfg(windows)]
    #[test]
    fn only_the_owners_signature_is_accepted() {
        let raw = include_bytes!("../tests/pembaruan.txt");
        let key = include_str!("../tests/kunci-publik.txt");
        assert_eq!(verify(raw, key).unwrap().versi, "1.2.3.4");
        let mut changed = raw.to_vec();
        *changed.last_mut().unwrap() = b' ';
        assert!(verify(&changed, key).is_err());
        assert!(verify(raw, &key.replacen(&key[..2], "00", 1)).is_err());
        let mut hash = crypto::Sha256::new().unwrap();
        hash.update(b"a").unwrap();
        hash.update(b"bc").unwrap();
        assert_eq!(hash.finish().unwrap(), "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad");
    }
}
