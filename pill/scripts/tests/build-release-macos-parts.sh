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
#   - with a Developer ID, every program and library outside PillNode.app is
#     signed with it in all three tarballs, the Isolated VM's helpers and
#     libkrun too, hardened, timestamped, with their own entitlements; and
#     check-macos-signatures.sh stops a build whose packed tarball holds one
#     that is not, inside PillNode.app or out;
#   - a tarball that package.sh fails on, or that fails a check of it, is
#     removed, and with it every one whose dictation worker that run was for,
#     or was still to be run;
#   - an identity or a timestamp for the VM's helpers that the check would
#     refuse stops the build before anything is compiled;
#   - a tool whose --version or -v goes on long past the line looked for is
#     still known by it (GNU tar, and the ld that needs -ld_classic);
#   - cargo is given 3 jobs, in both workspaces, unless the caller says how
#     many (CARGO_BUILD_JOBS);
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
mode="" id="" f="" identity="" runtime=0 stamp=0 ents=""
while [ "$#" -gt 0 ]; do
  case "$1" in
    --sign) mode=sign; identity="$2"; shift ;;
    --verify) mode=verify ;;
    -dv | -dvv) mode=show ;;
    -d) mode=ents ;;
    --identifier) id="$2"; shift ;;
    --entitlements) ents="$2"; shift ;;
    --options) [ "$2" != runtime ] || runtime=1; shift ;;
    --timestamp) stamp=1 ;;
    -a | --keychain) shift ;;
    -*) ;;
    *) f="$1" ;;
  esac
  shift
done
p="$f"; [ ! -d "$f" ] || p="$f/Contents/MacOS/pill-node"
[ -f "$p" ] || exit 1
# One program, by its arch and name, that gets no timestamp, whatever is asked.
case "$f" in */bin/"${FAKE_NO_STAMP:-none}") stamp=0 ;; esac
body() { LC_ALL=C sed '/^@sig /d' "$p"; }
case "$mode" in
  sign)
    keys=""
    # What is in its <dict>, as it is, on one line.
    [ -z "$ents" ] || keys="$(tr -d '\n\t' <"$ents" | sed -e 's:.*<dict>::' -e 's:</dict>.*::')"
    { body; echo "@sig id=${id:-$(basename "$f")} runtime=$runtime stamp=$stamp ents=$keys identity=$identity sum=$(body | cksum)"; } >"$p.signed"
    cat "$p.signed" >"$p"; rm -f "$p.signed"
    if [ -d "$f" ]; then
      mkdir -p "$f/Contents/_CodeSignature"
      (cd "$f/Contents" && find . -type f ! -path './_CodeSignature/*' -exec cksum {} + | LC_ALL=C sort -k3) >"$f/Contents/_CodeSignature/CodeResources"
    fi ;;
  verify) grep -qa "^@sig .*sum=$(body | cksum)\$" "$p" ;;
  show)
    sig="$(LC_ALL=C sed -n 's/^@sig //p' "$p")"
    [ -n "$sig" ] || { echo "$f: code object is not signed at all" >&2; exit 1; }
    who="${sig#* identity=}"; who="${who% sum=*}"
    flags="0x0(none)"
    case "$sig" in *" runtime=1 "*) flags="0x10000(runtime)" ;; esac
    {
      echo "Identifier=$(sed 's/^id=\([^ ]*\) .*/\1/' <<<"$sig")"
      echo "CodeDirectory v=20500 size=1234 flags=$flags hashes=30+7 location=embedded"
      if [ "$who" = - ]; then printf 'Signature=adhoc\nTeamIdentifier=not set\n'; else
        printf 'Authority=%s\nAuthority=Developer ID Certification Authority\n' "$who"
        case "$sig" in *" stamp=1 "*) echo "Timestamp=Dec 23, 2026 at 10:00:00" ;; esac
        echo "TeamIdentifier=$(sed -n 's/.*(\([A-Z0-9]*\))$/\1/p' <<<"$who")"
      fi
    } >&2 ;;
  # A plist, as the real one's, and nothing at all for none. FAKE_UNREAD names
  # a program it cannot be read from.
  ents)
    case "$f" in */"${FAKE_UNREAD:-/}") exit 1 ;; esac
    LC_ALL=C sed -n 's/^@sig .* ents=\(.*\) identity=.*/\1/p' "$p" \
      | sed -e '/^$/d' -e 's:.*:<?xml version="1.0" encoding="UTF-8"?><plist version="1.0"><dict>&</dict></plist>:' ;;
esac
FAKE
# The two halves, in the order given, without their signatures (lipo drops them).
cat >"$fake/lipo" <<'FAKE'
#!/bin/bash
if [ "$1 $#" = "-archs 2" ]; then
  if [ "$(od -An -tx1 -N4 "$2" | tr -d ' \n')" = cafebabe ]; then echo "x86_64 arm64"; else echo arm64; fi
  exit 0
fi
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
echo "flags ${where##*/pill} ${RUSTFLAGS-}" >>"$CALLS"
echo "jobs ${where##*/pill} ${CARGO_BUILD_JOBS-unset}" >>"$CALLS"
case "$where" in
  */crates/node) bins="pill-node pill-shim pill-printenv" ;;
  *) bins="$FAKE_BINS" ;;
