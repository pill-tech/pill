#!/usr/bin/env bash
# Checks that codesign takes every entitlements plist in the repo: each is
# used to sign a scratch copy of /usr/bin/true ad hoc, with the hardened
# runtime (`codesign --force --sign - --options runtime --entitlements`), and
# what is in it must read back from the signature, as a plist (python3): every
# key, with the value the file gives it, and no other. A macOS program's
# entitlements must each be true, in the file too, not false, 1 or a string.
# The iOS app's (pill/mobile/ios, signed by
# Xcode) also hold strings and arrays. codesign's own XML
# parser (AMFI) is stricter than plutil: a comment holding `--` passes
# `plutil -lint` and fails here, and only a signed (Developer ID) release
# build would otherwise ever pass these files to codesign.
#
#   pill/scripts/check-macos-entitlements.sh [--require] [<file.entitlements>...]
#
# With no files: every *.entitlements git tracks. Without codesign (not
# macOS) it says so and passes, unless --require (the release workflow's
# macOS job). Exits 1 when a file does not sign, its signature cannot be read,
# or what it holds is not what the file says.
set -euo pipefail
export LC_ALL=C
# With CDPATH set, `cd` to a relative path may go elsewhere, and prints where it went into every `$(cd … && pwd)`.
unset CDPATH

require=0
if [ "${1:-}" = --require ]; then require=1; shift; fi
if ! command -v codesign >/dev/null 2>&1; then
  if [ "$require" = 1 ]; then echo "check-macos-entitlements: codesign is macOS's, and --require" >&2; exit 1; fi
  echo "skip check-macos-entitlements: no codesign (not macOS)"
  exit 0
fi
python3 -I -c 'import plistlib' >/dev/null 2>&1 \
  || { echo "check-macos-entitlements: python3 is needed to read entitlements back from a signature" >&2; exit 1; }
files=("$@")
if [ "${#files[@]}" = 0 ]; then
  repo="$(cd "$(dirname "$0")/../.." && pwd)"
  while IFS= read -r f; do files+=("$repo/$f"); done < <(git -C "$repo" ls-files '*.entitlements')
fi
[ "${#files[@]}" -gt 0 ] || { echo "check-macos-entitlements: no entitlements files" >&2; exit 1; }

# A signed program's entitlements as XML: `-d --entitlements - --xml`, else the
# older `:-` form for a codesign without --xml: what the one that worked said,
# and nothing of the other's. Fails when both do, with codesign's own words, to
# each, in $work/read.log.
entitlements_xml() { # <program>
  local out
  if out="$(codesign -d --entitlements - --xml "$1" 2>"$work/read.log")" \
    || out="$(codesign -d --entitlements :- "$1" 2>>"$work/read.log")"; then
    printf '%s' "$out"
    return 0
  fi
  return 1
}

# How many keys a file's signature holds, from its plist on stdin; or, failing,
# what is wrong with them. Nothing at all on stdin is a signature with none.
entitlements_held() { # <file> <true: every value must be; any: what the file says>
  python3 -I -c '
import plistlib, sys
path, values = sys.argv[1:]
def die(why):
    print(why)
    sys.exit(1)
def keys_of(what, data):
    try:
        read = plistlib.loads(data)
    except Exception as err:
        die(f"{what} no plist: {type(err).__name__}")
    if not isinstance(read, dict):
        die(f"{what} no plist of keys")
    return read
# By type too: to Python, 1 is True.
def same(a, b):
    return plistlib.dumps({"v": a}) == plistlib.dumps({"v": b})
with open(path, "rb") as f:
    want = keys_of("the file is", f.read())
if not want:
    die("no keys")
wrong = [f"{k} is not true in the file" for k in want if want[k] is not True and (values == "true" or isinstance(want[k], bool))]
if wrong:
    die(", ".join(wrong))
data = sys.stdin.buffer.read().strip()
got = keys_of("signed, but what reads back is", data) if data else {}
wrong = [f"lost {k}" for k in want if k not in got]
wrong += [f"{k} reads back with another value" for k in want if k in got and not same(got[k], want[k])]
wrong += [f"{k} reads back and is not in the file" for k in got if k not in want]
if wrong:
    die("signed, but " + ", ".join(wrong))
print(len(want))
' "$1" "$2"
}

work="$(mktemp -d "${TMPDIR:-/tmp}/check-entitlements.XXXXXX")"
trap 'rm -rf "$work"' EXIT
failed=0
for f in "${files[@]}"; do
  name="$(basename "$f")"
  [ -f "$f" ] || { echo "FAIL $name: no such file ($f)"; failed=1; continue; }
  prog="$work/$name.bin"
  cp /usr/bin/true "$prog"
  if ! codesign --force --sign - --options runtime --entitlements "$f" "$prog" >"$work/sign.log" 2>&1; then
    echo "FAIL $name: codesign refuses it: $({ grep -v '^Executable=' "$work/sign.log" || true; } | tr '\n' ' ')"
    failed=1
    continue
  fi
  if ! embedded="$(entitlements_xml "$prog")"; then
    echo "FAIL $name: signed, but its entitlements cannot be read: $({ grep -v '^Executable=' "$work/read.log" || true; } | tr '\n' ' ')"
    failed=1
    continue
  fi
  # By where the file is, however it was named: a relative path too.
  abs="$(CDPATH='' cd -P "$(dirname "$f")" && pwd)/$(basename "$f")"
  case "$abs" in */pill/mobile/ios/*) values=any ;; *) values=true ;; esac
  if held="$(entitlements_held "$f" "$values" <<<"$embedded")"; then
    echo "ok   $name: codesign takes it, $held keys read back"
  else
    echo "FAIL $name: ${held:-its entitlements cannot be checked}"
    failed=1
  fi
done
[ "$failed" = 0 ]
