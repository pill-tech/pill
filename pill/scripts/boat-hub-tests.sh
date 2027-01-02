#!/bin/sh
# Runs pill-hub's whole test suite (the unit tests of its library and of its
# pill-hub bin, and every integration test binary) in one command on one Linux build sandbox, with the
# disk it takes bounded: in a job_start sandbox of size xlarge (16 CPUs,
# 32 GB), `sandbox: { size: "xlarge" }`, or for --tests alone one of size
# large (8 CPUs, 16 GB), `sandbox: { size: "large" }`. Their disks: on Home
# Sandbox Heavy 1 and 2, 112 GiB (large) and 128 GiB (xlarge, some 126
# usable); on boat.dev, 147 GB (large).
#
#   bash pill/scripts/boat-rust-tools.sh && sh pill/scripts/boat-hub-tests.sh
#
# The library's unit tests are one rustc that outgrows a large sandbox: it
# was killed (SIGKILL) there at 15.1 GiB, at one job and with no debug info
# (Dec 2026), so no CARGO_BUILD_JOBS makes them fit. A default sandbox (4
# CPUs, 8 GB) is too small for any of it: the integration tests timed out
# under the load (some 130 false failures, hours to run). Said at the start:
# below 24 GiB when the unit tests are to run, below 12 GiB when they are not
# (the memory is MemTotal, or the cgroup's limit when lower).
#
# Every group in crates/hub/tests/ (a folder with a main.rs) and every file
# beside them is a test binary of its own, each linking the whole hub: when
# every test file was one, built at once (`cargo nextest run -p pill-hub`) they
# filled the 79 GB disk as they linked (os error 28). Here they are built and
# run a batch at a time, and each batch's test binaries are deleted once it has run
# (pass or fail), so the disk holds the compiled dependencies and one batch.
# What every batch shares (pill-hub's library, the pill-hub bin, the
# dependencies' rlibs) is built once and kept.
#
#   --lib            the unit tests only: the library's and the pill-hub
#                    bin's (src/main.rs, src/board_cli.rs), as one batch;
#                    needs an xlarge sandbox, as the default (both) does
#   --tests          the integration test binaries only; large is enough
#   --batch N        integration test binaries per batch (default 16, or
#                    PILL_HUB_TEST_BATCH)
#   --shard I/N      only the I-th of N shards (1-based): the binaries are
#                    dealt out in turn, and the unit tests go to shard 1
#   --keep           keep each batch's test binaries
#   --list           print the batches and exit, building nothing
#   -- ARGS          passed to every `cargo nextest run` (a filter: `-E ...`)
#
# Runs from pill/ wherever it is called from, sourcing boat-rust-env.sh
# (cargo's jobs held to the memory, no test debug info on Linux). Each batch
# runs `cargo nextest run --locked --profile boat -p pill-hub ...` to the end
# (a failing batch does not stop the next), its JUnit kept as
# target/nextest/boat/junit-<batch>.xml. Disk use (df of the target folder)
# is said before and after each batch, and at the end the peak seen of it
# and of memory in use (RAM and swap, from /proc/meminfo), sampled every
# PILL_HUB_TEST_DF_EVERY seconds (default 15). What failed comes last, on
# stderr, whichever batch it was in: each failed batch's failing tests and why
# (from its JUnit: the test's own panic, where, and what it said; a timeout or
# an abort with the end of the test's output), or its build errors, short
# enough for an incident that quotes the end of this output. Exits 0 only when
# every batch built and passed; 2 for a usage error (0 for --help).
set -eu

here=$(CDPATH= cd -- "$(dirname -- "$0")" && pwd)
pill=$(dirname -- "$here")
cd "$pill"

