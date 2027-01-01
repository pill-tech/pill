#!/usr/bin/env bash
# Checks that a macOS tarball signed with a Developer ID is signed with it
# throughout: every program and library, outside PillNode.app (pill, pill-hub,
# cua/cua-driver, the Isolated VM's pill-vm-net, pill-vm-darwin, pill-vm-krun
# and lib/libkrun.1.dylib, and any added since) and inside it (its own copies
# of those, and any helper added since), as PillNode.app itself is.
#
#   pill/scripts/check-macos-signatures.sh <pill-v…-macos-….tar.gz>...
#   pill/scripts/check-macos-signatures.sh --app <Pill.app>
#
# With --app, the same of the desktop app and every program and library in it,
# held to Pill.app's own signature: release.yml runs it on what it signed.
#
# Read back from the packed tarball with codesign, never taken from having
# signed it. PillNode.app must verify and not be ad hoc; then each Mach-O file,
# the app's own too, in every arch a universal one holds, must verify, be
# signed by the same authority and team, have the hardened runtime, and a
# secure timestamp when PillNode.app has one. pill-vm-krun and pill-vm-darwin
# must also hold their own entitlements, each true, without which macOS starts
# them no VM, and pill-dictation-worker the one that lets it load
# sherpa-onnx's library, true, and nothing else. No other file may hold that one: with it a program loads
# anyone's. The worker is the one beside pill-hub, at the tarball's top or in
# Pill.app's Contents/MacOS: a copy of it anywhere else is any other file.
# Every file that fails is named; one is enough to fail the check.
#
# build-release.sh runs it on what it packs with a Developer ID. A stable
# release is ad hoc until sign-macos-tarballs.sh signs it, which has its own
# audit. Needs macOS (codesign, lipo) and python3. Runs under /bin/bash 3.2.
set -euo pipefail

usage() { echo "usage: check-macos-signatures.sh <macos tarball>... | --app <Pill.app>" >&2; exit 2; }
[ "$#" -ge 1 ] || usage
if [ "$1" = --app ]; then [ "$#" -eq 2 ] || usage; fi
for tool in codesign lipo python3; do
  command -v "$tool" >/dev/null 2>&1 || { echo "check-macos-signatures.sh: $tool is needed" >&2; exit 2; }
done
export COPYFILE_DISABLE=1

work="$(mktemp -d "${TMPDIR:-/tmp}/check-macos-signatures.XXXXXX")"
trap 'rm -rf "$work"' EXIT
failed=0
bad() { echo "check-macos-signatures.sh: $top: $*" >&2; failed=1; }

# Every Mach-O file, PillNode.app's too, one a line, by their first bytes
# (cafebabe is a Java class's too: there the next four are its version).
code_in() { # folder
  python3 -I - "$1" <<'PY'
import os, sys
root = sys.argv[1]
thin = {"cffaedfe", "cefaedfe", "feedfacf", "feedface", "bebafeca", "bfbafeca"}
def macho(path):
    with open(path, "rb") as f:
        head = f.read(8)
    if head[:4].hex() in ("cafebabe", "cafebabf"):
        return len(head) == 8 and 1 <= int.from_bytes(head[4:], "big") <= 32
    return head[:4].hex() in thin
def stop(err):
    raise err
found = []
for folder, _, names in os.walk(root, onerror=stop):
    for name in names:
        path = os.path.join(folder, name)
        if not os.path.islink(path) and macho(path):
            found.append(os.path.relpath(path, root))
print("\n".join(sorted(found)))
PY
}

# Who signed it: codesign's first Authority (the certificate) and the team.
signer() { sed -n -e '/^Authority=/{p;q;}' <<<"$1"; sed -n 's/^TeamIdentifier=/team /p' <<<"$1"; }

any_library=com.apple.security.cs.disable-library-validation
# What is wrong with a program's entitlements, from their plist on stdin. One
# with an entitlement of its own must hold it, true (not false, 1 or a string).
# pill-dictation-worker, whose own is $any_library, holds nothing else: any
# other would give the one program that loads a library no team signed
# something more to lose, or
# (com.apple.security.cs.allow-dyld-environment-variables) another way in. No
# other program holds that one at all, whatever its value.
# Read as a plist, never by its lines: no key is missed for how it is written,
# and none is found in a comment.
entitlements_wrong() { # <its own entitlement, or ''>
  python3 -I -c '
import plistlib, sys
own, any_library = sys.argv[1:]
try:
    data = sys.stdin.buffer.read().strip()
    got = plistlib.loads(data) if data else {}
    extra = sorted(set(got.keys()) - {own})
except Exception as err:
    print(f"has entitlements that are no plist of keys ({type(err).__name__})")
    sys.exit()
wrong = []
if own and own not in got:
    wrong.append(f"is missing the entitlement {own}")
elif own and got[own] is not True:
    wrong.append(f"holds the entitlement {own}, but not as true")
if own == any_library and extra:
    wrong.append("holds an entitlement that is not its own (" + ", ".join(extra) + ")")
elif any_library in extra:
    wrong.append(f"holds the entitlement {any_library}, which is pill-dictation-worker\x27s alone")
print("; ".join(wrong))
' "$1" "$any_library"
}
check_signature() { # name entitlement codesign's-arguments...
  local name="$1" ent="$2" info ents wrong
  shift 2
  info="$(codesign -dvv "$@" 2>&1)" || { bad "$name's signature cannot be read"; return 0; }
  if grep -q '^Signature=adhoc' <<<"$info"; then bad "$name is ad hoc signed, and $whole is not"; return 0; fi
  [ "$(signer "$info")" = "$want" ] || bad "$name is not signed as $whole is ($(signer "$info" | tr '\n' ' ')and not $(tr '\n' ' ' <<<"$want"))"
  grep -Eq '^CodeDirectory .*flags=0x[0-9a-fA-F]+\([^)]*runtime[^)]*\)' <<<"$info" || bad "$name has no hardened runtime"
  [ "$stamped" = 0 ] || grep -q '^Timestamp=' <<<"$info" || bad "$name has no secure timestamp, and $whole has one"
  ents="$(codesign -d --entitlements - --xml "$@" 2>/dev/null)" || { bad "$name's entitlements cannot be read"; return 0; }
  wrong="$(entitlements_wrong "$ent" <<<"$ents")" || wrong="has entitlements that cannot be checked"
  [ -z "$wrong" ] || bad "$name $wrong"
}

