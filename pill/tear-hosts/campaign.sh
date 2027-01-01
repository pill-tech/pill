#!/usr/bin/env bash
# Runs the tear-host model tests (pill/tear-hosts) the way a gate wants them
# proved, on boat.dev or in CI (never the Mac: wiki engineering/tear-testing):
#
#   bash pill/tear-hosts/campaign.sh list                 # every test and its planted-bug assertion
#   bash pill/tear-hosts/campaign.sh receipts [RUNS]   # per test: baseline, planted bug, replay --twice
#   bash pill/tear-hosts/campaign.sh hunt [RUNS] [SEED] # per test: a deep seeded run of the fixed code
#   bash pill/tear-hosts/campaign.sh --only node-link receipts 200   # only these tests (ids, comma-separated)
#   bash pill/tear-hosts/campaign.sh --shard 2/9 hunt 2000   # the 2nd of 9 parts: every 9th test, from the 2nd
#
# The tests come from the host itself: `pill-tear-hosts --list-manifest`
# prints `<id>\t<planted-bug assertion>` per test (src/registry.rs), so a new
# host is one registry entry and no edit here. `--only ID[,ID...]` (or
# `--only=…`, before or after the mode) keeps those tests, in the manifest's
# order; an id the host does not serve exits 2, as does any other usage
# fault (an unknown mode exits 3, as it always has). An empty or malformed
# manifest exits 3 (nothing proved).
#
# `--shard K/N` keeps the K-th of N parts of those tests, dealt out in turn, so
# the N parts are all of them, a new host included. A part with no test exits 2.
#
# A hunt of more than 200 runs gives a slow host (slow_hosts below: a run of it
# takes seconds) a tenth of them, 200 at the least, unless --only names tests.
#
# receipts, for every test:
#   1. --fixed --runs RUNS (default 200) passes (exit 0);
#   2. --plant-bug fails (exit 1) on the test's own planted-bug assertion
#      (failed: assert:<name>, from the manifest) and prints a tpbt1_ token;
#   3. --plant-bug --replay TOKEN --twice reproduces it identically (exit 1,
#      no divergence: no wall clock or randomness leaks into the trial).
# Any other outcome exits non-zero. A summary line per test ends the output,
# with the folder of every run's full log: removed when all is green, kept
# (and named) when anything is not. A hunt that failed says why on its
# summary line (`failed=` tear's own "failed:" reason, or that its coverage was
# not met, which has no token: the seed brings it back; `none` if it gave none).
#
# Tear's limit on one host call (10s by default) is raised to
# TEAR_CALL_TIMEOUT_MS=30000 for every run (tear 0.4.0 reads it; set by the
# caller, the caller's wins): some hosts drive real git and real files.
#
# Run from the repository's root. Needs cargo and (but for `list`) the tear
# CLI that pill/scripts/tear-run.sh finds (npm ci in pill/client/sync installs
# it). TEAR_HOSTS_MANIFEST_CMD, when set, is run instead of the host's
# `--list-manifest` (a stand-in for tests of this script).
set -euo pipefail

usage() {
  echo "usage: campaign.sh [--only ID[,ID...]] [--shard K/N] [list | receipts [RUNS] | hunt [RUNS] [SEED]]" >&2
  exit 2
}

# A run of each on 4 cores: git-handoff-retry 8s (real git), every other host under 0.5s.
slow_hosts=" git-handoff-retry "

only=""
shard=""
positional=()
while [ "$#" -gt 0 ]; do
  case "$1" in
    --only)
      [ "$#" -ge 2 ] && [ -n "$2" ] || { echo "campaign.sh: --only needs a test id" >&2; usage; }
      only="${only:+$only,}$2"
      shift 2
      ;;
    --only=*)
      [ -n "${1#--only=}" ] || { echo "campaign.sh: --only needs a test id" >&2; usage; }
      only="${only:+$only,}${1#--only=}"
      shift
      ;;
    --shard | --shard=*)
      if [ "$1" = --shard ]; then
        [ "$#" -ge 2 ] || { echo "campaign.sh: --shard needs K/N" >&2; usage; }
        shard="$2"
        shift
      else
        shard="${1#--shard=}"
      fi
      shift
      if ! [[ "$shard" =~ ^([1-9][0-9]{0,2})/([1-9][0-9]{0,2})$ ]] || [ "${BASH_REMATCH[1]}" -gt "${BASH_REMATCH[2]}" ]; then
        echo "campaign.sh: --shard is K/N with K from 1 to N, not '$shard'" >&2
        usage
      fi
      ;;
    -h | --help)
      awk 'NR > 1 && /^#/ { sub(/^# ?/, ""); print; next } NR > 1 { exit }' "${BASH_SOURCE[0]}"
      exit 0
      ;;
    --*)
      echo "campaign.sh: unknown option $1" >&2
      usage
      ;;
    *)
      positional+=("$1")
      shift
      ;;
  esac
