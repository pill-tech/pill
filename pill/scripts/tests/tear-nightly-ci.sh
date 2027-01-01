#!/usr/bin/env bash
# Tests of what .github/workflows/tear-nightly.yml runs, offline: pill/scripts/ci/tear-nightly-stage.sh with a stand-in
# campaign (TEAR_NIGHTLY_BIN), and pill/scripts/ci/tear-nightly-report.sh with a stand-in gh on PATH that logs its
# arguments and keeps the body it was given. Checks: a stage's status, summary and exit code when it passes, fails or
# is stopped; the tokens kept are the failures', never a coverage label's witness; a seed that is no number runs
# nothing; the report opens one issue, adds to the open one, and closes it only after a run of every stage that
# passed; a cancelled job, or one that left no artifact, is a failure; a part of the rust stage that failed is named,
# one that passed is not; a bad seed touches no issue; what a stage leaves reaches the report whether its run left one
# artifact or several, its tokens first. And of the workflow: report knows how many parts the rust stage has, no input is
# written into a command, and each stage is stopped before its job's own timeout.
#
#   bash pill/scripts/tests/tear-nightly-ci.sh
set -uo pipefail
here="$(cd "$(dirname "$0")/.." && pwd)"
repo="$(cd "$here/../.." && pwd)"
unset GITHUB_STEP_SUMMARY TEAR_SEED TEAR_RUST_SHARD RUST_PARTS STAGE RESULTS SHA RUN_URL GH_TOKEN GH_REPO
tmp="$(mktemp -d "${TMPDIR:-/tmp}/pill-tear-nightly-ci-test.XXXXXX")" || exit 1
[ -n "$tmp" ] || exit 1
trap 'rm -rf "$tmp"' EXIT
failed=0 passed=0
ok() { passed=$((passed + 1)); echo "ok   $1"; }
bad() { failed=$((failed + 1)); echo "FAIL $1" >&2; }
is() { if [ "$2" = "$3" ]; then ok "$1"; else bad "$1: '$2', not '$3'"; fi; }
says() { if grep -qF -- "$3" "$2"; then ok "$1"; else bad "$1: '$3' not in: $(tail -n 8 "$2" | tr '\n' ' ')"; fi; }
lacks() { if grep -qF -- "$3" "$2"; then bad "$1: '$3' is there"; else ok "$1"; fi; }

# --- a stage -------------------------------------------------------------------
# `timeout` is GNU's (the workflow's runners are Linux): elsewhere there is nothing of the stage to test.
if command -v timeout >/dev/null 2>&1 && tail --pid=1 -n 0 /dev/null 2>/dev/null; then
  fake="$tmp/campaign"
  cat >"$fake" <<'SH'
