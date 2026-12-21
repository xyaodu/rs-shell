# Package the Windows x64 portable release.
#
# Usage (from the repository root, after `cargo build --release -p rs-shell`):
#   ./scripts/package-windows.ps1
#
# Produces: dist/rs-shell-v<version>-windows-x64-portable.zip containing
#   rs-shell.exe, README.md, README.en.md, LICENSE-MIT, LICENSE-APACHE,
#   CHANGELOG.md
# (the zip holds the files at its root, no wrapping folder).
#
# Optional cloud-host package (for Windows VMs / RDP without OpenGL 3.x):
#   ./scripts/package-windows.ps1 -MesaDir "C:\path\to\mesa\x64" -VariantSuffix "-cloud"
# This bundles the Mesa3D WGL software renderer DLLs next to rs-shell.exe and
# writes dist/rs-shell-v<version>-windows-x64-portable-cloud.zip.
#
# Compatible with Windows PowerShell 5.1 and PowerShell 7+ (pwsh).

param(
    [string]$ExePath = "",
    [string]$MesaDir = "",
    [string]$VariantSuffix = ""
)

Set-StrictMode -Version Latest
$ErrorActionPreference = "Stop"

$repoRoot = Split-Path -Parent $PSScriptRoot

# Read the workspace version from Cargo.toml ([workspace.package] version).
$cargoToml = Join-Path $repoRoot "Cargo.toml"
$match = Select-String -Path $cargoToml -Pattern '^\s*version\s*=\s*"([^"]+)"' | Select-Object -First 1
if (-not $match) {
    throw "Could not find workspace.package.version in $cargoToml"
}
$version = $match.Matches[0].Groups[1].Value
Write-Output "version: $version"

if ([string]::IsNullOrWhiteSpace($ExePath)) {
    $exePath = Join-Path $repoRoot "target\release\rs-shell.exe"
} else {
    $exePath = (Resolve-Path -LiteralPath $ExePath).Path
}
if (-not (Test-Path -Path $exePath -PathType Leaf)) {
    throw "Release binary not found: $exePath (run `cargo build --release -p rs-shell` first)"
}

$distDir = Join-Path $repoRoot "dist"
$null = New-Item -ItemType Directory -Force -Path $distDir

$stageName = "rs-shell-v$version-windows-x64-portable$VariantSuffix"
$stageDir = Join-Path $distDir $stageName
if (Test-Path -Path $stageDir) {
    Remove-Item -Recurse -Force -Path $stageDir
}
$null = New-Item -ItemType Directory -Force -Path $stageDir

Copy-Item -Path $exePath -Destination (Join-Path $stageDir "rs-shell.exe")

foreach ($doc in @("README.md", "README.en.md", "LICENSE-MIT", "LICENSE-APACHE", "CHANGELOG.md")) {
    $src = Join-Path $repoRoot $doc
    if (-not (Test-Path -Path $src -PathType Leaf)) {
        throw "Required file missing: $src"
    }
    Copy-Item -Path $src -Destination (Join-Path $stageDir $doc)
}

$cloudDoc = Join-Path $repoRoot "docs\windows-cloud-startup.md"
if (Test-Path -Path $cloudDoc -PathType Leaf) {
    $docsStage = Join-Path $stageDir "docs"
    $null = New-Item -ItemType Directory -Force -Path $docsStage
    Copy-Item -Path $cloudDoc -Destination (Join-Path $docsStage "windows-cloud-startup.md")
}

if (-not [string]::IsNullOrWhiteSpace($MesaDir)) {
    $mesaDirResolved = (Resolve-Path -LiteralPath $MesaDir).Path
    if (-not (Test-Path -Path $mesaDirResolved -PathType Container)) {
        throw "Mesa directory not found: $MesaDir"
    }
    # Minimal Mesa Desktop OpenGL/WGL set used by llvmpipe. Keep these next
    # to rs-shell.exe: Windows resolves opengl32.dll from the application
    # directory before System32.
    foreach ($dll in @("opengl32.dll", "libgallium_wgl.dll", "dxil.dll")) {
        $src = Join-Path $mesaDirResolved $dll
        if (-not (Test-Path -Path $src -PathType Leaf)) {
            throw "Mesa DLL missing: $src"
        }
        Copy-Item -Path $src -Destination (Join-Path $stageDir $dll)
    }
    foreach ($mesaDoc in @("Mesa3D-NOTICE.txt", "Mesa-LICENSE.rst")) {
        $notice = Join-Path $repoRoot "docs\$mesaDoc"
        if (Test-Path -Path $notice -PathType Leaf) {
            Copy-Item -Path $notice -Destination (Join-Path $stageDir $mesaDoc)
        }
    }
}

$zipPath = Join-Path $distDir "$stageName.zip"
if (Test-Path -Path $zipPath) {
    Remove-Item -Force -Path $zipPath
}

# `Compress-Archive -Path "$stageDir\*"` expands the wildcard to the staged
# files themselves, so the zip contains them at its root (no parent folder).
Compress-Archive -Path (Join-Path $stageDir "*") -DestinationPath $zipPath

# Clean up the staging directory now that the zip is built.
Remove-Item -Recurse -Force -Path $stageDir

Write-Output "Packaged: $zipPath"
Write-Output "Contents:"
Add-Type -AssemblyName System.IO.Compression.FileSystem
$zip = [System.IO.Compression.ZipFile]::OpenRead($zipPath)
try {
    $zip.Entries | ForEach-Object { Write-Output ("  {0} ({1} bytes)" -f $_.FullName, $_.Length) }
} finally {
    $zip.Dispose()
}