esac
for b in $bins; do
  # One that does not build, for one target.
  [ "${FAKE_UNBUILT:-}" != "$t/$b" ] || continue
  macho "$where/target/$t/release/$b" "$b for $t, cgu $CARGO_PROFILE_RELEASE_CODEGEN_UNITS, ${PILL_HUB_GOOGLE_ANTIGRAVITY_CLIENT_SECRET-none} ${PILL_TELEGRAM_API_ID-none}"
done
FAKE
cat >"$fake/rustc" <<'FAKE'
#!/bin/bash
echo "rustc $*" >>"$CALLS"
if [ "$*" = "--print sysroot" ]; then echo /rh/toolchains/t; else echo "rustc 0.0.0"; echo "commit-hash: c0ffee"; fi
FAKE
printf '#!/bin/bash\nexit 0\n' >"$fake/rustup"
# This Mac's archs; FAKE_NO_ARCH names one it cannot run.
printf '#!/bin/bash\n[ "${FAKE_NO_ARCH:-}" != "$1" ] || exit 1\nshift; exec "$@"\n' >"$fake/arch"
chmod 755 "$fake"/*
FAKE_BINS="$(sed -n 's/^bins=(\(.*\))$/\1/p' "$here/build-release.sh")"
export FAKE_BINS
case "$FAKE_BINS" in "pill pill-hub "*) ok "build-release.sh's programs are read" ;; *) bad "build-release.sh's programs are read: '$FAKE_BINS'" ;; esac

checkout() { # <dir>: a stand-in checkout; its fixed link is this test's own
  local p="$1/pill"
  mkdir -p "$p/scripts" "$p/desktop" "$p/crates/node/vm/krun" "$p/crates/node/vm/darwin" "$p/crates/node/vm/net"
  (cd "$repo" && "$gtar" -cf - LICENSE NOTICE THIRD_PARTY_NOTICES.md pill/README.md pill/packaging pill/plugins pill/desktop/icons) | "$gtar" -xf - -C "$1"
  for f in package.sh make-macos-node-app.sh macos-sign.sh check-macos-app.sh check-macos-signatures.sh; do cp "$here/$f" "$p/scripts/"; done
  for f in pill-node.entitlements vm/krun/pill-vm-krun.entitlements vm/darwin/pill-vm-darwin.entitlements; do cp "$here/../crates/node/$f" "$p/crates/node/$f"; done
  mkdir -p "$p/crates/dictation-worker"
  cp "$here/../crates/dictation-worker/pill-dictation-worker.entitlements" "$p/crates/dictation-worker/"
  sed "s#/tmp/pill-release-src#$tmp/link#" "$here/build-release.sh" >"$p/scripts/build-release.sh"
  # The dictation worker's own check, which has its own tests.
  cat >"$p/scripts/check-dictation-worker.sh" <<'FAKE'
echo "check-dictation-worker $*" >>"$CALLS"
[ -z "${FAKE_WORKER_BAD:-}" ] || { echo "check-dictation-worker.sh: did not refuse" >&2; exit 1; }
FAKE
  cat >"$p/scripts/sync-cua-driver.sh" <<'FAKE'
while [ "$#" -gt 0 ]; do case "$1" in --target) t="$2"; shift ;; --out-dir) o="$2"; shift ;; esac; shift; done
macho "$o/cua-driver" "cua-driver for $t"; codesign --sign x --identifier cua.cua-driver "$o/cua-driver"
FAKE
  cat >"$p/crates/node/vm/krun/libkrun.sh" <<'FAKE'
echo libkrun >>"$CALLS"; mkdir -p "$2"
FAKE
  cat >"$p/crates/node/vm/krun/build.sh" <<'FAKE'
echo "PILL_VM_SIGN_IDENTITY ${PILL_VM_SIGN_IDENTITY-unset}" >>"$2/built-with"
macho "$2/pill-vm-krun" "krun $6"; macho "$2/lib/libkrun.1.dylib" "libkrun $6"
for f in "$2/pill-vm-krun" "$2/lib/libkrun.1.dylib"; do codesign --sign - "$f"; done
echo licence >"$2/lib/LICENSE-libkrun"; echo notice >"$2/lib/NOTICE-libkrun"
FAKE
  cat >"$p/crates/node/vm/darwin/build.sh" <<'FAKE'
echo "PILL_VM_SIGN_IDENTITY ${PILL_VM_SIGN_IDENTITY-unset}" >>"$2/built-with"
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
    -u PILL_MACOS_SIGN_IDENTITY -u PILL_MACOS_SIGN_TIMESTAMP -u PILL_VM_SIGN_IDENTITY -u PILL_VM_SIGN_TIMESTAMP -u PILL_MACOS_NOTARY_PROFILE -u APPLE_API_KEY -u RUSTC_WRAPPER -u CARGO_BUILD_RUSTC_WRAPPER -u CARGO_BUILD_JOBS \
    PATH="$fake:$PATH" ${vars[@]+"${vars[@]}"} "$BASH" "$tmp/$c/pill/scripts/build-release.sh" "$@"
}
secrets=(PILL_HUB_GOOGLE_ANTIGRAVITY_CLIENT_SECRET=$ag PILL_TELEGRAM_API_ID=$tg_id PILL_TELEGRAM_API_HASH=$tg_hash)

# --------------------------------------------- in one go, and in parts
jobs_given() { sed -n 's/^jobs //p' "$CALLS" | sort -u | tr '\n' ';'; }
exits "in one go, as ever" 0 br whole "${secrets[@]}" -- "$version" macos "$tmp/app" "$tmp/o-whole"
is "  ... 3 jobs by default, in both workspaces" "$(jobs_given)" " 3;/crates/node 3;"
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
while IFS='|' read -r set want; do
  exits "a part, CARGO_BUILD_JOBS='$set'" 0 br arm "${secrets[@]}" PILL_MACOS_PART=aarch64 CARGO_BUILD_JOBS="$set" -- "$version" macos "$tmp/o-jobs"
  is "  ... $want jobs, in both workspaces" "$(jobs_given)" " $want;/crates/node $want;"
done <<'JOBS'
1|1
8|8
|3
JOBS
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
# Tools that say the line looked for first, then more than a pipe holds: read
# through a pipe closed at the match, they would die of SIGPIPE, and pipefail
# would take each for a tool that never said it.
talk="$tmp/talk"
mkdir -p "$talk"
awk 'BEGIN { for (i = 0; i < 20000; i++) print "a line of no matter, one of many to fill a pipe" }' >"$talk/more"
cat >"$talk/$gtar" <<FAKE
#!/bin/bash
[ "\$*" = --version ] || exec "$(command -v "$gtar")" "\$@"
echo "tar (GNU tar) 1.35"; cat "$talk/more"
FAKE
cat >"$talk/ld" <<FAKE
#!/bin/bash
case "\$*" in *-ld_classic*) echo "@(#)PROGRAM:ld-classic  PROJECT:ld64-954.16" ;; *) echo "@(#)PROGRAM:ld  PROJECT:ld-1115.7.3" ;; esac
cat "$talk/more"
FAKE
chmod 755 "$talk/$gtar" "$talk/ld"
exits "joined with a GNU tar of many words" 0 join PATH="$talk:$fake:$PATH" -- --parts "$tmp/parts" "$version" macos "$tmp/app" "$tmp/o-talk"
exits "a part linked by an ld of many words" 0 br arm "${secrets[@]}" PILL_MACOS_PART=aarch64 PATH="$talk:$fake:$PATH" -- "$version" macos "$tmp/o-talk-ld"
is "  ... Xcode 15-16's: pill-hub's workspace through -ld_classic" "$(grep -c '^flags .*link-arg=-Wl,-ld_classic' "$CALLS")" 1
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

# ------------------------------------------------- with a Developer ID
devid="Developer ID Application: Example Corp (EXAMPLETE1)"
signed=(PILL_MACOS_SIGN_IDENTITY="$devid" PILL_MACOS_SIGN_TIMESTAMP=1)
sig_of() { LC_ALL=C sed -n 's/^@sig \(.*\) sum=.*/\1/p' "$1"; }
vm=(pill-vm-net pill-vm-darwin pill-vm-krun lib/libkrun.1.dylib)
exits "ad hoc, --vm-helpers signs nothing again" 0 env -u PILL_MACOS_SIGN_IDENTITY -u PILL_VM_SIGN_IDENTITY PATH="$fake:$PATH" "$BASH" "$here/macos-sign.sh" --vm-helpers "$tmp/o-whole/bin/aarch64"
is "  ... each as its build left it" "$(for f in "${vm[@]}"; do sig_of "$tmp/o-whole/bin/aarch64/$f"; done | sed 's/^id=[^ ]* //' | sort -u)" "runtime=0 stamp=0 ents= identity=-"
exits "with a Developer ID in PILL_MACOS_SIGN_IDENTITY alone" 0 br whole "${secrets[@]}" "${signed[@]}" -- "$version" macos "$tmp/app" "$tmp/o-devid"
cp "$tmp/out" "$tmp/devid.out"
worked() { grep '^check-dictation-worker' "$CALLS"; }
is "  ... each dictation worker run, held to its own archs" "$(worked)" "check-dictation-worker --arch aarch64 $tmp/o-devid/bin/aarch64/pill-dictation-worker --arch x86_64 $tmp/o-devid/bin/x86_64/pill-dictation-worker --arch universal $tmp/o-devid/bin/universal/pill-dictation-worker"
for a in aarch64 x86_64 universal; do
  t="pill-v$version-macos-$a"
  has "  ... $a: read back from its tarball" "$tmp/devid.out" "check-macos-signatures.sh: $t: "
  mkdir -p "$tmp/un-devid"
  "$gtar" -xpzf "$tmp/o-devid/dist/$t.tar.gz" -C "$tmp/un-devid"
  for f in "${vm[@]}"; do
    case "$a $f" in "x86_64 pill-vm-krun" | "x86_64 lib/"*) continue ;; esac
    case "$f" in
      pill-vm-krun) want="id=dev.pill.vm-krun runtime=1 stamp=1 ents=<key>com.apple.security.hypervisor</key><true/>" ;;
      pill-vm-darwin) want="id=dev.pill.vm-darwin runtime=1 stamp=1 ents=<key>com.apple.security.virtualization</key><true/>" ;;
      pill-vm-net) want="id=dev.pill.vm-net runtime=1 stamp=1 ents=" ;;
      *) want="id=libkrun.1.dylib runtime=1 stamp=1 ents=" ;;
    esac
    is "  ... $a: $f, loose" "$(sig_of "$tmp/un-devid/$t/$f")" "$want identity=$devid"
  done
