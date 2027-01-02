#!/usr/bin/env bash
# Tests of pill/scripts/boat-hub-tests.sh, offline: a copy of it in a
# temporary pill/ with three fake hub test binaries (two files, and a group's
# folder between them), and a fake cargo that
# "builds" each asked-for test binary (the library's and the pill-hub bin's
# unit tests, and each of those) beside the pill-hub bin itself, and "runs"
# them. Checks the batches and shards it plans (the unit tests as
# `--lib --bins`), that each batch's test binaries are there when nextest
# runs and deleted after (the bin itself kept), that a failing or unbuildable
# batch fails the run without stopping the next, that the end of the output
# names what failed in every batch and why (the panics, timeouts and aborts of
# a JUnit as nextest writes it; the test's own panic before another thread's or
# its Drop's as it aborted, no log lines after it, the first line of each one's
# why, no character cut in two) within what an incident quotes, that each
# batch's JUnit is kept, --keep, the args after `--`, that no cargo can eat the
# plan from stdin, --help (exit 0, also called by a relative path) and usage errors
# (exit 2), the memory warning, and that its sampler holds no output open.
# Runs its script under sh, dash and bash, or the shells given, with the
# system's awk, or the one PILL_TEST_AWK names; runs of it can go side by side. The merge train runs it when
# pill/scripts/boat-hub-tests.sh changes (its name is the script's).
#
#   bash pill/scripts/tests/boat-hub-tests.sh [SHELL...]
set -uo pipefail
here="$(cd "$(dirname "$0")/.." && pwd)"
# Each step fails closed before the trap is set: bash 3.2's `cd ""` succeeds
# where it is, so a failed mktemp would make tmp this folder, and the trap
# remove it.
tmp="$(mktemp -d "${TMPDIR:-/tmp}/boat-hub-tests-test.XXXXXX")" || exit 1
[ -n "$tmp" ] || exit 1
tmp="$(cd "$tmp" && pwd -P)" || exit 1
[ -n "$tmp" ] || exit 1
trap 'rm -rf "$tmp"' EXIT
failed=0 passed=0

ok() { passed=$((passed + 1)); echo "ok   $1"; }
bad() { failed=$((failed + 1)); echo "FAIL $1" >&2; }
same() { # <name> <got> <want>
  if [ "$2" = "$3" ]; then ok "$1"; else bad "$1: '$2', not '$3'"; fi
}
says() { # <name> <file> <text>
  if grep -qF -- "$3" "$2"; then ok "$1"; else bad "$1: '$3' not in $(basename "$2"): $(tail -n 8 "$2")"; fi
}

pill="$tmp/pill"
mkdir -p "$pill/scripts" "$pill/crates/hub/tests/common" "$tmp/bin"
cp "$here/boat-hub-tests.sh" "$here/boat-rust-env.sh" "$pill/scripts/"
# alpha and gamma are files, beta a group of two; `common` (whatever is in it),
# a folder with no main.rs and a group's own subfolder are no binary.
mkdir -p "$pill/crates/hub/tests/beta/nested" "$pill/crates/hub/tests/fixtures"
for t in alpha gamma beta/main beta/one beta/two beta/nested/main common/mod common/main fixtures/made; do
  : > "$pill/crates/hub/tests/$t.rs"
done

# The fake cargo. `test --no-run`: makes a test binary deps/<name>-<16 hex>
# for each --test, for --lib (pill_hub-0123…) and for --bins (the bin's unit
# tests, pill_hub-1111…), and the pill-hub bin itself (pill_hub-fedc…, not a
# test), and says so as cargo's JSON does; fails (after building the rest)
# when FAKE_BUILD_FAIL names one of its tests, as rustc words it. `nextest
# run`: logs its args and which of its test binaries are there, writes
# junit.xml and fails when FAKE_FAIL (names, spaces between) has one of its
# tests: FAKE_FAILURES of them in the JUnit (default 1; 0: it names none),
# beside a pass and a flake; or, with FAKE_JUNIT, the testcases in that file.
# With FAKE_DRAIN set, both read all of
# their stdin first, as a cargo that ate the runner's plan would.
cat > "$tmp/bin/cargo" <<'EOF'
#!/bin/sh
t=${CARGO_TARGET_DIR:?}/debug/deps
mkdir -p "$t"
if [ "$1 $2" = "nextest --version" ]; then echo "cargo-nextest 0.9.152"; exit 0; fi
[ -z "${FAKE_DRAIN:-}" ] || cat > /dev/null
exes=
prev=
for a in "$@"; do
  case "$prev" in --test) exes="$exes $a-0123456789abcdef" ;; esac
  [ "$a" = --lib ] && exes="$exes pill_hub-0123456789abcdef"
  [ "$a" = --bins ] && exes="$exes pill_hub-1111111111111111"
  prev=$a
done
if [ "$1 $2" = "test --no-run" ]; then
  rc=0
  for e in $exes; do
    if [ "${e%-*}" = "${FAKE_BUILD_FAIL:-}" ]; then
      rc=101
      printf 'error[E0425]: cannot find value `x` in this scope\n   --> crates/hub/tests/%s.rs:3:5\n' "${e%-*}" >&2
      for i in $(seq 80); do echo "warning: unused variable $i" >&2; done
      echo "error: could not compile \`pill-hub\` (test \"${e%-*}\") due to 1 previous error" >&2
      continue
    fi
    : > "$t/$e"
    echo "{\"reason\":\"compiler-artifact\",\"profile\":{\"opt_level\":\"0\",\"debuginfo\":0,\"test\":true},\"executable\":\"$t/$e\",\"fresh\":false}"
  done
  : > "$t/pill_hub-fedcba9876543210"
  echo "{\"reason\":\"compiler-artifact\",\"profile\":{\"opt_level\":\"0\",\"debuginfo\":0,\"test\":false},\"executable\":\"$t/pill_hub-fedcba9876543210\",\"fresh\":false}"
  exit $rc
fi
if [ "$1 $2" = "nextest run" ]; then
  shift 2
  echo "nextest $*" >> "$FAKE_LOG"
  for e in $exes; do [ -f "$t/$e" ] && echo "there $e" >> "$FAKE_LOG"; done
  red=
  for e in $exes; do case " ${FAKE_FAIL:-} " in *" ${e%-*} "*) red=${e%-*} ;; esac; done
  mkdir -p "$CARGO_TARGET_DIR/nextest/boat"
  {
    echo '<testsuites name="nextest-run">'
    echo '  <testsuite name="pill-hub">'
    echo '    <testcase name="passes" classname="pill-hub::any" time="0.1">'
    echo '    </testcase>'
    echo '    <testcase name="flaky" classname="pill-hub::any"><flakyFailure type="test failure">x</flakyFailure></testcase>'
    i=0
    if [ -n "$red" ] && [ -n "${FAKE_JUNIT:-}" ]; then cat "$FAKE_JUNIT"; i=${FAKE_FAILURES:-1}; fi
    while [ -n "$red" ] && [ "$i" -lt "${FAKE_FAILURES:-1}" ]; do
      i=$((i + 1))
      echo "    <testcase name=\"group::a_failing_test_with_a_name_as_long_as_the_hubs_own_often_are_$i\" classname=\"pill-hub::$red\" time=\"1.0\">"
      echo '      <failure message="thread &apos;x&apos; panicked" type="test failure">assertion &lt;failure&gt; failed</failure>'
      echo '    </testcase>'
    done
    echo '  </testsuite>'
    echo '</testsuites>'
  } > "$CARGO_TARGET_DIR/nextest/boat/junit.xml"
  for i in $(seq 100); do echo "        PASS [   0.1s] pill-hub::any test_$i" >&2; done
  [ -z "$red" ] || { echo "error: test run failed in $red" >&2; exit 100; }
  exit 0
