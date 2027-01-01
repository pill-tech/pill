#!/usr/bin/env bash
# The hub's tests that need the real pill-node: built here, and given to them
# in PILL_NODE_BIN. For ci.yml's rust-workspace and green-main-watch.mjs.
#
#   bash pill/scripts/ci/real-node-tests.sh           build the node, run them
#   bash pill/scripts/ci/real-node-tests.sh --list    name them, building nothing
#
# pill-node is a workspace of its own, which no build of pill/ makes, so each
# such test is ignored in every other run, for the reason in REASON. That
# reason is how they are found, in crates/hub/tests/*.rs and
# crates/hub/tests/<group>/*.rs: a new one runs here with nothing to add.
# One ignored for another reason (real.rs makes model requests) is left out.
#
# Needs cargo-nextest (pill/scripts/boat-rust-tools.sh). It is red when a
# test it found is not one nextest would run: a name read wrong would
# otherwise be a test that silently never runs.
#
# A test under #[cfg(target_os = "...")] is built on that system alone, so it
# is left out on any other. CI runs them all, on Linux. Elsewhere those that
# read /proc fail: run them on Linux.
# PILL_REAL_NODE_TESTS_DIR is another folder of tests, for this script's own test.
set -euo pipefail
die() { echo "real-node-tests.sh: $1" >&2; exit "${2:-1}"; }
REASON="needs the node's program: set PILL_NODE_BIN"

list=0
case "$#:${1:-}" in
  0:) ;;
  1:--list) list=1 ;;
  *) die "usage: real-node-tests.sh [--list]" 2 ;;
esac
cd "$(dirname "${BASH_SOURCE[0]}")/../.."
dir="${PILL_REAL_NODE_TESTS_DIR:-crates/hub/tests}"

# "<binary> <test's path in it> <the one system it is built on, or any>" a
# line: tests/<name>.rs is a binary of its own, tests/<group>/<module>.rs a
# module of <group>'s. An attribute holds for the item after it, on its own line
# or below: anything that is no attribute or comment ends it.
shopt -s nullglob
files=("$dir"/*.rs "$dir"/*/*.rs)
shopt -u nullglob
[ "${#files[@]}" -gt 0 ] || die "no tests in $dir"
every="$(awk -v reason="#[ignore = \"$REASON\"]" -v dir="$dir/" '
  FNR == 1 { due = 0; os = "any" }
  match($0, /^[ \t]*#\[cfg\(target_os = "[a-z]+"\)\]/) { os = $0; sub(/^[^"]*"/, "", os); sub(/".*/, "", os) }
  index($0, reason) { due = 1; next }
  due && match($0, /(^|[ \t])fn [a-zA-Z0-9_]+/) {
    name = substr($0, RSTART, RLENGTH); sub(/.*fn /, "", name)
    path = substr(FILENAME, length(dir) + 1); sub(/[.]rs$/, "", path)
    if (split(path, part, "/") == 1) print path, name, os
    else if (part[2] == "main") print part[1], name, os
    else print part[1], part[2] "::" name, os
    due = 0
  }
  {
    rest = $0
    while (match(rest, /^[ \t]*#\[([^]"]|"[^"]*")*\]/)) rest = substr(rest, RLENGTH + 1)
    if (rest !~ /^[ \t]*(#\[|\/\/|$)/) os = "any"
  }' "${files[@]}" | LC_ALL=C sort)"
[ -n "$every" ] || die "no test in $dir is ignored with \"$REASON\""
marks="$(cat "${files[@]}" | grep -cF "#[ignore = \"$REASON\"]")"
count="$(wc -l <<<"$every" | tr -d ' ')"
[ "$count" = "$marks" ] || die "$marks tests are ignored with \"$REASON\", but $count were read"
case "$(uname -s)" in
  Linux) host=linux ;;
  Darwin) host=macos ;;
  *) host=another ;;
esac
found="$(awk -v host="$host" '$3 == "any" || $3 == host { print $1, $2 }' <<<"$every")"
[ -n "$found" ] || die "no test in $dir is built on $host"
count="$(wc -l <<<"$found" | tr -d ' ')"
if [ "$list" = 1 ]; then echo "$found"; exit 0; fi

binaries=() filter=""
while read -r binary; do binaries+=(--test "$binary"); done < <(cut -d' ' -f1 <<<"$found" | uniq)
while read -r binary name; do filter+="${filter:+ | }(binary(=$binary) & test(=$name))"; done <<<"$found"

(cd crates/node && cargo build --locked --bin pill-node)
export PILL_NODE_BIN="${CARGO_TARGET_DIR:-$PWD/crates/node/target}/debug/pill-node"
[ -x "$PILL_NODE_BIN" ] || die "the build left no $PILL_NODE_BIN"

picked=(--locked -p pill-hub "${binaries[@]}" --run-ignored only -E "$filter")
known="$(cargo nextest list "${picked[@]}" --message-format oneline | LC_ALL=C sort)"
[ "$(grep -c . <<<"$known")" = "$count" ] || die "$count tests were read from $dir, and nextest knows these alone:
$known"
echo "real-node-tests.sh: $count tests with $PILL_NODE_BIN"
cargo nextest run --profile real-node "${picked[@]}"
