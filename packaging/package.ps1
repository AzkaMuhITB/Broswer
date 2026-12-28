# Menyusun folder aplikasi siap jalan: dist/Broswer
# CefDir adalah folder distribusi CEF; bawaannya versi di mesin.json.
# Build adalah angka keempat versi. Pembaruan otomatis hanya naik ke angka lebih besar.
param([string]$CefDir, [string]$Out = "dist/Broswer", [int]$Build = 0)
$ErrorActionPreference = "Stop"
if (-not $CefDir) { $CefDir = & "$PSScriptRoot/mesin.ps1" }

# Kode kita memakai API CEF versi ini (CEF_API_VERSION_LAST di crate `cef`).
$api = 15800
$supported = Get-Content "$CefDir/include/cef_api_versions.h" -Raw
if ($supported -notmatch 'CEF_API_VERSION_MIN\s+CEF_API_VERSION_(\d+)' -or [int]$Matches[1] -gt $api -or $supported -notmatch "CEF_API_VERSION_$api\b") {
  throw "mesin ini tidak mendukung API CEF $api"
}
if (Test-Path $Out) { Remove-Item -Recurse -Force $Out }
New-Item -ItemType Directory -Force "$Out/locales" | Out-Null
Get-ChildItem "$CefDir/Release", "$CefDir/Resources", "$CefDir/CREDITS.html" -File |
  Where-Object { $_.Extension -in ".dll", ".pak", ".bin", ".dat" -or $_.Name -in "vk_swiftshader_icd.json", "CREDITS.html" } |
  Copy-Item -Destination $Out
Copy-Item "$CefDir/Resources/locales/*.pak" "$Out/locales"
Copy-Item "$CefDir/Release/bootstrap.exe" "$Out/broswer.exe"

# Nama dan ikon sendiri, supaya terpisah dari Chrome di Task Manager dan taskbar.
$version = [regex]::Match((Get-Content Cargo.toml -Raw), '(?m)^version = "(\d+)\.(\d+)\.(\d+)"')
if (-not $version.Success) { throw "versi tidak ditemukan di Cargo.toml" }
$numbers = @($version.Groups[1..3].Value) + $Build
$rc = Get-ChildItem "${env:ProgramFiles(x86)}/Windows Kits/10/bin/*/x64/rc.exe" | Sort-Object FullName | Select-Object -Last 1
if (-not $rc) { throw "rc.exe (Windows SDK) tidak ditemukan" }
$include = "${env:ProgramFiles(x86)}/Windows Kits/10/Include/$($rc.Directory.Parent.Name)"
$res = "target/release/broswer.res"
"#define BROSWER_VERSI $($numbers -join ',')`r`n#define BROSWER_VERSI_TEKS `"$($numbers -join '.')`"`r`n" |
  Set-Content target/release/broswer-versi.h -Encoding ascii
& $rc.FullName /nologo /i "$include/um" /i "$include/shared" /i target/release /fo $res packaging/broswer.rc
if ($LASTEXITCODE) { throw "rc.exe gagal" }
Add-Type -Path packaging/Resources.cs
[Resources]::Apply((Resolve-Path "$Out/broswer.exe"), (Resolve-Path $res))
$info = (Get-Item "$Out/broswer.exe").VersionInfo
if ($info.FileDescription -ne "Broswer") { throw "identitas broswer.exe tidak terpasang: $($info.FileDescription)" }
"Identitas: $($info.FileDescription) $($info.ProductVersion)"

Copy-Item "target/release/broswer.dll" "$Out/broswer.dll"
Copy-Item "companion" "$Out/companion" -Recurse
# Chromium menyimpan service worker per alamat dan tidak memuat ulang isinya
# walau nomor versi ekstensinya naik. Nama yang mengikuti isi memaksanya diganti.
$scripts = Get-ChildItem "$Out/companion" -Filter *.js | Sort-Object Name | Get-FileHash -Algorithm SHA256
$bytes = [Text.Encoding]::ASCII.GetBytes(($scripts.Hash -join ""))
$hash = [Convert]::ToHexString([Security.Cryptography.SHA256]::HashData($bytes)).Substring(0, 12).ToLower()
Rename-Item "$Out/companion/background.js" "background-$hash.js"
$manifest = Get-Content "$Out/companion/manifest.json" -Raw
if (-not $manifest.Contains('"background.js"')) { throw "service worker tidak ditemukan di manifest pendamping" }
$manifest = $manifest.Replace('"background.js"', "`"background-$hash.js`"") -replace '"version": "[^"]*"', "`"version`": `"$($numbers -join '.')`""
Set-Content "$Out/companion/manifest.json" $manifest -NoNewline -Encoding utf8NoBOM
Copy-Item "packaging/broswer.exe.manifest" "$Out/broswer.exe.manifest"
Copy-Item "packaging/CEF-LICENSE.txt" "$Out/CEF-LICENSE.txt"
foreach ($f in "libcef.dll", "resources.pak", "icudtl.dat", "CREDITS.html", "CEF-LICENSE.txt", "companion/manifest.json") {
  if (-not (Test-Path "$Out/$f")) { throw "berkas CEF hilang: $f" }
}
"Paket: {0:N0} MB, {1} berkas" -f ((Get-ChildItem $Out -Recurse -File | Measure-Object Length -Sum).Sum / 1MB), (Get-ChildItem $Out -Recurse -File).Count
