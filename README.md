# Broswer

Browser desktop Rust di atas Chromium (lewat CEF). Sebelumnya bernama kode Lincah.

Status: Fase 3B, aplikasi uji. **Belum untuk pemakaian harian.**

- `crates/chromium-integration`: satu-satunya kode yang menyentuh CEF.
- `crates/broswer`: titik masuk aplikasi, pengaturan, dan layanan untuk ekstensi pendamping.
- `crates/browser-sync`: sinkronisasi terenkripsi lewat folder cloud.
- `crates/memory-manager`: memilih tab yang dilepas dari RAM.
- `companion`: ekstensi pendamping, termasuk halaman pengaturan Broswer.
- `packaging/package.ps1`: menyusun folder aplikasi Windows.
- `tests/gate2a/gate.py`: uji sandbox, codec, Web Store, popup, dan RAM.
- `tests/gate2b/gate.py`: uji jembatan, sinkronisasi, dan pelepasan tab.
- `tests/banding/banding.py`: RAM dan CPU dibanding Chrome setelah didiamkan.

Build dan uji berjalan di GitHub Actions (`Gate Windows`). Di Windows lokal:

```powershell
$env:CEF_PATH = "$PWD\.cef"
cargo build --release -p broswer --lib
$cef = (Get-ChildItem .cef -Recurse -Filter libcef.dll | Select-Object -First 1).DirectoryName
./packaging/package.ps1 -CefDir $cef
dist\Broswer\broswer.exe
```

Perlu Rust, Visual Studio Build Tools (C++), CMake, dan Ninja.
