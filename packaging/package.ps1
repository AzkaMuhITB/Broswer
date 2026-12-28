# Menyusun folder aplikasi siap jalan: dist/Broswer
param([Parameter(Mandatory)][string]$CefDir, [string]$Out = "dist/Broswer")
$ErrorActionPreference = "Stop"
if (Test-Path $Out) { Remove-Item -Recurse -Force $Out }
New-Item -ItemType Directory -Force "$Out/locales" | Out-Null
Get-ChildItem $CefDir -File |
  Where-Object { $_.Extension -in ".dll", ".pak", ".bin", ".dat" -or $_.Name -in "vk_swiftshader_icd.json", "CREDITS.html" } |
  Copy-Item -Destination $Out
Copy-Item "$CefDir/locales/*.pak" "$Out/locales"
Copy-Item "$CefDir/bootstrap.exe" "$Out/broswer.exe"

# Nama dan ikon sendiri, supaya terpisah dari Chrome di Task Manager dan taskbar.
$version = [regex]::Match((Get-Content Cargo.toml -Raw), '(?m)^version = "(\d+)\.(\d+)\.(\d+)"')
if (-not $version.Success) { throw "versi tidak ditemukan di Cargo.toml" }
$numbers = $version.Groups[1..3].Value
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
Copy-Item "packaging/broswer.exe.manifest" "$Out/broswer.exe.manifest"
Copy-Item "packaging/CEF-LICENSE.txt" "$Out/CEF-LICENSE.txt"
foreach ($f in "libcef.dll", "resources.pak", "icudtl.dat", "CREDITS.html", "CEF-LICENSE.txt", "companion/manifest.json") {
  if (-not (Test-Path "$Out/$f")) { throw "berkas CEF hilang: $f" }
}
"Paket: {0:N0} MB, {1} berkas" -f ((Get-ChildItem $Out -Recurse -File | Measure-Object Length -Sum).Sum / 1MB), (Get-ChildItem $Out -Recurse -File).Count
