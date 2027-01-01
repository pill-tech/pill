#!/usr/bin/env bash
# Tests of pill/scripts/tear-nightly.sh, offline: a copy of the script in a tree of its own (pill/client/sync and
# pill/client/app with a few model files) and stand-in npm, tear-run, campaign, tear-pins and tear-browser commands
# (NPM_BIN, TEAR_RUN_BIN, TEAR_HOSTS_CAMPAIGN, TEAR_PINS_BIN, TEAR_BROWSER_BIN) that log their arguments and fail as
# told, so nothing here needs npm, tear, Bun, cargo or Chromium. Checks: --dry-run prints every stage's commands and
# runs nothing; --only sync|app|browser|rust runs that stage alone with the runs, schedules and seed given; the
# browser stage skipped with no test/*.tear.tsx or no headless Chromium; a missing test/*.system.ts skipped,
# a present one run with --system-runs; sync pins run only when sync's tear.pins.json exists; the globs expanded in
# the package's folder; a failure carried to a non-zero exit after every step ran, with the failing steps' unique
# tpbt1_/tpbt2_ tokens (never a passing step's) under the failure header; bad options exit 2. The real-stack stage:
# skipped with no test/real-stack-crash.system.ts; else the release build (CARGO_BIN; skipped with
# PILL_TEAR_REAL_STACK_SKIP_BUILD=1 or both binaries given), the package build, the system with --real-stack-runs, its
# call timeouts and its stacks' folder, and a stray-process check that fails (and kills) a stack left running; never
# part of the sync stage's system tests.
#
#   bash pill/scripts/tests/tear-nightly.sh
set -uo pipefail
# The runner's own settings never reach the script under test: each case sets what it means to.
unset TEAR_BROWSER_INSTALL TEAR_BROWSER_REQUIRED TEAR_BROWSER_RUNS TEAR_NIGHTLY_RUNS TEAR_SYSTEM_RUNS TEAR_RUST_RUNS \
  TEAR_REAL_STACK_RUNS PILL_TEAR_REAL_STACK_SKIP_BUILD PILL_HUB_BIN PILL_STAND_IN_NODE_BIN TEAR_CALL_TIMEOUT_MS TEAR_OPEN_TIMEOUT_MS \
  PILL_TEAR_REAL_STACK_TMP CARGO_TARGET_DIR
here="$(cd "$(dirname "$0")/.." && pwd)"
# Each step fails closed before the trap is set: bash 3.2's `cd ""` succeeds
# where it is, so a failed mktemp would make tmp this folder, and the trap
# remove it.
tmp="$(mktemp -d "${TMPDIR:-/tmp}/pill-tear-nightly-test.XXXXXX")" || exit 1
[ -n "$tmp" ] || exit 1
tmp="$(cd "$tmp" && pwd -P)" || exit 1
[ -n "$tmp" ] || exit 1
trap 'rm -rf "$tmp"' EXIT
failed=0 passed=0

ok() { passed=$((passed + 1)); echo "ok   $1"; }
bad() { failed=$((failed + 1)); echo "FAIL $1" >&2; }
is() { # <name> <got> <want>
  if [ "$2" = "$3" ]; then ok "$1"; else bad "$1: '$2', not '$3'"; fi
}
says() { # <name> <file> <text>
  if grep -qF -- "$3" "$2"; then ok "$1"; else bad "$1: '$3' not in output: $(tail -n 8 "$2" | tr '\n' ' ')"; fi
}
lacks() { # <name> <file> <text>
  if grep -qF -- "$3" "$2"; then bad "$1: '$3' in output"; else ok "$1"; fi
}

repo="$tmp/repo"
mkdir -p "$repo/pill/scripts" "$repo/pill/client/sync/test" "$repo/pill/client/app/test"
cp "$here/tear-nightly.sh" "$repo/pill/scripts/tear-nightly.sh"
script="$repo/pill/scripts/tear-nightly.sh"
: >"$repo/pill/client/sync/test/b.tear.ts"
: >"$repo/pill/client/sync/test/a.tear.ts"
: >"$repo/pill/client/app/test/x.tear.ts"

