#!/usr/bin/env bash
# A deep nightly simulation campaign over every tear suite in Pill (anomalyco/tear, wiki engineering/tear-testing),
# far longer than CI's per-push runs: off the Mac, on boat.dev or a nightly runner (.github/workflows/tear-nightly.yml
# runs every stage on main each night, and keeps an issue open while one fails). Run from anywhere; paths are from the
# repository's root. Needs `npm ci` done in pill/client/sync and pill/client/app (it installs tear), Bun,
# and cargo for the rust stage.
#
#   bash pill/scripts/tear-nightly.sh                      # every stage, default depths
#   bash pill/scripts/tear-nightly.sh --only sync --runs 5000 --seed 42
#   bash pill/scripts/tear-nightly.sh --dry-run            # print the plan, run nothing
#   TEAR_BROWSER_INSTALL=1 bash pill/scripts/tear-nightly.sh --only browser --browser-runs 100
#   bash pill/scripts/tear-nightly.sh --only real-stack --real-stack-runs 5
#
# Options:
#   --runs <N>         model-test runs per suite        (default $TEAR_NIGHTLY_RUNS, else 2000)
#   --system-runs <N>  runs of each sync *.system.ts    (default $TEAR_SYSTEM_RUNS, else 200)
#   --rust-runs <N>    runs per tear-hosts test (hunt)  (default $TEAR_RUST_RUNS, else 2000)
#   --rust-shard <K/N> the K-th of N parts of the tear hosts alone (default $TEAR_RUST_SHARD, else all of them)
#   --browser-runs <N> runs of each app *.tear.tsx      (default $TEAR_BROWSER_RUNS, else 200)
#   --real-stack-runs <N> runs of the real-binary crash-resume system (default $TEAR_REAL_STACK_RUNS, else 20)
#   --seed <N>         a seed for every run that takes one (printed in the header; default: tear's own)
#   --only <stage>     all | sync | app | browser | rust | real-stack (default all)
#   --schedule <s>     random | pct | both: the sync models' schedulers (default both: one run of each)
#   --dry-run          print each command, run nothing
#   --help             this text
#
# Stages:
#   sync  PBT_PROFILE=nightly npm run test:pbt; tear-run.sh test test/*.tear.ts --fixed --runs N --schedule S (each
#         schedule asked); test/*.system.ts --runs SYSTEM_RUNS when any exist (skipped when none), all but the
#         real-binary test/real-stack-*.system.ts, which only the real-stack stage runs; tear-pins.mjs when
#         pill/client/sync/tear.pins.json exists.
#   app   PBT_PROFILE=nightly npm run test:pbt; tear-run.sh test test/*.tear.ts --fixed --runs N --allow-empty;
#         npm run test:tear:pins.
#   browser  the app's real-DOM component tests in headless Chromium: tear-browser.sh test test/*.tear.tsx --fixed
#         --runs BROWSER_RUNS. Skipped when there are none, or when tear-browser.sh finds no headless Chromium
#         (`--which` says none; not asked with TEAR_BROWSER_INSTALL=1, which installs the pinned one), so a
#         browser-less runner stays green. Then the pins in pill/client/app/tear.browser-pins.json, replayed with
#         tear-pins.mjs through tear-browser.sh (`--tear-run`), when that file exists. Once entered, both steps run
#         with TEAR_BROWSER_REQUIRED=1: a Chromium (or tear-browser) gone fails them, never a vacuous pass.
#   rust  bash pill/tear-hosts/campaign.sh [--shard K/N] hunt RUST_RUNS [SEED]; it hunts a slow host less. Every host at
#         2000 runs takes about 4 hours on 4 cores, so the workflow runs it in parts.
#   real-stack  the real-binary crash-resume system (test/real-stack-crash.system.ts: the real pill-hub, a real node
#         and two real sync engines, SIGKILLed and cut in real time): cargo build --release of pill-hub and the
#         stand-in node (skipped with PILL_TEAR_REAL_STACK_SKIP_BUILD=1, or when PILL_HUB_BIN and
#         PILL_STAND_IN_NODE_BIN name both; else the system runs the ones in ${CARGO_TARGET_DIR:-pill/target}/release,
#         a relative CARGO_TARGET_DIR read from pill/), npm run build of pill/client/sync (the driver runs from dist/),
#         then tear-run.sh test test/real-stack-crash.system.ts --fixed --runs REAL_STACK_RUNS, its processes under
#         a folder of this run's own; then every process of a stack still there is killed, and the step fails if
#         any was (a stack that did not stop itself).
#
# Tear's limit on one host call (10s by default) is raised for the rust and real-stack stages, whose hosts call
# real binaries: TEAR_CALL_TIMEOUT_MS (default 30000 there, the caller's wins; tear 0.4.0 reads it: a 12s call fails
# at the default and passes at 30000). TEAR_OPEN_TIMEOUT_MS is not set: on tear 0.4.0 it bounds nothing a host's
# start does (a 12s start passes at 5000).
#
# Every step runs (a failure does not stop the others); its output is shown and kept in a log under a mktemp
# folder, removed on exit. A summary table (stage, step, PASS/FAIL, seconds) ends the run; on any failure the
# unique tpbt1_/tpbt2_ replay tokens of the failing steps follow under `=== TEAR NIGHTLY FAILURE TOKENS ===` and the
# exit is 1. A usage fault exits 2.
#
# Stand-ins, for this script's own tests: NPM_BIN (npm), CARGO_BIN (cargo), TEAR_RUN_BIN (an executable used instead of
# `bash pill/scripts/tear-run.sh`), TEAR_HOSTS_CAMPAIGN (instead of `bash pill/tear-hosts/campaign.sh`),
# TEAR_PINS_BIN (instead of `node pill/scripts/tear-pins.mjs`) and TEAR_BROWSER_BIN (instead of
# `bash pill/scripts/tear-browser.sh`).
set -euo pipefail