done
# A tarball that fails a check is not left for a later --dist to take.
packed() { (cd "$1/dist" && find . -name '*.tar.gz' | sed "s#^\./pill-v[^/]*-macos-##;s#\.tar\.gz\$##" | LC_ALL=C sort | tr '\n' ' '); }
is "  ... and all three tarballs are there" "$(packed "$tmp/o-devid")" "aarch64 universal x86_64 "
exits "a tarball whose signatures fail stops the build" 1 br whole "${secrets[@]}" "${signed[@]}" FAKE_NO_STAMP=x86_64/pill-vm-net -- "$version" macos "$tmp/app" "$tmp/o-badsig"
has "  ... the one before it had passed" "$tmp/out" "check-macos-signatures.sh: pill-v$version-macos-aarch64: "
has "  ... saying why" "$tmp/err" "pill-v$version-macos-x86_64: pill-vm-net has no secure timestamp"
is "  ... before any dictation worker is run" "$(worked)" ""
is "  ... and neither is left" "$(packed "$tmp/o-badsig")" ""
exits "a dictation worker that loads any library stops the build" 1 br whole "${secrets[@]}" "${signed[@]}" FAKE_WORKER_BAD=1 -- "$version" macos "$tmp/app" "$tmp/o-badworker"
has "  ... once every tarball was packed" "$tmp/out" "check-macos-signatures.sh: pill-v$version-macos-universal: "
is "  ... and none is left" "$(packed "$tmp/o-badworker")" ""
# (In a checkout of its own, whose check-macos-app.sh refuses x86_64's as unpacked.)
checkout "$tmp/mispacked"
{ printf 'case "$1" in */pill-packed-node-app.*-macos-x86_64/*) echo "FAIL as unpacked"; exit 1 ;; esac\n'; cat "$here/check-macos-app.sh"; } >"$tmp/mispacked/pill/scripts/check-macos-app.sh"
exits "a tarball that packs PillNode.app wrong stops the build" 1 br mispacked "${secrets[@]}" "${signed[@]}" -- "$version" macos "$tmp/app" "$tmp/o-mispacked"
has "  ... saying which" "$tmp/err" "pill-v$version-macos-x86_64.tar.gz packs PillNode.app wrong"
is "  ... and neither it nor the one before it is left" "$(packed "$tmp/o-mispacked")" ""
# (In a checkout of its own, whose package.sh stops halfway through x86_64's.)
checkout "$tmp/unpacked"
{ printf 'if [ "$3" = x86_64 ]; then echo half >"$6/pill-v$1-$2-$3.tar.gz"; echo "package.sh: no space left" >&2; exit 3; fi\n'; cat "$here/package.sh"; } >"$tmp/unpacked/pill/scripts/package.sh"
exits "a tarball that package.sh fails on stops the build" 1 br unpacked "${secrets[@]}" "${signed[@]}" -- "$version" macos "$tmp/app" "$tmp/o-unpacked"
has "  ... the one before it had passed" "$tmp/out" "check-macos-signatures.sh: pill-v$version-macos-aarch64: "
has "  ... saying why" "$tmp/err" "package.sh: no space left"
is "  ... before any dictation worker is run" "$(worked)" ""
is "  ... and neither the half of it nor the one before it is left" "$(packed "$tmp/o-unpacked")" ""
# One arch's Redpill build: its dictation worker is held to that arch alone.
for a in aarch64 x86_64; do
  fast=(PILL_RELEASE_MODE=fast PILL_MACOS_ARCHES=$a)
  exits "a fast Redpill build of $a alone, with a Developer ID" 0 br whole "${secrets[@]}" "${signed[@]}" "${fast[@]}" -- "$version-redpill.1" macos "$tmp/app" "$tmp/o-one-$a"
  has "  ... its signatures read back" "$tmp/out" "check-macos-signatures.sh: pill-v$version-redpill.1-macos-$a: "
  is "  ... its dictation worker run, for its arch" "$(worked)" "check-dictation-worker --arch $a $tmp/o-one-$a/bin/$a/pill-dictation-worker"
  exits "  ... and one that loads any library stops it" 1 br whole "${secrets[@]}" "${signed[@]}" "${fast[@]}" FAKE_WORKER_BAD=1 -- "$version-redpill.1" macos "$tmp/app" "$tmp/o-one-$a"
  is "  ... and leaves no tarball" "$(packed "$tmp/o-one-$a")" ""
