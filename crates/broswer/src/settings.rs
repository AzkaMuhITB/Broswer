//! Pengaturan Broswer sendiri. Pengaturan browser lain ada di Chromium.

use std::{fs, path::PathBuf};

use memory_manager::Policy;
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq)]
#[serde(default)]
pub struct Values {
    /// Melepas tab yang menganggur dari RAM.
    pub memory: bool,
    /// Hemat maksimal: mengabaikan dua batas di bawah dan mengurangi proses.
    pub max_saving: bool,
    pub keep_tabs: usize,
    pub idle_minutes: u32,
    pub keep_sites: Vec<String>,
    /// Mode Lite: tanpa iklan, pelacak, video otomatis, dan animasi.
    pub lite: bool,
    /// Situs yang tampil penuh walau mode Lite menyala.
    pub lite_off_sites: Vec<String>,
    /// Batas tinggi video YouTube: 480 atau 720. Selain itu berarti otomatis.
    pub video_height: u32,
}

impl Default for Values {
    fn default() -> Self {
        // Rapat daring tidak selalu bersuara, dan melepasnya memutus panggilan.
        let calls = ["meet.google.com", "zoom.us", "teams.microsoft.com", "teams.live.com", "discord.com", "web.whatsapp.com"];
        Self { memory: true, max_saving: false, keep_tabs: 4, idle_minutes: 5, keep_sites: calls.map(Into::into).into(), lite: false, lite_off_sites: Vec::new(), video_height: 0 }
    }
}

impl Values {
    pub fn policy(&self) -> Policy {
        let (keep, minutes) = if self.max_saving { (1, 1) } else { (self.keep_tabs, self.idle_minutes) };
        Policy { keep, idle_ms: u64::from(minutes) * 60_000, sites: self.keep_sites.clone() }
    }

    /// Merapikan masukan pengguna: alamat lengkap menjadi nama host.
    fn clean(mut self) -> Self {
        self.idle_minutes = self.idle_minutes.clamp(1, 24 * 60);
        self.keep_tabs = self.keep_tabs.min(100);
        clean_sites(&mut self.keep_sites);
        clean_sites(&mut self.lite_off_sites);
        self
    }
}

fn clean_sites(sites: &mut Vec<String>) {
    for site in &mut *sites {
        let host = site.trim().to_lowercase();
        let host = host.split_once("://").map_or(host.as_str(), |(_, rest)| rest);
        let host = host.split(['/', ':', '?', '#']).next().unwrap_or_default();
        *site = host.trim_start_matches("www.").into();
    }
    // Chromium menolak semua aturan bila satu nama tidak sah.
    let valid = |s: &String| !s.is_empty() && s.bytes().all(|b| b.is_ascii_alphanumeric() || b"-.".contains(&b));
    sites.retain(valid);
    sites.sort();
    sites.dedup();
}

pub struct Settings {
    path: PathBuf,
    pub values: Values,
}

impl Settings {
    /// `true` bila belum pernah disimpan. Berkas rusak diganti nilai bawaan.
    pub fn open(path: PathBuf) -> (Self, bool) {
        let saved = fs::read(&path).ok().and_then(|text| serde_json::from_slice(&text).ok());
        let first_run = saved.is_none();
        (Self { path, values: saved.unwrap_or_default() }, first_run)
    }

    pub fn update(&mut self, values: Values) -> Result<(), String> {
        self.values = values.clean();
        self.save()
    }

    pub fn save(&mut self) -> Result<(), String> {
        let json = serde_json::to_vec_pretty(&self.values).map_err(|e| e.to_string())?;
        let write = || {
            fs::create_dir_all(self.path.parent().expect("di dalam folder profil"))?;
            let temp = self.path.with_extension("tmp");
            fs::write(&temp, json)?;
            fs::rename(temp, &self.path)
        };
        write().map_err(|e| format!("{}: {e}", self.path.display()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn user_input_becomes_plain_hosts() {
        let sites = ["https://www.Contoh.com/a?b", " contoh.com ", "", "mail.test:8080", "ada spasi.test", "*"].map(Into::into).into();
        let v = Values { keep_sites: sites, idle_minutes: 0, ..Values::default() }.clean();
        assert_eq!(v.keep_sites, ["contoh.com", "mail.test"]);
        assert_eq!(v.idle_minutes, 1);
    }
}
