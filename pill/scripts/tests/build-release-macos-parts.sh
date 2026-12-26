#!/usr/bin/env bash
# Tests of build-release.sh's PILL_MACOS_PART: the macOS release built in
# parts (each arch's programs on a machine of its own, then joined), offline
# and on any system. build-release.sh, package.sh, make-macos-node-app.sh,
# macos-sign.sh and check-macos-app.sh are the real ones, in a stand-in
# checkout; cargo, rustc, rustup, codesign, lipo, the Isolated VM's builds and
# Cua Driver's fetch are stand-ins whose output turns on what they are given
# alone. Checks:
#   - joined, the three tarballs are byte for byte the ones a build in one go
#     packs, made in other checkouts and through artifacts that keep no mode;
#   - a part builds its own arch and nothing else, and packs no tarball; the
#     join compiles nothing and needs no secret;
#   - a part that is missing, another version's, another arch's or holds more
#     than its programs (a link, a device, a name that leads out), or that
#     GNU tar and Python read differently, stops the join before it is
#     unpacked, and so does a program missing from it;
#   - the values and knobs that are refused.
#
#   bash pill/scripts/tests/build-release-macos-parts.sh
#   /bin/bash pill/scripts/tests/build-release-macos-parts.sh   # macOS's bash 3.2
set -uo pipefail
here="$(cd "$(dirname "$0")/.." && pwd)"
repo="$(cd "$here/../.." && pwd)"
tmp="$(mktemp -d "${TMPDIR:-/tmp}/pill-macos-parts-test.XXXXXX")" || exit 1
[ -n "$tmp" ] || exit 1
tmp="$(cd "$tmp" && pwd -P)" || exit 1
[ -n "$tmp" ] || exit 1
trap 'rm -rf "$tmp"' EXIT
umask 022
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
gtar=tar
tar --version 2>/dev/null | grep -q 'GNU tar' || gtar=gtar
for tool in "$gtar" python3; do
  command -v "$tool" >/dev/null 2>&1 || { echo "build-release-macos-parts tests: $tool is needed" >&2; exit 1; }
done

version=1.2.3
export SOURCE_DATE_EPOCH=1700000000 CALLS="$tmp/calls"

# ------------------------------------------------------------- stand-ins
fake="$tmp/fake"
mkdir -p "$fake"
# A program: Mach-O's first bytes, then what it was made from.
cat >"$fake/macho" <<'FAKE'
#!/bin/bash
mkdir -p "$(dirname "$1")"
printf '\317\372\355\376\014\000\000\001\n%s\n' "$2" >"$1"
chmod 755 "$1"
FAKE
cat >"$fake/codesign" <<'FAKE'
#!/bin/bash
mode="" id="" f=""
while [ "$#" -gt 0 ]; do
  case "$1" in
    --sign) mode=sign; shift ;;
    --verify) mode=verify ;;
    -dv) mode=show ;;
    --identifier) id="$2"; shift ;;
    --entitlements | --options) shift ;;
    -*) ;;
    *) f="$1" ;;
  esac
  shift
done
p="$f"; [ ! -d "$f" ] || p="$f/Contents/MacOS/pill-node"
[ -f "$p" ] || exit 1
body() { LC_ALL=C sed '/^@sig /d' "$p"; }
case "$mode" in
  sign)
    { body; echo "@sig id=${id:-$(basename "$f")} sum=$(body | cksum)"; } >"$p.signed"
    cat "$p.signed" >"$p"; rm -f "$p.signed"
    if [ -d "$f" ]; then
      mkdir -p "$f/Contents/_CodeSignature"
      (cd "$f/Contents" && find . -type f ! -path './_CodeSignature/*' -exec cksum {} + | LC_ALL=C sort -k3) >"$f/Contents/_CodeSignature/CodeResources"
    fi ;;
  verify) grep -qa "^@sig .*sum=$(body | cksum)\$" "$p" ;;
  show) echo "Identifier=$(LC_ALL=C sed -n 's/^@sig id=\([^ ]*\) .*/\1/p' "$p")" >&2 ;;
