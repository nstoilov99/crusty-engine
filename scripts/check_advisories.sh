#!/usr/bin/env bash
# Fails when a package in one of our lockfiles has a security or soundness
# advisory that deny.toml does not name. Needs cargo-deny:
#   cargo install --locked cargo-deny
set -euo pipefail
cd "$(dirname "$0")/.."

failed=0
for lock in Cargo.lock server/{game_module,idc_check/sender,idc_check/receiver}/Cargo.lock; do
  echo "==> $lock"
  # `--allow`: no warnings for `idc_check`, which has no `heapless` to ignore.
  cargo deny --locked --all-features --manifest-path "${lock%.lock}.toml" \
    --config "$PWD/deny.toml" check --allow advisory-not-detected advisories || failed=1
done
exit $failed
