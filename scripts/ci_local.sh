#!/usr/bin/env bash
# Local mirror of .github/workflows/ci.yml. Run before calling work done.
#
#   bash scripts/ci_local.sh            full gate (what CI runs)
#   bash scripts/ci_local.sh --quick    check + clippy + fmt, both feature sets
#
# Exits non-zero on the first failing step and names it.
set -euo pipefail
cd "$(dirname "$0")/.."
export CARGO_TERM_COLOR=always
# CMake 4 refuses shaderc-sys' bundled glslang sources without this (see ci.yml).
export CMAKE_POLICY_VERSION_MINIMUM="${CMAKE_POLICY_VERSION_MINIMUM:-3.5}"
# As in CI: without a Vulkan device or the validation layer the headless tests fail, not skip.
export CRUSTY_REQUIRE_GPU_TESTS=1

step() { local name=$1; shift; printf '\n==> %s\n' "$name"; "$@" || { printf 'FAILED: %s\n' "$name"; exit 1; }; }

step "fmt --check"      cargo fmt --all -- --check
step "clippy (default)" cargo clippy --workspace --lib --bins --tests -- -D warnings
step "clippy (editor)"  cargo clippy --workspace --lib --bins --tests --features editor -- -D warnings
step "clippy (offline)" cargo clippy -p game_client --bins --tests --no-default-features --features no-net-defaults -- -D warnings
# Alone: a build of the whole workspace has the tools' `asset-disk` in the game too.
step "clippy (packaged game)" cargo clippy -p game_client -- -D warnings
step "dependencies of the client" bash scripts/lint_client_deps.sh

if [[ "${1:-}" == "--quick" ]]; then echo; echo "Quick gate passed."; exit 0; fi

step "build (default)"  cargo build --workspace
step "build (editor)"   cargo build -p game_client --features editor
step "test (default)"   cargo test --workspace --lib --tests
step "test (editor)"    cargo test --workspace --lib --tests --features editor
# What must not compile, too: a panel that writes into its scene.
step "test (examples)"  cargo test -p rust_engine --features editor --doc

step "graph crates standalone" cargo check -p node_graph_types -p node_graph_exec -p curve_asset
step "wasm32 game_shared, schema"  cargo check -p game_shared -p schema --target wasm32-unknown-unknown
step "wasm32 graph crates" cargo check -p node_graph_types -p node_graph_exec -p curve_asset --target wasm32-unknown-unknown
step "SpacetimeDB module"  cargo build --locked --manifest-path server/game_module/Cargo.toml --target wasm32-unknown-unknown

step "design lint" bash scripts/lint_design.sh
step "visual verification" cargo xtask verify
step "packaged game" cargo xtask verify --packaged
step "windowed smoke test" cargo xtask smoke

echo; echo "Full gate passed."
