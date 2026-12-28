//! Layanan Rust yang dipanggil ekstensi pendamping lewat jembatan.

use std::{
    path::PathBuf,
    sync::{Arc, Mutex},
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use browser_sync::{Snapshot, Sync};
use chromium_integration::Handler;
use memory_manager::{Policy, Tab, to_discard};
use serde::{Deserialize, de::DeserializeOwned};
use serde_json::{Value, json};

use crate::vault::SystemVault;

#[derive(Deserialize)]
struct Enable {
    folder: PathBuf,
    passphrase: String,
    name: String,
}

#[derive(Deserialize)]
struct Memory {
    tabs: Vec<Tab>,
    free_ram: f64,
}

/// `""` untuk bawaan, atau `<tab hidup>,<detik menganggur>`.
pub fn parse_policy(value: &str) -> Result<Policy, String> {
    if value.is_empty() {
        return Ok(Policy::default());
    }
    let parse = || {
        let (keep, seconds) = value.split_once(',')?;
        Some(Policy { keep: keep.parse().ok()?, idle_ms: seconds.parse::<u32>().ok()? as u64 * 1000 })
    };
    parse().ok_or_else(|| format!("--memory-manager: '{value}' bukan <tab>,<detik>"))
}

pub fn handler(sync_dir: PathBuf, policy: Option<Policy>) -> Handler {
    // Dibuka saat pertama dipakai supaya tidak menambah waktu startup.
    let sync: Mutex<Option<Sync>> = Mutex::new(None);
    Arc::new(move |path, body| {
        if path == "memory/decide" {
            let input: Memory = read(body)?;
            let policy = policy.as_ref().ok_or("manajer memori tidak aktif")?;
            return write(json!({ "discard": to_discard(&input.tabs, input.free_ram, policy) }));
        }
        let mut guard = sync.lock().map_err(|_| "sinkronisasi berhenti karena galat internal")?;
        let sync = match &mut *guard {
            Some(sync) => sync,
            empty => empty.insert(Sync::open(sync_dir.clone(), Box::new(SystemVault))?),
        };
        write(match path {
            "config" => json!({ "sync": sync.status().enabled, "memory": policy.is_some() }),
            "sync/status" => json!({ "status": sync.status(), "suggestions": cloud_folders() }),
            "sync/enable" => {
                let input: Enable = read(body)?;
                sync.enable(input.folder, input.passphrase, input.name)?;
                json!({})
            }
            "sync/disable" => {
                sync.disable()?;
                json!({})
            }
            "sync/round" => json!({ "ops": sync.round(now(), read::<Snapshot>(body)?)? }),
            _ => return Err(format!("jalur tidak dikenal: {path}")),
        })
    })
}

fn read<T: DeserializeOwned>(body: &[u8]) -> Result<T, String> {
    serde_json::from_slice(body).map_err(|e| format!("permintaan tidak valid: {e}"))
}

fn write(value: Value) -> Result<Vec<u8>, String> {
    serde_json::to_vec(&value).map_err(|e| e.to_string())
}

fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or(Duration::ZERO).as_millis() as u64
}

/// Folder layanan cloud yang terpasang di komputer ini.
fn cloud_folders() -> Vec<PathBuf> {
    let home = std::env::var_os("USERPROFILE").or_else(|| std::env::var_os("HOME")).map(PathBuf::from);
    let mut found: Vec<PathBuf> = std::env::var_os("OneDrive").map(PathBuf::from).into_iter().collect();
    for name in ["OneDrive", "My Drive", "Google Drive", "Dropbox"] {
        found.extend(home.as_ref().map(|h| h.join(name)));
    }
    found.push("G:\\My Drive".into());
    found.retain(|p| p.is_dir());
    found.sort();
    found.dedup();
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn policy_switch_is_validated() {
        assert_eq!(parse_policy("").unwrap().keep, 4);
        let p = parse_policy("2,30").unwrap();
        assert_eq!((p.keep, p.idle_ms), (2, 30_000));
        assert!(parse_policy("2").is_err() && parse_policy("a,b").is_err());
    }

    #[test]
    fn memory_is_refused_unless_switched_on() {
        let body = br#"{"free_ram":0.5,"tabs":[{"id":7,"active":false,"pinned":false,"audible":false,
            "discarded":false,"dirty":false,"web":true,"idleMs":5000}]}"#;
        let dir = std::env::temp_dir().join("lincah-tidak-dibuat");
        assert!(handler(dir.clone(), None)("memory/decide", body).is_err());
        let on = handler(dir, Some(Policy { keep: 0, idle_ms: 1 }));
        assert_eq!(on("memory/decide", body).unwrap(), br#"{"discard":[7]}"#);
        assert!(on("lain", b"{}").is_err());
    }
}
