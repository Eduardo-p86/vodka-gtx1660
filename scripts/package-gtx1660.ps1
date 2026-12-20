<#
.SYNOPSIS
Packages the portable VODKA GTX 1660 Windows x64 release ZIP and SHA256SUMS.txt.
.PARAMETER Version
Release version string used in the ZIP filename (default 0.7.0-r5-native.8.1).
.PARAMETER ExpectedBuildId
Expected VODKA-BUILD-ID string compiled into target\release\vodka.exe.
.EXAMPLE
.\scripts\package-gtx1660.ps1
#>
[CmdletBinding()]
param(
    [string]$Version = '0.7.0-r5-native.8.1',
    [string]$ExpectedBuildId = 'v0.7.0-gtx1660.5-native.8-portable'
)

$ErrorActionPreference = 'Stop'

$repo = Split-Path -Parent $PSScriptRoot
$exe = Join-Path $repo 'target\release\vodka.exe'
if (-not (Test-Path -LiteralPath $exe -PathType Leaf)) {
    throw "Release binary not found at '$exe'. Run 'cargo build --release -p larp' first."
}

$exeBytes = [IO.File]::ReadAllBytes($exe)
$exeText = [Text.Encoding]::GetEncoding(28591).GetString($exeBytes)
if (-not [string]::IsNullOrWhiteSpace($ExpectedBuildId) -and
    -not $exeText.Contains("VODKA-BUILD-ID:$ExpectedBuildId;")) {
    throw "Executable '$exe' does not carry expected build ID 'VODKA-BUILD-ID:$ExpectedBuildId;'."
}

$srOut = Join-Path $repo 'target\shader-replace'
$t10Out = Join-Path $srOut 'tier10'
$odFile = Join-Path $srOut 'nvidia-od\191ecaed66eea3b1.compute.dxil'
if (-not (Test-Path -LiteralPath $t10Out -PathType Container)) {
    throw "Missing tier10 shader folder at '$t10Out'."
}
if (-not (Test-Path -LiteralPath $odFile -PathType Leaf)) {
    throw "Missing Blackwell sidecar shader at '$odFile'."
}

# The 8.1 hotfix keeps the Test 8 executable. Its build ID alone cannot detect a stale shader.
$primaryGather = '3592426e3e9142d8.compute.dxil'
$expectedGather = Join-Path $repo "shaders\tier10\$primaryGather"
$builtGather = Join-Path $t10Out $primaryGather
if ((Get-FileHash -LiteralPath $builtGather -Algorithm SHA256).Hash -ne
    (Get-FileHash -LiteralPath $expectedGather -Algorithm SHA256).Hash) {
    throw "The Tier 1.0 Primary Gather shader is stale. Refresh target\shader-replace and package again."
}

$retiredRs = Get-Content -Raw -LiteralPath (Join-Path $repo 'crates\larp-gpu\src\retired_shaders.rs')
$retired = @([regex]::Matches(($retiredRs -replace '(?m)//.*$', ''), '"([0-9a-f]{16}\.(?:compute|pixel|vertex|mesh))"') |
    ForEach-Object { $_.Groups[1].Value.ToLowerInvariant() })

$dist = Join-Path $repo 'dist'
$stage = Join-Path $dist ('.stage-' + [guid]::NewGuid().ToString('N'))
$zipName = "vodka-gtx1660-v$Version-win64.zip"
$zipPath = Join-Path $dist $zipName
$sumsPath = Join-Path $dist 'SHA256SUMS.txt'

New-Item -ItemType Directory -Path $dist -Force | Out-Null
New-Item -ItemType Directory -Path $stage -Force | Out-Null

