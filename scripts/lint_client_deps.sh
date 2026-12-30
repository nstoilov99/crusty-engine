#!/usr/bin/env bash
# What the client must not contain: the networking stack without the `net`
# feature, and what imports models in the game that a player gets. And that
# `schema`, which the server module uses too, stays free of the engine. Runs in
# CI and Git Bash.
set -euo pipefail
cd "$(dirname "${BASH_SOURCE[0]}")/.."

# lacks <name> <crates, as a|b> <cargo tree options>
lacks() {
  local name=$1 crates=$2 tree found
  shift 2
  # Both systems we build for, so that Linux also answers for Windows. Not `all`:
  # js-sys names tokio for Emscripten.
  tree=$(cargo tree --locked "$@" \
    -e normal,build --target x86_64-unknown-linux-gnu --target x86_64-pc-windows-msvc --prefix none -f '{p}')
  # grep exits 1 when nothing matches; anything above is an error.
  found=$(grep -E "^($crates) " <<<"$tree") || [[ $? -eq 1 ]]
  if [[ -n "$found" ]]; then
    echo "lint_client_deps: $name depends on:"
    echo "$found"
    exit 1
  fi
}

lacks "the offline client" "spacetimedb-sdk|tokio" -p game_client --no-default-features --features no-net-defaults
lacks "the game" "rules|gltf|tobj|ufbx" -p game_client
lacks "schema" "rust_engine|game_shared|hecs|serde" -p schema
echo "lint_client_deps: OK"