# Each stand-in: one line per call in $FAKE_LOG ("<name>|<cwd>|<args>"); FAKE_FAIL=<name> makes it exit 1 after
# printing FAKE_SAYS; anything else exits 0 after printing FAKE_PASS_SAYS (a passing step's own words).
fakes="$tmp/fakes"
mkdir -p "$fakes"
for name in npm tear-run campaign pins cargo; do
  cat >"$fakes/$name" <<EOF
#!/usr/bin/env bash
printf '%s|%s|%s|%s\n' "$name" "\$PWD" "\${PBT_PROFILE:-}" "\$*" >>"\$FAKE_LOG"
printf '%s' "\${TEAR_BROWSER_REQUIRED:-}" >"\$(dirname "\$FAKE_LOG")/$name.required"
printf 'call=%s open=%s stacks=%s\nhub=%s\nnode=%s\n' "\${TEAR_CALL_TIMEOUT_MS:-}" "\${TEAR_OPEN_TIMEOUT_MS:-}" "\${PILL_TEAR_REAL_STACK_TMP:-}" "\${PILL_HUB_BIN:-}" "\${PILL_STAND_IN_NODE_BIN:-}" >"\$(dirname "\$FAKE_LOG")/$name.env"
# A stale ready.json naming a PID since reused by an unrelated process (FAKE_DECOY_PID): never to be signalled.
if [ -n "\${FAKE_DECOY_PID:-}" ] && [ -n "\${PILL_TEAR_REAL_STACK_TMP:-}" ]; then
  mkdir -p "\$PILL_TEAR_REAL_STACK_TMP/rs-decoy"
  printf '{"dir":"x","pid":%s}\n' "\$FAKE_DECOY_PID" >"\$PILL_TEAR_REAL_STACK_TMP/rs-decoy/ready.json"
fi
# A stack left running (FAKE_LEAK=1): a process naming a stack's folder, as the real driver's would.
if [ -n "\${FAKE_LEAK:-}" ] && [ -n "\${PILL_TEAR_REAL_STACK_TMP:-}" ]; then
  mkdir -p "\$PILL_TEAR_REAL_STACK_TMP/rs-leak"
  (exec -a "\$PILL_TEAR_REAL_STACK_TMP/rs-leak/driver" sleep 60) >/dev/null 2>&1 &
  echo \$! >"\$(dirname "\$FAKE_LOG")/leak.pid"
fi
case " \${FAKE_FAIL:-} " in *" $name "*) printf '%s\n' "\${FAKE_SAYS:-}"; exit 1 ;; esac
printf '%s\n' "\${FAKE_PASS_SAYS:-}"
exit 0
EOF
  chmod +x "$fakes/$name"
done
# tear-browser's stand-in answers `--which` with $FAKE_WHICH (logging nothing), and logs and fails as the others.
cat >"$fakes/browser" <<'EOF'
#!/usr/bin/env bash
if [ "${1:-}" = --which ]; then printf 'which\n' >>"$FAKE_LOG.which"; printf '%s\n' "${FAKE_WHICH:-playwright /fake/chrome-headless-shell}"; exit 0; fi
printf '%s|%s|%s|%s|required=%s\n' browser "$PWD" "${PBT_PROFILE:-}" "$*" "${TEAR_BROWSER_REQUIRED:-}" >>"$FAKE_LOG"
case " ${FAKE_FAIL:-} " in *" browser "*) printf '%s\n' "${FAKE_SAYS:-}"; exit 1 ;; esac
printf '%s\n' "${FAKE_PASS_SAYS:-}"
exit 0
EOF
chmod +x "$fakes/browser"

