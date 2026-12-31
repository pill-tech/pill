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
#   - the real catalog names both of macOS's archives;
#   - release.yml runs it on the built worker, and on each signed one before
#     anything takes them.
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
cat >"$fake/arch" <<'FAKE'
#!/bin/bash
echo "arch $*" >>"$CALLS"
[ "${FAKE_NO_ARCH:-}" != "$1" ] || { echo "arch: posix_spawnp: Bad CPU type in executable" >&2; exit 1; }
export FAKE_SLICE="${1#-}"; shift
exec "$@"
FAKE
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
exits "a worker that takes the pinned library alone" 0 check "$tmp/universal"
for slice in x86_64 arm64; do
  has "  ... $slice" "$tmp/out" "($slice) loads the pinned library, and no altered or linked one"
  is "  ... started as the hub starts it, on each library" "$(grep -c "^arch -$slice $tmp/universal dictation-worker --check-lib /.*/$slice/[a-z-]*/libsherpa-onnx-c-api.dylib\$" "$CALLS")" 4
done
is "  ... each archive downloaded once" "$(grep '^curl' "$CALLS" | grep -o 'https://github[^ ]*' | tr '\n' ' ')" \
  "https://github.com/k2-fsa/sherpa-onnx/releases/download/v2.0.3/sherpa-onnx-v2.0.3-osx-x64-lib.tar.bz2 https://github.com/k2-fsa/sherpa-onnx/releases/download/v2.0.3/sherpa-onnx-v2.0.3-osx-arm64-lib.tar.bz2 "
is "  ... nothing left behind" "$(ls -A "$tmp/work")" ""
exits "one of each arch" 0 check "$tmp/intel" "$tmp/apple"
for slice in x86_64 arm64; do
  for c in "anything|did not refuse other-c-api's library" "follows|did not refuse linked's library" "c-api-alone|did not refuse other-ort's library" \
    "unentitled|does not load the pinned library: exit 1" "crashes|does not load the pinned library" "loader|refused other-c-api's library, but not for its own check"; do
    exits "a worker that fails in $slice alone: ${c%%|*}" 1 env FAKE_HOW="${c%%|*}" FAKE_IN="$slice" CALLS="$CALLS" PATH="$fake:$PATH" "$BASH" "$tmp/pill/scripts/check-dictation-worker.sh" "$tmp/universal"
    has "  ... saying so" "$tmp/err" "$tmp/universal ($slice) ${c#*|}"
  done
done
exits "one arch alone" 1 check "$tmp/apple"
has "  ... names the other" "$tmp/err" "none of the programs given holds x86_64"
exits "an arch nothing is pinned for" 1 check "$tmp/other"
has "  ... names it" "$tmp/err" "holds ppc"
export FAKE_NO_ARCH=-x86_64
exits "a Mac without Rosetta" 1 check "$tmp/universal"
unset FAKE_NO_ARCH
has "  ... says what it needs" "$tmp/err" "softwareupdate --install-rosetta"
exits "no worker" 1 check "$tmp/none"
exits "no argument" 2 check
mv "$FAKE_WEB" "$FAKE_WEB.held"
exits "an archive that cannot be had" 1 check "$tmp/universal"
has "  ... names it" "$tmp/err" "sherpa-onnx-v2.0.3-osx-x64-lib.tar.bz2 could not be downloaded"
mv "$FAKE_WEB.held" "$FAKE_WEB"
printf 'x' >>"$FAKE_WEB/sherpa-onnx-v2.0.3-osx-arm64-lib.tar.bz2"
exits "an archive that is not the catalog's" 1 check "$tmp/universal"
has "  ... names it" "$tmp/err" "sherpa-onnx-v2.0.3-osx-arm64-lib.tar.bz2 is not the catalog's"
: >"$catalog"
exits "a catalog it cannot read" 1 check "$tmp/universal"

# The real catalog, read by the real script; nothing is downloaded.
: >"$CALLS"
rm -rf "$FAKE_WEB"
for w in intel apple; do exits "the real catalog: $w" 1 env PATH="$fake:$PATH" "$BASH" "$here/check-dictation-worker.sh" "$tmp/$w"; done
is "  ... both of macOS's archives" "$(grep -o 'https://github[^ ]*' "$CALLS" | sed 's/v[0-9.]*[0-9]/V/g' | tr '\n' ' ')" \
  "https://github.com/k2-fsa/sherpa-onnx/releases/download/V/sherpa-onnx-V-osx-x64-shared-no-tts-lib.tar.bz2 https://github.com/k2-fsa/sherpa-onnx/releases/download/V/sherpa-onnx-V-osx-arm64-shared-no-tts-lib.tar.bz2 "

# release.yml: where it runs, and on what.
exits "release.yml: on the built worker, and on every signed one before it is taken" 0 python3 -I - "$workflow" <<'PY'
import re, sys
text = open(sys.argv[1], encoding="utf-8").read()
def steps(job):
    body = re.search(rf"^  {job}:\n(.*?)(?=^  [a-z]|\Z)", text, re.M | re.S).group(1)
    return re.split(r"^      - ", body, flags=re.M)[1:]
def at(found, what):
    where = [i for i, step in enumerate(found) if what in "\n".join(l for l in step.splitlines() if not l.lstrip().startswith("#"))]
    assert len(where) == 1, (what, where)
    return where[0]
run = "bash pill/scripts/check-dictation-worker.sh "
tarballs = steps("sign-macos-tarballs")
i = at(tarballs, run)
assert at(tarballs, "bash pill/scripts/sign-macos-tarballs.sh") < i < at(tarballs, "name: signed-macos-tarballs")
assert "for arch in aarch64 x86_64 universal; do" in tarballs[i] and "/signed/pill-v$VERSION-macos-$arch.tar.gz" in tarballs[i]
assert "secrets." not in tarballs[i] and "\n        if:" not in tarballs[i]
desktop = steps("desktop")
built, signed = at(desktop, run + '"$worker"'), at(desktop, run + '"pill/desktop/')
sign = at(desktop, "- name: Sign, notarize"[2:])
assert built < sign < signed < at(desktop, "name: desktop-${{ matrix.key }}")
assert "\n        if: runner.os == 'macOS'\n" in desktop[built], "a dry run's too"
assert "\n        if: runner.os == 'macOS' && needs.prepare.outputs.dry_run != 'true'\n" in desktop[signed]
assert "/bundle/macos/Pill.app/Contents/MacOS/pill-dictation-worker" in desktop[signed]
assert "secrets." not in desktop[built] + desktop[signed]
# The signed app's own audit, before it is sent to Apple.
step = desktop[sign]
assert 0 < step.index('bash pill/scripts/check-macos-signatures.sh --app "$app"') < step.index('notarize "$RUNNER_TEMP/Pill.zip"')
PY
[ "$failed" = 0 ] || cat "$tmp/err" >&2

echo "check-dictation-worker: $passed passed, $failed failed"
[ "$failed" = 0 ]