done
exits "  ... ad hoc, it is not run" 0 br whole "${secrets[@]}" "${fast[@]}" -- "$version-redpill.1" macos "$tmp/app" "$tmp/o-one-adhoc"
is "  ... as no signature is read back" "$(worked)" ""
# A signed dry run that could not build one arch's checks the other's, for its arch.
# (In a checkout of its own: the others have one built before.)
checkout "$tmp/unbuilt"
unbuilt=(FAKE_UNBUILT=x86_64-apple-darwin/pill-dictation-worker)
exits "a signed dry run with one arch's dictation worker alone" 0 br unbuilt "${secrets[@]}" "${signed[@]}" "${unbuilt[@]}" PILL_PACKAGE_ALLOW_MISSING=1 -- "$version" macos "$tmp/app" "$tmp/o-half"
is "  ... runs that one, held to its arch" "$(worked)" "check-dictation-worker --arch aarch64 $tmp/o-half/bin/aarch64/pill-dictation-worker"
exits "  ... and one that loads any library stops it" 1 br unbuilt "${secrets[@]}" "${signed[@]}" "${unbuilt[@]}" FAKE_WORKER_BAD=1 PILL_PACKAGE_ALLOW_MISSING=1 -- "$version" macos "$tmp/app" "$tmp/o-half"
is "  ... and takes the tarball it was run for, no other" "$(packed "$tmp/o-half")" "universal x86_64 "
exits "  ... and no other build goes on without one" 1 br unbuilt "${secrets[@]}" "${signed[@]}" "${unbuilt[@]}" -- "$version" macos "$tmp/app" "$tmp/o-half-real"
# --vm-helpers alone, given these variables and no other of its own.
other="Developer ID Application: Other (OTHERTEAM9)"
vm_sign() { env -u PILL_MACOS_SIGN_IDENTITY -u PILL_MACOS_SIGN_TIMESTAMP -u PILL_VM_SIGN_IDENTITY -u PILL_VM_SIGN_TIMESTAMP PATH="$fake:$PATH" "$@" "$BASH" "$here/macos-sign.sh" --vm-helpers "$tmp/o-devid/bin/aarch64"; }
stamps() { for f in "${vm[@]}"; do sig_of "$tmp/o-devid/bin/aarch64/$f" | sed 's/.* \(stamp=[01]\) .*/\1/'; done | sort -u | tr '\n' ' '; }
while IFS='|' read -r all own want; do
  given=(PILL_MACOS_SIGN_IDENTITY="$devid")
  [ "$all" = unset ] || given+=(PILL_MACOS_SIGN_TIMESTAMP="$all")
  [ "$own" = unset ] || given+=(PILL_VM_SIGN_TIMESTAMP="$own")
  exits "--vm-helpers: PILL_MACOS_SIGN_TIMESTAMP $all, PILL_VM_SIGN_TIMESTAMP $own" 0 vm_sign "${given[@]}"
  is "  ... each program and libkrun" "$(stamps)" "stamp=$want "