here="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
root="$(cd "$here/../.." && pwd)"

usage() {
  sed -n '/^# Options:/,/^#   --help/p' "${BASH_SOURCE[0]}" | sed 's/^# \{0,1\}//'
}
fault() {
  printf 'tear-nightly: %s\n' "$*" >&2
  usage >&2
  exit 2
}
count() { # <flag> <value>: a positive whole number
  case "$2" in '' | *[!0-9]* | 0*) fault "$1 needs a positive whole number, not '$2'" ;; esac
}

runs="${TEAR_NIGHTLY_RUNS:-2000}"
system_runs="${TEAR_SYSTEM_RUNS:-200}"
rust_runs="${TEAR_RUST_RUNS:-2000}"
rust_shard="${TEAR_RUST_SHARD:-}"
browser_runs="${TEAR_BROWSER_RUNS:-200}"
real_stack_runs="${TEAR_REAL_STACK_RUNS:-20}"
seed=""
only=all
schedule=both
dry=0
while [ "$#" -gt 0 ]; do
  case "$1" in
    --runs | --system-runs | --rust-runs | --rust-shard | --browser-runs | --real-stack-runs | --seed | --only | --schedule)
      [ "$#" -ge 2 ] || fault "$1 needs a value"
      flag="$1" val="$2"
      shift 2
      case "$flag" in
        --runs) runs="$val" ;;
        --system-runs) system_runs="$val" ;;
        --rust-runs) rust_runs="$val" ;;
        --rust-shard) rust_shard="$val" ;;
        --browser-runs) browser_runs="$val" ;;
        --real-stack-runs) real_stack_runs="$val" ;;
        --seed) case "$val" in '' | *[!0-9]*) fault "--seed needs a whole number, not '$val'" ;; esac; seed="$val" ;;
        --only) case "$val" in all | sync | app | browser | rust | real-stack) only="$val" ;; *) fault "--only is all, sync, app, browser, rust or real-stack, not '$val'" ;; esac ;;
        --schedule) case "$val" in random | pct | both) schedule="$val" ;; *) fault "--schedule is random, pct or both, not '$val'" ;; esac ;;
      esac
      ;;
    --dry-run) dry=1; shift ;;
    -h | --help) usage; exit 0 ;;
    *) fault "unknown argument '$1'" ;;
  esac
done
count --runs "$runs"
count --system-runs "$system_runs"
count --rust-runs "$rust_runs"
if [ -n "$rust_shard" ]; then
  [[ "$rust_shard" =~ ^([1-9][0-9]{0,2})/([1-9][0-9]{0,2})$ ]] && [ "${BASH_REMATCH[1]}" -le "${BASH_REMATCH[2]}" ] ||
    fault "--rust-shard is K/N with K from 1 to N, not '$rust_shard'"
fi
count --browser-runs "$browser_runs"
count --real-stack-runs "$real_stack_runs"