#!/usr/bin/env bash
echo "$*" >>"$FAKE_ARGS"
cat "$FAKE_SAYS"
[ -z "${FAKE_SLEEP:-}" ] || sleep "$FAKE_SLEEP"
exit "${FAKE_CODE:-0}"
SH
  chmod +x "$fake"
  stage() { # <args...>: the stage script with the stand-in; prints its exit code
    : >"$tmp/args"; : >"$tmp/step"; rm -rf "$tmp/stage"
    FAKE_ARGS="$tmp/args" FAKE_SAYS="$tmp/says" TEAR_NIGHTLY_BIN="$fake" GITHUB_STEP_SUMMARY="$tmp/step" \
      bash "$here/ci/tear-nightly-stage.sh" "$@" >"$tmp/out" 2>&1
    echo $?
  }

  printf '%s\n' '=== tear-nightly [sync] model tests ===' '  labels: seen 40% witness tpbt1_WITNESS' '=== tear-nightly summary (3s) ===' 'sync    model tests    PASS    3' >"$tmp/says"
  is "passed: exit" "$(stage sync 1 "$tmp/stage")" 0
  is "passed: arguments" "$(cat "$tmp/args")" "--only sync"
  is "passed: status" "$(cat "$tmp/stage/tear-nightly-sync/status")" passed
  says "passed: output shown" "$tmp/out" "=== tear-nightly [sync] model tests ==="
  says "passed: the table" "$tmp/stage/tear-nightly-sync/result.md" "sync    model tests    PASS    3"
  lacks "passed: no token" "$tmp/stage/tear-nightly-sync/result.md" "tpbt1_"
  is "passed: the job's summary" "$(cat "$tmp/step")" "$(cat "$tmp/stage/tear-nightly-sync/result.md")"

  printf '%s\n' '=== tear-nightly [rust] tear-hosts hunt ===' '  labels: witness tpbt1_WITNESS' '  replay: tear test x --replay tpbt1_REAL-1' \
    'ℹ PBT_REPLAY=tpbt2_PROP_2 npm run test:pbt' 'good: hunt runs=5 exit=0 token=none' 'sick: hunt runs=5 exit=1 token=tpbt1_REAL-1 failed=assert:x (assert)' \
    '=== tear-nightly summary (3s) ===' 'rust    tear-hosts hunt    FAIL (exit 1)    3' '' '=== TEAR NIGHTLY FAILURE TOKENS ===' tpbt1_REAL-1 tpbt1_WITNESS tpbt2_PROP_2 >"$tmp/says"
  is "failed: the stage's exit" "$(TEAR_SEED=42 FAKE_CODE=1 stage rust 1 "$tmp/stage")" 1
  is "failed: seed" "$(cat "$tmp/args")" "--only rust --seed 42"
  is "failed: status" "$(cat "$tmp/stage/tear-nightly-rust/status")" failed
  says "failed: the host and why" "$tmp/stage/tear-nightly-rust/result.md" "sick: hunt runs=5 exit=1 token=tpbt1_REAL-1 failed=assert:x (assert)"
  lacks "failed: a host that passed is left out" "$tmp/stage/tear-nightly-rust/result.md" "good: hunt"
  says "failed: two tokens" "$tmp/stage/tear-nightly-rust/result.md" "Replay tokens (2):"
  says "failed: a property test's token" "$tmp/stage/tear-nightly-rust/result.md" "tpbt2_PROP_2"
  lacks "failed: no coverage witness" "$tmp/stage/tear-nightly-rust/result.md" "tpbt1_WITNESS"

  { echo '=== tear-nightly summary (3s) ==='; echo '=== TEAR NIGHTLY FAILURE TOKENS ==='; for n in $(seq 10 34); do echo "tpbt1_T$n"; done; } >"$tmp/says"
  is "no failure line: exit" "$(FAKE_CODE=1 stage app 1 "$tmp/stage")" 1
  says "no failure line: the campaign's own list" "$tmp/stage/tear-nightly-app/result.md" "Replay tokens (25):"
  is "no failure line: at most 20 shown" "$(grep -c '^tpbt1_T' "$tmp/stage/tear-nightly-app/result.md")" 20

  # timeout's minutes, as seconds: a stand-in on PATH, so the test need not wait a minute.
  mkdir -p "$tmp/bin"
  real="$(command -v timeout)"
  printf '#!/usr/bin/env bash\nshift 2\nexec "%s" --kill-after=5 1s "$@"\n' "$real" >"$tmp/bin/timeout"
  chmod +x "$tmp/bin/timeout"
  printf '%s\n' '=== tear-nightly [browser] component tests ===' '  replay: tear test y --replay tpbt1_EARLY' >"$tmp/says"
  is "stopped: exit" "$(PATH="$tmp/bin:$PATH" FAKE_SLEEP=30 stage browser 1 "$tmp/stage")" 124
  is "stopped: status" "$(cat "$tmp/stage/tear-nightly-browser/status")" timed-out
  says "stopped: where it was" "$tmp/stage/tear-nightly-browser/result.md" "=== tear-nightly [browser] component tests ==="
  says "stopped: a failure it had already found" "$tmp/stage/tear-nightly-browser/result.md" "tpbt1_EARLY"

  echo nothing >"$tmp/says"
  is "a part of rust: exit" "$(TEAR_RUST_SHARD=2/9 stage rust 1 "$tmp/stage")" 0
  says "a part of rust: named" "$tmp/stage/tear-nightly-rust-2/result.md" "### rust 2/9: passed"

  for s in '1; id' '-1' 1e3 1234567890123456 ' 1'; do
    is "seed '$s': exit" "$(TEAR_SEED="$s" stage sync 1 "$tmp/stage")" 2
    is "seed '$s': nothing run" "$(cat "$tmp/args")" ""
  done
  is "an unknown stage: exit" "$(stage all 1 "$tmp/stage")" 2
