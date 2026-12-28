$ErrorActionPreference = 'SilentlyContinue'
$start = Get-Date
$hasil = & {
  $apps = Get-ChildItem "$HOME\Downloads", "$HOME\Desktop", "$HOME\Documents" -Recurse -Filter broswer.exe |
    ForEach-Object {
      $m = Get-Content "$($_.DirectoryName)\companion\manifest.json" -Raw | ConvertFrom-Json
      [pscustomobject]@{ Versi = "$($m.version)"; Berkas = @(Get-ChildItem $_.DirectoryName -Recurse -File).Count
        LibcefMB = [int]((Get-Item "$($_.DirectoryName)\libcef.dll").Length / 1MB); Exe = $_.FullName }
    } | Sort-Object Versi -Descending
  "FOLDER"; $apps | Format-List
  "SUDAH BERJALAN"; Get-Process broswer | Select-Object Id, StartTime, MainWindowTitle, Path | Format-List
  "SMART APP CONTROL: " + (Get-MpComputerStatus).SmartAppControlState
  $app = @($apps)[0].Exe
  $uji = Join-Path $env:TEMP "broswer-uji"
  foreach ($c in @(@("PROFILMU", @("--url=about:blank")), @("PROFIL KOSONG", @("--url=about:blank", "--profile-dir=$uji")))) {
    $e = $null
    $p = Start-Process $app -ArgumentList $c[1] -PassThru -ErrorVariable e
    Start-Sleep 12
    $p.Refresh()
    "$($c[0]): berjalan=$(-not $p.HasExited) kode=$($p.ExitCode) jendela='$($p.MainWindowTitle)' $e"
  }
  foreach ($f in "app.log", "broswer.log") { $f; Get-Content "$env:LOCALAPPDATA\Broswer\User Data\$f" -Tail 15 }
  "CATATAN WINDOWS"
  Get-WinEvent -FilterHashtable @{ LogName = 'Application'; Id = 1000, 1001, 33, 59; StartTime = $start.AddDays(-1) } |
    Where-Object Message -match 'broswer|libcef' | Select-Object -First 3 TimeCreated, Id, Message | Format-List
  Get-WinEvent -FilterHashtable @{ LogName = 'Microsoft-Windows-CodeIntegrity/Operational'; StartTime = $start.AddDays(-1) } |
    Where-Object Message -match 'broswer|libcef' | Select-Object -First 3 TimeCreated, Id, Message | Format-List
} | Out-String -Width 400
$hasil = $hasil -replace 'https?://\S+', '[situs]'
$hasil
$hasil | Set-Clipboard
"--- SELESAI, hasilnya sudah tersalin. Tempel ke chat. ---"