# The tools, each a command as words (a stand-in replaces the whole command).
if [ -n "${NPM_BIN:-}" ]; then npm_cmd=("$NPM_BIN"); else npm_cmd=(npm); fi
if [ -n "${CARGO_BIN:-}" ]; then cargo_cmd=("$CARGO_BIN"); else cargo_cmd=(cargo); fi
if [ -n "${TEAR_RUN_BIN:-}" ]; then tear_cmd=("$TEAR_RUN_BIN"); else tear_cmd=(bash "$here/tear-run.sh"); fi
if [ -n "${TEAR_HOSTS_CAMPAIGN:-}" ]; then campaign_cmd=("$TEAR_HOSTS_CAMPAIGN"); else campaign_cmd=(bash "$root/pill/tear-hosts/campaign.sh"); fi
if [ -n "${TEAR_PINS_BIN:-}" ]; then pins_cmd=("$TEAR_PINS_BIN"); else pins_cmd=(node "$here/tear-pins.mjs"); fi
if [ -n "${TEAR_BROWSER_BIN:-}" ]; then browser_cmd=("$TEAR_BROWSER_BIN"); else browser_cmd=(bash "$here/tear-browser.sh"); fi

seed_args=()
[ -z "$seed" ] || seed_args=(--seed "$seed")
case "$schedule" in both) schedules=(random pct) ;; *) schedules=("$schedule") ;; esac
sync_dir="$root/pill/client/sync"
app_dir="$root/pill/client/app"

logs="$(mktemp -d "${TMPDIR:-/tmp}/tear-nightly.XXXXXX")"
# The real-stack stage's stacks live under here (a short path: a hub's socket lives in it), so whatever is left of
# them is found and killed, on the way out too.
stacks="$logs/rs"
trap 'reap_stacks >/dev/null 2>&1 || true; rm -rf "$logs"' EXIT

# Kills what is left of the real-stack stage's stacks: each stack's process group (its driver leads it, and its hub
# and node are in it) and any process still naming a stack's folder. Prints how many were found.
reap_stacks() {
  local found=0 ready pid pids
  [ -d "$stacks" ] || { echo 0; return 0; }
  for ready in "$stacks"/rs-*/ready.json; do
    [ -f "$ready" ] || continue
    pid="$(sed -n 's/.*"pid":\([0-9][0-9]*\).*/\1/p' "$ready")"
    [ -n "$pid" ] || continue
    # Only a stack's own driver: a PID since reused by something else is never signalled, nor is its group.
    case "$(ps -o args= -p "$pid" 2>/dev/null)" in *real-stack-driver* | *"$stacks"*) ;; *) continue ;; esac
    if pids="$(pgrep -g "$pid" 2>/dev/null)" && [ -n "$pids" ]; then
      found=$((found + $(printf '%s\n' "$pids" | wc -l)))
      kill -9 -- "-$pid" 2>/dev/null || true
    fi
  done
  if pids="$(pgrep -f -- "$stacks/rs-" 2>/dev/null)" && [ -n "$pids" ]; then
    found=$((found + $(printf '%s\n' "$pids" | wc -l)))
    # shellcheck disable=SC2086
    kill -9 $pids 2>/dev/null || true
  fi
  echo "$found"
}
# The real-stack stage's last step: nothing of a stack may outlive the run.
stray_stacks() {
  local found
  found="$(reap_stacks)"
  echo "real-stack: $found stray process(es) of a stack found and killed"
  [ "$found" = 0 ]
}

rows=()   # "stage|step|PASS or FAIL|seconds"
failed=() # the failing steps' logs
n=0