done
set -- ${positional[@]+"${positional[@]}"}

mode="${1:-receipts}"
runs="${2:-200}"
seed="${3:-}"
case "$mode" in
  list | receipts | hunt) ;;
  *)
    echo "campaign.sh: unknown mode $mode (list | receipts | hunt)" >&2
    exit 3
    ;;
esac
root="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
manifest="$root/pill/tear-hosts/Cargo.toml"
tear_run=(bash "$root/pill/scripts/tear-run.sh")
export TEAR_CALL_TIMEOUT_MS="${TEAR_CALL_TIMEOUT_MS:-30000}"

# --- The manifest -----------------------------------------------------------
if [ -n "${TEAR_HOSTS_MANIFEST_CMD:-}" ]; then
  listed="$(bash -c "$TEAR_HOSTS_MANIFEST_CMD")" || { echo "campaign.sh: the manifest command failed" >&2; exit 3; }
else
  listed="$(cargo run --quiet --locked --manifest-path "$manifest" -- --list-manifest)" || {
    echo "campaign.sh: pill-tear-hosts --list-manifest failed (does the host build?)" >&2
    exit 3
  }
fi
ids=() # the manifest, as the host lists it
bugs=()
while IFS= read -r line || [ -n "$line" ]; do
  [ -n "$line" ] || continue
  if ! printf '%s\n' "$line" | grep -Eq $'^[A-Za-z0-9_-]+\t[A-Za-z0-9_-]+$'; then
    echo "campaign.sh: malformed manifest line: $line" >&2
    exit 3
  fi
  id="${line%%$'\t'*}"
  for seen in ${ids[@]+"${ids[@]}"}; do
    [ "$seen" != "$id" ] || { echo "campaign.sh: $id is listed twice in the manifest" >&2; exit 3; }
  done
  ids+=("$id")
  bugs+=("${line#*$'\t'}")
done <<<"$listed"
[ "${#ids[@]}" -gt 0 ] || { echo "campaign.sh: the manifest lists no tests" >&2; exit 3; }
tests=("${ids[@]}") # the ones this run proves

# The assertion each test's planted bug must fail (a failure for any other
# reason is no proof the test catches its bug).
expect_bug() {
  local i
  for i in "${!ids[@]}"; do
    if [ "${ids[$i]}" = "$1" ]; then
      echo "${bugs[$i]}"
      return 0
    fi
  done
  echo "campaign.sh: no planted-bug assertion known for $1" >&2
  return 1
}

# --- --only ------------------------------------------------------------------
if [ -n "$only" ]; then
  IFS=, read -r -a wanted <<<"$only"
  for w in "${wanted[@]}"; do
    [ -n "$w" ] || continue
    expect_bug "$w" >/dev/null 2>&1 || { echo "campaign.sh: --only $w: no such test (have: ${ids[*]})" >&2; exit 2; }
  done
  kept=()
  for id in "${tests[@]}"; do
    for w in "${wanted[@]}"; do
      if [ "$w" = "$id" ]; then kept+=("$id"); break; fi
    done
  done
  [ "${#kept[@]}" -gt 0 ] || { echo "campaign.sh: --only $only names no test" >&2; exit 2; }
  tests=("${kept[@]}")
fi

# --- --shard -----------------------------------------------------------------
if [ -n "$shard" ]; then
  kept=()
  for ((i = ${shard%/*} - 1; i < ${#tests[@]}; i += ${shard#*/})); do kept+=("${tests[$i]}"); done
  [ "${#kept[@]}" -gt 0 ] || { echo "campaign.sh: --shard $shard: only ${#tests[@]} tests to deal out" >&2; exit 2; }
  tests=("${kept[@]}")
fi

