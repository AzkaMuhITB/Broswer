//! Titik masuk Broswer.

mod import;
mod passwords;
pub mod services;
mod settings;
mod update;
mod vault;

use std::{
    path::{Path, PathBuf},
    sync::Arc,
    time::Duration,
};

use chromium_integration::{Config, Savers};
use services::{FIRST_PROFILE, Preferences};
use settings::Settings;
use update::{Start, Updater};

const PRODUCT_DIR: &str = "Broswer";
const START_URL: &str = "chrome://newtab/";

struct ChromiumPrefs;

impl Preferences for ChromiumPrefs {
    fn read(&self, profile: &str, names: &[&str]) -> Result<Vec<(String, serde_json::Value)>, String> {
        let raw = chromium_integration::read_profile_prefs(profile, names)?;
        Ok(raw.into_iter().filter_map(|(k, v)| Some((k, serde_json::from_str(&v).ok()?))).collect())
    }
    fn write(&self, profile: &str, name: &str, value: &serde_json::Value) -> Result<(), String> {
        chromium_integration::write_profile_pref(profile, name, &value.to_string())
    }
    fn run_in_page(&self, profile: &str, url: &str, script: &str, limit: Duration) -> Result<serde_json::Value, String> {
        let reply = chromium_integration::run_in_page(profile, url, script, limit)?;
        serde_json::from_str(&reply).map_err(|_| "jawaban halaman tidak dikenal".into())
    }
}

/// Memakai data dari masa aplikasi ini masih bernama Lincah.
fn adopt_old_profile(base: &Path) -> Result<(), String> {
    let (old, new) = (base.join("Lincah"), base.join(PRODUCT_DIR));
    if !old.is_dir() || new.exists() {
        return Ok(());
    }
    let rename = |from: &Path, to: &Path| {
        std::fs::rename(from, to).map_err(|e| format!("{} (tutup Lincah dulu): {e}", from.display()))
    };
    let data = old.join("User Data");
    for (from, to) in [("Lincah Sync", "Broswer Sync"), ("Lincah", "Broswer")] {
        if data.join(from).is_dir() && !data.join(to).exists() {
            rename(&data.join(from), &data.join(to))?;
        }
    }
    rename(&old, &new)
}

/// Folder profil yang terakhir dipakai, seperti Chrome. Tanpa ini profil
/// "Default" selalu ikut dimuat walau pengguna memakai profil lain.
fn last_profile(user_data_dir: &Path) -> String {
    let last = || {
        let state = std::fs::read(user_data_dir.join("Local State")).ok()?;
        let state: serde_json::Value = serde_json::from_slice(&state).ok()?;
        let name = state["profile"]["last_used"].as_str()?;
        let number = name.strip_prefix("Profile ")?;
        let known = state["profile"]["info_cache"].get(name).is_some();
        let valid = !number.is_empty() && number.bytes().all(|b| b.is_ascii_digit());
        (known && valid && user_data_dir.join(name).is_dir()).then(|| name.to_string())
    };
    last().unwrap_or_else(|| FIRST_PROFILE.into())
}

/// Switch: `--profile-dir=<folder>`, `--url=<alamat>`, `--no-memory-saver`,
/// `--max-saving`, serta `--memory-manager=<tab hidup>,<detik menganggur>` dan
/// `--update-url=<alamat>` untuk pengujian. `None` berarti versi baru baru saja
/// dipasang dan dijalankan sebagai proses lain.
pub fn config(switch: &dyn Fn(&str) -> Option<String>) -> Result<Option<Config>, String> {
    let exe = std::env::current_exe().map_err(|e| format!("lokasi program: {e}"))?;
    let app = exe.parent().filter(|dir| dir.join("companion").join("manifest.json").is_file());
    let mut problems = Vec::new();
    let mut in_use = None;
    match app.map(update::prepare).transpose() {
        Ok(Some(Start::Relaunch)) => {
            let args = std::env::args_os().skip(1);
            std::process::Command::new(&exe).args(args).spawn().map_err(|e| format!("{}: {e}", exe.display()))?;
            return Ok(None);
        }
        Ok(Some(Start::Normal(lock))) => in_use = Some(lock),
        Ok(None) => {}
        Err(error) => problems.push(error), // tetap bisa dipakai, hanya tidak bisa diperbarui
    }
    let user_data_dir = match switch("profile-dir") {
        Some(dir) if !dir.is_empty() => {
            std::path::absolute(dir).map_err(|e| format!("--profile-dir: {e}"))?
        }
        Some(_) => return Err("--profile-dir memerlukan nilai".into()),
        None => {
            let base = PathBuf::from(std::env::var_os("LOCALAPPDATA").ok_or("LOCALAPPDATA tidak tersedia")?);
            adopt_old_profile(&base)?;
            base.join(PRODUCT_DIR).join("User Data")
        }
    };
    std::fs::create_dir_all(&user_data_dir)
        .map_err(|e| format!("{}: {e}", user_data_dir.display()))?;
    let policy = switch("memory-manager").map(|v| services::parse_policy(&v)).transpose()?;
    let (mut settings, first_run) = Settings::open(user_data_dir.join("Broswer").join("settings.json"));
    if switch("max-saving").is_some() {
        settings.values.max_saving = true;
    }
    let fewer_processes = settings.values.max_saving;
    let savers = if switch("no-memory-saver").is_some() {
        Some(Savers { memory: false, on_battery: false })
    } else {
        first_run.then_some(Savers { memory: true, on_battery: true })
    };
    if first_run {
        problems.extend(settings.save().err());
    }
    let updater = app.zip(in_use).and_then(|(app, in_use)| {
        let fetch = Box::new(chromium_integration::download);
        Updater::new(app.into(), switch("update-url"), fetch, in_use).map_err(|e| problems.push(e)).ok()
    });
    let handler = services::handler(
        user_data_dir.join("Broswer Sync"),
        settings,
        policy,
        Arc::new(ChromiumPrefs),
        updater.clone(),
    );
    let config = Config {
        profile: last_profile(&user_data_dir),
        companion: app.map(|dir| (dir.join("companion"), handler)),
        started: updater.map(|updater| -> Arc<dyn Fn() + Send + Sync> { Arc::new(move || updater.started()) }),
        user_data_dir,
        start_url: START_URL.into(),
        savers,
        fewer_processes,
    };
    for problem in problems {
        config.log_error(&problem);
    }
    Ok(Some(config))
}

