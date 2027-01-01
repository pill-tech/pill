#!/usr/bin/env bash
# Signs pill's macOS programs with a stable identifier, so what macOS's
# privacy settings granted one build (Full Disk Access, Removable Volumes for
# a node reading a disk under /Volumes) holds for the next.
#
#   pill/scripts/macos-sign.sh <program>...
#
# Each program is signed as `dev.pill.<name>` (`pill-node` → `dev.pill.node`,
# `pill` → `dev.pill.cli`; the prefix is PILL_MACOS_SIGN_PREFIX), with the
# identity PILL_MACOS_SIGN_IDENTITY: a Developer ID ("Developer ID
# Application: …", or its SHA-1) keeps a grant across builds; unset or `-`,
# the signature is ad hoc, which is the same bytes on every build of the same
# source (a release rebuilt to prove its bytes matches) but which macOS ties
# to the build. With an identity, the hardened runtime is on, as
# notarization needs; PILL_MACOS_SIGN_KEYCHAIN names the keychain it is in
# and PILL_MACOS_SIGN_TIMESTAMP=1 asks Apple for a secure timestamp.
#
# The hardened runtime denies the resources it gates by entitlement (Apple
# Events, Calendars, Contacts, the microphone, the camera, location, Photos)
# to a program without that entitlement, before macOS ever asks the user;
# Full Disk Access and Removable Volumes are granted apart from these. So
# with an identity, `pill-node` is signed with
# pill/crates/node/pill-node.entitlements (Apple Events, Calendars, Contacts,
# the microphone), and the signature is read back as a plist (python3): it
# must hold every key in that file, each true, and nothing more. The Isolated
# VM's pill-vm-krun and pill-vm-darwin are signed with theirs (hypervisor,
# virtualization: beside their sources in pill/crates/node/vm/) the same way.
# pill-dictation-worker is signed with
# pill/crates/dictation-worker/pill-dictation-worker.entitlements: it alone
# may load a library another team signed, or nobody
# (com.apple.security.cs.disable-library-validation), and any other program
# signed with a plist that has that key is refused, PillNode.app too, and
# pill-hub above all, which holds the member's keys. PILL_MACOS_SIGN_ENTITLEMENTS names another plist for every
# program signed, or `none` for no entitlements at all. Ad hoc, no program
# gets entitlements (and no hardened runtime), so its bytes stay the same.
#
# Cua Driver (cua-driver, bundled from trycua/cua:
# pill/packaging/cua-driver.json) comes Developer ID signed by Cua, with the
# hardened runtime. With an identity it is re-signed as Pill's
# (dev.pill.cua-driver) with pill/packaging/cua-driver.entitlements, so Pill.app's nested code is all
# one team's before the app is signed and notarized. That plist holds
# exactly the two keys upstream signs cua-driver with (codesign -d
# --entitlements on its release binary):
# com.apple.security.automation.apple-events, without which the hardened
# runtime denies it Apple Events (driving apps by AppleScript), and
# com.apple.security.device.screen-capture, kept to match upstream: it is
# not one of Apple's documented keys and grants nothing itself. Screen
# Recording and Accessibility are TCC grants to the responsible app,
# Pill.app, which cua-driver inherits running embedded as its child. The
# plist has no comments: codesign's XML parser refuses one holding `--`
# (pill/scripts/check-macos-entitlements.sh checks every plist signs). Ad hoc, Cua's own
# signature is kept, verified, never replaced by an ad hoc one: the same
# bytes on every build, and still a Developer ID signature.
#
#   pill/scripts/macos-sign.sh --cua-in <Pill.app>
#
# signs Pill.app's Contents/Helpers/cua-driver (where the desktop app
# carries it: tauri.macos.conf.json), and fails when it is missing: a release's app always carries Cua Driver.
#
#   pill/scripts/macos-sign.sh --node-app <PillNode.app>
#
# signs PillNode.app (pill/scripts/make-macos-node-app.sh) inside out: Cua
# Driver in Contents/Helpers (--cua-in), pill-shim in Contents/MacOS, then
# the bundle itself as dev.pill.node, which signs Contents/MacOS/pill-node as
# its executable with the Info.plist bound in. With an identity the bundle
# gets pill/crates/node/pill-node.entitlements (Apple Events above all: the
# hardened runtime denies them to a program without it, before macOS ever
# asks), read back from the signature the same way. libkrun and the Isolated
# VM's programs are signed again as the team's with an identity (each VM program with its
# own entitlements, read back the same way); ad hoc they keep what their builds
# gave them, and only one that came unsigned is signed. Ends with codesign --verify --strict
# --deep.
#
#   pill/scripts/macos-sign.sh --vm-helpers <folder>
#
# signs the Isolated VM's programs that are loose in a folder, outside any
# app (<folder>/pill-vm-net, pill-vm-darwin, pill-vm-krun, and the libkrun it
# loads, <folder>/lib/libkrun.1.dylib; one that is not there is passed over),
# each program with its own entitlements. The identity is
# PILL_VM_SIGN_IDENTITY, else PILL_MACOS_SIGN_IDENTITY, with the hardened
# runtime. A secure timestamp is asked for as for every other program, by
# PILL_MACOS_SIGN_TIMESTAMP=1, unless PILL_VM_SIGN_TIMESTAMP says otherwise for
# these alone (none: no timestamp; anything else: one). Ad hoc, each keeps what
# its build gave it, the same bytes on every build.
set -euo pipefail