if [ "$mode" = list ]; then
  for id in "${tests[@]}"; do printf '%s\t%s\n' "$id" "$(expect_bug "$id")"; done
  exit 0
fi

summary=()
status=0

run() { # <log> <args...>: runs tear, its output kept in <log> and shown; returns tear's exit code
  local log="$1"
  shift
  set +e
  "${tear_run[@]}" test "$manifest" "$@" 2>&1 | tee "$log"
  local code="${PIPESTATUS[0]}"
  set -e
  return "$code"
}

# The failure's own token: the one on its "  replay:" line, never a coverage
# label's witness token (listed under "labels").
failure_token() {
  grep -E '^  replay: ' "$1" | grep -o 'tpbt1_[A-Za-z0-9_-]*' | head -n 1 || true
}

# Why the run failed: the text of tear's first "  failed: " line (`assert:<name> (assert)`, a host error, a
# timeout), on one line; else, every trial having passed, the coverage its FAIL line says was not met; empty when
# tear printed neither.
failure_reason() {
  local reason
  reason="$(grep -E '^  failed: ' "$1" | head -n 1 | sed -e 's/^  failed: //' || true)"
  [ -n "$reason" ] || reason="$(grep -E '^FAIL test ' "$1" | grep -o 'coverage not met.*' | head -n 1 || true)"
  printf '%s\n' "$reason" | sed -e 's/[[:space:]]*$//' | tr -s '\t' ' '
}

# How many runs a hunt gives a test.
hunt_runs() {
  local tenth
  if [ -n "$only" ] || [ "$runs" -le 200 ] || [[ "$slow_hosts" != *" $1 "* ]]; then echo "$runs"; return 0; fi
  tenth=$((runs / 10))
  echo $((tenth > 200 ? tenth : 200))
}

out="$(mktemp -d "${TMPDIR:-/tmp}/tear-hosts.XXXXXX")"

for id in "${tests[@]}"; do
  case "$mode" in
    receipts)
      echo "=== $id: baseline --fixed --runs $runs"
      if run "$out/$id.base" --test "$id" --fixed --runs "$runs"; then base=0; else base=$?; fi
      echo "=== $id: --plant-bug --runs $runs"
      if run "$out/$id.bug" --test "$id" --plant-bug --runs "$runs"; then bug=0; else bug=$?; fi
      token="$(failure_token "$out/$id.bug")"
      want="$(expect_bug "$id")"
      caught=no
      if grep -q "^  failed: assert:$want " "$out/$id.bug"; then caught=yes; fi
      replay=none
      if [ -n "$token" ]; then
        echo "=== $id: --plant-bug --replay $token --twice"
        if run "$out/$id.replay" --test "$id" --plant-bug --replay "$token" --twice; then replay=0; else replay=$?; fi
        # tear says "diverged at …" when the second replay differs from the first.
        if grep -q 'diverged at' "$out/$id.replay"; then replay="$replay-diverged"; fi
      fi
      line="$id: baseline=$base planted=$bug caught_$want=$caught token=${token:-none} replay_twice=$replay"
      summary+=("$line")
      if [ "$base" != 0 ] || [ "$bug" != 1 ] || [ "$caught" != yes ] || [ -z "$token" ] || [ "$replay" != 1 ]; then status=1; fi
      ;;
    hunt)
      n="$(hunt_runs "$id")"
      echo "=== $id: hunt --fixed --runs $n ${seed:+--seed $seed}"
      if run "$out/$id.hunt" --test "$id" --fixed --runs "$n" ${seed:+--seed "$seed"}; then code=0; else code=$?; fi
      token="$(failure_token "$out/$id.hunt")"
      line="$id: hunt runs=$n exit=$code token=${token:-none}"
      # A failed hunt says why on its summary line (tear's own "  failed: " line), so the summary alone tells a
      # counterexample (assert:<name>) from a race never reached or a host that broke, without opening $out.
      if [ "$code" != 0 ]; then
        reason="$(failure_reason "$out/$id.hunt")"
        line="$line failed=${reason:-none}"
      fi
      summary+=("$line")
      [ "$code" = 0 ] || status=1
      ;;
  esac
done

echo "=== summary ($mode)"
printf '%s\n' "${summary[@]}"
if [ "$status" = 0 ]; then
  rm -rf "$out"
  echo "logs: removed (all green)"
else
  echo "logs: kept in $out"
fi
exit "$status"
