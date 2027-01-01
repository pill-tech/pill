#!/usr/bin/env bash
# Tests of pill/scripts/ci/real-node-tests.sh, offline, cargo stood in for: it
# finds every hub test ignored for want of the node's program, by the path
# nextest knows it by; builds the node and hands it to those tests alone; and is
# red when one it found would not run, or when any fails. And ci.yml runs it
# whatever the steps before it said.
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

# -------------------------------------------------------- the real tests
exits "the real tests are read" 0 bash "$script" --list
same "  ... each one marked" "$(cat "$root"/pill/crates/hub/tests/*.rs "$root"/pill/crates/hub/tests/*/*.rs | grep -cF "#[ignore = \"$reason\"]")" "$(wc -l <"$tmp/out" | tr -d ' ')"
says "  ... the hub and node's own among them" "nodes hub::a_message_becomes_a_turn_and_every_piece_is_kept_in_order"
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

# cargo, stood in for: it says what it was asked, and `nextest list` answers
# with $tmp/known.
mkdir "$tmp/bin"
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
run() { rm -f "$tmp/asked"; env PATH="$tmp/bin:$PATH" STAND_IN="$tmp" CARGO_TARGET_DIR="$tmp/target" bash "$script" "$@"; }
exits "all of them run" 0 run
same "  ... the node built first" "PILL_NODE_BIN= build --locked --bin pill-node" "$(head -n 1 "$tmp/asked")"
same "  ... then those tests alone, with that node" "PILL_NODE_BIN=$tmp/target/debug/pill-node nextest run --profile real-node --locked -p pill-hub --test group --test single --run-ignored only -E (binary(=group) & test(=in_main)) | (binary(=group) & test(=part::in_a_module)) | (binary(=single) & test(=alone))" "$(tail -n 1 "$tmp/asked")"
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