# The header above, as help: on stdout for --help (exit 0), on stderr for a
# wrong argument (exit 2). Read from $here: $0 may be relative to where the
# script was called from, and it now runs from pill/.
usage() {
  if [ "${1:-2}" = 0 ]; then
    sed -n '2,/^set -eu$/{/^#/s/^# \{0,1\}//p;}' "$here/${0##*/}"
  else
    sed -n '2,/^set -eu$/{/^#/s/^# \{0,1\}//p;}' "$here/${0##*/}" >&2
  fi
  exit "${1:-2}"
}
# I/N, with its slash: `--shard 2` is not taken for 2/2.
shard() {
  case "$1" in */*) shard_i=${1%/*} shard_n=${1#*/} ;; *) echo "boat-hub-tests: --shard takes I/N, not '$1'" >&2; exit 2 ;; esac
}

do_lib=1 do_tests=1 picked=0 batch=${PILL_HUB_TEST_BATCH:-16} shard_i=1 shard_n=1 keep=0 list=0
while [ $# -gt 0 ]; do
  case "$1" in
    --lib) [ "$picked" = 1 ] || do_tests=0; do_lib=1 picked=1 ;;
    --tests) [ "$picked" = 1 ] || do_lib=0; do_tests=1 picked=1 ;;
    --batch) [ $# -ge 2 ] || usage; batch=$2; shift ;;
    --batch=*) batch=${1#--batch=} ;;
    --shard) [ $# -ge 2 ] || usage; shard "$2"; shift ;;
    --shard=*) shard "${1#--shard=}" ;;
    --keep) keep=1 ;;
    --list) list=1 ;;
    --) shift; break ;;
    -h | --help) usage 0 ;;
    *) echo "boat-hub-tests: unknown argument: $1" >&2; usage ;;
  esac
  shift
done
for n in "$batch" "$shard_i" "$shard_n"; do
  case "$n" in '' | *[!0-9]* | 0*) echo "boat-hub-tests: not a positive number: '$n'" >&2; exit 2 ;; esac
done
if [ "$shard_i" -gt "$shard_n" ]; then echo "boat-hub-tests: shard $shard_i/$shard_n is past the last" >&2; exit 2; fi

# The integration test binaries, as cargo names them (crates/hub/Cargo.toml
# declares no [[test]] and keeps autotests on): a file by its name, a group
# (tests/<group>/main.rs) by its folder's; `common` is the module they share,
# never one. In a stable order, dealt out to this shard.
targets=$(
  for f in crates/hub/tests/*.rs crates/hub/tests/*/main.rs; do
    [ -f "$f" ] || continue
    case "$f" in
      crates/hub/tests/common/main.rs) ;;
      */main.rs) basename "$(dirname "$f")" ;;
      *) basename "$f" .rs ;;
    esac
  done |
    LC_ALL=C sort | awk -v i="$shard_i" -v n="$shard_n" '(NR - 1) % n == i - 1'
)
[ "$do_tests" = 1 ] || targets=
[ "$do_lib" = 1 ] && [ "$shard_i" = 1 ] || do_lib=0

# Batches: the unit tests (library and bin), then the binaries `batch` at a
# time, one line each.
plan=$(
  if [ "$do_lib" = 1 ]; then echo "--lib --bins"; fi
  if [ -n "$targets" ]; then
    printf '%s\n' "$targets" | awk -v b="$batch" '
      { line = line " --test " $0 }
      NR % b == 0 { print substr(line, 2); line = "" }
      END { if (line != "") print substr(line, 2) }'
  fi
)
batches=$(printf '%s' "$plan" | grep -c . || true)
binaries=$(printf '%s' "$targets" | grep -c . || true)
if [ "$list" = 1 ]; then
  printf '%s\n' "$plan" | awk 'NF { print NR ": " $0 }'
  echo "boat-hub-tests: $batches batches, $binaries test binaries, lib $( [ "$do_lib" = 1 ] && echo yes || echo no ), shard $shard_i/$shard_n"
  exit 0
fi
if [ "$batches" = 0 ]; then echo "boat-hub-tests: nothing to run in shard $shard_i/$shard_n" >&2; exit 0; fi

