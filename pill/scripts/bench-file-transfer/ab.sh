#!/usr/bin/env bash
# Two pill trees (a code before and after), A/B on one boat.dev machine with drift cancelled: both are built once (one
# shared cargo target, each hub binary kept), each with its own pill-link (that tree's pinned commit, its
# pill-link-patches/BASE or e076cd1, + its pill-link-patches/), then the benchmark alternates them in rounds (A B, B A,
# A B, ...), each round every cell once
# after a warmup, and each code's rounds are pooled (lib/pool.mjs). A machine that slows down mid-job slows both.
# Never on a laptop.
#
#   job_start(command: "bash ab.sh <A pill-repo root> <B pill-repo root> [rounds] [run.mjs args]", sandbox: {...})
#
# A_LABEL / B_LABEL name them (phase1 / phase2), A_COMMIT / B_COMMIT their pill commits. A_PILL_LINK_REF /
# B_PILL_LINK_REF override a tree's pill-link commit (PILL_LINK_REF both), A_PILL_LINK_PATCHES / B_PILL_LINK_PATCHES its
# patches folder (`none`: no patches), e.g. Phase 2 as pill origin/main on pill-link d091627 with none. Prints the pooled results
# (gzip+base64), the compare table and the closing report (lib/final_report.mjs, A as Phase 1 and B as Phase 2) as
# ==ARTIFACT== blocks. Exits non-zero if any round failed.
set -uo pipefail
A="$(cd "$1" && pwd)"
B="$(cd "$2" && pwd)"
ROUNDS="${3:-3}"
shift 3 || shift $#
ARGS=("$@")
A_LABEL="${A_LABEL:-phase1}"
B_LABEL="${B_LABEL:-phase2}"
WORK="$(mktemp -d)"
trap 'rm -rf "$WORK"' EXIT
export WRANGLER_SEND_METRICS=false CI=1 CARGO_TARGET_DIR="$WORK/target"
t0=$(date +%s)
step() { echo "== ab $(( $(date +%s) - t0 ))s  $*"; }
step "machine: $(nproc) cpus, $(free -g | awk '/Mem:/{print $2}') GiB, node $(node --version)"

