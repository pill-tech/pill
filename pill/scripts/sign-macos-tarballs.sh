#!/usr/bin/env bash
# Signs, notarizes and repacks a release's macOS CLI tarballs, after the
# release workflow's `reproduce` job has proven the unsigned ones byte for
# byte (.github/workflows/release.yml, sign-macos-tarballs). The build and its
# rebuild stay ad hoc signed and reproducible; what is published is the same
# files with Pill Technologies OÜ's Developer ID signature on every program,
# and Apple's notarization ticket stapled to PillNode.app.
#
#   SOURCE_DATE_EPOCH=$(git log -1 --pretty=%ct) \
#   PILL_MACOS_SIGN_IDENTITY="Developer ID Application: … (TEAMID)" \
#     pill/scripts/sign-macos-tarballs.sh --in <unsigned-dir> --out <signed-dir> \
#       --version <ver> --team-id <team-id> [--arches "aarch64 x86_64 universal"] \
#       (--notary-key <p8> --notary-key-id <id> --notary-issuer <issuer> | --notary-apple-id <id>)
#
#   PILL_MACOS_SIGN_IDENTITY   the Developer ID (its name or SHA-1); never ad hoc
#   PILL_MACOS_SIGN_KEYCHAIN   the keychain it is in (optional)
#   APPLE_PASSWORD             --notary-apple-id's app-specific password: taken
#                              out of the environment before any program starts,
#                              then given to notarytool alone
#
# For each arch, <unsigned-dir>/pill-v<ver>-macos-<arch>.tar.gz is:
#   1. read before it is unpacked: an entry outside its one folder, a link out
#      of it, or anything but a file, a folder or a link is refused;
#   2. signed: each library, each program (macos-sign.sh, with its own
#      entitlements) and PillNode.app inside out (macos-sign.sh --node-app),
#      all with the hardened runtime and a secure timestamp;
#   3. audited: every Mach-O file, in PillNode.app or out of it, must verify and
#      be --team-id's Developer ID, hardened and timestamped, in every arch a
#      universal one holds. pill-vm-krun and pill-vm-darwin must each hold
#      their own entitlement, true; pill-dictation-worker its own, true, and no
#      other; and no other program that one. The rest of what a program holds
#      is read back by macos-sign.sh, as it signs;
#   4. notarized: the signed code alone is sent; anything but Accepted fails,
#      with Apple's log. PillNode.app is stapled, so Gatekeeper takes it
#      offline. A bare program cannot carry a ticket: macOS asks Apple for it.
#      A ticket can take a while to reach Apple's servers once accepted, so
#      stapling alone is tried again (PILL_MACOS_STAPLE_ATTEMPTS, 5, each
#      PILL_MACOS_STAPLE_RETRY_DELAY, 20, seconds after the last);
#   5. packed as package.sh packs it: the same signed files give the same
#      bytes (each signature holds Apple's timestamp, so signing again does not);
#   6. checked as packed: PillNode.app is unpacked from the new tarball and must
#      pass check-macos-app.sh and still verify, since that is what a Mac gets.
#
# <signed-dir> also gets pill-v<ver>-macos-unsigned.sha256: the SHA-256 of each
# tarball as it came, before signing, which is what a rebuild from source gives.
# Released and attested with the rest, it outlives the workflow's own logs.
#
# Nothing is put in <signed-dir> until every arch has passed. Needs GNU tar
# (gtar on macOS: brew install gnu-tar) and python3. Runs under macOS's
# /bin/bash 3.2.
set -euo pipefail
# The password leaves the environment before anything else runs.
unset notary_password
notary_password="${APPLE_PASSWORD:-}"
unset APPLE_PASSWORD
export LC_ALL=C
# No AppleDouble (`._*`) files: one inside PillNode.app would break its seal.
export COPYFILE_DISABLE=1
# What is signed as what is macos-sign.sh's to say, never the caller's.
unset PILL_MACOS_SIGN_ENTITLEMENTS PILL_MACOS_SIGN_PREFIX
# codesign and stapler write files every user of the Mac must read.
umask 022

# A person's own team, which never signs a release.
personal=HVG39427R3