run() { # <log> <args...>: runs the nightly with the stand-ins; output (both streams) in <log>; prints the exit code
  local log="$1"
  shift
  : >"$tmp/calls"
  (cd "$tmp" && FAKE_LOG="$tmp/calls" NPM_BIN="$fakes/npm" CARGO_BIN="$fakes/cargo" TEAR_RUN_BIN="$fakes/tear-run" TEAR_HOSTS_CAMPAIGN="$fakes/campaign" \
    TEAR_PINS_BIN="$fakes/pins" TEAR_BROWSER_BIN="$fakes/browser" bash "$script" "$@" >"$log" 2>&1)
  echo $?
}
calls() { wc -l <"$tmp/calls" | tr -d ' '; }
call() { sed -n "$1p" "$tmp/calls"; }
S="$repo/pill/client/sync"
A="$repo/pill/client/app"

# --- --dry-run -----------------------------------------------------------------
is "--dry-run: exit 0" "$(run "$tmp/out" --dry-run --seed 7)" 0
is "--dry-run: nothing run" "$(calls)" 0
says "--dry-run: header" "$tmp/out" "only=all runs=2000 system-runs=200 rust-runs=2000 browser-runs=200 real-stack-runs=20 schedule=both seed=7 (dry run)"
says "--dry-run: sync random" "$tmp/out" "[sync] model tests --schedule random"
says "--dry-run: sync pct" "$tmp/out" "[sync] model tests --schedule pct"
says "--dry-run: system skipped" "$tmp/out" "[sync] system tests: skipped (no test/*.system.ts)"
says "--dry-run: app models" "$tmp/out" "[app] model tests"
says "--dry-run: app pins" "$tmp/out" "[app] pinned regressions"
says "--dry-run: rust hunt" "$tmp/out" "hunt 2000 7"
says "--dry-run: browser skipped without components" "$tmp/out" "[browser] component tests: skipped (no test/*.tear.tsx)"
says "--dry-run: real-stack skipped without its system" "$tmp/out" "[real-stack] crash-resume system: skipped (no test/real-stack-crash.system.ts)"
is "--dry-run defaults from env: exit 0" "$(TEAR_NIGHTLY_RUNS=11 TEAR_SYSTEM_RUNS=12 TEAR_RUST_RUNS=13 TEAR_BROWSER_RUNS=14 TEAR_REAL_STACK_RUNS=15 run "$tmp/out" --dry-run)" 0
says "--dry-run defaults from env" "$tmp/out" "runs=11 system-runs=12 rust-runs=13 browser-runs=14 real-stack-runs=15"

# --- --only sync -----------------------------------------------------------------
is "sync: exit 0" "$(run "$tmp/out" --only sync --runs 50 --seed 9)" 0
is "sync: three calls (pbt, random, pct)" "$(calls)" 3
is "sync: nightly property tests" "$(call 1)" "npm|$tmp/repo|nightly|--prefix $S run test:pbt"
is "sync: random schedule, globs expanded in the package, sorted" "$(call 2)" "tear-run|$S||test test/a.tear.ts test/b.tear.ts --fixed --runs 50 --schedule random --seed 9"
is "sync: pct schedule" "$(call 3)" "tear-run|$S||test test/a.tear.ts test/b.tear.ts --fixed --runs 50 --schedule pct --seed 9"
says "sync: system tests skipped in the summary" "$tmp/out" "SKIP (no test/*.system.ts)"
says "sync: pins skipped in the summary" "$tmp/out" "SKIP (no tear.pins.json)"
says "sync: all passed" "$tmp/out" "tear-nightly: every step passed"
lacks "sync: no failure header" "$tmp/out" "TEAR NIGHTLY FAILURE TOKENS"

is "sync --schedule pct: exit 0" "$(run "$tmp/out" --only sync --schedule pct)" 0
is "sync --schedule pct: one model run" "$(grep -c '^tear-run|' "$tmp/calls")" 1
says "sync --schedule pct: default runs" "$tmp/calls" "--runs 2000 --schedule pct"

# A system test and sync pins, once they exist.
: >"$S/test/one.system.ts"
printf '{ "version": 1, "pins": [] }\n' >"$S/tear.pins.json"
is "sync with system and pins: exit 0" "$(run "$tmp/out" --only sync --schedule random --system-runs 33)" 0
says "sync with system: --system-runs" "$tmp/calls" "tear-run|$S||test test/one.system.ts --fixed --runs 33"
says "sync with pins: tear-pins run in sync" "$tmp/calls" "pins|$S||--pins tear.pins.json"
rm -f "$S/test/one.system.ts" "$S/tear.pins.json"