setup() {
  local tree="$1" tag="$2"
  local upper ref patches
  upper="$(echo "$tag" | tr a-z A-Z)"
  ref="$(eval echo "\${${upper}_PILL_LINK_REF:-}")"
  ref="${ref:-${PILL_LINK_REF:-$(cat "$tree/pill/scripts/bench-file-transfer/pill-link-patches/BASE" 2>/dev/null || echo e076cd1)}}"
  patches="$(eval echo "\${${upper}_PILL_LINK_PATCHES:-}")"
  patches="${patches:-$tree/pill/scripts/bench-file-transfer/pill-link-patches}"
  step "$tag: pill-hub (release)"
  (
    cd "$tree/pill"
    # shellcheck disable=SC1091
    . scripts/boat-rust-env.sh
    build() { cargo build --release --locked -p pill-hub --bin pill-hub >"$WORK/cargo-$tag.log" 2>&1; }
    CARGO_BUILD_JOBS="${BENCH_CARGO_JOBS:-2}" build || CARGO_BUILD_JOBS=1 build || { tail -60 "$WORK/cargo-$tag.log"; exit 1; }
  ) || return 1
  cp "$CARGO_TARGET_DIR/release/pill-hub" "$WORK/hub-$tag"
  step "$tag: @pill/sync and the app's transfer code"
  (cd "$tree/pill/client/sync" && npm ci --no-audit --no-fund --loglevel=error >/dev/null && node node_modules/typescript/bin/tsc -p .) || return 1
  (cd "$tree/pill/scripts/bench-file-transfer" && rm -rf .build && "$tree/pill/client/sync/node_modules/.bin/tsc" -p tsconfig.transfer.json) || return 1
  step "$tag: pill-link $ref + patches ($patches)"
  git clone --quiet https://github.com/pill-tech/pill-link.git "$WORK/link-$tag" || return 1
  git -C "$WORK/link-$tag" checkout --quiet "$ref" || return 1
  if [ "$patches" != none ] && ls "$patches"/*.patch >/dev/null 2>&1; then
    git -C "$WORK/link-$tag" -c user.name=bench -c user.email=bench@localhost am --quiet --committer-date-is-author-date "$patches"/*.patch || return 1
    echo "   $(ls "$patches"/*.patch | wc -l) patch(es): $(git -C "$WORK/link-$tag" log --oneline -1)"
  else
    echo "   no patches: $(git -C "$WORK/link-$tag" log --oneline -1)"
  fi
  (cd "$WORK/link-$tag/cf" && npm ci --no-audit --no-fund --loglevel=error >/dev/null) || return 1
}
setup "$A" a || exit 1
setup "$B" b || exit 1

status=0
round() {
  local tree="$1" tag="$2" label="$3" commit="$4" k="$5"
  step "round $k: $label"
  (
    cd "$tree/pill/scripts/bench-file-transfer"
    BENCH_PILL_COMMIT="$commit" BENCH_PILL_LINK_COMMIT="$(git -C "$WORK/link-$tag" rev-parse --short=7 HEAD)" \
      node run.mjs --pill-link-cf="$WORK/link-$tag/cf" --hub-bin="$WORK/hub-$tag" --runs=1 --run-id="ab-$label-r$k" "${ARGS[@]}" >"$WORK/round-$label-$k.log" 2>&1
  ) || { status=1; tail -30 "$WORK/round-$label-$k.log"; }
  grep -E "INTEGRITY FAIL" "$WORK/round-$label-$k.log" && status=1
  cp "$tree/pill/scripts/bench-file-transfer/results/ab-$label-r$k.json" "$WORK/" 2>/dev/null || status=1
}
for k in $(seq 1 "$ROUNDS"); do
  if [ $((k % 2)) = 1 ]; then
    round "$A" a "$A_LABEL" "${A_COMMIT:-a}" "$k"; round "$B" b "$B_LABEL" "${B_COMMIT:-b}" "$k"
  else
    round "$B" b "$B_LABEL" "${B_COMMIT:-b}" "$k"; round "$A" a "$A_LABEL" "${A_COMMIT:-a}" "$k"
  fi
done

BENCH="$B/pill/scripts/bench-file-transfer"
step "pooling $ROUNDS rounds each"
node "$BENCH/lib/pool.mjs" --out="$WORK/ab-$A_LABEL.json" "$WORK"/ab-"$A_LABEL"-r*.json || status=1
node "$BENCH/lib/pool.mjs" --out="$WORK/ab-$B_LABEL.json" "$WORK"/ab-"$B_LABEL"-r*.json || status=1
emit() { echo "==ARTIFACT $1=="; base64 -w0 "$2"; echo; echo "==END=="; }
for l in "$A_LABEL" "$B_LABEL"; do
  [ -f "$WORK/ab-$l.json" ] && gzip -9 -c "$WORK/ab-$l.json" >"$WORK/ab-$l.json.gz" && emit "ab-$l.json.gz" "$WORK/ab-$l.json.gz"
done
if [ -f "$WORK/ab-$A_LABEL.json" ] && [ -f "$WORK/ab-$B_LABEL.json" ]; then
  base="$(ls "$BENCH"/results/baseline-*.json | head -1)"
  node "$BENCH/lib/final_report.mjs" "--baseline=$base" "--phase1=$WORK/ab-$A_LABEL.json" "--phase2=$WORK/ab-$B_LABEL.json" "--out=$WORK/final-ab.md" >/dev/null && emit final-ab.md "$WORK/final-ab.md"
  cat "$WORK/final-ab.md"
fi
step "done, status $status"
exit "$status"