# <stage> <step> <dir> <command...>: runs it in <dir> (or prints it, --dry-run), its output shown and logged.
step() {
  local stage="$1" name="$2" dir="$3"
  shift 3
  local shown
  shown="$(printf '%q ' "$@")"
  if [ "$dry" = 1 ]; then
    printf '[%s] %s: (cd %s && %s)\n' "$stage" "$name" "${dir#"$root"/}" "${shown% }"
    return 0
  fi
  n=$((n + 1))
  mkdir -p "$logs/$stage"
  local log="$logs/$stage/$n.log" started code
  printf '\n=== tear-nightly [%s] %s ===\n(cd %s && %s)\n' "$stage" "$name" "${dir#"$root"/}" "${shown% }"
  started="$(date +%s)"
  set +e
  (cd "$dir" && "$@") 2>&1 | tee "$log"
  code="${PIPESTATUS[0]}"
  set -e
  local secs=$(($(date +%s) - started))
  if [ "$code" = 0 ]; then
    rows+=("$stage|$name|PASS|$secs")
  else
    rows+=("$stage|$name|FAIL (exit $code)|$secs")
    failed+=("$log")
  fi
}
skip() { # <stage> <step> <why>
  if [ "$dry" = 1 ]; then printf '[%s] %s: skipped (%s)\n' "$1" "$2" "$3"; else rows+=("$1|$2|SKIP ($3)|0"); fi
}
wants() { [ "$only" = all ] || [ "$only" = "$1" ]; }
# <dir> <pattern...>: each pattern's matches in <dir>, relative to it, one per line; a pattern matching nothing
# stays as written, which tear-run.sh drops (and --allow-empty then reads as nothing to run).
globs() {
  local dir="$1" p
  shift
  for p in "$@"; do (cd "$dir" && compgen -G "$p" | LC_ALL=C sort) || printf '%s\n' "$p"; done
}

rev="$(git -C "$root" rev-parse --short=10 HEAD 2>/dev/null || echo unknown)"
printf 'tear-nightly: rev=%s only=%s runs=%s system-runs=%s rust-runs=%s browser-runs=%s real-stack-runs=%s schedule=%s seed=%s%s%s\n' \
  "$rev" "$only" "$runs" "$system_runs" "$rust_runs" "$browser_runs" "$real_stack_runs" "$schedule" "${seed:-default}" "${rust_shard:+ rust-shard=$rust_shard}" "$([ "$dry" = 1 ] && echo ' (dry run)')"
campaign_started="$(date +%s)"

if wants sync; then
  step sync "property tests (nightly)" "$root" env PBT_PROFILE=nightly "${npm_cmd[@]}" --prefix "$sync_dir" run test:pbt
  mapfile -t sync_models < <(globs "$sync_dir" 'test/*.tear.ts')
  for s in "${schedules[@]}"; do
    step sync "model tests --schedule $s" "$sync_dir" "${tear_cmd[@]}" test "${sync_models[@]}" --fixed --runs "$runs" --schedule "$s" ${seed_args[@]+"${seed_args[@]}"}
  done
  # The pure-Bun systems only: a real-binary one (test/real-stack-*.system.ts) is the real-stack stage's.
  sync_systems=()
  while IFS= read -r f; do
    case "$f" in test/real-stack-*.system.ts | 'test/*.system.ts') ;; *) sync_systems+=("$f") ;; esac
  done < <(globs "$sync_dir" 'test/*.system.ts')
  if [ "${#sync_systems[@]}" -gt 0 ]; then
    step sync "system tests" "$sync_dir" "${tear_cmd[@]}" test "${sync_systems[@]}" --fixed --runs "$system_runs" ${seed_args[@]+"${seed_args[@]}"}
  else
    skip sync "system tests" "no test/*.system.ts"
  fi
  if [ -f "$sync_dir/tear.pins.json" ]; then
    step sync "pinned regressions" "$sync_dir" "${pins_cmd[@]}" --pins tear.pins.json
  else
    skip sync "pinned regressions" "no tear.pins.json"
  fi
fi

if wants app; then
  step app "property tests (nightly)" "$root" env PBT_PROFILE=nightly "${npm_cmd[@]}" --prefix "$app_dir" run test:pbt
  mapfile -t app_models < <(globs "$app_dir" 'test/*.tear.ts')
  step app "model tests" "$app_dir" "${tear_cmd[@]}" test "${app_models[@]}" --fixed --runs "$runs" --allow-empty ${seed_args[@]+"${seed_args[@]}"}
  step app "pinned regressions" "$root" "${npm_cmd[@]}" --prefix "$app_dir" run test:tear:pins
fi