esac
FAKE
# The two halves, in the order given, without their signatures (lipo drops them).
cat >"$fake/lipo" <<'FAKE'
#!/bin/bash
[ "$1 $2 $#" = "-create -output 5" ] && [ -x "$4" ] && [ -x "$5" ] || exit 1
echo "lipo $(basename "$3")" >>"$CALLS"
{ printf '\312\376\272\276\000\000\000\002\n'; LC_ALL=C sed '/^@sig /d' "$4"; LC_ALL=C sed '/^@sig /d' "$5"; } >"$3"
chmod 755 "$3"
FAKE
cat >"$fake/cargo" <<'FAKE'
#!/bin/bash
[ "$1" != --version ] || { echo "cargo 0.0.0"; echo "cargo --version" >>"$CALLS"; exit 0; }
t="" m=""
while [ "$#" -gt 0 ]; do case "$1" in --target) t="$2"; shift ;; --manifest-path) m="$2"; shift ;; esac; shift; done
where="$(dirname "$m")"
echo "cargo ${where##*/pill} $t" >>"$CALLS"
case "$where" in
  */crates/node) bins="pill-node pill-shim pill-printenv" ;;
  *) bins="$FAKE_BINS" ;;
esac
for b in $bins; do
  macho "$where/target/$t/release/$b" "$b for $t, cgu $CARGO_PROFILE_RELEASE_CODEGEN_UNITS, ${PILL_HUB_GOOGLE_ANTIGRAVITY_CLIENT_SECRET-none} ${PILL_TELEGRAM_API_ID-none}"