try {
    Copy-Item -LiteralPath $exe -Destination (Join-Path $stage 'vodka.exe') -Force
    foreach ($f in @('LICENSE', 'README.md', 'CHANGELOG.md')) {
        Copy-Item -LiteralPath (Join-Path $repo $f) -Destination (Join-Path $stage $f) -Force
    }
    Copy-Item -LiteralPath (Join-Path $repo 'scripts\launch-gtx1660.ps1') -Destination (Join-Path $stage 'launch-gtx1660.ps1') -Force
    Copy-Item -LiteralPath (Join-Path $repo 'scripts\settings-gtx1660.ini') -Destination (Join-Path $stage 'settings-gtx1660.ini') -Force

    New-Item -ItemType Directory -Path (Join-Path $stage 'scripts') -Force | Out-Null
    Copy-Item -LiteralPath (Join-Path $repo 'scripts\get-runtimes.ps1') -Destination (Join-Path $stage 'scripts\get-runtimes.ps1') -Force

    New-Item -ItemType Directory -Path (Join-Path $stage 'licenses') -Force | Out-Null
    Copy-Item -LiteralPath (Join-Path $repo 'crates\larp-gpu\d3d12ma\LICENSE.txt') -Destination (Join-Path $stage 'licenses\D3D12MA-LICENSE.txt') -Force
    Copy-Item -LiteralPath (Join-Path $repo 'crates\larp-gpu\d3d12ma\NOTICES.txt') -Destination (Join-Path $stage 'licenses\D3D12MA-NOTICES.txt') -Force
    Copy-Item -LiteralPath (Join-Path $repo 'crates\larp-ultrawide\CREDITS.txt') -Destination (Join-Path $stage 'licenses\VI-Ultrawide-CREDITS.txt') -Force

    New-Item -ItemType Directory -Path (Join-Path $stage 'linux') -Force | Out-Null
    foreach ($lf in @('run.sh', 'setup.sh', 'common.sh', 'README.md')) {
        Copy-Item -LiteralPath (Join-Path $repo "linux\$lf") -Destination (Join-Path $stage "linux\$lf") -Force
    }

    $srStage = Join-Path $stage 'shader-replace'
    New-Item -ItemType Directory -Path $srStage -Force | Out-Null
    Get-ChildItem -LiteralPath $srOut -File | Where-Object Extension -In '.dxil', '.views', '.interface' | ForEach-Object {
        $stem = [IO.Path]::GetFileNameWithoutExtension($_.Name).ToLowerInvariant()
        if ($retired -notcontains $stem) {
            Copy-Item -LiteralPath $_.FullName -Destination (Join-Path $srStage $_.Name) -Force
        }
    }
    New-Item -ItemType Directory -Path (Join-Path $srStage 'nvidia-od') -Force | Out-Null
    Copy-Item -LiteralPath $odFile -Destination (Join-Path $srStage 'nvidia-od\191ecaed66eea3b1.compute.dxil') -Force
    New-Item -ItemType Directory -Path (Join-Path $srStage 'tier10') -Force | Out-Null
    Copy-Item (Join-Path $t10Out '*.dxil') (Join-Path $srStage 'tier10\') -Force

    if (Test-Path -LiteralPath $zipPath) { Remove-Item -LiteralPath $zipPath -Force }
    Add-Type -AssemblyName System.IO.Compression
    Add-Type -AssemblyName System.IO.Compression.FileSystem
    $archive = [IO.Compression.ZipFile]::Open($zipPath, [IO.Compression.ZipArchiveMode]::Create)
    try {
        $stageRoot = (Resolve-Path -LiteralPath $stage).ProviderPath.TrimEnd('\')
        Get-ChildItem -LiteralPath $stage -Recurse -File | Sort-Object FullName | ForEach-Object {
            $rel = $_.FullName.Substring($stageRoot.Length + 1).Replace('\', '/')
            [void][IO.Compression.ZipFileExtensions]::CreateEntryFromFile($archive, $_.FullName, $rel, [IO.Compression.CompressionLevel]::Optimal)
        }
    } finally {
        $archive.Dispose()
    }

    $checkArchive = [IO.Compression.ZipFile]::OpenRead($zipPath)
    try {
        $entries = @($checkArchive.Entries)
        $names = @($entries | ForEach-Object { $_.FullName })
        $t10Count = ($names | Where-Object { $_ -like 'shader-replace/tier10/*.dxil' }).Count
        foreach ($req in @('vodka.exe', 'LICENSE', 'README.md', 'CHANGELOG.md', 'launch-gtx1660.ps1', 'settings-gtx1660.ini')) {
            if ($names -notcontains $req) {
                throw "ZIP verification failed: missing '$req'"
            }
        }
        if ($t10Count -ne 64) {
            throw "ZIP verification failed: expected 64 tier10/*.dxil entries, got $t10Count"
        }
        $hasExe = $entries | Where-Object { $_.FullName -eq 'vodka.exe' } | Select-Object -First 1
        $ms = New-Object IO.MemoryStream
        $st = $hasExe.Open()
        try { $st.CopyTo($ms) } finally { $st.Dispose() }
        $zipExeText = [Text.Encoding]::GetEncoding(28591).GetString($ms.ToArray())
        if (-not [string]::IsNullOrWhiteSpace($ExpectedBuildId) -and
            -not $zipExeText.Contains("VODKA-BUILD-ID:$ExpectedBuildId;")) {
            throw "Zipped vodka.exe missing expected build ID '$ExpectedBuildId'"
        }
        Write-Output "ZIP verified: $($entries.Count) entries, $t10Count tier10 dxils, BUILD_ID OK"
    } finally {
        $checkArchive.Dispose()
    }

    $zipHash = (Get-FileHash -Algorithm SHA256 -LiteralPath $zipPath).Hash.ToLowerInvariant()
    $zipSize = (Get-Item -LiteralPath $zipPath).Length
    Set-Content -LiteralPath $sumsPath -Value "$zipHash  $zipName" -Encoding ascii
    Write-Output "ZIP: $zipPath ($zipSize bytes)"
    Write-Output "SHA256: $zipHash"
} finally {
    if (Test-Path -LiteralPath $stage) {
        Remove-Item -LiteralPath $stage -Recurse -Force -ErrorAction SilentlyContinue
    }
}