fail() { echo "sign-macos-tarballs.sh: $*" >&2; exit 1; }
refuse() { echo "sign-macos-tarballs.sh: $*" >&2; exit 2; }
usage() {
  echo 'usage: sign-macos-tarballs.sh --in <unsigned-dir> --out <signed-dir> --version <ver> --team-id <team-id> [--arches "aarch64 x86_64 universal"] (--notary-key <p8> --notary-key-id <id> --notary-issuer <issuer> | --notary-apple-id <id>)' >&2
  exit 2
}

in_dir="" out_dir="" version="" team="" arches="aarch64 x86_64 universal"
key="" key_id="" issuer="" apple_id=""
while [ "$#" -gt 0 ]; do
  [ "$#" -ge 2 ] && [ -n "$2" ] || { echo "sign-macos-tarballs.sh: $1 needs a value" >&2; usage; }
  case "$1" in
    --in) in_dir="$2" ;;
    --out) out_dir="$2" ;;
    --version) version="$2" ;;
    --team-id) team="$2" ;;
    --arches) arches="$2" ;;
    --notary-key) key="$2" ;;
    --notary-key-id) key_id="$2" ;;
    --notary-issuer) issuer="$2" ;;
    --notary-apple-id) apple_id="$2" ;;
    *) echo "sign-macos-tarballs.sh: unknown argument: $1" >&2; usage ;;
  esac
  shift 2
done
[ -n "$in_dir" ] && [ -n "$out_dir" ] && [ -n "$version" ] || usage
version_re='^[0-9]+\.[0-9]+\.[0-9]+(-[0-9A-Za-z.-]+)?$'
[[ "$version" =~ $version_re ]] || refuse "--version: $version is not a version (X.Y.Z)"
epoch_re='^[0-9]+$'
[[ "${SOURCE_DATE_EPOCH:-}" =~ $epoch_re ]] || refuse "SOURCE_DATE_EPOCH is not set to a time (git log -1 --pretty=%ct)"

identity="${PILL_MACOS_SIGN_IDENTITY:-}"
[ -n "$identity" ] && [ "$identity" != "-" ] || refuse "PILL_MACOS_SIGN_IDENTITY names no Developer ID: a release is never ad hoc signed"
[ -n "$team" ] || refuse "--team-id is needed: the team every signature is checked against"
case "$identity $team" in
  *"$personal"*) refuse "the signing identity or --team-id is a personal team's; a release is signed with the organization's Developer ID" ;;
esac
team_re='^[A-Z0-9]{10}$'
[[ "$team" =~ $team_re ]] || refuse "--team-id: $team is not a team ID (ten capitals and digits)"

arch="" given=" "
for arch in $arches; do
  case "$arch" in aarch64 | x86_64 | universal) ;; *) refuse "--arches: $arch is not aarch64, x86_64 or universal" ;; esac
  case "$given" in *" $arch "*) refuse "--arches: $arch is given twice" ;; esac
  given="$given$arch "
done
[ -n "$arch" ] || refuse "--arches names no arch"

staple_attempts="${PILL_MACOS_STAPLE_ATTEMPTS:-5}" staple_delay="${PILL_MACOS_STAPLE_RETRY_DELAY:-20}"
[[ "$staple_attempts" =~ ^[0-9]{1,4}$ ]] && [ "$staple_attempts" -ge 1 ] || refuse "PILL_MACOS_STAPLE_ATTEMPTS: $staple_attempts is not a number from 1"
[[ "$staple_delay" =~ ^[0-9]{1,4}$ ]] || refuse "PILL_MACOS_STAPLE_RETRY_DELAY: $staple_delay is not a number of seconds"

# Held in this array, never exported: notarytool alone is given it.
notary=()
if [ -n "$key$key_id$issuer" ]; then
  [ -z "$apple_id" ] || refuse "give --notary-key or --notary-apple-id, not both"
  [ -n "$key" ] && [ -n "$key_id" ] && [ -n "$issuer" ] || refuse "an App Store Connect API key needs all of --notary-key, --notary-key-id and --notary-issuer"
  [ -f "$key" ] || refuse "--notary-key: no key at $key"
  notary=(--key "$key" --key-id "$key_id" --issuer "$issuer")
elif [ -n "$apple_id" ]; then
  [ -n "$notary_password" ] || refuse "--notary-apple-id needs its app-specific password in APPLE_PASSWORD"
  notary=(--apple-id "$apple_id" --password "$notary_password" --team-id "$team")
else
  refuse "no notary credentials: --notary-key, --notary-key-id and --notary-issuer, or --notary-apple-id"
fi
unset notary_password

