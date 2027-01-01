#!/usr/bin/env bash
# Tests of pill/scripts/ci/offline-tests.sh, offline: for any number of shards,
# every pill/scripts/tests/*.sh is in exactly one, a test just added too; a
# shard runs its own tests alone, all of them past a red one, and is red for
# it; numbers that name no shard are refused, never taken for an empty one.
# And ci.yml's jobs around it: the shards' numbers are the matrix's own, and
# scripts-and-lint, the check a ruleset requires by its name, passes only when
# every job it needs did (its script is run here with each way one can end);
# and so for rust-workspace-gate, which needs other jobs of a fork's or a
# bot's pull request than of any other run.
#
#   bash pill/scripts/tests/offline-tests.sh
set -uo pipefail
here="$(cd "$(dirname "$0")/.." && pwd)"
root="$(cd "$here/../.." && pwd)"
script="$here/ci/offline-tests.sh"
ci="$root/.github/workflows/ci.yml"
tmp="$(mktemp -d "${TMPDIR:-/tmp}/pill-offline-tests-test.XXXXXX")" || exit 1
[ -n "$tmp" ] || exit 1
trap 'rm -rf "$tmp"' EXIT
unset PILL_OFFLINE_TESTS_DIR
failed=0 passed=0
ok() { passed=$((passed + 1)); echo "ok   $1"; }
bad() { failed=$((failed + 1)); echo "FAIL $1" >&2; }
same() { if [ "$2" = "$3" ]; then ok "$1"; else bad "$1: $(diff <(echo "$2") <(echo "$3") | head -n 10)"; fi; }
exits() { # <name> <code> <command...>
  local name="$1" want="$2" got; shift 2
  "$@" >"$tmp/out" 2>&1; got=$?
  if [ "$got" = "$want" ]; then ok "$name"; else bad "$name: exit $got, not $want ($(tail -n 5 "$tmp/out"))"; fi
}
shards() { # <total>: what each shard lists, one after another
  local i
  for ((i = 0; i < $1; i++)); do bash "$script" --list "$i" "$1" || echo "shard $i of $1 failed"; done
}

# ------------------------------------------------------- the real folder
every="$(cd "$here/tests" && printf '%s\n' *.sh | LC_ALL=C sort)"
for total in 1 2 3 4 5 8; do
  same "$total shards: every test once, none twice" "$every" "$(shards "$total" | LC_ALL=C sort)"
done
stale="$(sed -n '/^SECONDS_OF="$/,/^"$/s/^\([^ ]*\.sh\) .*/\1/p' "$script" | while read -r name; do [ -f "$here/tests/$name" ] || echo "$name"; done)"
same "every test the table times is there" "" "$stale"
[ -n "$(sed -n '/^SECONDS_OF="$/,/^"$/p' "$script" | grep '\.sh [0-9]')" ] && ok "  ... and it times some" || bad "no table read from offline-tests.sh"

# ------------------------------------------------------- a folder of its own
export PILL_OFFLINE_TESTS_DIR="$tmp/tests"
mkdir "$tmp/tests"
for n in a b c d e; do printf 'echo "ran %s" >>"%s/ran"\n' "$n" "$tmp" >"$tmp/tests/$n.sh"; done
printf 'echo no\n' >"$tmp/tests/not-one.test.mjs"
same "five tests, two shards" "a.sh b.sh c.sh d.sh e.sh" "$(shards 2 | sort | tr '\n' ' ' | sed 's/ $//')"
printf 'true\n' >"$tmp/tests/zz-new.sh"
same "a new test is in one shard" 1 "$(shards 2 | grep -cx zz-new.sh)"
rm "$tmp/tests/zz-new.sh"
exits "shard 0 runs" 0 bash "$script" 0 2
exits "shard 1 runs" 0 bash "$script" 1 2
same "  ... each test once between them" "ran a ran b ran c ran d ran e" "$(sort "$tmp/ran" | tr '\n' ' ' | sed 's/ $//')"
rm "$tmp/ran"
printf 'echo "ran a" >>"%s/ran"; exit 3\n' "$tmp" >"$tmp/tests/a.sh"
exits "a red test: the shard is red" 1 bash "$script" 0 1
if grep -qx '::error::red: a.sh' "$tmp/out"; then ok "  ... naming it"; else bad "a red test is not named: $(tail -n 3 "$tmp/out")"; fi
same "  ... and the tests after it ran" 5 "$(wc -l <"$tmp/ran" | tr -d ' ')"
for args in "" "0" "2 2" "3 2" "-1 2" "x 2" "0 0" "0 x" "00 2" "0 2 3"; do
  # shellcheck disable=SC2086 # the arguments split on purpose
  exits "refused: '$args'" 2 bash "$script" $args
