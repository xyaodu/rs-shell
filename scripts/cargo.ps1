# Convenience wrapper for Windows builds.
#
# Usage:
#   .\scripts\cargo.ps1 test -p rs-shell-core -j 1
#   .\scripts\cargo.ps1 build --release -p rs-shell -j 1
#
# The script:
#   1. Uses `cargo` from PATH when it already exists.
#   2. Otherwise looks in %USERPROFILE%\.cargo\bin, then in a workspace-local
#      `.tools\cargo\bin` (used by portable/dev setups).
#   3. Adds MinGW (gcc + dlltool) to PATH for the x86_64-pc-windows-gnu target.
$ErrorActionPreference = "Stop"

$projectRoot = Split-Path -Parent $PSScriptRoot
$workspaceRoot = Split-Path -Parent $projectRoot
$harnessRoot = Split-Path -Parent $workspaceRoot

$cargoOnPath = Get-Command cargo -ErrorAction SilentlyContinue
if ($cargoOnPath) {
    $cargo = $cargoOnPath.Source
} else {
    $cargoCandidates = @()
    if ($env:CARGO_HOME) { $cargoCandidates += (Join-Path $env:CARGO_HOME "bin\cargo.exe") }
    $cargoCandidates += (Join-Path $env:USERPROFILE ".cargo\bin\cargo.exe")
    $cargoCandidates += (Join-Path $harnessRoot ".tools\cargo\bin\cargo.exe")
    $cargo = $cargoCandidates | Where-Object { Test-Path $_ } | Select-Object -First 1
    if (-not $cargo) {
        throw "cargo not found. Install Rust (rustup) or run from a workspace with .tools\cargo."
    }
    $localTools = Join-Path $harnessRoot ".tools"
    if ($cargo.StartsWith($localTools, [System.StringComparison]::OrdinalIgnoreCase)) {
        if (-not $env:CARGO_HOME) { $env:CARGO_HOME = Join-Path $localTools "cargo" }
        if (-not $env:RUSTUP_HOME) { $env:RUSTUP_HOME = Join-Path $localTools "rustup" }
    }
}

$mingwCandidates = @(
    (Join-Path $env:USERPROFILE "msys64\mingw64\bin"),
    "C:\msys64\mingw64\bin",
    (Join-Path $harnessRoot ".tools\msys2\mingw64\bin")
)
foreach ($mingw in $mingwCandidates) {
    if ((Test-Path $mingw) -and ($env:PATH -notlike "*$mingw*")) {
        $env:PATH = "$mingw;$env:PATH"
    }
}

Push-Location $projectRoot
try {
    & $cargo @args
    exit $LASTEXITCODE
} finally {
    Pop-Location
}
