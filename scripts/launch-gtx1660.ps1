<#
.SYNOPSIS
Launches VODKA GTX 1660 (DXR Tier 1.0 build) with recommended settings for 6 GB / DXR 1.0 GPUs.
.DESCRIPTION
Configures environment variables and memory budgets tuned for NVIDIA GTX 1660 / 1650 / 10xx
GPUs without hardware DXR Tier 1.1 ray queries, then launches vodka.exe.
.PARAMETER GameDir
Path to the directory containing game_scarlett_master.exe. Falls back to $env:LARP_GAME_DIR.
.PARAMETER Console
Target console profile: series-s (default) or series-x.
.PARAMETER CardBudget
GPU card memory budget in MiB (default: 4300).
.PARAMETER StreamBudget
Texture/resource streaming budget in MiB (default: 1600).
.PARAMETER Workers
Number of subrender pipeline workers (default: 6).
.PARAMETER SkipToIIS
Pass -skipToIIS to the title executable to skip directly to the Initial Interactive Screen.
.PARAMETER FullTextures
Request full streamed textures for this run. VRAM pressure can still reduce distant detail.
.PARAMETER NoXeSSFG
Disable XeSS frame generation for this run when frame_generator is xess. Keeps upscaling and settings.ini unchanged.
.PARAMETER LightingLog
Record the first use of each lighting pass in a new local file next to vodka.exe.
.EXAMPLE
.\launch-gtx1660.ps1 -GameDir "D:\Games\XboxSeriesTitle" -SkipToIIS
#>
[CmdletBinding()]
param(
    [string]$GameDir = $env:LARP_GAME_DIR,
    [ValidateSet('series-s', 'series-x')]
    [string]$Console = 'series-s',
    [int]$CardBudget = 4200,
    [int]$StreamBudget = 1400,
    [int]$Workers = 6,
    [switch]$SkipToIIS,
    [switch]$FullTextures,
    [switch]$NoXeSSFG,
    [switch]$LightingLog
)

$ErrorActionPreference = 'Stop'

$scriptDir = Split-Path -Parent $MyInvocation.MyCommand.Path
if (Test-Path -LiteralPath (Join-Path $scriptDir 'vodka.exe') -PathType Leaf) {
    $root = $scriptDir
} else {
    $parentDir = Split-Path -Parent $scriptDir
    if (Test-Path -LiteralPath (Join-Path $parentDir 'vodka.exe') -PathType Leaf) {
        $root = $parentDir
    } else {
        throw "vodka.exe was not found next to the script ('$scriptDir') or in its parent directory."
    }
}
$exe = Join-Path $root 'vodka.exe'

if ([string]::IsNullOrWhiteSpace($GameDir)) {
    throw 'Game directory not specified. Pass -GameDir "<path>" or set $env:LARP_GAME_DIR.'
}
$gameExe = Join-Path $GameDir 'game_scarlett_master.exe'
if (-not (Test-Path -LiteralPath $gameExe -PathType Leaf)) {
    throw "game_scarlett_master.exe was not found in '$GameDir'."
}

if (Get-Process -Name 'vodka' -ErrorAction SilentlyContinue) {
    throw 'Another vodka.exe process is already running. Close it before launching again.'
}

$priorTextureDetail = $env:LARP_TEXTURE_DETAIL
$priorXeSSFG = $env:LARP_XESS_FG
$priorLightingLog = $env:LARP_LOG_LIGHTING
$saved = @{}
foreach ($key in @(
    'LARP_CACHE_DIR', 'LARP_DATA_DIR', 'LARP_XESS_FG', 'LARP_AMBIENT', 'LARP_AMBIENT_SHADE',
    'LARP_AMBIENT_AIR', 'LARP_AMBIENT_SPECULAR', 'LARP_MIP_BIAS',
    'LARP_CARD_COPIES_MB', 'LARP_MAPPED_WINDOWS_MB', 'LARP_TEX_BLOCK_MB'
)) {
    $val = [Environment]::GetEnvironmentVariable($key, 'Process')
    if (-not [string]::IsNullOrEmpty($val)) { $saved[$key] = $val }
}
Get-ChildItem env:LARP_* -ErrorAction SilentlyContinue | ForEach-Object {
    Remove-Item "env:$($_.Name)" -ErrorAction SilentlyContinue
}

