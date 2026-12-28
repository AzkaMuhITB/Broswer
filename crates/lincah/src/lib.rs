//! Titik masuk Lincah.

pub mod services;
mod vault;

use std::path::PathBuf;

use chromium_integration::Config;

const PRODUCT_DIR: &str = "Lincah";
const START_URL: &str = "chrome://newtab/";

/// Switch: `--profile-dir=<folder>`, `--url=<alamat>`, `--no-memory-saver`, dan
/// `--memory-manager[=<tab hidup>,<detik menganggur>]` (masih percobaan).
pub fn config(switch: &dyn Fn(&str) -> Option<String>) -> Result<Config, String> {
    let user_data_dir = match switch("profile-dir") {
        Some(dir) if !dir.is_empty() => {
            std::path::absolute(dir).map_err(|e| format!("--profile-dir: {e}"))?
        }
        Some(_) => return Err("--profile-dir memerlukan nilai".into()),
        None => {
            PathBuf::from(std::env::var_os("LOCALAPPDATA").ok_or("LOCALAPPDATA tidak tersedia")?)
                .join(PRODUCT_DIR)
                .join("User Data")
        }
    };
    std::fs::create_dir_all(&user_data_dir)
        .map_err(|e| format!("{}: {e}", user_data_dir.display()))?;
    let policy = switch("memory-manager").map(|v| services::parse_policy(&v)).transpose()?;
    let companion = std::env::current_exe()
        .ok()
        .and_then(|exe| Some(exe.parent()?.join("companion")))
        .filter(|dir| dir.join("manifest.json").is_file())
        .map(|dir| (dir, services::handler(user_data_dir.join("Lincah Sync"), policy)));
    Ok(Config {
        companion,
        user_data_dir,
        start_url: START_URL.into(),
        memory_saver: switch("no-memory-saver").is_none(),
    })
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
        let dir = std::env::temp_dir().join(format!("lincah-test-{}", std::process::id()));
        let value = dir.to_string_lossy().into_owned();
        let on = config(&|n| (n == "profile-dir").then(|| value.clone())).unwrap();
        assert_eq!(on.user_data_dir, dir);
        assert!(on.memory_saver && dir.is_dir());
        let off = config(&|n| match n {
            "profile-dir" => Some(value.clone()),
            "no-memory-saver" => Some(String::new()),
            _ => None,
        })
        .unwrap();
        assert!(!off.memory_saver);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn empty_profile_dir_is_rejected() {
        assert!(config(&|n| (n == "profile-dir").then(String::new)).is_err());
    }
}