if wants browser; then
  if ! compgen -G "$app_dir/test/*.tear.tsx" >/dev/null; then
    skip browser "component tests" "no test/*.tear.tsx"
  elif [ "$dry" = 0 ] && [ "${TEAR_BROWSER_INSTALL:-0}" != 1 ] && [ "$(cd "$app_dir" && "${browser_cmd[@]}" --which 2>/dev/null)" = none ]; then
    skip browser "component tests" "no headless Chromium"
  else
    # Entered, the stage never passes on nothing: a Chromium gone (or tear-browser not installed) fails its steps
    # rather than skipping them, the pins too. With TEAR_BROWSER_INSTALL=1 the probe is not asked: tear-browser.sh
    # installs the pinned headless shell itself.
    export TEAR_BROWSER_REQUIRED=1
    mapfile -t app_components < <(globs "$app_dir" 'test/*.tear.tsx')
    step browser "component tests" "$app_dir" "${browser_cmd[@]}" test "${app_components[@]}" --fixed --runs "$browser_runs" ${seed_args[@]+"${seed_args[@]}"}
    if [ -f "$app_dir/tear.browser-pins.json" ]; then
      step browser "pinned regressions" "$app_dir" "${pins_cmd[@]}" --pins tear.browser-pins.json --tear-run "${TEAR_BROWSER_BIN:-$here/tear-browser.sh}"
    else
      skip browser "pinned regressions" "no tear.browser-pins.json"
    fi
  fi
fi

if wants rust; then
  step rust "tear-hosts hunt" "$root" env TEAR_CALL_TIMEOUT_MS="${TEAR_CALL_TIMEOUT_MS:-30000}" "${campaign_cmd[@]}" ${rust_shard:+--shard "$rust_shard"} hunt "$rust_runs" ${seed:+"$seed"}
fi

if wants real-stack; then
  if [ ! -f "$sync_dir/test/real-stack-crash.system.ts" ]; then
    skip real-stack "crash-resume system" "no test/real-stack-crash.system.ts"
  else
    if [ "${PILL_TEAR_REAL_STACK_SKIP_BUILD:-0}" = 1 ]; then
      skip real-stack "release binaries" "PILL_TEAR_REAL_STACK_SKIP_BUILD=1"
    elif [ -n "${PILL_HUB_BIN:-}" ] && [ -n "${PILL_STAND_IN_NODE_BIN:-}" ]; then
      skip real-stack "release binaries" "PILL_HUB_BIN and PILL_STAND_IN_NODE_BIN given"
    else
      step real-stack "release binaries" "$root/pill" "${cargo_cmd[@]}" build --release -p pill-hub --bin pill-hub -p pill-sync --example stand_in_node
    fi
    # The binaries the system runs: the caller's, else the ones cargo built, wherever its target folder is
    # (CARGO_TARGET_DIR, relative to pill/ as cargo reads it there), never a stale pill/target.
    target="${CARGO_TARGET_DIR:-$root/pill/target}"
    case "$target" in /*) ;; *) target="$root/pill/$target" ;; esac
    hub_bin="${PILL_HUB_BIN:-$target/release/pill-hub}"
    node_bin="${PILL_STAND_IN_NODE_BIN:-$target/release/examples/stand_in_node}"
    step real-stack "package build" "$root" "${npm_cmd[@]}" --prefix "$sync_dir" run build
    [ "$dry" = 1 ] || mkdir -p "$stacks"
    step real-stack "crash-resume system" "$sync_dir" env PILL_TEAR_REAL_STACK_TMP="$stacks" PILL_HUB_BIN="$hub_bin" PILL_STAND_IN_NODE_BIN="$node_bin" \
      TEAR_CALL_TIMEOUT_MS="${TEAR_CALL_TIMEOUT_MS:-30000}" \
      "${tear_cmd[@]}" test test/real-stack-crash.system.ts --fixed --runs "$real_stack_runs" ${seed_args[@]+"${seed_args[@]}"}
    step real-stack "stray processes" "$root" stray_stacks
  fi
fi

[ "$dry" = 0 ] || exit 0

printf '\n=== tear-nightly summary (%ss) ===\n' "$(($(date +%s) - campaign_started))"
printf '%-7s %-32s %-16s %8s\n' stage step result seconds
for r in ${rows[@]+"${rows[@]}"}; do
  IFS='|' read -r st nm res secs <<<"$r"
  printf '%-7s %-32s %-16s %8s\n' "$st" "$nm" "$res" "$secs"
done

if [ "${#failed[@]}" -gt 0 ]; then
  printf '\n=== TEAR NIGHTLY FAILURE TOKENS ===\n'
  grep -ohE 'tpbt[12]_[A-Za-z0-9_-]+' "${failed[@]}" | sort -u || printf '(none printed)\n'
  printf 'tear-nightly: %s step(s) failed\n' "${#failed[@]}"
  exit 1
fi
printf 'tear-nightly: every step passed\n'