# The real-binary system is never one of the sync stage's system tests.
: >"$S/test/one.system.ts"
: >"$S/test/real-stack-crash.system.ts"
is "sync beside the real-stack system: exit 0" "$(run "$tmp/out" --only sync --schedule random --system-runs 33)" 0
says "sync beside the real-stack system: the pure-Bun system alone" "$tmp/calls" "tear-run|$S||test test/one.system.ts --fixed --runs 33"
lacks "sync beside the real-stack system: real-stack left out" "$tmp/calls" "real-stack-crash.system.ts"
rm -f "$S/test/one.system.ts"
is "sync with only the real-stack system: exit 0" "$(run "$tmp/out" --only sync --schedule random)" 0
says "sync with only the real-stack system: system tests skipped" "$tmp/out" "SKIP (no test/*.system.ts)"
rm -f "$S/test/real-stack-crash.system.ts"

# --- --only app ------------------------------------------------------------------
is "app: exit 0" "$(run "$tmp/out" --only app --runs 40)" 0
is "app: three calls" "$(calls)" 3
is "app: nightly property tests" "$(call 1)" "npm|$tmp/repo|nightly|--prefix $A run test:pbt"
is "app: headless models only (no .tsx)" "$(call 2)" "tear-run|$A||test test/x.tear.ts --fixed --runs 40 --allow-empty"
is "app: pins" "$(call 3)" "npm|$tmp/repo||--prefix $A run test:tear:pins"

# --- --only browser ------------------------------------------------------------------
is "browser without components: exit 0" "$(run "$tmp/out" --only browser)" 0
is "browser without components: nothing run" "$(calls)" 0
says "browser without components: skipped" "$tmp/out" "SKIP (no test/*.tear.tsx)"
: >"$A/test/q.tear.tsx"
: >"$A/test/p.tear.tsx"
is "browser: exit 0" "$(run "$tmp/out" --only browser --browser-runs 30 --seed 4)" 0
is "browser: one call" "$(calls)" 1
is "browser: components sorted, in the app, runs and seed, required" "$(call 1)" "browser|$A||test test/p.tear.tsx test/q.tear.tsx --fixed --runs 30 --seed 4|required=1"
says "browser: pins skipped without a browser pins file" "$tmp/out" "SKIP (no tear.browser-pins.json)"
printf '{ "version": 1, "pins": [] }\n' >"$A/tear.browser-pins.json"
is "browser with pins: exit 0" "$(run "$tmp/out" --only browser)" 0
is "browser with pins: two calls" "$(calls)" 2
is "browser with pins: replayed through tear-browser" "$(call 2)" "pins|$A||--pins tear.browser-pins.json --tear-run $fakes/browser"
is "browser with pins: pins run with TEAR_BROWSER_REQUIRED=1" "$(cat "$tmp/pins.required")" "1"
rm -f "$A/tear.browser-pins.json"
: >"$tmp/calls.which"
is "browser TEAR_BROWSER_INSTALL=1: exit 0" "$(FAKE_WHICH=none TEAR_BROWSER_INSTALL=1 run "$tmp/out" --only browser)" 0
is "browser TEAR_BROWSER_INSTALL=1: run though --which would say none" "$(calls)" 1
is "browser TEAR_BROWSER_INSTALL=1: --which never asked" "$(wc -l <"$tmp/calls.which" | tr -d ' ')" 0
is "browser with no Chromium: exit 0" "$(FAKE_WHICH=none run "$tmp/out" --only browser)" 0
is "browser with no Chromium: nothing run" "$(calls)" 0
says "browser with no Chromium: skipped" "$tmp/out" "SKIP (no headless Chromium)"
is "browser --dry-run: exit 0" "$(FAKE_WHICH=none run "$tmp/out" --only browser --dry-run)" 0
says "browser --dry-run: printed, not probed" "$tmp/out" "[browser] component tests: (cd pill/client/app && "
is "browser failure: exit 1" "$(FAKE_FAIL=browser FAKE_SAYS="replay: tpbt1_BROWSER_x" run "$tmp/out" --only browser)" 1
says "browser failure: token" "$tmp/out" "tpbt1_BROWSER_x"
is "app with components: exit 0" "$(run "$tmp/out" --only app --runs 40)" 0
is "app with components: still headless models only" "$(call 2)" "tear-run|$A||test test/x.tear.ts --fixed --runs 40 --allow-empty"
rm -f "$A/test/q.tear.tsx" "$A/test/p.tear.tsx"

