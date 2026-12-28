//! Penggabungan bookmark tanpa server.
//!
//! Tiap bookmark adalah satu [`Record`] dengan ID yang sama di semua perangkat.
//! Perubahan terbaru menang per record, dan penghapusan disimpan sebagai
//! penanda. Perubahan lokal dideteksi terhadap `shadow`, yaitu keadaan lokal
//! terakhir yang dilihat, sehingga perubahan dari perangkat lain yang belum
//! sempat diterapkan tidak dikira tindakan pengguna.

use std::collections::{BTreeMap, HashMap, HashSet};

use blake2::{Blake2s256, Digest};
use serde::{Deserialize, Serialize};

pub const OTHER: &str = "root:other";
const STEP: f64 = 1024.0;

/// Bookmark di browser ini. Induk selalu sebelum anak, saudara terurut.
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq)]
pub struct Node {
    pub id: String,
    pub parent: Option<String>,
    pub title: String,
    pub url: Option<String>,
    /// Folder bawaan browser: `bar`, `other`, atau `mobile`.
    pub root: Option<String>,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq)]
pub struct Record {
    pub parent: String,
    pub pos: f64,
    pub title: String,
    pub url: Option<String>,
    pub deleted: bool,
    /// Milidetik, dijamin naik terhadap semua perubahan yang pernah dilihat.
    pub ts: u64,
    /// Pemecah seri bila `ts` sama.
    pub by: String,
}

pub type Records = BTreeMap<String, Record>;

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq)]
struct Shadow {
    parent: String,
    title: String,
    url: Option<String>,
}

#[derive(Default, Deserialize, Serialize)]
pub struct State {
    pub records: Records,
    /// ID lokal ke ID bersama.
    map: HashMap<String, String>,
    shadow: HashMap<String, Shadow>,
    /// Urutan anak per folder lokal.
    order: HashMap<String, Vec<String>>,
}

#[derive(Clone, Debug, Serialize, PartialEq)]
#[serde(untagged)]
pub enum Child {
    Existing { id: String },
    New { title: String, url: Option<String> },
}

/// Perintah untuk browser, dijalankan berurutan.
#[derive(Clone, Debug, Serialize, PartialEq)]
#[serde(tag = "op", rename_all = "lowercase")]
pub enum Op {
    /// Susun anak folder persis seperti ini mulai indeks 0.
    Arrange { parent: String, children: Vec<Child> },
    Update { id: String, title: String, url: Option<String> },
    Remove { id: String },
}

impl State {
    /// Menggabungkan record dari perangkat lain.
    pub fn absorb(&mut self, remote: Records) {
        for (id, new) in remote {
            if !new.pos.is_finite() {
                continue;
            }
            match self.records.get(&id) {
                Some(old) if (old.ts, &old.by) >= (new.ts, &new.by) => {}
                _ => {
                    self.records.insert(id, new);
                }
            }
        }
    }

    /// Mencatat perubahan lokal, lalu menghitung yang harus diubah di browser.
    ///
    /// Folder baru diisi pada putaran berikutnya, setelah punya ID lokal. Jadi
    /// ulangi dengan snapshot baru sampai hasilnya kosong.
    pub fn step(&mut self, local: &[Node], device: &str, now: u64) -> Vec<Op> {
        let ts = self.records.values().map(|r| r.ts + 1).max().unwrap_or(0).max(now);
        self.record_local(local, device, ts);
        self.ops(local)
    }