[ "$#" -ge 1 ] || { echo "usage: macos-sign.sh <program>... | --cua-in <app> | --node-app <PillNode.app> | --vm-helpers <folder>" >&2; exit 2; }
command -v codesign >/dev/null 2>&1 || { echo "macos-sign.sh: codesign is macOS's; nothing signed" >&2; exit 2; }

# Library validation is given up by the one program that holds nothing: any
# other is refused a plist that would have it do so, whatever value it gives.
# Read as a plist, never by its text: the key is not missed for how it is
# written (&#110; for an n), nor found in a comment. One that cannot be read
# is refused. Needs python3: after can_read_back.
only_the_worker() { # <program or app> <plist>
  [ "$(basename "${1%.exe}")" != pill-dictation-worker ] || return 0
  python3 -I -c '
import plistlib, sys
name, plist = sys.argv[1:]
def die(why):
    sys.exit(f"macos-sign.sh: {name} is not signed with {plist}: {why}")
try:
    with open(plist, "rb") as f:
        keys = plistlib.load(f)
except Exception as err:
    die(f"it is no plist: {type(err).__name__}")
if not isinstance(keys, dict):
    die("it is no plist of keys")
if "com.apple.security.cs.disable-library-validation" in keys:
    die("only pill-dictation-worker may do without library validation")
' "$1" "$2"
}

# A signed program's or app's entitlements as XML: `-d --entitlements - --xml`,
# else the older `:-` form for a codesign without --xml. When both fail it
# says why, with codesign's own words, and fails.
entitlements_xml() { # <program or app>
  local errf out why
  errf="$(mktemp "${TMPDIR:-/tmp}/macos-sign.XXXXXX")"
  if out="$(codesign -d --entitlements - --xml "$1" 2>"$errf")" \
    || out="$(codesign -d --entitlements :- "$1" 2>"$errf")"; then
    rm -f "$errf"
    printf '%s' "$out"
    return 0
  fi
  why="$({ grep -v '^Executable=' "$errf" || true; } | tr '\n' ' ')"
  rm -f "$errf"
  echo "macos-sign.sh: failed to read entitlements from $1: ${why:-codesign gave no reason}" >&2
  return 1
}

# What reads a signature back must be there before anything is signed.
can_read_back() {
  python3 -I -c 'import plistlib' >/dev/null 2>&1 \
    || { echo "macos-sign.sh: python3 is needed to read entitlements back from a signature; nothing signed" >&2; return 1; }
}

