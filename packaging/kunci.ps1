# Menyiapkan kunci pembaruan sebelum build.
#
# PEMBARUAN_KUNCI berisi Base64 dari X, Y, dan D kunci ECDSA P-256. Kunci publiknya
# (X dan Y) ditanam ke aplikasi lewat kunci-publik.txt.
$ErrorActionPreference = "Stop"
$file = Join-Path $PSScriptRoot "kunci-publik.txt"
$pinned = (Get-Content $file -Raw) ?? ""
$private = $env:PEMBARUAN_KUNCI
if (-not $private) {
  "Secret PEMBARUAN_KUNCI belum ada: memakai kunci sekali pakai."
  # Perintah yang sama dijalankan pemilik di PowerShell 5.1 untuk membuat kunci aslinya.
  $private = powershell.exe -NoProfile -Command {
    $k = [Security.Cryptography.ECDsa]::Create([Security.Cryptography.ECCurve]::CreateFromFriendlyName('nistP256')).ExportParameters($true)
    [Convert]::ToBase64String($k.Q.X + $k.Q.Y + $k.D)
  }
  "PEMBARUAN_KUNCI_SEMENTARA=$private" >> $env:GITHUB_ENV
  $pinned = ""
}
$bytes = [Convert]::FromBase64String($private.Trim())
if ($bytes.Length -ne 96) { throw "PEMBARUAN_KUNCI tidak valid" }
$public = [Convert]::ToHexString($bytes[0..63]).ToLower()
if ($pinned.Trim() -and $pinned.Trim() -ne $public) { throw "PEMBARUAN_KUNCI tidak cocok dengan kunci-publik.txt" }
Set-Content $file $public
"Kunci publik: $public"