else
  echo "skip the stage script: no GNU timeout and tail here"
fi

# --- the report ------------------------------------------------------------------
mkdir -p "$tmp/gh"
cat >"$tmp/gh/gh" <<'SH'
#!/usr/bin/env bash
echo "$*" >>"$FAKE_GH"
if [ "$1 $2" = "issue list" ]; then echo "${FAKE_OPEN:-}"; exit 0; fi
while [ "$#" -gt 0 ]; do [ "$1" != --body-file ] || cp "$2" "$FAKE_GH.body"; shift; done
exit "${FAKE_GH_CODE:-0}"
SH
chmod +x "$tmp/gh/gh"
report() { # the report with the stand-in; prints its exit code
  : >"$tmp/calls"; : >"$tmp/step"; rm -f "$tmp/calls.body"
  PATH="$tmp/gh:$PATH" FAKE_GH="$tmp/calls" GITHUB_STEP_SUMMARY="$tmp/step" RUST_PARTS=3 SHA=abc123 RUN_URL=https://example.test/run/1 \
    bash "$here/ci/tear-nightly-report.sh" "$tmp/results" >"$tmp/out" 2>&1
  echo $?
}
writes() { grep -vc '^issue list' "$tmp/calls"; }
green="sync=success app=success browser=success rust=success real-stack=success"
left() { # <stage> <status> <words>: what a stage's job left
  mkdir -p "$tmp/results/tear-nightly-$1"
  echo "$2" >"$tmp/results/tear-nightly-$1/status"
  echo "$3" >"$tmp/results/tear-nightly-$1/result.md"
}

is "all passed, no issue: exit" "$(RESULTS="$green" report)" 0
is "all passed, no issue: nothing written" "$(writes)" 0
is "all passed, an open issue: exit" "$(RESULTS="$green" FAKE_OPEN=7 report)" 0
says "all passed: closes it, citing the run" "$tmp/calls" "issue close 7 --comment Every stage passes at abc123: https://example.test/run/1"

left rust-1 passed "### rust 1/3: passed"
left rust-2 failed "### rust 2/3: failed, tpbt1_REAL"
red="${green/rust=success/rust=failure}"
is "a stage failed: exit" "$(RESULTS="$red" report)" 1
says "a stage failed: opens one" "$tmp/calls" "issue create --title Nightly tear campaign failed on main --label tear-nightly"
says "a stage failed: the label is there" "$tmp/calls" "label create tear-nightly"
says "a stage failed: which" "$tmp/calls.body" "| rust 2/3 | failed |"
lacks "a stage failed: not its part that passed" "$tmp/calls.body" "rust 1/3"
says "a stage failed: a part that left nothing" "$tmp/calls.body" "| rust 3/3 | job failure before the stage ended: see the run |"
says "a stage failed: the commit and run" "$tmp/calls.body" "Commit abc123, seed unset, [run](https://example.test/run/1)"
says "a stage failed: its token" "$tmp/calls.body" "tpbt1_REAL"
says "a stage failed: the summary too" "$tmp/step" "| rust 2/3 | failed |"
says "a stage failed: how to have one with no token again" "$tmp/calls.body" 'campaign.sh --only <id> hunt <runs> <seed>`'
is "with a seed: exit" "$(TEAR_SEED=42 RESULTS="$red" report)" 1
says "with a seed: said" "$tmp/calls.body" "Commit abc123, seed 42, [run]"
is "failed again: exit" "$(RESULTS="$red" FAKE_OPEN=7 report)" 1
says "failed again: added to the open one" "$tmp/calls" "issue comment 7 --body-file"
lacks "failed again: no second issue" "$tmp/calls" "issue create"
is "gh fails: so does the report" "$(RESULTS="$green" FAKE_OPEN=7 FAKE_GH_CODE=1 report)" 1

