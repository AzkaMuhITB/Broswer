# Mesin Chromium (CEF) yang dikemas bersama Broswer.
#
# Kode Rust dibuat untuk satu versi API CEF, dan libcef.dll yang lebih baru
# tetap menerima API itu. Jadi mesin bisa diperbarui tanpa menunggu crate `cef`.
#
#   mesin.ps1            mengunduh versi di mesin.json, mengembalikan foldernya
#   mesin.ps1 -List      versi Windows terbaru yang tersedia
#   mesin.ps1 -Update    menulis versi terbaru di saluran mesin.json ke mesin.json
param([switch]$List, [switch]$Update, [string]$Cache = ".mesin")
$ErrorActionPreference = "Stop"
$ProgressPreference = "SilentlyContinue"
$cdn = "https://cef-builds.spotifycdn.com"
$pinFile = Join-Path $PSScriptRoot "mesin.json"

function Get-Builds {
  $index = Invoke-RestMethod "$cdn/index.json"
  $index.windows64.versions | ForEach-Object {
    $file = $_.files | Where-Object type -eq "minimal"
    if ($file) {
      [pscustomobject]@{ chromium = $_.chromium_version; channel = $_.channel; file = $file.name; sha1 = $file.sha1; date = $file.last_modified }
    }
  } | Sort-Object { [version]$_.chromium }, date -Descending
}

if ($List) { return Get-Builds | Select-Object -First 25 }

$pin = Get-Content $pinFile -Raw | ConvertFrom-Json
if ($Update) {
  $new = Get-Builds | Where-Object channel -eq $pin.channel | Select-Object -First 1
  if ([version]$new.chromium -le [version]$pin.chromium) { "Mesin sudah terbaru: $($pin.chromium)"; return }
  $new | Select-Object chromium, channel, file, sha1 | ConvertTo-Json | Set-Content $pinFile
  "Mesin: $($pin.chromium) -> $($new.chromium)"
  return
}

New-Item -ItemType Directory -Force $Cache | Out-Null
$name = $pin.file -replace '\.tar\.(bz2|xz)$'
$dir = Join-Path (Resolve-Path $Cache) $name
if (-not (Test-Path "$dir/selesai")) {
  $archive = Join-Path $Cache $pin.file
  Invoke-WebRequest "$cdn/$([uri]::EscapeDataString($pin.file))" -OutFile $archive
  $sha1 = (Get-FileHash $archive -Algorithm SHA1).Hash
  if ($sha1 -ne $pin.sha1) { Remove-Item $archive; throw "arsip mesin tidak cocok dengan mesin.json: $sha1" }
  & "$env:SystemRoot\System32\tar.exe" -xf $archive -C $Cache
  if ($LASTEXITCODE) { throw "arsip mesin tidak dapat dibuka" }
  Remove-Item $archive
  New-Item "$dir/selesai" | Out-Null
}
$dir
