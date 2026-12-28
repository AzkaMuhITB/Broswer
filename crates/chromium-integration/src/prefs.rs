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
    if manager.can_set_preference(Some(&name)) != 1 {
        return Err(format!("{MEMORY_SAVER_STATE} tidak dapat diubah"));
    }
    let mut value = value_create().ok_or("value_create gagal")?;
    value.set_int(if enabled { ENABLED } else { DISABLED });
    let mut error = CefString::default();
    if manager.set_preference(Some(&name), Some(&mut value), Some(&mut error)) == 1 {
        Ok(())
    } else {
        Err(error.to_string())
    }
}