# Checks a signature holds what its plist asks for: every key, each true (not
# false, 1 or a string), and no other. Says each thing wrong, or how many keys
# it holds. No output at all from codesign is a signature with none.
entitlements_held() { # <program or app> <plist>
  local embedded
  embedded="$(entitlements_xml "$1")" || return 1
  python3 -I -c '
import plistlib, sys
name, plist = sys.argv[1:]
def die(*lines):
    for line in lines:
        print(f"macos-sign.sh: {line}", file=sys.stderr)
    sys.exit(1)
def keys_of(what, data):
    try:
        read = plistlib.loads(data)
    except Exception as err:
        die(f"{what} are no plist: {type(err).__name__}")
    if not isinstance(read, dict):
        die(f"{what} are no plist of keys")
    return read
with open(plist, "rb") as f:
    want = keys_of(f"the entitlements in {plist}", f.read())
data = sys.stdin.buffer.read().strip()
got = keys_of(f"the entitlements read back from {name}", data) if data else {}
wrong = [f"{name} is missing the entitlement {k} (from {plist})" for k in want if k not in got]
wrong += [f"{name} has the entitlement {k}, but it is not true (from {plist})" for k in want if k in got and got[k] is not True]
wrong += [f"{name} has the entitlement {k}, which is not in {plist}" for k in got if k not in want]
if wrong:
    die(*wrong)
print(len(want))
' "$1" "$2" <<<"$embedded"
}