# The app the rest is held to: $whole, by its own signature.
signed_app() { # app
  local info
  codesign --verify --strict --deep "$1" || { bad "$whole does not verify"; return 1; }
  info="$(codesign -dvv "$1" 2>&1)" || { bad "$whole's signature cannot be read"; return 1; }
  if grep -q '^Signature=adhoc' <<<"$info" || ! grep -q '^Authority=' <<<"$info"; then bad "$whole is not signed with a Developer ID"; return 1; fi
  want="$(signer "$info")" stamped=0
  ! grep -q '^Timestamp=' <<<"$info" || stamped=1
}

# One Mach-O file, in every arch it holds.
check_file() { # root path-in-it the-worker's-path-in-it
  local ent archs slice
  case "/$2" in
    "/$3") ent="$any_library" ;;
    */pill-vm-krun) ent=com.apple.security.hypervisor ;;
    */pill-vm-darwin) ent=com.apple.security.virtualization ;;
    *) ent="" ;;
  esac
  codesign --verify --strict "$1/$2" || { bad "$2 does not verify"; return 0; }
  archs="$(lipo -archs "$1/$2")" && [ -n "${archs// /}" ] || { bad "$2's archs cannot be read"; return 0; }
  # codesign shows one arch's signature, this Mac's, unless told which.
  case "${archs% }" in
    *" "*) for slice in $archs; do check_signature "$2 ($slice)" "$ent" -a "$slice" "$1/$2"; done ;;
    *) check_signature "$2" "$ent" "$1/$2" ;;
  esac
}

signed_by() { tr '\n' ' ' <<<"$want" | sed 's/^Authority=//;s/ $//'; }

check_app() { # Pill.app
  local rel n=0 worker=Contents/MacOS/pill-dictation-worker
  whole="$(basename "$1")"
  top="$whole"
  signed_app "$1" || return 0
  code_in "$1" >"$work/code"
  grep -qxF "$worker" "$work/code" || bad "has no $worker"
  # fd 3, so no program in the loop reads the list for its own input.
  while IFS= read -r rel <&3; do
    [ -n "$rel" ] || continue
    n=$((n + 1))
    check_file "$1" "$rel" "$worker"
  done 3<"$work/code"
  [ "$failed" = 1 ] || echo "check-macos-signatures.sh: $top: $n programs and libraries in it, each signed as it is ($(signed_by))"
}

check_tarball() { # tarball
  local dir root app rel n=0 inside=0
  whole=PillNode.app
  top="$(basename "$1" .tar.gz)"
  dir="$(mktemp -d "$work/tarball.XXXXXX")"
  tar -xzf "$1" -C "$dir" || { bad "not a readable tarball"; return 0; }
  root="$dir/$top" app="$dir/$top/PillNode.app"
  [ -d "$app/Contents" ] || { bad "has no PillNode.app"; return 0; }
  signed_app "$app" || return 0
  code_in "$root" >"$dir/code"
  # fd 3, so no program in the loop reads the list for its own input.
  while IFS= read -r rel <&3; do
    [ -n "$rel" ] || continue
    case "$rel" in PillNode.app/*) inside=$((inside + 1)) ;; *) n=$((n + 1)) ;; esac
    check_file "$root" "$rel" pill-dictation-worker
  done 3<"$dir/code"
  [ "$n" -gt 0 ] || bad "holds no program outside PillNode.app"
  [ "$inside" -gt 0 ] || bad "holds no program in PillNode.app"
  [ "$failed" = 1 ] || echo "check-macos-signatures.sh: $top: $n programs and libraries outside PillNode.app and $inside in it, each signed as it is ($(signed_by))"
  rm -rf "$dir"
}

if [ "$1" = --app ]; then
  [ -d "$2/Contents" ] || { echo "check-macos-signatures.sh: no app at $2" >&2; exit 1; }
  check_app "$2"
  [ "$failed" = 0 ]
  exit
fi
for tarball in "$@"; do
  [ -f "$tarball" ] || { echo "check-macos-signatures.sh: no tarball at $tarball" >&2; exit 1; }
  check_tarball "$tarball"
done
[ "$failed" = 0 ]
