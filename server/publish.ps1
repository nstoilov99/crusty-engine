# Publish the game module to a SpacetimeDB server elsewhere, with your login
# (M9 D3). A local server is `cargo xtask host`. The world has one zone: it
# refuses one of several.
#   ./publish.ps1 -Server <uri> -Module <name>         - keeps data
#   ./publish.ps1 -Server <uri> -Module <name> -Wipe   - clears all data
param(
    [Parameter(Mandatory)][string]$Server,
    [switch]$Wipe,
    [string]$Module = "rust-engine-dev"
)

# Not `$ErrorActionPreference = "Stop"`: to Windows PowerShell each line that
# cargo writes to a piped stderr is an error.
if (-not (Get-Command spacetime -ErrorAction SilentlyContinue)) {
    Write-Error "the spacetime CLI is not found (install it: https://spacetimedb.com/install)"
    exit 1
}

if (-not (Get-Command cargo -ErrorAction SilentlyContinue)) {
    Write-Error "cargo is not found (install Rust: https://rustup.rs)"
    exit 1
}

if ($Module -notmatch '^[a-z0-9]+(-[a-z0-9]+)*$') {
    Write-Error "invalid module name '$Module' (must match ^[a-z0-9]+(-[a-z0-9]+)*$)"
    exit 1
}

# In this checkout, whatever folder the caller is in. `-LiteralPath`, because a
# folder's name may have brackets.
function Invoke-InRepo([scriptblock]$Command) {
    Push-Location -LiteralPath (Split-Path $PSScriptRoot -Parent) -ErrorAction Stop
    try { & $Command } finally { Pop-Location }
}

# Builds the program that sends the world's collision and abilities, and looks at their
# files, the server's address, the login, and whether the database is of a world of one
# zone and, unless it is wiped, of this protocol. Before the publish: afterwards the server
# has no collision and lets nobody in.
$checkArgs = @(if ($Wipe) { "--wipe" })
Invoke-InRepo {
    cargo xtask fill-collision --check @checkArgs --server $Server --module $Module
}
if ($LASTEXITCODE -ne 0) {
    Write-Error "nothing was published, see above (exit $LASTEXITCODE)"
    exit 1
}

# --yes skips the prompts about data loss and about a server that is not local
# (M9.5: scripted Maincloud publish).
$modArgs = @("publish", "--server", $Server, "--module-path", "$PSScriptRoot/game_module", $Module, "--yes")
if ($Wipe) { $modArgs += "--delete-data=always" }
& spacetime @modArgs
if ($LASTEXITCODE -ne 0) {
    Write-Error "spacetime publish failed (exit $LASTEXITCODE)"
    exit $LASTEXITCODE
}

# M9 D4: `init` only runs on the first publish - stamp the build id every
# time so Config tracks the deployed WASM. Soft stamp: failure is a warning.
$callArgs = @("call", "--server", $Server, $Module, "set_build_id")
& spacetime @callArgs
if ($LASTEXITCODE -ne 0) {
    Write-Warning "set_build_id call failed (exit $LASTEXITCODE) - Config.build_id may be stale"
}

# Until this has succeeded once, the server lets nobody in.
Invoke-InRepo {
    cargo xtask fill-collision --server $Server --module $Module
}
if ($LASTEXITCODE -ne 0) {
    Write-Error "sending the collision or the abilities failed (exit $LASTEXITCODE) - run this script again"
    exit 1
}

# Explicit success: a warn-only set_build_id failure must not leak its exit
# code to the build dialog.
exit 0