done <<'STAMPS'
unset|unset|0
0|unset|0
1|unset|1
1|none|0
unset|none|0
unset|1|1
0|1|1
STAMPS
exits "  ... PILL_VM_SIGN_IDENTITY names another" 0 vm_sign PILL_MACOS_SIGN_IDENTITY="$devid" PILL_MACOS_SIGN_TIMESTAMP=1 PILL_VM_SIGN_IDENTITY="$other"
is "  ... taken" "$(sig_of "$tmp/o-devid/bin/aarch64/pill-vm-net")" "id=dev.pill.vm-net runtime=1 stamp=1 ents= identity=$other"
exits "  ... never PILL_MACOS_SIGN_ENTITLEMENTS' plist" 0 vm_sign PILL_MACOS_SIGN_IDENTITY="$devid" PILL_MACOS_SIGN_TIMESTAMP=1 PILL_MACOS_SIGN_ENTITLEMENTS=none
is "  ... but its own" "$(sig_of "$tmp/o-devid/bin/aarch64/pill-vm-darwin")" "id=dev.pill.vm-darwin runtime=1 stamp=1 ents=<key>com.apple.security.virtualization</key><true/> identity=$devid"

# What the check would refuse at the end stops the build at the start.
early() { # <name> <text> [VAR=value...]
  local name="$1" text="$2" calls; shift 2
  rm -rf "$tmp/o-early"
  exits "$name" 2 br whole "${secrets[@]}" "$@" -- "$version" macos "$tmp/app" "$tmp/o-early"
  has "  ... saying why" "$tmp/err" "$text"
  # Asking rustc which it is (for the path maps) builds nothing.
  calls="$(grep -vxE 'rustc (--print sysroot|-vV)' "$CALLS" || true)"
  if [ -n "$calls" ] || [ -e "$tmp/o-early/bin" ]; then bad "  ... before anything is built: $calls"; else ok "  ... before anything is built"; fi
}
early "another identity for the VM's helpers" "PILL_VM_SIGN_IDENTITY ($other) is not PILL_MACOS_SIGN_IDENTITY ($devid;" "${signed[@]}" PILL_VM_SIGN_IDENTITY="$other"
early "the VM's helpers ad hoc beside a Developer ID" "PILL_VM_SIGN_IDENTITY (-) is not PILL_MACOS_SIGN_IDENTITY ($devid;" "${signed[@]}" PILL_VM_SIGN_IDENTITY=-
early "a Developer ID for the VM's helpers alone" "PILL_VM_SIGN_IDENTITY ($devid) is not PILL_MACOS_SIGN_IDENTITY (-;" PILL_VM_SIGN_IDENTITY="$devid"
early "no timestamp for the VM's helpers alone" "PILL_VM_SIGN_TIMESTAMP=none leaves" "${signed[@]}" PILL_VM_SIGN_TIMESTAMP=none
early "a Mac that cannot run an arch it signs" "this Mac runs no x86_64 program" "${signed[@]}" FAKE_NO_ARCH=-x86_64
exits "  ... builds the other alone" 0 br whole "${secrets[@]}" "${signed[@]}" FAKE_NO_ARCH=-x86_64 PILL_RELEASE_MODE=fast PILL_MACOS_ARCHES=aarch64 -- "$version-redpill.1" macos "$tmp/app" "$tmp/o-early"
exits "PILL_VM_SIGN_IDENTITY is not read for another os" 0 br whole PILL_RELEASE_PLAN_ONLY=1 PILL_VM_SIGN_IDENTITY="$other" -- "$version-redpill.1" windows "$tmp/app" "$tmp/o-early"
exits "the same identity in both, and no timestamp (offline)" 0 br whole "${secrets[@]}" PILL_MACOS_SIGN_IDENTITY="$devid" PILL_VM_SIGN_IDENTITY="$devid" -- "$version" macos "$tmp/app" "$tmp/o-offline"
is "  ... none asked for, of any helper, nor by its own build" "$(for f in "${vm[@]}"; do sig_of "$tmp/o-offline/bin/aarch64/$f"; done | sed 's/^id=[^ ]* //;s/ents=[^ ]* //' | sort -u); $(sort -u "$tmp/o-offline/bin/aarch64/built-with")" "runtime=1 stamp=0 identity=$devid; PILL_VM_SIGN_IDENTITY unset"