if [ "$1" = --node-app ]; then
  [ "$#" -eq 2 ] || { echo "usage: macos-sign.sh --node-app <PillNode.app>" >&2; exit 2; }
  app="$2"
  [ -d "$app/Contents" ] || { echo "macos-sign.sh: $app is not an app bundle" >&2; exit 1; }
  [ -f "$app/Contents/MacOS/pill-node" ] || { echo "macos-sign.sh: $app has no Contents/MacOS/pill-node (pill/scripts/make-macos-node-app.sh)" >&2; exit 1; }
  grep -q '<string>dev.pill.node</string>' "$app/Contents/Info.plist" 2>/dev/null \
    || { echo "macos-sign.sh: $app's Info.plist is not PillNode.app's (dev.pill.node)" >&2; exit 1; }
  # With an identity, Cua Driver and the app each have entitlements to read
  # back, unless told to have none; the Isolated VM's programs have theirs
  # whenever they are signed.
  reads_back=0
  if [ "${PILL_MACOS_SIGN_IDENTITY:--}" != "-" ] && [ "${PILL_MACOS_SIGN_ENTITLEMENTS:-}" != none ]; then reads_back=1; fi
  for helper in pill-vm-krun pill-vm-darwin; do
    f="$app/Contents/MacOS/$helper"
    [ -f "$f" ] || continue
    if [ "${PILL_MACOS_SIGN_IDENTITY:--}" != "-" ] || ! codesign --verify --strict "$f" 2>/dev/null; then reads_back=1; fi
  done
  [ "$reads_back" = 0 ] || can_read_back || exit 1
  # Before anything in it is signed. `none` is no plist's path, whatever file
  # the working directory has by that name.
  ents="${PILL_MACOS_SIGN_ENTITLEMENTS:-none}"
  if [ "${PILL_MACOS_SIGN_IDENTITY:--}" != "-" ] && [ "$ents" != none ] && [ -f "$ents" ]; then only_the_worker "$app" "$ents" || exit 1; fi
  bash "$0" --cua-in "$app"
  [ ! -f "$app/Contents/MacOS/pill-shim" ] || bash "$0" "$app/Contents/MacOS/pill-shim"
  for helper in pill-zoho-cliq pill-dropbox-sign pill-quickbooks pill-printenv; do
    [ ! -f "$app/Contents/MacOS/$helper" ] || bash "$0" "$app/Contents/MacOS/$helper"
  done
  identity="${PILL_MACOS_SIGN_IDENTITY:--}"
  crates="$(cd "$(dirname "$0")" && pwd)/../crates"
  id="${PILL_MACOS_SIGN_PREFIX:-dev.pill}.node"
  common=(--force --sign "$identity")
  if [ "$identity" != "-" ]; then
    common+=(--options runtime)
    if [ "${PILL_MACOS_SIGN_TIMESTAMP:-0}" = 1 ]; then common+=(--timestamp); else common+=(--timestamp=none); fi
    [ -z "${PILL_MACOS_SIGN_KEYCHAIN:-}" ] || common+=(--keychain "$PILL_MACOS_SIGN_KEYCHAIN")
  fi
  # libkrun and the Isolated VM's programs: with an identity, signed again
  # as the team's (the hardened runtime loads no library of another team's,
  # and notarization takes no ad hoc code), each VM program with its own
  # entitlements; ad hoc, kept as their builds signed them, and signed only
  # when they came unsigned.
  for f in "$app"/Contents/Frameworks/*.dylib; do
    [ -f "$f" ] || continue
    if [ "$identity" != "-" ] || ! codesign --verify --strict "$f" 2>/dev/null; then codesign "${common[@]}" "$f"; fi
  done
  for helper in pill-vm-krun pill-vm-darwin pill-vm-net; do
    f="$app/Contents/MacOS/$helper"
    [ -f "$f" ] || continue
    hflags=("${common[@]}" --identifier "${PILL_MACOS_SIGN_PREFIX:-dev.pill}.${helper#pill-}")
    hents=""
    case "$helper" in
      pill-vm-krun) hents="$crates/node/vm/krun/pill-vm-krun.entitlements" ;;
      pill-vm-darwin) hents="$crates/node/vm/darwin/pill-vm-darwin.entitlements" ;;
    esac
    [ -z "$hents" ] || hflags+=(--entitlements "$hents")
    if [ "$identity" = "-" ] && codesign --verify --strict "$f" 2>/dev/null; then continue; fi
    codesign "${hflags[@]}" "$f"
    [ -z "$hents" ] || entitlements_held "$f" "$hents" >/dev/null || exit 1
  done
  bflags=("${common[@]}" --identifier "$id")
  ents=""
  if [ "$identity" != "-" ]; then
    ents="${PILL_MACOS_SIGN_ENTITLEMENTS:-$crates/node/pill-node.entitlements}"
    if [ "$ents" = none ]; then ents=""; else
      [ -f "$ents" ] || { echo "macos-sign.sh: no entitlements at $ents for $app" >&2; exit 1; }
      only_the_worker "$app" "$ents" || exit 1
      bflags+=(--entitlements "$ents")
    fi
  fi
  codesign "${bflags[@]}" "$app"
  codesign --verify --strict --deep "$app" || { echo "macos-sign.sh: $app does not verify" >&2; exit 1; }
  got="$(codesign -dv "$app" 2>&1 | sed -n 's/^Identifier=//p')"
  [ "$got" = "$id" ] || { echo "macos-sign.sh: $app is signed as '$got', not '$id'" >&2; exit 1; }
  [ -z "$ents" ] || entitlements_held "$app" "$ents" >/dev/null || exit 1
  echo "signed $app as $id ($([ "$identity" = - ] && echo 'ad hoc' || echo "$identity")$([ -z "$ents" ] || echo ", entitlements from $(basename "$ents")"))"
  exit 0
fi
if [ "$1" = --vm-helpers ]; then
  [ "$#" -eq 2 ] || { echo "usage: macos-sign.sh --vm-helpers <folder>" >&2; exit 2; }
  dir="$2"
  [ -d "$dir" ] || { echo "macos-sign.sh: no folder at $dir" >&2; exit 1; }
  export PILL_MACOS_SIGN_IDENTITY="${PILL_VM_SIGN_IDENTITY:-${PILL_MACOS_SIGN_IDENTITY:--}}"
  if [ "$PILL_MACOS_SIGN_IDENTITY" = - ]; then
    echo "kept the signatures of $dir's VM helpers (ad hoc builds leave them as built)"
    exit 0
  fi
  case "${PILL_VM_SIGN_TIMESTAMP:-}" in
    '') export PILL_MACOS_SIGN_TIMESTAMP="${PILL_MACOS_SIGN_TIMESTAMP:-0}" ;;
    none) export PILL_MACOS_SIGN_TIMESTAMP=0 ;;
    *) export PILL_MACOS_SIGN_TIMESTAMP=1 ;;
  esac
  # Their own entitlements, never another plist: without them they start no VM.
  unset PILL_MACOS_SIGN_ENTITLEMENTS
  # libkrun first, by the same team: the hardened runtime loads no other's.
  if [ -f "$dir/lib/libkrun.1.dylib" ]; then
    lflags=(--force --sign "$PILL_MACOS_SIGN_IDENTITY" --options runtime)
    if [ "$PILL_MACOS_SIGN_TIMESTAMP" = 1 ]; then lflags+=(--timestamp); else lflags+=(--timestamp=none); fi
    [ -z "${PILL_MACOS_SIGN_KEYCHAIN:-}" ] || lflags+=(--keychain "$PILL_MACOS_SIGN_KEYCHAIN")
    codesign "${lflags[@]}" "$dir/lib/libkrun.1.dylib"
    codesign --verify --strict "$dir/lib/libkrun.1.dylib" || { echo "macos-sign.sh: $dir/lib/libkrun.1.dylib does not verify" >&2; exit 1; }
    echo "signed $dir/lib/libkrun.1.dylib ($PILL_MACOS_SIGN_IDENTITY)"
  fi
  helpers=()
  for helper in pill-vm-net pill-vm-darwin pill-vm-krun; do
    [ ! -f "$dir/$helper" ] || helpers+=("$dir/$helper")
  done
  [ "${#helpers[@]}" -eq 0 ] || bash "$0" "${helpers[@]}"
  exit 0
fi
if [ "$1" = --cua-in ]; then
  [ "$#" -eq 2 ] || { echo "usage: macos-sign.sh --cua-in <app>" >&2; exit 2; }
  [ -d "$2/Contents" ] || { echo "macos-sign.sh: $2 is not an app bundle" >&2; exit 1; }
  [ -f "$2/Contents/Helpers/cua-driver" ] || { echo "macos-sign.sh: $2 has no Contents/Helpers/cua-driver: the desktop app bundles Cua Driver (pill/scripts/sync-cua-driver.sh --fetch --out-dir pill/desktop/cua)" >&2; exit 1; }
  set -- "$2/Contents/Helpers/cua-driver"
fi

identity="${PILL_MACOS_SIGN_IDENTITY:--}"
prefix="${PILL_MACOS_SIGN_PREFIX:-dev.pill}"
script_dir="$(cd "$(dirname "$0")" && pwd)"

# The entitlements a program is signed with: a plist's path, or nothing.
# Only with an identity (the hardened runtime is on only then).
entitlements_of() {
  local name custom="${PILL_MACOS_SIGN_ENTITLEMENTS:-}"
  [ "$identity" != "-" ] || return 0
  if [ -n "$custom" ]; then
    [ "$custom" != none ] || return 0
    [ -f "$custom" ] || { echo "macos-sign.sh: PILL_MACOS_SIGN_ENTITLEMENTS: no plist at $custom" >&2; return 1; }
    printf '%s' "$custom"
    return 0
  fi
  name="$(basename "$1")"
  name="${name%.exe}"
  case "$name" in
    pill-node)
      # Never dropped quietly: without it the hardened runtime denies
      # pill-node what it was granted before macOS asks.
      [ -f "$script_dir/../crates/node/pill-node.entitlements" ] \
        || { echo "macos-sign.sh: no entitlements at $script_dir/../crates/node/pill-node.entitlements for $1" >&2; return 1; }
      printf '%s' "$script_dir/../crates/node/pill-node.entitlements"
      ;;
    cua-driver)
      # Upstream's own: re-signed without them, the hardened runtime denies
      # cua-driver Apple Events and screen capture.
      [ -f "$script_dir/../packaging/cua-driver.entitlements" ] \
        || { echo "macos-sign.sh: no entitlements at $script_dir/../packaging/cua-driver.entitlements for $1" >&2; return 1; }
      printf '%s' "$script_dir/../packaging/cua-driver.entitlements"
      ;;
    pill-dictation-worker)
      # Without it the hardened runtime refuses it sherpa-onnx's library.
      [ -f "$script_dir/../crates/dictation-worker/pill-dictation-worker.entitlements" ] \
        || { echo "macos-sign.sh: no entitlements at $script_dir/../crates/dictation-worker/pill-dictation-worker.entitlements for $1" >&2; return 1; }
      printf '%s' "$script_dir/../crates/dictation-worker/pill-dictation-worker.entitlements"
      ;;
    pill-vm-krun)
      # Without com.apple.security.hypervisor, macOS starts it no VM.
      [ -f "$script_dir/../crates/node/vm/krun/pill-vm-krun.entitlements" ] \
        || { echo "macos-sign.sh: no entitlements at $script_dir/../crates/node/vm/krun/pill-vm-krun.entitlements for $1" >&2; return 1; }
      printf '%s' "$script_dir/../crates/node/vm/krun/pill-vm-krun.entitlements"
      ;;
    pill-vm-darwin)
      # Without com.apple.security.virtualization, neither here.
      [ -f "$script_dir/../crates/node/vm/darwin/pill-vm-darwin.entitlements" ] \
        || { echo "macos-sign.sh: no entitlements at $script_dir/../crates/node/vm/darwin/pill-vm-darwin.entitlements for $1" >&2; return 1; }
      printf '%s' "$script_dir/../crates/node/vm/darwin/pill-vm-darwin.entitlements"
      ;;
  esac
}

# Whether a program is Cua Driver's (bundled, Developer ID signed upstream).
is_cua() { [ "$(basename "${1%.exe}")" = cua-driver ]; }

# The identifier a program is signed as.
identifier_of() {
  local name
  name="$(basename "$1")"
  name="${name%.exe}"
  case "$name" in
    pill) echo "$prefix.cli" ;;
    pill-*) echo "$prefix.${name#pill-}" ;;
    *) echo "$prefix.$name" ;;
  esac
}

flags=(--force --sign "$identity")
if [ "$identity" != "-" ]; then
  flags+=(--options runtime)
  if [ "${PILL_MACOS_SIGN_TIMESTAMP:-0}" = 1 ]; then flags+=(--timestamp); else flags+=(--timestamp=none); fi
  [ -n "${PILL_MACOS_SIGN_KEYCHAIN:-}" ] && flags+=(--keychain "$PILL_MACOS_SIGN_KEYCHAIN")
fi

# Before any of them is signed: one with entitlements needs them read back.
for program in "$@"; do
  ents="$(entitlements_of "$program")" || exit 1
  if [ -n "$ents" ]; then can_read_back || exit 1; break; fi
done

for program in "$@"; do
  [ -f "$program" ] || { echo "macos-sign.sh: no program at $program" >&2; exit 1; }
  if [ "$identity" = "-" ] && is_cua "$program"; then
    # Ad hoc: Cua's Developer ID signature is kept as it is, and checked.
    codesign --verify --strict "$program" 2>/dev/null \
      || { echo "macos-sign.sh: $program's own signature does not verify (pill/scripts/sync-cua-driver.sh --fetch it again)" >&2; exit 1; }
    echo "kept $program's own signature ($(codesign -dv "$program" 2>&1 | sed -n 's/^TeamIdentifier=//p' | head -n 1 | sed 's/^/team /;s/^team $/ad hoc/'); ad hoc builds never replace it)"
    continue
  fi
  id="$(identifier_of "$program")"
  ents="$(entitlements_of "$program")" || exit 1
  [ -z "$ents" ] || only_the_worker "$program" "$ents" || exit 1
  pflags=("${flags[@]}")
  [ -z "$ents" ] || pflags+=(--entitlements "$ents")
  codesign "${pflags[@]}" --identifier "$id" "$program"
  got="$(codesign -dv "$program" 2>&1 | sed -n 's/^Identifier=//p')"
  [ "$got" = "$id" ] || { echo "macos-sign.sh: $program is signed as '$got', not '$id'" >&2; exit 1; }
  ents_desc="no entitlements"
  if [ -n "$ents" ]; then
    n="$(entitlements_held "$program" "$ents")" || exit 1
    ents_desc="$n entitlements from $(basename "$ents")"
  fi
  echo "signed $program as $id ($([ "$identity" = - ] && echo 'ad hoc' || echo "$identity"), $ents_desc)"
done
