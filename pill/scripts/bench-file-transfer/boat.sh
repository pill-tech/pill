#!/usr/bin/env bash
# The whole benchmark in one boat.dev job (never run on a laptop): builds pill-hub (release), @pill/sync and the app's
# transfer code, fetches pill-link at the pinned commit into a throwaway folder (its `cf/` npm ci'd; the bench overlay
# is copied into it, pill-link's own files untouched), runs the harness's unit tests, then the benchmark, and prints
# the Markdown report and the results JSON (gzip, base64) between ==ARTIFACT <name>== markers. Any failing step fails
# the job, so its exit status is the receipt.
#
#   job_start(command: "bash pill/scripts/bench-file-transfer/boat.sh [run.mjs args]", sandbox: { folder: <repo> })
#
# BENCH_SKIP_BENCH=1 stops after the unit tests. The pinned pill-link commit is pill-link-patches/BASE (e076cd1 without
# one); PILL_LINK_REF overrides it. The patches in pill-link-patches/ (PILL_LINK_PATCHES to change, `none` for none)
# are applied on top of it.
set -euo pipefail
BENCH="$(cd "$(dirname "$0")" && pwd)"
PILL="$(cd "$BENCH/../.." && pwd)"
PILL_LINK_REF="${PILL_LINK_REF:-$(cat "$BENCH/pill-link-patches/BASE" 2>/dev/null || echo e076cd1)}"
WORK="$(mktemp -d)"
trap 'rm -rf "$WORK"' EXIT
export WRANGLER_SEND_METRICS=false CI=1
t0=$(date +%s)
step() { echo "== $(( $(date +%s) - t0 ))s  $*"; }

step "machine: $(nproc) cpus, $(free -g | awk '/Mem:/{print $2}') GiB, node $(node --version)"

step "pill-hub (release)"
(
  cd "$PILL"
  # shellcheck disable=SC1091
  . scripts/boat-rust-env.sh
  # Two jobs first (an opt-level 3 compile of pill-proto alone runs to GBs: three at once were killed out of memory on
  # an 8 GB box); killed again, the rest goes one at a time, keeping what was built (boat-rust-env.sh's own count).
  build() { cargo build --release --locked -p pill-hub --bin pill-hub >"$WORK/cargo.log" 2>&1; }
  if ! CARGO_BUILD_JOBS="${BENCH_CARGO_JOBS:-2}" build; then
    grep -q "SIGKILL" "$WORK/cargo.log" || { tail -60 "$WORK/cargo.log"; exit 1; }
    echo "   killed out of memory at ${BENCH_CARGO_JOBS:-2} jobs: going on with 1"
    CARGO_BUILD_JOBS=1 build || { tail -60 "$WORK/cargo.log"; exit 1; }
  fi
  tail -2 "$WORK/cargo.log"
)
test -x "$PILL/target/release/pill-hub"

step "@pill/sync (npm ci + tsc) and the app's transfer code"
(
  cd "$PILL/client/sync"
  npm ci --no-audit --no-fund --loglevel=error
  node node_modules/typescript/bin/tsc -p .
)
(
  cd "$BENCH"
  rm -rf .build
  "$PILL/client/sync/node_modules/.bin/tsc" -p tsconfig.transfer.json
)
test -f "$BENCH/.build/app/src/attach/transfer.js"

step "pill-link $PILL_LINK_REF (throwaway clone) + cf npm ci"
git clone --quiet https://github.com/pill-tech/pill-link.git "$WORK/pill-link"
git -C "$WORK/pill-link" checkout --quiet "$PILL_LINK_REF"
# pill-link changes not on its origin yet ride along as patches (git format-patch, in order) on top of the pin:
# the pill commit alone then pins every byte the run used.
PATCHES="${PILL_LINK_PATCHES:-$BENCH/pill-link-patches}"
if [ "$PATCHES" != none ] && [ -d "$PATCHES" ] && ls "$PATCHES"/*.patch >/dev/null 2>&1; then
  git -C "$WORK/pill-link" -c user.name=bench -c user.email=bench@localhost am --quiet --committer-date-is-author-date "$PATCHES"/*.patch
  echo "   applied $(ls "$PATCHES"/*.patch | wc -l) pill-link patch(es): $(git -C "$WORK/pill-link" log --oneline -1)"
fi
export BENCH_PILL_LINK_COMMIT="$(git -C "$WORK/pill-link" rev-parse --short=7 HEAD)"
(
  cd "$WORK/pill-link/cf"
  npm ci --no-audit --no-fund --loglevel=error
)

step "unit tests"
(
  cd "$BENCH"
  ut=0
  node --test "test/*.test.mjs" >"$WORK/unit.log" 2>&1 || ut=$?
  grep -E "^(✔|✖|ℹ (tests|pass|fail))" "$WORK/unit.log" || true
  [ "$ut" = 0 ] || { tail -80 "$WORK/unit.log"; exit 1; }
)

if [ "${BENCH_SKIP_BENCH:-}" = 1 ]; then
  step "skipping the benchmark (BENCH_SKIP_BENCH=1)"
  exit 0
fi

cd "$BENCH"
if [ "${BENCH_SMOKE:-1}" = 1 ]; then
  step "smoke: 256 KiB, one run, each kind of way (stops the job early if the wiring is wrong)"
  node run.mjs --pill-link-cf="$WORK/pill-link/cf" --hub-bin="$PILL/target/release/pill-hub" --transports=lan,tailscale-local,pill-link-eu --sizes=256k --runs=1 --warmup=0 --run-id=smoke --no-profile \
    || { cat results/smoke.md 2>/dev/null; exit 1; }
  rm -f results/smoke.json results/smoke.md
fi

step "benchmark"
status=0
node run.mjs --pill-link-cf="$WORK/pill-link/cf" --hub-bin="$PILL/target/release/pill-hub" "$@" || status=$?
step "benchmark exited $status"

latest="$(ls -t results/*.json 2>/dev/null | head -1 || true)"
if [ -n "$latest" ]; then
  cat "${latest%.json}.md"
  emit() { echo "==ARTIFACT $1=="; base64 -w0 "$2"; echo; echo "==END=="; }
  gzip -9 -c "$latest" > "$WORK/results.json.gz"
  emit "$(basename "$latest").gz" "$WORK/results.json.gz"
  emit "$(basename "${latest%.json}.md")" "${latest%.json}.md"
  # Against the baseline (and any rung results committed beside it, in name order): the hillclimb's table.
  base="$(ls results/baseline-*.json 2>/dev/null | head -1 || true)"
  if [ -n "$base" ] && [ "$base" != "$latest" ]; then
    args=("baseline=$base")
    for r in $(ls results/rung*.json 2>/dev/null | sort); do [ "$r" != "$latest" ] && args+=("$(basename "${r%.json}")=$r"); done
    args+=("this=$latest")
    node lib/compare.mjs "${args[@]}" --out="$WORK/compare.md" || true
    [ -f "$WORK/compare.md" ] && emit "compare-$(basename "${latest%.json}").md" "$WORK/compare.md"
  fi
fi
exit "$status"
