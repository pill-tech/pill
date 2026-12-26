#!/usr/bin/env bash
# NI-W5's client checks in one boat.dev job (job_start, sandbox size xlarge, no image), run from the repository's root:
# the integrations' audit and roster, the app's typecheck and build, NI-P3/NI-W5's unit and driven tests, the real-app
# contact sheet and DOM audit (test/ni-w5-outward-draft-shots.mjs: the release hub and its stand-in node, built here),
# and layout-lint. The shots land in pill/client/app/test/out/ni-w5-shots (pull it).
#
#   bash pill/client/app/test/ni-w5-boat.sh            every step; exits non-zero when any failed
#   NI_W5_SOFT=1 bash pill/client/app/test/ni-w5-boat.sh   the same, says each step's result in
#                                                       test/out/ni-w5-shots/steps.txt and exits 0 (to pull the shots)
set -uo pipefail

root=$(pwd)
app="$root/pill/client/app"
out="$app/test/out/ni-w5-shots"
mkdir -p "$out"
steps="$out/steps.txt"
: >"$steps"
failed=0
step() {
  local name=$1
  shift
  local t0=$SECONDS
  echo "=== $name" >&2
  if "$@" >"$out/$name.log" 2>&1; then
    echo "PASS $name $((SECONDS - t0))s" | tee -a "$steps" >&2
  else
    echo "FAIL $name $((SECONDS - t0))s (exit $?)" | tee -a "$steps" >&2
    tail -n 60 "$out/$name.log" >&2
    failed=1
  fi
}

# The release hub, the stand-in node and pill-node (layout-lint's Terminal views run a real one), built beside the
# client's steps.
(
  bash pill/scripts/boat-rust-tools.sh >&2 && . pill/scripts/boat-rust-env.sh &&
    cd pill && cargo build --locked --release -p pill-hub --bin pill-hub && cargo build --locked --release -p pill-sync --example stand_in_node &&
    cargo build --locked --release --manifest-path crates/node/Cargo.toml --bin pill-node --target-dir target
) >"$out/cargo.log" 2>&1 &
cargo_pid=$!

# --offline: every manifest validated; the advisory lookups need GitHub (403 without a token in a sandbox).
step audit-integrations node pill/scripts/audit-integrations.mjs --offline
step roster-check node pill/client/app/tools/gen-integrations-roster.mjs --check
step npm-ci-sync npm --prefix pill/client/sync ci --ignore-scripts --no-audit --no-fund
step npm-ci npm --prefix pill/client/app ci --ignore-scripts --no-audit --no-fund
step typecheck npm --prefix pill/client/app run typecheck
step build env CI=1 npm --prefix pill/client/app run build
CHROME=$(sh pill/client/sync/bench/chrome.sh) || { echo "FAIL chrome" | tee -a "$steps"; failed=1; }
export CHROME
step unit bash -c "cd '$app' && node --test --test-concurrency=1 --test-reporter=spec test/ni-p3-asks.test.mjs test/ni-p3-asks-drive.test.mjs"

if wait "$cargo_pid"; then
  echo "PASS cargo" | tee -a "$steps" >&2
  step shots bash -c "cd '$app' && node test/ni-w5-outward-draft-shots.mjs --out '$out'"
  step layout-lint bash -c "cd '$app' && node test/layout-lint.mjs"
else
  echo "FAIL cargo" | tee -a "$steps" >&2
  tail -n 80 "$out/cargo.log" >&2
  failed=1
fi

cat "$steps" >&2
if [ "${NI_W5_SOFT:-0}" = 1 ]; then exit 0; fi
exit "$failed"
