//! Preferensi Chromium yang diatur aplikasi.

use std::{sync::mpsc, time::Duration};

use cef::*;

use crate::{Savers, profiles};

// components/performance_manager/public/user_tuning/prefs.h
const MEMORY_SAVER_STATE: &str = "performance_tuning.high_efficiency_mode.state";
const BATTERY_SAVER_STATE: &str = "performance_tuning.battery_saver_mode.state";

pub fn set_savers(savers: Savers) -> Result<(), String> {
    set_int(MEMORY_SAVER_STATE, if savers.memory { 2 } else { 0 })?;
    // 1: hanya saat baterai hampir habis (bawaan Chromium). 2: selama tidak dicas.
    set_int(BATTERY_SAVER_STATE, if savers.on_battery { 2 } else { 1 })
}

fn set_int(key: &str, wanted: i32) -> Result<(), String> {
    let manager =
        preference_manager_get_global().ok_or("pengelola preferensi global tidak tersedia")?;
    let name = CefString::from(key);
    if manager.has_preference(Some(&name)) != 1 {
        return Err(format!("{key} tidak terdaftar"));
    }
    if manager.can_set_preference(Some(&name)) != 1 {
        return Err(format!("{key} tidak dapat diubah"));
    }
    let mut value = value_create().ok_or("value_create gagal")?;
    value.set_int(wanted);
    // Bukan `CefString::default()`: itu menjadi pointer NULL dan CEF menolak
    // panggilan tanpa pesan.
    let mut error = CefString::from("");
    if manager.set_preference(Some(&name), Some(&mut value), Some(&mut error)) != 1 {
        return Err(format!("{key} ditolak: {error}"));
    }
    // Baca balik: nilai yang tidak menempel harus terlihat sebagai galat.
    match manager.preference(Some(&name)).map(|v| v.int()) {
        Some(actual) if actual == wanted => Ok(()),
        actual => Err(format!("{key} terbaca {actual:?}, seharusnya {wanted}")),
    }
}

/// Nilai preferensi profil sebagai JSON. Yang tidak dikenal versi Chromium ini
/// dilewati. Tidak boleh dipanggil dari thread UI.
pub fn read_profile_prefs(profile: &str, names: &[&str]) -> Result<Vec<(String, String)>, String> {
    let profile = profile.to_string();
    let names: Vec<String> = names.iter().map(|n| (*n).into()).collect();
    on_ui_thread(move || {
        let context = profiles::context(&profile).ok_or("profil tidak tersedia")?;
        let read = |name: String| {
            let mut value = context.preference(Some(&name.as_str().into()))?;
            let json = write_json(Some(&mut value), JsonWriterOptions::DEFAULT);
            Some((name, CefString::from(&json).to_string()))
        };
        Ok(names.into_iter().filter_map(read).collect())
    })
}

/// Tidak boleh dipanggil dari thread UI.
pub fn write_profile_pref(profile: &str, name: &str, json: &str) -> Result<(), String> {
    let (profile, key, json) = (profile.to_string(), name.to_string(), json.to_string());
    on_ui_thread(move || {
        let context = profiles::context(&profile).ok_or("profil tidak tersedia")?;
        let name = CefString::from(key.as_str());
        if context.can_set_preference(Some(&name)) != 1 {
            return Err(format!("{key} tidak dapat diubah"));
        }
        let mut value = parse_json(Some(&json.as_str().into()), JsonParserOptions::RFC)
            .ok_or_else(|| format!("{key}: nilai bukan JSON"))?;
        let mut error = CefString::from("");
        match context.set_preference(Some(&name), Some(&mut value), Some(&mut error)) {
            1 => Ok(()),
            _ => Err(format!("{key} ditolak: {error}")),
        }
    })
}

type Job = Box<dyn FnOnce() + Send>;

wrap_task! {
    struct UiTask {
        job: std::sync::Arc<std::sync::Mutex<Option<Job>>>,
    }

    impl Task {
        fn execute(&self) {
            if let Some(job) = self.job.lock().unwrap().take() {
                job();
            }
        }
    }
}

pub(crate) fn on_ui_thread<T: Send + 'static>(
    work: impl FnOnce() -> Result<T, String> + Send + 'static,
) -> Result<T, String> {
    let (send, receive) = mpsc::channel();
    let job: Job = Box::new(move || {
        let _ = send.send(work()); // penerima bisa sudah menyerah menunggu
    });
    let mut task = UiTask::new(std::sync::Arc::new(std::sync::Mutex::new(Some(job))));
    if post_task(ThreadId::UI, Some(&mut task)) != 1 {
        return Err("browser sedang ditutup".into());
    }
    receive.recv_timeout(Duration::from_secs(10)).map_err(|_| "browser tidak menjawab")?
}
