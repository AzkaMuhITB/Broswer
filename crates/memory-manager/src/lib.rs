//! Kebijakan pelepasan tab. Hanya keputusan; pelaksanaannya lewat browser.

use serde::{Deserialize, Serialize};

const MINUTE: u64 = 60_000;

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Tab {
    pub id: i64,
    pub active: bool,
    pub pinned: bool,
    pub audible: bool,
    pub discarded: bool,
    /// Ada isian yang belum dikirim.
    pub dirty: bool,
    /// Halaman web biasa. Halaman internal dan ekstensi tidak dilepas.
    pub web: bool,
    /// Nama host, untuk daftar situs yang selalu hidup.
    pub host: String,
    /// Milidetik sejak terakhir dilihat.
    pub idle_ms: u64,
}

#[derive(Clone, Debug, Deserialize)]
pub struct Policy {
    /// Tab latar yang selalu dibiarkan hidup supaya bolak-balik tetap cepat.
    pub keep: usize,
    /// Tab latar baru boleh dilepas setelah menganggur selama ini.
    pub idle_ms: u64,
    /// Situs yang tidak pernah dilepas, termasuk subdomainnya.
    pub sites: Vec<String>,
}

impl Policy {
    fn protects(&self, host: &str) -> bool {
        self.sites.iter().any(|s| host == s || host.strip_suffix(s.as_str()).is_some_and(|h| h.ends_with('.')))
    }
}

#[derive(Debug, PartialEq, Serialize)]
pub struct Decision {
    /// Tab yang dilepas sekarang.
    pub discard: Vec<i64>,
    /// Menit sampai pemeriksaan berikutnya. Jarang bila tidak ada yang
    /// menunggu giliran, supaya CPU dan baterai tidak terpakai percuma.
    pub next_minutes: u32,
}

/// Tab yang dilepas, dari yang paling lama tidak dilihat.
///
/// `free_ram` adalah bagian RAM komputer yang tersedia, 0 sampai 1. Di bawah
/// 15% kebijakan menjadi lebih ketat.
pub fn to_discard(tabs: &[Tab], free_ram: f64, policy: &Policy) -> Decision {
    let tight = free_ram < 0.15;
    let keep = if tight { policy.keep.min(1) } else { policy.keep };
    let idle = if tight { policy.idle_ms.min(MINUTE / 2) } else { policy.idle_ms };
    let mut live: Vec<&Tab> = tabs
        .iter()
        .filter(|t| t.web && !(t.active || t.pinned || t.audible || t.discarded || t.dirty))
        .filter(|t| !policy.protects(&t.host))
        .collect();
    live.sort_by_key(|t| std::cmp::Reverse(t.idle_ms));
    live.truncate(live.len().saturating_sub(keep));
    let discard: Vec<_> = live.iter().filter(|t| t.idle_ms >= idle).map(|t| t.id).collect();
    let next_minutes = if discard.len() < live.len() { 1 } else { 5 };
    Decision { discard, next_minutes }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tab(id: i64, minutes: u64) -> Tab {
        Tab {
            id,
            active: false,
            pinned: false,
            audible: false,
            discarded: false,
            dirty: false,
            web: true,
            host: "contoh.test".into(),
            idle_ms: minutes * MINUTE,
        }
    }

    #[test]
    fn oldest_idle_tabs_go_first_and_recent_ones_stay() {
        let policy = Policy { keep: 2, idle_ms: 5 * MINUTE, sites: vec![] };
        let tabs = [tab(1, 6), tab(2, 90), tab(3, 1), tab(4, 7), tab(5, 30)];
        assert_eq!(to_discard(&tabs, 0.5, &policy).discard, [2, 5, 4]);
        let recent = [tab(1, 1), tab(2, 2), tab(3, 3), tab(4, 4)];
        assert!(to_discard(&recent, 0.5, &policy).discard.is_empty());
        assert_eq!(to_discard(&recent, 0.1, &policy).discard, [4, 3, 2]);
    }

    #[test]
    fn checks_are_rare_when_nothing_is_waiting() {
        let policy = Policy { keep: 1, idle_ms: 5 * MINUTE, sites: vec![] };
        let next = |tabs: &[Tab]| to_discard(tabs, 0.5, &policy).next_minutes;
        assert_eq!(next(&[tab(1, 2), tab(2, 3)]), 1); // tab 2 menunggu 5 menit
        assert_eq!(next(&[tab(1, 2), tab(2, 9)]), 5); // tab 2 dilepas sekarang
        assert_eq!(next(&[tab(1, 2)]), 5);
    }

    #[test]
    fn protected_tabs_are_never_discarded_even_when_ram_is_low() {
        let policy = Policy { keep: 0, idle_ms: 0, sites: vec!["meet.test".into()] };
        let guard: [fn(&mut Tab); 8] = [
            |t| t.active = true,
            |t| t.pinned = true,
            |t| t.audible = true,
            |t| t.discarded = true,
            |t| t.dirty = true,
            |t| t.web = false,
            |t| t.host = "meet.test".into(),
            |t| t.host = "a.meet.test".into(),
        ];
        for set in guard {
            let mut t = tab(1, 999);
            set(&mut t);
            assert!(to_discard(&[t], 0.01, &policy).discard.is_empty());
        }
        let similar = Tab { host: "palsumeet.test".into(), ..tab(1, 1) };
        assert_eq!(to_discard(&[similar], 0.01, &policy).discard, [1]);
    }
}
