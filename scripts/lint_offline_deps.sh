#!/usr/bin/env bash
# The offline client (game_client without the `net` feature) must not contain
# the networking stack. Runs in CI and Git Bash.
set -euo pipefail
cd "$(dirname "${BASH_SOURCE[0]}")/.."

# Dependencies of every system, so that Linux also answers for Windows. In a
# variable, so that a failing cargo is an error and not an empty list.
tree=$(cargo tree --locked -p game_client --no-default-features --features hud,graph-scripting \
  -e normal --target all --prefix none -f '{p}')

if found=$(grep -E '^(spacetimedb-sdk|tokio) ' <<<"$tree" | sort -u); then
  echo "lint_offline_deps: the offline client depends on:"
  echo "$found"
  exit 1
fi
echo "lint_offline_deps: OK"
