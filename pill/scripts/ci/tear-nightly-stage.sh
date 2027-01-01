#!/usr/bin/env bash
# One stage of the nightly simulation campaign (pill/scripts/tear-nightly.sh), for a job of
# .github/workflows/tear-nightly.yml, and what the run's report needs to say of it:
#
#   TEAR_SEED= bash pill/scripts/ci/tear-nightly-stage.sh <stage> <minutes> <folder>
#
# <stage> is sync, app, browser, rust or real-stack; TEAR_SEED, a whole number of at most 15 digits, is its --seed
# (empty: none). TEAR_RUST_SHARD=K/N makes the rust stage that part of the tear hosts alone, as tear-nightly.sh reads
# it. The stage is stopped after <minutes>, set under the job's own timeout-minutes, so one that hangs
# still says how far it came. <folder>/tear-nightly-<stage>/ (the rust stage's part K: tear-nightly-rust-K/) then
# holds, for tear-nightly-report.sh:
#   status     passed, failed or timed-out
#   result.md  the failures' replay tokens, the stage's summary table and the tear hosts that failed
# result.md goes to the job's summary too. Exits as the stage did (124 or 137: stopped); a usage fault exits 2, with
# no status.
#
# Which tokens: tear-nightly.sh's list holds every token in a failing step's output, the witnesses of its coverage
# labels too. Kept are those a failure printed (`  replay: … tpbt1_…`, `PBT_REPLAY=tpbt2_…`), or the whole list when
# no such line is there; at most 20.
#
# TEAR_NIGHTLY_BIN is an executable run instead of tear-nightly.sh, for this script's own test. Linux only (timeout).
set -euo pipefail
die() { echo "tear-nightly-stage.sh: $1" >&2; exit 2; }

[ "$#" -eq 3 ] || die "usage: tear-nightly-stage.sh <stage> <minutes> <folder>"
stage="$1" minutes="$2" folder="$3"
case "$stage" in sync | app | browser | rust | real-stack) ;; *) die "no stage '$stage'" ;; esac
name="$stage"
[ "$stage" != rust ] || name="rust${TEAR_RUST_SHARD:+ $TEAR_RUST_SHARD}"
[[ "$minutes" =~ ^[1-9][0-9]*$ ]] || die "the minutes are '$minutes', not a whole number from 1"
seed=()
if [ -n "${TEAR_SEED:-}" ]; then
  [[ "$TEAR_SEED" =~ ^[0-9]{1,15}$ ]] || die "the seed is not a whole number of at most 15 digits"
  seed=(--seed "$TEAR_SEED")
fi
here="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
if [ -n "${TEAR_NIGHTLY_BIN:-}" ]; then nightly=("$TEAR_NIGHTLY_BIN"); else nightly=(bash "$here/../tear-nightly.sh"); fi

left="tear-nightly-$stage"
if [ "$stage" = rust ] && [ -n "${TEAR_RUST_SHARD:-}" ]; then
  [[ "$TEAR_RUST_SHARD" =~ ^[1-9][0-9]*/[1-9][0-9]*$ ]] || die "TEAR_RUST_SHARD is '$TEAR_RUST_SHARD', not K/N"
  left="tear-nightly-rust-${TEAR_RUST_SHARD%/*}"
fi
folder="$folder/$left"
mkdir -p "$folder"
log="$(mktemp "${TMPDIR:-/tmp}/tear-nightly-stage.XXXXXX")"
trap 'rm -f "$log"' EXIT

# To a file, shown as it grows, never through a pipe: a process that outlived a stopped stage would hold a pipe open,
# and this script with it.
timeout --kill-after=60 "${minutes}m" "${nightly[@]}" --only "$stage" ${seed[@]+"${seed[@]}"} >"$log" 2>&1 &
run=$!
tail -n +1 -f --pid="$run" "$log" &
shown=$!
code=0
wait "$run" || code=$?
wait "$shown" || true

# 124: stopped; 137: killed, which is timeout's own doing only once the minutes were up.
if [ "$code" = 0 ]; then
  status=passed
elif [ "$code" = 124 ] || { [ "$code" = 137 ] && [ "$SECONDS" -ge $((minutes * 60)) ]; }; then
  status=timed-out
else
  status=failed
fi

head_line='=== TEAR NIGHTLY FAILURE TOKENS ==='
token='tpbt[12]_[A-Za-z0-9_-]+'
listed="$(sed -n "/^$head_line\$/,\$p" "$log" | grep -oE "$token" | LC_ALL=C sort -u || true)"
printed="$(grep -E '^ *replay: |PBT_REPLAY=' "$log" | grep -oE "$token" | LC_ALL=C sort -u || true)"
if [ -n "$listed" ] && [ -n "$printed" ]; then
  tokens="$(LC_ALL=C comm -12 <(printf '%s\n' "$listed") <(printf '%s\n' "$printed"))"
  [ -n "$tokens" ] || tokens="$listed"
else
  tokens="${listed:-$printed}"
fi
# A passing stage has none to say, whatever its output held.
[ "$status" != passed ] || tokens=""

{
  echo "### $name: $status"
  echo
  # Before the rest: the report keeps only the start of this.
  if [ -n "$tokens" ]; then
    count="$(printf '%s\n' "$tokens" | wc -l | tr -d ' ')"
    echo "Replay tokens ($count):"
    echo
    echo '```'
    printf '%s\n' "$tokens" | head -n 20
    [ "$count" -le 20 ] || echo "… and $((count - 20)) more in the job's log"
    echo '```'
    echo
  fi
  echo '```'
  if grep -q '^=== tear-nightly summary' "$log"; then
    sed -n "/^=== tear-nightly summary/,/^$head_line\$/p" "$log" | grep -vF -e "$head_line" | sed '/^$/d' | head -n 40
  else
    echo "no summary: the stage did not reach its end. Its last step:"
    grep '^=== tear-nightly \[' "$log" | tail -n 1 || echo "none started"
    tail -n 15 "$log" | cut -c 1-300
  fi
  # campaign.sh's own line for each tear host that failed: why, and its token.
  if [ "$status" != passed ]; then grep -E '^[A-Za-z0-9_-]+: hunt runs=[0-9]+ exit=[1-9]' "$log" | head -n 40 | cut -c 1-600 || true; fi
  echo '```'
} >"$folder/result.md"
echo "$status" >"$folder/status"
[ -z "${GITHUB_STEP_SUMMARY:-}" ] || cat "$folder/result.md" >>"$GITHUB_STEP_SUMMARY"
exit "$code"
