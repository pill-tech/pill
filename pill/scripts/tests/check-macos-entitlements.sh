#!/usr/bin/env bash
# Tests of pill/scripts/check-macos-entitlements.sh, offline and off macOS too,
# against a stand-in codesign that keeps the plist it signs with and gives it
# back, or something else. Checks:
#   - every plist in the repo passes, the iOS app's strings and arrays too;
#   - a macOS plist whose value is not true (false, 1, a string) fails, and so
#     does an iOS one's false, by wherever the file is, a relative path too;
#   - a signature that lost a key, gives it another value, names it only in a
#     comment, holds one more, holds none, or is no plist, fails;
#   - codesign failing, to sign or to read back, fails, with its own words (to
#     --xml and to the older form), and the files after it are still checked;
#   - a codesign that fails --xml partway is asked the older way, and only that
#     answer is read;
#   - with no files named, those git tracks are checked, CDPATH set or not; no
#     python3 fails.
# That the real codesign takes them: release.yml, and installers.sh on macOS.
#
#   bash pill/scripts/tests/check-macos-entitlements.sh
set -uo pipefail
here="$(cd "$(dirname "$0")/.." && pwd)"
pill="$(cd "$here/.." && pwd)"
script="$here/check-macos-entitlements.sh"
tmp="$(mktemp -d "${TMPDIR:-/tmp}/pill-check-entitlements-test.XXXXXX")" || exit 1
[ -n "$tmp" ] || exit 1
trap 'rm -rf "$tmp"' EXIT
failed=0 passed=0
ok() { passed=$((passed + 1)); echo "ok   $1"; }
bad() { failed=$((failed + 1)); echo "FAIL $1" >&2; }
exits() { # <name> <code> <command...>
  local name="$1" want="$2" got=0; shift 2
  "$@" >"$tmp/out" 2>"$tmp/err" || got=$?
  if [ "$got" = "$want" ]; then ok "$name"; else bad "$name: exit $got, not $want ($(cat "$tmp/out" "$tmp/err" | tail -n 5 | tr '\n' ' '))"; fi
}
has() { # <name> <file> <text>
  if grep -qF -- "$3" "$2"; then ok "$1"; else bad "$1: '$3' not in $(basename "$2"): $(tail -n 5 "$2" | tr '\n' ' ')"; fi
}
is() { # <name> <got> <want>
  if [ "$2" = "$3" ]; then ok "$1"; else bad "$1: '$2', not '$3'"; fi
}

fake="$tmp/fake"
mkdir -p "$fake"
ln -s "$BASH" "$fake/bash"
# FAKE_HOW: what goes wrong, with the program FAKE_BAD's plist is tried on.
cat >"$fake/codesign" <<'FAKE'
#!/bin/bash
mode=sign ents="" f="" xml=0
while [ "$#" -gt 0 ]; do
  case "$1" in
    -d) mode=read ;;
    --xml) xml=1 ;;
    --entitlements) ents="$2"; shift ;;
    --sign | --options) shift ;;
    --*) ;;
    *) f="$1" ;;
  esac
  shift
done
how="${FAKE_HOW:-}"
[ "$(basename "$f")" = "${FAKE_BAD:-a.entitlements}.bin" ] || how=""
if [ "$mode" = sign ]; then
  [ "$how" != refuses ] || { echo "AMFIUnserializeXML: syntax error near line 3" >&2; exit 1; }
  [ "$how" != refuses-mute ] || { echo "Executable=$f" >&2; exit 1; }
  cp "$ents" "$f.held"
  exit 0
fi
echo "Executable=$f" >&2
case "$how" in
  old) [ "$xml" = 0 ] || { echo "codesign: unrecognized option --xml" >&2; exit 2; }; cat "$f.held" ;;
  partway) [ "$xml" = 0 ] || { head -n 1 "$f.held"; echo "codesign: stopped partway" >&2; exit 1; }; cat "$f.held" ;;
  unread) cat "$f.held"; if [ "$xml" = 1 ]; then echo "$f: this signature cannot be read" >&2; else echo "codesign: :- is no longer taken" >&2; fi; exit 1 ;;
  none) ;;
  cut) sed 's:</plist>::' "$f.held" ;;
  lost) sed 's:<key>one</key><true/>::' "$f.held" ;;
  comment) sed 's:<key>one</key><true/>:<!-- & -->:' "$f.held" ;;
  false) sed 's:<true/>:<false/>:' "$f.held" ;;
  integer) sed 's:<true/>:<integer>1</integer>:' "$f.held" ;;
  string) sed 's:<true/>:<string>true</string>:' "$f.held" ;;
  more) sed 's:</dict>:<key>more</key><true/></dict>:' "$f.held" ;;
  array) printf '<plist version="1.0"><array/></plist>' ;;
  group) sed 's:one\.group:another.group:' "$f.held" ;;
  *) cat "$f.held" ;;