# --- --only rust -------------------------------------------------------------------
is "rust: exit 0" "$(run "$tmp/out" --only rust --rust-runs 77 --seed 5)" 0
is "rust: one call" "$(calls)" 1
is "rust: hunt with runs and seed" "$(call 1)" "campaign|$tmp/repo||hunt 77 5"
is "rust without a seed: exit 0" "$(run "$tmp/out" --only rust)" 0
is "rust without a seed: no empty word" "$(call 1)" "campaign|$tmp/repo||hunt 2000"
is "rust, one part: exit 0" "$(run "$tmp/out" --only rust --rust-shard 2/9 --seed 5)" 0
is "rust, one part: its words" "$(call 1)" "campaign|$tmp/repo||--shard 2/9 hunt 2000 5"
says "rust, one part: header" "$tmp/out" "seed=5 rust-shard=2/9"
is "rust, one part from the environment: exit 0" "$(TEAR_RUST_SHARD=9/9 run "$tmp/out" --only rust)" 0
is "rust, one part from the environment: its words" "$(call 1)" "campaign|$tmp/repo||--shard 9/9 hunt 2000"

# --- --only real-stack ---------------------------------------------------------------
is "real-stack without its system: exit 0" "$(run "$tmp/out" --only real-stack)" 0
is "real-stack without its system: nothing run" "$(calls)" 0
says "real-stack without its system: skipped" "$tmp/out" "SKIP (no test/real-stack-crash.system.ts)"
: >"$S/test/real-stack-crash.system.ts"
is "real-stack --dry-run: exit 0" "$(run "$tmp/out" --only real-stack --dry-run --real-stack-runs 5)" 0
is "real-stack --dry-run: nothing run" "$(calls)" 0
says "real-stack --dry-run: build" "$tmp/out" "[real-stack] release binaries: (cd pill && $fakes/cargo build --release -p pill-hub --bin pill-hub -p pill-sync --example stand_in_node)"
says "real-stack --dry-run: system" "$tmp/out" "test test/real-stack-crash.system.ts --fixed --runs 5"
says "real-stack --dry-run: stray check" "$tmp/out" "[real-stack] stray processes: (cd"
is "real-stack: exit 0" "$(run "$tmp/out" --only real-stack --real-stack-runs 5 --seed 3)" 0
is "real-stack: three calls (build, package, system)" "$(calls)" 3
is "real-stack: release build of the hub and the stand-in node" "$(call 1)" "cargo|$tmp/repo/pill||build --release -p pill-hub --bin pill-hub -p pill-sync --example stand_in_node"
is "real-stack: the package built" "$(call 2)" "npm|$tmp/repo||--prefix $S run build"
is "real-stack: the system with its runs and seed" "$(call 3)" "tear-run|$S||test test/real-stack-crash.system.ts --fixed --runs 5 --seed 3"
says "real-stack: call timeout raised, no open timeout, stacks under the run's folder" "$tmp/tear-run.env" "call=30000 open= stacks=/"
says "real-stack: stray check passed" "$tmp/out" "real-stack: 0 stray process(es) of a stack found and killed"
says "real-stack: the hub built in pill/target" "$tmp/tear-run.env" "hub=$tmp/repo/pill/target/release/pill-hub"
says "real-stack: the node built in pill/target" "$tmp/tear-run.env" "node=$tmp/repo/pill/target/release/examples/stand_in_node"
is "real-stack absolute CARGO_TARGET_DIR: exit 0" "$(CARGO_TARGET_DIR=/abs/tgt run "$tmp/out" --only real-stack)" 0
says "real-stack absolute CARGO_TARGET_DIR: hub" "$tmp/tear-run.env" "hub=/abs/tgt/release/pill-hub"
says "real-stack absolute CARGO_TARGET_DIR: node" "$tmp/tear-run.env" "node=/abs/tgt/release/examples/stand_in_node"
is "real-stack relative CARGO_TARGET_DIR: exit 0" "$(CARGO_TARGET_DIR=rel/tgt run "$tmp/out" --only real-stack)" 0
says "real-stack relative CARGO_TARGET_DIR: read from pill/" "$tmp/tear-run.env" "hub=$tmp/repo/pill/rel/tgt/release/pill-hub"
says "real-stack relative CARGO_TARGET_DIR: node" "$tmp/tear-run.env" "node=$tmp/repo/pill/rel/tgt/release/examples/stand_in_node"
is "real-stack binaries given win over CARGO_TARGET_DIR: exit 0" "$(CARGO_TARGET_DIR=/abs/tgt PILL_HUB_BIN=/x/hub PILL_STAND_IN_NODE_BIN=/x/node run "$tmp/out" --only real-stack)" 0
says "real-stack binaries given: hub" "$tmp/tear-run.env" "hub=/x/hub"
says "real-stack binaries given: node" "$tmp/tear-run.env" "node=/x/node"
is "real-stack one binary given: exit 0" "$(PILL_HUB_BIN=/x/hub run "$tmp/out" --only real-stack)" 0
says "real-stack one binary given: the other from the target" "$tmp/tear-run.env" "node=$tmp/repo/pill/target/release/examples/stand_in_node"
# A stale stack's ready.json naming a reused PID: that process's group is left alone.
set -m
sleep 60 &
decoy=$!
set +m
is "real-stack reused PID: exit 0" "$(FAKE_DECOY_PID="$decoy" run "$tmp/out" --only real-stack)" 0
if kill -0 "$decoy" 2>/dev/null; then ok "real-stack reused PID: not signalled"; else bad "real-stack reused PID: killed"; fi
kill -9 "$decoy" 2>/dev/null
wait "$decoy" 2>/dev/null
says "real-stack: all passed" "$tmp/out" "tear-nightly: every step passed"
is "real-stack call timeout set by the caller: exit 0" "$(TEAR_CALL_TIMEOUT_MS=45000 run "$tmp/out" --only real-stack)" 0
says "real-stack call timeout set by the caller wins" "$tmp/tear-run.env" "call=45000 open="
says "real-stack default runs" "$tmp/calls" "test test/real-stack-crash.system.ts --fixed --runs 20"
is "real-stack TEAR_REAL_STACK_RUNS: exit 0" "$(TEAR_REAL_STACK_RUNS=7 run "$tmp/out" --only real-stack)" 0
says "real-stack TEAR_REAL_STACK_RUNS" "$tmp/calls" "--fixed --runs 7"
is "real-stack PILL_TEAR_REAL_STACK_SKIP_BUILD=1: exit 0" "$(PILL_TEAR_REAL_STACK_SKIP_BUILD=1 run "$tmp/out" --only real-stack)" 0
is "real-stack PILL_TEAR_REAL_STACK_SKIP_BUILD=1: no cargo" "$(grep -c '^cargo|' "$tmp/calls")" 0
says "real-stack PILL_TEAR_REAL_STACK_SKIP_BUILD=1: skipped" "$tmp/out" "SKIP (PILL_TEAR_REAL_STACK_SKIP_BUILD=1)"
is "real-stack binaries given: exit 0" "$(PILL_HUB_BIN=/x/hub PILL_STAND_IN_NODE_BIN=/x/node run "$tmp/out" --only real-stack)" 0
is "real-stack binaries given: no cargo" "$(grep -c '^cargo|' "$tmp/calls")" 0
is "real-stack one binary given: exit 0" "$(PILL_HUB_BIN=/x/hub run "$tmp/out" --only real-stack)" 0
is "real-stack one binary given: built" "$(grep -c '^cargo|' "$tmp/calls")" 1
is "real-stack failure: exit 1" "$(FAKE_FAIL=tear-run FAKE_SAYS="  replay: tpbt1_REAL_stack" run "$tmp/out" --only real-stack)" 1
says "real-stack failure: token" "$tmp/out" "tpbt1_REAL_stack"
says "real-stack failure: the stray check still ran" "$tmp/out" "real-stack: 0 stray process(es)"
code="$(FAKE_LEAK=1 run "$tmp/out" --only real-stack)"
is "real-stack stack left running: exit 1" "$code" 1
says "real-stack stack left running: found" "$tmp/out" "real-stack: 1 stray process(es) of a stack found and killed"
says "real-stack stack left running: the stray step fails" "$tmp/out" "stray processes"
leak="$(cat "$tmp/leak.pid" 2>/dev/null || echo 0)"
sleep 0.2
if [ "$leak" != 0 ] && kill -0 "$leak" 2>/dev/null; then bad "real-stack stack left running: killed"; kill -9 "$leak" 2>/dev/null; else ok "real-stack stack left running: killed"; fi
is "all with the real-stack system: exit 0" "$(run "$tmp/out" --schedule random)" 0
is "all with the real-stack system: every stage (sync 2 + app 3 + rust 1 + real-stack 3)" "$(calls)" 9
rm -f "$S/test/real-stack-crash.system.ts"

