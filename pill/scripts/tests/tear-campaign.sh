#!/usr/bin/env bash
# Tests of pill/tear-hosts/campaign.sh, offline: a stand-in manifest (TEAR_HOSTS_MANIFEST_CMD) and a stand-in tear
# (TEAR_RUN_TEAR, with a stand-in Bun on PATH) that passes, fails on an assertion, or breaks as told, so nothing here
# needs cargo, tear or Bun. Checks: a failed hunt says why on its summary line (`failed=` tear's own "failed:"
# reason, or the coverage not met, `none` when tear gave neither), a green one says nothing of it; --shard's parts are
# every test, each once, and a bad one is a usage fault; a deep hunt gives a slow host a tenth, unless --only names it; tear's call timeout is raised to 30000 unless
# the caller set one; --help prints the whole header.
#
#   bash pill/scripts/tests/tear-campaign.sh
set -uo pipefail
unset TEAR_CALL_TIMEOUT_MS
here="$(cd "$(dirname "$0")/../.." && pwd)"
campaign="$here/tear-hosts/campaign.sh"
# Fails closed before the trap is set: a failed mktemp would leave tmp empty,
# and every "$tmp/..." path below would be one under /.
tmp="$(mktemp -d "${TMPDIR:-/tmp}/pill-tear-campaign-test.XXXXXX")" || exit 1
[ -n "$tmp" ] || exit 1
trap 'rm -rf "$tmp"' EXIT
failed=0 passed=0
ok() { passed=$((passed + 1)); echo "ok   $1"; }
bad() { failed=$((failed + 1)); echo "FAIL $1" >&2; }
is() { if [ "$2" = "$3" ]; then ok "$1"; else bad "$1: '$2', not '$3'"; fi; }
says() { if grep -qF -- "$3" "$2"; then ok "$1"; else bad "$1: '$3' not in: $(tail -n 6 "$2" | tr '\n' ' ')"; fi; }
lacks() { if grep -qF -- "$3" "$2"; then bad "$1: '$3' in output"; else ok "$1"; fi; }

mkdir -p "$tmp/bin"
printf '#!/bin/sh\nexit 0\n' >"$tmp/bin/bun"
chmod +x "$tmp/bin/bun"
cat >"$tmp/tear" <<'EOF'
#!/usr/bin/env bash
case " $* " in *" --version "*) echo "tear 0.4.0"; exit 0 ;; esac
echo "call-timeout=${TEAR_CALL_TIMEOUT_MS:-unset}" >>"$FAKE_ENV"
case " $* " in
  *" --test bad "*) printf 'FAIL test bad\n  failed: assert:wait-wake-once (assert)\n  replay: tear test x --replay tpbt1_ABC\n'; exit 1 ;;
  *" --test shallow "*) echo 'FAIL test shallow (x) — 5/5 passed, 0 failed (70 steps) — coverage not met after 5 passing trials: seen in 0.0% of trials, needs at least one (never hit)'; exit 1 ;;
  *" --test broken "*) echo "the host died"; exit 3 ;;
esac
echo PASS
exit 0
EOF
chmod +x "$tmp/tear"

run() { # <out> <args...>: prints the exit code
  local out="$1"
  shift
  : >"$tmp/env"
  (cd "$here/.." && PATH="$tmp/bin:$PATH" FAKE_ENV="$tmp/env" TEAR_RUN_TEAR="$tmp/tear" TEAR_RUN_PROBE=0 \
    TEAR_HOSTS_MANIFEST_CMD="${MANIFEST:-printf 'good\tx\nbad\ty\nbroken\tz\nshallow\tw\n'}" bash "$campaign" "$@" >"$out" 2>&1)
  echo $?
}

is "hunt with failures: exit 1" "$(run "$tmp/out" hunt 5)" 1
says "hunt: a counterexample says its assertion" "$tmp/out" "bad: hunt runs=5 exit=1 token=tpbt1_ABC failed=assert:wait-wake-once (assert)"
says "hunt: a broken run with no reason says none" "$tmp/out" "broken: hunt runs=5 exit=3 token=none failed=none"
says "hunt: coverage not met says which" "$tmp/out" "shallow: hunt runs=5 exit=1 token=none failed=coverage not met after 5 passing trials: seen in 0.0% of trials, needs at least one (never hit)"
says "hunt: a green one as before" "$tmp/out" "good: hunt runs=5 exit=0 token=none"
lacks "hunt: a green one says no failure" "$tmp/out" "good: hunt runs=5 exit=0 token=none failed="
is "hunt: tear's call timeout raised for every run" "$(sort -u "$tmp/env")" "call-timeout=30000"
is "hunt --only good: exit 0" "$(run "$tmp/out" --only good hunt 5)" 0
is "hunt with the caller's timeout: exit 0" "$(TEAR_CALL_TIMEOUT_MS=45000 run "$tmp/out" --only good hunt 5)" 0
is "hunt: the caller's timeout wins" "$(sort -u "$tmp/env")" "call-timeout=45000"

# --shard
parts=""
for k in 1 2 3; do
  is "--shard $k/3: exit 0" "$(run "$tmp/out" --shard "$k/3" list)" 0
  parts="$parts$(cut -f 1 "$tmp/out" | tr '\n' ' ')/ "
done
is "--shard: dealt out in turn, each test once" "$parts" "good shallow / bad / broken / "
is "--shard after --only: exit 0" "$(run "$tmp/out" --only good,broken --shard=2/2 list)" 0
is "--shard after --only: of those tests" "$(cut -f 1 "$tmp/out")" broken
for s in 0/3 4/3 3 1/ a/b "" 1/0 08/9; do is "--shard '$s': exit 2" "$(run "$tmp/out" --shard "$s" list)" 2; done
is "--shard with no value: exit 2" "$(run "$tmp/out" list --shard)" 2
is "--shard of a part with no test: exit 2" "$(run "$tmp/out" --shard 5/5 list)" 2

# A slow host's runs
slow="printf 'good\tx\ngit-handoff-retry\ty\n'"
for want in "5 5" "200 200" "201 200" "2000 200" "5000 500"; do
  is "a hunt of ${want% *} with a slow host: exit 0" "$(MANIFEST="$slow" run "$tmp/out" hunt "${want% *}")" 0
  says "a hunt of ${want% *}: the slow host's runs" "$tmp/out" "git-handoff-retry: hunt runs=${want#* } exit=0"
  says "a hunt of ${want% *}: another's" "$tmp/out" "good: hunt runs=${want% *} exit=0"
done
is "a slow host named by --only: exit 0" "$(MANIFEST="$slow" run "$tmp/out" --only git-handoff-retry hunt 2000)" 0
says "a slow host named by --only: every run" "$tmp/out" "git-handoff-retry: hunt runs=2000 exit=0"

is "--help: exit 0" "$(run "$tmp/out" --help)" 0
says "--help: the modes" "$tmp/out" "campaign.sh hunt [RUNS] [SEED]"
says "--help: the call timeout" "$tmp/out" "TEAR_CALL_TIMEOUT_MS=30000"
says "--help: to the header's end" "$tmp/out" '`--list-manifest` (a stand-in for tests of this script).'
lacks "--help: no code" "$tmp/out" "set -euo pipefail"

echo "tear-campaign tests: $passed passed, $failed failed"
[ "$failed" -eq 0 ]