# A build whose helpers were not signed, whatever the reason, is stopped by
# the check of what it packed.
checkout "$tmp/loose"
sed -e '2i\
[ "$1" != --vm-helpers ] || exit 0' "$here/macos-sign.sh" >"$tmp/loose/pill/scripts/macos-sign.sh"
exits "the VM's helpers left ad hoc beside a Developer ID stop the build" 1 br loose "${secrets[@]}" "${signed[@]}" -- "$version" macos "$tmp/app" "$tmp/o-loose"
for f in "${vm[@]}"; do has "  ... naming $f" "$tmp/err" "pill-v$version-macos-aarch64: $f is ad hoc signed, and PillNode.app is not"; done

# The check alone, on a tarball with one program changed.
checked() { # <name> <arch> <text> <command given the tarball's folder>...
  local name="$1" t="pill-v$version-macos-$2" text="$3"; shift 3
  rm -rf "$tmp/one"; mkdir -p "$tmp/one"
  "$gtar" -xpzf "$tmp/o-devid/dist/$t.tar.gz" -C "$tmp/one"
  (cd "$tmp/one/$t" && PATH="$fake:$PATH" "$@")
  "$gtar" -C "$tmp/one" -czf "$tmp/one/$t.tar.gz" "$t"
  exits "check-macos-signatures.sh: $name" 1 env PATH="$fake:$PATH" "$BASH" "$here/check-macos-signatures.sh" "$tmp/one/$t.tar.gz"
  has "  ... saying why" "$tmp/err" "$t: $text"
}
ent="$here/../crates/node/vm/krun/pill-vm-krun.entitlements"
checked "ad hoc" x86_64 "pill-vm-net is ad hoc signed" codesign --sign - pill-vm-net
checked "ad hoc in a universal one, each arch" universal "pill-vm-darwin (arm64) is ad hoc signed" codesign --sign - pill-vm-darwin
checked "another team's" aarch64 "lib/libkrun.1.dylib is not signed as PillNode.app is" codesign --options runtime --timestamp --sign "$other" lib/libkrun.1.dylib
checked "no hardened runtime" aarch64 "pill-vm-krun has no hardened runtime" codesign --timestamp --entitlements "$ent" --sign "$devid" pill-vm-krun
checked "no secure timestamp" aarch64 "pill-vm-krun has no secure timestamp" codesign --options runtime --entitlements "$ent" --sign "$devid" pill-vm-krun
checked "no entitlement" aarch64 "pill-vm-krun is missing the entitlement com.apple.security.hypervisor" codesign --options runtime --timestamp --sign "$devid" pill-vm-krun
# Held, but not as true; and named where it is no key.
dict_of() { printf '<plist version="1.0"><dict>%s</dict></plist>\n' "$2" >"$1"; }
resign() { codesign --options runtime --timestamp --entitlements "$tmp/dict.plist" --sign "$devid" "$1"; }
hypervisor=com.apple.security.hypervisor virtualization=com.apple.security.virtualization
for v in '<false/>' '<integer>1</integer>' '<string>true</string>'; do
  dict_of "$tmp/dict.plist" "<key>$hypervisor</key>$v"
  checked "its entitlement $v" aarch64 "pill-vm-krun holds the entitlement $hypervisor, but not as true" resign pill-vm-krun
  checked "  ... in PillNode.app" aarch64 "PillNode.app/Contents/MacOS/pill-vm-krun holds the entitlement $hypervisor, but not as true" resign PillNode.app/Contents/MacOS/pill-vm-krun
  dict_of "$tmp/dict.plist" "<key>$virtualization</key>$v"
  checked "  ... in a universal one, each arch" universal "pill-vm-darwin (x86_64) holds the entitlement $virtualization, but not as true" resign pill-vm-darwin
  dict_of "$tmp/dict.plist" "<key>com.apple.security.cs.disable-library-validation</key>$v"
  checked "the dictation worker's $v" aarch64 "pill-dictation-worker holds the entitlement com.apple.security.cs.disable-library-validation, but not as true" resign pill-dictation-worker
  checked "  ... which the hub may not hold either" aarch64 "pill-hub holds the entitlement com.apple.security.cs.disable-library-validation, which is pill-dictation-worker's alone" resign pill-hub
