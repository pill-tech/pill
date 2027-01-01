#!/usr/bin/env bash
# Tests of pill/scripts/ci/real-node-tests.sh, offline, cargo stood in for: it
# finds every hub test ignored for want of the node's program, by the path
# nextest knows it by; builds the node and hands it to those tests alone; and is
# red when one it found would not run, or when any fails. One built on another
# system alone is left out. And ci.yml runs it whatever the steps before it said.
#
#   bash pill/scripts/tests/real-node-tests.sh
set -uo pipefail
here="$(cd "$(dirname "$0")/.." && pwd)"
root="$(cd "$here/../.." && pwd)"
script="$here/ci/real-node-tests.sh"
tmp="$(mktemp -d "${TMPDIR:-/tmp}/pill-real-node-tests-test.XXXXXX")" || exit 1
[ -n "$tmp" ] || exit 1
trap 'rm -rf "$tmp"' EXIT
unset PILL_REAL_NODE_TESTS_DIR PILL_NODE_BIN CARGO_TARGET_DIR
failed=0 passed=0
ok() { passed=$((passed + 1)); echo "ok   $1"; }
bad() { failed=$((failed + 1)); echo "FAIL $1" >&2; }
same() { if [ "$2" = "$3" ]; then ok "$1"; else bad "$1: $(diff <(echo "$2") <(echo "$3") | head -n 10)"; fi; }
exits() { # <name> <code> <command...>
  local name="$1" want="$2" got; shift 2
  "$@" >"$tmp/out" 2>&1; got=$?
  if [ "$got" = "$want" ]; then ok "$name"; else bad "$name: exit $got, not $want ($(tail -n 5 "$tmp/out"))"; fi
}
says() { if grep -qF -- "$2" "$tmp/out"; then ok "$1"; else bad "$1: not said: $2 ($(tail -n 5 "$tmp/out"))"; fi; }
reason='needs the node'"'"'s program: set PILL_NODE_BIN'
mkdir "$tmp/bin"
printf '#!/bin/sh\necho "$STAND_IN_OS"\n' >"$tmp/bin/uname"
chmod +x "$tmp/bin/uname"
lists() { env PATH="$tmp/bin:$PATH" STAND_IN_OS="$1" bash "$script" --list; }

# -------------------------------------------------------- the real tests
linux_only="sandboxes sandbox_threads::a_real_node_rebuilt_from_nothing_numbers_on_and_carries_the_conversation"
exits "the real tests are read on a Mac" 0 lists Darwin
cp "$tmp/out" "$tmp/mac"
exits "the real tests are read" 0 lists Linux
same "  ... each one marked" "$(cat "$root"/pill/crates/hub/tests/*.rs "$root"/pill/crates/hub/tests/*/*.rs | grep -cF "#[ignore = \"$reason\"]")" "$(wc -l <"$tmp/out" | tr -d ' ')"
says "  ... the hub and node's own among them" "nodes hub::a_message_becomes_a_turn_and_every_piece_is_kept_in_order"
same "  ... on a Mac, all but the one built on Linux alone" "$(grep -vxF "$linux_only" "$tmp/out")" "$(cat "$tmp/mac")"
says "  ... which Linux runs" "$linux_only"
silent="$(grep -rlE 'var(_os)?\("PILL_NODE_BIN"\)' "$root/pill/crates/hub/tests" --include='*.rs' | grep -v '/common/mod\.rs$')"
same "no hub test reads PILL_NODE_BIN by itself, to pass unrun without it" "" "$silent"

# ------------------------------------------------------- a folder of its own
export PILL_REAL_NODE_TESTS_DIR="$tmp/tests"
mkdir -p "$tmp/tests/group"
printf '#[test]\n#[ignore = "%s"]\nfn alone() {}\n\n#[test]\nfn plain() {}\n' "$reason" >"$tmp/tests/single.rs"
printf '#[test]\n#[ignore = "%s"]\n#[cfg(unix)]\npub async fn in_a_module() {}\n\n#[test]\n#[ignore = "makes model requests"]\nfn another_reason() {}\n' "$reason" >"$tmp/tests/group/part.rs"
printf 'mod part;\n#[test]\n#[ignore = "%s"]\nfn in_main() {}\n' "$reason" >"$tmp/tests/group/main.rs"
exits "a folder of three" 0 bash "$script" --list
same "  ... named as nextest does, no other test" "group in_main
group part::in_a_module
single alone" "$(cat "$tmp/out")"

# One built on a single system, whichever side of the mark says so; what is
# above it, and a cfg inside it, say nothing of the next.
printf '#[cfg(target_os = "linux")]\nconst ABOVE: u8 = 0;\n\n#[test]\n#[ignore = "%s"]\nfn anywhere() {\n    #[cfg(target_os = "linux")]\n    let _ = 0;\n}\n\n#[cfg(target_os = "linux")]\n// Why.\n#[test]\n#[ignore = "%s"]\nfn on_linux() {}\n\n#[test]\n#[ignore = "%s"]\n#[cfg(target_os = "macos")]\nfn on_a_mac() {}\n\n#[test]\n#[ignore = "%s"]\nfn last() {}\n' "$reason" "$reason" "$reason" "$reason" >"$tmp/tests/systems.rs"
exits "a folder with tests of one system, on Linux" 0 lists Linux
same "  ... Linux's own, and no other system's" "systems anywhere
systems last
systems on_linux" "$(grep '^systems ' "$tmp/out")"
exits "  ... on a Mac" 0 lists Darwin
same "  ... the Mac's own, and no other system's" "systems anywhere
systems last
systems on_a_mac" "$(grep '^systems ' "$tmp/out")"
exits "  ... on neither" 0 lists FreeBSD
same "  ... those of every system alone" "systems anywhere
systems last" "$(grep '^systems ' "$tmp/out")"

