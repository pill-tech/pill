#!/usr/bin/env bash
# Tests of pill/scripts/check-dictation-worker.sh, offline and off macOS too,
# against a stand-in worker, `arch`, `lipo` and `curl`, and archives of a
# stand-in catalog:
#
#   - a worker that takes the pinned library alone passes, in both archs, each
#     started with --check-lib as the hub starts it;
#   - one that loads any library, follows a link, refuses the pinned one (as
#     a signed one without its entitlement would), or refuses for the loader's
#     reason and not its own, fails, in either arch;
#   - an archive that is not the catalog's, or cannot be had, one arch untried,
#     and an arch this Mac cannot run, all fail;
#   - each file is held to the archs its --arch names, no less and no more,
#     whatever the others hold and before any is started; a link is refused;
#   - a worker is started with no variable of the caller's; with --as, as that
#     user, who can read what it needs and may not become root;
#   - the real catalog names both of macOS's archives;
#   - release.yml's check-dictation-workers, its step run here, gives it every
#     worker of a release, the tarballs' and Pill.app's, each with its own archs,
#     as nobody (that no job which signs runs it: release-workflows.sh).
#
#   bash pill/scripts/tests/check-dictation-worker.sh
set -uo pipefail
here="$(cd "$(dirname "$0")/.." && pwd)"
workflow="$here/../../.github/workflows/release.yml"
tmp="$(mktemp -d "${TMPDIR:-/tmp}/pill-check-worker-test.XXXXXX")" || exit 1
[ -n "$tmp" ] || exit 1
trap 'rm -rf "$tmp"' EXIT
failed=0 passed=0
ok() { passed=$((passed + 1)); echo "ok   $1"; }
bad() { failed=$((failed + 1)); echo "FAIL $1" >&2; }
exits() { # <name> <code> <command...>
  local name="$1" want="$2" got=0; shift 2
  "$@" >"$tmp/out" 2>"$tmp/err" || got=$?
  if [ "$got" = "$want" ]; then ok "$name"; else bad "$name: exit $got, not $want ($(tail -n 5 "$tmp/err" | tr '\n' ' '))"; fi
}
has() { # <name> <file> <text>
  if grep -qF -- "$3" "$2"; then ok "$1"; else bad "$1: '$3' not in $(basename "$2"): $(tail -n 5 "$2" | tr '\n' ' ')"; fi
}
is() { # <name> <got> <want>
  if [ "$2" = "$3" ]; then ok "$1"; else bad "$1: '$2', not '$3'"; fi
}
sha() { if command -v sha256sum >/dev/null 2>&1; then sha256sum "$1" | cut -d' ' -f1; else shasum -a 256 "$1" | cut -d' ' -f1; fi; }