esac
FAKE
chmod 755 "$fake/codesign"
check() { # [VAR=value...] -- <arguments>
  local vars=()
  while [ "$1" != -- ]; do vars+=("$1"); shift; done
  shift
  env PATH="$fake:$PATH" ${vars[@]+"${vars[@]}"} "$BASH" "$script" --require "$@"
}
plist() { mkdir -p "$(dirname "$1")"; printf '<?xml version="1.0" encoding="UTF-8"?>\n<plist version="1.0"><dict>%s</dict></plist>\n' "$2" >"$1"; }

# ------------------------------------------------------------- the repo's own
own=()
while IFS= read -r f; do own+=("$f"); done < <(find "$pill/crates" "$pill/desktop" "$pill/mobile/ios" "$pill/packaging" \
  \( -name node_modules -o -name target -o -name Pods \) -prune -o -name '*.entitlements' -print | LC_ALL=C sort)
exits "every plist in the repo" 0 check -- "${own[@]}"
is "  ... each of them" "$(grep -c '^ok   ' "$tmp/out")" "${#own[@]}"
for n in pill-node:4 pill-vm-krun:1 pill-vm-darwin:1 pill-dictation-worker:1 cua-driver:2 Pill:4 App:4; do
  has "  ... ${n%%:*}'s" "$tmp/out" "ok   ${n%%:*}.entitlements: codesign takes it, ${n#*:} keys read back"
done

# --------------------------------------------------------------- what is read
a="$tmp/a.entitlements" b="$tmp/b.entitlements"
plist "$a" '<key>one</key><true/><key>two</key><true/>'
plist "$b" '<key>three</key><true/>'
exits "a plist, each true" 0 check -- "$a"
has "  ... both read back" "$tmp/out" "ok   a.entitlements: codesign takes it, 2 keys read back"
exits "a codesign without --xml" 0 check FAKE_HOW=old -- "$a"
has "  ... is asked the older way" "$tmp/out" "2 keys read back"
exits "a codesign that fails --xml partway" 0 check FAKE_HOW=partway -- "$a"
has "  ... is asked the older way, and that alone is read" "$tmp/out" "2 keys read back"
for c in "lost|signed, but lost one" "comment|signed, but lost one" "none|signed, but lost one, lost two" \
  "false|signed, but one reads back with another value" "integer|signed, but one reads back with another value" "string|signed, but one reads back with another value" \
  "more|signed, but more reads back and is not in the file" "cut|signed, but what reads back is no plist: ExpatError" "array|signed, but what reads back is no plist of keys" \
  "unread|signed, but its entitlements cannot be read: " "refuses|codesign refuses it: AMFIUnserializeXML: syntax error near line 3" "refuses-mute|codesign refuses it: "; do
  exits "a signature: ${c%%|*}" 1 check FAKE_HOW="${c%%|*}" -- "$a" "$b"
  has "  ... saying so" "$tmp/out" "FAIL a.entitlements: ${c#*|}"
  has "  ... and the next is still checked" "$tmp/out" "ok   b.entitlements: codesign takes it, 1 keys read back"
done
exits "codesign's own words" 1 check FAKE_HOW=unread -- "$a"
has "  ... are given, to --xml" "$tmp/out" "a.entitlements.bin: this signature cannot be read"
has "  ... and to the older form" "$tmp/out" "codesign: :- is no longer taken"

# ----------------------------------------------------------- what the file says
for v in '<false/>' '<integer>1</integer>' '<string>true</string>' '<array/>'; do
  plist "$b" "<key>three</key>$v"
  exits "a macOS plist's $v" 1 check -- "$b"
  has "  ... is refused" "$tmp/out" "FAIL b.entitlements: three is not true in the file"