# Read whole, then matched: no early-closed pipe under pipefail.
is_gnu_tar() { [[ "$("$1" --version 2>/dev/null)" == *'GNU tar'* ]]; }
tar=tar
is_gnu_tar tar || tar=gtar
is_gnu_tar "$tar" || refuse "GNU tar is needed (gtar on macOS: brew install gnu-tar)"
for tool in codesign lipo xcrun spctl ditto python3; do
  command -v "$tool" >/dev/null 2>&1 || refuse "$tool is needed"
done

here="$(cd "$(dirname "$0")" && pwd)"
[ -d "$in_dir" ] || fail "--in: no folder at $in_dir"
mkdir -p "$out_dir"
in_dir="$(cd "$in_dir" && pwd -P)"
out_dir="$(cd "$out_dir" && pwd -P)"
# -ef too: a case-insensitive disk has more than one name for a folder.
if [ "$in_dir" = "$out_dir" ] || [ "$in_dir" -ef "$out_dir" ]; then refuse "--in and --out are the same folder ($in_dir)"; fi
for arch in $arches; do
  [ -f "$in_dir/pill-v$version-macos-$arch.tar.gz" ] || fail "no pill-v$version-macos-$arch.tar.gz in $in_dir"
done

work="" staged=""
# A tarball's own modes are kept while it is worked on: a folder nobody may
# write to must not outlive the run.
trap 'chmod -R u+rwX "$work" 2>/dev/null || true; rm -rf "$work" "$staged"' EXIT
work="$(mktemp -d "${TMPDIR:-/tmp}/sign-macos-tarballs.XXXXXX")"
# Beside where they go, so putting them there is a rename.
staged="$(mktemp -d "$out_dir/.signing.XXXXXX")"

# Reads a tarball's entries and refuses one that is not what package.sh packs:
# everything in <top>/, files and folders (and links that stay in it).
check_entries() { # tarball top
  python3 -I - "$1" "$2" <<'PY'
import posixpath, sys, tarfile, unicodedata, zlib
path, top = sys.argv[1:]
def bad(why):
    sys.exit(f"sign-macos-tarballs.sh: {posixpath.basename(path)}: {why}")
def inside(p):
    return p == top or p.startswith(top + "/")
try:
    with tarfile.open(path, "r:gz") as tar:
        members = tar.getmembers()
except (OSError, EOFError, zlib.error, tarfile.TarError) as err:
    bad(f"not a readable .tar.gz: {err}")
def same(p):
    # What two names share when a Mac's disk (APFS, neither case- nor
    # normalization-sensitive) takes them for one.
    return unicodedata.normalize("NFD", unicodedata.normalize("NFD", p).casefold())
links = {same(m.name) for m in members if m.issym()}
def folders(p):
    parts = p.split("/")
    return ["/".join(parts[:n]) for n in range(1, len(parts))]
seen, spelled = set(), {}
for m in members:
    name = m.name
    if any(ord(c) < 32 or ord(c) == 127 for c in name + m.linkname):
        bad(f"an entry's name holds a control character: {name!r}")
    if name.startswith("/"):
        bad(f"an absolute path: {name}")
    if ".." in name.split("/"):
        bad(f"a path with ..: {name}")
    if not inside(name) or posixpath.normpath(name) != name:
        bad(f"an entry outside {top}/: {name}")
    if posixpath.basename(name).startswith("._"):
        bad(f"an AppleDouble file: {name}")
    if name in seen:
        bad(f"an entry twice: {name}")
    seen.add(name)
    for p in [*folders(name), name]:
        if spelled.setdefault(same(p), p) != p:
            bad(f"two names a Mac takes for one: {spelled[same(p)]} and {p}")
    if any(same(p) in links for p in folders(name)):
        bad(f"an entry through a link: {name}")
    if m.issym():
        # Followed as text, so no part of the way may itself be a link, nor
        # any step of it leave <top>/, even to come back.
        joined = posixpath.join(posixpath.dirname(name), m.linkname)
        walked = []
        for part in joined.split("/"):
            if part in ("", "."):
                continue
            if same("/".join(walked)) in links:
                bad(f"a link through a link: {name} -> {m.linkname}")
            if part != "..":
                walked.append(part)
            elif len(walked) > 1:
                walked.pop()
            else:
                bad(f"a link out of {top}/: {name} -> {m.linkname}")
        if m.linkname.startswith("/") or not inside("/".join(walked)):
            bad(f"a link out of {top}/: {name} -> {m.linkname}")
    elif not (m.isreg() or m.isdir()):
        bad(f"neither a file, a folder nor a symbolic link: {name}")
PY
}

