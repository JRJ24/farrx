<#
.SYNOPSIS
  Smoke test of the built installer: silent per-user install into a temp folder, launch with
  --minimized, confirm the process runs, close only that pid, uninstall silently.
  Close any running Farrx first (single instance: a second launch only wakes the first one).
  Note: the app uses your real data folder while it runs (a few seconds).
#>
param([int]$Seconds = 10)

$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
$setup = Get-ChildItem (Join-Path $root 'src-tauri\target\release\bundle\nsis') -Filter '*-setup.exe' | Sort-Object LastWriteTime | Select-Object -Last 1
if (-not $setup) { throw 'No hay instalador: ejecuta npm run app:build' }
if (Get-Process farrx -ErrorAction SilentlyContinue) { throw 'Farrx ya esta en ejecucion: cierralo antes de la prueba.' }

$dir = Join-Path $env:TEMP 'farrx-smoke-install'
$run = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Run'
$runBefore = (Get-ItemProperty $run).PSObject.Properties | Where-Object { $_.Name -like '*arrx*' } | ForEach-Object { $_.Name }

$p = Start-Process $setup.FullName -ArgumentList '/S', "/D=$dir" -PassThru -Wait
"instalador: codigo $($p.ExitCode)"
foreach ($f in 'farrx.exe', 'node\node.exe', 'sidecar\dist\index.js', 'voice\whisper.mjs', 'uninstall.exe') {
  "{0,-24} {1}" -f $f, (Test-Path (Join-Path $dir $f))
}
"tamano instalado: {0:N1} MB" -f ((Get-ChildItem $dir -Recurse -File | Measure-Object Length -Sum).Sum / 1MB)

$app = Start-Process (Join-Path $dir 'farrx.exe') -ArgumentList '--minimized' -PassThru
try {
  Start-Sleep $Seconds
  tasklist /FI "PID eq $($app.Id)"
  "en ejecucion: $(-not $app.HasExited)"
} finally {
  if (-not $app.HasExited) { taskkill /PID $app.Id /F | Out-Null }
}
Start-Sleep 2

# The release build registers itself for autostart on first run: remove the entry of this temp copy.
$props = (Get-ItemProperty $run).PSObject.Properties | Where-Object { $_.Name -like '*arrx*' -and $_.Value -like "*farrx-smoke-install*" }
foreach ($x in $props) { if ($runBefore -notcontains $x.Name) { Remove-ItemProperty $run -Name $x.Name } else { Write-Warning "Entrada de inicio '$($x.Name)' ya existia; revisala." } }

$q = Start-Process (Join-Path $dir 'uninstall.exe') -ArgumentList '/S' -PassThru -Wait
"desinstalador: codigo $($q.ExitCode)"
Start-Sleep 3
"carpeta restante: $(Test-Path $dir)"
