<#
.SYNOPSIS
  Builds a signed release and prepares the GitHub Release files. Bumps nothing: set the version in
  package.json first (tauri.conf.json follows it). Publishes nothing: it prints the `gh` command.

.PARAMETER Repo   OWNER/REPO of the public code repository (where latest.json is served from).
.PARAMETER Notes  Release notes shown to the user in Settings > Actualizaciones.
.PARAMETER KeyFile Private updater key (default: farrx-updater.key inside the .tauri folder of your user profile).

  The password: TAURI_SIGNING_PRIVATE_KEY_PASSWORD or asked on the console.
#>
param(
  [Parameter(Mandatory = $true)][ValidatePattern('^[\w.-]+/[\w.-]+$')][string]$Repo,
  [string]$Notes = '',
  [string]$KeyFile = (Join-Path (Join-Path $env:USERPROFILE '.tauri') 'farrx-updater.key')
)

$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
$version = (Get-Content (Join-Path $root 'package.json') -Raw | ConvertFrom-Json).version
$nsis = Join-Path $root 'src-tauri\target\release\bundle\nsis'

# Stale artifacts of another version must never end up in latest.json.
Get-ChildItem $nsis -Filter '*-setup.exe*' -ErrorAction SilentlyContinue | Remove-Item -Force

& powershell -NoProfile -ExecutionPolicy Bypass -File (Join-Path $PSScriptRoot 'build-app.ps1') -Release -KeyFile $KeyFile
if ($LASTEXITCODE -ne 0) { throw 'build-app.ps1 fallo' }

$installer = Get-ChildItem $nsis -Filter "*_${version}_x64-setup.exe" | Select-Object -First 1
if (-not $installer) { throw "No se encontro el instalador de la version $version en $nsis" }
$sigFile = "$($installer.FullName).sig"
if (-not (Test-Path $sigFile)) { throw "Falta $sigFile (createUpdaterArtifacts no genero la firma)" }

$tag = "v$version"
$latest = [ordered]@{
  version   = $version
  notes     = $Notes
  pub_date  = (Get-Date).ToUniversalTime().ToString("yyyy-MM-dd'T'HH:mm:ss'Z'")
  platforms = [ordered]@{
    'windows-x86_64' = [ordered]@{
      signature = (Get-Content $sigFile -Raw).Trim()
      url       = "https://github.com/$Repo/releases/download/$tag/$($installer.Name)"
    }
  }
}
$latestFile = Join-Path $nsis 'latest.json'
# UTF-8 without BOM: the updater parses this file as JSON.
[IO.File]::WriteAllText($latestFile, ($latest | ConvertTo-Json -Depth 6), (New-Object Text.UTF8Encoding($false)))

Write-Host ''
Write-Host "Listo. Archivos en $nsis"
Write-Host "  $($installer.Name)   ($([math]::Round($installer.Length / 1MB, 1)) MB)"
Write-Host "  $($installer.Name).sig"
Write-Host '  latest.json'
Write-Host ''
Write-Host 'Publica con (revisa antes y ejecutalo tu):'
Write-Host "  gh release create $tag --repo $Repo --title `"Farrx $version`" --notes `"$Notes`" `"$($installer.FullName)`" `"$sigFile`" `"$latestFile`""