# ------------------------------------------------------------- stand-ins
fake="$tmp/fake"
mkdir -p "$fake"
export CALLS="$tmp/calls" FAKE_WEB="$tmp/web"
# What starts a worker clears its environment, so arch and the worker know this
# test's folder by its path, and how to go wrong by a file in it.
cat >"$fake/arch" <<FAKE
#!/bin/bash
tmp="$tmp"
FAKE
cat >>"$fake/arch" <<'FAKE'
echo "arch $*" >>"$tmp/calls"
[ "${FAKE_NO_ARCH:-}" != "$1" ] || { echo "arch: posix_spawnp: Bad CPU type in executable" >&2; exit 1; }
# What a program is started with, but for what bash itself sets.
[ "$2" = /usr/bin/true ] || ls -i "$2" >>"$tmp/ran"
[ "$2" = /usr/bin/true ] || /usr/bin/env | sed 's/=.*//' | grep -vx 'PWD\|OLDPWD\|SHLVL\|_' >>"$tmp/variables"
export FAKE_SLICE="${1#-}"; shift
exec "$@"
FAKE
wrong() { printf 'FAKE_HOW=%s FAKE_IN=%s\n' "${1:-}" "${2:-}" >"$tmp/how"; } # [how] [the arch it is so in]
wrong
printf '#!/bin/bash\n[ "$1 $#" = "-archs 2" ] || exit 1\nsed -n "s/^# archs //p" "$2"\n' >"$fake/lipo"
cat >"$fake/curl" <<'FAKE'
#!/bin/bash
echo "curl $*" >>"$CALLS"
while [ "$#" -gt 1 ]; do [ "$1" != -o ] || out="$2"; shift; done
cp "$FAKE_WEB/$(basename "$1")" "$out"
FAKE
chmod 755 "$fake"/*
# The worker, wrong in one way (FAKE_HOW), in one arch alone if FAKE_IN names it.
worker() { # <file> <archs>
  cat >"$1" <<FAKE
#!/bin/bash
# archs $2
. "$tmp/how"
FAKE
  cat >>"$1" <<'FAKE'
[ "$1 $2 $#" = "dictation-worker --check-lib 3" ] || exit 2
how="${FAKE_HOW:-}"; [ "${FAKE_IN:-$FAKE_SLICE}" = "$FAKE_SLICE" ] || how=""
no() { printf '{"error":"%s","ok":false}\n' "$1"; exit 1; }
[ "$how" != anything ] || { echo '{"ok":true,"version":"2.0.3"}'; exit 0; }
[ "$how" != unentitled ] || no "$3 could not be loaded: code signature not valid for use in process: different Team IDs"
[ "$how" != crashes ] || kill -SEGV $$
if [ -L "$3" ] && [ "$how" != follows ]; then no "$3 is a link, not the file itself: it is not loaded"; fi
for f in "$(dirname "$3")/libonnxruntime.dylib" "$3"; do
  [ "$how" != c-api-alone ] || [ "$f" = "$3" ] || continue
  if [ "$(cat "$f")" != "$FAKE_SLICE's $(basename "$f")" ]; then
    [ "$how" != loader ] || no "$f could not be loaded: malformed"
    no "$f is not the file this program is pinned to (its SHA-256 is 0): it is not loaded"
  fi
done
echo '{"ok":true,"version":"2.0.3"}'
FAKE
  chmod 755 "$1"
}
worker "$tmp/universal" "x86_64 arm64"
worker "$tmp/intel" x86_64
worker "$tmp/apple" arm64
worker "$tmp/other" "x86_64 arm64 ppc"

# A checkout of the script beside a catalog of these archives.
mkdir -p "$tmp/pill/scripts" "$tmp/pill/crates/proto/src" "$FAKE_WEB"
cp "$here/check-dictation-worker.sh" "$tmp/pill/scripts/"
sums=()
for a in "x86_64 osx-x64-lib" "arm64 osx-arm64-lib"; do
  read -r slice flavor <<<"$a"
  lib="$tmp/make/sherpa-onnx-v2.0.3-$flavor/lib"
  mkdir -p "$lib"
  for f in libonnxruntime.dylib libsherpa-onnx-c-api.dylib libsherpa-onnx-cxx-api.dylib; do printf "%s" "$slice's $f" >"$lib/$f"; done
  # Open to all to write, which what is made of it must not be.
  chmod 666 "$lib"/*
  # Named as theirs, which tar tells by its bytes.
  tar -C "$tmp/make" -czf "$FAKE_WEB/sherpa-onnx-v2.0.3-$flavor.tar.bz2" "sherpa-onnx-v2.0.3-$flavor"
  sums+=("$(sha "$FAKE_WEB/sherpa-onnx-v2.0.3-$flavor.tar.bz2")")
done
catalog="$tmp/pill/crates/proto/src/dictation.rs"
cat >"$catalog" <<FAKE
pub fn runner_catalog() -> Vec<RunnerArchive> {
    const SHERPA: &str = "https://github.com/k2-fsa/sherpa-onnx/releases/download/v1.0.0";
}
pub fn resident_runner_catalog() -> Vec<RunnerArchive> {
    const SHERPA: &str = "https://github.com/k2-fsa/sherpa-onnx/releases/download/v2.0.3";
        lib("linux", "x86_64", "linux-x64-lib", "so", "${sums[1]}", 9),
        lib("macos", "x86_64", "osx-x64-lib", "dylib", "${sums[0]}", 9),
        lib("macos", "aarch64", "osx-arm64-lib", "dylib", "${sums[1]}", 9),
}
FAKE
check() { : >"$CALLS"; mkdir -p "$tmp/work"; env PATH="$fake:$PATH" TMPDIR="$tmp/work" "$BASH" "$tmp/pill/scripts/check-dictation-worker.sh" "$@"; }

# ------------------------------------------------------------------ tests
exits "bash -n" 0 "$BASH" -n "$here/check-dictation-worker.sh"
started() { grep -c '^arch .* dictation-worker --check-lib ' "$CALLS"; }
rm -f "$tmp/variables"
export R2_SECRET_ACCESS_KEY=canary ACTIONS_RUNTIME_TOKEN=canary
exits "a universal worker that takes the pinned library alone" 0 check --arch universal "$tmp/universal"
unset R2_SECRET_ACCESS_KEY ACTIONS_RUNTIME_TOKEN
for slice in x86_64 arm64; do
  has "  ... $slice" "$tmp/out" "$tmp/universal ($slice) loads the pinned library, and no altered or linked one"
  is "  ... started as the hub starts it, on each library" "$(grep -c "^arch -$slice /.*/pill-dictation-worker dictation-worker --check-lib /.*/$slice/[a-z-]*/libsherpa-onnx-c-api.dylib\$" "$CALLS")" 4