# Every file in a folder that is code or says it is, one a line (check_entries
# lets no newline into a name), sorted: `code <path>` for a Mach-O file, `odd
# <path>` for an executable or a .dylib that is not one. Read by its first
# bytes, as check-macos-app.sh does. cafebabe is also a Java class's: there the
# next four bytes are its version (45 and up), in a universal file how many
# archs it holds.
scan() { # folder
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
        if os.path.islink(path):
            continue
        rel = os.path.relpath(path, root)
        if macho(path):
            found.append(f"code {rel}")
        elif name.endswith(".dylib") or os.stat(path).st_mode & 0o111:
            found.append(f"odd {rel}")
print("\n".join(sorted(found)))
PY
}

# Signed by the release's team, for notarization and for good: checked on what
# codesign reads back, never taken from having signed it.
audit() { # file
  local f="$1" name="${1#"$root"/}" ent archs slice
  # The worker is the one at the top: a copy anywhere else is any other file.
  case "/$name" in
    /pill-dictation-worker) ent="$any_library" ;;
    */pill-vm-krun) ent=com.apple.security.hypervisor ;;
    */pill-vm-darwin) ent=com.apple.security.virtualization ;;
    *) ent="" ;;
  esac
  # Every arch of a universal file.
  codesign --verify --strict "$f" || fail "$top: $name does not verify"
  archs="$(lipo -archs "$f")" && [ -n "${archs// /}" ] || fail "$top: $name's archs cannot be read"
  # codesign shows one arch's signature, this Mac's, unless told which.
  case "${archs% }" in
    *" "*) for slice in $archs; do audit_signature "$name ($slice)" "$ent" -a "$slice" "$f"; done ;;
    *) audit_signature "$name" "$ent" "$f" ;;
  esac
}
any_library=com.apple.security.cs.disable-library-validation
# What is wrong with a program's entitlements, from their plist on stdin: its
# own must be there, and true, and $any_library is pill-dictation-worker's
# alone, which holds nothing else. The same function as
# check-macos-signatures.sh's, which says why.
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
audit_signature() { # name entitlement codesign's-arguments...
  local name="$1" ent="$2" info ents wrong
  shift 2
  info="$(codesign -dvv "$@" 2>&1)" || fail "$top: $name's signature cannot be read"
  if grep -q '^Signature=adhoc' <<<"$info"; then fail "$top: $name is ad hoc signed"; fi
  grep -q '^Authority=Developer ID Application:' <<<"$info" || fail "$top: $name is not signed with a Developer ID Application certificate"
  # --team-id is never the personal team's (refused above).
  grep -q "^TeamIdentifier=$team\$" <<<"$info" || fail "$top: $name is signed by another team than $team ($(sed -n 's/^TeamIdentifier=//p' <<<"$info"))"
  grep -Eq '^CodeDirectory .*flags=0x[0-9a-fA-F]+\([^)]*runtime[^)]*\)' <<<"$info" || fail "$top: $name has no hardened runtime"
  grep -q '^Timestamp=' <<<"$info" || fail "$top: $name has no secure timestamp"
  # Its own entitlement, without which macOS starts the Isolated VM's programs
  # no VM. Any library, whoever signed it: pill-dictation-worker's to load, with
  # no other entitlement, and no other's, pill-hub's least of all.
  ents="$(codesign -d --entitlements - --xml "$@" 2>/dev/null)" || fail "$top: $name's entitlements cannot be read"
  wrong="$(entitlements_wrong "$ent" <<<"$ents")" || fail "$top: $name's entitlements cannot be checked"
  [ -z "$wrong" ] || fail "$top: $name $wrong"
}

verify_app() {
  codesign --verify --strict --deep --verbose=2 "$root/PillNode.app" || fail "$top: PillNode.app does not verify"
}

field() { # name json
  python3 -I -c 'import json, sys; print(json.loads(sys.stdin.read() or "{}").get(sys.argv[1]) or "")' "$1" <<<"$2" 2>/dev/null || true
}