. "$here/boat-rust-env.sh"
# The memory, read as boat-rust-env.sh reads it: MemTotal, or the cgroup v2
# limit when lower; plain digits only, 0 when there is none to read.
mem_kib=$(awk '/^MemTotal:/ { print $2; exit }' "${PILL_BOAT_MEMINFO:-/proc/meminfo}" 2>/dev/null || true)
case "$mem_kib" in '' | *[!0-9]* | 0*) mem_kib=0 ;; esac
if [ "${#mem_kib}" -gt 18 ]; then mem_kib=0; fi
cgroup=$(cat "${PILL_BOAT_CGROUP_MEM_MAX:-/sys/fs/cgroup/memory.max}" 2>/dev/null || true)
case "$cgroup" in '' | *[!0-9]* | 0*) cgroup= ;; esac # `max` is no limit
if [ -n "$cgroup" ] && [ "${#cgroup}" -le 18 ] && [ $((cgroup / 1024)) -gt 0 ] && [ $((cgroup / 1024)) -lt "$mem_kib" ]; then
  mem_kib=$((cgroup / 1024))
fi
if [ "$mem_kib" -gt 0 ]; then
  if [ "$do_lib" = 1 ] && [ "$mem_kib" -lt 25165824 ]; then
    echo "boat-hub-tests: $((mem_kib / 1048576)) GiB of memory: too small for pill-hub's unit tests: the one rustc that compiles them needs some 18 GiB to itself and is killed out of memory on a large sandbox, even at CARGO_BUILD_JOBS=1; run them on an xlarge sandbox (sandbox: { size: \"xlarge\" }), or --tests alone on a large one" >&2
  elif [ "$do_lib" = 0 ] && [ "$mem_kib" -lt 12582912 ]; then
    echo "boat-hub-tests: $((mem_kib / 1048576)) GiB of memory: too small for pill-hub's integration tests: at 8 GB they timed out under the load; run them on a large sandbox (sandbox: { size: \"large\" })" >&2
  fi
fi
if ! cargo nextest --version >/dev/null 2>&1; then
  echo "boat-hub-tests: cargo-nextest is not installed (bash pill/scripts/boat-rust-tools.sh)" >&2
  exit 1
fi

target=${CARGO_TARGET_DIR:-$pill/target}
mkdir -p "$target"
work=$(mktemp -d)
sampler=
cleanup() {
  if [ -n "$sampler" ]; then
    kill "$sampler" 2>/dev/null || true
    wait "$sampler" 2>/dev/null || true
  fi
  rm -rf "$work"
}
trap cleanup EXIT
# The ) on a line of its own is for bash 5.2: see interrupts in pill/scripts/install.sh.
trap 'exit 130
)' INT
trap 'exit 143
)' TERM

# Used bytes (KiB) and percent of the target folder's disk.
disk() { df -Pk "$target" | awk 'NR == 2 { sub(/%/, "", $5); print $3, $5 }'; }
say_disk() { echo "boat-hub-tests: disk $1: $(df -Ph "$target" | awk 'NR == 2 { print $3 " used of " $2 " (" $5 ")" }')"; }
every=${PILL_HUB_TEST_DF_EVERY:-15}
# Memory in use, RAM and swap, in KiB (0 where /proc/meminfo cannot be read).
mem() {
  awk '/^MemTotal:/ { t = $2 } /^MemAvailable:/ { a = $2 } /^SwapTotal:/ { st = $2 } /^SwapFree:/ { sf = $2 }
    END { print (t - a) + (st - sf) + 0 }' /proc/meminfo 2>/dev/null || echo 0
}
disk > "$work/peak"
mem > "$work/mem"
# The sampler keeps nothing of the caller's open (stdin, stdout, stderr), so
# whoever reads this script's output sees it end when the script does, and
# stopped, it stops its own sleep too: none is left behind.
(
  trap 'kill "$nap" 2>/dev/null; exit 0
)' TERM
  nap=
  while :; do
    sleep "$every" &
    nap=$!
    wait "$nap" || exit 0
    now=$(disk) || continue
    peak=$(cat "$work/peak" 2>/dev/null) || exit 0
    case "$peak" in *' '*) ;; *) continue ;; esac
    if [ "${now%% *}" -gt "${peak%% *}" ]; then echo "$now" > "$work/peak.new" && mv -f "$work/peak.new" "$work/peak"; fi
    m=$(mem) && pm=$(cat "$work/mem" 2>/dev/null) || continue
    case "$m$pm" in '' | *[!0-9]*) continue ;; esac
    if [ "$m" -gt "$pm" ]; then echo "$m" > "$work/mem.new" && mv -f "$work/mem.new" "$work/mem"; fi
  done
) < /dev/null > /dev/null 2>&1 &
sampler=$!

