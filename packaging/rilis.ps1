# Membuat paket pembaruan bertanda tangan dari folder aplikasi:
# Broswer-<versi>.zip dan pembaruan.txt (tanda tangan hex, lalu keterangan JSON).
param([Parameter(Mandatory)][string]$App, [Parameter(Mandatory)][string]$Out)
$ErrorActionPreference = "Stop"
if (-not $env:PEMBARUAN_KUNCI) { throw "PEMBARUAN_KUNCI belum diatur" }
$version = (Get-Content "$App/companion/manifest.json" -Raw | ConvertFrom-Json).version
$name = "Broswer-$version.zip"
New-Item -ItemType Directory -Force $Out | Out-Null
$zip = Join-Path (Resolve-Path $Out) $name
& "$env:SystemRoot\System32\tar.exe" -a -cf $zip --exclude "./.pembaruan" -C $App .
if ($LASTEXITCODE) { throw "paket gagal dibuat" }
$json = [ordered]@{
  versi  = $version
  berkas = $name
  ukuran = (Get-Item $zip).Length
  sha256 = (Get-FileHash $zip -Algorithm SHA256).Hash.ToLower()
} | ConvertTo-Json -Compress

$bytes = [Convert]::FromBase64String($env:PEMBARUAN_KUNCI.Trim())
$key = [Security.Cryptography.ECParameters]::new()
$key.Curve = [Security.Cryptography.ECCurve]::CreateFromFriendlyName("nistP256")
$q = [Security.Cryptography.ECPoint]::new()
$q.X, $q.Y = $bytes[0..31], $bytes[32..63]
$key.Q, $key.D = $q, $bytes[64..95]
$signer = [Security.Cryptography.ECDsa]::Create($key)
$signature = $signer.SignData([Text.Encoding]::UTF8.GetBytes($json), [Security.Cryptography.HashAlgorithmName]::SHA256)
[IO.File]::WriteAllText((Join-Path (Resolve-Path $Out) "pembaruan.txt"), "$([Convert]::ToHexString($signature).ToLower())`n$json")
"$name $json"