# Sent and waited for; anything but Accepted, and notarytool's own success,
# fails, with Apple's log of why.
notarize() { # zip
  local result id status rc=0
  result="$(xcrun notarytool submit "$1" "${notary[@]}" --wait --timeout 30m --output-format json)" || rc=$?
  id="$(field id "$result")"
  status="$(field status "$result")"
  echo "notarization of $top: ${status:-no answer} (${id:-no id})"
  if [ "$rc" != 0 ] || [ "$status" != Accepted ]; then
    [ -z "$id" ] || xcrun notarytool log "$id" "${notary[@]}" || true
    fail "$top was not notarized: ${status:-no answer} (notarytool's exit $rc)"
  fi
}

# Accepted already, so a ticket not there yet is waited for: never sent again.
staple() { # app
  local try=1 rc
  while :; do
    rc=0
    xcrun stapler staple "$1" || rc=$?
    [ "$rc" != 0 ] || return 0
    echo "stapling $top: try $try of $staple_attempts failed (exit $rc)" >&2
    [ "$try" -lt "$staple_attempts" ] || fail "$top: PillNode.app was not stapled"
    try=$((try + 1))
    sleep "$staple_delay"
  done
}

# Gatekeeper's own answer. The source says why it was accepted: on a Mac with
# assessments off, every app is (`override=security disabled`), but only one
# whose notarization it found has this source.
assess() { # app
  local said rc=0
  spctl --status || true
  said="$(spctl --assess --type exec --verbose=4 "$1" 2>&1)" || rc=$?
  printf '%s\n' "$said"
  [ "$rc" = 0 ] || fail "$top: Gatekeeper refuses PillNode.app (exit $rc)"
  grep -qx 'source=Notarized Developer ID' <<<"$said" || fail "$top: Gatekeeper does not take PillNode.app for notarized"
}

sha256() { # file
  if command -v sha256sum >/dev/null 2>&1; then sha256sum "$1" | cut -d' ' -f1; else shasum -a 256 "$1" | cut -d' ' -f1; fi
}

sign_dylib=(codesign --force --options runtime --timestamp)
[ -z "${PILL_MACOS_SIGN_KEYCHAIN:-}" ] || sign_dylib+=(--keychain "$PILL_MACOS_SIGN_KEYCHAIN")
sign_dylib+=(--sign "$identity")
macos_sign() {
  PILL_MACOS_SIGN_IDENTITY="$identity" PILL_MACOS_SIGN_KEYCHAIN="${PILL_MACOS_SIGN_KEYCHAIN:-}" PILL_MACOS_SIGN_TIMESTAMP=1 \
    bash "$here/macos-sign.sh" "$@"
}