# --- failures: every step still runs, tokens of the failing steps only, non-zero --------------------------------
T1=tpbt1_FAIL-one_1
T2=tpbt2_FAIL_two-2
code="$(FAKE_FAIL="tear-run campaign" FAKE_SAYS="failed: assert:x
  replay: $T1
  replay: $T2
  replay: $T1" FAKE_PASS_SAYS="labels: witness tpbt1_PASSING_witness" run "$tmp/out" --schedule random)"
is "failure: exit 1" "$code" 1
is "failure: every step ran (sync 2 + app 3 + rust 1)" "$(calls)" 6
says "failure: header" "$tmp/out" "=== TEAR NIGHTLY FAILURE TOKENS ==="
is "failure: tokens unique and sorted" "$(sed -n '/=== TEAR NIGHTLY FAILURE TOKENS ===/,$p' "$tmp/out" | grep -E '^tpbt' | tr '\n' ' ')" "$T1 $T2 "
sed -n '/=== TEAR NIGHTLY FAILURE TOKENS ===/,$p' "$tmp/out" >"$tmp/tokens"
lacks "failure: a passing step's token left out" "$tmp/tokens" "tpbt1_PASSING_witness"
says "failure: summary FAIL row" "$tmp/out" "FAIL (exit 1)"
says "failure: summary PASS row" "$tmp/out" "PASS"
says "failure: count" "$tmp/out" "tear-nightly: 3 step(s) failed"