done
plist "$b" ''
exits "a plist of no keys" 1 check -- "$b"
has "  ... saying so" "$tmp/out" "FAIL b.entitlements: no keys"
printf 'no plist' >"$b"
exits "a file that is no plist" 1 check -- "$b"
has "  ... saying so" "$tmp/out" "FAIL b.entitlements: the file is no plist: "
exits "no such file" 1 check -- "$tmp/none.entitlements"
ios="$tmp/pill/mobile/ios/App/App.entitlements"
plist "$ios" '<key>env</key><string>development</string><key>groups</key><array><string>one.group</string></array>'
exits "the iOS app's strings and arrays" 0 check -- "$ios"
exits "  ... with another string in one" 1 check FAKE_BAD=App.entitlements FAKE_HOW=group -- "$ios"
has "  ... is refused" "$tmp/out" "FAIL App.entitlements: signed, but groups reads back with another value"
# Named from the repo's root, from pill/, and from its own folder.
from() (cd "$1" && check -- "$2")
for at in "|pill/mobile/ios/App/App.entitlements" "/pill|mobile/ios/App/App.entitlements" "/pill/mobile/ios/App|./App.entitlements" \
  "/pill/mobile/ios/App|App.entitlements"; do
  exits "  ... named ${at#*|}" 0 from "$tmp${at%%|*}" "${at#*|}"
done
for at in "|pill/mobile/ios/App/App/App.entitlements" "/pill|mobile/ios/App/App/App.entitlements" "/pill/mobile/ios/App/App|./App.entitlements"; do
  exits "the repo's own, named ${at#*|}" 0 from "$pill/..${at%%|*}" "${at#*|}"
done
plist "$tmp/pill/desktop/Mac.entitlements" '<key>env</key><string>development</string>'
exits "a macOS plist's string, named through the iOS app's folder" 1 from "$tmp" pill/mobile/ios/../../desktop/Mac.entitlements
has "  ... is refused" "$tmp/out" "FAIL Mac.entitlements: env is not true in the file"
plist "$ios" '<key>env</key><false/>'
exits "the iOS app's false" 1 check -- "$ios"
has "  ... is refused" "$tmp/out" "FAIL App.entitlements: env is not true in the file"

# ------------------------------------------------------- how it is started
mkdir -p "$tmp/no-python"
printf '#!/bin/bash\nexit 1\n' >"$tmp/no-python/python3"
chmod 755 "$tmp/no-python/python3"
exits "no python3 that runs" 1 env PATH="$tmp/no-python:$fake:$PATH" "$BASH" "$script" "$a"
has "  ... saying why" "$tmp/err" "python3 is needed to read entitlements back"
if command -v git >/dev/null 2>&1; then
  r="$tmp/repo"
  mkdir -p "$r/pill/scripts"
  cp "$script" "$r/pill/scripts/"
  plist "$r/pill/tracked.entitlements" '<key>one</key><true/>'
  plist "$r/pill/mobile/ios/App.entitlements" '<key>env</key><string>development</string>'
  git -C "$r" init -q && git -C "$r" add pill
  plist "$r/pill/untracked.entitlements" '<key>one</key><false/>'
  exits "no files named: those git tracks" 0 env PATH="$fake:$PATH" "$BASH" "$r/pill/scripts/check-macos-entitlements.sh" --require
  is "  ... and no other" "$(sed 's/:.*//' "$tmp/out" | LC_ALL=C sort | tr '\n' ' ')" "ok   App.entitlements ok   tracked.entitlements "
  # By a relative path with CDPATH exported: another tree's pill/scripts, or this one's, printed by cd too.
  o="$tmp/other"
  mkdir -p "$o/pill/scripts"
  plist "$o/pill/other.entitlements" '<key>one</key><false/>'
  git -C "$o" init -q && git -C "$o" add pill
  by_cdpath() (cd "$r" && env CDPATH="$1" PATH="$fake:$PATH" "$BASH" pill/scripts/check-macos-entitlements.sh --require)
  for c in "$o" .; do
    exits "  ... with CDPATH=${c##*/}" 0 by_cdpath "$c"
    is "  ... the same" "$(sed 's/:.*//' "$tmp/out" | LC_ALL=C sort | tr '\n' ' ')" "ok   App.entitlements ok   tracked.entitlements "
  done
else
  echo "skip the files git tracks: no git"
fi

echo "check-macos-entitlements: $passed passed, $failed failed"
[ "$failed" = 0 ]