is "cancelled, no artifact: exit" "$(RESULTS="${green/app=success/app=cancelled}" report)" 1
says "cancelled, no artifact: said" "$tmp/calls.body" "| app | job cancelled before the stage ended: see the run |"
left sync passed "### sync: passed"
is "a stage passed in a failed job: exit" "$(RESULTS="${green/sync=success/sync=failure}" report)" 1
says "a stage passed in a failed job: said" "$tmp/calls.body" "| sync | passed, but its job: failure |"
left rust-2 passed "### rust 2/3: passed"
left rust-3 passed "### rust 3/3: passed"
is "every part passed in a failed job: exit" "$(RESULTS="$red" report)" 1
says "every part passed in a failed job: said" "$tmp/calls.body" "| rust | passed, but a part's job: failure |"

one="sync=skipped app=skipped browser=skipped rust=success real-stack=skipped"
is "one stage by hand, passed: exit" "$(STAGE=rust RESULTS="$one" FAKE_OPEN=7 report)" 0
is "one stage by hand, passed: the issue stays" "$(grep -c . "$tmp/calls")" 0
is "one stage by hand, failed: exit" "$(STAGE=rust RESULTS="${one/rust=success/rust=failure}" report)" 1
lacks "one stage by hand, failed: the others are not" "$tmp/calls.body" "| sync |"
is "every stage skipped in a full run: exit" "$(STAGE=all RESULTS="${green//success/skipped}" report)" 1
is "a bad seed: exit" "$(TEAR_SEED='1$(id)' RESULTS="${green//success/failure}" report)" 1
is "a bad seed: no issue" "$(grep -c . "$tmp/calls")" 0

# --- from a stage's job to the report ------------------------------------------------
# What a stage leaves, sent and fetched as the workflow does it: the pinned download-artifact unpacks each artifact into
# a folder of its name, but straight into `path` when it is merging, or when there is only one.
workflow="$repo/.github/workflows/tear-nightly.yml"
merge="$(sed -n '/actions\/download-artifact@/,/- name:/s/^ *merge-multiple: *//p' "$workflow")"
is "every stage's job sends the folder its stage wrote in" \
  "$(grep -c 'tear-nightly-stage.sh .* "$RUNNER_TEMP/tear-nightly"$' "$workflow") $(grep -c 'path: ${{ runner.temp }}/tear-nightly/$' "$workflow")" "5 5"
if declare -F stage >/dev/null; then
  sent() { # <artifact> <stage> <exit>: that stage, run on $tmp/says, and its artifact sent
    FAKE_CODE="$3" stage "$2" 1 "$tmp/stage" >/dev/null
    mkdir -p "$tmp/sent/$1" && cp -R "$tmp/stage/." "$tmp/sent/$1/"
  }
  fetch() { # every artifact sent, where the report looks
    local all=("$tmp"/sent/*) a to
    rm -rf "$tmp/results"
    for a in "${all[@]}"; do
      to="$tmp/results/${a##*/}"
      if [ "$merge" = true ] || [ "${#all[@]}" = 1 ]; then to="$tmp/results"; fi
      mkdir -p "$to" && cp -R "$a/." "$to/"
    done
    rm -rf "$tmp/sent"
  }
  fails() { printf '%s\n' "  replay: tear test x --replay $1" '=== tear-nightly summary (3s) ===' 'x    FAIL (exit 1)    3' >"$tmp/says"; }
  for s in sync app browser real-stack; do
    fails "tpbt1_ALONE-$s"
    sent "tear-nightly-$s" "$s" 1
    fetch
    alone="sync=skipped app=skipped browser=skipped rust=skipped real-stack=skipped"
    is "$s alone, failed: exit" "$(STAGE="$s" RESULTS="${alone/$s=skipped/$s=failure}" report)" 1
    says "$s alone, failed: said" "$tmp/calls.body" "| $s | failed |"
    says "$s alone, failed: its token" "$tmp/calls.body" "tpbt1_ALONE-$s"
  done

  fails tpbt1_ONLY
  TEAR_RUST_SHARD=2/3 sent tear-nightly-rust-2 rust 1
  fetch
  is "a full run that left one artifact: exit" "$(RESULTS="${green//success/failure}" report)" 1
  says "a full run that left one artifact: whose it is" "$tmp/calls.body" "| rust 2/3 | failed |"
  says "a full run that left one artifact: its token" "$tmp/calls.body" "tpbt1_ONLY"
  says "a full run that left one artifact: the others left none" "$tmp/calls.body" "| sync | job failure before the stage ended: see the run |"

  fails tpbt1_FIRST
  sent tear-nightly-sync sync 1
  fails tpbt1_SECOND
  TEAR_RUST_SHARD=1/3 sent tear-nightly-rust-1 rust 1
  sent tear-nightly-app app 0
  fetch
  is "several artifacts: exit" "$(RESULTS="sync=failure app=success browser=success rust=failure real-stack=success" report)" 1
  says "several artifacts: one's row" "$tmp/calls.body" "| sync | failed |"
  says "several artifacts: another's row" "$tmp/calls.body" "| rust 1/3 | failed |"
  says "several artifacts: one's token" "$tmp/calls.body" "tpbt1_FIRST"
  says "several artifacts: another's token" "$tmp/calls.body" "tpbt1_SECOND"

  # No summary, and a last 15 lines longer than the report's share for a stage.
  { echo '  replay: tear test x --replay tpbt1_LONG'; for _ in $(seq 15); do printf 'x%.0s' $(seq 300); echo; done; } >"$tmp/says"
  sent tear-nightly-sync sync 1
  fetch
  is "a long result: more than the report keeps" "$([ "$(wc -c <"$tmp/results/tear-nightly-sync/result.md")" -gt 4000 ] && echo yes)" yes
  is "a long result: exit" "$(STAGE=sync RESULTS="${alone/sync=skipped/sync=failure}" report)" 1
  says "a long result: its token" "$tmp/calls.body" "tpbt1_LONG"
  says "a long result: says it was cut" "$tmp/calls.body" "(cut: the rest is in the job's summary)"
  is "a long result: no code block left open" "$(($(grep -c '^```' "$tmp/calls.body") % 2))" 0
fi

# --- the workflow ------------------------------------------------------------------
is "no input is written into a command" "$(awk '/^ *run:/ { on = 1; match($0, /^ */); depth = RLENGTH } on && !/^ *run:/ { match($0, /^ */); if (NF && RLENGTH <= depth) on = 0 } on && /\$\{\{/' "$workflow" | wc -l | tr -d ' ')" 0
parts="$(sed -n 's/^ *part: \[\(.*\)\]$/\1/p' "$workflow" | tr -d ' ')"
count="$(sed -n 's/^ *RUST_PARTS: "\(.*\)"$/\1/p' "$workflow")"
is "rust's parts are 1 to what report is told" "$parts" "$(seq -s , 1 "${count:-0}")"
for s in sync app browser rust real-stack; do
  limit="$(sed -n "/^  $s:\$/,/timeout-minutes/s/.*timeout-minutes: //p" "$workflow")"
  inner="$(sed -n "s/.*tear-nightly-stage.sh $s \([0-9]*\) .*/\1/p" "$workflow")"
  if [ -n "$limit" ] && [ -n "$inner" ] && [ "$((limit - inner))" -ge 10 ]; then ok "$s is stopped before its job"; else bad "$s: stopped after '$inner' of its job's '$limit' minutes"; fi
done

echo "$passed passed, $failed failed"
[ "$failed" = 0 ]