fi
echo "fake cargo: $*" >&2
exit 3
EOF
chmod +x "$tmp/bin/cargo"
if [ -n "${PILL_TEST_AWK:-}" ]; then
  awk_path="$(command -v "$PILL_TEST_AWK")" || { echo "no such awk: $PILL_TEST_AWK" >&2; exit 1; }
  ln -s "$awk_path" "$tmp/bin/awk"
fi

# Testcases as cargo-nextest 0.9.152 writes them (job_01MBBEJ3NWW56CP58HZ1DQBXBG),
# and two it was not seen to: a panic with its backtrace (RUST_BACKTRACE=1),
# and a passing test's output that says `panicked`.
cat > "$tmp/real.xml" <<'EOF'
        <testcase name="t::quiet" classname="pill-hub::real" timestamp="2027-01-02T14:58:58.473+00:00" time="0.007">
            <system-err>thread &apos;t::quiet&apos; (1) panicked at src/quiet.rs:1:1:
not a failure
</system-err>
        </testcase>
        <testcase name="t::eq" classname="pill-hub::real" timestamp="2027-01-02T14:58:58.473+00:00" time="0.012">
            <failure message="thread &apos;t::eq&apos; (10865) panicked at src/lib.rs:3:89" type="test failure with exit code 101">thread &apos;t::eq&apos; (10865) panicked at src/lib.rs:3:89:
assertion `left == right` failed: the lists &amp; &quot;things&quot; differ
  left: [1, 2]
 right: [1, 3]
note: run with `RUST_BACKTRACE=1` environment variable to display a backtrace</failure>
            <system-out>
running 1 test
out line
</system-out>
            <system-err>some &lt;log&gt; red
</system-err>
        </testcase>
        <testcase name="t::hang" classname="pill-hub::real" timestamp="2027-01-02T14:58:58.483+00:00" time="600.015">
            <failure type="test timeout"/>
            <system-out>
running 1 test
</system-out>
            <system-err>one
two
three
waiting for the &lt;node&gt;
</system-err>
        </testcase>
        <testcase name="t::hang_after_panic" classname="pill-hub::real" timestamp="2027-01-02T14:58:58.483+00:00" time="2.009">
            <failure message="thread &apos;&lt;unnamed&gt;&apos; (10868) panicked at src/lib.rs:11:67" type="test timeout">thread &apos;&lt;unnamed&gt;&apos; (10868) panicked at src/lib.rs:11:67:
in a thread
note: run with `RUST_BACKTRACE=1` environment variable to display a backtrace</failure>
            <system-err>
thread &apos;&lt;unnamed&gt;&apos; (10868) panicked at src/lib.rs:11:67:
in a thread
</system-err>
        </testcase>
        <testcase name="t::abort" classname="pill-hub::real" timestamp="2027-01-02T14:58:58.473+00:00" time="0.480">
            <failure message="process aborted with signal 6 (SIGABRT)" type="test abort">process aborted with signal 6 (SIGABRT)</failure>
            <system-out>
running 1 test
</system-out>
            <system-err>bye
</system-err>
        </testcase>
        <testcase name="t::exit" classname="pill-hub::real" timestamp="2027-01-02T14:58:58.474+00:00" time="0.007">
            <failure type="test failure with exit code 3"/>
            <system-out>
running 1 test
only on stdout
</system-out>
            <system-err></system-err>
        </testcase>
        <testcase name="t::result" classname="pill-hub::real" timestamp="2027-01-02T14:58:58.506+00:00" time="0.009">
            <failure message="Error: &quot;returned error&quot;" type="test failure with exit code 101">Error: &quot;returned error&quot;</failure>
            <system-err>Error: &quot;returned error&quot;
</system-err>
        </testcase>
        <testcase name="t::retried" classname="pill-hub::real" timestamp="2027-01-02T14:58:58.515+00:00" time="0.012">
            <failure type="test timeout"/>
            <rerunFailure timestamp="2027-01-02T14:58:58.529+00:00" time="0.008" type="test timeout">
                <system-err>of the retry
</system-err>
            </rerunFailure>
            <system-err>of the first try
</system-err>
        </testcase>
        <testcase name="t::backtrace" classname="pill-hub::real" timestamp="2027-01-02T14:58:58.515+00:00" time="0.012">
            <failure message="thread &apos;t::backtrace&apos; (9) panicked at src/lib.rs:16:28" type="test failure with exit code 101">thread &apos;t::backtrace&apos; (9) panicked at src/lib.rs:16:28:
always
stack backtrace:
   0: std::panicking::begin_panic</failure>
        </testcase>
EOF
# What nextest's own pick, the last panic of any thread, hides: the test's own
# panic, the error it returned, that it did not panic as it should have or not
# with what it should have, and where a test that hung was. The last one failed
# by no more than what nextest says.
cat > "$tmp/hidden.xml" <<'EOF'
        <testcase name="t::own" classname="pill-hub::hidden" time="0.1">
            <failure message="x" type="test failure with exit code 101">thread &apos;tokio-runtime-worker&apos; (12) panicked at src/worker.rs:5:5:
channel closed</failure>
            <system-out>
running 1 test
</system-out>
            <system-err>
thread &apos;t::own&apos; (11) panicked at src/caught.rs:1:1:
caught before
note: run with `RUST_BACKTRACE=1` environment variable to display a backtrace

thread &apos;t::own&apos; (11) panicked at src/lib.rs:20:9:
assertion `left == right` failed
  left: 1
 right: 2

thread &apos;tokio-runtime-worker&apos; (12) panicked at src/worker.rs:5:5:
channel closed
</system-err>
        </testcase>
        <testcase name="t::returned" classname="pill-hub::hidden" time="0.1">
            <failure message="x" type="test failure with exit code 101">thread &apos;&lt;unnamed&gt;&apos; (22) panicked at src/worker.rs:6:6:
gone</failure>
            <system-err>Error: &quot;no such vault&quot;

thread &apos;&lt;unnamed&gt;&apos; (22) panicked at src/worker.rs:6:6:
gone
</system-err>
        </testcase>
        <testcase name="t::should_msg" classname="pill-hub::hidden" time="0.006">
            <failure message="x" type="test failure with exit code 101">thread &apos;t::should_msg&apos; (10882) panicked at src/lib.rs:9:65:
xyz
note: run with `RUST_BACKTRACE=1` environment variable to display a backtrace</failure>
            <system-out>
running 1 test
test t::should_msg - should panic ... FAILED

failures:

---- t::should_msg stdout ----
note: panic did not contain expected string
      panic message: &quot;xyz&quot;
 expected substring: &quot;abc&quot;

failures:
    t::should_msg

test result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 13 filtered out; finished in 0.00s

</system-out>
            <system-err>
thread &apos;t::should_msg&apos; (10882) panicked at src/lib.rs:9:65:
xyz
note: run with `RUST_BACKTRACE=1` environment variable to display a backtrace
</system-err>
        </testcase>
        <testcase name="t::should" classname="pill-hub::hidden" time="0.005">
            <failure message="x" type="test failure with exit code 101">thread &apos;&lt;unnamed&gt;&apos; (32) panicked at src/worker.rs:7:7:
worker died</failure>
            <system-out>
running 1 test
test t::should - should panic ... FAILED

failures:

---- t::should stdout ----
note: test did not panic as expected at src/lib.rs:8:32

failures:
    t::should

</system-out>
            <system-err>
thread &apos;&lt;unnamed&gt;&apos; (32) panicked at src/worker.rs:7:7:
worker died
</system-err>
        </testcase>
        <testcase name="t::hung" classname="pill-hub::hidden" time="600.1">
            <failure message="x" type="test timeout">thread &apos;t::hung&apos; (41) panicked at src/caught.rs:2:2:
caught before it hung
node 1 up
node 2 up
node 3 up
waiting for node 4</failure>
            <system-out>
running 1 test
test t::hung has been running for over 60 seconds
polling again
</system-out>
            <system-err>
thread &apos;t::hung&apos; (41) panicked at src/caught.rs:2:2:
caught before it hung
node 1 up
node 2 up
node 3 up
waiting for node 4
</system-err>
        </testcase>
        <testcase name="t::other" classname="pill-hub::hidden" time="0.1">
            <failure message="x" type="test failure with exit code 1">thread &apos;&lt;unnamed&gt;&apos; (52) panicked at src/worker.rs:8:8:
took the process down</failure>
            <system-err>
thread &apos;&lt;unnamed&gt;&apos; (52) panicked at src/worker.rs:8:8:
took the process down
</system-err>
        </testcase>
EOF
# What ends an abort hides: a panic in a Drop as the test's own panic unwound.
# As nextest 0.9.152 and Rust 1.101 write it (job_01MBBM9J7VM377GK5ZC1K2VTCZ),
# the backtraces shortened: the first panic has none, or a short one with
# RUST_BACKTRACE=1, a full one only with `full`; those raised as it unwound
# always a full one; the one Rust aborts with may have one or not. Then what
# a caught panic hides, and log lines after a panic.
full='stack backtrace:
   0:     0x5562dfc74ca1 - std[c48635be1e3e3079]::backtrace_rs::backtrace::libunwind::trace
                               at /rustc/4fe83d83/library/std/src/../../backtrace/src/backtrace/libunwind.rs:117:9'
