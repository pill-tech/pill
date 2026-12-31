#!/usr/bin/env bash
# Tests of client/sync's `npm run stand-in` and `npm run stand-in:demo`
# (pill/client/sync/package.json), offline: each is one `cargo build` that
# shows its progress and names every program the tests and the demo run. As
# four builds in a row, each picked its own features for the crates they share
# and compiled those again, and with --quiet a cold sandbox said nothing for
# the two hours it had.
#
# One build has a price: with an example in it, cargo turns on the features of
# the named crates' dev-dependencies for all of it: pill-release's
# test-fixtures, pill-git-confine's testing, tokio's test-util, and what
# pill-workspace-hack lists (.config/hakari.toml). The pill-hub it leaves in
# target/release is for tests, demos and client/sync's `measure` and `scale`;
# one that ships is built without them.
#
#   bash pill/scripts/tests/stand-in-script.sh
set -uo pipefail
pill="$(cd "$(dirname "$0")/../.." && pwd)" || exit 1
package="$pill/client/sync/package.json"
failed=0 passed=0
ok() { passed=$((passed + 1)); echo "ok   $1"; }
bad() { failed=$((failed + 1)); echo "FAIL $1" >&2; }

script() { # <name>: the script's command, empty when there is none
  node -e 'process.stdout.write(JSON.parse(require("fs").readFileSync(process.argv[1], "utf8")).scripts[process.argv[2]] ?? "")' "$package" "$1"
}
# One cargo build, seen at work: nothing chained, piped or substituted, no quiet flag.
one_build() { # <name> <command>
  case "$2" in
    "cargo build "*) ok "$1 is a cargo build" ;;
    *) bad "$1 is not a cargo build: ${2:-no such script}"; return ;;
  esac
  case "$2" in
    *[\;\&\|\`\<\>]* | *'$('* | *$'\n'*) bad "$1 is more than one command: $2" ;;
    *) ok "$1 is one command" ;;
  esac
  case " $2 " in
    *" --quiet "* | *" -q "*) bad "$1 hides the build's progress: $2" ;;
    *) ok "$1 shows the build's progress" ;;
  esac
}
# Exactly these arguments, in any order; a flag and its value count as one.
builds() { # <name> <command> <argument>...
  local name="$1" command="$2" want got
  shift 2
  want="$(printf '%s\n' "$@" | LC_ALL=C sort)"
  got="$(printf '%s\n' "${command#cargo build }" | awk '{
    for (i = 1; i <= NF; i++)
      if ($i ~ /^(-p|--bin|--example|--manifest-path)$/) { print $i " " $(i + 1); i++ } else print $i
  }' | LC_ALL=C sort)"
  if [ "$got" = "$want" ]; then ok "$name builds what it should"
  else bad "$name does not build what it should"; printf 'wanted:\n%s\nthere:\n%s\n' "$want" "$got" >&2; fi
}

all="$(script stand-in)" || bad "$package is not read"
one_build stand-in "$all"
builds stand-in "$all" --release "--manifest-path ../../Cargo.toml" \
  "-p pill-sync" "--example stand_in" "--example stand_in_node" \
  "-p pill-hub" "--bin pill-hub" \
  "-p pill-plugin" "--bin pill-sendblue" \
  "-p pill-link-server" "--bin pill-link"

demo="$(script stand-in:demo)" || bad "$package is not read"
one_build stand-in:demo "$demo"
builds stand-in:demo "$demo" --release "--manifest-path ../../Cargo.toml" \
  "-p pill-hub" "--bin pill-hub" \
  "-p pill-sync" "--example stand_in_node"

echo "stand-in-script.sh: $passed passed, $failed failed"
[ "$failed" = 0 ]