    fn record_local(&mut self, local: &[Node], device: &str, ts: u64) {
        let present: HashSet<&str> = local.iter().map(|n| n.id.as_str()).collect();
        let effective = effective_parents(&self.records);

        // Hilang dari browser berarti dihapus pengguna, atau oleh kita sendiri
        // karena record-nya memang sudah terhapus.
        let gone: Vec<String> =
            self.map.keys().filter(|id| !present.contains(id.as_str())).cloned().collect();
        for id in gone {
            let shared = self.map.remove(&id).expect("kunci dari map");
            self.shadow.remove(&id);
            self.order.remove(&id);
            if let Some(r) = self.records.get_mut(&shared).filter(|r| !r.deleted) {
                (r.deleted, r.ts, r.by) = (true, ts, device.into());
            }
        }

        let mut used: HashSet<String> = self.map.values().cloned().collect();
        // Record hidup yang belum ada di browser ini, untuk dicocokkan.
        let mut unmapped: HashMap<(String, String, Option<String>), Vec<String>> = HashMap::new();
        for (id, r) in self.records.iter().filter(|(id, r)| !r.deleted && !used.contains(*id)) {
            unmapped
                .entry((effective[id].clone(), r.title.clone(), r.url.clone()))
                .or_default()
                .push(id.clone());
        }

        let mut children: Vec<(String, Vec<String>)> = Vec::new();
        let mut folder: HashMap<String, usize> = HashMap::new();
        let mut unplaced: HashSet<String> = HashSet::new();
        for node in local {
            if node.url.is_none() {
                folder.insert(node.id.clone(), children.len());
                children.push((node.id.clone(), Vec::new()));
            }
            if let Some(root) = &node.root {
                self.map.insert(node.id.clone(), format!("root:{root}"));
                continue;
            }
            let Some(parent_id) = node.parent.as_ref() else { continue };
            let (Some(parent), Some(&slot)) = (self.map.get(parent_id).cloned(), folder.get(parent_id))
            else {
                continue; // di luar folder yang disinkronkan
            };
            children[slot].1.push(node.id.clone());
            let seen = Shadow { parent: parent.clone(), title: node.title.clone(), url: node.url.clone() };

            match self.map.get(&node.id).cloned() {
                Some(shared) => {
                    let old = self.shadow.get(&node.id);
                    if old != Some(&seen) {
                        let r = self.records.get_mut(&shared).expect("record terpetakan");
                        let now_at = effective.get(&shared).unwrap_or(&r.parent);
                        let moved = old.is_none_or(|o| o.parent != seen.parent) && *now_at != parent;
                        let edited = old.is_none_or(|o| (&o.title, &o.url) != (&node.title, &node.url))
                            && (&r.title, &r.url) != (&node.title, &node.url);
                        if moved || edited || r.deleted {
                            if moved {
                                unplaced.insert(shared.clone());
                                r.parent = parent;
                            }
                            if edited {
                                r.title = node.title.clone();
                                r.url = node.url.clone();
                            }
                            (r.deleted, r.ts, r.by) = (false, ts, device.into());
                        }
                    }
                }
                None => {
                    let key = (parent.clone(), node.title.clone(), node.url.clone());
                    let twin = unmapped.get_mut(&key).and_then(|ids| {
                        ids.retain(|id| !used.contains(id));
                        (!ids.is_empty()).then(|| ids.remove(0))
                    });
                    let shared = twin.unwrap_or_else(|| {
                        let id = (0u32..)
                            .map(|n| shared_id(&key, n))
                            .find(|id| {
                                !used.contains(id) && self.records.get(id).is_none_or(|r| r.deleted)
                            })
                            .expect("ID tidak terbatas");
                        self.records.insert(
                            id.clone(),
                            Record {
                                parent,
                                pos: 0.0,
                                title: node.title.clone(),
                                url: node.url.clone(),
                                deleted: false,
                                ts,
                                by: device.into(),
                            },
                        );
                        unplaced.insert(id.clone());
                        id
                    });
                    used.insert(shared.clone());
                    self.map.insert(node.id.clone(), shared);
                }
            }
            self.shadow.insert(node.id.clone(), seen);
        }

        for (id, now) in children {
            if self.order.get(&id) != Some(&now) || now.iter().any(|c| unplaced.contains(&self.map[c])) {
                let shared: Vec<String> = now
                    .iter()
                    .map(|c| self.map[c].clone())
                    .filter(|c| !self.records[c].deleted)
                    .collect();
                self.record_order(&shared, &unplaced, device, ts);
                self.order.insert(id, now);
            }
        }
    }