done
is "  ... with no variable of the caller's, a secret or any other" "$([ -e "$tmp/variables" ] && cat "$tmp/variables")" ""
is "  ... each archive downloaded once" "$(grep '^curl' "$CALLS" | grep -o '[^/ ]*[.]tar[.]bz2$' | sort | tr '\n' ' ')" "sherpa-onnx-v2.0.3-osx-arm64-lib.tar.bz2 sherpa-onnx-v2.0.3-osx-x64-lib.tar.bz2 "
is "  ... nothing left behind" "$(ls -A "$tmp/work")" ""
all=(--arch aarch64 "$tmp/apple" --arch x86_64 "$tmp/intel" --arch universal "$tmp/universal" "$tmp/universal")
rm -f "$tmp/ran"
exits "one of each, and another universal one" 0 check "${all[@]}"
# macOS may kill a program written over one that has run: four files, not one
# used four times, each started from its own path for every arch and library.
is "  ... each run from a file of its own, no other's before it" "$(sort "$tmp/ran" | uniq -c | awk '{ print $1 }' | sort -n | tr '\n' ' ')" "4 4 8 8 "
is "  ... by its path" "$(awk '{ print $2 }' "$tmp/ran" | sort -u | grep -c '/pill-dictation-worker$')" 4
is "  ... and by its inode" "$(awk '{ print $1 }' "$tmp/ran" | sort -u | grep -c .)" 4
is "  ... each tried in every arch it holds" "$(started)" 24
is "  ... each archive downloaded once for them all" "$(grep -c '^curl' "$CALLS")" 2
for slice in x86_64 arm64; do
  for c in "anything|did not refuse other-c-api's library" "follows|did not refuse linked's library" "c-api-alone|did not refuse other-ort's library" \
    "unentitled|does not load the pinned library: exit 1" "crashes|does not load the pinned library" "loader|refused other-c-api's library, but not for its own check"; do
    wrong "${c%%|*}" "$slice"
    exits "a worker that fails in $slice alone: ${c%%|*}" 1 check --arch universal "$tmp/universal"
    has "  ... saying so" "$tmp/err" "$tmp/universal ($slice) ${c#*|}"
  done
done
wrong
for c in "x86_64 intel x86_64 osx-x64-lib" "aarch64 apple arm64 osx-arm64-lib"; do
  read -r a w slice flavor <<<"$c"
  exits "--arch $a: one of that arch alone" 0 check --arch "$a" "$tmp/$w"
  has "  ... tried" "$tmp/out" "$tmp/$w ($slice) loads the pinned library, and no altered or linked one"
  is "  ... that arch's archive alone downloaded" "$(grep '^curl' "$CALLS" | grep -o '[^/ ]*[.]tar[.]bz2$')" "sherpa-onnx-v2.0.3-$flavor.tar.bz2"
done
# Each file is held to its own archs, whatever the others hold, before any starts.
for c in "aarch64|intel|x86_64|arm64" "x86_64|apple|arm64|x86_64" "aarch64|universal|arm64 x86_64|arm64" "x86_64|universal|arm64 x86_64|x86_64" \
  "universal|apple|arm64|arm64 x86_64" "universal|intel|x86_64|arm64 x86_64" "universal|other|arm64 ppc x86_64|arm64 x86_64"; do
  IFS='|' read -r a w held must <<<"$c"
  exits "--arch $a: one that holds $held, beside others that are right" 1 check "${all[@]}" --arch "$a" "$tmp/$w"
  has "  ... named" "$tmp/err" "$tmp/$w holds $held, and must hold $must, no less and no more"
  is "  ... and no worker started, in any arch" "$(started)" 0
done
ln -s universal "$tmp/link"
exits "a link to a worker" 1 check --arch universal "$tmp/link"
has "  ... says so" "$tmp/err" "$tmp/link is a link, not the program itself"
exits "a worker with no --arch before it" 2 check "$tmp/universal"
exits "--arch with no arch" 2 check --arch
exits "--arch with one it does not know" 2 check --arch ppc "$tmp/universal"
exits "--arch with no worker" 2 check --arch x86_64
exits "--arch with no worker, after one that has" 2 check --arch aarch64 "$tmp/apple" --arch x86_64
is "  ... and none is started" "$(started)" 0
exits "--arch with no worker, before one that has" 2 check --arch aarch64 --arch x86_64 "$tmp/intel"

