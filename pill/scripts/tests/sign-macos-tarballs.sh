#!/usr/bin/env bash
# Tests of pill/scripts/sign-macos-tarballs.sh, offline, and of what
# .github/workflows/release.yml does with it. The tarballs are package.sh's
# own, around stand-in programs that begin as Mach-O does and a PillNode.app
# from make-macos-node-app.sh. codesign, lipo, xcrun (notarytool, stapler),
# spctl, ditto and sleep are stand-ins on macOS too: codesign's writes its signature at the
# end of the file and checks it as the real one would (a file or bundle
# changed since fails to verify), and each writes down its call, and whether a
# secret was in its environment. Checks:
#   - every refusal, before anything is signed;
#   - what is signed as what (pill-vm-krun and pill-vm-darwin with their own
#     entitlements), the audit in and out of PillNode.app, what is sent to
#     Apple, the ticket, the modes and the bytes of what is packed;
#   - each way it can fail, with nothing left in --out;
#   - release.yml: signed only once reproduce has passed (the graph itself:
#     release-workflows.sh), the signing step run
#     against stand-ins, `sums` in every state of its jobs, one macOS source;
#     desktop's signing approval asked for beside it, and how long each
#     artifact is kept (vm-image.yml's too).
# Everything runs under the same bash as this file ("$BASH", put first on
# PATH), so /bin/bash tests it all under macOS's bash 3.2. Needs GNU tar
# (gtar on macOS), perl and python3 (no PyYAML).
#
#   bash pill/scripts/tests/sign-macos-tarballs.sh
#   /bin/bash pill/scripts/tests/sign-macos-tarballs.sh   # macOS's bash 3.2
set -uo pipefail
here="$(cd "$(dirname "$0")/.." && pwd)"
repo="$(cd "$here/../.." && pwd)"
script="$here/sign-macos-tarballs.sh"
workflow="$repo/.github/workflows/release.yml"
vm_workflow="$repo/.github/workflows/vm-image.yml"
tmp="$(mktemp -d "${TMPDIR:-/tmp}/pill-sign-tarballs-test.XXXXXX")" || exit 1
[ -n "$tmp" ] || exit 1
tmp="$(cd "$tmp" && pwd -P)" || exit 1
[ -n "$tmp" ] || exit 1
trap 'rm -rf "$tmp"' EXIT
umask 022
failed=0 passed=0
ok() { passed=$((passed + 1)); echo "ok   $1"; }
bad() { failed=$((failed + 1)); echo "FAIL $1" >&2; }
exits() { # <name> <code> <command...>
  local name="$1" want="$2"; shift 2
  "$@" >"$tmp/out" 2>"$tmp/err"
  local got=$?
  if [ "$got" = "$want" ]; then ok "$name"; else bad "$name: exit $got, not $want ($(tail -n 5 "$tmp/err" | tr '\n' ' '))"; fi
}
has() { # <name> <file> <text>
  if grep -qF -- "$3" "$2"; then ok "$1"; else bad "$1: '$3' not in $(basename "$2"): $(tail -n 5 "$2" | tr '\n' ' ')"; fi
}
lacks() { # <name> <file> <text>
  if grep -qF -- "$3" "$2"; then bad "$1: '$3' in $(basename "$2")"; else ok "$1"; fi
}
is() { # <name> <got> <want>
  if [ "$2" = "$3" ]; then ok "$1"; else bad "$1: '$2', not '$3'"; fi
}
sha() { if command -v sha256sum >/dev/null 2>&1; then sha256sum "$1" | cut -d' ' -f1; else shasum -a 256 "$1" | cut -d' ' -f1; fi; }
empty() { # <name> <folder>: nothing in it, hidden or not
  local found
  found="$(find "$2" -mindepth 1 2>/dev/null | head -n 3 | tr '\n' ' ')"
  if [ -z "$found" ]; then ok "$1"; else bad "$1: $found"; fi
}

gtar=tar
tar --version 2>/dev/null | grep -q 'GNU tar' || gtar=gtar
for tool in "$gtar" perl python3; do
  command -v "$tool" >/dev/null 2>&1 || { echo "sign-macos-tarballs tests: $tool is needed" >&2; exit 1; }
done

exits "bash -n sign-macos-tarballs.sh" 0 "$BASH" -n "$script"
exits "bash -n macos-sign.sh" 0 "$BASH" -n "$here/macos-sign.sh"

version=1.2.3
team=EXAMPLETE1
identity="Developer ID Application: Example Corp ($team)"
password=app-specific-secret
export SOURCE_DATE_EPOCH=1700000000

# ------------------------------------------------------------- stand-ins
fake="$tmp/fake"
mkdir -p "$fake"
ln -s "$BASH" "$fake/bash"
log="$tmp/log"
export FAKE_LOG="$log"
# FAKE_BAD names a file (for its entitlements, the end of its path will do: one
# of two of a name) and FAKE_HOW what is wrong with its signature, in
# FAKE_SLICE's arch alone when that is set. Without -a, arm64's is shown. With
# FAKE_AT=audit its entitlements are right until the audit, which alone asks
# who signed it with -dvv, has asked: macos-sign.sh reads them back before.
cat >"$fake/codesign" <<'FAKE'
#!/bin/bash
echo "codesign $*" >>"$FAKE_LOG"
[ -z "${APPLE_PASSWORD:-}" ] || echo "LEAK codesign" >>"$FAKE_LOG"
mode="" id="" ents="" runtime=0 stamp=0 identity="" f="" slice=arm64
while [ "$#" -gt 0 ]; do
  case "$1" in
    --sign) mode=sign; identity="$2"; shift ;;
    --verify) mode=verify ;;
    -dv | -dvv) mode=show ;;
    -d) mode=ents ;;
    --identifier) id="$2"; shift ;;
    --entitlements) ents="$2"; shift ;;
    --options) [ "$2" != runtime ] || runtime=1; shift ;;
    --keychain) shift ;;
    -a) slice="$2"; shift ;;
    --timestamp) stamp=1 ;;
    --*) ;;
    *) f="$1" ;;
  esac
  shift
done
[ -e "$f" ] || { echo "$f: No such file or directory" >&2; exit 1; }
bundle="" prog="$f"
if [ -d "$f" ]; then bundle="$f"; prog="$f/Contents/MacOS/pill-node"; fi
body() { perl -ne 'print unless /^\@sig /' <"$1"; }
sig() { perl -ne 'print if s/^\@sig //' <"$prog"; }
seal() { (cd "$1/Contents" && find . -type f ! -path ./CodeResources ! -path './_CodeSignature/*' -exec cksum {} + | LC_ALL=C sort -k3); }
case "$mode" in
  sign)
    [ -n "$id" ] || id="$(basename "$f" .dylib)"
    body "$prog" >"$FAKE_LOG.new"
    {
      cat "$FAKE_LOG.new"
      echo "@sig sum=$(cksum <"$FAKE_LOG.new")"
      echo "@sig id=$id"
      echo "@sig identity=$identity"
      echo "@sig runtime=$runtime stamp=$stamp"
      if [ -n "$ents" ]; then grep -o '<key>[^<]*</key>' "$ents" | sed 's/^/@sig ent=/'; fi
    } >"$FAKE_LOG.signed"
    cat "$FAKE_LOG.signed" >"$prog"
    rm -f "$FAKE_LOG.new" "$FAKE_LOG.signed"
    if [ -n "$bundle" ]; then
      mkdir -p "$bundle/Contents/_CodeSignature"
      seal "$bundle" >"$bundle/Contents/_CodeSignature/CodeResources"
    fi
    ;;
  verify)
    [ "$(sig | sed -n 's/^sum=//p')" = "$(body "$prog" | cksum)" ] || { echo "$f: code object is not signed at all" >&2; exit 1; }
    [ "${FAKE_HOW:-}" != broken ] || [ "$(basename "$f")" != "$FAKE_BAD" ] || { echo "$f: invalid signature" >&2; exit 1; }
    if [ -n "$bundle" ] && [ "$(seal "$bundle")" != "$(cat "$bundle/Contents/_CodeSignature/CodeResources" 2>/dev/null)" ]; then
      echo "$f: a sealed resource is missing or invalid" >&2
      exit 1
    fi
    ;;
  show)
    who="$(sig | sed -n 's/^identity=//p')"
    team="$(printf '%s' "$who" | sed -n 's/.*(\([A-Z0-9]*\))$/\1/p')"
    authority="$who" flags="0x0(none)" when="Signed Time=Dec 23, 2026 at 10:00:00"
    if sig | grep -q '^runtime=1'; then flags="0x10000(runtime)"; fi
    if sig | grep -q 'stamp=1$'; then when="Timestamp=Dec 23, 2026 at 10:00:00"; fi
    if [ "$who" = - ]; then flags="0x2(adhoc)"; fi
    if [ "$(basename "$f")" = "${FAKE_BAD:-}" ] && [ "${FAKE_SLICE:-$slice}" = "$slice" ]; then
      case "$FAKE_HOW" in
        adhoc) who=- flags="0x10002(adhoc,runtime)" ;;
        team) team=OTHERTEAM9 ;;
        personal) team=HVG39427R3 ;;
        development) authority="Apple Development: Example ($team)" ;;
        no-runtime) flags="0x0(none)" ;;
        no-timestamp) when="Signed Time=Dec 23, 2026 at 10:00:00" ;;
      esac
    fi
    {
      echo "Executable=$prog"
      echo "Identifier=$(sig | sed -n 's/^id=//p')"
      echo "CodeDirectory v=20500 size=1234 flags=$flags hashes=30+7 location=embedded"
      if [ "$who" = - ]; then
        echo "Signature=adhoc"
        echo "TeamIdentifier=not set"
      else
        echo "Authority=$authority"
        echo "Authority=Developer ID Certification Authority"
        echo "Authority=Apple Root CA"
        echo "$when"
        echo "TeamIdentifier=$team"
      fi
    } >&2
    ;;
  ents)
    # A plist, as the real one's, each true, and nothing at all for none.
    held="$(sig | sed -n 's/^ent=//p' | sed 's:$:<true/>:')" end="</plist>"
    if [[ "$f" == */"${FAKE_BAD:-/}" ]] && [ "${FAKE_SLICE:-$slice}" = "$slice" ] \
      && { [ "${FAKE_AT:-}" != audit ] || grep -qxF "codesign -dvv $f" "$FAKE_LOG"; }; then
      case "$FAKE_HOW" in
        any-library) held="$held<key>com.apple.security.cs.disable-library-validation</key><true/>" ;;
        any-library-false) held="$held<key>com.apple.security.cs.disable-library-validation</key><false/>" ;;
        one-more) held="$held<key>com.apple.security.cs.allow-dyld-environment-variables</key><true/>" ;;
        # Its key and value on lines of their own, as a plist may have them.
        one-more-apart) held="$held<key>
com.apple.security.cs.allow-jit</key><true/>" ;;
        none) held="" ;;
        # The first key's value, or the first key, alone.
        false) held="$(sed '1s:<true/>:<false/>:' <<<"$held")" ;;
        ents-one) held="$(sed '1s:<true/>:<integer>1</integer>:' <<<"$held")" ;;
        ents-string) held="$(sed '1s:<true/>:<string>true</string>:' <<<"$held")" ;;
        ents-lost) held="$(sed 1d <<<"$held")" ;;
        ents-comment) held="$(sed '1s:.*:<!-- & -->:' <<<"$held")" ;;
        ents-cut) end="" ;;
        ents-unread) echo "$f: this signature cannot be read" >&2; exit 1 ;;
        no-plist) echo "<key>com.apple.security.cs.disable-library-validation</key>"; exit 0 ;;
      esac
    fi
    [ -z "$held" ] || printf '<?xml version="1.0" encoding="UTF-8"?><plist version="1.0"><dict>%s</dict>%s\n' "$held" "$end"
    ;;