# An item on its cfg's own line ends it too, whatever attributes are between;
# an attribute or a comment there does not.
printf '#[cfg(target_os = "linux")] const ABOVE: u8 = 0;\n#[test]\n#[ignore = "%s"]\nfn below_an_item() {}\n\n#[cfg(target_os = "linux")] #[doc = "[0]"] const ABOVE_TOO: u8 = 0;\n#[test]\n#[ignore = "%s"]\nfn below_another() {}\n\n#[cfg(target_os = "linux")] #[test]\n#[ignore = "%s"]\nfn on_linux() {}\n\n#[cfg(target_os = "linux")] // Why.\n#[doc = "[0]"]\n#[test]\n#[ignore = "%s"]\nfn on_linux_too() {}\n' "$reason" "$reason" "$reason" "$reason" >"$tmp/tests/systems.rs"
exits "a folder with items on their cfg's line, on a Mac" 0 lists Darwin
same "  ... the tests below them are the Mac's as well" "systems below_an_item
systems below_another" "$(grep '^systems ' "$tmp/out")"
exits "  ... on Linux" 0 lists Linux
same "  ... every one" "systems below_an_item
systems below_another
systems on_linux
systems on_linux_too" "$(grep '^systems ' "$tmp/out")"
rm "$tmp/tests/systems.rs"

# cargo, stood in for: it says what it was asked, and `nextest list` answers
# with $tmp/known.
cat >"$tmp/bin/cargo" <<'SH'
#!/usr/bin/env bash
echo "PILL_NODE_BIN=${PILL_NODE_BIN:-} $*" >>"$STAND_IN/asked"
case "$1 ${2:-}" in
  "build "*) [ ! -e "$STAND_IN/no-node" ] || exit 0; mkdir -p "$CARGO_TARGET_DIR/debug"; printf '#!/bin/sh\n' >"$CARGO_TARGET_DIR/debug/pill-node"; chmod +x "$CARGO_TARGET_DIR/debug/pill-node" ;;
  "nextest list") cat "$STAND_IN/known" ;;
  "nextest run") exit "$(cat "$STAND_IN/ends")" ;;
esac
SH
chmod +x "$tmp/bin/cargo"
echo 0 >"$tmp/ends"
printf 'pill-hub::group in_main\npill-hub::group part::in_a_module\npill-hub::single alone\n' >"$tmp/known"
run() { rm -f "$tmp/asked"; env PATH="$tmp/bin:$PATH" STAND_IN="$tmp" STAND_IN_OS="${os:-Linux}" CARGO_TARGET_DIR="$tmp/target" bash "$script" "$@"; }
exits "all of them run" 0 run
same "  ... the node built first" "PILL_NODE_BIN= build --locked --bin pill-node" "$(head -n 1 "$tmp/asked")"
same "  ... then those tests alone, with that node" "PILL_NODE_BIN=$tmp/target/debug/pill-node nextest run --profile real-node --locked -p pill-hub --test group --test single --run-ignored only -E (binary(=group) & test(=in_main)) | (binary(=group) & test(=part::in_a_module)) | (binary(=single) & test(=alone))" "$(tail -n 1 "$tmp/asked")"
printf '#[cfg(target_os = "linux")]\n#[test]\n#[ignore = "%s"]\nfn on_linux() {}\n' "$reason" >"$tmp/tests/systems.rs"
os=Darwin exits "on a Mac, whose nextest does not know Linux's own, the rest run" 0 run
says "  ... and are counted without it" "real-node-tests.sh: 3 tests with"
exits "the same on Linux is red: there it is one nextest should know" 1 run
says "  ... with how many" "4 tests were read"
rm "$tmp/tests/systems.rs"
echo 100 >"$tmp/ends"
exits "a red test is red" 100 run
echo 0 >"$tmp/ends"
sed -i.bak '/in_main/d' "$tmp/known"
exits "one nextest does not know is red" 1 run
says "  ... with how many" "3 tests were read"
if grep -q "nextest run" "$tmp/asked"; then bad "  ... and nothing is run"; else ok "  ... and nothing is run"; fi
touch "$tmp/no-node"; rm -rf "$tmp/target"
exits "a build that leaves no node is red" 1 run

printf '#[ignore = "%s"]\n' "$reason" >>"$tmp/tests/single.rs"
exits "a mark with no test read after it is red" 1 bash "$script" --list
rm -r "$tmp"/tests/*
exits "a folder with no test is refused" 1 bash "$script" --list
printf '#[test]\nfn plain() {}\n' >"$tmp/tests/single.rs"
exits "  ... as is one with none to run" 1 bash "$script" --list
exits "an argument it does not know is refused" 2 bash "$script" --lst
unset PILL_REAL_NODE_TESTS_DIR

# ------------------------------------------------------------------ ci.yml
job="$(awk '/^  [A-Za-z0-9_-]+:$/ { on = ($0 == "  rust-workspace:") } on' "$root/.github/workflows/ci.yml")"
step="$(grep -B 2 -xF '        run: bash scripts/ci/real-node-tests.sh' <<<"$job")"
same "ci.yml runs it, also when a step before it is red" "      - name: Hub with the real pill-node
        if: \${{ !cancelled() && steps.tools.outcome == 'success' }}
        run: bash scripts/ci/real-node-tests.sh" "$step"
if grep -qxF '        id: tools' <<<"$job"; then ok "  ... once the tools are in"; else bad "no step of rust-workspace is 'tools'"; fi

echo "$passed passed, $failed failed"
[ "$failed" -eq 0 ]