done
FAKE
printf '#!/bin/bash\necho "rustc $*" >>"$CALLS"\necho "rustc 0.0.0"\n' >"$fake/rustc"
printf '#!/bin/bash\nexit 0\n' >"$fake/rustup"
chmod 755 "$fake"/*
FAKE_BINS="$(sed -n 's/^bins=(\(.*\))$/\1/p' "$here/build-release.sh")"
export FAKE_BINS
case "$FAKE_BINS" in "pill pill-hub "*) ok "build-release.sh's programs are read" ;; *) bad "build-release.sh's programs are read: '$FAKE_BINS'" ;; esac

checkout() { # <dir>: a stand-in checkout; its fixed link is this test's own
  local p="$1/pill"
  mkdir -p "$p/scripts" "$p/desktop" "$p/crates/node/vm/krun" "$p/crates/node/vm/darwin" "$p/crates/node/vm/net"
  (cd "$repo" && "$gtar" -cf - LICENSE NOTICE THIRD_PARTY_NOTICES.md pill/README.md pill/packaging pill/plugins pill/desktop/icons) | "$gtar" -xf - -C "$1"
  for f in package.sh make-macos-node-app.sh macos-sign.sh check-macos-app.sh; do cp "$here/$f" "$p/scripts/"; done
  sed "s#/tmp/pill-release-src#$tmp/link#" "$here/build-release.sh" >"$p/scripts/build-release.sh"
  cat >"$p/scripts/sync-cua-driver.sh" <<'FAKE'
while [ "$#" -gt 0 ]; do case "$1" in --target) t="$2"; shift ;; --out-dir) o="$2"; shift ;; esac; shift; done
for b in cua-driver cua-cursor-theme; do macho "$o/$b" "$b for $t"; codesign --sign x --identifier "cua.$b" "$o/$b"; done
FAKE
  cat >"$p/crates/node/vm/krun/libkrun.sh" <<'FAKE'
echo libkrun >>"$CALLS"; mkdir -p "$2"
FAKE
  cat >"$p/crates/node/vm/krun/build.sh" <<'FAKE'
macho "$2/pill-vm-krun" "krun $6"; macho "$2/lib/libkrun.1.dylib" "libkrun $6"
for f in "$2/pill-vm-krun" "$2/lib/libkrun.1.dylib"; do codesign --sign - "$f"; done
echo licence >"$2/lib/LICENSE-libkrun"; echo notice >"$2/lib/NOTICE-libkrun"
FAKE
  cat >"$p/crates/node/vm/darwin/build.sh" <<'FAKE'
macho "$2/pill-vm-darwin" "darwin $PILL_VM_DARWIN_ARCH"; codesign --sign - "$2/pill-vm-darwin"
FAKE
  cat >"$p/crates/node/vm/net/build.sh" <<'FAKE'
macho "$2/pill-vm-net" "net $4 $6"; codesign --sign - "$2/pill-vm-net"; echo licences >"$2/LICENSES-pill-vm-net.txt"
FAKE
}
for c in whole arm intel join; do checkout "$tmp/$c"; done
mkdir -p "$tmp/app/assets"
printf '<!doctype html>' >"$tmp/app/index.html"
printf 'body {}' >"$tmp/app/assets/a.css"
ag=ag-canary tg_id=1234567 tg_hash=0123456789abcdef0123456789abcdef
br() { # <checkout> [VAR=value...] -- <arguments>: build-release.sh, no secret but those given
  local c="$1"; shift
  local -a vars
  vars=()
  while [ "$1" != -- ]; do vars+=("$1"); shift; done
  shift
  : >"$CALLS"
  env -u PILL_RELEASE_MODE -u PILL_MACOS_ARCHES -u PILL_MACOS_PART -u PILL_BUILD_VERSION -u PILL_PACKAGE_ALLOW_MISSING -u PILL_ALLOW_MISSING_PROVIDER_SECRETS \
    -u PILL_HUB_GOOGLE_ANTIGRAVITY_CLIENT_SECRET -u PILL_TELEGRAM_API_ID -u PILL_TELEGRAM_API_HASH -u PILL_PREBUILT_APP_DIST -u PILL_LIBKRUN_CACHE_DIR \
    -u PILL_MACOS_SIGN_IDENTITY -u PILL_VM_SIGN_IDENTITY -u PILL_MACOS_NOTARY_PROFILE -u APPLE_API_KEY -u RUSTC_WRAPPER -u CARGO_BUILD_RUSTC_WRAPPER \
    PATH="$fake:$PATH" ${vars[@]+"${vars[@]}"} "$BASH" "$tmp/$c/pill/scripts/build-release.sh" "$@"
}
secrets=(PILL_HUB_GOOGLE_ANTIGRAVITY_CLIENT_SECRET=$ag PILL_TELEGRAM_API_ID=$tg_id PILL_TELEGRAM_API_HASH=$tg_hash)

# --------------------------------------------- in one go, and in parts
exits "in one go, as ever" 0 br whole "${secrets[@]}" -- "$version" macos "$tmp/app" "$tmp/o-whole"
is "  ... three tarballs" "$(cd "$tmp/o-whole/dist" && echo *)" "pill-v$version-macos-aarch64.tar.gz pill-v$version-macos-universal.tar.gz pill-v$version-macos-x86_64.tar.gz"
mkdir -p "$tmp/parts"
for a in aarch64 x86_64; do
  case "$a" in aarch64) c=arm ;; x86_64) c=intel ;; esac
  exits "$a's part, with no web app" 0 br "$c" "${secrets[@]}" PILL_MACOS_PART=$a -- "$version" macos "$tmp/o-$c"
  is "  ... its target alone compiled" "$(sed -n 's/^cargo .* //p' "$CALLS" | sort -u)" "$a-apple-darwin"
  is "  ... both workspaces" "$(grep -c "^cargo .* $a-apple-darwin" "$CALLS")" 2
  is "  ... libkrun on Apple silicon alone" "$(grep -c '^libkrun$' "$CALLS")" "$([ "$a" = aarch64 ] && echo 1 || echo 0)"
  if [ ! -e "$tmp/o-$c/dist" ] && [ ! -e "$tmp/o-$c/bin/$a/PillNode.app" ] && ! grep -q '^lipo' "$CALLS"; then ok "  ... no tarball, no app, no universal"; else bad "  ... no tarball, no app, no universal"; fi
  is "  ... one part" "$(cd "$tmp/o-$c/part" && echo *)" "pill-v$version-macos-$a-part.tar"
  # As a workflow's artifact brings it: no mode of its own.
  install -m 0600 "$tmp/o-$c/part/pill-v$version-macos-$a-part.tar" "$tmp/parts/"
done
join() { br join PILL_MACOS_PART=join "$@"; }
exits "joined, with no secret" 0 join -- --parts "$tmp/parts" "$version" macos "$tmp/app" "$tmp/o-join"
if grep -Eq '^(cargo|rustc|libkrun)' "$CALLS"; then bad "  ... nothing compiled: $(cat "$CALLS")"; else ok "  ... nothing compiled"; fi
is "  ... the same three tarballs" "$(cd "$tmp/o-join/dist" && echo *)" "$(cd "$tmp/o-whole/dist" && echo *)"
for a in aarch64 x86_64 universal; do
  t="pill-v$version-macos-$a.tar.gz"
  if cmp "$tmp/o-whole/dist/$t" "$tmp/o-join/dist/$t" 2>"$tmp/err"; then ok "  ... $a: byte for byte the one built in one go"; else bad "  ... $a: byte for byte the one built in one go: $(cat "$tmp/err")"; fi
done
# (ls -l's mode alone: macOS adds an @ for a file with extended attributes.)
is "  ... and the programs the desktop app takes, modes too" \
  "$(cd "$tmp/o-join/bin" && find . -type f -exec ls -l {} + | awk '{ print substr($1, 1, 10), $NF }' | sort -k2; cd "$tmp/o-join/bin" && find . -type f -exec cksum {} + | sort -k3)" \
  "$(cd "$tmp/o-whole/bin" && find . -type f -exec ls -l {} + | awk '{ print substr($1, 1, 10), $NF }' | sort -k2; cd "$tmp/o-whole/bin" && find . -type f -exec cksum {} + | sort -k3)"
"$gtar" -tzf "$tmp/o-join/dist/pill-v$version-macos-universal.tar.gz" >"$tmp/list"
has "  ... PillNode.app in it" "$tmp/list" "pill-v$version-macos-universal/PillNode.app/Contents/MacOS/pill-node"
# The comparison sees a difference: one byte of one program of one part.
cp -R "$tmp/parts" "$tmp/parts-changed"
rm -rf "$tmp/edit"; mkdir -p "$tmp/edit"
retar() { "$gtar" -C "$tmp/edit" -cf "$1/pill-v$version-macos-$2-part.tar" "$3"; }
unpart() { rm -rf "$tmp/edit"; mkdir -p "$tmp/edit"; "$gtar" -xpf "$tmp/parts/pill-v$version-macos-$1-part.tar" -C "$tmp/edit"; }
unpart x86_64
printf 'x\n' >>"$tmp/edit/bin/x86_64/pill-gateway"
retar "$tmp/parts-changed" x86_64 bin/x86_64
exits "a part with one byte more" 0 join -- --parts "$tmp/parts-changed" "$version" macos "$tmp/app" "$tmp/o-changed"
if cmp -s "$tmp/o-whole/dist/pill-v$version-macos-universal.tar.gz" "$tmp/o-changed/dist/pill-v$version-macos-universal.tar.gz"; then bad "  ... is another tarball"; else ok "  ... is another tarball"; fi

# ------------------------------------------------ what stops the join
refused() { # <name> <parts> <text>
  rm -rf "$tmp/o-refused"
  exits "$1" 1 join -- --parts "$2" "$version" macos "$tmp/app" "$tmp/o-refused"
  has "  ... saying why" "$tmp/err" "$3"
  if [ -e "$tmp/o-refused/dist/pill-v$version-macos-universal.tar.gz" ]; then bad "  ... no universal tarball"; else ok "  ... no universal tarball"; fi
}
mkdir -p "$tmp/half" "$tmp/other" "$tmp/swapped" "$tmp/more" "$tmp/less" "$tmp/junk"
cp "$tmp/parts/pill-v$version-macos-aarch64-part.tar" "$tmp/half/"
refused "one part of two" "$tmp/half" "no x86_64 part to join"
for a in aarch64 x86_64; do cp "$tmp/parts/pill-v$version-macos-$a-part.tar" "$tmp/other/pill-v9.9.9-macos-$a-part.tar"; done
refused "another version's parts" "$tmp/other" "no aarch64 part to join"
for d in swapped more less junk; do cp "$tmp"/parts/* "$tmp/$d/"; done
cp "$tmp/parts/pill-v$version-macos-aarch64-part.tar" "$tmp/swapped/pill-v$version-macos-x86_64-part.tar"
refused "one arch's part under the other's name" "$tmp/swapped" "holds something else than bin/x86_64/"
unpart x86_64; mkdir -p "$tmp/edit/bin/universal"; echo x >"$tmp/edit/bin/universal/pill"
retar "$tmp/more" x86_64 bin
refused "a part that holds more" "$tmp/more" "holds something else than bin/x86_64/"
# What is no file or folder, each beside a whole set of programs, and names
# that lead out: refused before the part is unpacked.
crafted() { # <kind>: x86_64's part, and one entry more
  mkdir -p "$tmp/crafted"
  cp "$tmp"/parts/* "$tmp/crafted/"
  python3 -I - "$tmp/crafted/pill-v$version-macos-x86_64-part.tar" "$1" <<'PY'
import io, sys, tarfile
path, kind = sys.argv[1:]
top = "bin/x86_64"
name, how, link = {
    "symlink": (f"{top}/extra", tarfile.SYMTYPE, "/etc/passwd"),
    "inner symlink": (f"{top}/extra", tarfile.SYMTYPE, "pill"),
    "hard link": (f"{top}/extra", tarfile.LNKTYPE, f"{top}/pill"),
    "fifo": (f"{top}/extra", tarfile.FIFOTYPE, ""),
    "device": (f"{top}/extra", tarfile.CHRTYPE, ""),
    "dot-dot": (f"{top}/../../extra", tarfile.REGTYPE, ""),
    "absolute": ("/extra", tarfile.REGTYPE, ""),
    "newline": (f"{top}/ex\ntra", tarfile.REGTYPE, ""),
    "twice": (f"{top}/pill", tarfile.REGTYPE, ""),
}[kind]
with tarfile.open(path, "a:") as tar:
    entry = tarfile.TarInfo(name)
    entry.type, entry.linkname, entry.size = how, link, 0
    tar.addfile(entry, io.BytesIO())
PY
}
while IFS='|' read -r kind why; do
  crafted "$kind"
  refused "a part with one entry more: $kind" "$tmp/crafted" "$why"
  if [ -e "$tmp/o-refused/bin/x86_64" ]; then bad "  ... before it is unpacked"; else ok "  ... before it is unpacked"; fi
done <<'KINDS'
symlink|holds neither a file nor a folder: bin/x86_64/extra
inner symlink|holds neither a file nor a folder: bin/x86_64/extra
hard link|holds neither a file nor a folder: bin/x86_64/extra
fifo|holds neither a file nor a folder: bin/x86_64/extra
device|holds neither a file nor a folder: bin/x86_64/extra
dot-dot|holds something else than bin/x86_64/
absolute|holds something else than bin/x86_64/
newline|holds a name with a control character
twice|holds an entry twice: bin/x86_64/pill
KINDS
printf 'not a tar' >"$tmp/junk/pill-v$version-macos-x86_64-part.tar"
refused "a part that is no tar" "$tmp/junk" "cannot be read"
# A header that is none after the first programs: Python's tarfile takes it
# for the end and lists what came before; GNU tar, which unpacks it, does not.
mkdir -p "$tmp/torn"
cp "$tmp"/parts/* "$tmp/torn/"
python3 -I - "$tmp/torn/pill-v$version-macos-x86_64-part.tar" <<'PY'
import sys, tarfile
path = sys.argv[1]
with tarfile.open(path, "r:") as tar:
    files = [m for m in tar.getmembers() if m.isreg()]
with open(path, "r+b") as f:
    # A program's own header, and the pax one before it if it has any.
    f.seek(files[len(files) // 2].offset)
    f.write(b"\xff" * 512)
with tarfile.open(path, "r:") as tar:
    assert 0 < len([m for m in tar.getmembers() if m.isreg()]) < len(files), "Python's reader saw it"
PY
is "a torn part, which Python's reader takes" "$?" 0
refused "  ... is refused by GNU tar's" "$tmp/torn" "GNU tar cannot read it whole"
if [ -e "$tmp/o-refused/bin/x86_64" ]; then bad "  ... before it is unpacked"; else ok "  ... before it is unpacked"; fi
unpart x86_64; rm "$tmp/edit/bin/x86_64/pill-gateway"
retar "$tmp/less" x86_64 bin/x86_64
refused "a part that lacks a program" "$tmp/less" "not built: pill-gateway"
exits "  ... but in a dry run, which packs what built" 0 join PILL_PACKAGE_ALLOW_MISSING=1 -- --parts "$tmp/less" "$version" macos "$tmp/app" "$tmp/o-dry"

# -------------------------------------------- what a part is refused for
exits "a part of a release with no secret" 1 br arm PILL_MACOS_PART=aarch64 -- "$version" macos "$tmp/o-x"
has "  ... said" "$tmp/err" "a release's pill-hub is built with Antigravity's client secret"
if grep -q '^cargo /' "$CALLS"; then bad "  ... before anything is compiled"; else ok "  ... before anything is compiled"; fi
exits "PILL_MACOS_PART=universal" 2 br arm PILL_MACOS_PART=universal -- "$version" macos "$tmp/app" "$tmp/o-x"
exits "PILL_MACOS_PART for linux" 2 br arm PILL_MACOS_PART=aarch64 -- "$version" linux "$tmp/o-x"
has "  ... said" "$tmp/err" "for macos builds alone"
exits "a part, fast" 2 br arm PILL_MACOS_PART=aarch64 PILL_RELEASE_MODE=fast -- 1.2.3-redpill.1 macos "$tmp/o-x"
exits "a part, of one arch's release" 2 br arm PILL_MACOS_PART=aarch64 PILL_MACOS_ARCHES=aarch64 -- 1.2.3-redpill.1 macos "$tmp/o-x"
exits "a part given a web app" 2 br arm PILL_MACOS_PART=aarch64 -- "$version" macos "$tmp/app" "$tmp/o-x"
exits "the join with no --parts" 2 join -- "$version" macos "$tmp/app" "$tmp/o-x"
exits "the join with no such folder" 2 join -- --parts "$tmp/nope" "$version" macos "$tmp/app" "$tmp/o-x"
exits "--parts with nothing to join" 2 br arm -- --parts "$tmp/parts" "$version" macos "$tmp/app" "$tmp/o-x"
for p in aarch64 x86_64; do
  exits "$p's part, planned" 0 br arm PILL_RELEASE_PLAN_ONLY=1 PILL_MACOS_PART=$p -- "$version" macos "$tmp/o-x"
  for line in "part: $p" "mode: reproducible" "CARGO_PROFILE_RELEASE_CODEGEN_UNITS=1" "targets: $p-apple-darwin" "arches: $p" "node app: none" "libkrun-cache: off"; do
    if grep -qxF -- "$line" "$tmp/out"; then ok "  ... $line"; else bad "  ... $line: $(cat "$tmp/out")"; fi
  done
done

echo "build-release-macos-parts: $passed passed, $failed failed"
[ "$failed" = 0 ]
