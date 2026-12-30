# Local mirror of .github/workflows/ci.yml. Run before calling work done.
#
#   pwsh scripts/ci_local.ps1            full gate (what CI runs)
#   pwsh scripts/ci_local.ps1 -Quick     check + clippy + fmt, both feature sets
#
# Exit code is non-zero on the first failing step; the step name is printed.
param([switch]$Quick)

$ErrorActionPreference = "Stop"
$RepoRoot = Split-Path $PSScriptRoot -Parent
Set-Location $RepoRoot
$env:CARGO_TERM_COLOR = "always"
# With it set, the build links the SDK's shader compiler (docs/KNOWLEDGE.md).
Remove-Item Env:VULKAN_SDK -ErrorAction Ignore
# CMake 4 refuses shaderc-sys' bundled glslang sources without this (see ci.yml).
if (-not $env:CMAKE_POLICY_VERSION_MINIMUM) { $env:CMAKE_POLICY_VERSION_MINIMUM = "3.5" }
# As in CI: without a Vulkan device or the validation layer the headless tests fail, not skip.
$env:CRUSTY_REQUIRE_GPU_TESTS = "1"
# Git's own bash: the `bash` on PATH can be WSL, which has no cargo and cannot
# read the CRLF line endings of a Windows checkout.
$Bash = Join-Path (git --exec-path) "../../../bin/bash.exe"

function Step($Name, [scriptblock]$Body) {
    Write-Host "`n==> $Name" -ForegroundColor Cyan
    & $Body
    if ($LASTEXITCODE -ne 0) { Write-Host "FAILED: $Name" -ForegroundColor Red; exit $LASTEXITCODE }
}

Step "fmt --check" { cargo fmt --all -- --check }
Step "clippy (default)" { cargo clippy --workspace --lib --bins --tests -- -D warnings }
Step "clippy (editor)"  { cargo clippy --workspace --lib --bins --tests --features editor -- -D warnings }
Step "clippy (offline)" { cargo clippy -p game_client --bins --tests --no-default-features --features no-net-defaults -- -D warnings }
# Alone: a build of the whole workspace has the tools' `asset-disk` in the game too.
Step "clippy (packaged game)" { cargo clippy -p game_client -- -D warnings }

Step "dependencies of the client" { & $Bash scripts/lint_client_deps.sh }

if ($Quick) { Write-Host "`nQuick gate passed." -ForegroundColor Green; exit 0 }

Step "build (default)" { cargo build --workspace }
Step "build (editor)"  { cargo build -p game_client --features editor }
Step "test (default)"  { cargo test --workspace --lib --tests }
Step "test (editor)"   { cargo test --workspace --lib --tests --features editor }
# What must not compile, too: a panel that writes into its scene.
Step "test (examples)" { cargo test -p rust_engine --features editor --doc }

Step "graph crates standalone" { cargo check -p node_graph_types -p node_graph_exec -p curve_asset }
Step "wasm32 game_shared, schema"   { cargo check -p game_shared -p schema --target wasm32-unknown-unknown }
Step "wasm32 graph crates"  { cargo check -p node_graph_types -p node_graph_exec -p curve_asset --target wasm32-unknown-unknown }
Step "SpacetimeDB module"   { cargo build --locked --manifest-path server/game_module/Cargo.toml --target wasm32-unknown-unknown }

Step "design lint" { & $Bash scripts/lint_design.sh }

# On this machine's own GPU. Here `verify` compares counters and checks that
# each capture was drawn; images are compared on Linux, the reference
# platform.
Step "visual verification" { cargo xtask verify }
Step "packaged game" { cargo xtask verify --packaged }
Step "windowed smoke test" { cargo xtask smoke }

Write-Host "`nFull gate passed." -ForegroundColor Green