done
exits "more shards than tests is refused, not passed with none" 2 bash "$script" 5 6
rm "$tmp"/tests/*.sh
exits "a folder with no test is refused" 2 bash "$script" 0 1
unset PILL_OFFLINE_TESTS_DIR

# ------------------------------------------------------------------ ci.yml
job() { awk -v want="  $1:" '/^  [A-Za-z0-9_-]+:$/ { on = ($0 == want) } on' "$ci"; }
# Only a pull request's run is cancelled by a newer one: on main, where pushes
# come faster than a run ends, none would ever finish.
same "a newer run cancels a pull request's alone" '  cancel-in-progress: ${{ github.event_name == '"'pull_request'"' }}' "$(grep -E '^ *cancel-in-progress:' "$ci")"
offline="$(job scripts-offline-tests)"
line() { if grep -qxF -- "$3" <<<"$2"; then ok "$1"; else bad "$1: no line '$3'"; fi; }
line "the shard is the matrix leg's own number" "$offline" '          SHARD_INDEX: ${{ strategy.job-index }}'
line "  ... of as many as the matrix has" "$offline" '          SHARD_TOTAL: ${{ strategy.job-total }}'
line "  ... handed to offline-tests.sh" "$offline" '        run: bash pill/scripts/ci/offline-tests.sh "$SHARD_INDEX" "$SHARD_TOTAL"'
line "  ... a red one stops no other" "$offline" '      fail-fast: false'
line "  ... with main's history, for pill-deploy-version.sh" "$offline" '          fetch-depth: 0'

gate="$(job scripts-and-lint)"
line "the gate has the name the ruleset requires" "$gate" '    name: Scripts, release checks and actionlint'
same "  ... which no other job has" 1 "$(grep -cxF '    name: Scripts, release checks and actionlint' "$ci")"
line "  ... runs however the others end" "$gate" '    if: always()'
line "  ... needs all three" "$gate" '    needs: [scripts-static-lint, e2e-harness-unit-tests, scripts-offline-tests]'
for pair in STATIC_RESULT:scripts-static-lint E2E_RESULT:e2e-harness-unit-tests OFFLINE_RESULT:scripts-offline-tests; do
  line "  ... is told how ${pair#*:} ended" "$gate" "      ${pair%%:*}: \${{ needs.${pair#*:}.result }}"
done
awk 'on && /^          / { print substr($0, 11); next } { on = 0 } /^        run: \|$/ { on = 1 }' <<<"$gate" >"$tmp/gate.sh"
ends() { env STATIC_RESULT="$1" E2E_RESULT="$2" OFFLINE_RESULT="$3" bash "$tmp/gate.sh"; }
exits "the gate passes when all three did" 0 ends success success success
for how in failure cancelled skipped ""; do
  exits "  ... not when the first ended '$how'" 1 ends "$how" success success
  exits "  ... nor the second" 1 ends success "$how" success
  exits "  ... nor the third" 1 ends success success "$how"
done

gate="$(job rust-workspace-gate)"
line "the Rust gate has the name the ruleset requires" "$gate" '    name: Rust workspace'
same "  ... which no other job has" 1 "$(grep -cxF '    name: Rust workspace' "$ci")"
line "  ... runs however the others end" "$gate" '    if: always()'
line "  ... needs all four" "$gate" '    needs: [rust-workspace, rust-hub-unit, rust-hub-integration, rust-workspace-basic]'
for pair in FULL_RESULT:rust-workspace HUB_UNIT_RESULT:rust-hub-unit HUB_INTEGRATION_RESULT:rust-hub-integration BASIC_RESULT:rust-workspace-basic; do
  line "  ... is told how ${pair#*:} ended" "$gate" "      ${pair%%:*}: \${{ needs.${pair#*:}.result }}"
done
cond() { grep -m1 '^    if: ' <<<"$(job "$1")"; }
[ -n "$(cond rust-workspace)" ] && ok "rust-workspace runs on a condition" || bad "rust-workspace has no if:"
same "  ... pill-hub's unit tests on the same" "$(cond rust-workspace)" "$(cond rust-hub-unit)"
same "  ... and its integration tests" "$(cond rust-workspace)" "$(cond rust-hub-integration)"
# What rust-workspace leaves out, the other two run, each within its memory.
line "rust-workspace leaves pill-hub out of the one build" "$(job rust-workspace)" '        run: cargo nextest run --locked --profile boat --workspace --exclude pill-hub'
line "  ... rust-hub-integration runs its integration tests" "$(job rust-hub-integration)" '          sh scripts/boat-hub-tests.sh --tests'
line "  ... rust-hub-unit its unit tests" "$(job rust-hub-unit)" '        run: sh scripts/boat-hub-tests.sh --lib'
line "  ... on the one size that compiles them" "$(job rust-hub-unit)" '    runs-on: boat-xlarge'
# A fork's basic one type-checks pill-hub and runs none of its tests.
line "rust-workspace-basic leaves out the unit tests 16 GB cannot compile" "$(job rust-workspace-basic)" '        run: cargo nextest run --locked --profile boat --workspace --exclude pill-hub --exclude pill-plugin --lib'
# pill-plugin's tests have cargo build pill-hub's library, one rustc of some
# 10 GB: in a step of its own, with nothing compiled beside it.
same "  ... and runs pill-plugin's one cargo job at a time" $'        env:\n          CARGO_BUILD_JOBS: "1"\n        run: cargo nextest run --locked --profile boat -p pill-plugin --lib' \
  "$(job rust-workspace-basic | grep -A3 -F -- '- name: Library unit tests (pill-plugin)' | tail -n +2)"
line "  ... and type-checks every crate" "$(job rust-workspace-basic)" '        run: cargo check --locked --workspace --all-targets'
for held in rust-workspace=2 rust-hub-integration=3 rust-workspace-basic=3; do
  line "${held%=*} is held to the cargo jobs 16 GB takes" "$(job "${held%=*}")" "      CARGO_BUILD_JOBS: \"${held#*=}\""
done
awk 'on && /^          / { print substr($0, 11); next } { on = 0 } /^        run: \|$/ { on = 1 }' <<<"$gate" >"$tmp/rust-gate.sh"
rust_ends() { env USE_BASIC_CHECK="$1" FULL_RESULT="$2" HUB_UNIT_RESULT="$3" HUB_INTEGRATION_RESULT="$4" BASIC_RESULT="$5" bash "$tmp/rust-gate.sh"; }
exits "the Rust gate passes when the three Boat jobs did" 0 rust_ends false success success success skipped
exits "  ... and for a fork when the basic one did" 0 rust_ends true skipped skipped skipped success
for how in failure cancelled skipped ""; do
  exits "  ... not when rust-workspace ended '$how'" 1 rust_ends false "$how" success success skipped
  exits "  ... nor rust-hub-unit" 1 rust_ends false success "$how" success skipped
  exits "  ... nor rust-hub-integration" 1 rust_ends false success success "$how" skipped
  exits "  ... nor a fork's basic one" 1 rust_ends true skipped skipped skipped "$how"
done
for how in failure cancelled; do
  exits "  ... nor when one it did not need ended '$how'" 1 rust_ends false success success success "$how"
  exits "  ... a fork's too" 1 rust_ends true skipped skipped "$how" success
done

echo "$passed passed, $failed failed"
[ "$failed" -eq 0 ]
