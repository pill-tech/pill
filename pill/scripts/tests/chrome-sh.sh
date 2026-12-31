#!/usr/bin/env bash
# Offline tests of pill/client/sync/bench/chrome.sh: Chrome for Testing's
# headless shell, or with --full its full Chrome, pinned by version and sha256,
# and a cache a run of the pin keeps to the version in use (best-effort, never a version used in the last
# 30 minutes, never on a one-run version), and a run alongside never breaks.
# curl and ldd are stand-ins on PATH (a small zip served from disk, every
# library found), so nothing is fetched.
#
#   bash pill/scripts/tests/chrome-sh.sh
set -uo pipefail
here="$(cd "$(dirname "$0")/../.." && pwd)"
script="$here/client/sync/bench/chrome.sh"
tmp="$(mktemp -d "${TMPDIR:-/tmp}/chrome-sh-test.XXXXXX")" || exit 1
[ -n "$tmp" ] || exit 1
trap 'rm -rf "$tmp"' EXIT
failed=0 passed=0
ok() { passed=$((passed + 1)); echo "ok   $1"; }
bad() { failed=$((failed + 1)); echo "FAIL $1" >&2; }
check() { if eval "$2"; then ok "$1"; else bad "$1 ($2)"; fi; }

pin="$(sed -n 's/^pin_version=//p' "$script")"
pin_sha="$(sed -n 's/^pin_sha256=//p' "$script")"
check "the pin is a Chrome for Testing version" '[[ "$pin" =~ ^[0-9]+\.[0-9]+\.[0-9]+\.[0-9]+$ ]]'
check "the pin has a sha256" '[[ "$pin_sha" =~ ^[0-9a-f]{64}$ ]]'
pin_full_sha="$(sed -n 's/^pin_full_sha256=//p' "$script")"
check "  ... and the full Chrome's, another" '[[ "$pin_full_sha" =~ ^[0-9a-f]{64}$ ]] && [ "$pin_full_sha" != "$pin_sha" ]'

# A stand-in zip, as Chrome for Testing lays one out.
mkdir -p "$tmp/src/chrome-headless-shell-linux64"
printf '#!/bin/sh\necho headless\n' >"$tmp/src/chrome-headless-shell-linux64/chrome-headless-shell"
python3 -I -c 'import sys,zipfile
with zipfile.ZipFile(sys.argv[1], "w") as z: z.write(sys.argv[2], "chrome-headless-shell-linux64/chrome-headless-shell")' "$tmp/shell.zip" "$tmp/src/chrome-headless-shell-linux64/chrome-headless-shell"
sha="$(python3 -I -c 'import hashlib,sys; print(hashlib.sha256(open(sys.argv[1],"rb").read()).hexdigest())' "$tmp/shell.zip")"
mkdir -p "$tmp/src/chrome-linux64"
printf '#!/bin/sh\necho full\n' >"$tmp/src/chrome-linux64/chrome"
printf '#!/bin/sh\necho crashpad\n' >"$tmp/src/chrome-linux64/chrome_crashpad_handler"
python3 -I -c 'import sys,zipfile
with zipfile.ZipFile(sys.argv[1], "w") as z:
    for n in ("chrome", "chrome_crashpad_handler"): z.write(sys.argv[2] + "/" + n, "chrome-linux64/" + n)' "$tmp/full.zip" "$tmp/src/chrome-linux64"