$env:LARP_GAME_DIR = $GameDir
foreach ($k in $saved.Keys) {
    [Environment]::SetEnvironmentVariable($k, $saved[$k], 'Process')
}

$shaderReplace = Join-Path $root 'shader-replace'
if (Test-Path -LiteralPath $shaderReplace -PathType Container) {
    $env:LARP_SHADER_REPLACE = $shaderReplace
}

foreach ($pair in @(
    @{ Name = 'LARP_DLSS_PATH'; Path = (Join-Path $root 'dlss') },
    @{ Name = 'LARP_FSR_PATH';  Path = (Join-Path $root 'fsr') },
    @{ Name = 'LARP_FSR_PATH';  Path = (Join-Path $GameDir 'bin\fsr') },
    @{ Name = 'LARP_XESS_PATH'; Path = (Join-Path $root 'xess') },
    @{ Name = 'LARP_XESS_PATH'; Path = (Join-Path $GameDir 'bin\xess') }
)) {
    if (-not (Get-Item "env:$($pair.Name)" -ErrorAction SilentlyContinue) -and
        (Test-Path -LiteralPath $pair.Path -PathType Container)) {
        [Environment]::SetEnvironmentVariable($pair.Name, $pair.Path, 'Process')
    }
}

$bindings = Join-Path $GameDir 'bindings.ini'
if (Test-Path -LiteralPath $bindings -PathType Leaf) {
    $env:LARP_MNK_BINDINGS = $bindings
}

# GTX 1660 / DXR Tier 1.0 settings (preserve caller env overrides if explicitly set)
$defaults = [ordered]@{
    LARP_RT                = 'off'
    LARP_AMBIENT_AIR       = '1.0'
    LARP_SUBRENDER_WORKERS = [string]$Workers
    LARP_LAZY_PIPELINES    = '1'
    LARP_ASYNC_COMPUTE     = '1'
    LARP_KEPT_MIPS_MB      = '64'
    LARP_MIP_BIAS          = 'auto-soft'
    LARP_TEX_BLOCK_MB      = '16'
    LARP_CARD_COPIES_MB    = '192'
    LARP_MAPPED_WINDOWS_MB = '128'
    LARP_LOG               = 'info'
}
foreach ($k in $defaults.Keys) {
    if ([string]::IsNullOrEmpty([Environment]::GetEnvironmentVariable($k, 'Process'))) {
        [Environment]::SetEnvironmentVariable($k, $defaults[$k], 'Process')
    }
}
$env:NO_COLOR = '1'

$runArgs = @(
    'run', $gameExe,
    '--execute',
    '--console', $Console,
    '--stream-budget', [string]$StreamBudget,
    '--card-budget', [string]$CardBudget
)
if ($SkipToIIS) {
    $runArgs += @('--', '-skipToIIS')
}

Write-Host '=== VODKA GTX 1660 (DXR Tier 1.0) ===' -ForegroundColor Cyan
Write-Host "  Game   : $gameExe"
Write-Host "  Profile: $Console | CardBudget: ${CardBudget} MiB | StreamBudget: ${StreamBudget} MiB"
Write-Host "  Flags  : LARP_RT=off, card_copies=192MB, mapped_win=128MB, tex_block=16MB, mip_bias=auto-soft, workers=$Workers"
Write-Host ''

Push-Location $root
try {
    if ($LightingLog) {
        $env:LARP_LOG_LIGHTING = Join-Path $root ('lighting-{0}.log' -f (Get-Date -Format 'yyyyMMdd-HHmmss-fff'))
        Write-Host "Lighting pass log  $env:LARP_LOG_LIGHTING"
    }
    if ($FullTextures) {
        $env:LARP_TEXTURE_DETAIL = 'full'
        Write-Host 'Full texture detail requested. Adaptive VRAM limits remain active.'
    }
    if ($NoXeSSFG) {
        $env:LARP_XESS_FG = '0'
        Write-Host 'XeSS frame generation disabled for this run. FSR and DLSS frame generation are unaffected.'
    }
    & $exe @runArgs
} finally {
    if ($FullTextures) { $env:LARP_TEXTURE_DETAIL = $priorTextureDetail }
    if ($NoXeSSFG) { $env:LARP_XESS_FG = $priorXeSSFG }
    if ($LightingLog) { $env:LARP_LOG_LIGHTING = $priorLightingLog }
    Pop-Location
}
