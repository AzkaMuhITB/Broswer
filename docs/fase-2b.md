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

[Run 52261745655](https://github.com/AzkaMuhITB/Broswer/actions/runs/52261745655), `tests/banding/lite.py`: satu situs per browser, profil baru, 25 detik setelah dibuka, tiga ulangan, median USS seluruh Broswer. Tanpa login.

| Situs | Biasa | Mode Lite |
|---|---|---|
| liputan6.com | 1.488 MB | 385 MB |
| detik.com | 1.201 MB | 673 MB (dua ulangan) |
| tribunnews.com | 999 MB | 429 MB |
| kompas.com | 882 MB | 572 MB |
| theguardian.com | 722 MB | 429 MB |
| edition.cnn.com | 473 MB | 463 MB |
| Google, hasil pencarian | 353 MB | 315 MB |
| Wikipedia | 354 MB | 363 MB |
| instagram.com, halaman login | 316 MB | 319 MB |
| x.com, halaman login | 381 MB | 388 MB |
| open.spotify.com | 547 MB | 586 MB |
| youtube.com | 555 MB | 563 MB |

`companion/youtube.js` bisa membatasi kualitas video YouTube ke 480p atau 720p. Itu baru diuji dengan halaman tiruan, belum di YouTube asli.

YouTube menolak memutar video di mesin CI ("Sign in to confirm you're not a bot"), jadi angkanya bukan angka saat menonton. Di Spotify, `requestMediaKeySystemAccess('com.widevine.alpha')` ditolak dan AAC tidak didukung: lagunya tidak bisa diputar.

## Profil tambahan

CEF hanya memanggil handler jembatan untuk profil yang punya context dengan handler. Dulu hanya profil "Default" yang punya, sehingga di profil lain sinkronisasi, manajer memori, mode Lite, dan impor mati. Sekarang `chromium-integration/src/profiles.rs` menyambungkan tiap profil saat jendela pertamanya terbuka dan melepasnya saat jendela terakhirnya tertutup. Keadaan sinkronisasi terpisah per profil; setelan hemat RAM dan mode Lite berlaku untuk semua profil. Broswer mulai di profil yang terakhir dipakai.

## Service worker lama setelah pembaruan

Chromium menyimpan service worker ekstensi per alamat. Pada profil yang pernah memakai versi lama, `background.js` yang lama tetap berjalan walau berkas dan nomor versinya sudah baru, sehingga impor, mode Lite, dan perbaikan manajer memori tidak pernah aktif. `packaging/package.ps1` sekarang menamai berkasnya menurut isinya (`background-<hash>.js`). Service worker baru juga memanggil `skipWaiting()`; tanpa itu ia antre selama halaman pengaturan terbuka, dan semua pesan macet sampai browser dibuka ulang. Dijaga oleh gate `pembaruan`.

## Impor dari Chrome

Ekstensi yang dicentang ditulis ke preferensi profil `extensions.install.initiallist`, yaitu daftar pemasangan awal milik Chromium 160. Chromium mengunduhnya dari Web Store, dan memasangnya dalam keadaan nonaktif. Pengaktifan lewat `chrome.management.setEnabled` tidak memunculkan dialog izin Chromium, jadi halaman pengaturan menampilkan izinnya (`getPermissionWarningsById`) di samping tombol Aktifkan. Jalur registri tidak dipakai karena kuncinya sama dengan milik Chrome asli. ID tidak pernah dihapus dari daftar, karena Chromium akan mencopot ekstensinya. Dijaga oleh gate `impor_ekstensi`.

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

[Run 52250441003](https://github.com/AzkaMuhITB/Broswer/actions/runs/52250441003), `tests/banding/banding.py`: tiga ulangan di mesin CI terpisah (RAM 16 GB), semua browser bergantian di mesin yang sama, didiamkan 8 menit. Mesin Broswer Chromium 160 beta. Angka median USS.

| | Broswer bawaan | Broswer Hemat maksimal | Chrome 159 bawaan | Chrome 159, Memory Saver paling agresif |
|---|---|---|---|---|
| 5 tab, baru dibuka | 379 MB | 371 MB | 471 MB | 474 MB |
| 5 tab, didiamkan | 130 MB | 105 MB | 143 MB | 152 MB |
| 20 tab, baru dibuka | 1.015 MB | 1.002 MB | 1.217 MB | 1.197 MB |
| 20 tab, didiamkan | 159 MB | 120 MB | 289 MB | 308 MB |
| 50 tab, baru dibuka | 2.161 MB | 2.147 MB | 2.395 MB | 2.396 MB |
| 50 tab, didiamkan | 177 MB | 147 MB | 576 MB | 616 MB |
| CPU selama diam, 5 / 20 / 50 tab | 2,5 / 2,5 / 3,2 detik | 1,9 / 2,1 / 2,6 detik | 2,9 / 4,1 / 5,8 detik | 2,8 / 4,1 / 5,6 detik |
| CPU menit terakhir, 5 / 20 / 50 tab | 0,20 / 0,08 / 0,11 detik | 0,17 / 0,16 / 0,17 detik | 0,12 / 0,06 / 0,09 detik | 0,05 / 0,06 / 0,08 detik |

Batas pembacaannya:

- USS turun di semua browser saat didiamkan karena Windows memindahkan memori keluar dari RAM. Memori yang benar-benar dipesan (commit) 50 tab: Broswer 425 MB, Hemat maksimal 282 MB, Chrome sekitar 2.440 MB.
- Memory Saver Chrome belum melepas tab dalam 8 menit, jadi untuk waktu diam berjam-jam selisihnya bisa jauh lebih kecil.
- Tab yang dilepas harus dimuat ulang saat dibuka. Halamannya halaman uji lokal, bukan situs sungguhan.
- CPU bukan pengukuran baterai. Pada menit terakhir Broswer lebih boros dari Chrome hemat karena manajer memori bangun tiap menit; setelah run ini jaraknya dibuat 5 menit bila tidak ada tab yang menunggu.

## Sinkronisasi lokal bawaan Chromium: tidak dipakai

Secara teknis berfungsi di Chromium 158: bookmark, kata sandi situs, dan satu setelan berpindah antar profil ([run 52229829157](https://github.com/AzkaMuhITB/Broswer/actions/runs/52229829157)). Namun fitur ini [dihapus mulai Chromium 161](https://github.com/chromium/chromium/blob/main/components/policy/resources/templates/policy_definitions/Miscellaneous/RoamingProfileSupportEnabled.yaml). Memakainya berarti nanti harus memilih antara sinkronisasi dan pembaruan keamanan. Isinya, termasuk kata sandi, juga hanya dienkripsi dengan kunci di berkas yang sama.

## Pembaruan otomatis

- Broswer memeriksa `releases/latest/download/pembaruan.txt` 1 menit setelah dibuka, lalu tiap 6 jam. Baris pertamanya tanda tangan ECDSA P-256 atas baris kedua, yaitu versi, ukuran, dan SHA-256 paket. Pemeriksaannya memakai CNG bawaan Windows, jadi tanpa dependency baru.
- Kunci publik ada di `packaging/kunci-publik.txt`. Kunci rahasianya hanya di secret GitHub `PEMBARUAN_KUNCI`, dibuat dan dipasang oleh pemilik. Kalau hilang, kunci baru harus dipasang di kode dan semua laptop mengunduh manual sekali.
- Paket diekstrak ke `.pembaruan/siap` di folder aplikasi, lalu ditukar sebelum Chromium dimuat dan hanya bila tidak ada Broswer lain yang berjalan dari folder itu. Kalau versi baru tidak sampai membuka jendela, versi lama dipulihkan saat dibuka lagi dan versi itu tidak diunduh ulang.
- Batasnya: kalau `broswer.exe` atau `broswer.dll` versi baru sendiri tidak bisa dimuat, kode pemulihan juga tidak berjalan. Karena itu rilis hanya dibuat setelah semua gate lulus.
- Merilis: commit dengan `[rilis]` di pesannya. Angka keempat versi adalah nomor run, jadi selalu naik.
- Dijaga oleh gate `pembaruan_otomatis`.

## Sinkronisasi kata sandi

- Hanya atas permintaan, lewat tombol di halaman pengaturan. Chromium memberikan isi kata sandi hanya ke halaman Pengelola Sandi, setelah pengguna menjawab dialog Windows (PIN, sidik jari, atau kata sandi akun). Persetujuan itu tidak dilewati.
- Broswer menjalankan skripnya di halaman itu dari dalam proses browser (`run_in_page`). Ekstensi pendamping hanya menerima jumlah yang berubah, tidak pernah isinya.
- Di folder cloud, isinya ada di berkas `.broswersandi` tersendiri dengan enkripsi yang sama seperti `.broswersync`. Di laptop, keadaannya disimpan di `sandi.dat` yang dilindungi DPAPI.
- Perubahan terakhir yang menang, dan penghapusan ikut disinkronkan. Kalau laptop yang baru bergabung punya kata sandi berbeda untuk situs dan nama pengguna yang sama, yang dipakai adalah yang sudah ada di folder.
- Kalau semua kata sandi di satu laptop tiba-tiba hilang, putarannya dibatalkan supaya tidak menghapus yang di laptop lain.
- Tidak ikut: passkey, kata sandi aplikasi Android, login HTTP, dan login lewat akun lain (federasi).
- Dijaga oleh gate `sandi`, yang menjawab dialog Windows asli.
