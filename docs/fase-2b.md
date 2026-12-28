# Fase 2B: manajer memori dan sinkronisasi

## Bentuk dasar

CEF tidak punya fungsi untuk melepas tab atau membaca bookmark. API ekstensi Chromium punya keduanya, jadi Broswer membawa satu ekstensi pendamping (`companion/`) yang hanya menjadi perantara. Keputusan dan data ada di Rust.

```
companion/ (chrome.tabs, chrome.bookmarks)
   │  fetch https://broswer.internal/…   dijawab di dalam proses, tanpa port, tanpa jaringan
   ▼
chromium-integration/bridge.rs ──► broswer/services.rs ──► memory-manager   (keputusan)
                                                     └──► browser-sync     (gabung, enkripsi, simpan)
```

- Handler dipasang lewat request context bersama, karena context global CEF tidak menerimanya.
- Asal permintaan diperiksa dari `request_initiator` yang diisi Chromium. Selain ID ekstensi pendamping dijawab 403.
- Pelepasan tab yang sudah dilakukan Memory Saver bawaan tetap berjalan. Manajer Broswer menambah aturan yang lebih cepat di atasnya.

## Manajer memori

Aktif bawaan dan bisa diubah di halaman pengaturan Broswer (tombol Broswer di toolbar). `--memory-manager=<tab hidup>,<detik menganggur>` hanya untuk pengujian.

Pada pembukaan pertama, Memory Saver Chromium dan Energy Saver selama baterai dipakai juga dinyalakan. Setelah itu pilihan pengguna di `chrome://settings/performance` tidak ditimpa.

| Aturan | Bawaan | RAM tersedia di bawah 15% |
|---|---|---|
| Tab latar yang selalu hidup | 4 | 1 |
| Menganggur minimal | 5 menit | 30 detik |

Tidak pernah dilepas: tab aktif, tab bersuara, tab yang di-pin, tab dengan isian, halaman internal, dan tab incognito.

`chrome.tabs.discard` tidak melindungi formulir; tab yang sudah diisi ikut dilepas. Karena itu `dirty.js` menandai tab saat pengguna mengetik. Yang dikirim hanya fakta bahwa ada isian.

Belum ditangani, untuk 3B:

- Panggilan video saat semua peserta diam (tab tidak terhitung bersuara), kecuali situsnya ada di daftar yang selalu hidup.
- Unduhan yang dibuat oleh skrip halaman.

## Sinkronisasi

Google membatasi Chrome Sync untuk Chrome sejak 15 Maret 2021, jadi Broswer tidak memakai akun Google. Pengguna memilih folder yang sudah disinkronkan layanan lain (OneDrive, Google Drive, Syncthing) dan satu kata sandi. Tidak ada server Broswer.

- Tiap perangkat hanya menulis berkasnya sendiri, `<id>.broswersync`, jadi tidak ada konflik tulis.
- Isi berkas dienkripsi dengan XChaCha20-Poly1305. Kuncinya diturunkan dari kata sandi dengan Argon2id. Layanan cloud hanya melihat ukuran, waktu ubah, dan jumlah perangkat.
- Kata sandi disimpan di perangkat dengan DPAPI Windows.
- Perubahan terbaru menang per bookmark. Isi baru di folder yang dihapus perangkat lain dipindah ke "Other bookmarks", tidak hilang.
- Sinkron berjalan saat startup, 3 detik setelah bookmark berubah, dan tiap 5 menit.
- Sebelum sinkron pertama dan sebelum penghapusan besar, cadangan bookmark ditulis ke `Broswer Sync/` di profil.

| Data | Status |
|---|---|
| Bookmark | Ya |
| Tab terbuka di perangkat lain | Ya, sebagai daftar tautan |
| Daftar bacaan | Ya |
| Pengaturan tampilan, bahasa, beranda, unduhan | Ya, sesuai `SHARED_PREFS`. Setelan keamanan dan privasi sengaja tidak ikut |
| Riwayat | Belum. API ekstensi tidak bisa menulis waktu kunjungan yang asli |
| Daftar ekstensi | Ya, sebagai tautan pemasangan ke Web Store |
| Kata sandi situs | Tidak. API-nya tidak ada; pakai ekstensi pengelola kata sandi |
| Ponsel | Tidak ada aplikasi Broswer di ponsel |

Batasan: jam perangkat yang meleset jauh bisa membuat perubahan yang salah menang bila dua perangkat mengubah bookmark yang sama. Kata sandi yang lupa tidak bisa dipulihkan.

Perangkat yang baru bergabung mengikuti pengaturan yang sudah ada, bukan menimpanya dengan nilai bawaan. Pengaturan dibaca dan ditulis lewat API preferensi CEF.

## Mode Lite

Mati secara bawaan. Situs tetap dimuat langsung dari server aslinya; tidak ada server perantara, karena perantara bisa membaca halaman dan login pengguna. Di browser, `companion/lite.js` memblokir domain iklan dan pelacak dari daftar pendek yang ditulis sendiri, dan mengirim `Save-Data: on` supaya situs yang mendukung mengirim gambar lebih kecil. `lite-page.js` dan `lite-page.css` menahan video otomatis dan animasi. Situs yang rusak bisa dikecualikan lewat klik kanan. Daftarnya jauh lebih pendek daripada daftar uBlock Origin.