run_with='note: run with `RUST_BACKTRACE=1` environment variable to display a backtrace'
in_drop="panicked at /rustc/4fe83d83/library/core/src/panicking.rs:233:5:
panic in a destructor during cleanup"
in_c="panicked at /rustc/4fe83d83/library/core/src/panicking.rs:225:5:
panic in a function that cannot unwind
$full"
abort() { # <test> <the panicking thread, as nextest names it> <its last panic>, stderr before it on stdin
  echo "<testcase name=\"t::$1\" classname=\"pill-hub::abort\" time=\"0.1\">"
  echo "            <failure message=\"2 errors occurred executing test\" type=\"test abort\">2 errors occurred executing test:"
  echo "* process aborted with signal 6 (SIGABRT)"
  printf '%s\n' "thread &apos;$2 $3" "thread caused non-unwinding panic. aborting." | sed '1s/^/* /; 2,$s/^/  /'
  echo "</failure>"
  printf '            <system-out>\nrunning 1 test\n</system-out>\n            <system-err>'
  cat
  printf '%s\n' "" "thread &apos;$2 $3" "thread caused non-unwinding panic. aborting." "</system-err>" "        </testcase>"
}
{
  abort drop "t::drop&apos; (11)" "$in_drop" <<EOF

thread &apos;t::drop&apos; (11) panicked at src/caught.rs:1:1:
caught before
$run_with

thread &apos;t::drop&apos; (11) panicked at src/lib.rs:20:9:
assertion \`left == right\` failed: the lists
  left: 1
 right: 2
pill-hub: stopped

thread &apos;t::drop&apos; (11) panicked at src/node.rs:9:9:
node dropped too soon
$full
EOF
  # With RUST_BACKTRACE=1, and a panic caught in the Drop.
  abort nested "t::nested&apos; (12)" "$in_drop
$full" <<EOF

thread &apos;t::nested&apos; (12) panicked at src/lib.rs:21:9:
the first
stack backtrace:
   0: __rustc::rust_begin_unwind
             at /rustc/4fe83d83/library/std/src/panicking.rs:676:5
note: Some details are omitted, run with \`RUST_BACKTRACE=full\` for a verbose backtrace.

thread &apos;t::nested&apos; (12) panicked at src/node.rs:8:8:
caught in the drop
$full

thread &apos;t::nested&apos; (12) panicked at src/node.rs:9:9:
node dropped too soon
$full
EOF
  # With RUST_BACKTRACE=full.
  abort full "t::full&apos; (13)" "$in_drop" <<EOF

thread &apos;t::full&apos; (13) panicked at src/caught.rs:2:2:
caught before
$full

thread &apos;t::full&apos; (13) panicked at src/lib.rs:25:9:
the second
$full

thread &apos;t::full&apos; (13) panicked at src/node.rs:9:9:
node dropped too soon
$full
EOF
  abort worker "&lt;unnamed&gt;&apos; (14)" "$in_drop" <<EOF

thread &apos;&lt;unnamed&gt;&apos; (14) panicked at src/worker.rs:5:5:
worker failed
$run_with

thread &apos;&lt;unnamed&gt;&apos; (14) panicked at src/node.rs:9:9:
node dropped too soon
$full
EOF
  # The test's own panic, then another thread's.
  abort both "&lt;unnamed&gt;&apos; (21)" "$in_drop" <<EOF

thread &apos;t::both&apos; (20) panicked at src/lib.rs:26:9:
its own
$run_with

thread &apos;&lt;unnamed&gt;&apos; (21) panicked at src/worker.rs:6:6:
worker failed
$run_with

thread &apos;&lt;unnamed&gt;&apos; (21) panicked at src/node.rs:9:9:
node dropped too soon
$full
EOF
  abort in_c "t::in_c&apos; (22)" "$in_c" <<EOF

thread &apos;t::in_c&apos; (22) panicked at src/caught.rs:1:1:
caught before
$run_with

thread &apos;t::in_c&apos; (22) panicked at src/ffi.rs:7:7:
in C
EOF
  cat <<'EOF'
<testcase name="t::caught_abort" classname="pill-hub::abort" time="0.1">
            <failure message="2 errors occurred executing test" type="test abort">2 errors occurred executing test:
* process aborted with signal 6 (SIGABRT)
* thread &apos;t::caught_abort&apos; (15) panicked at src/caught.rs:3:3:
  caught before
  note: run with `RUST_BACKTRACE=1` environment variable to display a backtrace
</failure>
            <system-err>
thread &apos;t::caught_abort&apos; (15) panicked at src/caught.rs:3:3:
caught before
note: run with `RUST_BACKTRACE=1` environment variable to display a backtrace
</system-err>
        </testcase>
        <testcase name="t::overflow" classname="pill-hub::abort" time="0.1">
            <failure message="2 errors occurred executing test" type="test abort">2 errors occurred executing test:
* process aborted with signal 6 (SIGABRT)
* thread &apos;t::overflow&apos; (23) panicked at src/caught.rs:3:3:
  caught before
  note: run with `RUST_BACKTRACE=1` environment variable to display a backtrace
</failure>
            <system-err>
thread &apos;t::overflow&apos; (23) panicked at src/caught.rs:3:3:
caught before
note: run with `RUST_BACKTRACE=1` environment variable to display a backtrace

thread &apos;t::overflow&apos; (23) has overflowed its stack
fatal runtime error: stack overflow, aborting
</system-err>
        </testcase>
        <testcase name="t::full_own" classname="pill-hub::abort" time="0.1">
            <failure message="x" type="test failure with exit code 101">thread &apos;&lt;unnamed&gt;&apos; (25) panicked at src/worker.rs:5:5:
channel closed
stack backtrace:
   0:     0x5562dfc74ca1 - std[c48635be1e3e3079]::backtrace_rs::backtrace::libunwind::trace</failure>
            <system-err>
thread &apos;t::full_own&apos; (24) panicked at src/lib.rs:27:9:
its own
stack backtrace:
   0:     0x5562dfc74ca1 - std[c48635be1e3e3079]::backtrace_rs::backtrace::libunwind::trace

thread &apos;&lt;unnamed&gt;&apos; (25) panicked at src/worker.rs:5:5:
channel closed
stack backtrace:
   0:     0x5562dfc74ca1 - std[c48635be1e3e3079]::backtrace_rs::backtrace::libunwind::trace
</system-err>
        </testcase>
        <testcase name="t::returned_after" classname="pill-hub::abort" time="0.1">
            <failure message="x" type="test failure with exit code 101">thread &apos;t::returned_after&apos; (16) panicked at src/caught.rs:4:4:
caught before
note: run with `RUST_BACKTRACE=1` environment variable to display a backtrace</failure>
            <system-err>
Error: of a child, before

thread &apos;t::returned_after&apos; (16) panicked at src/caught.rs:4:4:
caught before
note: run with `RUST_BACKTRACE=1` environment variable to display a backtrace
Error: &quot;no such vault&quot;
pill-hub: stopped
</system-err>
        </testcase>
        <testcase name="t::error_before" classname="pill-hub::abort" time="0.1">
            <failure message="x" type="test failure with exit code 101">thread &apos;t::error_before&apos; (17) panicked at src/lib.rs:22:9:
pill-hub: said no
2027-01-02T14:58:58.473Z  INFO hub: stopped</failure>
            <system-err>Error: of a child, before

thread &apos;t::error_before&apos; (17) panicked at src/lib.rs:22:9:
pill-hub: said no
2027-01-02T14:58:58.473Z  INFO hub: stopped
</system-err>
        </testcase>
        <testcase name="t::logged" classname="pill-hub::abort" time="0.1">
            <failure message="x" type="test failure with exit code 101">thread &apos;t::logged&apos; (18) panicked at src/lib.rs:23:9:
assertion `left == right` failed
  left: 1
 right: Node {
    up: true,
}
node 1 stopped</failure>
        </testcase>
        <testcase name="t::hung_after" classname="pill-hub::abort" time="600.1">
            <failure message="x" type="test timeout">thread &apos;t::hung_after&apos; (19) panicked at src/caught.rs:5:5:
caught before it hung
node 1 up
node 2 up</failure>
            <system-err>
thread &apos;t::hung_after&apos; (19) panicked at src/caught.rs:5:5:
caught before it hung
node 1 up
node 2 up
</system-err>
        </testcase>
EOF
} > "$tmp/abort.xml"
# A log in what a panic said, or after it: with an end to the message (a
# backtrace, or the note in place of one) all before it is the message, and an
# `Error: ` of a log is not the test's.
log_case() { # <test>, its stderr on stdin, its last panic what nextest quotes
  cat > "$tmp/stderr"
  echo "<testcase name=\"t::$1\" classname=\"pill-hub::logs\" time=\"0.1\">"
  echo "            <failure message=\"x\" type=\"test failure with exit code 101\">$(awk '/^thread / { said = "" } { said = said $0 "\n" } END { printf "%s", said }' "$tmp/stderr")</failure>"
  echo "            <system-err>"
  cat "$tmp/stderr"
  printf '%s\n' "</system-err>" "        </testcase>"
}
short='stack backtrace:
   0: __rustc::rust_begin_unwind
             at /rustc/4fe83d83/library/std/src/panicking.rs:676:5
note: Some details are omitted, run with `RUST_BACKTRACE=full` for a verbose backtrace.'
{
  log_case in_message <<EOF
thread &apos;t::in_message&apos; (31) panicked at tests/common/mod.rs:496:17:
the hub exited before its socket was up (exit status: 1):
pill-hub: the store is newer than this hub: schema 412, it knows 409
pill-hub: stopped
$run_with
EOF
  log_case in_assert_eq <<EOF
thread &apos;t::in_assert_eq&apos; (32) panicked at src/lib.rs:30:9:
assertion \`left == right\` failed: the gate
2027-01-02T14:58:58.473Z  INFO hub: up
pill-hub: stopped
  left: 1
 right: 2
$short
EOF
  # What a node that died says last, in the log printed as its test fails.
  log_case dumped <<EOF
thread &apos;t::dumped&apos; (33) panicked at src/lib.rs:31:9:
assertion \`left == right\` failed: the place is listed
  left: 0
 right: 1
$short
--- the node&apos;s log ---
2027-01-02T14:58:58.473Z  INFO node: up
Error: the hub turned this node away: revoked
EOF
  # The same log in what the panic said.
  log_case error_in_message <<EOF
thread &apos;t::error_in_message&apos; (34) panicked at tests/common/mod.rs:1107:21:
the node ended (exit status: 1) before a hub welcomed it:
2027-01-02T14:58:58.473Z  INFO node: up
Error: the hub turned this node away: revoked
$run_with
EOF
  # Each after a caught panic, which took the note: no end is known.
  log_case no_end <<EOF
thread &apos;t::no_end&apos; (35) panicked at src/caught.rs:6:6:
caught before
$run_with

thread &apos;t::no_end&apos; (35) panicked at tests/common/mod.rs:1107:21:
the node ended (exit status: 1) before a hub welcomed it:
pill-node: up
Error: the hub turned this node away: revoked
EOF
  log_case no_end_quoted <<EOF
thread &apos;t::no_end_quoted&apos; (36) panicked at src/caught.rs:6:6:
caught before
$run_with

thread &apos;t::no_end_quoted&apos; (36) panicked at src/caught.rs:7:7:
caught again
Error: &quot;no such vault&quot;
EOF
  # A node's own panic, with an end, and the error after it, both in the log
  # that what the test's panic said quotes.
  log_case nested_panic <<EOF
thread &apos;t::nested_panic&apos; (38) panicked at tests/common/mod.rs:1107:21:
the node ended (exit status: 1) before a hub welcomed it:
pill-node: up
thread &apos;main&apos; (39) panicked at src/node.rs:10:10:
lost the hub
$run_with
Error: the hub turned this node away: revoked
$run_with
EOF
  # A line at the margin in the right side of an assert_eq!, before its end.
  log_case right_cause <<EOF
thread &apos;t::right_cause&apos; (40) panicked at src/lib.rs:32:9:
assertion \`left == right\` failed: the vault opens
  left: Ok(1)
 right: Err(no such vault

Caused by:
    the key was revoked)
$run_with
EOF
  # Returned after a panic whose message has an end, a log and an error in it.
  log_case returned <<EOF
thread &apos;t::returned&apos; (37) panicked at src/caught.rs:8:8:
the node ended:
Error: of the node
$short
Error: &quot;no such vault&quot;
EOF
} > "$tmp/logs.xml"
# <count> <width>: failures whose why is two lines of about that width, but a
# short one for each third.
wide() {
  local i w
  for i in $(seq "$1"); do
    w=$2; [ $((i % 3)) != 0 ] || w=1
    echo "<testcase name=\"group::a_failing_test_with_a_name_as_long_as_the_hubs_own_often_are_$i\" classname=\"pill-hub::w\" time=\"1.0\"><failure type=\"test failure with exit code 101\">Error: first line of $i $(printf "%0${w}d" 0)"
    printf "second line of $i %0${w}d\n</failure></testcase>\n" 0
  done
}
# Lines too long to quote, of characters of 2, 3 and 4 bytes, each starting at
# every offset a cut could fall on.
i=0
for c in é 語 🦀; do
  for pad in '' x xx xxx; do
    i=$((i + 1))
    echo "<testcase name=\"utf8_$i\" classname=\"pill-hub::utf8\" time=\"1.0\"><failure type=\"test failure with exit code 101\">Error: $pad$(printf "%0900d" 0 | sed "s/0/$c/g")</failure></testcase>"
  done
done > "$tmp/utf8.xml"
# 30 failures, each with a why of 40 long lines: more than any share holds.
for i in $(seq 30); do
  echo "<testcase name=\"group::a_failing_test_with_a_name_as_long_as_the_hubs_own_often_are_$i\" classname=\"pill-hub::long\" time=\"1.0\"><failure type=\"test failure with exit code 101\">thread &apos;tokio-runtime-worker&apos; (7) panicked at crates/hub/tests/long.rs:$i:9:"
  for j in $(seq 40); do printf 'line %s of why %s %0300d\n' "$j" "$i" 0; done
  echo '</failure></testcase>'
done > "$tmp/long.xml"

# Its output as green-main-watch joins it (stdout, then stderr) is in
# $tmp/<case>.out, its exit status in $tmp/<case>.rc.
run() { # <shell> <case> [env...] -- [args...]
  local shell="$1" name="$2"; shift 2
  local envs=()
  while [ $# -gt 0 ] && [ "$1" != -- ]; do envs+=("$1"); shift; done
  shift
  rm -rf "$tmp/target"
  : > "$tmp/$name.log"
  env -i PATH="$tmp/bin:/usr/bin:/bin" HOME="$tmp" CARGO_TARGET_DIR="$tmp/target" FAKE_LOG="$tmp/$name.log" \
    PILL_BOAT_MEMINFO=/nonexistent PILL_BOAT_CGROUP_MEM_MAX=/nonexistent PILL_HUB_TEST_DF_EVERY=1 "${envs[@]}" \
    "$shell" "$pill/scripts/boat-hub-tests.sh" "$@" > "$tmp/$name.out" 2> "$tmp/$name.err"
  echo $? > "$tmp/$name.rc"
  cat "$tmp/$name.err" >> "$tmp/$name.out"
}
# What a green-main-watch incident quotes of a case: the last 60 lines, and of
# those the last 6000 characters.
quoted() { tail -n 60 "$tmp/$1.out" | tail -c 6000 > "$tmp/$1.quoted"; }
deps() { ls "$tmp/target/debug/deps" 2>/dev/null | LC_ALL=C sort | tr '\n' ' '; }

# An interval of this run's own, so that none beside it has a sleep like it.
nap="37.$$"
shells=("$@")
if [ $# = 0 ]; then
  shells=(sh bash)
  command -v dash >/dev/null 2>&1 && shells+=(dash)
fi
for sh in "${shells[@]}"; do
  # The plan.
  run "$sh" list -- --list --batch 2
  same "$sh: --list exits 0" "$(cat "$tmp/list.rc")" 0
  same "$sh: --list plans the unit tests (lib and bin), then the files and the group two at a time" "$(grep -v '^boat-hub-tests' "$tmp/list.out")" \
    "1: --lib --bins
2: --test alpha --test beta
3: --test gamma"
  says "$sh: --list counts them" "$tmp/list.out" "boat-hub-tests: 3 batches, 3 test binaries, lib yes, shard 1/1"
  run "$sh" shard -- --list --shard 2/2
  same "$sh: shard 2/2 deals out the second, the group, no lib" "$(grep -v '^boat-hub-tests' "$tmp/shard.out")" "1: --test beta"
  run "$sh" shard1 -- --list --shard=1/2 --tests
  same "$sh: shard 1/2 --tests" "$(grep -v '^boat-hub-tests' "$tmp/shard1.out")" "1: --test alpha --test gamma"
  run "$sh" libonly -- --list --lib
  same "$sh: --lib alone is the lib and bin unit tests" "$(grep -v '^boat-hub-tests' "$tmp/libonly.out")" "1: --lib --bins"
  run "$sh" both -- --list --tests --lib --batch=3
  same "$sh: --tests --lib is both" "$(grep -v '^boat-hub-tests' "$tmp/both.out")" "1: --lib --bins
2: --test alpha --test beta --test gamma"
  for bad_args in "--batch 0" "--batch x" "--shard 3/2" "--shard 0/2" "--shard 1/" "--shard 2" "--shard=2" "--shard 1/2/3" "--nope" "--batch"; do
    # shellcheck disable=SC2086
    run "$sh" usage -- $bad_args
    same "$sh: '$bad_args' is a usage error" "$(cat "$tmp/usage.rc")" 2
  done
  run "$sh" shardslash -- --shard 2
  says "$sh: '--shard 2' says it takes I/N" "$tmp/shardslash.out" "--shard takes I/N, not '2'"
  run "$sh" wrong -- --nope
  says "$sh: a wrong argument shows the help" "$tmp/wrong.out" "Runs pill-hub's whole test suite"

  # --help: the header, exit 0, also called by a path relative to where it
  # is called from (it runs from pill/ by then).
  run "$sh" help -- --help
  same "$sh: --help exits 0" "$(cat "$tmp/help.rc")" 0
  says "$sh: --help says what it runs" "$tmp/help.out" "Runs pill-hub's whole test suite"
  (cd "$tmp" && env -i PATH="$tmp/bin:/usr/bin:/bin" HOME="$tmp" "$sh" pill/scripts/boat-hub-tests.sh --help > "$tmp/relhelp.out" 2>&1; echo $? > "$tmp/relhelp.rc")
  same "$sh: --help by a relative path exits 0" "$(cat "$tmp/relhelp.rc")" 0
  says "$sh: --help by a relative path says what it runs" "$tmp/relhelp.out" "--shard I/N"

  # A full run: every batch's binaries there for nextest and gone after; the
  # bin kept; a JUnit per batch.
  run "$sh" pass -- --batch 2 -- -E 'test(x)'
  same "$sh: a passing run exits 0" "$(cat "$tmp/pass.rc")" 0
  same "$sh: nextest ran each batch with the args after --" "$(grep '^nextest' "$tmp/pass.log")" \
    "nextest --locked --profile boat --no-tests=pass -p pill-hub --lib --bins -E test(x)
nextest --locked --profile boat --no-tests=pass -p pill-hub --test alpha --test beta -E test(x)
nextest --locked --profile boat --no-tests=pass -p pill-hub --test gamma -E test(x)"
  same "$sh: each batch's binaries were there when it ran" "$(grep '^there' "$tmp/pass.log" | tr '\n' ' ')" \
    "there pill_hub-0123456789abcdef there pill_hub-1111111111111111 there alpha-0123456789abcdef there beta-0123456789abcdef there gamma-0123456789abcdef "
  same "$sh: test binaries deleted (the bin's unit tests too), the bin itself kept" "$(deps)" "pill_hub-fedcba9876543210 "
  same "$sh: a JUnit per batch" "$(ls "$tmp/target/nextest/boat" | tr '\n' ' ')" "junit-1.xml junit-2.xml junit-3.xml "
  says "$sh: says the peak disk" "$tmp/pass.out" "peak disk"
  says "$sh: says the peak memory" "$tmp/pass.out" "peak memory"
  says "$sh: says the disk before" "$tmp/pass.out" "boat-hub-tests: disk before:"
  says "$sh: says the disk after each batch" "$tmp/pass.out" "boat-hub-tests: disk after batch 3:"
  says "$sh: no test debug info" "$tmp/pass.out" "CARGO_PROFILE_TEST_DEBUG=0"
  same "$sh: a passing run names no failure" "$(grep -c 'FAILED\|failed batches' "$tmp/pass.out")" 0
  says "$sh: cargo's own stderr is passed on" "$tmp/pass.err" "PASS [   0.1s] pill-hub::any test_100"

  # A failing batch fails the run, and the next batch still runs.
  run "$sh" fail FAKE_FAIL=alpha -- --batch 2
  same "$sh: a failing batch fails the run" "$(cat "$tmp/fail.rc")" 1
  says "$sh: names the failed batch" "$tmp/fail.out" "failed batches: 2"
  same "$sh: the batch after a failure runs" "$(grep -c '^nextest' "$tmp/fail.log")" 3
  same "$sh: a failed batch's binaries are deleted too" "$(deps)" "pill_hub-fedcba9876543210 "
  # The batch after it passed, and prints more than an incident quotes.
  same "$sh: the end of the output is the failed test, by its binary and name, and why" "$(tail -n 4 "$tmp/fail.out")" \
    "batch 2 FAILED (exit 100):
  pill-hub::alpha group::a_failing_test_with_a_name_as_long_as_the_hubs_own_often_are_1
    assertion <failure> failed
boat-hub-tests: failed batches: 2"

  # Why each failed, from a JUnit as nextest writes it: a panic and its
  # assertion, how long a hung test ran and the last it said, an abort, an
  # exit, an error returned; the first try's of a retried one, no backtrace.
  run "$sh" why FAKE_FAIL=alpha FAKE_JUNIT="$tmp/real.xml" -- --batch 2
  same "$sh: the end of the output says why each test failed" "$(sed -n '/^batch 2 FAILED (exit 100):$/,$p' "$tmp/why.out")" \
    "batch 2 FAILED (exit 100):
  pill-hub::real t::eq
    panicked at src/lib.rs:3:89: assertion \`left == right\` failed: the lists & \"things\" differ
      left: [1, 2]
     right: [1, 3]
  pill-hub::real t::hang
    test timeout after 600.015 s
    stderr: two
    stderr: three
    stderr: waiting for the <node>
  pill-hub::real t::hang_after_panic
    test timeout after 2.009 s
    stderr: thread '<unnamed>' (10868) panicked at src/lib.rs:11:67:
    stderr: in a thread
  pill-hub::real t::abort
    test abort after 0.480 s: process aborted with signal 6 (SIGABRT)
    stderr: bye
  pill-hub::real t::exit
    test failure with exit code 3 after 0.007 s
    stdout: only on stdout
  pill-hub::real t::result
    Error: \"returned error\"
  pill-hub::real t::retried
    test timeout after 0.012 s
    stderr: of the first try
  pill-hub::real t::backtrace
    panicked at src/lib.rs:16:28: always
boat-hub-tests: failed batches: 2"

  # What nextest's pick of a panic hides comes first, the pick after it; a
  # timeout is said as one, with the last of the output before the panic.
  run "$sh" hidden FAKE_FAIL=alpha FAKE_JUNIT="$tmp/hidden.xml" -- --batch 2
  same "$sh: another thread's or an earlier panic hides no failure" "$(sed -n '/^batch 2 FAILED (exit 100):$/,$p' "$tmp/hidden.out")" \
    "batch 2 FAILED (exit 100):
  pill-hub::hidden t::own
    panicked at src/lib.rs:20:9: assertion \`left == right\` failed
      left: 1
     right: 2
    also: thread 'tokio-runtime-worker' (12) panicked at src/worker.rs:5:5: channel closed
  pill-hub::hidden t::returned
    Error: \"no such vault\"
    also: thread '<unnamed>' (22) panicked at src/worker.rs:6:6: gone
  pill-hub::hidden t::should_msg
    panicked at src/lib.rs:9:65: xyz
    should have panicked with: \"abc\"
  pill-hub::hidden t::should
    note: test did not panic as expected at src/lib.rs:8:32
    also: thread '<unnamed>' (32) panicked at src/worker.rs:7:7: worker died
  pill-hub::hidden t::hung
    test timeout after 600.1 s
    stderr: node 2 up
    stderr: node 3 up
    stderr: waiting for node 4
    stdout: polling again
    earlier: panicked at src/caught.rs:2:2: caught before it hung
  pill-hub::hidden t::other
    thread '<unnamed>' (52) panicked at src/worker.rs:8:8: took the process down
boat-hub-tests: failed batches: 2"

  # An abort in a Drop says the panic it unwound from first, then the Drop's;
  # a returned error comes before a panic caught; no log line is quoted as part
  # of a panic, nor a caught panic's message twice.
  run "$sh" abort FAKE_FAIL=alpha FAKE_JUNIT="$tmp/abort.xml" -- --batch 2
  same "$sh: an abort in a Drop, a caught panic or a log hides no failure" "$(sed -n '/^batch 2 FAILED (exit 100):$/,$p' "$tmp/abort.out")" \
    "batch 2 FAILED (exit 100):
  pill-hub::abort t::drop
    test abort after 0.1 s with signal 6 (SIGABRT): panicked at src/lib.rs:20:9: assertion \`left == right\` failed: the lists
      left: 1
     right: 2
    also: panicked at src/node.rs:9:9: node dropped too soon
  pill-hub::abort t::nested
    test abort after 0.1 s with signal 6 (SIGABRT): panicked at src/lib.rs:21:9: the first
    also: panicked at src/node.rs:9:9: node dropped too soon
  pill-hub::abort t::full
    test abort after 0.1 s with signal 6 (SIGABRT): panicked at src/lib.rs:25:9: the second
    also: panicked at src/node.rs:9:9: node dropped too soon
  pill-hub::abort t::worker
    test abort after 0.1 s with signal 6 (SIGABRT): thread '<unnamed>' (14) panicked at src/worker.rs:5:5: worker failed
    also: thread '<unnamed>' (14) panicked at src/node.rs:9:9: node dropped too soon
  pill-hub::abort t::both
    test abort after 0.1 s with signal 6 (SIGABRT): panicked at src/lib.rs:26:9: its own
    also: thread '<unnamed>' (21) panicked at src/worker.rs:6:6: worker failed
  pill-hub::abort t::in_c
    test abort after 0.1 s with signal 6 (SIGABRT): panicked at src/ffi.rs:7:7: in C
    also: panicked at /rustc/4fe83d83/library/core/src/panicking.rs:225:5: panic in a function that cannot unwind
  pill-hub::abort t::caught_abort
    test abort after 0.1 s with signal 6 (SIGABRT): panicked at src/caught.rs:3:3: caught before
  pill-hub::abort t::overflow
    test abort after 0.1 s with signal 6 (SIGABRT): thread 't::overflow' (23) has overflowed its stack
    fatal runtime error: stack overflow, aborting
    also: panicked at src/caught.rs:3:3: caught before
  pill-hub::abort t::full_own
    panicked at src/lib.rs:27:9: its own
    also: thread '<unnamed>' (25) panicked at src/worker.rs:5:5: channel closed
  pill-hub::abort t::returned_after
    Error: \"no such vault\"
    also: panicked at src/caught.rs:4:4: caught before
  pill-hub::abort t::error_before
    panicked at src/lib.rs:22:9: pill-hub: said no
  pill-hub::abort t::logged
    panicked at src/lib.rs:23:9: assertion \`left == right\` failed
      left: 1
     right: Node {
        up: true,
    }
  pill-hub::abort t::hung_after
    test timeout after 600.1 s
    stderr: caught before it hung
    stderr: node 1 up
    stderr: node 2 up
    earlier: panicked at src/caught.rs:5:5
boat-hub-tests: failed batches: 2"

  run "$sh" logs FAKE_FAIL=alpha FAKE_JUNIT="$tmp/logs.xml" -- --batch 2
  same "$sh: a log in what a panic said is said, and no error of a log hides the panic" "$(sed -n '/^batch 2 FAILED (exit 100):$/,$p' "$tmp/logs.out")" \
    "batch 2 FAILED (exit 100):
  pill-hub::logs t::in_message
    panicked at tests/common/mod.rs:496:17: the hub exited before its socket was up (exit status: 1):
    pill-hub: the store is newer than this hub: schema 412, it knows 409
    pill-hub: stopped
  pill-hub::logs t::in_assert_eq
    panicked at src/lib.rs:30:9: assertion \`left == right\` failed: the gate
    2027-01-02T14:58:58.473Z  INFO hub: up
    pill-hub: stopped
      left: 1
     right: 2
  pill-hub::logs t::dumped
    panicked at src/lib.rs:31:9: assertion \`left == right\` failed: the place is listed
      left: 0
     right: 1
  pill-hub::logs t::error_in_message
    panicked at tests/common/mod.rs:1107:21: the node ended (exit status: 1) before a hub welcomed it:
    2027-01-02T14:58:58.473Z  INFO node: up
    Error: the hub turned this node away: revoked
  pill-hub::logs t::no_end
    panicked at tests/common/mod.rs:1107:21: the node ended (exit status: 1) before a hub welcomed it:
    also: Error: the hub turned this node away: revoked
  pill-hub::logs t::no_end_quoted
    panicked at src/caught.rs:7:7: caught again
    Error: \"no such vault\"
  pill-hub::logs t::nested_panic
    panicked at tests/common/mod.rs:1107:21: the node ended (exit status: 1) before a hub welcomed it:
    also: Error: the hub turned this node away: revoked
  pill-hub::logs t::right_cause
    panicked at src/lib.rs:32:9: assertion \`left == right\` failed: the vault opens
      left: Ok(1)
     right: Err(no such vault
    Caused by:
        the key was revoked)
  pill-hub::logs t::returned
    Error: \"no such vault\"
    also: panicked at src/caught.rs:8:8: the node ended:
boat-hub-tests: failed batches: 2"

  # Many failures with long first lines, in one batch and in two: each one
  # named has its own first line, and only then has any a second.
  for many in "24 120 alpha" "24 200 alpha" "24 900 alpha" "11 120 alpha gamma" "11 200 alpha gamma"; do
    # shellcheck disable=SC2086
    set -- $many
    wide "$1" "$2" > "$tmp/wide.xml"
    run "$sh" wide FAKE_FAIL="${*:3}" FAKE_JUNIT="$tmp/wide.xml" -- --batch 2
    quoted wide
    want=$(($1 * ($# - 2)))
    same "$sh: $1 long whys in $(($# - 2)) batches: every test is named" "$(grep -c '^  pill-hub::w ' "$tmp/wide.quoted")" "$want"
    same "$sh: $1 long whys of $2 in $(($# - 2)) batches: each with its first line" \
      "$(grep -A 1 '^  pill-hub::w ' "$tmp/wide.quoted" | grep -c '^    Error: first line of [0-9]* 0')" "$want"
  done

  # A cut line ends at a whole character.
  run "$sh" utf8 FAKE_FAIL=alpha FAKE_JUNIT="$tmp/utf8.xml" -- --batch 2
  same "$sh: every long line of wide characters is quoted" "$(LC_ALL=C grep -c '^    Error: ' "$tmp/utf8.out")" 12
  if iconv -f UTF-8 -t UTF-8 "$tmp/utf8.out" > /dev/null 2>&1; then ok "$sh: no character is cut in two"; else bad "$sh: a character is cut in two"; fi

  # Every batch red, each with more and longer whys than fit: an incident
  # still quotes each batch, and why its first test failed.
  run "$sh" long FAKE_FAIL="pill_hub alpha beta gamma" FAKE_JUNIT="$tmp/long.xml" -- --batch 1
  quoted long
  same "$sh: long whys: every batch is quoted" "$(grep -c '^batch [1-4] FAILED (exit 100):$' "$tmp/long.quoted")" 4
  same "$sh: long whys: and why its first test failed" \
    "$(grep -c "^    thread 'tokio-runtime-worker' (7) panicked at crates/hub/tests/long.rs:1:9: line 1 of why 1 0" "$tmp/long.quoted")" 4
  same "$sh: long whys: and how many more" "$(grep -c '^  \.\.\. and [0-9]* more$' "$tmp/long.quoted")" 4
  long_end=$(sed -n '/^batch 1 FAILED (exit 100):$/,$p' "$tmp/long.out")
  if [ "$(printf '%s\n' "$long_end" | wc -l)" -le 56 ] && [ "${#long_end}" -le 5200 ]; then
    ok "$sh: long whys: the summary keeps to its share (${#long_end} characters)"
  else
    bad "$sh: long whys: the summary is ${#long_end} characters, $(printf '%s\n' "$long_end" | wc -l) lines"
  fi
  # One test alone gets the first 12 lines of its why.
  awk '/<testcase/ && n++ { exit } { print }' "$tmp/long.xml" > "$tmp/one.xml"
  run "$sh" one FAKE_FAIL=alpha FAKE_JUNIT="$tmp/one.xml" -- --batch 2
  same "$sh: a long why is cut at 12 lines" "$(grep -c '^    .*line [0-9]* of why 1 ' "$tmp/one.out")" 12

  # More failures than fit, in two batches, and the last batch green: each is
  # in what an incident quotes, with how many were left out.
  run "$sh" many FAKE_FAIL="pill_hub beta" FAKE_FAILURES=70 -- --batch 2
  quoted many
  same "$sh: many failures fail the run" "$(cat "$tmp/many.rc")" 1
  for want in "batch 1 FAILED (exit 100):" "  pill-hub::pill_hub group::a_failing_test_with_a_name_as_long_as_the_hubs_own_often_are_1" \
    "batch 2 FAILED (exit 100):" "  pill-hub::beta group::a_failing_test_with_a_name_as_long_as_the_hubs_own_often_are_1" \
    "    assertion <failure> failed" "failed batches: 1 2"; do
    says "$sh: many failures: '$want' is quoted" "$tmp/many.quoted" "$want"
  done
  same "$sh: each batch says how many more" "$(grep -c '^  \.\.\. and [0-9]* more$' "$tmp/many.quoted")" 2
  # Red with no failing test in its JUnit: what nextest said last.
  run "$sh" unnamed FAKE_FAIL=alpha FAKE_FAILURES=0 -- --batch 2
  says "$sh: with no failing test named, nextest's last lines are" "$tmp/unnamed.out" "  error: test run failed in alpha"

  # One that does not build: not run, what it built deleted, the rest run.
  run "$sh" nobuild FAKE_BUILD_FAIL=beta -- --batch 2
  same "$sh: an unbuildable batch fails the run" "$(cat "$tmp/nobuild.rc")" 1
  says "$sh: says it failed to build" "$tmp/nobuild.out" "batch 2/3 FAILED to build (exit 101)"
  same "$sh: the end of the output is the build error and where, no warnings" "$(tail -n 5 "$tmp/nobuild.out")" \
    "batch 2 FAILED to build (exit 101):
  error[E0425]: cannot find value \`x\` in this scope
     --> crates/hub/tests/beta.rs:3:5
  error: could not compile \`pill-hub\` (test \"beta\") due to 1 previous error
boat-hub-tests: failed batches: 2"
  same "$sh: the unbuildable batch is not run, the rest are" "$(grep -c '^nextest' "$tmp/nobuild.log")" 2
  same "$sh: what it did build is deleted" "$(deps)" "pill_hub-fedcba9876543210 "

  # --keep keeps them.
  run "$sh" keep -- --keep --tests
  same "$sh: --keep exits 0" "$(cat "$tmp/keep.rc")" 0
  same "$sh: --keep keeps the test binaries" "$(deps)" "alpha-0123456789abcdef beta-0123456789abcdef gamma-0123456789abcdef pill_hub-fedcba9876543210 "

  # A caller's CARGO_PROFILE_TEST_DEBUG is kept.
  run "$sh" debug CARGO_PROFILE_TEST_DEBUG=line-tables-only -- --lib
  says "$sh: a caller's test debug setting is kept" "$tmp/debug.out" "CARGO_PROFILE_TEST_DEBUG=line-tables-only"

  # The unit tests need an xlarge sandbox (said below 24 GiB), the integration
  # tests alone a large one (said below 12). Only said: it still runs.
  printf 'MemTotal:        8125440 kB\n' > "$tmp/mem8"
  printf 'MemTotal:       16369664 kB\n' > "$tmp/mem16"
  printf 'MemTotal:       25165823 kB\n' > "$tmp/memunder24"
  printf 'MemTotal:       25165824 kB\n' > "$tmp/mem24"
  printf 'MemTotal:       32862208 kB\n' > "$tmp/mem32"
  echo 17179869184 > "$tmp/cg16"
  echo 8589934592 > "$tmp/cg8"
  echo max > "$tmp/cgmax"
  xlarge='run them on an xlarge sandbox (sandbox: { size: "xlarge" })'
  large='run them on a large sandbox (sandbox: { size: "large" })'
  # <name> <xlarge|large|none> <meminfo> <cgroup file> [args...]
  sized() {
    local what="$1" want="$2" meminfo="$3" cg="$4" got=none; shift 4
    run "$sh" sized PILL_BOAT_MEMINFO="$tmp/$meminfo" PILL_BOAT_CGROUP_MEM_MAX="$tmp/$cg" -- "$@"
    if grep -qF -- "$xlarge" "$tmp/sized.out"; then got=xlarge; fi
    if grep -qF -- "$large" "$tmp/sized.out"; then [ "$got" = none ] && got=large || got=both; fi
    if [ "$got" = none ] && grep -q 'GiB of memory' "$tmp/sized.out"; then got=other; fi
    same "$sh: $what: says $want" "$got" "$want"
    same "$sh: $what: still runs" "$(cat "$tmp/sized.rc")" 0
  }
  sized "16 GiB --lib" xlarge mem16 none --lib
  sized "16 GiB, both" xlarge mem16 none
  sized "16 GiB --tests" none mem16 none --tests
  sized "16 GiB, a shard with no unit tests" none mem16 none --shard 2/2
  sized "8 GiB --lib" xlarge mem8 none --lib
  sized "8 GiB --tests" large mem8 none --tests
  sized "a KiB under 24 GiB --lib" xlarge memunder24 none --lib
  sized "24 GiB --lib" none mem24 none --lib
  sized "32 GiB --lib" none mem32 none --lib
  sized "32 GiB, both" none mem32 none
  sized "a 16 GiB cgroup on 32 GiB --lib" xlarge mem32 cg16 --lib
  sized "a 16 GiB cgroup on 32 GiB --tests" none mem32 cg16 --tests
  sized "an 8 GiB cgroup on 32 GiB --tests" large mem32 cg8 --tests
  sized "no cgroup limit on 32 GiB --lib" none mem32 cgmax --lib
  sized "a cgroup above 8 GiB --tests" large mem8 cg16 --tests
  sized "no memory to read, --lib" none none cg8 --lib

  # No cargo can eat the plan: one that reads all its stdin still leaves
  # every batch to run.
  run "$sh" drain FAKE_DRAIN=1 -- --batch 1
  same "$sh: a cargo reading stdin exits 0" "$(cat "$tmp/drain.rc")" 0
  same "$sh: and every batch still ran" "$(grep -c '^nextest' "$tmp/drain.log")" 4
  says "$sh: the last of them too" "$tmp/drain.out" "batch 4: passed"

  # Its sampler holds none of the caller's output open and leaves no sleep
  # behind: read through a pipe, the output ends when the script does, not
  # an interval (37 s here) later.
  for how in pipe file; do
    rm -rf "$tmp/target"
    t0=$SECONDS
    if [ "$how" = pipe ]; then
      env -i PATH="$tmp/bin:/usr/bin:/bin" HOME="$tmp" CARGO_TARGET_DIR="$tmp/target" FAKE_LOG="$tmp/exit.log" \
        PILL_BOAT_MEMINFO=/nonexistent PILL_HUB_TEST_DF_EVERY="$nap" "$sh" "$pill/scripts/boat-hub-tests.sh" --tests 2>&1 | cat > "$tmp/exit.out"
    else
      env -i PATH="$tmp/bin:/usr/bin:/bin" HOME="$tmp" CARGO_TARGET_DIR="$tmp/target" FAKE_LOG="$tmp/exit.log" \
        PILL_BOAT_MEMINFO=/nonexistent PILL_HUB_TEST_DF_EVERY="$nap" "$sh" "$pill/scripts/boat-hub-tests.sh" --tests > "$tmp/exit.out" 2>&1
    fi
    took=$((SECONDS - t0))
    if [ "$took" -lt 10 ]; then ok "$sh: output read through a $how ends with the script (${took} s)"; else bad "$sh: output read through a $how ended ${took} s in"; fi
    says "$sh: the $how run finished" "$tmp/exit.out" "batch 1: passed"
    same "$sh: no sampler sleep left behind ($how)" "$(ps -eo args= | grep -cxF "sleep $nap")" 0
  done

  # Called from anywhere, it runs from pill/.
  (cd / && run "$sh" cwd -- --list)
  same "$sh: runs from anywhere" "$(cat "$tmp/cwd.rc")" 0
done

echo "boat-hub-tests tests: $passed passed, $failed failed"
[ "$failed" = 0 ]