esac
exit 0
FAKE
cat >"$fake/xcrun" <<'FAKE'
#!/bin/bash
echo "xcrun $*" >>"$FAKE_LOG"
[ -z "${APPLE_PASSWORD:-}" ] || echo "LEAK xcrun" >>"$FAKE_LOG"
case "$1 $2" in
  "notarytool submit")
    [ -f "$3" ] || exit 1
    # Apple taking its time: the real sleep, its pid kept.
    if [ -n "${FAKE_HANG:-}" ]; then echo "$$" >"$FAKE_LOG.hang"; exec /bin/sleep 30; fi
    case "${FAKE_NOTARY:-Accepted}" in
      silent) echo "Error: no network" >&2; exit 1 ;;
      accepted-exit-1) echo '{"id":"11111111-2222-3333-4444-555555555555","status":"Accepted"}'; exit 1 ;;
      # One arch of three: the ones before it were taken.
      universal-invalid) if grep -q '^universal$' "$3"; then s=Invalid; else s=Accepted; fi ;;
      *) s="${FAKE_NOTARY:-Accepted}" ;;
    esac
    printf '{"id":"11111111-2222-3333-4444-555555555555","status":"%s","message":"Processing complete"}\n' "$s"
    ;;
  "notarytool log") echo '{"issues":[{"message":"the notary log says why"}]}' ;;
  "stapler staple")
    # FAKE_STAPLE: how many tries of each app fail first.
    tries="$(grep -cxF "xcrun $*" "$FAKE_LOG")"
    [ "$tries" -gt "${FAKE_STAPLE:-0}" ] || { echo "Could not find base64 encoded ticket in response" >&2; exit 65; }
    echo ticket >"$3/Contents/CodeResources"
    [ -z "${FAKE_STAPLE_MODE:-}" ] || chmod "$FAKE_STAPLE_MODE" "$3/Contents/CodeResources"
    ;;
  "stapler validate") [ -f "$3/Contents/CodeResources" ] || exit 65 ;;
esac
FAKE
cat >"$fake/spctl" <<'FAKE'
#!/bin/bash
echo "spctl $*" >>"$FAKE_LOG"
[ -z "${APPLE_PASSWORD:-}" ] || echo "LEAK spctl" >>"$FAKE_LOG"
if [ "$1" = --status ]; then
  # Off, it says so and fails.
  case "${FAKE_SPCTL:-}" in off*) echo "assessments disabled"; exit 1 ;; *) echo "assessments enabled"; exit 0 ;; esac
fi
for f; do :; done
[ -f "$f/Contents/CodeResources" ] || exit 3
{
  case "${FAKE_SPCTL:-}" in
    rejected) echo "$f: rejected"; echo "source=Unnotarized Developer ID"; exit 3 ;;
    off-unknown) echo "$f: accepted"; echo "override=security disabled" ;;
    off-unnotarized) echo "$f: accepted"; echo "source=Unnotarized Developer ID"; echo "override=security disabled" ;;
    off) echo "$f: accepted"; echo "source=Notarized Developer ID"; echo "override=security disabled" ;;
    *) echo "$f: accepted"; echo "source=Notarized Developer ID" ;;
  esac
} >&2
FAKE
cat >"$fake/lipo" <<'FAKE'
#!/bin/bash
[ "$1" = -archs ] && [ "$#" = 2 ] && [ "${FAKE_LIPO:-0}" = 0 ] || exit 1
if [ "$(od -An -tx1 -N4 "$2" | tr -d ' \n')" = cafebabe ]; then echo "x86_64 arm64"; else echo arm64; fi
FAKE
printf '#!/bin/bash\necho "sleep $*" >>"$FAKE_LOG"\n' >"$fake/sleep"
# The "zip" is the list of what is in it, and the arch it was built for.
cat >"$fake/ditto" <<'FAKE'
#!/bin/bash
echo "ditto $*" >>"$FAKE_LOG"
[ -z "${APPLE_PASSWORD:-}" ] || echo "LEAK ditto" >>"$FAKE_LOG"
[ "$1 $2" = "-c -k" ] && [ "$#" = 4 ] || exit 1
{ (cd "$3" && find . -type f | LC_ALL=C sort); perl -ne 'print "$1\n" if /stand-in pill for (\S+)/' "$3/pill"; } >"$4"
cp "$4" "$FAKE_LOG.sent"
FAKE
chmod 755 "$fake/codesign" "$fake/xcrun" "$fake/spctl" "$fake/ditto" "$fake/lipo" "$fake/sleep"

# -------------------------------------------------- the unsigned tarballs
programs="pill pill-hub pill-node pill-gateway pill-watchdog pill-dictation-worker pill-shim pill-sendblue pill-linq pill-zoho-cliq pill-dropbox-sign pill-quickbooks pill-printenv pill-photon pill-whatsapp pill-telegram pill-sandbox-boat pill-sandbox-instabox pill-sandbox-daytona pill-sandbox-e2b pill-sandbox-boxd pill-sandbox-sprites pill-sandbox-modal pill-sandbox-blaxel pill-sandbox-morph pill-vm-darwin pill-vm-net cua/cua-driver"
macho() { # <arch> <path> <name>: a stand-in Mach-O file, thin or universal
  mkdir -p "$(dirname "$2")"
  if [ "$1" = universal ]; then printf '\312\376\272\276\000\000\000\002\n' >"$2"; else printf '\317\372\355\376\014\000\000\001\n' >"$2"; fi
  printf 'stand-in %s for %s\n' "$3" "$1" >>"$2"
  chmod 755 "$2"
}
app_dist="$tmp/app-dist"
mkdir -p "$app_dist/assets"
printf '<!doctype html>' >"$app_dist/index.html"
printf 'body {}' >"$app_dist/assets/a name with spaces.css"
# A Java class begins as a universal Mach-O file does; so may a short file.
printf '\312\376\272\276\000\000\000\101class' >"$app_dist/assets/Thing.class"
printf '\312\376\272\276' >"$app_dist/assets/short.bin"
unsigned="$tmp/unsigned"
mkdir -p "$unsigned"
for arch in aarch64 x86_64 universal; do
  bin="$tmp/bin/$arch"
  for p in $programs; do macho "$arch" "$bin/$p" "$p"; done
  printf 'licences' >"$bin/LICENSES-pill-vm-net.txt"
  if [ "$arch" != x86_64 ]; then
    macho "$arch" "$bin/pill-vm-krun" pill-vm-krun
    macho "$arch" "$bin/lib/libkrun.1.dylib" libkrun
    printf 'Apache License' >"$bin/lib/LICENSE-libkrun"
    printf 'libkrun notice' >"$bin/lib/NOTICE-libkrun"
  fi
  exits "PillNode.app for $arch" 0 "$BASH" "$here/make-macos-node-app.sh" "$bin" "$bin" --version "$version"
  exits "package.sh packs $arch, nothing missing" 0 "$BASH" "$here/package.sh" "$version" macos "$arch" "$bin" "$app_dist" "$unsigned"
done
before="$(cat "$unsigned"/*.tar.gz | cksum)"

