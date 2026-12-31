<#
.SYNOPSIS
  Assembles src-tauri/target/resources-staging/ (inside the gitignored cargo target dir): the files the installer bundles.

.DESCRIPTION
  node/node.exe        copy of the Node.js installed on this PC (x64; never committed)
  sidecar/             browser sidecar (dist + playwright, playwright-core only; no browser download: Edge is used)
  voice/               whisper.mjs + production node_modules pruned to win32-x64
  Idempotent: the staging folder is rebuilt from scratch on every run.
  Node.js is MIT licensed; its LICENSE is copied next to node.exe (see README, "Licencias").

.PARAMETER NodeExe
  Path of the node.exe to bundle. Default: the one on PATH. Must be Node 22 or newer, x64.
#>
param([string]$NodeExe = '')

$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
$stage = Join-Path $root 'src-tauri\target\resources-staging'

function Copy-Tree([string]$From, [string]$To, [string[]]$ExcludeDirs = @(), [string[]]$ExcludeFiles = @()) {
  $a = @($From, $To, '/E', '/NFL', '/NDL', '/NJH', '/NJS', '/NP')
  if ($ExcludeDirs.Count) { $a += '/XD'; $a += $ExcludeDirs }
  if ($ExcludeFiles.Count) { $a += '/XF'; $a += $ExcludeFiles }
  & robocopy @a | Out-Null
  if ($LASTEXITCODE -ge 8) { throw "robocopy $From -> $To failed ($LASTEXITCODE)" }
  $global:LASTEXITCODE = 0
}
function Size-Mb([string]$Path) {
  $sum = (Get-ChildItem $Path -Recurse -File -Force | Measure-Object Length -Sum).Sum
  return [math]::Round($sum / 1MB, 1)
}

# --- Node runtime -----------------------------------------------------------------------
if (-not $NodeExe) { $NodeExe = (Get-Command node -ErrorAction Stop).Source }
if (-not (Test-Path $NodeExe)) { throw "No existe $NodeExe" }
$major = [int](((& $NodeExe -p 'process.versions.node') -split '\.')[0])
$arch = (& $NodeExe -p 'process.arch').Trim()
if ($major -lt 22) { throw "Hace falta Node 22 o superior (encontrado $major)" }
if ($arch -ne 'x64') { throw "Hace falta Node x64 (encontrado $arch)" }

# Rebuild from scratch (only the gitignored staging folder).
if (Test-Path $stage) { Remove-Item $stage -Recurse -Force }
New-Item -ItemType Directory -Path "$stage\node", "$stage\sidecar\node_modules", "$stage\voice" | Out-Null

Copy-Item $NodeExe "$stage\node\node.exe"
$nodeLicense = Join-Path (Split-Path $NodeExe) 'LICENSE'
if (Test-Path $nodeLicense) { Copy-Item $nodeLicense "$stage\node\LICENSE" }
else { Set-Content "$stage\node\LICENSE" 'Node.js is licensed under the MIT license. See https://github.com/nodejs/node/blob/main/LICENSE' }

# --- Browser sidecar --------------------------------------------------------------------
$sidecar = Join-Path $root 'sidecar'
if (-not (Test-Path "$sidecar\dist\index.js")) {
  Push-Location $sidecar
  try { & npm run build; if ($LASTEXITCODE -ne 0) { throw 'npm run build (sidecar) fallo' } } finally { Pop-Location }
}
Copy-Tree "$sidecar\dist" "$stage\sidecar\dist" -ExcludeFiles @('*.map', '*.d.ts')
# Only the production dependency; devDependencies and the browser downloads stay out.
$pkg = Get-Content "$sidecar\package.json" -Raw | ConvertFrom-Json
$prod = [ordered]@{ name = $pkg.name; version = $pkg.version; private = $true; type = 'module'; dependencies = $pkg.dependencies }
$prod | ConvertTo-Json -Depth 5 | Set-Content "$stage\sidecar\package.json" -Encoding UTF8
foreach ($m in 'playwright', 'playwright-core') {
  Copy-Tree "$sidecar\node_modules\$m" "$stage\sidecar\node_modules\$m" -ExcludeFiles @('*.map', '*.d.ts', '*.md', 'ThirdPartyNotices.txt')
}

# --- Voice worker -----------------------------------------------------------------------
$voice = Join-Path $root 'voice'
Copy-Item "$voice\whisper.mjs" "$stage\voice\whisper.mjs"
Copy-Item "$voice\package.json" "$stage\voice\package.json"
$nm = "$stage\voice\node_modules"
# Dropped: onnxruntime-web (the worker uses onnxruntime-node), the other platforms' onnxruntime
# binaries, docs, tests, type declarations and source maps. sharp stays: transformers imports it
# at load time (its non-win32-x64 binaries are not installed on this PC).
Copy-Tree "$voice\node_modules" $nm `
  -ExcludeDirs @('onnxruntime-web', 'darwin', 'linux', 'arm64', 'test', 'tests', 'docs', '@types') `
  -ExcludeFiles @('*.map', '*.d.ts', '*.md', '*.markdown')
# `arm64`/`linux` above also match win32\arm64: that is intended (win32-x64 only).
# transformers: dist is what runs; its sources and type declarations are not needed.
foreach ($d in 'src', 'types') { $t = "$nm\@huggingface\transformers\$d"; if (Test-Path $t) { Remove-Item $t -Recurse -Force } }
foreach ($p in 'darwin', 'linux') {
  $left = Get-ChildItem "$nm\onnxruntime-node\bin" -Recurse -Directory -Filter $p -ErrorAction SilentlyContinue
  if ($left) { throw "quedan binarios de $p en onnxruntime-node" }
}
if (-not (Test-Path "$nm\onnxruntime-node\bin\napi-v6\win32\x64")) { throw 'falta onnxruntime-node win32/x64' }

# --- Report -----------------------------------------------------------------------------
Write-Host "Recursos preparados en $stage"
foreach ($d in 'node', 'sidecar', 'voice') { Write-Host ("  {0,-8} {1,8} MB" -f $d, (Size-Mb "$stage\$d")) }
Write-Host ("  TOTAL    {0,8} MB" -f (Size-Mb $stage))