# Runs a cargo with its stderr passed on as it comes and kept in $work/stderr,
# with no stdin (the plan is on fd 3), its stdout to file $1 (`-`: ours).
# Returns its exit status, which a plain pipe to tee would lose.
logged() {
  out=$1
  shift
  echo 1 > "$work/rc"
  if [ "$out" = - ]; then
    { { rc=0; "$@" < /dev/null 2>&1 >&4 4>&- || rc=$?; echo "$rc" > "$work/rc"; } | tee "$work/stderr" >&2; } 4>&1
  else
    { rc=0; "$@" < /dev/null 2>&1 > "$out" || rc=$?; echo "$rc" > "$work/rc"; } | tee "$work/stderr" >&2
  fi
  return "$(cat "$work/rc")"
}
# An awk function: the first `max` bytes of a line, less a UTF-8 character they
# would end inside. For an awk under LC_ALL=C, so that each counts in bytes
# (mawk always does).
cut='function cut(line, max) {
  if (length(line) <= max) return line
  if (substr(line, max + 1, 1) !~ /[\200-\277]/) return substr(line, 1, max)
  line = substr(line, 1, max)
  sub(/[\300-\377]?[\200-\277]*$/, "", line)
  return line
}'
# The failing tests a JUnit file names, one `binary test` line each, and under
# each why, on lines that start with a tab: its panic (where, and what it said,
# without the backtrace), or how it ended and, where that says too little, the
# last of its output. nextest quotes the last panic of any thread, whatever
# ended the test: so a timeout is said as one, with the last of the output
# first, and a failure or an abort by the panic of the test's own thread (or the
# error it returned, or the panic it was to have) before another thread's, and
# by the one that began it all before those of a Drop as it unwound. A record per
# tag: a test's output is escaped there, so holds no `<`. A retry's own output
# (in its rerunFailure) is left out: the first try's is the test's.
failing_tests() {
  LC_ALL=C awk "$cut"'
    function attr(name) {
      if (!match($0, "[ \n]" name "=\"[^\"]*\"")) return ""
      return substr($0, RSTART + length(name) + 3, RLENGTH - length(name) - 4)
    }
    # The text after the tag, and how a test that did not just fail ended.
    function body() { return substr($0, index($0, ">") + 1) }
    function ended() { return type (time != "" ? " after " time " s" : "") }
    function clean(line) { gsub(/[\t\r]/, " ", line); return cut(line, 1500) }
    function panics(line) { return line ~ /^thread &apos;.*&apos; (\([0-9]+\) )?panicked at / }
    # A line of a log: a time, a level or the name of a pill binary first.
    function logs(line) {
      return line ~ /^[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9][T ][0-9][0-9]:/ || line ~ /^( *(TRACE|DEBUG|INFO|WARN|ERROR)|pill(-[a-z]+)*:) /
    }
    # nextest lists the errors of a test that had several, an abort and a panic
    # say, each after `* ` and its further lines indented as far: leaves the
    # panic alone in part, and how the process died in `signal`.
    function unlist(   i, j, at) {
      signal = ""
      if (part[1] !~ /^[0-9]+ errors occurred executing test:/) return
      for (i = 2; i <= n; i++) if (part[i] ~ /^\* / && panics(substr(part[i], 3))) at = i
      if (!at) return
      for (i = 2; i <= n; i++) if (part[i] ~ /^\* process aborted with signal /) signal = substr(clean(part[i]), 18)
      for (i = at; i <= n && (i == at || part[i] !~ /^\* /); i++) part[++j] = substr(part[i], 3)
      n = j
    }
    # Where in part the message of the panic at i ends: at its backtrace or the
    # note in place of one, or 0 where Rust printed neither (without
    # RUST_BACKTRACE, only the first panic of a process has the note).
    function finish(i) {
      for (i++; i <= n && !panics(part[i]); i++) if (part[i] ~ /^(note: run with |stack backtrace:)/) return i
      return 0
    }
    # Sets why[1..whys] to what part[i] and the lines after it say, up to a
    # backtrace or the next panic. Where a panic has no such end, a log line or
    # what follows the right side of an assert_eq! is taken for one: with it,
    # they are of its message (many a test quotes a log there). `where` is the
    # first of them as it was, `message` the second of a panic.
    function say(i,   right, ends) {
      ends = panics(part[i]) && finish(i)
      for (whys = 0; i <= n && whys < 13; i++) {
        if (part[i] ~ /^(note: run with |stack backtrace:|thread caused non-unwinding panic)/) break
        if (whys && panics(part[i])) break
        if (!ends && right && part[i] ~ /^[^ \t\r})\]]/) break
        # (What a panic said may itself start as a log line does.)
        if (!ends && whys > panics(why[1]) && logs(part[i])) break
        if (part[i] ~ /[^ \t\r]/) why[++whys] = clean(part[i])
        if (part[i] ~ /^ right: /) right = 1
      }
      where = whys ? why[1] : ""
      panicked = panics(where)
      message = panicked && whys > 1 ? why[2] : ""
      # The thread is said only when it is not the one of the test itself.
      own = panicked && index(where, mine) == 1
      if (own) {
        why[1] = substr(where, length(mine) + 1)
        sub(/^\([0-9]+\) /, "", why[1])
      }
      place = why[1]
      sub(/:$/, "", place)
      # Where it panicked and the first line of what it said, on one line.
      if (panicked && whys > 1) {
        why[1] = why[1] " " why[2]
        for (i = 2; i < whys; i++) why[i] = why[i + 1]
        whys--
      }
      if (whys > 12) whys = 12
    }
    # Adds the last 3 lines of an output to the why, each after what it is.
    function last(what, text,   line, i, j, kept) {
      j = 0
      for (i = split(text, line, "\n"); i > 0 && j < 3; i--) {
        if (line[i] !~ /[^ \t\r]/ || line[i] ~ /^running [0-9]+ tests?$/) continue
        if (line[i] ~ /^note: run with |^test .* has been running for over [0-9]+ seconds$/) continue
        kept[++j] = what ": " clean(line[i])
      }
      for (; j > 0; j--) why[++whys] = kept[j]
    }
    # The last line of the test harness (on stdout) that starts as asked.
    function harness(start,   line, i) {
      if (!index(out, "\nnote: ")) return ""
      for (i = split(out, line, "\n"); i > 0; i--) if (line[i] ~ start) return clean(line[i])
      return ""
    }
    # Where in part the last panic of a thread (its line starts with `who`) is
    # that was not raised as another one unwound: Rust prints those with a full
    # backtrace (an address in each frame) whatever RUST_BACKTRACE is. With
    # RUST_BACKTRACE=full each has one: then it is the last, or the one before
    # where a Drop panicked. The panic Rust aborts with is none of the test:
    # `latest` is the last one but for it.
    function root(who,   i, k, at, found, now, seen) {
      for (i = 1; i <= n; i++) {
        if (panics(part[i])) {
          if (at) found = at
          at = now = 0
          if (index(part[i], who) == 1) at = now = seen[++k] = i
        } else if (now && part[i] ~ /^thread caused non-unwinding panic/) {
          k--
          at = now = 0
        } else if (part[i] ~ /^ +[0-9]+: +0x/) at = 0
      }
      latest = k ? seen[k] : 0
      if (at) found = at
      if (found) return found
      return k > 1 && dropped && index(where, who) == 1 ? seen[k - 1] : latest
    }
    # Where in part the last line from i on is that starts as asked and that the
    # test itself said: not in the message of a panic, nor in a log the tests
    # print as they fail (`--- the log of the node ---`, say, and all after it).
    # `unsure` if it may be of the message of a panic whose end is not known: one
    # with an end after it may be in a log that message quotes, so ends it not.
    function said(i, start,   at, open, end) {
      unsure = 0
      for (i = i ? i : 1; i <= n && part[i] !~ /^--- .* log ---/; i++) {
        if (panics(part[i])) {
          end = finish(i)
          if (end) i = end
          else open = 1
        } else if (part[i] ~ start) {
          at = i
          unsure = open
        }
      }
      return at
    }
    # nextest quoted a panic: puts what failed the test first, if that is not
    # it, then the panic a #[should_panic] test was to have.
    function cause(   other, line, i, j, at, theirs, also) {
      other = why[1]
      line = harness("^note: test did not panic as expected")
      if (line != "") {
        why[1] = line
        whys = 1
      } else {
        n = split(err, part, "\n")
        dropped = message == "panic in a destructor during cleanup"
        i = root(mine)
        match(where, /panicked at /)
        theirs = root(substr(where, 1, RSTART - 1))
        # An error returned, or what Rust itself died of (a stack overflow), is
        # said after any panic the test caught: first, if it is sure to be that.
        at = said(i, type ~ /^test abort/ ? "^fatal runtime error: " : "^Error: ")
        if (at && part[at - 1] ~ / has overflowed its stack/) at--
        if (at && !unsure) i = at
        if (!i) i = theirs
        # That a Drop panicked says less than what it panicked with.
        also = at && unsure ? at : i != theirs ? theirs : dropped ? latest : 0
        if (also) {
          say(also)
          other = why[1]
        }
        if (i) say(i)
        if (!i) other = ""
        for (j = 1; j <= whys; j++) if (why[j] == other) other = ""
      }
      line = harness("^ +expected substring: ")
      if (line != "") {
        sub(/^ +expected substring/, "should have panicked with", line)
        if (whys < 12) whys++
        for (i = whys; i > 2; i--) why[i] = why[i - 1]
        why[2] = line
      }
      if (other != "") {
        if (whys < 12) whys++
        why[whys] = "also: " other
      }
    }
    function flush(   i, seen, quote, before) {
      if (!red) return
      red = 0
      if (type == "") type = "failed"
      mine = "thread &apos;" name "&apos; "
      n = split(fail, part, "\n")
      unlist()
      say(1)
      if (type ~ /^test timeout/) {
        # A panic before it hung did not end it: said last, unless seen, and
        # only where it was if what it said is.
        before = whys ? why[1] : ""
        why[1] = ended()
        whys = 1
        last("stderr", err)
        last("stdout", out)
        for (i = 2; i <= whys; i++) {
          if (why[i] == "stderr: " where) seen = 1
          if (message != "" && why[i] == "stderr: " message) before = place
        }
        if (before != "" && !seen) why[++whys] = "earlier: " before
      } else if (panicked && type ~ /^(test failure|test abort|failed)/) {
        cause()
        if (type ~ /^test abort/) why[1] = ended() signal ": " why[1]
      } else {
        # Its output is wanted when nothing panicked and it did not say why.
        quote = !panicked && (!whys || type !~ /^test failure/)
        if (!whys) why[++whys] = ended()
        else if (type !~ /^(test failure|failed)/) why[1] = ended() ": " why[1]
        before = whys
        if (quote) last("stderr", err)
        if (quote && whys == before) last("stdout", out)
      }
      print test
      for (i = 1; i <= whys; i++) print "\t" why[i]
    }
    BEGIN { RS = "<" }
    /^testcase[ \n]/ {
      flush()
      name = attr("name"); time = attr("time")
      test = attr("classname") " " name
      next
    }
    /^rerunFailure[ \n>]/ { rerun = 1; next }
    /^\/rerunFailure>/ { rerun = 0; next }
    /^(failure|error)[ \n>\/]/ && test != "" && !red {
      red = 1; rerun = 0; out = err = ""
      type = attr("type"); fail = body()
      next
    }
    /^system-out>/ && red && !rerun { out = body(); next }
    /^system-err>/ && red && !rerun { err = body(); next }
    END { flush() }
  ' "$1" | sed 's/&lt;/</g; s/&gt;/>/g; s/&quot;/"/g; s/&apos;/'"'"'/g; s/&amp;/\&/g'
}
# The errors in a cargo's kept stderr: each `error` line and where it points,
# and what the system said (a full disk, a killed rustc).
build_errors() {
  awk '
    /^error/ { print; at = 1; next }
    at && /^ *--> / { print; at = 0; next }
    /os error [0-9]|signal: [0-9]|No space left/ { print }
  ' "$work/stderr" | tr '\t' ' '
}
# Keeps what failed in batch $n for the end: $1 says how, the lines are on
# stdin (one that starts with a tab is about the one before it); with none,
# the end of the cargo's stderr stands in.
keep_failures() {
  cat > "$work/what-$n"
  [ -s "$work/what-$n" ] || tail -n 15 "$work/stderr" | tr '\t' ' ' > "$work/what-$n"
  echo "batch $n $1:" > "$work/how-$n"
}