# The same tarballs with few programs and no plugins, quick to sign, for what
# does not turn on their contents: all three in $slim, and aarch64's alone for
# the ways to fail, changed by a function given its folder.
small="$tmp/small" slim="$tmp/slim"
mkdir -p "$slim"
for arch in aarch64 x86_64 universal; do
  t="pill-v$version-macos-$arch"
  mkdir -p "$small/$arch"
  "$gtar" -xpzf "$unsigned/$t.tar.gz" -C "$small/$arch"
  rm -rf "$small/$arch/$t/plugins"
  for p in $programs; do
    case "$p" in pill | pill-hub | pill-node | pill-dictation-worker | pill-vm-darwin | cua/*) ;; *) rm "$small/$arch/$t/$p" ;; esac
  done
  "$gtar" -C "$small/$arch" -czf "$slim/$t.tar.gz" "$t"
done
top="pill-v$version-macos-aarch64"
smalltar() { # <dir> [<function given the tarball's folder>]
  rm -rf "$1" "$small/work"
  mkdir -p "$1"
  cp -Rp "$small/aarch64" "$small/work"
  [ -z "${2:-}" ] || "$2" "$small/work/$top"
  "$gtar" -C "$small/work" -czf "$1/$top.tar.gz" "$top"
}
smalltar "$tmp/in"

p8="$tmp/AuthKey.p8"
printf 'p8-secret' >"$p8"
run() { # [VAR=value...] -- <arguments>
  local vars
  vars=()
  while [ "$1" != -- ]; do vars+=("$1"); shift; done
  shift
  : >"$log"
  env -u APPLE_PASSWORD PATH="$fake:$PATH" PILL_MACOS_SIGN_IDENTITY="$identity" ${vars[@]+"${vars[@]}"} "$BASH" "$script" "$@"
}
api=(--notary-key "$p8" --notary-key-id KEYID --notary-issuer ISSUER)
common=(--in "$tmp/in" --version "$version" --team-id "$team" --arches aarch64 "${api[@]}")
# A run that must fail: with this code, saying this, leaving nothing in --out.
refused() { # <name> <code> <text> [VAR=value...] -- <arguments, --out added>
  local name="$1" code="$2" text="$3"; shift 3
  rm -rf "$tmp/refused"
  exits "$name" "$code" run "$@" --out "$tmp/refused"
  [ -z "$text" ] || has "  ... saying why" "$tmp/err" "$text"
  empty "  ... nothing put in --out" "$tmp/refused"
}
unsigned_yet() { if grep -q -- '--sign' "$log"; then bad "  ... something was signed first"; else ok "  ... before anything is signed"; fi; }

# ------------------------------------------------------------- refusals
exits "no arguments" 2 run --
exits "an unknown argument" 2 run -- "${common[@]}" --out "$tmp/refused" --bogus x
exits "an argument with no value" 2 run -- "${common[@]}" --out
exits "no --in" 2 run -- --out "$tmp/refused" --version "$version" --team-id "$team" "${api[@]}"
exits "no --out" 2 run -- "${common[@]}"
exits "no --version" 2 run -- --in "$tmp/in" --out "$tmp/refused" --team-id "$team" "${api[@]}"
for v in v1.2.3 1.2 1.2.3+x ../1.2.3 '1.2.3 '; do
  refused "--version '$v'" 2 "is not a version" -- --in "$tmp/in" --version "$v" --team-id "$team" "${api[@]}"
done
refused "no SOURCE_DATE_EPOCH" 2 "SOURCE_DATE_EPOCH" SOURCE_DATE_EPOCH= -- "${common[@]}"
refused "a SOURCE_DATE_EPOCH that is no time" 2 "SOURCE_DATE_EPOCH" SOURCE_DATE_EPOCH=now -- "${common[@]}"
refused "no identity" 2 "names no Developer ID" PILL_MACOS_SIGN_IDENTITY= -- "${common[@]}"
refused "the ad hoc identity" 2 "names no Developer ID" PILL_MACOS_SIGN_IDENTITY=- -- "${common[@]}"
refused "a personal team's identity" 2 "personal team" "PILL_MACOS_SIGN_IDENTITY=Developer ID Application: A Person (HVG39427R3)" -- "${common[@]}"
refused "no --team-id" 2 "--team-id is needed" -- --in "$tmp/in" --version "$version" "${api[@]}"
refused "a personal --team-id" 2 "personal team" -- --in "$tmp/in" --version "$version" --team-id HVG39427R3 "${api[@]}"
refused "a --team-id that would match any team" 2 "is not a team ID" -- --in "$tmp/in" --version "$version" --team-id '.*' "${api[@]}"
refused "an unknown arch" 2 "is not aarch64" -- "${common[@]}" --arches "aarch64 riscv"
refused "an arch twice" 2 "aarch64 is given twice" -- "${common[@]}" --arches "aarch64 aarch64"
for v in 0 x -1 1.5; do refused "$v tries at stapling" 2 "PILL_MACOS_STAPLE_ATTEMPTS" PILL_MACOS_STAPLE_ATTEMPTS="$v" -- "${common[@]}"; done
refused "a stapling delay that is no number" 2 "PILL_MACOS_STAPLE_RETRY_DELAY" PILL_MACOS_STAPLE_RETRY_DELAY=soon -- "${common[@]}"
refused "no arch" 2 "names no arch" -- "${common[@]}" --arches " "
refused "no notary credentials" 2 "no notary credentials" -- --in "$tmp/in" --version "$version" --team-id "$team"
refused "half an API key" 2 "needs all of" -- --in "$tmp/in" --version "$version" --team-id "$team" --notary-key "$p8" --notary-key-id KEYID
refused "an API key that is not there" 2 "no key at" -- "${common[@]}" --notary-key "$tmp/none.p8"
refused "an Apple ID with no password" 2 "APPLE_PASSWORD" -- --in "$tmp/in" --version "$version" --team-id "$team" --notary-apple-id me@example.com
refused "both kinds of credentials" 2 "not both" -- "${common[@]}" --notary-apple-id me@example.com
refused "no --in folder" 1 "no folder at" -- "${common[@]}" --in "$tmp/none"
refused "an arch's tarball missing" 1 "no pill-v$version-macos-universal.tar.gz" -- "${common[@]}" --arches "aarch64 universal"
unsigned_yet
exits "--in and --out the same" 2 run -- "${common[@]}" --out "$tmp/in"
has "  ... saying so" "$tmp/err" "the same folder"
ln -s "$tmp/in" "$tmp/in-link"
exits "--out a link to --in" 2 run -- "${common[@]}" --out "$tmp/in-link"
is "  ... the tarball as it was, alone" "$(cd "$tmp/in" && find . -type f)" "./$top.tar.gz"
# No GNU tar: a tar that is not, and no gtar.
mkdir -p "$tmp/notar"
printf '#!/bin/sh\necho "bsdtar 3.5.3"\n' >"$tmp/notar/tar"
cp "$tmp/notar/tar" "$tmp/notar/gtar"
chmod 755 "$tmp/notar/tar" "$tmp/notar/gtar"
refused "no GNU tar" 2 "GNU tar is needed" PATH="$tmp/notar:$fake:$PATH" -- "${common[@]}"
# A GNU tar that says so first, then more than a pipe holds, is still one: the
# script goes on to what it checks next.
mkdir -p "$tmp/talk"
{ printf '#!/bin/bash\necho "tar (GNU tar) 1.35"\ncat <<"MORE"\n'; awk 'BEGIN { for (i = 0; i < 20000; i++) print "a line of no matter, one of many to fill a pipe" }'; echo MORE; } >"$tmp/talk/tar"
chmod 755 "$tmp/talk/tar"
refused "a GNU tar of many words is GNU tar" 1 "--in: no folder at" PATH="$tmp/talk:$fake:$PATH" -- "${api[@]}" --in "$tmp/none" --version "$version" --team-id "$team"

# Tarballs that would unpack outside their folder, or are not package.sh's.
crafted() { # <python that adds to `add(name, type, link)`>
  rm -rf "$tmp/crafted"
  mkdir -p "$tmp/crafted"
  python3 -I - "$tmp/crafted/$top.tar.gz" "$top" "$1" <<'PY'
import io, sys, tarfile
path, top, code = sys.argv[1:]
with tarfile.open(path, "w:gz") as tar:
    def add(name, kind=tarfile.REGTYPE, link=""):
        info = tarfile.TarInfo(name)
        info.type, info.linkname, info.mode = kind, link, 0o755
        tar.addfile(info, io.BytesIO(b""))
    add(top, tarfile.DIRTYPE)
    add(top + "/PillNode.app/Contents", tarfile.DIRTYPE)
    exec(code)
PY
}
escape() { # <name> <python> <text>
  crafted "$2"
  refused "$1" 1 "$3" -- "${common[@]}" --in "$tmp/crafted"
  unsigned_yet
}
escape "an absolute path" 'add("/tmp/evil")' "an absolute path: /tmp/evil"
escape "a path with .." 'add(top + "/../../evil")' "a path with .."
escape "an entry outside the folder" 'add("other/evil")' "an entry outside"
escape "a folder whose name begins the same" 'add(top + "-evil/x")' "an entry outside"
escape "an absolute link" 'add(top + "/l", tarfile.SYMTYPE, "/etc")' "a link out of"
escape "a link out of the folder" 'add(top + "/l", tarfile.SYMTYPE, "../evil")' "a link out of"
escape "a link above the root" 'add(top + "/l", tarfile.SYMTYPE, "../../../evil")' "a link out of"
escape "a link that leaves the folder and comes back" 'add(top + "/l", tarfile.SYMTYPE, "../" + top + "/PillNode.app")' "a link out of"
escape "a link through a link in another case" 'add(top + "/a", tarfile.SYMTYPE, "PillNode.app/Contents"); add(top + "/b", tarfile.SYMTYPE, "A/../x")' "a link through a link"
escape "two names that differ in case" 'add(top + "/pill"); add(top + "/PILL")' "two names a Mac takes for one"
escape "two names that differ in normalization" 'add(top + "/caf\u00e9"); add(top + "/cafe\u0301")' "two names a Mac takes for one"
escape "two folders that differ in case" 'add(top + "/lib/x"); add(top + "/Lib/y")' "two names a Mac takes for one"
escape "an entry through a link in another case" 'add(top + "/l", tarfile.SYMTYPE, "PillNode.app"); add(top + "/L/x")' "two names a Mac takes for one"
escape "an entry through a link" 'add(top + "/l", tarfile.SYMTYPE, "PillNode.app"); add(top + "/l/x")' "an entry through a link"
escape "a link through a link" 'add(top + "/a", tarfile.SYMTYPE, "PillNode.app/Contents"); add(top + "/b", tarfile.SYMTYPE, "a/../x")' "a link through a link"
escape "a hard link" 'add(top + "/h", tarfile.LNKTYPE, top + "/x")' "neither a file"
escape "a device" 'add(top + "/d", tarfile.CHRTYPE)' "neither a file"
escape "an entry twice" 'add(top + "/x"); add(top + "/x")' "an entry twice"
escape "a newline in a name" 'add(top + "/a\nb")' "control character"
escape "an AppleDouble file" 'add(top + "/PillNode.app/._Contents")' "an AppleDouble file"
printf 'not a tarball' >"$tmp/crafted/$top.tar.gz"
refused "a file that is no tarball" 1 "not a readable .tar.gz" -- "${common[@]}" --in "$tmp/crafted"

no_app() { rm -rf "$1/PillNode.app"; }
no_hub() { rm "$1/pill-hub"; }
no_worker() { rm "$1/pill-dictation-worker"; }
no_cua() { rm "$1/cua/cua-driver"; }
text_hub() { printf '#!/bin/sh\n' >"$1/pill-hub"; chmod 644 "$1/pill-hub"; }
script_in() { printf '#!/bin/sh\n' >"$1/run-me"; chmod 755 "$1/run-me"; }
renamed_hub() { mv "$1/pill-hub" "$1/x pill-hub y"; }
odd_dylib() { printf 'text' >"$1/lib/odd.dylib"; }
for c in "no PillNode.app|no_app|has no PillNode.app" "no pill-hub|no_hub|has no pill-hub to sign" "a pill-hub in another name alone|renamed_hub|has no pill-hub to sign" "no cua-driver|no_cua|has no cua/cua-driver to sign" "no dictation worker|no_worker|has no pill-dictation-worker to sign" \
  "a pill-hub that is not Mach-O|text_hub|has no pill-hub to sign" "a script among the programs|script_in|run-me is a program or library by its name or mode but not Mach-O" "a .dylib that is not one|odd_dylib|odd.dylib is a program or library by its name or mode but not Mach-O"; do
  IFS='|' read -r name fn text <<<"$c"
  smalltar "$tmp/changed" "$fn"
  refused "$name" 1 "$text" -- "${common[@]}" --in "$tmp/changed"
  unsigned_yet
done

# ---------------------------------------------------- the whole of it, thrice
signed="$tmp/signed"
all=(--in "$unsigned" --version "$version" --team-id "$team")
# At the same time, with a log of its own and an API key: compared below.
(
  log="$tmp/log.again"
  export FAKE_LOG="$log"
  run -- "${all[@]}" --out "$tmp/again" "${api[@]}"
) >"$tmp/out.again" 2>&1 &
again=$!
exits "signs, notarizes and packs all three" 0 run PILL_MACOS_SIGN_KEYCHAIN="$tmp/kc" PILL_MACOS_SIGN_ENTITLEMENTS=none PILL_MACOS_SIGN_PREFIX=evil \
  APPLE_PASSWORD="$password" -- "${all[@]}" --out "$signed" --notary-apple-id me@example.com
cp "$log" "$tmp/log.all"; cp "$tmp/out" "$tmp/out.all"; cat "$tmp/err" >>"$tmp/out.all"
is "  ... the three tarballs and what they were, nothing else" "$(cd "$signed" && find . -mindepth 1 | LC_ALL=C sort | tr '\n' ' ')" \
  "./pill-v$version-macos-aarch64.tar.gz ./pill-v$version-macos-universal.tar.gz ./pill-v$version-macos-unsigned.sha256 ./pill-v$version-macos-x86_64.tar.gz "
sums_of() { # <folder>: its tarballs' sums, by name
  local a
  for a in aarch64 universal x86_64; do echo "$(sha "$1/pill-v$version-macos-$a.tar.gz")  pill-v$version-macos-$a.tar.gz"; done
}
is "  ... which are the unsigned ones' SHA-256, by name" "$(cat "$signed/pill-v$version-macos-unsigned.sha256")" "$(sums_of "$unsigned")"
exits "  ... as shasum and sha256sum check them" 0 "$BASH" -c 'cd "$1" && if command -v sha256sum >/dev/null; then sha256sum -c "$2"; else shasum -a 256 -c "$2"; fi' _ "$unsigned" "$signed/pill-v$version-macos-unsigned.sha256"
is "  ... which anyone may read" "$(ls -l "$signed/pill-v$version-macos-unsigned.sha256" | cut -c1-10)" "-rw-r--r--"
is "  ... the unsigned ones untouched" "$(cat "$unsigned"/*.tar.gz | cksum)" "$before"
for arch in aarch64 x86_64 universal; do
  t="pill-v$version-macos-$arch.tar.gz"
  has "  ... $arch's SHA-256 printed" "$tmp/out.all" "$(sha "$signed/$t")  $t"
done
lacks "  ... the password printed nowhere" "$tmp/out.all" "$password"
lacks "  ... nor in any program's environment" "$tmp/log.all" "LEAK"
is "  ... and given to notarytool submit alone" "$(grep -F -- "$password" "$tmp/log.all" | grep -vc "^xcrun notarytool submit .* --apple-id me@example.com --password $password --team-id $team --wait --timeout 30m --output-format json\$")" 0
is "  ... sent once an arch" "$(grep -c '^xcrun notarytool submit ' "$tmp/log.all")" 3
lacks "  ... and no wait where there is a ticket" "$tmp/log.all" "sleep"
is "  ... stapled once an arch" "$(grep -c '^xcrun stapler staple .*/PillNode.app$' "$tmp/log.all")" 3
is "  ... every signature by the Developer ID, hardened, timestamped, from the keychain" \
  "$(grep -- '--sign ' "$tmp/log.all" | grep -F -- "--sign $identity" | grep -- '--options runtime' | grep -- '--timestamp ' | grep -cF -- "--keychain $tmp/kc")" \
  "$(grep -c -- '--sign ' "$tmp/log.all")"

