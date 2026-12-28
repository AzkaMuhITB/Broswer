# Fase 2B: manajer memori dan sinkronisasi

## Bentuk dasar

CEF tidak punya fungsi untuk melepas tab atau membaca bookmark. API ekstensi Chromium punya keduanya, jadi Lincah membawa satu ekstensi pendamping (`companion/`) yang hanya menjadi perantara. Keputusan dan data ada di Rust.

```
companion/ (chrome.tabs, chrome.bookmarks)
   │  fetch https://lincah.internal/…   dijawab di dalam proses, tanpa port, tanpa jaringan
   ▼
chromium-integration/bridge.rs ──► lincah/services.rs ──► memory-manager   (keputusan)
                                                     └──► browser-sync     (gabung, enkripsi, simpan)
```

- Handler dipasang lewat request context bersama, karena context global CEF tidak menerimanya.
- Asal permintaan diperiksa dari `request_initiator` yang diisi Chromium. Selain ID ekstensi pendamping dijawab 403.
- Pelepasan tab yang sudah dilakukan Memory Saver bawaan tetap berjalan. Manajer Lincah menambah aturan yang lebih cepat di atasnya.

## Manajer memori

Masih percobaan dan mati secara bawaan. Nyalakan dengan `--memory-manager`, atau `--memory-manager=<tab hidup>,<detik menganggur>`.

| Aturan | Bawaan | RAM tersedia di bawah 15% |
|---|---|---|
| Tab latar yang selalu hidup | 4 | 1 |
| Menganggur minimal | 5 menit | 30 detik |

Tidak pernah dilepas: tab aktif, tab bersuara, tab yang di-pin, tab dengan isian, halaman internal, dan tab incognito.

`chrome.tabs.discard` tidak melindungi formulir; tab yang sudah diisi ikut dilepas. Karena itu `dirty.js` menandai tab saat pengguna mengetik. Yang dikirim hanya fakta bahwa ada isian.

Belum ditangani, untuk 3B:

- Panggilan video saat semua peserta diam (tab tidak terhitung bersuara).
- Unduhan yang dibuat oleh skrip halaman.
- Daftar situs yang selalu hidup, dan pengaturan di UI.
- Membekukan (bukan melepas) tab untuk menghemat baterai.

## Sinkronisasi

Google membatasi Chrome Sync untuk Chrome sejak 15 Maret 2021, jadi Lincah tidak memakai akun Google. Pengguna memilih folder yang sudah disinkronkan layanan lain (OneDrive, Google Drive, Syncthing) dan satu kata sandi. Tidak ada server Lincah.

- Tiap perangkat hanya menulis berkasnya sendiri, `<id>.lincahsync`, jadi tidak ada konflik tulis.
- Isi berkas dienkripsi dengan XChaCha20-Poly1305. Kuncinya diturunkan dari kata sandi dengan Argon2id. Layanan cloud hanya melihat ukuran, waktu ubah, dan jumlah perangkat.
- Kata sandi disimpan di perangkat dengan DPAPI Windows.
- Perubahan terbaru menang per bookmark. Isi baru di folder yang dihapus perangkat lain dipindah ke "Other bookmarks", tidak hilang.
- Sinkron berjalan saat startup, 3 detik setelah bookmark berubah, dan tiap 5 menit.
- Sebelum sinkron pertama dan sebelum penghapusan besar, cadangan bookmark ditulis ke `Lincah Sync/` di profil.

| Data | Status |
|---|---|
| Bookmark | Ya |
| Tab terbuka di perangkat lain | Ya, sebagai daftar tautan |
| Riwayat | Belum. API ekstensi tidak bisa menulis waktu kunjungan yang asli |
| Daftar ekstensi | Belum. Bisa ditampilkan, tetapi pemasangan tetap harus lewat Web Store |
| Kata sandi situs | Tidak. API-nya tidak ada; pakai ekstensi pengelola kata sandi |
| Ponsel | Tidak ada aplikasi Lincah di ponsel |

Batasan: jam perangkat yang meleset jauh bisa membuat perubahan yang salah menang bila dua perangkat mengubah bookmark yang sama. Kata sandi yang lupa tidak bisa dipulihkan.

## Pengujian

- `cargo test`: 300 riwayat acak pada tiga perangkat harus berakhir identik.
- `tests/gate2b/gate.py`: aplikasi asli di Windows, yaitu penolakan akses dari halaman web, sinkron dua profil, dan 20 tab sebelum dan sesudah dilepas.

## Hasil di Windows (28 Desember 2026)

Commit `80d9227`, [run 52227368851](https://github.com/AzkaMuhITB/Broswer/actions/runs/52227368851). Sinkronisasi, jembatan, dan pelepasan tab lulus.

Uji 20 tab memakai batas yang dipendekkan (`--memory-manager=4,20`): 15 tab dilepas, tab berisi isian tetap hidup, dan tab yang dilepas termuat lagi saat dibuka.

| Keadaan | USS | Commit |
|---|---|---|
| Lincah, 12 detik setelah 20 tab dibuka | 1.208 MB | 1.428 MB |
| Lincah, didiamkan ±110 detik, tidak ada tab dilepas (3 run sebelumnya) | 891-901 MB | 1.123-1.151 MB |
| Lincah, didiamkan ±110 detik, 15 tab dilepas | 427 MB | 480 MB |
| Chrome 159, 12 detik setelah 20 tab dibuka | 1.267 MB | 1.512 MB |

Pembanding yang adil adalah baris kedua: RAM turun sendiri saat browser didiamkan. Penghematan dari pelepasan tab sekitar 52%. Chrome belum diukur setelah didiamkan atau dengan Memory Saver-nya sudah bekerja, jadi angka 427 dan 1.267 tidak boleh dibandingkan langsung. Halamannya halaman uji lokal, sekali ukur.

Jebakan binding `cef`: `on_before_resource_load` bawaannya CANCEL. Setiap `ResourceRequestHandler` harus menimpanya dengan `ReturnValue::CONTINUE`.

## Sinkronisasi lokal bawaan Chromium: layak

Diuji 28 Desember 2026 di Windows, [run 52229829157](https://github.com/AzkaMuhITB/Broswer/actions/runs/52229829157), dengan `--enable-local-sync-backend --local-sync-backend-dir=<folder>`. Ini jalur di balik kebijakan resmi `RoamingProfileSupportEnabled`, tanpa akun atau server Google.

Dua profil Lincah yang dibuka **bergantian** dengan folder sama: bookmark, kata sandi situs, dan satu setelan (bilah bookmark) sampai di profil kedua. Hasil Chrome 159 sama. Ekstensi, riwayat, isian otomatis, dan tab belum diuji.

Yang harus diselesaikan sebelum dipakai:

- Semua data ada di satu berkas, `Default/profile.pb`. Dua PC yang menulis lewat folder cloud bisa saling menimpa, jadi berkas itu tidak boleh ditaruh langsung di folder cloud.
- `profile.pb` memakai enkripsi keystore tanpa kata sandi pengguna. Anggap isinya terbuka bagi siapa pun yang memegang berkasnya.
- Rancangan: `profile.pb` tetap lokal; Rust menggabungkan entitas dari perangkat lain saat browser tertutup, lalu menulis salinan terenkripsi per perangkat ke folder cloud seperti `browser-sync` sekarang. Akibatnya data selain bookmark baru masuk saat Lincah dibuka ulang.