# --as: through sudo, as a user who may not become root.
cat >"$fake/sudo" <<'FAKE'
#!/bin/bash
echo "sudo $*" >>"$CALLS"
[ "$1" = -n ] || exit 1
[ "$2" = -H ] || exit 0 # softwareupdate
[ "$3" = -u ] || exit 1
who="$4"; shift 4
[ "$who" != missing ] || { echo "sudo: unknown user missing" >&2; exit 1; }
if [ "$1" = sudo ]; then [ "$who" = admin ]; exit; fi
# What it is pointed at must be open to it: every folder and file, but for the
# caller's own notes, and no folder to write in.
for last; do :; done
case "$last" in
  /*.dylib)
    box="$(dirname "$(dirname "$(dirname "$last")")")"
    find "$box" ! -type l \( ! -perm -o=r -o -type d ! -perm -o=x -o -perm -o=w -o -perm -g=w \) ! -name err ! -name archive.tar.bz2 >>"$CALLS.closed" ;;
esac
exec "$@"
FAKE
chmod 755 "$fake/sudo"
apart() { # <calls>: every worker started was started as nobody, with no variable
  is "  ... every worker as nobody, with an empty environment" \
    "$(sed -n 's|^sudo -n -H -u nobody /usr/bin/env -i [^ ]*/arch \(-.* dictation-worker --check-lib .*\)|\1|p' "$CALLS")" "$(sed -n 's|^arch \(-.* dictation-worker --check-lib .*\)|\1|p' "$CALLS")"
  is "  ... each start of them" "$(started)" "$1"
  is "  ... all it needs open to nobody, and none of it nobody's to change" "$(cat "$CALLS.closed" 2>/dev/null)" ""
}
with_umask() { (umask "$1"; shift; check "$@"); }
for mask in 000 077; do
  exits "--as nobody, umask $mask" 0 with_umask "$mask" --as nobody "${all[@]}"
  apart 24
done
# (Its own folder alone: another run may have one there.)
box="$(sed -n 's|^arch .* --check-lib \(/tmp/check-dictation-worker[.][^/]*\)/.*|\1|p' "$CALLS" | sort -u)"
is "  ... from one folder of its own" "$(grep -c . <<<"$box")" 1
[ -n "$box" ] && [ ! -e "$box" ] && ok "  ... nothing left behind" || bad "  ... nothing left behind: $box"
exits "--as a user who may become root" 1 check --as admin "${all[@]}"
has "  ... says so" "$tmp/err" "admin may become root: nothing is run as it"
is "  ... and none is started" "$(started)" 0
exits "--as a user there is not" 2 check --as missing "${all[@]}"
is "  ... and none is started" "$(started)" 0
exits "--as root" 2 check --as root "${all[@]}"
exits "--as with no user" 2 check --as
export FAKE_NO_ARCH=-x86_64
exits "a Mac without Rosetta" 1 check --arch universal "$tmp/universal"
unset FAKE_NO_ARCH
has "  ... says what it needs" "$tmp/err" "softwareupdate --install-rosetta"
exits "no worker" 1 check --arch universal "$tmp/none"
exits "no argument" 2 check