for arch in aarch64 x86_64 universal; do
  t="pill-v$version-macos-$arch"
  rm -rf "$tmp/x"; mkdir -p "$tmp/x"
  "$gtar" -xpzf "$signed/$t.tar.gz" -C "$tmp/x"
  r="$tmp/x/$t"
  show() { "$fake/codesign" -dvv "$1" 2>&1; "$fake/codesign" -d --entitlements - --xml "$1"; }
  for want in "pill cli" "pill-hub hub" "pill-dictation-worker dictation-worker com.apple.security.cs.disable-library-validation" "pill-node node com.apple.security.automation.apple-events" "pill-vm-darwin vm-darwin com.apple.security.virtualization" \
    "pill-vm-net vm-net" "cua/cua-driver cua-driver com.apple.security.device.screen-capture" "PillNode.app node com.apple.security.automation.apple-events" \
    "PillNode.app/Contents/MacOS/pill-vm-darwin vm-darwin com.apple.security.virtualization" "PillNode.app/Contents/Helpers/cua-driver cua-driver com.apple.security.device.screen-capture" \
    "pill-vm-krun vm-krun com.apple.security.hypervisor" "PillNode.app/Contents/MacOS/pill-vm-krun vm-krun com.apple.security.hypervisor"; do
    IFS=' ' read -r f id ent <<<"$want"
    case "$arch $f" in "x86_64 "*pill-vm-krun) [ ! -e "$r/$f" ] && ok "$arch: no $f" || bad "$arch: $f"; continue ;; esac
    show "$r/$f" >"$tmp/sig"
    if grep -qx "Identifier=dev.pill.$id" "$tmp/sig" && grep -qx "TeamIdentifier=$team" "$tmp/sig"; then ok "$arch: $f is dev.pill.$id, the team's"; else bad "$arch: $f: $(tr '\n' ' ' <"$tmp/sig")"; fi
    if [ -n "${ent:-}" ]; then has "  ... with its entitlement" "$tmp/sig" "<key>$ent</key>"; else lacks "  ... with no entitlement" "$tmp/sig" "<key>"; fi
  done
  exits "$arch: PillNode.app verifies once unpacked" 0 "$fake/codesign" --verify --strict --deep "$r/PillNode.app"
  [ -f "$r/PillNode.app/Contents/CodeResources" ] && ok "  ... its ticket with it" || bad "  ... no stapled ticket"
  # The same entries, modes and all, but for the signature and its ticket.
  listing() { "$gtar" -tvzf "$1" | awk '{ m = $1; o = $2; d = $4 " " $5; $1 = $2 = $3 = $4 = $5 = ""; print m, o, d, $0 }' | grep -v '/PillNode.app/Contents/\(_CodeSignature/\(CodeResources\)\{0,1\}\|CodeResources\)$'; }
  is "$arch: the entries, modes, owners and times of the unsigned one" "$(listing "$signed/$t.tar.gz")" "$(listing "$unsigned/$t.tar.gz")"
  # What is not code is not touched.
  for f in app/assets/Thing.class app/assets/short.bin "app/assets/a name with spaces.css" app/index.html LICENSE plugins/telegram/pill-plugin.json; do
    "$gtar" -xOzf "$unsigned/$t.tar.gz" "$t/$f" >"$tmp/was"
    cmp -s "$tmp/was" "$r/$f" && ok "$arch: $f as it was" || bad "$arch: $f changed"
  done
done
if [ -e "$tmp/x/pill-v$version-macos-universal/lib/libkrun.1.dylib" ]; then
  has "libkrun outside PillNode.app is signed" "$tmp/log.all" "extract/pill-v$version-macos-universal/lib/libkrun.1.dylib"
fi
# Sent: the signed code and PillNode.app, each at its own path; no more.
has "sent to Apple: the programs" "$log.sent" "./pill-hub"
has "  ... Cua Driver in its folder" "$log.sent" "./cua/cua-driver"
has "  ... libkrun in its" "$log.sent" "./lib/libkrun.1.dylib"
has "  ... PillNode.app" "$log.sent" "./PillNode.app/Contents/MacOS/pill-node"
if grep -Eq '^\./(app|plugins)/|LICENSE$|README' "$log.sent"; then bad "  ... and files that are not code"; else ok "  ... nothing that is not code"; fi
# The audit reads every Mach-O file, in the app and out of it.
for f in pill-sandbox-morph lib/libkrun.1.dylib PillNode.app/Contents/MacOS/pill-shim PillNode.app/Contents/MacOS/pill-printenv PillNode.app/Contents/Frameworks/libkrun.1.dylib PillNode.app/Contents/Helpers/cua-driver; do
  if grep -q "^codesign -dvv .*/pill-v$version-macos-aarch64/$f\$" "$tmp/log.all" && grep -q "^codesign --verify --strict .*/pill-v$version-macos-aarch64/$f\$" "$tmp/log.all"; then ok "audited: $f"; else bad "not audited: $f"; fi
done
for f in pill-hub lib/libkrun.1.dylib PillNode.app/Contents/MacOS/pill-node; do
  for slice in x86_64 arm64; do
    if grep -q "^codesign -dvv -a $slice .*/pill-v$version-macos-universal/$f\$" "$tmp/log.all"; then ok "audited: universal's $f, its $slice"; else bad "not audited: universal's $f, its $slice"; fi
  done
done
wait "$again" && ok "again, with an API key" || bad "again, with an API key: $(tail -n 5 "$tmp/out.again" | tr '\n' ' ')"
has "  ... which notarytool is given" "$tmp/log.again" "--key $p8 --key-id KEYID --issuer ISSUER --wait"
for arch in aarch64 x86_64 universal; do
  t="pill-v$version-macos-$arch.tar.gz"
  is "  ... $arch: the same signatures, the same bytes" "$(sha "$tmp/again/$t")" "$(sha "$signed/$t")"
done
is "  ... and the same record of the unsigned ones" "$(sha "$tmp/again/pill-v$version-macos-unsigned.sha256")" "$(sha "$signed/pill-v$version-macos-unsigned.sha256")"

# --------------------------------------------------------- ways to fail
for c in "adhoc|pill-hub|pill-hub is ad hoc signed" "team|pill-hub|pill-hub is signed by another team than $team (OTHERTEAM9)" "personal|pill-hub|(HVG39427R3)" \
  "development|pill-hub|pill-hub is not signed with a Developer ID Application" "no-runtime|pill-hub|pill-hub has no hardened runtime" "no-timestamp|pill-hub|pill-hub has no secure timestamp" \
  "any-library|pill-hub|pill-hub holds the entitlement com.apple.security.cs.disable-library-validation, which is pill-dictation-worker's alone" \
  "none|pill-dictation-worker|pill-dictation-worker is missing the entitlement com.apple.security.cs.disable-library-validation" \
  "false|pill-dictation-worker|pill-dictation-worker holds the entitlement com.apple.security.cs.disable-library-validation, but not as true" \
  "one-more|pill-dictation-worker|pill-dictation-worker holds an entitlement that is not its own (com.apple.security.cs.allow-dyld-environment-variables)" \
  "one-more-apart|pill-dictation-worker|pill-dictation-worker holds an entitlement that is not its own (" \
  "no-plist|pill-dictation-worker|pill-dictation-worker has entitlements that are no plist of keys" \
  "any-library-false|pill-hub|pill-hub holds the entitlement com.apple.security.cs.disable-library-validation, which is pill-dictation-worker's alone" \
  "no-plist|pill-hub|pill-hub has entitlements that are no plist of keys" "ents-unread|pill-hub|pill-hub's entitlements cannot be read" \
  "any-library|pill-vm-krun|pill-vm-krun holds the entitlement com.apple.security.cs.disable-library-validation, which is pill-dictation-worker's alone" \
  "none|$top/pill-vm-krun|$top: pill-vm-krun is missing the entitlement com.apple.security.hypervisor" \
  "false|$top/pill-vm-krun|$top: pill-vm-krun holds the entitlement com.apple.security.hypervisor, but not as true" \
  "ents-one|$top/pill-vm-krun|$top: pill-vm-krun holds the entitlement com.apple.security.hypervisor, but not as true" \
  "ents-string|$top/pill-vm-darwin|$top: pill-vm-darwin holds the entitlement com.apple.security.virtualization, but not as true" \
  "ents-comment|$top/pill-vm-darwin|$top: pill-vm-darwin is missing the entitlement com.apple.security.virtualization" \
  "false|PillNode.app/Contents/MacOS/pill-vm-krun|$top: PillNode.app/Contents/MacOS/pill-vm-krun holds the entitlement com.apple.security.hypervisor, but not as true" \
  "ents-cut|PillNode.app/Contents/MacOS/pill-vm-darwin|$top: PillNode.app/Contents/MacOS/pill-vm-darwin has entitlements that are no plist of keys" \
  "broken|pill-hub|pill-hub does not verify" "adhoc|pill-shim|PillNode.app/Contents/MacOS/pill-shim is ad hoc signed" "no-timestamp|libkrun.1.dylib|libkrun.1.dylib has no secure timestamp"; do
  IFS='|' read -r how f text <<<"$c"
  refused "the audit: $how ($f)" 1 "$text" FAKE_BAD="$f" FAKE_HOW="$how" FAKE_AT=audit -- "${common[@]}"
  case "$f" in pill-dictation-worker | *pill-vm-*) lacks "  ... by the audit, not as it was signed" "$tmp/err" "macos-sign.sh: " ;; esac
  lacks "  ... never sent to Apple" "$log" "notarytool"
done
refused "a dictation worker with one entitlement more is refused as it is signed" 1 "has the entitlement com.apple.security.cs.allow-dyld-environment-variables, which is not in " \
  FAKE_BAD=pill-dictation-worker FAKE_HOW=one-more -- "${common[@]}"
lacks "  ... before the audit" "$log" "codesign -dvv"
lacks "  ... never sent to Apple" "$log" "notarytool"
universal=("${common[@]}" --in "$slim" --arches universal) n_universal="pill-v$version-macos-universal"
for c in "adhoc|pill-hub (x86_64) is ad hoc signed" "team|pill-hub (x86_64) is signed by another team" "no-runtime|pill-hub (x86_64) has no hardened runtime" "no-timestamp|pill-hub (x86_64) has no secure timestamp"; do
  refused "the audit: ${c%%|*} in a universal program's other arch" 1 "${c#*|}" FAKE_BAD=pill-hub FAKE_SLICE=x86_64 FAKE_HOW="${c%%|*}" -- "${universal[@]}"
  lacks "  ... never sent to Apple" "$log" "notarytool"
