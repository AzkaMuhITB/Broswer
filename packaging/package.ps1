# Menyusun folder aplikasi siap jalan: dist/Lincah
param([Parameter(Mandatory)][string]$CefDir, [string]$Out = "dist/Lincah")
$ErrorActionPreference = "Stop"
if (Test-Path $Out) { Remove-Item -Recurse -Force $Out }
New-Item -ItemType Directory -Force "$Out/locales" | Out-Null
Get-ChildItem $CefDir -File |
  Where-Object { $_.Extension -in ".dll", ".pak", ".bin", ".dat" -or $_.Name -in "vk_swiftshader_icd.json", "CREDITS.html" } |
  Copy-Item -Destination $Out
Copy-Item "$CefDir/locales/*.pak" "$Out/locales"
Copy-Item "$CefDir/bootstrap.exe" "$Out/lincah.exe"
Copy-Item "target/release/lincah.dll" "$Out/lincah.dll"
Copy-Item "companion" "$Out/companion" -Recurse
Copy-Item "packaging/lincah.exe.manifest" "$Out/lincah.exe.manifest"
Copy-Item "packaging/CEF-LICENSE.txt" "$Out/CEF-LICENSE.txt"
foreach ($f in "libcef.dll", "resources.pak", "icudtl.dat", "CREDITS.html", "CEF-LICENSE.txt", "companion/manifest.json") {
  if (-not (Test-Path "$Out/$f")) { throw "berkas CEF hilang: $f" }
}
"Paket: {0:N0} MB, {1} berkas" -f ((Get-ChildItem $Out -Recurse -File | Measure-Object Length -Sum).Sum / 1MB), (Get-ChildItem $Out -Recurse -File).Count