say_disk "before"
echo "boat-hub-tests: $batches batches, $binaries test binaries, lib $( [ "$do_lib" = 1 ] && echo yes || echo no ), shard $shard_i/$shard_n, CARGO_BUILD_JOBS=${CARGO_BUILD_JOBS:-unset}, CARGO_PROFILE_TEST_DEBUG=${CARGO_PROFILE_TEST_DEBUG:-unset}"
start=$(date +%s)
n=0 failed=
printf '%s\n' "$plan" > "$work/plan"
while IFS= read -r line <&3; do
  [ -n "$line" ] || continue
  n=$((n + 1))
  echo "boat-hub-tests: batch $n/$batches (started $(date -u +%H:%M:%S) UTC): $line"
  b0=$(date +%s)
  # An earlier run's reports are not this batch's.
  rm -f "$target/nextest/boat/junit.xml" "$target/nextest/boat/junit-$n.xml"
  # The batch's test binaries, as cargo says it built them: only these are
  # deleted after (never the pill-hub bin, or the libraries every batch links).
  # shellcheck disable=SC2086 # $line is cargo's arguments, one word each
  if logged "$work/build.json" cargo test --no-run --locked -p pill-hub $line --message-format=json-render-diagnostics; then
    grep '"profile":{[^}]*"test":true' "$work/build.json" | grep -o '"executable":"[^"]*"' |
      sed 's/^"executable":"//; s/"$//' > "$work/exes" || true
    # shellcheck disable=SC2086
    if logged - cargo nextest run --locked --profile boat --no-tests=pass -p pill-hub $line "$@"; then
      result=passed
    else
      result="FAILED (exit $?)"
      failed="$failed $n"
    fi
    [ ! -f "$target/nextest/boat/junit.xml" ] || mv "$target/nextest/boat/junit.xml" "$target/nextest/boat/junit-$n.xml"
    if [ "$result" != passed ]; then
      if [ -f "$target/nextest/boat/junit-$n.xml" ]; then failing_tests "$target/nextest/boat/junit-$n.xml"; fi | keep_failures "$result"
    fi
  else
    result="FAILED to build (exit $?)"
    failed="$failed $n"
    build_errors | keep_failures "$result"
    # What it did build before it failed goes too.
    grep '"profile":{[^}]*"test":true' "$work/build.json" | grep -o '"executable":"[^"]*"' |
      sed 's/^"executable":"//; s/"$//' > "$work/exes" || true
  fi
  if [ "$keep" = 0 ]; then
    pruned=0
    while IFS= read -r exe; do
      [ -n "$exe" ] && [ -f "$exe" ] || continue
      rm -f "$exe" "${exe}.d" && pruned=$((pruned + 1))
    done < "$work/exes"
    echo "boat-hub-tests: batch $n/$batches $result in $(($(date +%s) - b0)) s; $pruned test binaries deleted"
  else
    echo "boat-hub-tests: batch $n/$batches $result in $(($(date +%s) - b0)) s"
  fi
  echo "batch $n: $result" >> "$work/results"
  say_disk "after batch $n"