# release.yml's own step, on a release's files.
awk -v s="      - name: Each takes the pinned library alone" '$0 == s { f = 1; next } f && /^      - |^  [^ ]/ { exit } f && /^        run: \|$/ { r = 1; next } r { sub(/^          /, ""); print }' "$workflow" >"$tmp/step.sh"
[ -s "$tmp/step.sh" ] && ok "release.yml: its step is found" || bad "release.yml: no step runs it"
release() { # [unbuilt | <aarch64 | x86_64 | universal | app> <archs>]: a release's macOS files, one worker of other archs than it should
  local a t held
  rm -rf "$tmp/runner" "$tmp/pack"
  mkdir -p "$tmp/runner/dist" "$tmp/pack/Pill.app/Contents/MacOS"
  for a in aarch64:arm64 x86_64:x86_64 "universal:x86_64 arm64"; do
    t="pill-v1.2.3-macos-${a%%:*}"
    mkdir -p "$tmp/pack/$t"
    echo hub >"$tmp/pack/$t/pill-hub"
    held="${a#*:}"; [ "${1:-}" != "${a%%:*}" ] || held="$2"
    [ "${1:-}" = unbuilt ] || worker "$tmp/pack/$t/pill-dictation-worker" "$held"
    tar -C "$tmp/pack" -czf "$tmp/runner/dist/$t.tar.gz" "$t"
  done
  if [ "${1:-}" = unbuilt ]; then printf '#!/bin/sh\nexit 1\n' >"$tmp/pack/Pill.app/Contents/MacOS/pill-dictation-worker"
  else
    held="x86_64 arm64"; [ "${1:-}" != app ] || held="$2"
    worker "$tmp/pack/Pill.app/Contents/MacOS/pill-dictation-worker" "$held"
  fi
  tar -C "$tmp/pack" -czf "$tmp/runner/dist/pill-desktop-v1.2.3-macos-universal.tar.gz" Pill.app
}
step() { # <dry run> [VAR=value...]
  local dry="$1"; shift
  : >"$CALLS"
  (cd "$tmp" && env PATH="$fake:$PATH" RUNNER_TEMP="$tmp/runner" VERSION=1.2.3 DRY_RUN="$dry" "$@" "$BASH" -e "$tmp/step.sh")
}
for dry in false true; do
  release
  exits "release.yml: every worker of a release (dry run: $dry)" 0 step "$dry"
  is "  ... the tarballs' and Pill.app's, each arch it holds" "$(sed -n "s|^check-dictation-worker.sh: $tmp/runner/worker/\(.*\)/pill-dictation-worker (\(.*\)) loads .*|\1 \2|p" "$tmp/out" | tr '\n' ',')" \
    "aarch64 arm64,x86_64 x86_64,universal arm64,universal x86_64,app arm64,app x86_64,"
  apart 24
  if grep '^sudo' "$CALLS" | grep -qv '^sudo -n '; then bad "  ... sudo never asks for a password"; else ok "  ... sudo never asks for a password"; fi
  wrong anything
  exits "release.yml: one that loads any library (dry run: $dry)" 1 step "$dry"
  wrong
  # Thin where it should not be, or another arch's: no other file makes up for it.
  for c in "app|arm64" "app|x86_64" "universal|arm64" "universal|x86_64" "aarch64|x86_64" "x86_64|arm64" "aarch64|x86_64 arm64"; do
    release "${c%%|*}" "${c#*|}"
    exits "release.yml: $([ "${c%%|*}" = app ] && echo Pill.app || echo "the ${c%%|*} tarball")'s worker holds ${c#*|} (dry run: $dry)" 1 step "$dry"
    has "  ... named" "$tmp/err" "/worker/${c%%|*}/pill-dictation-worker holds "
    is "  ... and none is started" "$(started)" 0
  done
done
release unbuilt
# (GNU tar's code for it is 2, macOS's 1.)
no_worker() { step false || return 1; }
exits "release.yml: a release with no worker" 1 no_worker
has "  ... names it" "$tmp/err" "pill-dictation-worker: Not found in archive"
exits "  ... a dry run that built none" 0 step true
has "  ... says so" "$tmp/out" "::warning::pill-dictation-worker is not built; it is not checked"

mv "$FAKE_WEB" "$FAKE_WEB.held"
exits "an archive that cannot be had" 1 check --arch universal "$tmp/universal"
has "  ... names it" "$tmp/err" "sherpa-onnx-v2.0.3-osx-arm64-lib.tar.bz2 could not be downloaded"
mv "$FAKE_WEB.held" "$FAKE_WEB"
printf 'x' >>"$FAKE_WEB/sherpa-onnx-v2.0.3-osx-arm64-lib.tar.bz2"
exits "an archive that is not the catalog's" 1 check --arch universal "$tmp/universal"
has "  ... names it" "$tmp/err" "sherpa-onnx-v2.0.3-osx-arm64-lib.tar.bz2 is not the catalog's"
: >"$catalog"
exits "a catalog it cannot read" 1 check --arch universal "$tmp/universal"

# The real catalog, read by the real script; nothing is downloaded.
: >"$CALLS"
rm -rf "$FAKE_WEB"
for w in x86_64:intel aarch64:apple; do exits "the real catalog: ${w#*:}" 1 env PATH="$fake:$PATH" "$BASH" "$here/check-dictation-worker.sh" --arch "${w%%:*}" "$tmp/${w#*:}"; done
is "  ... both of macOS's archives" "$(grep -o 'https://github[^ ]*' "$CALLS" | sed 's/v[0-9.]*[0-9]/V/g' | tr '\n' ' ')" \
  "https://github.com/k2-fsa/sherpa-onnx/releases/download/V/sherpa-onnx-V-osx-x64-shared-no-tts-lib.tar.bz2 https://github.com/k2-fsa/sherpa-onnx/releases/download/V/sherpa-onnx-V-osx-arm64-shared-no-tts-lib.tar.bz2 "

[ "$failed" = 0 ] || cat "$tmp/err" >&2

echo "check-dictation-worker: $passed passed, $failed failed"
[ "$failed" = 0 ]