done
refused "the audit: one entitlement more in a universal dictation worker's other arch" 1 "pill-dictation-worker (x86_64) holds an entitlement that is not its own (com.apple.security.cs.allow-dyld-environment-variables)" \
  FAKE_BAD=pill-dictation-worker FAKE_SLICE=x86_64 FAKE_HOW=one-more -- "${universal[@]}"
lacks "  ... never sent to Apple" "$log" "notarytool"
for h in krun:hypervisor darwin:virtualization; do
  refused "the audit: pill-vm-${h%%:*}'s entitlement false in a universal one's other arch" 1 "$n_universal: pill-vm-${h%%:*} (x86_64) holds the entitlement com.apple.security.${h#*:}, but not as true" \
    FAKE_BAD="$n_universal/pill-vm-${h%%:*}" FAKE_SLICE=x86_64 FAKE_HOW=false -- "${universal[@]}"
  lacks "  ... never sent to Apple" "$log" "notarytool"
done
refused "a program whose archs cannot be read" 1 "archs cannot be read" FAKE_LIPO=1 -- "${common[@]}"
stray_helper() { macho aarch64 "$1/PillNode.app/Contents/MacOS/pill-new-helper" new-helper; }
smalltar "$tmp/changed" stray_helper
refused "a program in PillNode.app that nothing signs" 1 "pill-new-helper does not verify" -- "${common[@]}" --in "$tmp/changed"
refused "notarization Invalid" 1 "was not notarized: Invalid" FAKE_NOTARY=Invalid -- "${common[@]}"
has "  ... Apple's log asked for" "$log" "xcrun notarytool log 11111111-2222-3333-4444-555555555555 --key $p8"
has "  ... and shown" "$tmp/out" "the notary log says why"
lacks "  ... nothing stapled" "$log" "stapler"
refused "no answer from the notary service" 1 "was not notarized: no answer" FAKE_NOTARY=silent -- "${common[@]}"
lacks "  ... no log of nothing asked for" "$log" "notarytool log"
refused "Accepted, but notarytool failed" 1 "was not notarized: Accepted (notarytool's exit 1)" FAKE_NOTARY=accepted-exit-1 -- "${common[@]}"
has "  ... Apple's log asked for" "$log" "xcrun notarytool log 11111111-2222-3333-4444-555555555555"
refused "still In Progress after the wait" 1 "was not notarized: In Progress" "FAKE_NOTARY=In Progress" -- "${common[@]}"
refused "the last of three arches Invalid: none is put in place" 1 "macos-universal was not notarized" FAKE_NOTARY=universal-invalid -- "${common[@]}" --in "$slim" --arches "aarch64 x86_64 universal"
is "  ... though the ones before it were taken" "$(grep -c "^notarization of .*: Accepted" "$tmp/out")" 2
refused "stapling fails every time" 1 "PillNode.app was not stapled" FAKE_STAPLE=99 -- "${common[@]}"
is "  ... tried five times" "$(grep -c '^xcrun stapler staple ' "$log")" 5
is "  ... twenty seconds apart" "$(grep '^sleep' "$log" | tr '\n' ' ')" "sleep 20 sleep 20 sleep 20 sleep 20 "
is "  ... sent to Apple once" "$(grep -c '^xcrun notarytool submit ' "$log")" 1
refused "stapling fails every time it is let" 1 "try 2 of 2 failed (exit 65)" FAKE_STAPLE=2 PILL_MACOS_STAPLE_ATTEMPTS=2 PILL_MACOS_STAPLE_RETRY_DELAY=0 -- "${common[@]}"
exits "a ticket that is late is waited for, each arch" 0 run FAKE_STAPLE=1 PILL_MACOS_STAPLE_RETRY_DELAY=3 -- "${common[@]}" --in "$slim" --arches "aarch64 x86_64 universal" --out "$tmp/late"
has "  ... saying so" "$tmp/err" "stapling pill-v$version-macos-universal: try 1 of 5 failed (exit 65)"
is "  ... each stapled on its second try" "$(grep -c '^xcrun stapler staple ' "$log")" 6
is "  ... after the wait asked for" "$(grep '^sleep' "$log" | tr '\n' ' ')" "sleep 3 sleep 3 sleep 3 "
is "  ... each sent to Apple once" "$(grep -c '^xcrun notarytool submit ' "$log")" 3
refused "Gatekeeper refuses it" 1 "Gatekeeper refuses PillNode.app (exit 3)" FAKE_SPCTL=rejected -- "${common[@]}"
refused "Gatekeeper takes it only for being off" 1 "does not take PillNode.app for notarized" FAKE_SPCTL=off-unknown -- "${common[@]}"
has "  ... its status shown" "$tmp/out" "assessments disabled"
refused "Gatekeeper, off, says it is not notarized" 1 "does not take PillNode.app for notarized" FAKE_SPCTL=off-unnotarized -- "${common[@]}"
exits "Gatekeeper, off, still finds it notarized" 0 run FAKE_SPCTL=off -- "${common[@]}" --out "$tmp/off"
# package.sh's modes, not every file in Helpers or every .dylib executable: a
# nested app's Info.plist, a framework's data. And a program that came 0644 is
# packed 0755.
nested() {
  local c="$1/PillNode.app/Contents"
  mkdir -p "$c/Helpers/Nested.app/Contents" "$c/Frameworks/Extra.framework/Resources"
  printf '<plist/>' >"$c/Helpers/Nested.app/Contents/Info.plist"
  printf 'not code' >"$c/Frameworks/Extra.framework/Resources/data.dylib"
  chmod 755 "$c/Helpers/Nested.app/Contents/Info.plist" "$c/Frameworks/Extra.framework/Resources/data.dylib"
  chmod 644 "$c/MacOS/pill-shim"
}
smalltar "$tmp/changed" nested
exits "a nested app and a framework in PillNode.app" 0 run -- "${common[@]}" --in "$tmp/changed" --out "$tmp/nested"
"$gtar" -tvzf "$tmp/nested/$top.tar.gz" >"$tmp/list"
for f in "-rw-r--r-- Helpers/Nested.app/Contents/Info.plist" "-rw-r--r-- Frameworks/Extra.framework/Resources/data.dylib" "-rwxr-xr-x MacOS/pill-shim" "-rwxr-xr-x Helpers/cua-driver" "-rwxr-xr-x Frameworks/libkrun.1.dylib"; do
  is "  ... ${f#* } packed ${f%% *}" "$(awk -v p="$top/PillNode.app/Contents/${f#* }" '$NF == p { print $1 }' "$tmp/list")" "${f%% *}"
done
# The tarball itself is checked, not the folder it was packed from: a tar that
# loses each file's x bits as it packs.
mkdir -p "$tmp/badtar"
cat >"$tmp/badtar/tar" <<FAKE
#!/bin/bash
for a; do [ "\$a" != -cf ] || exec "$(command -v "$gtar")" --mode=a-x,a+X "\$@"; done
exec "$(command -v "$gtar")" "\$@"
FAKE
chmod 755 "$tmp/badtar/tar"
refused "a tarball packed without its programs' +x" 1 "$top.tar.gz packs PillNode.app wrong" PATH="$tmp/badtar:$fake:$PATH" -- "${common[@]}"
has "  ... naming one" "$tmp/err" "Contents/MacOS/pill-node is missing or not an executable file"
# And its signature: a tar that packs one file more than was signed, which
# check-macos-app.sh has no word on.
mkdir -p "$tmp/straytar" "$tmp/stray/$top/PillNode.app/Contents/Resources"
printf 'not signed' >"$tmp/stray/$top/PillNode.app/Contents/Resources/stray"
cat >"$tmp/straytar/tar" <<FAKE
#!/bin/bash
for a; do [ "\$a" != -cf ] || exec "$(command -v "$gtar")" "\$@" -C "$tmp/stray" "$top/PillNode.app/Contents/Resources/stray"; done
exec "$(command -v "$gtar")" "\$@"
FAKE
chmod 755 "$tmp/straytar/tar"
refused "a tarball whose PillNode.app is not what was signed" 1 "$top.tar.gz: PillNode.app does not verify as unpacked" PATH="$tmp/straytar:$fake:$PATH" -- "${common[@]}"
has "  ... in codesign's words, of the copy unpacked" "$tmp/err" "/as-packed/$top/PillNode.app: a sealed resource is missing or invalid"
lacks "  ... which passes check-macos-app.sh" "$tmp/err" "packs PillNode.app wrong"
unreadable() { chmod 600 "$1/LICENSE"; }
smalltar "$tmp/changed" unreadable
refused "a file others cannot read" 1 "not world-readable: " -- "${common[@]}" --in "$tmp/changed"
refused "a ticket others cannot read" 1 "Contents/CodeResources" FAKE_STAPLE_MODE=600 -- "${common[@]}"
spaced() { macho aarch64 "$1/ odd  tool " odd; }
smalltar "$tmp/changed" spaced
exits "a program whose name has spaces at its ends" 0 run -- "${common[@]}" --in "$tmp/changed" --out "$tmp/spaced"
rm -rf "$tmp/x"; mkdir -p "$tmp/x"
"$gtar" -xpzf "$tmp/spaced/$top.tar.gz" -C "$tmp/x"
"$fake/codesign" -dvv "$tmp/x/$top/ odd  tool " >"$tmp/sig" 2>&1
has "  ... signed under it" "$tmp/sig" "TeamIdentifier=$team"
is "  ... and executable" "$(ls -l "$tmp/x/$top/ odd  tool " | cut -c1-10)" "-rwxr-xr-x"
work_left="$tmp/worktmp"
mkdir -p "$work_left"
exits "a failed run" 1 run TMPDIR="$work_left" FAKE_NOTARY=Invalid -- "${common[@]}" --out "$tmp/refused"
empty "  ... leaves no work folder" "$work_left"
locked() { chmod 555 "$1/cua" "$1/PillNode.app/Contents/Resources"; }
smalltar "$tmp/changed" locked
chmod -R u+w "$small/work"
exits "a failed run of a tarball with folders nobody may write to" 1 run TMPDIR="$work_left" FAKE_NOTARY=Invalid -- "${common[@]}" --in "$tmp/changed" --out "$tmp/refused"
empty "  ... nor does it" "$work_left"
exits "a good run" 0 run TMPDIR="$work_left" -- "${common[@]}" --out "$tmp/one"
empty "  ... nor does it" "$work_left"

# ------------------------------------------- macos-sign.sh's entitlements
sign() { env PATH="$fake:$PATH" PILL_MACOS_SIGN_IDENTITY="$1" "$BASH" "$2" "$3"; }
for h in krun:hypervisor darwin:virtualization; do
  n="pill-vm-${h%%:*}" ent="com.apple.security.${h#*:}"
  macho aarch64 "$tmp/m/$n" "$n"
  exits "macos-sign.sh: $n with an identity" 0 sign "$identity" "$here/macos-sign.sh" "$tmp/m/$n"
  has "  ... with its entitlements" "$tmp/out" "as dev.pill.vm-${h%%:*} ($identity, 1 entitlements from $n.entitlements)"
  "$fake/codesign" -d --entitlements - --xml "$tmp/m/$n" >"$tmp/sig"
  has "  ... $ent" "$tmp/sig" "<key>$ent</key>"
  macho aarch64 "$tmp/m/$n" "$n"
  : >"$log"
  exits "macos-sign.sh: $n ad hoc" 0 sign - "$here/macos-sign.sh" "$tmp/m/$n"
  is "  ... as it always was" "$(grep -- '--sign' "$log")" "codesign --force --sign - --identifier dev.pill.vm-${h%%:*} $tmp/m/$n"
  mkdir -p "$tmp/lone/scripts"
  cp "$here/macos-sign.sh" "$tmp/lone/scripts/"
  : >"$log"
  exits "macos-sign.sh: $n without its plist is refused" 1 sign "$identity" "$tmp/lone/scripts/macos-sign.sh" "$tmp/m/$n"
  has "  ... naming it" "$tmp/err" "no entitlements at $tmp/lone/scripts/../crates/node/vm/${h%%:*}/$n.entitlements"
  unsigned_yet
done
# pill-dictation-worker alone may load a library another team signed.
worker=pill-dictation-worker anylib=com.apple.security.cs.disable-library-validation
plist="$here/../crates/dictation-worker/$worker.entitlements"
is "$worker's plist holds that one key, and nothing else" "$(grep -o '<key>[^<]*</key>' "$plist" | tr '\n' ' ')" "<key>$anylib</key> "
# Both audits hold it, and every other program, to that by one function, in each script.
audits() { sed -n '/^entitlements_wrong() {/,/^}$/p' "$here/$1"; }
is "sign-macos-tarballs.sh and check-macos-signatures.sh check it alike" "$(audits sign-macos-tarballs.sh)" "$(audits check-macos-signatures.sh)"
[ -n "$(audits sign-macos-tarballs.sh)" ] && ok "  ... and both do" || bad "  ... and both do"
macho aarch64 "$tmp/m/$worker" "$worker"
exits "macos-sign.sh: $worker with an identity" 0 sign "$identity" "$here/macos-sign.sh" "$tmp/m/$worker"
has "  ... with its entitlement" "$tmp/out" "as dev.pill.dictation-worker ($identity, 1 entitlements from $worker.entitlements)"
has "  ... and the hardened runtime" "$log" "--options runtime"
macho aarch64 "$tmp/m/$worker" "$worker"
: >"$log"
exits "macos-sign.sh: $worker ad hoc" 0 sign - "$here/macos-sign.sh" "$tmp/m/$worker"
is "  ... with none" "$(grep -- '--sign' "$log")" "codesign --force --sign - --identifier dev.pill.dictation-worker $tmp/m/$worker"
exits "macos-sign.sh: $worker without its plist is refused" 1 sign "$identity" "$tmp/lone/scripts/macos-sign.sh" "$tmp/m/$worker"
has "  ... naming it" "$tmp/err" "no entitlements at $tmp/lone/scripts/../crates/dictation-worker/$worker.entitlements"
macho aarch64 "$tmp/m/pill-hub" pill-hub
: >"$log"
exits "macos-sign.sh: pill-hub with $worker's plist is refused" 1 env PILL_MACOS_SIGN_ENTITLEMENTS="$plist" PATH="$fake:$PATH" PILL_MACOS_SIGN_IDENTITY="$identity" "$BASH" "$here/macos-sign.sh" "$tmp/m/pill-hub"
has "  ... saying why" "$tmp/err" "only $worker may do without library validation"
lacks "  ... and is not signed" "$log" "--sign"
cp -Rp "$small/aarch64/$top/PillNode.app" "$tmp/m/PillNode.app"
node_app() { env PILL_MACOS_SIGN_ENTITLEMENTS="$1" PATH="$fake:$PATH" PILL_MACOS_SIGN_IDENTITY="$identity" "$BASH" "$here/macos-sign.sh" --node-app "$tmp/m/PillNode.app"; }
: >"$log"
exits "macos-sign.sh: PillNode.app with $worker's plist is refused" 1 node_app "$plist"
has "  ... saying why" "$tmp/err" "PillNode.app is not signed with $plist: only $worker may do without library validation"
lacks "  ... and nothing in it is signed" "$log" "--sign"
# The plist is read, not looked through: the key however it is written, and
# whatever its value; a file that is no plist is refused too.
custom="$tmp/custom.entitlements"
by_custom() { env PILL_MACOS_SIGN_ENTITLEMENTS="$custom" PATH="$fake:$PATH" PILL_MACOS_SIGN_IDENTITY="$identity" "$BASH" "$here/macos-sign.sh" "$tmp/m/pill-hub"; }
custom_is() { printf '<?xml version="1.0" encoding="UTF-8"?>\n<plist version="1.0">%s</plist>\n' "$1" >"$custom"; }
custom_refused() { # <what it is> <why>
  : >"$log"
  exits "macos-sign.sh: pill-hub with $1 is refused" 1 by_custom
  has "  ... saying why" "$tmp/err" "pill-hub is not signed with $custom: $2"
  lacks "  ... and is not signed" "$log" "--sign"
  exits "macos-sign.sh: PillNode.app with $1 is refused" 1 node_app "$custom"
  has "  ... saying why" "$tmp/err" "PillNode.app is not signed with $custom: $2"
  lacks "  ... and nothing in it is signed" "$log" "--sign"
}
alone="only $worker may do without library validation"
custom_is "<dict><key>${anylib%n}&#110;</key><true/></dict>"
custom_refused "that key, a letter as &#110;" "$alone"
custom_is "<dict><key>${anylib%n}&#x6e;</key><true/></dict>"
custom_refused "that key, a letter as &#x6e;" "$alone"
custom_is "<dict><key><![CDATA[${anylib%-*}]]>-${anylib##*-}</key><true/></dict>"
custom_refused "that key, part of it CDATA" "$alone"
custom_is "<dict><key>$anylib</key><false/></dict>"
custom_refused "that key, false" "$alone"
python3 -I -c '
import plistlib, sys
with open(sys.argv[1], "wb") as f:
    plistlib.dump({sys.argv[2]: True}, f, fmt=plistlib.FMT_BINARY)
' "$custom" "$anylib"
custom_refused "that key, in a binary plist" "$alone"
custom_is "<array><string>$anylib</string></array>"
custom_refused "an array" "it is no plist of keys"
printf 'no plist' >"$custom"
custom_refused "a file that is no plist" "it is no plist: "
custom_is "<dict><!-- never $anylib --><key>com.apple.security.automation.apple-events</key><true/></dict>"
: >"$log"
exits "macos-sign.sh: pill-hub with that key in a comment alone is signed" 0 by_custom
has "  ... with the plist" "$log" "--entitlements $custom"
macho aarch64 "$tmp/m/pill-hub" pill-hub
nodes="$here/../crates/node/pill-node.entitlements" events=com.apple.security.automation.apple-events
exits "macos-sign.sh: PillNode.app with its own plist is signed" 0 node_app "$nodes"
# What the signature holds is read as a plist, not looked through for a key:
# a program's and PillNode.app's alike.
read_back() { # <what is wrong> <what is said>
  macho aarch64 "$tmp/m/pill-node" pill-node
  exits "macos-sign.sh: pill-node, $1, is refused" 1 env FAKE_BAD=pill-node FAKE_HOW="$1" PATH="$fake:$PATH" PILL_MACOS_SIGN_IDENTITY="$identity" "$BASH" "$here/macos-sign.sh" "$tmp/m/pill-node"
  has "  ... saying so" "$tmp/err" "$2"
  lacks "  ... and is not said to be signed" "$tmp/out" "signed $tmp/m/pill-node"
  exits "macos-sign.sh: PillNode.app, $1, is refused" 1 env FAKE_BAD=PillNode.app FAKE_HOW="$1" PATH="$fake:$PATH" PILL_MACOS_SIGN_IDENTITY="$identity" "$BASH" "$here/macos-sign.sh" --node-app "$tmp/m/PillNode.app"
  has "  ... saying so" "$tmp/err" "$2"
  lacks "  ... and is not said to be signed" "$tmp/out" "signed $tmp/m/PillNode.app as "
}
read_back false "has the entitlement $events, but it is not true"
read_back ents-one "has the entitlement $events, but it is not true"
read_back ents-string "has the entitlement $events, but it is not true"
read_back ents-lost "is missing the entitlement $events"
read_back ents-comment "is missing the entitlement $events"
read_back none "is missing the entitlement com.apple.security.device.audio-input"
read_back any-library "has the entitlement $anylib, which is not in "
read_back ents-cut "are no plist: ExpatError"
read_back ents-unread "failed to read entitlements from "
# The Isolated VM's programs in PillNode.app, each against its own plist.
vm_read_back() { # <program> <what is wrong> <what is said>
  exits "macos-sign.sh: PillNode.app's $1, $2, is refused" 1 env FAKE_BAD="PillNode.app/Contents/MacOS/$1" FAKE_HOW="$2" PATH="$fake:$PATH" PILL_MACOS_SIGN_IDENTITY="$identity" "$BASH" "$here/macos-sign.sh" --node-app "$tmp/m/PillNode.app"
  has "  ... saying so" "$tmp/err" "PillNode.app/Contents/MacOS/$1$3"
  lacks "  ... and the app is not said to be signed" "$tmp/out" "signed $tmp/m/PillNode.app as "
}
for h in krun:hypervisor darwin:virtualization; do
  n="pill-vm-${h%%:*}" ent="com.apple.security.${h#*:}"
  for how in false ents-one ents-string; do vm_read_back "$n" "$how" " has the entitlement $ent, but it is not true (from "; done
  for how in none ents-comment; do vm_read_back "$n" "$how" " is missing the entitlement $ent (from "; done
  vm_read_back "$n" any-library " has the entitlement $anylib, which is not in "
  vm_read_back "$n" ents-cut " are no plist: ExpatError"
  vm_read_back "$n" ents-unread ": $tmp/m/PillNode.app/Contents/MacOS/$n: this signature cannot be read"
done
# Told to have no entitlements, the app has none; they keep theirs, read back.
exits "macos-sign.sh: PillNode.app told to have no entitlements" 0 node_app none
exits "  ... its pill-vm-krun without its own is refused" 1 env FAKE_BAD=PillNode.app/Contents/MacOS/pill-vm-krun FAKE_HOW=none PILL_MACOS_SIGN_ENTITLEMENTS=none PATH="$fake:$PATH" PILL_MACOS_SIGN_IDENTITY="$identity" "$BASH" "$here/macos-sign.sh" --node-app "$tmp/m/PillNode.app"
# `none`, said or by default, is no file of that name where it is run.
mkdir -p "$tmp/has-none"
printf 'no plist' >"$tmp/has-none/none"
by_none() (cd "$tmp/has-none" && env -u PILL_MACOS_SIGN_ENTITLEMENTS PATH="$fake:$PATH" PILL_MACOS_SIGN_IDENTITY="$identity" "$@" "$BASH" "$here/macos-sign.sh" --node-app "$tmp/m/PillNode.app")
exits "macos-sign.sh: PillNode.app, a file called none beside it, is signed" 0 by_none
has "  ... with its own entitlements" "$tmp/out" "signed $tmp/m/PillNode.app as dev.pill.node ($identity, entitlements from pill-node.entitlements)"
exits "  ... and told to have no entitlements" 0 by_none PILL_MACOS_SIGN_ENTITLEMENTS=none
has "  ... with none" "$tmp/out" "signed $tmp/m/PillNode.app as dev.pill.node ($identity)"
# Ad hoc: one that came signed is left alone; one that did not is signed, and read back.
adhoc_app() { env PATH="$fake:$PATH" FAKE_BAD=PillNode.app/Contents/MacOS/pill-vm-krun FAKE_HOW=none PILL_MACOS_SIGN_IDENTITY=- "$BASH" "$here/macos-sign.sh" --node-app "$tmp/m/PillNode.app"; }
: >"$log"
exits "macos-sign.sh: PillNode.app ad hoc keeps its pill-vm-krun as it came" 0 adhoc_app
lacks "  ... its entitlements not asked for" "$log" "codesign -d --entitlements"
macho aarch64 "$tmp/m/PillNode.app/Contents/MacOS/pill-vm-krun" pill-vm-krun
exits "  ... unsigned, it is signed and read back" 1 adhoc_app
has "  ... saying what is wrong" "$tmp/err" "pill-vm-krun is missing the entitlement com.apple.security.hypervisor"
# Without a python3 that runs, nothing is signed.
mkdir -p "$tmp/no-python"
printf '#!/bin/bash\nexit 1\n' >"$tmp/no-python/python3"
chmod 755 "$tmp/no-python/python3"
macho aarch64 "$tmp/m/pill-node" pill-node
macho aarch64 "$tmp/m/pill-hub" pill-hub
no_python() { env PATH="$tmp/no-python:$fake:$PATH" PILL_MACOS_SIGN_IDENTITY="$identity" "$@"; }
: >"$log"
exits "macos-sign.sh: pill-node without python3 is refused" 1 no_python "$BASH" "$here/macos-sign.sh" "$tmp/m/pill-node"
has "  ... saying why" "$tmp/err" "python3 is needed to read entitlements back"
lacks "  ... and is not signed" "$log" "--sign"
exits "macos-sign.sh: pill-hub, then pill-node, without python3 is refused" 1 no_python "$BASH" "$here/macos-sign.sh" "$tmp/m/pill-hub" "$tmp/m/pill-node"
has "  ... saying why" "$tmp/err" "python3 is needed to read entitlements back"
lacks "  ... and neither is signed" "$log" "--sign"
exits "macos-sign.sh: PillNode.app without python3 is refused" 1 no_python "$BASH" "$here/macos-sign.sh" --node-app "$tmp/m/PillNode.app"
has "  ... saying why" "$tmp/err" "python3 is needed to read entitlements back"
lacks "  ... and nothing in it is signed" "$log" "--sign"
# What has no entitlements to read back is signed without it.
exits "macos-sign.sh: pill-hub alone needs no python3" 0 no_python "$BASH" "$here/macos-sign.sh" "$tmp/m/pill-hub"
# Nor does PillNode.app ad hoc, whose VM programs came signed; one that did not
# is signed, so it does.
exits "macos-sign.sh: PillNode.app ad hoc, its VM's programs signed, needs none" 0 no_python PILL_MACOS_SIGN_IDENTITY=- "$BASH" "$here/macos-sign.sh" --node-app "$tmp/m/PillNode.app"
macho aarch64 "$tmp/m/PillNode.app/Contents/MacOS/pill-vm-krun" pill-vm-krun
: >"$log"
exits "  ... its pill-vm-krun unsigned, is refused" 1 no_python PILL_MACOS_SIGN_IDENTITY=- "$BASH" "$here/macos-sign.sh" --node-app "$tmp/m/PillNode.app"
has "  ... saying why" "$tmp/err" "python3 is needed to read entitlements back"
lacks "  ... and nothing in it is signed" "$log" "--sign"
# The Isolated VM's programs have theirs, whatever the app is told.
: >"$log"
exits "macos-sign.sh: PillNode.app told to have no entitlements, with the VM's programs, does" 1 no_python PILL_MACOS_SIGN_ENTITLEMENTS=none "$BASH" "$here/macos-sign.sh" --node-app "$tmp/m/PillNode.app"
has "  ... saying why" "$tmp/err" "python3 is needed to read entitlements back"
lacks "  ... and nothing in it is signed" "$log" "--sign"
rm -f "$tmp/m/PillNode.app/Contents/MacOS/pill-vm-krun" "$tmp/m/PillNode.app/Contents/MacOS/pill-vm-darwin"
exits "macos-sign.sh: nor does PillNode.app without them, told to have no entitlements" 0 no_python PILL_MACOS_SIGN_ENTITLEMENTS=none "$BASH" "$here/macos-sign.sh" --node-app "$tmp/m/PillNode.app"
exits "  ... with a file called none beside it" 0 by_none PATH="$tmp/no-python:$fake:$PATH" PILL_MACOS_SIGN_ENTITLEMENTS=none

# ------------------------------------------------------------ release.yml
job() { awk -v j="  $1:" '$0 == j { f = 1; print; next } f && /^  [^ #]/ { exit } f { print }' "$workflow"; }
step() { # <job> <step>: its run block
  job "$1" | awk -v s="      - name: $2" '$0 == s { f = 1; next } f && /^      - / { exit } f && /^        run: \|$/ { r = 1; next } r && /^        [^ ]/ { exit } r { sub(/^          /, ""); print }'
}
job sign-macos-tarballs >"$tmp/job"
has "release.yml: sign-macos-tarballs after the comparison" "$tmp/job" "    needs: [prepare, package-macos-universal, reproduce]"
has "  ... never in a dry run" "$tmp/job" "    if: needs.prepare.outputs.dry_run != 'true'"
has "  ... with the Apple secrets' environment" "$tmp/job" "    environment: apple-signing"
has "  ... on macOS" "$tmp/job" "    runs-on: pill-macos-15-xlarge"
has "  ... with a limit" "$tmp/job" "    timeout-minutes: 120"
has "  ... from the build's tarballs" "$tmp/job" "          name: dist-macos"
has "  ... into its own artifact" "$tmp/job" "          name: signed-macos-tarballs"
has "  ... which must hold something" "$tmp/job" "          if-no-files-found: error"
has "  ... no token left in the checkout" "$tmp/job" "          persist-credentials: false"
is "  ... every action pinned" "$(grep -E '^ *(- )?uses: ' "$tmp/job" | grep -Evc '@[0-9a-f]{40} # v')" 0
is "  ... the secrets given to one step alone" "$(grep -c 'APPLE_CERTIFICATE: ' "$tmp/job")" 1
# desktop's macOS leg asks for the same approval at the same moment, and signs
# nothing if a rebuild differs (a job `if` could run it all the same).
job desktop >"$tmp/job"
exits "release.yml: desktop after the comparison, as sign-macos-tarballs is" 0 grep -qxF "    needs: [prepare, app, build, package-macos-universal, reproduce]" "$tmp/job"
is "  ... with no condition of its own" "$(grep -c '^    if:' "$tmp/job")" 0
has "  ... its macOS leg in the Apple secrets' environment, on a tag" "$tmp/job" "    environment: \${{ matrix.key == 'macos' && needs.prepare.outputs.dry_run != 'true' && 'apple-signing' || '' }}"
for j in build build-macos package-macos-universal rebuild rebuild-macos repackage-macos-universal reproduce; do
  job "$j" >"$tmp/job"
  [ -s "$tmp/job" ] || bad "release.yml: no job $j"
  if grep -Eq 'APPLE_|apple-signing|PILL_MACOS_SIGN' "$tmp/job"; then bad "release.yml: $j signs with an identity"; else ok "release.yml: $j stays ad hoc signed"; fi
done
is "release.yml: dist-macos is package-macos-universal's, and no other job takes it but reproduce, sign and a dry run's check-dictation-workers and sums" "$(grep -cE 'name: dist-macos$' "$workflow")" 5
for want in "prepare|bash pill/scripts/tests/sign-macos-tarballs.sh" "desktop|/bin/bash pill/scripts/tests/sign-macos-tarballs.sh"; do
  job "${want%%|*}" >"$tmp/job"
  has "release.yml: ${want%%|*} runs these tests" "$tmp/job" "        run: ${want#*|}"
done

# GitHub holds a job for approval up to 30 days, and a run 35 in all: what is
# taken after the approval is kept 35, counted from its upload. Every upload is
# named here, so a new one has to be decided on.
exits "release.yml, vm-image.yml: every artifact taken after the approval is kept 35 days, and none is empty" 0 python3 -I - "$workflow" "$vm_workflow" <<'PY'
import re, sys
want = [
    {
        "pill-release": "35",
        "app-dist": "35",
        "dist-${{ matrix.key }}": "35",
        "bin-${{ matrix.key }}": "35",
        "dist-macos": "35",
        "bin-macos": "35",
        "signed-macos-tarballs": "35",
        "desktop-${{ matrix.key }}": "35",
        # Made once all is signed, and taken at once.
        "release-dist": "30",
        # Its provenance, made and taken right after it.
        "release-attestation": "30",
        # Taken before the approval alone, by the next job.
        "part-macos-${{ matrix.key }}": "7",
        "rebuild-dist-${{ matrix.key }}": "7",
        "rebuild-part-macos-${{ matrix.key }}": "7",
        "rebuild-dist-macos": "7",
    },
    {
        "vmimage-${{ matrix.arch }}": "35",
        "vmimage-sources-${{ matrix.arch }}": "35",
    },
]
for path, kept in zip(sys.argv[1:], want):
    lines = open(path, encoding="utf-8").read().splitlines(keepends=True)
    text = "".join(line for line in lines if not line.lstrip().startswith("#"))
    got, uploads = {}, 0
    for step in re.split(r"^      - ", text, flags=re.M)[1:]:
        if "actions/upload-artifact" not in step:
            continue
        uploads += 1
        name = re.findall(r"^          name: (.*)$", step, re.M)
        days = re.findall(r"^          retention-days: (.*)$", step, re.M)
        assert len(name) == 1 and len(days) == 1, f"{path}: an upload needs one name and one retention-days:\n{step}"
        assert name[0] not in got, f"{path}: {name[0]} is uploaded twice"
        got[name[0]] = days[0]
        assert re.search(r"^          if-no-files-found: error$", step, re.M), f"{path}: {name[0]} may be uploaded empty"
    assert uploads == text.count("actions/upload-artifact"), f"{path}: an upload was not read"
    assert got == kept, f"{path}: {sorted(set(got.items()) ^ set(kept.items()))}"
PY

job sums >"$tmp/job"
lacks "sums: no pattern that takes both macOS artifacts" "$tmp/job" "pattern: dist-*"
exits "sums: one source for the macOS tarballs, and its condition in every state" 0 python3 -I - "$tmp/job" <<'PY'
import itertools, re, sys
text = open(sys.argv[1], encoding="utf-8").read()
needs = re.search(r"^    needs: \[(.*)\]$", text, re.M).group(1).split(", ")
want = {"prepare", "build", "package-macos-universal", "reproduce", "sign-macos-tarballs", "desktop", "check-dictation-workers", "vm-image", "upgrade-rollback", "harness-smoke", "brand-icons", "connect-matrix"}
assert set(needs) == want, needs

def evaluate(expr, results, dry, cancelled=False):
    expr = expr.strip()
    if expr.startswith("${{"):
        expr = expr[3:-2]
    expr = expr.replace("!cancelled()", repr(not cancelled))
    expr = re.sub(r"needs\.prepare\.outputs\.dry_run", lambda m: repr(dry), expr)
    expr = re.sub(r"needs\.([a-z-]+)\.result", lambda m: repr(results[m.group(1)]), expr)
    expr = expr.replace("&&", " and ").replace("||", " or ")
    assert not re.search(r"needs\.|\w\(", expr), expr
    return eval(" ".join(expr.split()), {"__builtins__": {}})

cond = re.search(r"^    if: >-\n((?:      .*\n)+)", text, re.M).group(1)
good = dict.fromkeys(needs, "success")
assert evaluate(cond, good, "false")
assert not evaluate(cond, good, "false", cancelled=True)
assert evaluate(cond, {**good, "sign-macos-tarballs": "skipped"}, "true")
# A tag is never released unsigned, whatever stopped the signing.
for result in ("skipped", "failure", "cancelled"):
    assert not evaluate(cond, {**good, "sign-macos-tarballs": result}, "false"), result
for result in ("failure", "cancelled"):
    assert not evaluate(cond, {**good, "sign-macos-tarballs": result}, "true"), result
for need, result, dry in itertools.product(want - {"sign-macos-tarballs"}, ("failure", "cancelled", "skipped"), ("true", "false")):
    for sign in ("success", "skipped"):
        assert not evaluate(cond, {**good, "sign-macos-tarballs": sign, need: result}, dry), (need, result, dry)

# What is downloaded into dist, for a tag and for a dry run.
artifacts = ["dist-linux-x86_64", "dist-linux-aarch64", "dist-macos", "signed-macos-tarballs"]
steps = re.split(r"^      - ", text, flags=re.M)[1:]
for dry, macos in (("true", "dist-macos"), ("false", "signed-macos-tarballs")):
    taken = []
    for step in steps:
        if "actions/download-artifact@" not in step or not re.search(r"^          path: dist$", step, re.M):
            continue
        when = re.search(r"^        if: (.*)$", step, re.M)
        if when and not evaluate(when.group(1), good, dry):
            continue
        name = re.search(r"^          (name|pattern): (.*)$", step, re.M)
        glob = re.escape(name.group(2)).replace(r"\*", ".*")
        taken += [a for a in artifacts if re.fullmatch(glob, a)]
    assert sorted(taken) == sorted(["dist-linux-x86_64", "dist-linux-aarch64", macos]), (dry, taken)
PY

# The Sums step itself, on a dist with and without each macOS tarball.
step sums Sums >"$tmp/sums.sh"
[ -s "$tmp/sums.sh" ] && ok "sums: its step is found" || bad "sums: no Sums run block"
mkdir -p "$tmp/sums/dist" "$tmp/rt/tools"
printf '#!/bin/sh\n[ "$*" = "sums --dist dist" ] && ls dist >dist/SHA256SUMS\n' >"$tmp/rt/tools/pill-release"
sums() { (cd "$tmp/sums" && RUNNER_TEMP="$tmp/rt" GITHUB_STEP_SUMMARY="$tmp/summary" VERSION="$version" DRY_RUN="${1:-false}" "$BASH" -e "$tmp/sums.sh"); }
cp "$signed"/* "$tmp/sums/dist/"
exits "sums: without the mobile apps' web UI" 1 sums
has "  ... naming it" "$tmp/out" "no pill-web-ui-v$version.zip"
exits "sums: without it, in a dry run" 1 sums true
echo ui >"$tmp/sums/dist/pill-web-ui-v$version.zip"
exits "sums: with all three" 0 sums
has "  ... and the unsigned ones' SHA-256" "$tmp/sums/dist/SHA256SUMS" "pill-v$version-macos-unsigned.sha256"
rm "$tmp/sums/dist/pill-v$version-macos-unsigned.sha256"
exits "sums: without those, on a tag" 1 sums
has "  ... naming it" "$tmp/out" "no pill-v$version-macos-unsigned.sha256"
exits "sums: without those, in a dry run" 0 sums true
cp "$signed/pill-v$version-macos-unsigned.sha256" "$tmp/sums/dist/"
for arch in aarch64 x86_64 universal; do
  mv "$tmp/sums/dist/pill-v$version-macos-$arch.tar.gz" "$tmp/held"
  exits "sums: without $arch's" 1 sums
  has "  ... naming it" "$tmp/out" "no pill-v$version-macos-$arch.tar.gz"
  mv "$tmp/held" "$tmp/sums/dist/pill-v$version-macos-$arch.tar.gz"
done

# The signing step, run as the workflow does against a stand-in `security`.
step sign-macos-tarballs "Sign, notarize and repack macOS tarballs" >"$tmp/step.sh"
[ -s "$tmp/step.sh" ] && ok "the signing step is found" || bad "no signing step's run block"
cat >"$fake/security" <<'FAKE'
#!/bin/bash
echo "security $1" >>"$FAKE_LOG"
case "$1" in
  # Started by the step's own shell: told to stop, as a cancelled job's is,
  # or its pid kept for the test to do so.
  set-key-partition-list)
    echo "$PPID" >"$FAKE_LOG.step"
    [ -z "${FAKE_TERM:-}" ] || kill -TERM "$PPID"
    ;;
  create-keychain) for f; do :; done; : >"$f" ;;
  delete-keychain) rm -f "$2" ;;
  import) [ "$(cat "$2")" = p12-secret ] || exit 1 ;;
  find-identity) echo "  1) AAAA \"${FAKE_IDENTITY:-Developer ID Application: Example Corp (EXAMPLETE1)}\"" ;;
  list-keychains)
    if [ "$#" -gt 3 ]; then { printf 'searched'; printf ' [%s]' "${@:5}"; echo; } >>"$FAKE_LOG"
    else printf '    "/Users/a b/login.keychain-db"\n    "/Library/Keychains/*.keychain"\n'; fi
    ;;
esac
FAKE
chmod 755 "$fake/security"
b64() { printf '%s' "$1" | base64; }
# In variables: bash 3.2 prints the text of a command that a signal ended.
p12_given="$(b64 p12-secret)" p12_password=cert-secret p8_given="$(b64 p8-secret)"
signstep() { # [VAR=value...]
  : >"$log"
  rm -rf "$tmp/runner"
  mkdir -p "$tmp/runner"
  cp -R "$slim" "$tmp/runner/unsigned"
  (cd "$repo" && env PATH="$fake:$PATH" RUNNER_TEMP="$tmp/runner" VERSION="$version" \
    APPLE_CERTIFICATE="$p12_given" APPLE_CERTIFICATE_PASSWORD="$p12_password" APPLE_SIGNING_IDENTITY="$identity" APPLE_TEAM_ID="$team" \
    APPLE_API_KEY_ID=KEYID APPLE_API_ISSUER_ID=ISSUER APPLE_API_KEY_P8="$p8_given" APPLE_ID= APPLE_PASSWORD= "$@" "$BASH" -e "$tmp/step.sh")
}
no_secret() { # after a run of the step
  if cat "$tmp/out" "$tmp/err" | grep -qF -e p12-secret -e cert-secret -e p8-secret -e app-specific-secret -e "$p12_given" -e "$p8_given"; then bad "  ... printed a secret"; else ok "  ... no secret printed"; fi
  if find "$tmp/runner" \( -name '*.p12' -o -name '*.p8' -o -name '*.keychain-db' \) | grep -q .; then bad "  ... a key left on the runner"; else ok "  ... no key left on the runner"; fi
}
exits "the script on the same tarballs" 0 run -- --in "$slim" --out "$tmp/slim-signed" --version "$version" --team-id "$team" "${api[@]}"
exits "the signing step, with an API key" 0 signstep
for arch in aarch64 x86_64 universal; do
  t="pill-v$version-macos-$arch.tar.gz"
  is "  ... $arch: what the script makes" "$(sha "$tmp/runner/signed/$t")" "$(sha "$tmp/slim-signed/$t")"
done
no_secret
is "  ... its keychain first, those already searched kept whole" "$(grep '^searched' "$log")" "searched [$tmp/runner/signing.keychain-db] [/Users/a b/login.keychain-db] [/Library/Keychains/*.keychain]"
exits "the signing step, cancelled" 143 signstep FAKE_TERM=1
unsigned_yet
no_secret
# Cancelled while the script waits on Apple: the step must not wait for it, as
# the runner kills what has not stopped within seconds.
soon() { # <seconds> <command...>: until it passes
  local tries=$(($1 * 10)); shift
  while ! "$@" 2>/dev/null; do
    [ "$tries" -gt 0 ] || return 1
    tries=$((tries - 1)); sleep 0.1
  done
}
rm -f "$log.step" "$log.hang"
signstep FAKE_HANG=1 >"$tmp/out" 2>"$tmp/err" &
step=$!
if soon 60 test -s "$log.hang"; then
  ok "the signing step, waiting on Apple"
  [ -f "$tmp/runner/signing.keychain-db" ] && [ -f "$tmp/runner/notary/AuthKey.p8" ] && ok "  ... with its keychain and API key on the disk" || bad "  ... with no keychain or API key to clean up"
  told=$SECONDS
  kill -TERM "$(cat "$log.step")"
  wait "$step"; got=$?
  took=$((SECONDS - told))
  is "  ... and told to stop, stops" "$got" 143
  [ "$took" -le 5 ] && ok "  ... at once, not when Apple answers" || bad "  ... only after ${took}s"
  kill -0 "$(cat "$log.hang")" 2>/dev/null && ok "  ... Apple's answer still to come" || bad "  ... only once the program it ran had ended"
  no_secret
  # What it left running ends before the next test, which has the same log.
  kill "$(cat "$log.hang")" 2>/dev/null
  left_over() { [ -z "$(find "$tmp/runner/signed" -name '.signing.*')" ]; }
  soon 20 left_over && ok "  ... the script it left ends too, putting nothing out" || bad "  ... the script it left is still running"
  empty "  ... nothing signed is left" "$tmp/runner/signed"
else
  bad "the signing step never came to wait on Apple: $(tail -n 5 "$tmp/err" | tr '\n' ' ')"
  kill "$step" 2>/dev/null; wait "$step"
fi
exits "the signing step, with an Apple ID" 0 signstep APPLE_API_KEY_ID= APPLE_API_ISSUER_ID= APPLE_API_KEY_P8= APPLE_ID=me@example.com APPLE_PASSWORD="$password"
has "  ... its password given to notarytool" "$log" "--apple-id me@example.com --password $password --team-id $team"
lacks "  ... and in no program's environment" "$log" "LEAK"
no_secret
for c in "APPLE_CERTIFICATE is not set|APPLE_CERTIFICATE=" "APPLE_CERTIFICATE_PASSWORD is not set|APPLE_CERTIFICATE_PASSWORD=" "APPLE_SIGNING_IDENTITY is not set|APPLE_SIGNING_IDENTITY=" \
  "APPLE_TEAM_ID is not set|APPLE_TEAM_ID=" "is a personal team's|APPLE_TEAM_ID=HVG39427R3" "needs all of|APPLE_API_ISSUER_ID=" \
  "APPLE_CERTIFICATE is a personal team's|FAKE_IDENTITY=Developer ID Application: A Person (HVG39427R3)" "holds no Developer ID Application|FAKE_IDENTITY=Apple Development: A Person (EXAMPLETE1)"; do
  exits "the signing step: ${c%%|*}" 1 signstep "${c#*|}"
  has "  ... saying so" "$tmp/out" "${c%%|*}"
  unsigned_yet
  no_secret
done
exits "the signing step: no notary credentials" 1 signstep APPLE_API_KEY_ID= APPLE_API_ISSUER_ID= APPLE_API_KEY_P8=
has "  ... saying so" "$tmp/out" "no notarization credentials"

echo "sign-macos-tarballs: $passed passed, $failed failed"
[ "$failed" = 0 ]
