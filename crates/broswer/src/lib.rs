//! Titik masuk Broswer.

mod import;
pub mod services;
mod settings;
mod vault;

use std::path::{Path, PathBuf};

use chromium_integration::{Config, Savers};
use services::Preferences;
use settings::Settings;

const PRODUCT_DIR: &str = "Broswer";
const START_URL: &str = "chrome://newtab/";

struct ChromiumPrefs;

impl Preferences for ChromiumPrefs {
    fn read(&self, names: &[&str]) -> Result<Vec<(String, serde_json::Value)>, String> {
        let raw = chromium_integration::read_profile_prefs(names)?;
        Ok(raw.into_iter().filter_map(|(k, v)| Some((k, serde_json::from_str(&v).ok()?))).collect())
    }
    fn write(&self, name: &str, value: &serde_json::Value) -> Result<(), String> {
        chromium_integration::write_profile_pref(name, &value.to_string())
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

/// Switch: `--profile-dir=<folder>`, `--url=<alamat>`, `--no-memory-saver`,
/// `--max-saving`, dan `--memory-manager=<tab hidup>,<detik menganggur>` untuk pengujian.
pub fn config(switch: &dyn Fn(&str) -> Option<String>) -> Result<Config, String> {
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
    let unsaved = if first_run { settings.save().err() } else { None };
    let companion = std::env::current_exe()
        .ok()
        .and_then(|exe| Some(exe.parent()?.join("companion")))
        .filter(|dir| dir.join("manifest.json").is_file());
    let handler = services::handler(user_data_dir.join("Broswer Sync"), settings, policy, Box::new(ChromiumPrefs));
    let config = Config {
        companion: companion.map(|dir| (dir, handler)),
        user_data_dir,
        start_url: START_URL.into(),
        savers,
        fewer_processes,
    };
    if let Some(error) = unsaved {
        config.log_error(&error);
    }
    Ok(config)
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
        let on = config(&|n| (n == "profile-dir").then(|| value.clone())).unwrap();
        assert_eq!(on.user_data_dir, dir);
        assert_eq!(on.savers, Some(Savers { memory: true, on_battery: true }));
        assert!(dir.is_dir());
        // Setelah itu pilihan pengguna di pengaturan Chromium tidak ditimpa.
        let again = config(&|n| (n == "profile-dir").then(|| value.clone())).unwrap();
        assert_eq!(again.savers, None);
        let off = config(&|n| match n {
            "profile-dir" => Some(value.clone()),
            "no-memory-saver" => Some(String::new()),
            _ => None,
        })
        .unwrap();
        assert_eq!(off.savers, Some(Savers { memory: false, on_battery: false }));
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
