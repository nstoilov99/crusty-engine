#!/usr/bin/env bash
# The offline client (game_client without the `net` feature) must not contain
# the networking stack. Runs in CI and Git Bash.
set -euo pipefail
cd "$(dirname "${BASH_SOURCE[0]}")/.."

# Both systems we build for, so that Linux also answers for Windows. Not `all`:
# js-sys names tokio for Emscripten.
tree=$(cargo tree --locked -p game_client --no-default-features --features no-net-defaults \
  -e normal,build --target x86_64-unknown-linux-gnu --target x86_64-pc-windows-msvc --prefix none -f '{p}')

# grep exits 1 when nothing matches; anything above is an error.
found=$(grep -E '^(spacetimedb-sdk|tokio) ' <<<"$tree") || [[ $? -eq 1 ]]
if [[ -n "$found" ]]; then
  echo "lint_offline_deps: the offline client depends on:"
  echo "$found"
  exit 1
fi
echo "lint_offline_deps: OK"