sign_tarball() { # arch
  local extract="$work/$1/extract" send="$work/$1/notarize" f line kind rel n sum required unreadable
  local programs dylibs code
  top="pill-v$version-macos-$1"
  root="$extract/$top"
  programs=() dylibs=() code=()
  echo "== $top"

  sum="$(sha256 "$in_dir/$top.tar.gz")"
  printf '%s  %s\n' "$sum" "$top.tar.gz" >>"$work/unsigned"
  check_entries "$in_dir/$top.tar.gz" "$top"
  mkdir -p "$extract" "$send"
  "$tar" --no-same-owner -xpzf "$in_dir/$top.tar.gz" -C "$extract"
  [ -d "$root/PillNode.app/Contents" ] || fail "$top has no PillNode.app"

  # Lists are read on fd 3, so no program started in a loop takes one for its
  # own input, and a line whole, so a name keeps its spaces.
  scan "$root" >"$work/$1/before"
  while IFS= read -r line <&3; do
    kind="${line%% *}" rel="${line#* }"
    case "$kind $rel" in
      "code PillNode.app/"* | "odd PillNode.app/"*) ;; # macos-sign.sh --node-app's, then the audit's
      "code "*.dylib) code+=("$rel"); dylibs+=("$root/$rel") ;;
      "code "*) code+=("$rel"); programs+=("$root/$rel") ;;
      # Never let through unsigned, or packed without its +x below.
      "odd "*) fail "$top: $rel is a program or library by its name or mode but not Mach-O: it cannot be signed" ;;
    esac
  done 3<"$work/$1/before"
  for required in pill pill-hub pill-node pill-dictation-worker cua/cua-driver; do
    grep -qxF "code $required" "$work/$1/before" || fail "$top has no $required to sign"
  done

  if [ "${#dylibs[@]}" -gt 0 ]; then
    for f in "${dylibs[@]}"; do "${sign_dylib[@]}" "$f"; done
  fi
  for f in "${programs[@]}"; do macos_sign "$f"; done
  macos_sign --node-app "$root/PillNode.app"

  # All of it again, from the disk: what no step above signed is caught here.
  scan "$root" >"$work/$1/after"
  n=0
  while IFS= read -r line <&3; do
    kind="${line%% *}" rel="${line#* }"
    [ "$kind" = code ] || continue
    audit "$root/$rel"
    n=$((n + 1))
  done 3<"$work/$1/after"
  verify_app
  echo "audited $n Mach-O files: Developer ID $team, hardened, timestamped"

  # The signed code alone, each where it is in the tarball.
  cp -Rp "$root/PillNode.app" "$send/PillNode.app"
  for rel in "${code[@]}"; do
    mkdir -p "$send/$(dirname "$rel")"
    cp -Rp "$root/$rel" "$send/$rel"
  done
  ditto -c -k "$send" "$work/$1/notarize.zip"
  notarize "$work/$1/notarize.zip"
  staple "$root/PillNode.app"
  xcrun stapler validate "$root/PillNode.app"
  verify_app
  assess "$root/PillNode.app"

  unreadable="$(find "$root" ! -perm -o+r -print)"
  [ -z "$unreadable" ] || fail "$top: not world-readable: $unreadable"
  # package.sh's modes: folders and Mach-O code 0755, wherever it is, and in
  # PillNode.app what is right in MacOS and Helpers, and the dylibs right in
  # Frameworks; the rest 0644, a nested app's Info.plist among it.
  find "$root" -type d -exec chmod 0755 {} +
  find "$root" -type f -exec chmod 0644 {} +
  while IFS= read -r line <&3; do
    kind="${line%% *}" rel="${line#* }"
    [ "$kind" != code ] || chmod 0755 "$root/$rel"
  done 3<"$work/$1/after"
  for f in MacOS Helpers; do
    [ ! -d "$root/PillNode.app/Contents/$f" ] || find "$root/PillNode.app/Contents/$f" -mindepth 1 -maxdepth 1 -type f -exec chmod 0755 {} +
  done
  [ ! -d "$root/PillNode.app/Contents/Frameworks" ] || find "$root/PillNode.app/Contents/Frameworks" -mindepth 1 -maxdepth 1 -type f -name '*.dylib' -exec chmod 0755 {} +
  verify_app

  # package.sh's own packing.
  "$tar" --exclude='._*' --sort=name --format=pax --mtime="@$SOURCE_DATE_EPOCH" --owner=0 --group=0 --numeric-owner \
    --pax-option=exthdr.name=%d/PaxHeaders/%f,delete=atime,delete=ctime \
    -C "$extract" -cf - "$top" | gzip -n -9 >"$staged/$top.tar.gz"
  "$tar" -tzf "$staged/$top.tar.gz" >"$work/$1/packed"
  if grep -Eq '(^|/)\._' "$work/$1/packed"; then fail "$top.tar.gz holds AppleDouble files"; fi
  # What a Mac unpacks, not what was packed: the modes above are set after the
  # app was last looked at.
  mkdir "$work/$1/as-packed"
  "$tar" --no-same-owner -xpzf "$staged/$top.tar.gz" -C "$work/$1/as-packed" "$top/PillNode.app"
  bash "$here/check-macos-app.sh" "$work/$1/as-packed/$top/PillNode.app" || fail "$top.tar.gz packs PillNode.app wrong: as unpacked it fails check-macos-app.sh"
  codesign --verify --strict --deep "$work/$1/as-packed/$top/PillNode.app" || fail "$top.tar.gz: PillNode.app does not verify as unpacked"
  rm -rf "${work:?}/$1"
}

for arch in $arches; do sign_tarball "$arch"; done

# Every arch passed: put in place together.
unsigned="pill-v$version-macos-unsigned.sha256"
sort -k2 "$work/unsigned" >"$staged/$unsigned"
chmod 0644 "$staged/$unsigned"
for arch in $arches; do
  name="pill-v$version-macos-$arch.tar.gz"
  mv -f "$staged/$name" "$out_dir/$name"
  sum="$(sha256 "$out_dir/$name")"
  echo "$sum  $name"
done
mv -f "$staged/$unsigned" "$out_dir/$unsigned"
echo "before signing ($unsigned):"
cat "$out_dir/$unsigned"