done 3< "$work/plan"
# Every planned batch ran, or the run did not pass, whatever each said.
if [ "$n" != "$batches" ]; then
  echo "batch $n of $batches: the plan ended early" >> "$work/results"
  failed="$failed (ran $n of $batches)"
fi

now=$(disk) && peak=$(cat "$work/peak") && if [ "${now%% *}" -gt "${peak%% *}" ]; then peak=$now; fi
pm=$(cat "$work/mem")
echo "boat-hub-tests: done in $(($(date +%s) - start)) s; peak disk ${peak#* }% ($((${peak%% *} / 1048576)) GiB used); peak memory $((pm / 1024)) MiB (RAM and swap) of $(awk '/^MemTotal:/ { print int($2 / 1024) }' /proc/meminfo 2>/dev/null || echo '?') MiB RAM"
cat "$work/results"
if [ -n "$failed" ]; then
  # green-main-watch quotes the last 60 lines and 6000 characters of this
  # output: the failed batches share 50 lines and 5000 characters (here, bytes)
  # of it. Past 16 of them some do not fit; the line after names every one. Of a
  # batch's share, the tests' names take half at most when there is a why to
  # say; the rest goes to the first line of each one's why, the long ones cut
  # alike to what the short ones leave, then to each one's second, and so on: a
  # long why never costs another test its own (past 12 failed batches there is
  # room for a name alone).
  count=$(find "$work" -name 'how-*' | grep -c . || true)
  [ "$count" -gt 0 ] || count=1
  i=0
  while [ "$i" -lt "$n" ]; do
    i=$((i + 1))
    [ -f "$work/how-$i" ] || continue
    cat "$work/how-$i"
    LC_ALL=C awk -v lines=$((50 / count - 2)) -v chars=$((5000 / count - 80)) "$cut"'
      /^\t/ && names { if (deep[names] < 12) why[names, ++deep[names]] = substr($0, 2); whys = 1; next }
      { name[++names] = $0 }
      END {
        for (k = 1; k <= names; k++) {
          line = "  " cut(name[k], 240)
          if (k > 1 && (k > (whys ? lines / 2 : lines) || used + length(line) >= (whys ? chars / 2 : chars))) break
          name[k] = line; used += length(line) + 1; shown = k
        }
        left = lines - shown
        # How long a first line may be, for each to have one: those within an
        # even share of the room take what they need, the rest split what is
        # left, until none is within it.
        room = chars - used
        for (k = 1; k <= shown; k++) if (deep[k]) long++
        for (more = long; more;) {
          share = int(room / long); more = 0
          for (k = 1; k <= shown; k++) {
            need = length(why[k, 1]) + 5
            if (!deep[k] || fits[k] || need > share) continue
            fits[k] = 1; room -= need; long--; more = long
          }
        }
        for (d = 1; d <= 12; d++) for (k = 1; k <= shown && left > 0; k++) {
          if (d > deep[k] || said[k] < d - 1) continue
          line = "    " cut(why[k, d], 240)
          room = chars - used - 1
          if (d == 1 && !fits[k] && room >= share) room = share - 1
          if (length(line) > room) { if (room < 60) continue; line = cut(line, room) }
          why[k, d] = line; used += length(line) + 1; said[k] = d; left--
        }
        for (k = 1; k <= shown; k++) {
          print name[k]
          for (d = 1; d <= said[k]; d++) print why[k, d]
        }
        if (names > shown) print "  ... and " (names - shown) " more"
      }
    ' "$work/what-$i"
  done | head -n 55 >&2
  echo "boat-hub-tests: failed batches:$failed" >&2
  exit 1
fi