    /// Memberi posisi baru sesedikit mungkin agar urutan record sama dengan `wanted`.
    fn record_order(&mut self, wanted: &[String], unplaced: &HashSet<String>, device: &str, ts: u64) {
        let placed: Vec<(usize, (f64, &str))> = wanted
            .iter()
            .enumerate()
            .filter(|(_, id)| !unplaced.contains(*id))
            .map(|(i, id)| (i, (self.records[id].pos, id.as_str())))
            .collect();
        let keep = longest_increasing(&placed);
        if keep.len() == wanted.len() {
            return;
        }
        let mut pos: Vec<Option<f64>> = vec![None; wanted.len()];
        for i in keep {
            pos[i] = Some(self.records[&wanted[i]].pos);
        }
        // Isi celah di antara posisi yang dipertahankan.
        let mut i = 0;
        while i < pos.len() {
            if pos[i].is_some() {
                i += 1;
                continue;
            }
            let end = (i..pos.len()).find(|&j| pos[j].is_some()).unwrap_or(pos.len());
            let n = (end - i) as f64;
            let before = i.checked_sub(1).and_then(|j| pos[j]);
            let after = pos.get(end).copied().flatten();
            let (low, gap) = match (before, after) {
                (Some(a), Some(b)) => (a, (b - a) / (n + 1.0)),
                (Some(a), None) => (a, STEP),
                (None, Some(b)) => (b - STEP * (n + 1.0), STEP),
                (None, None) => (0.0, STEP),
            };
            for (k, p) in pos[i..end].iter_mut().enumerate() {
                *p = Some(low + gap * (k as f64 + 1.0));
            }
            i = end;
        }
        let mut pos: Vec<f64> = pos.into_iter().flatten().collect();
        if pos.windows(2).any(|w| w[0] >= w[1]) {
            // Presisi habis: nomori ulang seluruh folder.
            pos = (1..=wanted.len()).map(|n| n as f64 * STEP).collect();
        }
        for (id, pos) in wanted.iter().zip(pos) {
            let r = self.records.get_mut(id).expect("record ada");
            if r.pos != pos || unplaced.contains(id) {
                (r.pos, r.ts, r.by) = (pos, ts, device.into());
            }
        }
    }

    fn ops(&self, local: &[Node]) -> Vec<Op> {
        let effective = effective_parents(&self.records);
        let to_local: HashMap<&str, &str> =
            self.map.iter().map(|(l, s)| (s.as_str(), l.as_str())).collect();
        let nodes: HashMap<&str, &Node> = local.iter().map(|n| (n.id.as_str(), n)).collect();
        let mut wanted: HashMap<&str, Vec<&String>> = HashMap::new();
        for (id, r) in self.records.iter().filter(|(_, r)| !r.deleted) {
            let parent = effective[id].as_str();
            // Browser tanpa folder "mobile" menaruh isinya di "Other bookmarks".
            let parent = if parent.starts_with("root:") && !to_local.contains_key(parent) {
                OTHER
            } else {
                parent
            };
            debug_assert!(r.pos.is_finite());
            wanted.entry(parent).or_default().push(id);
        }
        for ids in wanted.values_mut() {
            ids.sort_by(|a, b| self.records[*a].pos.total_cmp(&self.records[*b].pos).then(a.cmp(b)));
        }
        let mut current: HashMap<&str, Vec<&str>> = HashMap::new();
        for n in local {
            let alive = self.map.get(&n.id).is_some_and(|s| self.records.get(s).is_some_and(|r| !r.deleted));
            if let Some(p) = n.parent.as_deref().filter(|_| alive) {
                current.entry(p).or_default().push(&n.id);
            }
        }

        // Dari atas ke bawah, supaya induk sudah di tempatnya saat anak dipindah.
        let mut out = Vec::new();
        let mut queue: Vec<&str> =
            local.iter().filter(|n| n.root.is_some()).map(|n| self.map[&n.id].as_str()).collect();
        let mut next = 0;
        while next < queue.len() {
            let folder = queue[next];
            next += 1;
            let Some(&folder_local) = to_local.get(folder) else { continue };
            let want = wanted.get(folder).map(Vec::as_slice).unwrap_or_default();
            queue.extend(want.iter().filter(|id| self.records[**id].url.is_none()).map(|id| id.as_str()));
            let have = current.get(folder_local).map(Vec::as_slice).unwrap_or_default();
            let ids: Vec<Option<&str>> = want.iter().map(|id| to_local.get(id.as_str()).copied()).collect();
            if ids.len() == have.len() && ids.iter().zip(have).all(|(a, b)| *a == Some(*b)) {
                continue;
            }
            let children = want
                .iter()
                .zip(ids)
                .map(|(id, local)| match local {
                    Some(id) => Child::Existing { id: id.into() },
                    None => {
                        let r = &self.records[*id];
                        Child::New { title: r.title.clone(), url: r.url.clone() }
                    }
                })
                .collect();
            out.push(Op::Arrange { parent: folder_local.into(), children });
        }

        // Terbalik: anak dihapus sebelum foldernya.
        let mut removes = Vec::new();
        for n in local.iter().rev().filter(|n| n.root.is_none()) {
            let Some(r) = self.map.get(&n.id).and_then(|s| self.records.get(s)) else { continue };
            let node = nodes[n.id.as_str()];
            if r.deleted {
                removes.push(Op::Remove { id: n.id.clone() });
            } else if (&r.title, &r.url) != (&node.title, &node.url) {
                out.push(Op::Update { id: n.id.clone(), title: r.title.clone(), url: r.url.clone() });
            }
        }
        out.extend(removes);
        out
    }
}

