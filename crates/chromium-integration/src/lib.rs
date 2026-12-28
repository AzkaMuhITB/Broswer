//! Jembatan ke Chromium lewat CEF.
//!
//! Jendela dibuat dengan *Chrome style*, sehingga tab strip, omnibox, toolbar
//! ekstensi, unduhan, riwayat, dan DevTools adalah UI Chromium asli. *Alloy
//! style* tidak dipakai karena tidak mendukung API ekstensi.

mod bridge;
mod browser;
mod download;
mod page;
mod prefs;
mod profiles;

use std::{io::Write, path::PathBuf, sync::Arc};

pub use bridge::Handler;
pub use download::download;
pub use page::run_in_page;
pub use prefs::{read_profile_prefs, write_profile_pref};
use cef::{args::Args, *};

/// Ikon di packaging/broswer.rc.
const ICON_ID: i32 = 32512;

/// Tipe yang dibutuhkan titik masuk Windows.
#[cfg(target_os = "windows")]
pub mod cef_entry {
    pub use cef::{MainArgs, args::Args, sys::HINSTANCE};
}

/// Konfigurasi yang ditentukan aplikasi, tanpa tipe CEF.
#[derive(Clone)]
pub struct Config {
    /// Folder data pengguna. Harus khusus aplikasi ini.
    pub user_data_dir: PathBuf,
    /// Folder profil di dalamnya yang dibuka saat mulai.
    pub profile: String,
    /// Halaman yang dibuka bila tidak ada `--url`.
    pub start_url: String,
    /// Pilihan hemat daya dan RAM bawaan Chromium. `None` berarti ikuti yang
    /// sudah tersimpan, yaitu pilihan pengguna di chrome://settings/performance.
    pub savers: Option<Savers>,
    /// Mengurangi proses Chromium, dengan harga perpindahan halaman sedikit
    /// lebih lambat. Sandbox dan isolasi antar situs tidak berubah.
    pub fewer_processes: bool,
    /// Folder ekstensi pendamping dan kode yang menjawabnya.
    pub companion: Option<(PathBuf, Handler)>,
    /// Dipanggil sekali setelah jendela pertama dibuat.
    pub started: Option<Arc<dyn Fn() + Send + Sync>>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Savers {
    /// Memory Saver: melepas tab yang lama tidak dipakai.
    pub memory: bool,
    /// Energy Saver setiap kali laptop tidak dicas, bukan hanya saat baterai
    /// hampir habis.
    pub on_battery: bool,
}

impl Config {
    /// Mencatat galat ke `app.log` di folder data. Aplikasi GUI Windows tidak
    /// punya stderr yang terlihat, dan log Chromium tidak bisa ditulisi dari sini.
    pub fn log_error(&self, message: &str) {
        eprintln!("{message}");
        let file = std::fs::File::options()
            .create(true)
            .append(true)
            .open(self.user_data_dir.join("app.log"));
        if let Ok(mut file) = file {
            let _ = writeln!(file, "{message}");
        }
    }
}

/// Menjalankan proses ini: proses anak Chromium atau proses browser.
///
/// `make_config` hanya dipanggil di proses browser; argumennya adalah
/// pembaca nilai switch baris perintah. `None` berarti selesai tanpa membuka browser.
///
/// # Safety
/// `sandbox_info` harus pointer yang diberikan bootstrap CEF, dan `args`
/// harus berasal dari titik masuk proses ini.
pub unsafe fn run(
    args: &Args,
    sandbox_info: *mut u8,
    make_config: impl FnOnce(&dyn Fn(&str) -> Option<String>) -> Result<Option<Config>, String>,
) -> i32 {
    // Wajib sebelum panggilan CEF lain: menetapkan versi API.
    let _ = api_hash(sys::CEF_API_VERSION_LAST, 0);

    let exit_code = execute_process(Some(args.as_main_args()), None::<&mut App>, sandbox_info);
    if exit_code >= 0 {
        return exit_code; // proses anak (renderer, GPU, utility) selesai
    }

    let Some(command_line) = args.as_cmd_line() else {
        show_failure("baris perintah tidak dapat dibaca");
        return 1;
    };
    let config = match make_config(&|name| switch_value(&command_line, name)) {
        Ok(Some(config)) => config,
        Ok(None) => return 0,
        Err(error) => {
            show_failure(&error);
            return 1;
        }
    };

    let root = config.user_data_dir.to_string_lossy().into_owned();
    let profile = config.user_data_dir.join(&config.profile);
    let log = config.user_data_dir.join("broswer.log");
    let settings = Settings {
        no_sandbox: i32::from(!cfg!(feature = "sandbox")),
        root_cache_path: root.as_str().into(),
        cache_path: profile.to_string_lossy().as_ref().into(),
        log_file: log.to_string_lossy().as_ref().into(),
        log_severity: LogSeverity::WARNING,
        persist_session_cookies: 1,
        chrome_app_icon_id: ICON_ID,
        ..Default::default()
    };

    let mut app = browser::new_app(config.clone());
    if initialize(
        Some(args.as_main_args()),
        Some(&settings),
        Some(&mut app),
        sandbox_info,
    ) != 1
    {
        // Termasuk kasus normal: instance lain sudah memakai profil ini dan
        // telah menerima permintaan membuka jendela baru.
        let code = get_exit_code();
        if !NORMAL_EXITS.contains(&code) {
            let error = format!("Chromium tidak dapat dimulai (kode {code})");
            config.log_error(&error);
            show_failure(&error);
        }
        return code;
    }

    run_message_loop();
    shutdown();
    0
}

/// Kode keluar Chromium (`cef_resultcode_t`) yang bukan kegagalan: keluar biasa,
/// diteruskan ke proses yang sudah berjalan, dan dimulai ulang oleh Chromium.
const NORMAL_EXITS: [i32; 5] = [0, 24, 38, 41, 42];

/// Aplikasi GUI tidak punya stderr yang terlihat. Tanpa ini, gagal mulai
/// tampak seperti tidak terjadi apa-apa.
fn show_failure(message: &str) {
    eprintln!("{message}");
    #[cfg(target_os = "windows")]
    {
        #[link(name = "user32")]
        unsafe extern "system" {
            fn MessageBoxW(window: *mut std::ffi::c_void, text: *const u16, title: *const u16, kind: u32) -> i32;
        }
        const ICON_ERROR: u32 = 0x10;
        let wide = |text: &str| text.encode_utf16().chain([0]).collect::<Vec<u16>>();
        let (text, title) = (wide(&format!("Broswer tidak bisa dibuka.\n\n{message}")), wide("Broswer"));
        // SAFETY: kedua teks diakhiri nol dan hidup selama panggilan ini.
        unsafe { MessageBoxW(std::ptr::null_mut(), text.as_ptr(), title.as_ptr(), ICON_ERROR) };
    }
}

/// `Some("")` untuk switch tanpa nilai, `None` bila tidak ada.
fn switch_value(command_line: &CommandLine, name: &str) -> Option<String> {
    let name = CefString::from(name);
    (command_line.has_switch(Some(&name)) == 1)
        .then(|| CefString::from(&command_line.switch_value(Some(&name))).to_string())
}