## Impor dari Chrome

Tombol di halaman pengaturan menyalin bookmark dari profil Chrome di komputer yang sama (`Bookmarks` dan `AccountBookmarks`) dan menampilkan ekstensi Web Store yang belum terpasang. Sekali jalan, bukan sinkronisasi. Bookmark dengan judul dan alamat sama di folder yang sama dilewati, jadi impor bisa diulang. Kata sandi dan riwayat tidak dibaca. Kodenya di `crates/broswer/src/import.rs`.

## Pengujian

- `cargo test`: 300 riwayat acak pada tiga perangkat harus berakhir identik.
- `tests/gate2b/gate.py`: aplikasi asli di Windows, yaitu penolakan akses dari halaman web, sinkron dua profil, dan 20 tab sebelum dan sesudah dilepas.

## Hasil di Windows (28 Desember 2026)

Commit `80d9227`, [run 52227368851](https://github.com/AzkaMuhITB/Broswer/actions/runs/52227368851). Sinkronisasi, jembatan, dan pelepasan tab lulus.

Uji 20 tab memakai batas yang dipendekkan (`--memory-manager=4,20`): 15 tab dilepas, tab berisi isian tetap hidup, dan tab yang dilepas termuat lagi saat dibuka.

| Keadaan | USS | Commit |
|---|---|---|
| Broswer, 12 detik setelah 20 tab dibuka | 1.208 MB | 1.428 MB |
| Broswer, didiamkan ±110 detik, tidak ada tab dilepas (3 run sebelumnya) | 891-901 MB | 1.123-1.151 MB |
| Broswer, didiamkan ±110 detik, 15 tab dilepas | 427 MB | 480 MB |
| Chrome 159, 12 detik setelah 20 tab dibuka | 1.267 MB | 1.512 MB |

Pembanding yang adil adalah baris kedua: RAM turun sendiri saat browser didiamkan. Penghematan dari pelepasan tab sekitar 52%. Chrome belum diukur setelah didiamkan atau dengan Memory Saver-nya sudah bekerja, jadi angka 427 dan 1.267 tidak boleh dibandingkan langsung. Halamannya halaman uji lokal, sekali ukur.

Jebakan binding `cef`: `on_before_resource_load` bawaannya CANCEL. Setiap `ResourceRequestHandler` harus menimpanya dengan `ReturnValue::CONTINUE`.

## Dibanding Chrome setelah didiamkan (28 Desember 2026)

[Run 52236121194](https://github.com/AzkaMuhITB/Broswer/actions/runs/52236121194), `tests/banding/banding.py`: tiga ulangan di mesin CI terpisah (RAM 16 GB), semua browser bergantian di mesin yang sama, nilai bawaan, didiamkan 8 menit. Angka median USS.

| | Broswer | Chrome 159 bawaan | Chrome 159, Memory Saver paling agresif |
|---|---|---|---|
| 20 tab, baru dibuka | 1.162 MB | 1.226 MB | 1.220 MB |
| 20 tab, didiamkan | 196 MB | 303 MB | 292 MB |
| 50 tab, baru dibuka | 2.385 MB | 2.394 MB | 2.392 MB |
| 50 tab, didiamkan | 243 MB | 583 MB | 592 MB |
| CPU selama diam, 20 / 50 tab | 2,4 / 4,1 detik | 3,6 / 5,7 detik | 3,9 / 6,0 detik |
| CPU menit terakhir, 20 / 50 tab | 0,30 / 0,25 detik | 0,03 / 0,30 detik | 0,09 / 0,09 detik |

Batas pembacaannya:

- USS turun di semua browser saat didiamkan karena Windows memindahkan memori keluar dari RAM. Memori yang benar-benar dipesan (commit) 50 tab: Broswer 482 MB, Chrome sekitar 2.430 MB.
- Memory Saver Chrome belum melepas tab dalam 8 menit, jadi untuk waktu diam berjam-jam selisihnya bisa jauh lebih kecil.
- Tab yang dilepas harus dimuat ulang saat dibuka. Halamannya halaman uji lokal, bukan situs sungguhan.
- CPU bukan pengukuran baterai. Pada menit terakhir Broswer lebih boros dari Chrome hemat karena manajer memori bangun tiap menit; setelah run ini jaraknya dibuat 5 menit bila tidak ada tab yang menunggu.

## Sinkronisasi lokal bawaan Chromium: tidak dipakai

Secara teknis berfungsi di Chromium 158: bookmark, kata sandi situs, dan satu setelan berpindah antar profil ([run 52229829157](https://github.com/AzkaMuhITB/Broswer/actions/runs/52229829157)). Namun fitur ini [dihapus mulai Chromium 161](https://github.com/chromium/chromium/blob/main/components/policy/resources/templates/policy_definitions/Miscellaneous/RoamingProfileSupportEnabled.yaml). Memakainya berarti nanti harus memilih antara sinkronisasi dan pembaruan keamanan. Isinya, termasuk kata sandi, juga hanya dienkripsi dengan kunci di berkas yang sama.