/// ID yang sama untuk bookmark yang sama, supaya dua perangkat yang mulai
/// bersamaan tidak menghasilkan duplikat.
fn shared_id(key: &(String, String, Option<String>), n: u32) -> String {
    let bytes = serde_json::to_vec(&(key, n)).expect("teks selalu dapat diserialkan");
    Blake2s256::digest(bytes)[..16].iter().map(|b| format!("{b:02x}")).collect()
}

/// Induk yang dipakai untuk tampilan. Record yang induknya terhapus, atau yang
/// membentuk lingkaran karena dua perangkat memindah folder bersamaan,
/// ditaruh di "Other bookmarks" supaya tidak hilang.
fn effective_parents(records: &Records) -> HashMap<String, String> {
    let live_folder = |id: &str| records.get(id).filter(|r| !r.deleted && r.url.is_none());
    // Lingkaran diputus di satu tempat yang sama di semua perangkat.
    let breaks_cycle = |id: &str, r: &Record| {
        let mut seen = HashSet::from([id]);
        let mut at = r.parent.as_str();
        while let Some(folder) = live_folder(at) {
            if at == id {
                return seen.iter().min() == Some(&id);
            }
            if !seen.insert(at) {
                return false; // lingkaran ada di atasnya, bukan di sini
            }
            at = &folder.parent;
        }
        false
    };
    records
        .iter()
        .filter(|(_, r)| !r.deleted)
        .map(|(id, r)| {
            let ok = (r.parent.starts_with("root:") || live_folder(&r.parent).is_some())
                && !(r.url.is_none() && breaks_cycle(id, r));
            (id.clone(), if ok { r.parent.clone() } else { OTHER.into() })
        })
        .collect()
}

