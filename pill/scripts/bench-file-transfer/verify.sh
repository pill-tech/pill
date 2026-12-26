#!/usr/bin/env bash
# One boat.dev job per commit of the transfer-perf hillclimb (never on a laptop): the benchmark (boat.sh, which builds
# pill-hub in release; run.mjs args passed through), then the Rust tests of what the hillclimb touches, in release so
# they reuse that build's dependencies (the vendored pill-link crypto and client crates; pill-hub's relay and /e2e
# tests), then the @pill/sync tests of the tunnel, the pacer and the lines through a relay against the real stand-ins.
# Any failing step fails the job: its exit status is the receipt. The Rust tests run in the dev profile (pill-hub's
# test binary in release is killed out of memory on an 8 GB box), retried at one job when killed.
#
#   job_start(command: "bash pill/scripts/bench-file-transfer/verify.sh [run.mjs args]", sandbox: { folder: <repo> })
#
# VERIFY_SKIP_BENCH=1 runs the tests only (boat.sh still builds and runs the harness's unit tests).
set -euo pipefail
BENCH="$(cd "$(dirname "$0")" && pwd)"
PILL="$(cd "$BENCH/../.." && pwd)"
t0=$(date +%s)
step() { echo "== verify $(( $(date +%s) - t0 ))s  $*"; }

status=0
if [ "${VERIFY_SKIP_BENCH:-}" = 1 ]; then
  BENCH_SKIP_BENCH=1 bash "$BENCH/boat.sh" || status=$?
else
  bash "$BENCH/boat.sh" "$@" || status=$?
fi
step "boat.sh exited $status"
[ "$status" = 0 ] || exit "$status"

cd "$PILL"
# shellcheck disable=SC1091
. scripts/boat-rust-env.sh
export CARGO_BUILD_JOBS="${BENCH_CARGO_JOBS:-2}"
log="$(mktemp)"
run() {
  local what="$1"
  shift
  step "$what"
  if ! "$@" >"$log" 2>&1; then
    grep -E "^test .*FAILED|panicked|^error|^failures:|^---- " "$log" | head -60 || true
    tail -60 "$log"
    return 1
  fi
  grep -E "^test result" "$log" || tail -5 "$log"
}
# In the dev profile: pill-hub's test binary at opt-level 3 is killed out of memory on an 8 GB box (two jobs, then one).
dev() {
  local what="$1"
  shift
  CARGO_BUILD_JOBS="${BENCH_CARGO_JOBS:-2}" run "$what" "$@" && return 0
  CARGO_BUILD_JOBS=1 run "$what (again, one job)" "$@"
}
dev "cargo test: pill-link-crypto, pill-link-client (vendored)" cargo test --locked -p pill-link-crypto -p pill-link-client
dev "cargo test: pill-hub attachments, relay, file_stream, front (lib)" cargo test --locked -p pill-hub --lib -- attachments:: relay:: file_stream:: front::
dev "cargo test: pill-proto client (features)" cargo test --locked -p pill-proto --lib -- client::
dev "cargo test: pill-hub tests/link/relay.rs" cargo test --locked -p pill-hub --test link relay::
dev "cargo test: pill-hub tests/link/e2e.rs" cargo test --locked -p pill-hub --test link e2e::
dev "cargo test: binary line frames (pill-proto client::, pill-sync codec:: raw:: feed::)" \
  cargo test --locked -p pill-proto -p pill-sync --lib -- client:: codec:: raw:: feed::
dev "cargo test: pill-record tests/deliverables/inline_chips.rs" cargo test --locked -p pill-record --test deliverables inline_chips::
dev "cargo test: pill-sync tests/commands.rs + held_commands.rs" cargo test --locked -p pill-sync --test commands --test held_commands

step "@pill/sync stand-ins (release) and the tunnel / pacer / relay-line tests"
(
  cd client/sync
  cargo build --quiet --release --locked --manifest-path ../../Cargo.toml -p pill-sync --example stand_in --example stand_in_node >"$log" 2>&1 \
    || CARGO_BUILD_JOBS=1 cargo build --quiet --release --locked --manifest-path ../../Cargo.toml -p pill-sync --example stand_in --example stand_in_node >"$log" 2>&1 || { tail -40 "$log"; exit 1; }
  cargo build --quiet --release --locked --manifest-path ../../Cargo.toml -p pill-link-server --bin pill-link >"$log" 2>&1 \
    || CARGO_BUILD_JOBS=1 cargo build --quiet --release --locked --manifest-path ../../Cargo.toml -p pill-link-server --bin pill-link >"$log" 2>&1 || { tail -40 "$log"; exit 1; }
  node node_modules/typescript/bin/tsc -p .
  tests=(relay relay-v2 relay-fragment-liveness relay-pace pace real-hub direct-origin version binary-bytes frames)
  files=()
  for t in "${tests[@]}"; do files+=("dist/test/$t.test.js"); done
  node --test --test-concurrency=1 --test-timeout=180000 "${files[@]}" >"$log" 2>&1 || { grep -E "^✖|not ok" "$log" | head -40; tail -80 "$log"; exit 1; }
  grep -E "^ℹ (tests|pass|fail)" "$log"
)
step "app: transfer (pipelined pieces and reads) and relay pacing"
(
  cd client/app
  npm ci --no-audit --no-fund --loglevel=error >"$log" 2>&1 || { tail -40 "$log"; exit 1; }
  node --test --test-concurrency=1 --test-timeout=180000 test/pasted-files.test.mjs test/relay-upload-pacing.test.mjs test/wiki-upload-pacing.test.mjs test/ask-media.test.mjs test/ask-comment-attachments.test.mjs test/held.test.mjs test/relay-read-pieces.test.mjs test/binary-bytes.test.mjs >"$log" 2>&1 || { grep -E "^✖|not ok" "$log" | head -40; tail -80 "$log"; exit 1; }
  grep -E "^ℹ (tests|pass|fail)" "$log"
)
step "all green"