full_sha="$(python3 -I -c 'import hashlib,sys; print(hashlib.sha256(open(sys.argv[1],"rb").read()).hexdigest())' "$tmp/full.zip")"
# curl: `-o <file> <url>` copies the zip and logs the URL; ldd finds everything.
mkdir -p "$tmp/bin"
cat >"$tmp/bin/curl" <<EOF
#!/bin/sh
out="" zip="$tmp/shell.zip"
while [ \$# -gt 0 ]; do case "\$1" in -o) out="\$2"; shift 2 ;; -*) shift ;; *) echo "\$1" >>"$tmp/fetched"; case "\$1" in */chrome-linux64.zip) zip="$tmp/full.zip" ;; esac; shift ;; esac; done
cp "\$zip" "\$out"
EOF
printf '#!/bin/sh\necho "\tlinux-vdso.so.1"\n' >"$tmp/bin/ldd"
chmod +x "$tmp/bin/curl" "$tmp/bin/ldd"
run() { # <cache> [env...]: chrome.sh's path on stdout ($tmp/out), its words on $tmp/err (none of the caller's pin); $args: its arguments
  local cache="$1"; shift
  env -u PILL_CHROME_VERSION -u PILL_CHROME_SHA256 -u PILL_CHROME_FULL_SHA256 PATH="$tmp/bin:$PATH" PILL_CHROME_CACHE="$cache" "$@" sh "$script" ${args:-} >"$tmp/out" 2>"$tmp/err"
}
aged() { # <path...>: last touched 2 hours ago
  touch -d '2 hours ago' "$@" 2>/dev/null || touch -t "$(date -v-2H +%Y%m%d%H%M)" "$@"
}
shell() { # <cache> <version>: a whole Chrome of that version in the cache
  mkdir -p "$1/$2/chrome-headless-shell-linux64"
  printf '#!/bin/sh\necho headless\n' >"$1/$2/chrome-headless-shell-linux64/chrome-headless-shell"
  chmod +x "$1/$2/chrome-headless-shell-linux64/chrome-headless-shell"
}

# The pinned version, a hash that is not its build: refused, nothing unpacked.
c="$tmp/c1"
run "$c"
check "a zip that is not the pinned build: exit 1" '[ $? = 1 ]'
check "  ... saying so" 'grep -qF "is not the pinned build" "$tmp/err"'
check "  ... the pinned version asked for" 'grep -qF "/$pin/linux64/chrome-headless-shell-linux64.zip" "$tmp/fetched"'
check "  ... nothing unpacked, no zip or part left" '[ -z "$(ls -A "$c")" ]'

# A version and its hash given: fetched, checked, unpacked, its path printed.
c="$tmp/c2"
shell "$c" 100.0.0.1
mkdir -p "$c/.100.0.0.1.42.part"
: >"$c/headless-100.0.0.1.zip"
: >"$c/headless-100.0.0.2.7.zip"
aged "$c/100.0.0.1" "$c/headless-100.0.0.1.zip" "$c/.100.0.0.1.42.part"
: >"$c/keep-me"
run "$c" PILL_CHROME_VERSION=120.0.0.5 PILL_CHROME_SHA256="$sha"
check "a version and its sha256: exit 0" '[ $? = 0 ]'
check "  ... prints the shell" '[ "$(cat "$tmp/out")" = "$c/120.0.0.5/chrome-headless-shell-linux64/chrome-headless-shell" ]'
check "  ... which runs" '[ "$("$(cat "$tmp/out")")" = headless ]'
check "  ... another version kept (a one-run version prunes none: the pin may be running)" '[ -x "$c/100.0.0.1/chrome-headless-shell-linux64/chrome-headless-shell" ]'
check "  ... a stale zip and part pruned" '[ ! -e "$c/headless-100.0.0.1.zip" ] && [ ! -e "$c/.100.0.0.1.42.part" ]'
check "  ... a fresh zip (another run in flight) left" '[ -e "$c/headless-100.0.0.2.7.zip" ]'
check "  ... what is not Chrome's left" '[ -e "$c/keep-me" ]'
check "  ... its own zip gone" '[ -z "$(ls "$c" | grep "headless-120")" ]'

# Cached: not fetched again.
: >"$tmp/fetched"
run "$c" PILL_CHROME_VERSION=120.0.0.5 PILL_CHROME_SHA256="$sha"
check "cached: exit 0" '[ $? = 0 ]'
check "  ... nothing fetched" '[ ! -s "$tmp/fetched" ]'

# The pin, cached: every other version untouched for 30 minutes pruned, one used since (a run alongside) kept, and
# one that cannot be removed left, never a failure (its path still printed).
c="$tmp/c5"
shell "$c" "$pin"
shell "$c" 100.0.0.1
shell "$c" 100.0.0.2
shell "$c" 100.0.0.3
shell "$c" 130.0.0.1
aged "$c/100.0.0.1" "$c/100.0.0.3" "$c/$pin"
mkdir -p "$tmp/rmfails"
real_rm="$(command -v rm)"
printf '#!/bin/sh\ncase "$*" in *100.0.0.3*) echo "rm: cannot remove: Read-only file system" >&2; exit 1 ;; esac\nexec %s "$@"\n' "$real_rm" >"$tmp/rmfails/rm"
chmod +x "$tmp/rmfails/rm"
: >"$tmp/fetched"
run "$c" PATH="$tmp/rmfails:$tmp/bin:$PATH"
check "the pin, cached, a version that cannot be pruned: exit 0" '[ $? = 0 ]'
check "  ... prints the shell" '[ "$(cat "$tmp/out")" = "$c/$pin/chrome-headless-shell-linux64/chrome-headless-shell" ]'
check "  ... nothing fetched" '[ ! -s "$tmp/fetched" ]'
check "  ... a version untouched for 30 minutes pruned" '[ ! -e "$c/100.0.0.1" ]'
check "  ... versions used in the last 30 minutes kept, older or newer" '[ -d "$c/100.0.0.2" ] && [ -d "$c/130.0.0.1" ]'
check "  ... the one that would not go left, said on stderr" '[ -d "$c/100.0.0.3" ] && grep -qF "Read-only file system" "$tmp/err"'
check "  ... its own use marked" '[ -n "$(find "$c/$pin" -maxdepth 0 -mmin -30)" ]'

# A run alongside put the same version in whole while this one fetched: theirs kept (it may be running), ours dropped.
c="$tmp/c6"
mkdir -p "$tmp/race"
cat >"$tmp/race/curl" <<EOF
#!/bin/sh
mkdir -p "$c/120.0.0.5/chrome-headless-shell-linux64"
printf '#!/bin/sh\necho theirs\n' >"$c/120.0.0.5/chrome-headless-shell-linux64/chrome-headless-shell"
chmod +x "$c/120.0.0.5/chrome-headless-shell-linux64/chrome-headless-shell"
exec "$tmp/bin/curl" "\$@"
EOF
chmod +x "$tmp/race/curl"
run "$c" PATH="$tmp/race:$tmp/bin:$PATH" PILL_CHROME_VERSION=120.0.0.5 PILL_CHROME_SHA256="$sha"
check "the same version put in by a run alongside: exit 0" '[ $? = 0 ]'
check "  ... theirs kept" '[ "$("$(cat "$tmp/out")")" = theirs ]'
check "  ... ours not nested inside it, nor left" '[ -z "$(ls -A "$c/120.0.0.5" | grep -v "^chrome-headless-shell-linux64$")" ] && [ -z "$(ls -A "$c" | grep -v "^120.0.0.5$")" ]'

# A run alongside put the same version in whole between this one's rm and its mv: mv moved ours inside theirs, and
# ours is dropped from there (theirs is whole, and kept). A stand-in mv plants theirs, then runs the real mv.
c="$tmp/c9"
mkdir -p "$tmp/mvrace"
real_mv="$(command -v mv)"
cat >"$tmp/mvrace/mv" <<EOF
#!/bin/sh
mkdir -p "$c/120.0.0.5/chrome-headless-shell-linux64"
printf '#!/bin/sh\necho theirs\n' >"$c/120.0.0.5/chrome-headless-shell-linux64/chrome-headless-shell"
chmod +x "$c/120.0.0.5/chrome-headless-shell-linux64/chrome-headless-shell"
exec "$real_mv" "\$@"
EOF
chmod +x "$tmp/mvrace/mv"
run "$c" PATH="$tmp/mvrace:$tmp/bin:$PATH" PILL_CHROME_VERSION=120.0.0.5 PILL_CHROME_SHA256="$sha"
check "the same version put in by a run alongside before the mv: exit 0" '[ $? = 0 ]'
check "  ... theirs kept" '[ "$("$(cat "$tmp/out")")" = theirs ]'
check "  ... ours not nested inside it, nor left" '[ -z "$(ls -A "$c/120.0.0.5" | grep -v "^chrome-headless-shell-linux64$")" ] && [ -z "$(ls -A "$c" | grep -v "^120.0.0.5$")" ]'

# The pin named by PILL_CHROME_VERSION and PILL_CHROME_SHA256 equal to it is a run of the pin: it prunes. The pin's
# version with another hash is not (a one-run build): it prunes none.
c="$tmp/c10"
shell "$c" "$pin"
shell "$c" 100.0.0.1
aged "$c/100.0.0.1"
: >"$tmp/fetched"
run "$c" PILL_CHROME_VERSION="$pin" PILL_CHROME_SHA256="$sha"
check "the pin's version with another sha256: exit 0" '[ $? = 0 ]'
check "  ... nothing fetched" '[ ! -s "$tmp/fetched" ]'
check "  ... another version kept (not a run of the pin)" '[ -d "$c/100.0.0.1" ]'
run "$c" PILL_CHROME_VERSION="$pin" PILL_CHROME_SHA256="$pin_sha"
check "the pin named in the environment: exit 0" '[ $? = 0 ]'
check "  ... prints the shell" '[ "$(cat "$tmp/out")" = "$c/$pin/chrome-headless-shell-linux64/chrome-headless-shell" ]'
check "  ... a version untouched for 30 minutes pruned (a run of the pin)" '[ ! -e "$c/100.0.0.1" ]'
check "  ... nothing said of the pin" '[ ! -s "$tmp/err" ]'

# Half a Chrome (a dir with no shell, as an older chrome.sh could leave): fetched again, replaced whole.
c="$tmp/c7"
mkdir -p "$c/120.0.0.5/chrome-headless-shell-linux64"
: >"$c/120.0.0.5/chrome-headless-shell-linux64/libstale.so"
run "$c" PILL_CHROME_VERSION=120.0.0.5 PILL_CHROME_SHA256="$sha"
check "half a Chrome of that version: exit 0" '[ $? = 0 ]'
check "  ... replaced by a whole one that runs" '[ "$("$(cat "$tmp/out")")" = headless ] && [ ! -e "$c/120.0.0.5/chrome-headless-shell-linux64/libstale.so" ]'

# --full: the full Chrome of that version, checked against its own hash, kept beside the shell.
c="$tmp/c11"
: >"$tmp/fetched"
args=--full run "$c"
check "--full, a zip that is not the pinned build: exit 1" '[ $? = 1 ]'
check "  ... the pinned version of the full Chrome asked for" 'grep -qF "/$pin/linux64/chrome-linux64.zip" "$tmp/fetched"'
check "  ... held to its own hash, nothing unpacked" 'grep -qF "want $pin_full_sha" "$tmp/err" && [ -z "$(ls -A "$c")" ]'
run "$c" PILL_CHROME_VERSION=120.0.0.5 PILL_CHROME_SHA256="$sha"
args=--full run "$c" PILL_CHROME_VERSION=120.0.0.5 PILL_CHROME_FULL_SHA256="$full_sha"
check "--full, a version and its sha256: exit 0" '[ $? = 0 ]'
check "  ... prints the full Chrome, which runs" '[ "$(cat "$tmp/out")" = "$c/120.0.0.5-full/chrome-linux64/chrome" ] && [ "$("$(cat "$tmp/out")")" = full ]'
check "  ... its crash handler runs too" '[ -x "$c/120.0.0.5-full/chrome-linux64/chrome_crashpad_handler" ]'
check "  ... the shell of that version left as it was" '[ "$("$c/120.0.0.5/chrome-headless-shell-linux64/chrome-headless-shell")" = headless ]'
: >"$tmp/fetched"
args=--full run "$c" PILL_CHROME_VERSION=120.0.0.5 PILL_CHROME_FULL_SHA256="$full_sha"
check "  ... cached: nothing fetched" '[ $? = 0 ] && [ ! -s "$tmp/fetched" ]'
args=--full run "$tmp/c12" PILL_CHROME_VERSION=120.0.0.5 PILL_CHROME_SHA256="$sha"
check "--full with the shell's sha256 alone: the pin is used, saying which it wants" 'grep -qF "PILL_CHROME_VERSION and PILL_CHROME_FULL_SHA256 go together; using the pin ($pin)" "$tmp/err"'
# The pin's two, neither used for 30 minutes: a run of one prunes the other versions, full or not, and never its pair.
full() { # <cache> <version>: a whole full Chrome of that version in the cache
  mkdir -p "$1/$2-full/chrome-linux64"
  cp "$tmp/src/chrome-linux64/chrome" "$1/$2-full/chrome-linux64/chrome"
  chmod +x "$1/$2-full/chrome-linux64/chrome"
}
for how in "" --full; do
  c="$tmp/c13$how"
  shell "$c" "$pin"
  full "$c" "$pin"
  shell "$c" 100.0.0.1
  full "$c" 100.0.0.1
  aged "$c"/*
  args="$how" run "$c"
  check "the pin${how:+, $how}: exit 0, every other version pruned, the shell and the full Chrome of the pin kept" '[ $? = 0 ] && [ "$(ls -A "$c" | tr "\n" " ")" = "$pin $pin-full " ]'
done
args=--ful run "$tmp/c14"
check "an argument it does not know: exit 2, nothing made" '[ $? = 2 ] && [ ! -e "$tmp/c14" ]'

# A caller's own pin in the environment does not reach these runs.
PILL_CHROME_VERSION=999.0.0.1 PILL_CHROME_SHA256="$sha" run "$tmp/c8" PILL_CHROME_VERSION=120.0.0.5
check "the caller's PILL_CHROME_* left out: a version alone is still the pin" 'grep -qF "go together; using the pin ($pin)" "$tmp/err"'

# A version alone (no hash): the pin, said so.
run "$tmp/c3" PILL_CHROME_VERSION=120.0.0.5
check "a version without its sha256: the pin is used" 'grep -qF "go together; using the pin ($pin)" "$tmp/err"'
run "$tmp/c4" PILL_CHROME_VERSION='../x' PILL_CHROME_SHA256="$sha"
check "a version that is not one: exit 2" '[ $? = 2 ]'

echo "$passed passed, $failed failed"
[ "$failed" = 0 ]
