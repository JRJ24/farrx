<#
.SYNOPSIS
  Builds the Farrx NSIS installer (npm run app:build).

.DESCRIPTION
  1. scripts/prepare-resources.ps1 (node.exe, sidecar, voice worker).
  2. Writes a build-only config overlay (bundled resources, updater public key, optional signCommand)
     and runs `tauri build --config <overlay>`. tauri.conf.json stays free of build-machine data,
     so `cargo test` / `cargo clippy` never need the staging folder.

  Local build (default): installer WITHOUT updater artifacts; no signing key needed.
  -Release: also builds the signed update package (.sig). Requires:
     - src-tauri/updater.pub  (public key; created by `npx tauri signer generate`)
     - the private key: TAURI_SIGNING_PRIVATE_KEY (content or path), else -KeyFile
       (default: farrx-updater.key inside the .tauri folder of your user profile)
     - its password: TAURI_SIGNING_PRIVATE_KEY_PASSWORD, else asked on the console.
  Code signing (optional): set FARRX_SIGN_COMMAND to a command with %1 as the file, e.g.
     signtool sign /sha1 <thumbprint> /fd sha256 /tr http://timestamp.digicert.com /td sha256 %1
  Empty = unsigned installer (Windows SmartScreen warns on first run).
#>
param(
  [switch]$Release,
  [string]$KeyFile = (Join-Path (Join-Path $env:USERPROFILE '.tauri') 'farrx-updater.key')
)

$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
$tauri = Join-Path $root 'src-tauri'
$stage = Join-Path $tauri 'target\resources-staging'
$pubFile = Join-Path $tauri 'updater.pub'

# --- Fail early, before the long build ----------------------------------------------------
$pubkey = ''
if (Test-Path $pubFile) { $pubkey = (Get-Content $pubFile -Raw).Trim() }
if ($Release) {
  if (-not $pubkey) {
    throw "Falta src-tauri\updater.pub (clave publica). Genera el par con: npx tauri signer generate -w `"$KeyFile`" y copia la clave publica (.pub) a src-tauri\updater.pub."
  }
  if (-not $env:TAURI_SIGNING_PRIVATE_KEY) {
    if (-not (Test-Path $KeyFile)) {
      throw "Falta TAURI_SIGNING_PRIVATE_KEY y no existe $KeyFile. Sin la clave privada no se pueden firmar las actualizaciones."
    }
    $env:TAURI_SIGNING_PRIVATE_KEY = (Get-Content $KeyFile -Raw).Trim()
  }
  if (-not $env:TAURI_SIGNING_PRIVATE_KEY_PASSWORD) {
    $secure = Read-Host 'Contrasena de la clave de actualizaciones' -AsSecureString
    $env:TAURI_SIGNING_PRIVATE_KEY_PASSWORD = [Runtime.InteropServices.Marshal]::PtrToStringAuto([Runtime.InteropServices.Marshal]::SecureStringToBSTR($secure))
  }
} elseif (-not $pubkey) {
  Write-Warning 'No hay src-tauri\updater.pub: esta compilacion no podra buscar actualizaciones (se mostrara "no configurado").'
}

# --- Resources ----------------------------------------------------------------------------
& powershell -NoProfile -ExecutionPolicy Bypass -File (Join-Path $PSScriptRoot 'prepare-resources.ps1')
if ($LASTEXITCODE -ne 0) { throw 'prepare-resources.ps1 fallo' }

# --- Config overlay (paths are relative to src-tauri) ---------------------------------------
$bundle = [ordered]@{
  resources = [ordered]@{
    'target/resources-staging/node'    = 'node'
    'target/resources-staging/sidecar' = 'sidecar'
    'target/resources-staging/voice'   = 'voice'
  }
}
if ($Release) { $bundle['createUpdaterArtifacts'] = $true }
if ($env:FARRX_SIGN_COMMAND) { $bundle['windows'] = [ordered]@{ signCommand = $env:FARRX_SIGN_COMMAND } }
$overlay = [ordered]@{ bundle = $bundle }
if ($pubkey) { $overlay['plugins'] = [ordered]@{ updater = [ordered]@{ pubkey = $pubkey } } }
$overlayFile = Join-Path $stage 'tauri.overlay.json'
$overlay | ConvertTo-Json -Depth 6 | Set-Content $overlayFile -Encoding UTF8

# --- Build --------------------------------------------------------------------------------
Push-Location $root
try {
  & npx tauri build --config $overlayFile
  if ($LASTEXITCODE -ne 0) { throw "tauri build fallo ($LASTEXITCODE)" }
} finally { Pop-Location }

$nsis = Join-Path $tauri 'target\release\bundle\nsis'
Get-ChildItem $nsis -Filter '*-setup.exe*' | ForEach-Object { Write-Host ("{0}  {1:N1} MB" -f $_.FullName, ($_.Length / 1MB)) }
