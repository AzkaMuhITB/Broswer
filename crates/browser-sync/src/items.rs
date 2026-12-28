//! Pasangan kunci dan nilai yang sama di semua perangkat: pengaturan dan daftar
//! bacaan. Perubahan terakhir yang menang, untuk tiap kunci.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use serde_json::Value;

/// `None` berarti dihapus.
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq)]
pub struct Item {
    pub value: Option<Value>,
    pub ts: u64,
    pub by: String,
}

pub type Items = BTreeMap<String, Item>;
pub type Values = BTreeMap<String, Value>;

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
pub struct Shared {
    pub items: Items,
    /// Keadaan browser pada putaran terakhir. `None` pada putaran pertama.
    seen: Option<Values>,
    /// Yang diminta diubah pada putaran itu. Kalau nilainya muncul di browser,
    /// itu bukan suntingan pengguna.
    #[serde(default)]
    asked: BTreeMap<String, Option<Value>>,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Change {
    pub key: String,
    pub value: Option<Value>,
}

impl Shared {
    /// Benar bila browser ini punya isi pada putaran terakhir.
    pub fn had_values(&self) -> bool {
        self.seen.as_ref().is_some_and(|seen| !seen.is_empty())
    }

    pub fn absorb(&mut self, other: Items) {
        for (key, new) in other {
            let newer = self.items.get(&key).is_none_or(|old| (new.ts, &new.by) > (old.ts, &old.by));
            if newer {
                self.items.insert(key, new);
            }
        }
    }

    /// Mencatat perubahan di browser ini dan mengembalikan yang harus diubah
    /// di sini supaya sama dengan perangkat lain.
    pub fn step(&mut self, now: &Values, device: &str, ts: u64) -> Vec<Change> {
        let first = self.seen.is_none();
        let seen = self.seen.take().unwrap_or_default();
        let removed = seen.keys().filter(|key| !now.contains_key(*key));
        for key in now.keys().chain(removed) {
            let value = now.get(key);
            if value == seen.get(key) || self.asked.get(key).is_some_and(|v| v.as_ref() == value) {
                continue;
            }
            let old = self.items.get(key);
            // Perangkat yang baru bergabung mengikuti yang sudah ada, supaya
            // nilai bawaannya tidak menimpa pilihan pengguna.
            let keep = first && old.is_some_and(|o| o.value.is_some());
            if keep || old.is_some_and(|o| o.value.as_ref() == value) {
                continue;
            }
            let ts = ts.max(old.map_or(0, |o| o.ts + 1));
            self.items.insert(key.clone(), Item { value: value.cloned(), ts, by: device.into() });
        }
        self.seen = Some(now.clone());
        let differs = self.items.iter().filter(|(key, item)| now.get(*key) != item.value.as_ref());
        self.asked = differs.map(|(key, item)| (key.clone(), item.value.clone())).collect();
        self.asked.iter().map(|(key, value)| Change { key: key.clone(), value: value.clone() }).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn apply(browser: &mut Values, changes: Vec<Change>) {
        for c in changes {
            match c.value {
                Some(v) => browser.insert(c.key, v),
                None => browser.remove(&c.key),
            };
        }
    }

    #[test]
    fn joining_follows_existing_choices_but_keeps_new_entries() {
        let (mut a, mut b) = (Shared::default(), Shared::default());
        a.step(&Values::from([("font".into(), json!(20)), ("read:x".into(), json!(1))]), "a", 1);
        b.absorb(a.items.clone());
        let mut browser = Values::from([("font".into(), json!(16)), ("read:y".into(), json!(1))]);
        let changes = b.step(&browser, "b", 9);
        apply(&mut browser, changes);
        assert_eq!(browser["font"], json!(20));
        assert!(browser.contains_key("read:x") && browser.contains_key("read:y"));
        assert!(b.step(&browser, "b", 10).is_empty());
        // Setelah bergabung, perubahan di sini menang.
        browser.insert("font".into(), json!(12));
        b.step(&browser, "b", 11);
        a.absorb(b.items);
        assert_eq!(a.items["font"].value, Some(json!(12)));
    }

    #[test]
    fn a_rejected_change_is_not_mistaken_for_an_edit() {
        let mut b = Shared::default();
        let browser = Values::from([("p".into(), json!(1))]);
        b.step(&browser, "b", 1);
        b.absorb(Items::from([("p".into(), Item { value: Some(json!(2)), ts: 5, by: "a".into() })]));
        for ts in 6..9 {
            assert_eq!(b.step(&browser, "b", ts).len(), 1); // browser menolak nilainya
        }
        assert_eq!(b.items["p"].by, "a");
    }

    #[test]
    fn random_edits_converge() {
        for seed in 1..=300u64 {
            let mut x = seed.wrapping_mul(0x9E37_79B9_7F4A_7C15);
            let mut rnd = |n: u64| {
                x ^= x << 13;
                x ^= x >> 7;
                x ^= x << 17;
                x % n
            };
            let mut cloud: BTreeMap<usize, Items> = BTreeMap::new();
            let mut devices: Vec<(Shared, Values)> = vec![Default::default(); 3];
            for round in 0..40u64 {
                let i = if round < 34 { rnd(3) } else { round % 3 } as usize;
                let (shared, browser) = &mut devices[i];
                for _ in 0..if round < 34 { rnd(3) } else { 0 } {
                    let key = format!("k{}", rnd(5));
                    match rnd(4) {
                        0 => browser.remove(&key),
                        _ => browser.insert(key, json!(rnd(9))),
                    };
                }
                cloud.values().for_each(|items| shared.absorb(items.clone()));
                let changes = shared.step(browser, &i.to_string(), round);
                apply(browser, changes);
                cloud.insert(i, shared.items.clone());
            }
            assert!(devices[0].1 == devices[1].1 && devices[1].1 == devices[2].1, "seed {seed}");
        }
    }
}
