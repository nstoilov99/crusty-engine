# Packaged smoke test (M9.5 P1): wipe-publish the module to an isolated
# smoke database, launch the exported client against it, and assert - SQL
# as primary truth, client log as corroboration - connect + own-entity
# spawn, then that a hard kill clears the session server-side (M5 cleanup).
# Deterministic: exit 0 only if every assertion passes. No interaction.
#
#   ./scripts/smoke_packaged.ps1              - smoke build/export
#   ./scripts/smoke_packaged.ps1 -Export      - run standalone export first
#   ./scripts/smoke_packaged.ps1 -ExportDir <dir> -Module <name>
#
# The server is `cargo xtask host`'s, on a port of its own: it has its own
# data and login, and is stopped at the end. No other SpacetimeDB is touched.
param(
    [string]$ExportDir = "build/export",
    [string]$Module = "rust-engine-smoke",
    [switch]$Export
)

$RepoRoot = Split-Path $PSScriptRoot -Parent
$Port = 3010
$ServerUri = "http://127.0.0.1:$Port"
$CliConfig = Join-Path $RepoRoot ".spacetime/$Port/cli.toml"
$SmokeDir = Join-Path $RepoRoot "build/smoke"
$ClientLog = Join-Path $SmokeDir "client.log"
$ClientErr = Join-Path $SmokeDir "client.err"

New-Item -ItemType Directory -Force -Path $SmokeDir | Out-Null
Remove-Item $ClientLog, $ClientErr -Force -ErrorAction SilentlyContinue

function Invoke-Host {
    Push-Location $RepoRoot
    cargo xtask host --port $Port @args
    Pop-Location
}

Invoke-Host --module $Module --wipe
if ($LASTEXITCODE -ne 0) {
    Write-Host "ERROR: the server did not start or publish" -ForegroundColor Red
    Invoke-Host --stop
    exit 1
}

# After the publish: the export writes over tracked files, and the build stamp
# of a module built from then on would say "-dirty" where the client's does not.
if ($Export) {
    & (Join-Path $RepoRoot "scripts/export_windows.ps1") -OutputDir $ExportDir -Target standalone
    if ($LASTEXITCODE -ne 0) {
        Write-Host "ERROR: export failed" -ForegroundColor Red
        Invoke-Host --stop
        exit 1
    }
}

$Exe = Join-Path (Join-Path $RepoRoot $ExportDir) "game.exe"
if (-not (Test-Path $Exe)) {
    Write-Host "ERROR: no exported client at $Exe - run scripts/export_windows.ps1 (or pass -Export)" -ForegroundColor Red
    Invoke-Host --stop
    exit 1
}

# An identity of its own, and a new one: the server's keys differ between
# checkouts, and it refuses a login that another one gave out. The path is the
# one of `credentials_key` in game_client_net/src/client.rs.
$NetId = "smoke"
Remove-Item -Force -ErrorAction SilentlyContinue `
    (Join-Path $env:USERPROFILE ".spacetimedb_client_credentials/rust-engine-$Module-$NetId")

# Data rows of `select entity_id, session from player` (skips header/rule).
function Get-PlayerRows {
    $out = spacetime --config-path $CliConfig sql --server $ServerUri $Module "select entity_id, session from player" 2>$null | Out-String
    @($out -split "`r?`n" | Where-Object { $_ -match '^\s*\d+\s*\|' })
}

function Read-ClientLog {
    try {
        $c = Get-Content $ClientLog -Raw -ErrorAction Stop
        if ($null -eq $c) { "" } else { $c }
    } catch { "" }
}

Write-Host "Launching client -> $ServerUri / $Module" -ForegroundColor Green
$proc = Start-Process -FilePath $Exe -WorkingDirectory (Split-Path $Exe) `
    -ArgumentList @("--connect", $ServerUri, $Module, "--net-id", $NetId) `
    -RedirectStandardOutput $ClientLog -RedirectStandardError $ClientErr -PassThru

$failures = @()

# --- Assertion 1: connect + spawn (server truth), 30 s budget -------------
$PollTrace = Join-Path $SmokeDir "poll_trace.txt"
$spawned = $false
$waited = 0
while ($waited -lt 30) {
    if ($proc.HasExited) { break }
    # @() at the call site: function return unrolls a 1-element array to a
    # scalar string, and indexing a string yields a char.
    $rows = @(Get-PlayerRows)
    Add-Content $PollTrace "$(Get-Date -Format HH:mm:ss.fff) rows=$($rows.Count) [$($rows -join ' / ')]"
    if ($rows.Count -eq 1 -and $rows[0] -match '\(some') { $spawned = $true; break }
    Start-Sleep -Seconds 1
    $waited += 1
}
if ($spawned) {
    Write-Host "PASS: player row with live session (${waited}s)" -ForegroundColor Green
} elseif ($proc.HasExited) {
    $failures += "client exited early (code $($proc.ExitCode)) - see $ClientLog / $ClientErr"
} else {
    $failures += "no live player session within 30s"
}

# --- Assertion 2: client log markers (corroboration), 10 s budget ---------
if ($spawned) {
    $markers = @("net: in world as", "net: local player bound to entity")
    $waited = 0
    while ($waited -lt 10) {
        $log = Read-ClientLog
        $missing = @($markers | Where-Object { -not $log.Contains($_) })
        if ($missing.Count -eq 0) { break }
        Start-Sleep -Seconds 1
        $waited += 1
    }
    if ($missing.Count -eq 0) {
        Write-Host "PASS: client log markers present" -ForegroundColor Green
    } else {
        $failures += "client log missing marker(s): $($missing -join ', ')"
    }
    # Only a hard failure with -Export: then exporter and publisher ran from
    # the same tree and the stamps must agree. A pre-existing export may
    # legitimately be older than the just-published module.
    if ((Read-ClientLog).Contains("WARNING: build mismatch")) {
        if ($Export) {
            $failures += "build mismatch despite same-tree export+publish - stamping pipeline regressed"
        } else {
            Write-Host "WARN: build mismatch (export predates this publish; rerun with -Export for the strict gate)" -ForegroundColor Yellow
        }
    } else {
        Write-Host "PASS: no build mismatch warning" -ForegroundColor Green
    }
}

# --- Assertion 3: crash-disconnect clears session, 15 s budget ------------
if (-not $proc.HasExited) {
    Stop-Process -Id $proc.Id -Force
    Write-Host "Client killed (socket drop) - waiting for server-side cleanup..."
    $cleared = $false
    $waited = 0
    while ($waited -lt 15) {
        $rows = @(Get-PlayerRows)
        if ($rows.Count -ge 1 -and -not ($rows -match '\(some')) { $cleared = $true; break }
        Start-Sleep -Seconds 1
        $waited += 1
    }
    if ($cleared) {
        Write-Host "PASS: session cleared after kill (${waited}s)" -ForegroundColor Green
    } else {
        $failures += "session not cleared within 15s of client kill"
    }
}

# --- Report ---------------------------------------------------------------
# Post-mortem snapshot next to the client log.
spacetime --config-path $CliConfig sql --server $ServerUri $Module "select entity_id, session from player" 2>$null |
    Out-File (Join-Path $SmokeDir "player_rows.txt")
Invoke-Host --stop

Write-Host ""
if ($failures.Count -eq 0) {
    Write-Host "SMOKE PASS" -ForegroundColor Green
    exit 0
}
foreach ($f in $failures) { Write-Host "FAIL: $f" -ForegroundColor Red }
Write-Host "SMOKE FAIL ($($failures.Count) assertion(s)) - artifacts in $SmokeDir" -ForegroundColor Red
exit 1