done
dict_of "$tmp/dict.plist" "<!-- <key>$hypervisor</key><true/> -->"
checked "its entitlement in a comment alone" aarch64 "pill-vm-krun is missing the entitlement $hypervisor" resign pill-vm-krun
dict_of "$tmp/dict.plist" "<key>$hypervisor</key><true/><key>"
checked "entitlements that are no plist" aarch64 "pill-vm-krun has entitlements that are no plist of keys" resign pill-vm-krun
checked "  ... of a program with none of its own" aarch64 "pill-hub has entitlements that are no plist of keys" resign pill-hub
export FAKE_UNREAD=PillNode.app/Contents/MacOS/pill-vm-krun
checked "entitlements codesign cannot read" aarch64 "PillNode.app/Contents/MacOS/pill-vm-krun's entitlements cannot be read" true
unset FAKE_UNREAD
checked "the dictation worker without its entitlement" universal "pill-dictation-worker (arm64) is missing the entitlement com.apple.security.cs.disable-library-validation" codesign --options runtime --timestamp --sign "$devid" pill-dictation-worker
# With no entitlement but that one, whatever else is in the plist it is signed with.
plist_of() { local f="$1"; shift; { printf '<plist version="1.0"><dict>'; printf '<key>%s</key><true/>' "$@"; printf '</dict></plist>\n'; } >"$f"; }
dyld=com.apple.security.cs.allow-dyld-environment-variables
plist_of "$tmp/more.plist" com.apple.security.cs.disable-library-validation "$dyld"
checked "the dictation worker with one entitlement more" aarch64 "pill-dictation-worker holds an entitlement that is not its own ($dyld)" codesign --options runtime --timestamp --entitlements "$tmp/more.plist" --sign "$devid" pill-dictation-worker
checked "  ... in a universal one, each arch" universal "pill-dictation-worker (x86_64) holds an entitlement that is not its own ($dyld)" codesign --options runtime --timestamp --entitlements "$tmp/more.plist" --sign "$devid" pill-dictation-worker
plist_of "$tmp/more.plist" "$dyld"
checked "the dictation worker with another in its entitlement's place" aarch64 "pill-dictation-worker is missing the entitlement com.apple.security.cs.disable-library-validation; holds an entitlement that is not its own ($dyld)" codesign --options runtime --timestamp --entitlements "$tmp/more.plist" --sign "$devid" pill-dictation-worker
checked "the dictation worker's entitlement on the hub" aarch64 "pill-hub holds the entitlement com.apple.security.cs.disable-library-validation, which is pill-dictation-worker's alone" codesign --options runtime --timestamp --entitlements "$here/../crates/dictation-worker/pill-dictation-worker.entitlements" --sign "$devid" pill-hub
# The one at the top alone, whatever else has its name.
stray_worker() { cp pill-dictation-worker "$1" && codesign --options runtime --timestamp --entitlements "$here/../crates/dictation-worker/pill-dictation-worker.entitlements" --sign "$devid" "$1"; }
checked "a copy of the dictation worker in PillNode.app, with its entitlement" aarch64 "PillNode.app/Contents/MacOS/pill-dictation-worker holds the entitlement com.apple.security.cs.disable-library-validation" stray_worker PillNode.app/Contents/MacOS/pill-dictation-worker
checked "a copy of it in another folder" aarch64 "plugins/pill-dictation-worker holds the entitlement com.apple.security.cs.disable-library-validation" stray_worker plugins/pill-dictation-worker
checked "changed since it was signed" aarch64 "pill-vm-net does not verify" sh -c 'printf "x\n" >>pill-vm-net'
checked "a program of no name it knows" aarch64 "plugins/new-helper does not verify" macho plugins/new-helper "a new helper"
# Inside PillNode.app: the app itself still verifies.
in_app=PillNode.app/Contents
checked "ad hoc in PillNode.app" aarch64 "$in_app/MacOS/pill-vm-net is ad hoc signed" codesign --sign - "$in_app/MacOS/pill-vm-net"
checked "ad hoc in a universal one's PillNode.app, each arch" universal "$in_app/MacOS/pill-vm-darwin (x86_64) is ad hoc signed" codesign --sign - "$in_app/MacOS/pill-vm-darwin"
checked "another team's in PillNode.app" aarch64 "$in_app/Frameworks/libkrun.1.dylib is not signed as PillNode.app is" codesign --options runtime --timestamp --sign "$other" "$in_app/Frameworks/libkrun.1.dylib"
checked "no secure timestamp in PillNode.app" x86_64 "$in_app/Helpers/cua-driver has no secure timestamp" codesign --options runtime --sign "$devid" "$in_app/Helpers/cua-driver"
checked "no entitlement in PillNode.app" aarch64 "$in_app/MacOS/pill-vm-krun is missing the entitlement com.apple.security.hypervisor" codesign --options runtime --timestamp --sign "$devid" "$in_app/MacOS/pill-vm-krun"
checked "a helper added to PillNode.app, never signed" aarch64 "$in_app/Helpers/new-helper does not verify" macho "$in_app/Helpers/new-helper" "a new helper"
# An app that verifies, its main program a script: nothing in it to check.
no_code() {
  rm -rf "$in_app/MacOS" "$in_app/Helpers" "$in_app/Frameworks"
  mkdir "$in_app/MacOS" && printf '#!/bin/sh\n' >"$in_app/MacOS/pill-node" && chmod 755 "$in_app/MacOS/pill-node"
  codesign --options runtime --timestamp --sign "$devid" PillNode.app
}
checked "no program or library in PillNode.app" aarch64 "holds no program in PillNode.app" no_code
is "  ... and nothing else wrong" "$(grep -c '^check-macos-signatures.sh: ' "$tmp/err")" 1
checked "no PillNode.app" aarch64 "has no PillNode.app" rm -rf PillNode.app
exits "check-macos-signatures.sh: an ad hoc build's tarball" 1 env PATH="$fake:$PATH" "$BASH" "$here/check-macos-signatures.sh" "$tmp/o-whole/dist/pill-v$version-macos-aarch64.tar.gz"
has "  ... saying why" "$tmp/err" "PillNode.app is not signed with a Developer ID"

