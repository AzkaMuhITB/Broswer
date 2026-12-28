# Broswer

Browser desktop Rust di atas Chromium (lewat CEF). Nama kode: **Lincah**.

Status: Fase 2A, aplikasi uji kelayakan. **Belum untuk pemakaian harian.**

- `crates/chromium-integration`: satu-satunya kode yang menyentuh CEF.
- `crates/lincah`: titik masuk aplikasi dan konfigurasi.
- `packaging/package.ps1`: menyusun folder aplikasi Windows.
- `tests/gate2a/gate.py`: uji sandbox, codec, Web Store, popup, dan RAM.

Build dan uji berjalan di GitHub Actions (`Gate 2A`). Di Windows lokal:

```powershell
$env:CEF_PATH = "$PWD\.cef"
cargo build --release -p lincah --lib
$cef = (Get-ChildItem .cef -Recurse -Filter libcef.dll | Select-Object -First 1).DirectoryName
./packaging/package.ps1 -CefDir $cef
dist\Lincah\lincah.exe
```

Perlu Rust, Visual Studio Build Tools (C++), CMake, dan Ninja.