/// Indeks (elemen pertama) dari subbarisan naik terpanjang.
fn longest_increasing(items: &[(usize, (f64, &str))]) -> Vec<usize> {
    let less = |a: (f64, &str), b: (f64, &str)| a.0.total_cmp(&b.0).then(a.1.cmp(b.1)).is_lt();
    let mut tails: Vec<usize> = Vec::new();
    let mut previous = vec![usize::MAX; items.len()];
    for i in 0..items.len() {
        let at = tails.partition_point(|&t| less(items[t].1, items[i].1));
        if at > 0 {
            previous[i] = tails[at - 1];
        }
        if at == tails.len() { tails.push(i) } else { tails[at] = i }
    }
    let mut out = Vec::new();
    let mut at = tails.last().copied().unwrap_or(usize::MAX);
    while at != usize::MAX {
        out.push(items[at].0);
        at = previous[at];
    }
    out.reverse();
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Browser tiruan dengan aturan `chrome.bookmarks`: `remove` menolak folder
    /// yang masih berisi, dan ID lokal berbeda di tiap perangkat.
    struct Device {
        name: String,
        state: State,
        nodes: BTreeMap<u32, (u32, String, Option<String>)>,
        kids: HashMap<u32, Vec<u32>>,
        next: u32,
    }

    const BAR: u32 = 1;
    const OTHER_ID: u32 = 2;

    impl Device {
        fn new(name: &str, first: u32) -> Self {
            let kids = HashMap::from([(BAR, vec![]), (OTHER_ID, vec![])]);
            Self { name: name.into(), state: State::default(), nodes: BTreeMap::new(), kids, next: first }
        }
        fn add(&mut self, parent: u32, at: usize, title: &str, url: Option<&str>) -> u32 {
            self.next += 1;
            self.nodes.insert(self.next, (parent, title.into(), url.map(Into::into)));
            let kids = self.kids.get_mut(&parent).unwrap();
            kids.insert(at.min(kids.len()), self.next);
            if url.is_none() {
                self.kids.insert(self.next, vec![]);
            }
            self.next
        }
        fn take(&mut self, id: u32) {
            let parent = self.nodes[&id].0;
            self.kids.get_mut(&parent).unwrap().retain(|k| *k != id);
        }
        fn move_to(&mut self, id: u32, parent: u32, at: usize) {
            let mut up = parent;
            while let Some(n) = self.nodes.get(&up) {
                assert_ne!(up, id, "folder dipindah ke dalam dirinya");
                up = n.0;
            }
            self.take(id);
            self.nodes.get_mut(&id).unwrap().0 = parent;
            let kids = self.kids.get_mut(&parent).unwrap();
            kids.insert(at.min(kids.len()), id);
        }
        fn remove_tree(&mut self, id: u32) {
            for k in self.kids.get(&id).cloned().unwrap_or_default() {
                self.remove_tree(k);
            }
            self.take(id);
            self.kids.remove(&id);
            self.nodes.remove(&id);
        }
        fn snapshot(&self) -> Vec<Node> {
            fn walk(d: &Device, id: u32, out: &mut Vec<Node>) {
                for k in &d.kids[&id] {
                    let (p, t, u) = &d.nodes[k];
                    out.push(Node { id: k.to_string(), parent: Some(p.to_string()), title: t.clone(), url: u.clone(), root: None });
                    if u.is_none() {
                        walk(d, *k, out);
                    }
                }
            }
            let mut out = vec![];
            for (id, root) in [(BAR, "bar"), (OTHER_ID, "other")] {
                out.push(Node { id: id.to_string(), parent: Some("0".into()), title: root.into(), url: None, root: Some(root.into()) });
                walk(self, id, &mut out);
            }
            out
        }
        fn apply(&mut self, ops: Vec<Op>) {
            for op in ops {
                match op {
                    Op::Arrange { parent, children } => {
                        let parent = parent.parse().unwrap();
                        for (i, c) in children.into_iter().enumerate() {
                            match c {
                                Child::Existing { id } => self.move_to(id.parse().unwrap(), parent, i),
                                Child::New { title, url } => {
                                    self.add(parent, i, &title, url.as_deref());
                                }
                            }
                        }
                    }
                    Op::Update { id, title, url } => {
                        let n = self.nodes.get_mut(&id.parse().unwrap()).unwrap();
                        (n.1, n.2) = (title, url);
                    }
                    Op::Remove { id } => {
                        let id = id.parse().unwrap();
                        assert!(self.kids.get(&id).is_none_or(Vec::is_empty), "folder masih berisi");
                        self.remove_tree(id);
                    }
                }
            }
        }
        fn sync(&mut self, cloud: &mut BTreeMap<String, Records>, now: u64) {
            for r in cloud.values() {
                self.state.absorb(r.clone());
            }
            for round in 0.. {
                assert!(round < 60, "tidak pernah selesai");
                let ops = self.state.step(&self.snapshot(), &self.name, now);
                if ops.is_empty() {
                    break;
                }
                self.apply(ops);
            }
            cloud.insert(self.name.clone(), self.state.records.clone());
        }
        /// Isi tanpa ID lokal: kedalaman, judul, alamat.
        fn view(&self) -> Vec<(usize, String)> {
            fn walk(d: &Device, id: u32, depth: usize, out: &mut Vec<(usize, String)>) {
                for k in &d.kids[&id] {
                    out.push((depth, d.nodes[k].1.clone()));
                    if d.nodes[k].2.is_none() {
                        walk(d, *k, depth + 1, out);
                    }
                }
            }
            let mut out = vec![];
            for root in [BAR, OTHER_ID] {
                out.push((0, format!("#{root}")));
                walk(self, root, 1, &mut out);
            }
            out
        }
    }

    fn titles(d: &Device) -> Vec<String> {
        d.view().into_iter().map(|v| v.1).filter(|t| !t.starts_with('#')).collect()
    }

    #[test]
    fn starting_together_with_the_same_bookmarks_makes_no_duplicates() {
        let (mut a, mut b, mut cloud) = (Device::new("a", 10), Device::new("b", 500), BTreeMap::new());
        for d in [&mut a, &mut b] {
            let f = d.add(BAR, 0, "Kerja", None);
            d.add(f, 0, "Surat", Some("https://m/"));
            d.add(f, 1, "Surat", Some("https://m/")); // kembar yang disengaja
        }
        // Keduanya menulis sebelum melihat berkas satu sama lain.
        let mut other = BTreeMap::new();
        a.sync(&mut cloud, 1);
        b.sync(&mut other, 1);
        cloud.extend(other);
        a.sync(&mut cloud, 2);
        b.sync(&mut cloud, 3);
        assert_eq!(titles(&a), ["Kerja", "Surat", "Surat"]);
        assert_eq!(a.view(), b.view());
    }

    #[test]
    fn edits_moves_and_deletes_travel_and_survive_conflicts() {
        let (mut a, mut b, mut cloud) = (Device::new("a", 10), Device::new("b", 500), BTreeMap::new());
        let f = a.add(BAR, 0, "Folder", None);
        a.add(f, 0, "satu", Some("https://1/"));
        a.add(f, 1, "dua", Some("https://2/"));
        a.sync(&mut cloud, 1);
        b.sync(&mut cloud, 2);
        assert_eq!(titles(&b), ["Folder", "satu", "dua"]);

        // A menghapus folder saat B menambah isi: isi baru B tidak boleh hilang.
        a.remove_tree(f);
        let bf = b.kids[&BAR][0];
        b.add(bf, 0, "baru", Some("https://3/"));
        a.sync(&mut cloud, 10);
        b.sync(&mut cloud, 11);
        a.sync(&mut cloud, 12);
        assert_eq!(titles(&a), ["baru"]);
        assert_eq!(a.view(), b.view());
    }

    #[test]
    fn opposite_folder_moves_do_not_lose_anything() {
        let (mut a, mut b, mut cloud) = (Device::new("a", 10), Device::new("b", 500), BTreeMap::new());
        let x = a.add(BAR, 0, "X", None);
        let y = a.add(BAR, 1, "Y", None);
        a.add(x, 0, "isi", Some("https://1/"));
        a.sync(&mut cloud, 1);
        b.sync(&mut cloud, 2);
        a.move_to(x, y, 0);
        let (bx, by) = (b.kids[&BAR][0], b.kids[&BAR][1]);
        b.move_to(by, bx, 0);
        let mut apart = cloud.clone();
        a.sync(&mut cloud, 10);
        b.sync(&mut apart, 10);
        cloud.insert("b".into(), apart["b"].clone());
        for t in 11..14 {
            a.sync(&mut cloud, t);
            b.sync(&mut cloud, t);
        }
        let mut all = titles(&a);
        all.sort();
        assert_eq!(all, ["X", "Y", "isi"]);
        assert_eq!(a.view(), b.view());
    }

    /// Tiga perangkat, ribuan tindakan acak, sinkronisasi tidak beraturan:
    /// setelah tenang semuanya harus identik.
    #[test]
    fn random_histories_converge() {
        for seed in 1..=300u64 {
            let mut x = seed.wrapping_mul(0x9E37_79B9_7F4A_7C15);
            let mut rnd = |n: usize| {
                x ^= x << 13;
                x ^= x >> 7;
                x ^= x << 17;
                (x % n as u64) as usize
            };
            let mut cloud = BTreeMap::new();
            let mut devices = [Device::new("a", 10), Device::new("b", 5000), Device::new("c", 9000)];
            let mut now = 0;
            for _ in 0..60 {
                now += rnd(3) as u64;
                let d = &mut devices[rnd(3)];
                let folders: Vec<u32> = d.snapshot().iter().filter(|n| n.url.is_none()).map(|n| n.id.parse().unwrap()).collect();
                let ids: Vec<u32> = d.nodes.keys().copied().collect();
                let parent = folders[rnd(folders.len())];
                match rnd(8) {
                    0 | 1 => {
                        let n = rnd(5).to_string();
                        d.add(parent, rnd(4), &n, Some(&format!("https://{n}/")));
                    }
                    2 => {
                        d.add(parent, rnd(4), &format!("F{}", rnd(3)), None);
                    }
                    3 if !ids.is_empty() => d.remove_tree(ids[rnd(ids.len())]),
                    4 if !ids.is_empty() => d.nodes.get_mut(&ids[rnd(ids.len())]).unwrap().1 = format!("r{}", rnd(9)),
                    5 if !ids.is_empty() => {
                        let id = ids[rnd(ids.len())];
                        let mut up = parent;
                        while up != id && d.nodes.contains_key(&up) {
                            up = d.nodes[&up].0;
                        }
                        if up != id {
                            d.move_to(id, parent, rnd(4));
                        }
                    }
                    _ => d.sync(&mut cloud, now),
                }
            }
            for _ in 0..4 {
                for d in &mut devices {
                    d.sync(&mut cloud, now);
                }
            }
            assert_eq!(devices[0].view(), devices[1].view(), "seed {seed}");
            assert_eq!(devices[0].view(), devices[2].view(), "seed {seed}");
            let before = cloud.clone();
            for d in &mut devices {
                d.sync(&mut cloud, now + 99);
            }
            assert!(before == cloud, "seed {seed}: masih berubah tanpa tindakan pengguna");
        }
    }
}