#[cfg(target_os = "windows")]
mod win {
    use chromium_integration::cef_entry::{Args, HINSTANCE, MainArgs};

    /// Dipanggil bootstrap.exe CEF untuk setiap proses.
    #[unsafe(no_mangle)]
    unsafe extern "C" fn RunWinMain(
        instance: HINSTANCE,
        _command_line: *const u8,
        _command_show: i32,
        sandbox_info: *mut u8,
    ) -> i32 {
        let args = Args::from(MainArgs { instance });
        // SAFETY: kedua nilai berasal langsung dari bootstrap CEF.
        unsafe { chromium_integration::run(&args, sandbox_info, super::config) }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn profile_dir_and_memory_saver_follow_switches() {
        let dir = std::env::temp_dir().join(format!("broswer-test-{}", std::process::id()));
        let value = dir.to_string_lossy().into_owned();
        let on = config(&|n| (n == "profile-dir").then(|| value.clone())).unwrap().unwrap();
        assert_eq!(on.user_data_dir, dir);
        assert_eq!(on.savers, Some(Savers { memory: true, on_battery: true }));
        assert!(dir.is_dir());
        // Setelah itu pilihan pengguna di pengaturan Chromium tidak ditimpa.
        let again = config(&|n| (n == "profile-dir").then(|| value.clone())).unwrap().unwrap();
        assert_eq!(again.savers, None);
        let off = config(&|n| match n {
            "profile-dir" => Some(value.clone()),
            "no-memory-saver" => Some(String::new()),
            _ => None,
        })
        .unwrap()
        .unwrap();
        assert_eq!(off.savers, Some(Savers { memory: false, on_battery: false }));
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn starts_in_the_last_used_profile() {
        let dir = std::env::temp_dir().join(format!("broswer-terakhir-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("Profile 3")).unwrap();
        assert_eq!(last_profile(&dir), "Default");
        for (used, expected) in [("Profile 3", "Profile 3"), ("Profile 4", "Default"), ("Guest Profile", "Default"), ("..", "Default")] {
            let state = format!(r#"{{"profile":{{"last_used":"{used}","info_cache":{{"Profile 3":{{}},"Profile 4":{{}}}}}}}}"#);
            std::fs::write(dir.join("Local State"), state).unwrap();
            assert_eq!(last_profile(&dir), expected);
        }
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn data_from_the_old_name_is_kept() {
        let base = std::env::temp_dir().join(format!("broswer-pindah-{}", std::process::id()));
        let state = base.join("Lincah").join("User Data").join("Lincah Sync");
        std::fs::create_dir_all(&state).unwrap();
        std::fs::write(state.join("state.json"), "x").unwrap();
        adopt_old_profile(&base).unwrap();
        adopt_old_profile(&base).unwrap();
        assert!(base.join("Broswer").join("User Data").join("Broswer Sync").join("state.json").is_file());
        assert!(!base.join("Lincah").exists());
        std::fs::remove_dir_all(base).unwrap();
    }

    #[test]
    fn empty_profile_dir_is_rejected() {
        assert!(config(&|n| (n == "profile-dir").then(String::new)).is_err());
    }
}