# --app: Pill.app and all in it, the same (its main program is PillNode.app's
# here, as the stand-in codesign has it).
app_audit() { # <name> <code> <text> <command given the app's folder>...
  local name="$1" code="$2" text="$3" t="pill-v$version-macos-universal"; shift 3
  rm -rf "$tmp/one"; mkdir -p "$tmp/one"
  "$gtar" -xpzf "$tmp/o-devid/dist/$t.tar.gz" -C "$tmp/one"
  local a="$tmp/one/$t/PillNode.app"
  mv "$a" "$tmp/one/Pill.app"
  a="$tmp/one/Pill.app"
  cp "$tmp/one/$t/pill-hub" "$tmp/one/$t/pill-dictation-worker" "$a/Contents/MacOS/"
  (cd "$a" && export PATH="$fake:$PATH" && "$@" && { [ "$1" = codesign_app ] || codesign_app "$devid"; })
  exits "check-macos-signatures.sh --app: $name" "$code" env PATH="$fake:$PATH" "$BASH" "$here/check-macos-signatures.sh" --app "$a"
  if [ "$code" = 0 ]; then has "  ... saying so" "$tmp/out" "$text"; else has "  ... saying why" "$tmp/err" "Pill.app: $text"; fi
}
codesign_app() { codesign --options runtime --timestamp --identifier dev.pill.desktop --sign "$1" "$PWD"; }
macos=Contents/MacOS worker_plist="$here/../crates/dictation-worker/pill-dictation-worker.entitlements" anylib=com.apple.security.cs.disable-library-validation
app_audit "signed throughout" 0 "programs and libraries in it, each signed as it is ($devid" true
app_audit "the dictation worker without its entitlement, in each arch" 1 "$macos/pill-dictation-worker (x86_64) is missing the entitlement $anylib" codesign --options runtime --timestamp --sign "$devid" "$macos/pill-dictation-worker"
app_audit "the dictation worker's entitlement on the hub, in each arch" 1 "$macos/pill-hub (arm64) holds the entitlement $anylib, which is pill-dictation-worker's alone" codesign --options runtime --timestamp --entitlements "$worker_plist" --sign "$devid" "$macos/pill-hub"
app_audit "no dictation worker" 1 "has no $macos/pill-dictation-worker" rm "$macos/pill-dictation-worker"
app_audit "a program of another team's" 1 "$macos/pill-hub (x86_64) is not signed as Pill.app is" codesign --options runtime --timestamp --sign "$other" "$macos/pill-hub"
app_audit "an ad hoc app" 1 "Pill.app is not signed with a Developer ID" codesign_app -
exits "check-macos-signatures.sh --app: no app" 1 env PATH="$fake:$PATH" "$BASH" "$here/check-macos-signatures.sh" --app "$tmp/none.app"
exits "check-macos-signatures.sh --app: two of them" 2 env PATH="$fake:$PATH" "$BASH" "$here/check-macos-signatures.sh" --app "$tmp/one" "$tmp/one"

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
