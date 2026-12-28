//! Preferensi Chromium yang diatur aplikasi.

use cef::*;

const MEMORY_SAVER_STATE: &str = "performance_tuning.high_efficiency_mode.state";
/// `HighEfficiencyModeState::kEnabledOnTimer` / `kDisabled` di Chromium.
const ENABLED: i32 = 2;
const DISABLED: i32 = 0;

pub fn set_memory_saver(enabled: bool) -> Result<(), String> {
    let manager =
        preference_manager_get_global().ok_or("pengelola preferensi global tidak tersedia")?;
    let name = CefString::from(MEMORY_SAVER_STATE);
    if manager.has_preference(Some(&name)) != 1 {
        return Err(format!("{MEMORY_SAVER_STATE} tidak terdaftar"));
    }
    if manager.can_set_preference(Some(&name)) != 1 {
        return Err(format!("{MEMORY_SAVER_STATE} tidak dapat diubah"));
    }
    let mut value = value_create().ok_or("value_create gagal")?;
    value.set_int(if enabled { ENABLED } else { DISABLED });
    // Bukan `CefString::default()`: itu menjadi pointer NULL dan CEF menolak
    // panggilan tanpa pesan.
    let mut error = CefString::from("");
    if manager.set_preference(Some(&name), Some(&mut value), Some(&mut error)) != 1 {
        return Err(format!("set_preference ditolak: {error}"));
    }
    // Baca balik: nilai yang tidak menempel harus terlihat sebagai galat.
    let wanted = if enabled { ENABLED } else { DISABLED };
    match manager.preference(Some(&name)).map(|v| v.int()) {
        Some(actual) if actual == wanted => Ok(()),
        actual => Err(format!("nilai terbaca {actual:?}, seharusnya {wanted}")),
    }
}
