# Host-local loop (M9 D5): start (or reuse) the local server, publish the
# module, and launch the exported client against it.
#
#   ./scripts/host_local.ps1                    - publish + launch build/export
#   ./scripts/host_local.ps1 -Wipe              - wipe dev data on publish
#   ./scripts/host_local.ps1 -ExportDir <dir> -Module <name>
#
# The server is `cargo xtask host`'s and stays; `cargo xtask host --stop` ends it.
param(
    [string]$ExportDir = "build/export",
    [string]$Module = "rust-engine-dev",
    [switch]$Wipe
)

# Not `$ErrorActionPreference = "Stop"`: to Windows PowerShell each line that
# cargo writes to a redirected stderr is an error.
if (-not (Get-Command cargo -ErrorAction SilentlyContinue)) {
    Write-Host "ERROR: cargo is not found (install Rust: https://rustup.rs)" -ForegroundColor Red
    exit 1
}
$RepoRoot = Split-Path $PSScriptRoot -Parent
$Port = 3100
$ServerUri = "http://127.0.0.1:$Port"

$Exe = Join-Path (Join-Path $RepoRoot $ExportDir) "game.exe"
if (-not (Test-Path $Exe)) {
    Write-Host "ERROR: no exported client at $Exe - run ``cargo xtask package scenes/main.scene`` first" -ForegroundColor Red
    exit 1
}

$hostArgs = @("--port", $Port, "--module", $Module)
if ($Wipe) { $hostArgs += "--wipe" }
Push-Location $RepoRoot
cargo xtask host @hostArgs
Pop-Location
if ($LASTEXITCODE -ne 0) { exit 1 }

# Explicit --connect positionals defeat any stale net_config.ron in the
# export dir (M9 D1: CLI wins over config).
Write-Host "Launching client -> $ServerUri / $Module" -ForegroundColor Green
Start-Process -FilePath $Exe -WorkingDirectory (Split-Path $Exe) `
    -ArgumentList @("--connect", $ServerUri, $Module)