code="$(FAKE_FAIL="pins" run "$tmp/out" --only sync)"
is "no failing step: exit 0 (pins not run without sync pins)" "$code" 0
code="$(FAKE_FAIL="npm" FAKE_SAYS="no token here" run "$tmp/out" --only app)"
is "failure without a token: exit 1" "$code" 1
says "failure without a token: says none" "$tmp/out" "(none printed)"

# --- bad options -------------------------------------------------------------------------
for args in "--bogus" "--only web" "--schedule fifo" "--runs 0" "--runs abc" "--runs" "--system-runs -1" "--rust-runs 1.5" "--rust-shard 3" "--rust-shard 0/3" "--rust-shard 4/3" "--browser-runs 0" "--real-stack-runs 0" "--real-stack-runs x" "--seed x"; do
  # shellcheck disable=SC2086
  is "bad option '$args': exit 2" "$(run "$tmp/out" $args)" 2
  is "bad option '$args': nothing run" "$(calls)" 0
done
says "bad option: usage shown" "$tmp/out" "--only <stage>"
is "--help: exit 0" "$(run "$tmp/out" --help)" 0
says "--help: options" "$tmp/out" "--schedule <s>"

echo "tear-nightly tests: $passed passed, $failed failed"
[ "$failed" -eq 0 ]
