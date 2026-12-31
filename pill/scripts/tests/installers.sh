#!/usr/bin/env bash
# Tests of the installer scripts that run on any system (Linux, macOS, Boat):
# make-macos-dmg.sh's checks of its arguments and the folder it lays out
# (--stage-only; the image itself needs macOS's hdiutil), dmg-ds-store.py's
# Finder layout (the .DS_Store read back: window, icons, background), and
# render-homebrew-cask.sh's cask (by checksum, and verified, against stand-in
# pill-release and gh), and check-linux-packages.sh run the way the
# release workflow runs it (a bundle path relative to the repo) on stand-in
# packages and stand-in dpkg-deb, rpm, rpm2cpio and file, and the patchelf the
# AppImage is made with (appimage-patchelf.sh); install.sh's
# placing of a macOS tarball's PillNode.app in share/pill, and of the
# programs (the Isolated VM's helpers and libkrun in lib/ among them) in the
# install folder; install.sh --hub and --uninstall-hub end to end (a release
# signed here, stand-in systemctl and launchctl), its options and the hub's
# unit and plist as rendered; what it asks at a terminal, the desktop
# app (.dmg, .deb, .rpm and AppImage, each held to the signed manifest),
# --hub-only, and --node and --uninstall-node, end to end as well;
# install.sh's check of a signature made in a browser (WebAuthn), and
# check-install-keys.sh; the steps of release.yml, mirror.yml and
# deploy-app-pages.yml that decide what is released and mirrored. Linux's
# postinst.sh and postrm.sh are checked for syntax. Runs under macOS's /bin/bash 3.2 too.
#
#   bash pill/scripts/tests/installers.sh
set -uo pipefail
# A host's BASH_ENV would be sourced by every bash run here, some with a
# PATH that holds no more than the tools the test gives them.
unset BASH_ENV
# The bash running this (macOS's /bin/bash 3.2 when run so), never another
# found first on PATH (Homebrew's bash 5).
bash_bin="$(command -v "${BASH:-bash}")"
here="$(cd "$(dirname "$0")/.." && pwd)"
pill="$(cd "$here/.." && pwd)"
dmg="$here/make-macos-dmg.sh"
dsstore="$here/dmg-ds-store.py"
cask="$here/render-homebrew-cask.sh"
# Its real path: macOS's /var and /tmp are links, and the --service-user
# data folder checks walk every folder up to /, refusing links.
# Each step fails closed before the trap is set: bash 3.2's `cd ""` succeeds
# where it is, so a failed mktemp would make tmp this folder, and the trap
# remove it.
tmp="$(mktemp -d "${TMPDIR:-/tmp}/pill-installers-test.XXXXXX")" || exit 1
[ -n "$tmp" ] || exit 1
tmp="$(cd "$tmp" && pwd -P)" || exit 1
[ -n "$tmp" ] || exit 1
trap 'rm -rf "$tmp"' EXIT
failed=0 passed=0

ok() { passed=$((passed + 1)); echo "ok   $1"; }
bad() { failed=$((failed + 1)); echo "FAIL $1" >&2; }
check() { # <name> <command...>: passes when the command succeeds
  local name="$1"; shift
  if "$@" >"$tmp/out" 2>"$tmp/err"; then ok "$name"; else bad "$name: $(cat "$tmp/err")"; fi
}
exits() { # <name> <code> <command...>: passes when the command exits with code
  local name="$1" want="$2"; shift 2
  "$@" >"$tmp/out" 2>"$tmp/err"
  local got=$?
  if [ "$got" = "$want" ]; then ok "$name"; else bad "$name: exit $got, not $want ($(cat "$tmp/err"))"; fi
}

# ---------------------------------------------------------------- syntax
for f in "$dmg" "$cask" "$here/check-linux-packages.sh" "$here/appimage-patchelf.sh" "$pill/desktop/scripts/appimage-live.sh" "$pill/desktop/linux/postinst.sh" "$pill/desktop/linux/postrm.sh" "$here/build-release.sh"; do
  check "bash -n $(basename "$f")" "$bash_bin" -n "$f"
done
check "sh -n postinst.sh" sh -n "$pill/desktop/linux/postinst.sh"
check "sh -n postrm.sh" sh -n "$pill/desktop/linux/postrm.sh"

# ------------------------------------------------------- make-macos-dmg.sh
app="$tmp/build/Pill.app"
mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources"
printf '<?xml version="1.0"?><plist version="1.0"><dict/></plist>\n' >"$app/Contents/Info.plist"
printf '#!/bin/sh\necho pill\n' >"$app/Contents/MacOS/Pill"
chmod +x "$app/Contents/MacOS/Pill"
ln -s Pill "$app/Contents/MacOS/link-to-pill"
printf 'icns' >"$tmp/icon.icns"

exits "dmg: no arguments" 2 "$bash_bin" "$dmg"
exits "dmg: one argument" 2 "$bash_bin" "$dmg" "$app"
exits "dmg: not an .app" 2 "$bash_bin" "$dmg" "$tmp/build" "$tmp/out.dmg"
exits "dmg: a missing app" 2 "$bash_bin" "$dmg" "$tmp/Nope.app" "$tmp/out.dmg"
mkdir -p "$tmp/Empty.app"
exits "dmg: an app with no Info.plist" 2 "$bash_bin" "$dmg" "$tmp/Empty.app" "$tmp/out.dmg"
exits "dmg: out is not a .dmg" 2 "$bash_bin" "$dmg" "$app" "$tmp/out.zip"
exits "dmg: out's folder is missing" 2 "$bash_bin" "$dmg" "$app" "$tmp/no/such/out.dmg"
exits "dmg: a missing icon" 2 "$bash_bin" "$dmg" "$app" "$tmp/out.dmg" --icon "$tmp/none.icns"
exits "dmg: an unknown flag" 2 "$bash_bin" "$dmg" "$app" "$tmp/out.dmg" --sparkle
exits "dmg: a flag with no value" 2 "$bash_bin" "$dmg" "$app" "$tmp/out.dmg" --icon
exits "dmg: a volume name with a slash" 2 "$bash_bin" "$dmg" "$app" "$tmp/out.dmg" --volname "a/b"
exits "dmg: a missing background" 2 "$bash_bin" "$dmg" "$app" "$tmp/out.dmg" --background "$tmp/none.tiff"
printf 'jpeg' >"$tmp/bg.jpg"
exits "dmg: a background that is not a .tiff or .png" 2 "$bash_bin" "$dmg" "$app" "$tmp/out.dmg" --background "$tmp/bg.jpg"
if [ "$(uname -s)" != Darwin ]; then
  exits "dmg: an image needs macOS" 2 "$bash_bin" "$dmg" "$app" "$tmp/out.dmg"
fi
mkdir -p "$tmp/full" && : >"$tmp/full/x"
exits "dmg: a stage folder that is not empty" 2 "$bash_bin" "$dmg" "$app" "$tmp/out.dmg" --stage-only "$tmp/full"

stage="$tmp/stage"
check "dmg: --stage-only lays out the folder" "$bash_bin" "$dmg" "$app/" "$tmp/out.dmg" --icon "$tmp/icon.icns" --stage-only "$stage"
[ -d "$stage/Pill.app" ] && [ -f "$stage/Pill.app/Contents/Info.plist" ] && ok "dmg: Pill.app is in it" || bad "dmg: Pill.app is not in it"
[ -x "$stage/Pill.app/Contents/MacOS/Pill" ] && ok "dmg: the app's program keeps its executable bit" || bad "dmg: the app's program lost its executable bit"
[ -L "$stage/Pill.app/Contents/MacOS/link-to-pill" ] && ok "dmg: a link inside the app stays a link" || bad "dmg: a link inside the app was followed"
[ -L "$stage/Applications" ] && [ "$(readlink "$stage/Applications")" = /Applications ] && ok "dmg: Applications links to /Applications" || bad "dmg: no Applications -> /Applications link"
cmp -s "$tmp/icon.icns" "$stage/.VolumeIcon.icns" && ok "dmg: the volume's icon is .VolumeIcon.icns" || bad "dmg: no .VolumeIcon.icns"
cmp -s "$pill/desktop/dmg/background.tiff" "$stage/.background/background.tiff" && ok "dmg: Pill's background is staged by default" || bad "dmg: no .background/background.tiff"
listing="$(cd "$stage" && ls -A | LC_ALL=C sort | tr '\n' ' ')"
[ "$listing" = ".VolumeIcon.icns .background Applications Pill.app " ] && ok "dmg: nothing else is in it" || bad "dmg: the folder holds: $listing"
check "dmg: without --icon there is no volume icon" "$bash_bin" "$dmg" "$app" "$tmp/out.dmg" --stage-only "$tmp/stage2"
[ ! -e "$tmp/stage2/.VolumeIcon.icns" ] && ok "dmg: no icon given, none staged" || bad "dmg: an icon was staged unasked"
check "dmg: --no-background" "$bash_bin" "$dmg" "$app" "$tmp/out.dmg" --no-background --stage-only "$tmp/stage3"
[ ! -e "$tmp/stage3/.background" ] && ok "dmg: --no-background stages none" || bad "dmg: a background was staged with --no-background"
printf 'png' >"$tmp/other.png"
check "dmg: --background <picture>" "$bash_bin" "$dmg" "$app" "$tmp/out.dmg" --background "$tmp/other.png" --stage-only "$tmp/stage4"
cmp -s "$tmp/other.png" "$tmp/stage4/.background/other.png" && [ "$(ls -A "$tmp/stage4/.background")" = other.png ] \
  && ok "dmg: the background given is staged under its own name" || bad "dmg: --background was not staged as .background/other.png"
# The committed background gone: said, and the image made without one.
mkdir -p "$tmp/nobg/scripts"
cp "$dmg" "$tmp/nobg/scripts/make-macos-dmg.sh"
check "dmg: a missing default background still stages" "$bash_bin" "$tmp/nobg/scripts/make-macos-dmg.sh" "$app" "$tmp/out.dmg" --stage-only "$tmp/stage5"
grep -q "warning: .*background.tiff is missing" "$tmp/err" && [ ! -e "$tmp/stage5/.background" ] \
  && ok "dmg: a missing default background is warned of, none staged" || bad "dmg: no warning for a missing background.tiff ($(cat "$tmp/err"))"
if [ "$(uname -s)" = Darwin ]; then
  tiffutil -info "$pill/desktop/dmg/background.tiff" 2>/dev/null | grep -q "Image Width: 660 Image Length: 440" \
    && tiffutil -info "$pill/desktop/dmg/background.tiff" 2>/dev/null | grep -q "Image Width: 1320 Image Length: 880" \
    && ok "dmg: background.tiff holds 660x440 and 1320x880" || bad "dmg: background.tiff is not a 1x + 2x picture"
fi

# ---------------------------------------------------------- dmg-ds-store.py
# On the staged folder (any file system: the alias takes its numbers from
# stat), read back with a reader of the format written here.
if command -v python3 >/dev/null 2>&1; then
  exits "ds-store: no arguments" 2 python3 "$dsstore"
  exits "ds-store: a missing volume" 2 python3 "$dsstore" "$tmp/nowhere" --volname Pill --app Pill.app
  exits "ds-store: an app not on the volume" 2 python3 "$dsstore" "$stage" --volname Pill --app Nope.app
  exits "ds-store: a background not on the volume" 2 python3 "$dsstore" "$stage" --volname Pill --app Pill.app --background .background/none.tiff
  exits "ds-store: a bad window size" 2 python3 "$dsstore" "$stage" --volname Pill --app Pill.app --window big
  exits "ds-store: a negative place" 2 python3 "$dsstore" "$stage" --volname Pill --app Pill.app --app-at -5,10
  exits "ds-store: a place past 32 bits" 2 python3 "$dsstore" "$stage" --volname Pill --app Pill.app --apps-at 10,99999999999
  mkdir -p "$tmp/dash/-Pill.app"; ln -s /Applications "$tmp/dash/Applications"
  check "ds-store: --app=<name> starting with -" python3 "$dsstore" "$tmp/dash" --volname=-Pill "--app=-Pill.app"
  check "ds-store: writes the layout" python3 "$dsstore" "$stage" --volname Pill --app Pill.app --window 660x452 \
    --origin 200,300 --app-at 180,208 --apps-at 480,208 --background .background/background.tiff
  cat >"$tmp/read-ds-store.py" <<'PY'
import plistlib, struct, sys
raw = open(sys.argv[1], "rb").read()
assert raw[:8] == b"\0\0\0\1Bud1", "not a buddy-allocated .DS_Store"
d = raw[4:]
_, root_off, root_size, root_off2 = struct.unpack(">4sIII", d[:16])
assert root_off == root_off2
root = d[root_off:root_off + root_size]
n = struct.unpack(">I", root[:4])[0]
addrs = struct.unpack(">%dI" % n, root[8:8 + 4 * n])
o = 8 + 4 * ((n + 255) // 256 * 256)
assert struct.unpack(">I", root[o:o + 4])[0] == 1 and root[o + 4:o + 9] == b"\x04DSDB"
dsdb = struct.unpack(">I", root[o + 9:o + 13])[0]
blk = lambda i: d[addrs[i] & ~31:(addrs[i] & ~31) + (1 << (addrs[i] & 31))]
node, levels, count, nodes, page = struct.unpack(">5I", blk(dsdb)[:20])
b = blk(node)
leaf, n_rec = struct.unpack(">II", b[:8])
assert leaf == 0 and n_rec == count
o, recs, order = 8, {}, []
for _ in range(n_rec):
    ln = struct.unpack(">I", b[o:o + 4])[0]; o += 4
    name = b[o:o + 2 * ln].decode("utf-16-be"); o += 2 * ln
    code, kind = b[o:o + 4].decode(), b[o + 4:o + 8]; o += 8
    if kind == b"blob":
        ln = struct.unpack(">I", b[o:o + 4])[0]; v = b[o + 4:o + 4 + ln]; o += 4 + ln
    elif kind == b"long":
        v = struct.unpack(">I", b[o:o + 4])[0]; o += 4
    elif kind == b"type":
        v = b[o:o + 4]; o += 4
    else:
        raise AssertionError(kind)
    recs[(name, code)] = v
    order.append((name.lower(), code))
assert order == sorted(order), "records out of order"
bwsp = plistlib.loads(recs[(".", "bwsp")])
icvp = plistlib.loads(recs[(".", "icvp")])
iloc = lambda n: struct.unpack(">II", recs[(n, "Iloc")][:8])
alias = icvp["backgroundImageAlias"]
checks = {
    "window": bwsp["WindowBounds"] == "{{200, 300}, {660, 452}}",
    "bars": not (bwsp["ShowToolbar"] or bwsp["ShowStatusBar"] or bwsp["ShowSidebar"] or bwsp["ShowPathbar"]),
    "icon view": recs[(".", "vstl")] == b"icnv" and recs[(".", "vSrn")] == 1,
    "icons": icvp["iconSize"] == 128 and icvp["arrangeBy"] == "none",
    "picture": icvp["backgroundType"] == 2,
    "alias": alias[4:8] == struct.pack(">hh", len(alias), 2) and "/.background/background.tiff".encode() in alias
             and b"/Volumes/Pill" in alias,
    "app": iloc("Pill.app") == (180, 208),
    "applications": iloc("Applications") == (480, 208),
    "hidden off the window": iloc(".background")[0] > 660 and iloc(".VolumeIcon.icns")[0] > 660
                             and iloc(".DS_Store")[0] > 660,
}
bad = [k for k, v in checks.items() if not v]
print(" ".join(bad))
sys.exit(1 if bad else 0)
PY
  if python3 "$tmp/read-ds-store.py" "$stage/.DS_Store" >"$tmp/ds-out" 2>&1; then
    ok "ds-store: window, icon view, icons, background alias and places read back"
  else
    bad "ds-store: read back wrong: $(cat "$tmp/ds-out")"
  fi
  rm -f "$stage/.DS_Store"
else
  ok "ds-store: skipped (no python3)"
fi

# ------------------------------------------------- render-homebrew-cask.sh
sha="$(printf '0123456789abcdef%.0s' 1 2 3 4)"
check "cask: renders" "$bash_bin" "$cask" --version 1.2.3 --sha256 "$sha" --out "$tmp/Casks/pill.rb"
rb="$tmp/Casks/pill.rb"
has() { grep -qF -- "$2" "$rb" && ok "cask: $1" || bad "cask: $1 (no line with: $2)"; }
has "version" 'version "1.2.3"'
has "sha256" "sha256 \"$sha\""
has "url" 'url "https://releases.pill.dev/v#{version}/Pill-v#{version}-macos-universal.dmg"'
has "name" 'name "Pill"'
has "homepage" 'homepage "https://pill.dev"'
has "macOS 11 or later" 'depends_on macos: ">= :big_sur"'
has "the app" 'app "Pill.app"'
has "zap: the app's data folder" '"~/Library/Application Support/dev.pill.app"'
has "zap: the web view's HTTP storage" '"~/Library/HTTPStorages/dev.pill.app"'
has "zap: the app's preferences" '"~/Library/Preferences/dev.pill.app.plist"'
has "uninstall quits the app first" 'uninstall quit: "dev.pill.app"'
grep -q '^  desc "[^"]\{1,79\}"$' "$rb" && ok "cask: desc is one short line" || bad "cask: desc"
! grep -q '@[A-Z0-9_]*@' "$rb" && ok "cask: no placeholder left" || bad "cask: a placeholder is left"
# The identifier the zap paths use is the app's own.
id="$(sed -n 's/.*"identifier": *"\([^"]*\)".*/\1/p' "$pill/desktop/tauri.conf.json")"
[ -n "$id" ] && ! grep -o 'Library/[^"]*' "$rb" | grep -v "$id" | grep -q . && ok "cask: every zap path is $id's" || bad "cask: a zap path is not $id's"
if command -v ruby >/dev/null 2>&1; then
  check "cask: ruby -c" ruby -c "$rb"
else
  echo "skip cask: ruby -c (no ruby)"
fi

printf '%s  %s\n%s  %s\n' "$(printf 'f%.0s' $(seq 64))" "Pill-v1.2.3-linux-x86_64.deb" "$(printf '%s' "$sha" | tr 'a-f' 'A-F')" "Pill-v1.2.3-macos-universal.dmg" >"$tmp/SHA256SUMS"
check "cask: --sums reads the dmg's line" "$bash_bin" "$cask" --version v1.2.3 --sums "$tmp/SHA256SUMS" --out "$tmp/from-sums.rb"
grep -qF "sha256 \"$sha\"" "$tmp/from-sums.rb" && ok "cask: --sums takes the dmg's sum, lowercased" || bad "cask: --sums took another sum"
printf '%s *%s\n' "$sha" "Pill-v1.2.3-macos-universal.dmg" >"$tmp/SUMS-binary"
check "cask: --sums reads sha256sum's binary marker" "$bash_bin" "$cask" --version 1.2.3 --sums "$tmp/SUMS-binary"
exits "cask: --sums with no line for the version" 1 "$bash_bin" "$cask" --version 9.9.9 --sums "$tmp/SHA256SUMS"
exits "cask: no version" 2 "$bash_bin" "$cask" --sha256 "$sha"
exits "cask: not a version" 2 "$bash_bin" "$cask" --version 1.2 --sha256 "$sha"
exits "cask: not a version (letters)" 2 "$bash_bin" "$cask" --version 'x"; system "id' --sha256 "$sha"
exits "cask: no checksum" 2 "$bash_bin" "$cask" --version 1.2.3
exits "cask: a short checksum" 2 "$bash_bin" "$cask" --version 1.2.3 --sha256 abc123
exits "cask: a checksum that is not hex" 2 "$bash_bin" "$cask" --version 1.2.3 --sha256 "$(printf 'z%.0s' $(seq 64))"
for f in "$sha"$'\n' "$sha"$'\n\n' " $sha" "$sha " "${sha%????}"$'\n'"${sha#????}" "$sha"$'\n'"$sha"; do
  exits "cask: a SHA-256 with whitespace: $(printf '%q' "$f")" 2 "$bash_bin" "$cask" --version 1.2.3 --sha256 "$f" --out "$tmp/no-cask.rb"
  grep -qF "is not a SHA-256" "$tmp/err" && [ ! -e "$tmp/no-cask.rb" ] && ok "  ... said, and no cask is written" || bad "  ... $(cat "$tmp/err")"
done
exits "cask: --version v, of an empty variable" 2 "$bash_bin" "$cask" --version v --sha256 "$sha"
grep -qF "v is not a version" "$tmp/err" && ok "  ... said" || bad "  ... $(cat "$tmp/err")"
exits "cask: both --sha256 and --sums" 2 "$bash_bin" "$cask" --version 1.2.3 --sha256 "$sha" --sums "$tmp/SHA256SUMS"
exits "cask: unreadable sums" 2 "$bash_bin" "$cask" --version 1.2.3 --sums "$tmp/none"
exits "cask: an unknown flag" 2 "$bash_bin" "$cask" --version 1.2.3 --sha256 "$sha" --tap x
check "cask: a pre-release version" "$bash_bin" "$cask" --version 1.2.3-rc.1 --sha256 "$sha"
grep -qF 'version "1.2.3-rc.1"' "$tmp/out" && ok "cask: the pre-release is its version" || bad "cask: the pre-release version"

# The cask published to the tap: from a disk image pill-release and gh both
# vouch for. Each a stand-in here, logging what it was asked: pill-release
# answers as the real one does, for the version, commit and SHA-256 in
# $cv/version, $cv/commit and $cv/sha256, and either refuses while
# $cv/<name>-refuses is there, or runs $cv/<name>-does as it answers. Its
# --version, not logged, is what $cv/says-version holds, else this checkout's.
# The renderer is a copy, in a checkout with no pill-release built.
cv="$tmp/cask-verified"
mkdir -p "$cv/bin" "$cv/out" "$cv/pill/scripts" "$cv/pill/packaging"
cp "$cask" "$here/pill-redpill-release" "$cv/pill/scripts/"
cp -R "$pill/packaging/homebrew" "$cv/pill/packaging/"
cp "$pill/Cargo.toml" "$cv/pill/"
cv_checkout="$(sed -n 's/^version = "\(.*\)"$/\1/p' "$pill/Cargo.toml" | head -n 1)"
cv_dmg="$cv/Pill-v1.2.3-macos-universal.dmg"
printf 'the disk image' >"$cv_dmg"
cv_sha="$(if command -v sha256sum >/dev/null 2>&1; then sha256sum "$cv_dmg"; else shasum -a 256 "$cv_dmg"; fi | cut -d' ' -f1)"
for f in manifest.json manifest.json.sig root.json bundle.json; do echo x >"$cv/$f"; done
cat >"$cv/bin/pill-release" <<FAKE
#!/bin/sh
[ "\$*" != --version ] || { cat "$cv/says-version" 2>/dev/null || echo "pill-release $cv_checkout"; exit 0; }
echo "pill-release \$*" >>"$cv/calls"
[ ! -e "$cv/pill-release-refuses" ] || { echo "pill-release: does not verify" >&2; exit 1; }
[ ! -e "$cv/pill-release-does" ] || . "$cv/pill-release-does"
printf '{"channel":"stable","commit":"%s","manifest_seq":3,"ok":true,"sha256":"%s","version":"%s"}\n' "\$(cat "$cv/commit")" "\$(cat "$cv/sha256")" "\$(cat "$cv/version")"
FAKE
cat >"$cv/bin/gh" <<FAKE
#!/bin/sh
echo "gh \$*" >>"$cv/calls"
echo "Loaded digest"
[ ! -e "$cv/gh-refuses" ] || exit 1
[ ! -e "$cv/gh-does" ] || . "$cv/gh-does"
FAKE
chmod 755 "$cv/bin/pill-release" "$cv/bin/gh"
cv_run() { # <more arguments...>: a verified render of the disk image
  : >"$cv/calls"; rm -f "$cv/out/pill.rb"
  env PATH="$cv/bin:$PATH" "$bash_bin" "$cv/pill/scripts/render-homebrew-cask.sh" --dmg "$cv_dmg" --manifest "$cv/manifest.json" --sig "$cv/manifest.json.sig" --out "$cv/out/pill.rb" "$@"
}
cv_none() { [ ! -e "$cv/out/pill.rb" ] && ok "  ... no cask is written" || bad "  ... a cask was written"; }
cv_calls() { # <what> <line...>: exactly what the two were asked, in order
  local what="$1"; shift
  [ "$(cat "$cv/calls")" = "$(printf '%s\n' "$@")" ] && ok "  ... $what" || bad "  ... $what: $(cat "$cv/calls")"
}
cv_verify="pill-release verify --channel stable --manifest $cv/manifest.json --sig $cv/manifest.json.sig --artifact $cv_dmg"
cv_commit=0123456789abcdef0123456789abcdef01234567
cv_gh="gh attestation verify $cv_dmg --repo pill-tech/pill --signer-workflow pill-tech/pill/.github/workflows/release.yml --source-digest $cv_commit"
echo 1.2.3 >"$cv/version"; echo "$cv_commit" >"$cv/commit"; echo "$cv_sha" >"$cv/sha256"
check "cask, verified: renders" cv_run
[ ! -s "$tmp/out" ] && ok "  ... with nothing of gh's on stdout" || bad "  ... stdout: $(cat "$tmp/out")"
grep -qF 'version "1.2.3"' "$cv/out/pill.rb" && grep -qF "sha256 \"$cv_sha\"" "$cv/out/pill.rb" && ok "  ... the manifest's version, the disk image's own SHA-256" || bad "  ... $(cat "$cv/out/pill.rb")"
cv_calls "the signed manifest first, then the provenance, of its commit" "$cv_verify" "$cv_gh"
# shellcheck disable=SC2010 # one file, by its own name
[ "$(ls -A "$cv/out")" = pill.rb ] && ls -l "$cv/out/pill.rb" | grep -q '^-rw-r--r--' && ok "  ... one file, readable, nothing left beside it" || bad "  ... $(ls -lA "$cv/out")"
"$bash_bin" "$cask" --version 1.2.3 --sha256 "$cv_sha" >"$cv/by-hand.rb"
cmp -s "$cv/by-hand.rb" "$cv/out/pill.rb" && ok "  ... the same cask as by hand" || bad "  ... another cask than by hand"
! grep -qE 'preflight|postflight|system_command' "$cv/out/pill.rb" && ok "  ... with no hook in it" || bad "  ... a hook is in it"
check "cask, verified: every option" cv_run --version v1.2.3 --root "$cv/root.json" --repo o/r --commit "$cv_commit" --bundle "$cv/bundle.json" --deny-self-hosted-runners --pill-release "$cv/bin/pill-release"
cv_calls "each handed on" "pill-release verify --channel stable --root $cv/root.json --manifest $cv/manifest.json --sig $cv/manifest.json.sig --artifact $cv_dmg" \
  "gh attestation verify $cv_dmg --repo o/r --signer-workflow o/r/.github/workflows/release.yml --source-digest $cv_commit --bundle $cv/bundle.json --deny-self-hosted-runners"
: >"$cv/pill-release-refuses"
exits "cask, verified: a manifest or a checksum that does not verify" 1 cv_run; cv_none
cv_calls "gh is not asked" "$cv_verify"
rm "$cv/pill-release-refuses"
: >"$cv/gh-refuses"
exits "cask, verified: no SLSA provenance" 1 cv_run; cv_none
exits "cask, verified: no SLSA provenance in the bundle" 1 cv_run --bundle "$cv/bundle.json"; cv_none
rm "$cv/gh-refuses"
# The commit: the signed manifest's, --commit's only where it names none.
cv_other="$(printf 'f%.0s' $(seq 40))"
exits "cask, verified: another commit than the signed manifest's" 1 cv_run --commit "$cv_other"; cv_none
cv_calls "gh is not asked" "$cv_verify"
for c in "" abc123; do
  echo "$c" >"$cv/commit"
  exits "cask, verified: a manifest whose commit is '$c', and no --commit" 1 cv_run; cv_none
  cv_calls "gh is not asked" "$cv_verify"
done
check "  ... with --commit" cv_run --commit "$cv_commit"
cv_calls "which gh is asked for" "$cv_verify" "$cv_gh"
grep -q "names no full commit" "$tmp/err" && ok "  ... and it says so" || bad "  ... $(cat "$tmp/err")"
echo "$cv_commit" >"$cv/commit"
# The disk image: the one the manifest signs for, from the first check to
# after the last.
for c in "" "$cv_other"; do
  echo "$c" >"$cv/sha256"
  exits "cask, verified: a manifest whose SHA-256 is '$c'" 1 cv_run; cv_none
done
echo "$cv_sha" >"$cv/sha256"
for by in pill-release gh; do
  echo "printf x >>'$cv_dmg'" >"$cv/$by-does"
  exits "cask, verified: a disk image that changes while $by checks it" 1 cv_run; cv_none
  rm "$cv/$by-does"; printf 'the disk image' >"$cv_dmg"
done
# A cask there already is kept when the new one is refused.
: >"$cv/gh-refuses"; echo old >"$cv/out/kept.rb"
exits "cask, verified: refused, over a cask there already" 1 cv_run --out "$cv/out/kept.rb"
[ "$(cat "$cv/out/kept.rb")" = old ] && [ "$(ls -A "$cv/out")" = kept.rb ] && ok "  ... which is kept" || bad "  ... $(ls -lA "$cv/out")"
rm "$cv/gh-refuses"; rm -f "$cv/out/kept.rb"
exits "cask: --out a folder" 2 "$bash_bin" "$cask" --version 1.2.3 --sha256 "$sha" --out "$cv/out"
# Nor is a link or a pipe there replaced by a file.
co="$tmp/cask-out"
mkdir "$co"
echo old >"$co/target.rb"; ln -s target.rb "$co/link.rb"; ln -s none.rb "$co/dangling.rb"; mkfifo "$co/pipe.rb"
co_was="$(ls -A "$co")"
for f in link dangling pipe; do
  exits "cask: --out a $f" 2 "$bash_bin" "$cask" --version 1.2.3 --sha256 "$sha" --out "$co/$f.rb"
  grep -qF "$co/$f.rb is there and is not a regular file" "$tmp/err" && ok "  ... said" || bad "  ... said: $(cat "$tmp/err")"
done
[ "$(readlink "$co/link.rb")" = target.rb ] && [ "$(readlink "$co/dangling.rb")" = none.rb ] && [ -p "$co/pipe.rb" ] \
  && [ "$(cat "$co/target.rb")" = old ] && [ "$(ls -A "$co")" = "$co_was" ] && ok "  ... each left as it was, nothing written" || bad "  ... $(ls -lA "$co")"
# On a verified render it is refused before either is asked.
for f in "$co/link.rb" "$co/dangling.rb" "$co/pipe.rb" "$cv/out"; do
  exits "cask, verified: --out ${f#"$tmp/"}, no regular file" 2 cv_run --out "$f"
  [ ! -s "$cv/calls" ] && ok "  ... before anything was asked" || bad "  ... asked: $(cat "$cv/calls")"
done
[ "$(ls -A "$co")" = "$co_was" ] && [ -z "$(ls -A "$cv/out")" ] && ok "  ... nothing left beside any" || bad "  ... $(ls -lA "$co" "$cv/out")"
# And again before it is written: a link put there while gh checks.
echo "ln -s '$co/target.rb' '$cv/out/pill.rb'" >"$cv/gh-does"
exits "cask, verified: an --out that becomes a link while it is checked" 2 cv_run
rm "$cv/gh-does"
cv_calls "after both were asked" "$cv_verify" "$cv_gh"
[ -L "$cv/out/pill.rb" ] && [ "$(cat "$co/target.rb")" = old ] && [ "$(ls -A "$cv/out")" = pill.rb ] && ok "  ... the link left as it was, nothing written" || bad "  ... $(ls -lA "$cv/out")"
check "cask: --out a regular file there already" "$bash_bin" "$cask" --version 1.2.3 --sha256 "$sha" --out "$co/target.rb"
grep -qF 'version "1.2.3"' "$co/target.rb" && ok "  ... is replaced" || bad "  ... is not replaced"
exits "cask, verified: --version v, of an empty variable" 2 cv_run --version v; cv_none
exits "cask, verified: another version than asked for" 1 cv_run --version 1.2.4; cv_none
echo 1.2.4 >"$cv/version"
exits "cask, verified: a manifest of another version than the disk image's" 1 cv_run; cv_none
printf '1.2.3"; system "id\n' >"$cv/version"
exits "cask, verified: a manifest whose version is none" 1 cv_run --version 1.2.3-x; cv_none
: >"$cv/version"
exits "cask, verified: a manifest that names no version" 1 cv_run; cv_none
echo 1.2.3 >"$cv/version"
cp "$cv_dmg" "$cv/Pill-v1.2.3-linux-x86_64.AppImage"
exits "cask, verified: another of the release's files" 1 cv_run --dmg "$cv/Pill-v1.2.3-linux-x86_64.AppImage"; cv_none
exits "cask, verified: no pill-release" 1 cv_run --pill-release "$cv/none"; cv_none
# Which pill-release: one of this checkout's version or later, this checkout's
# own before PATH's, and --pill-release's before both.
for old in "pill-release 0.0.9" "pill-release unknown" ""; do
  echo "$old" >"$cv/says-version"
  exits "cask, verified: a pill-release whose --version is '$old'" 1 cv_run; cv_none
  grep -qF "$cv_checkout (pill/Cargo.toml)" "$tmp/err" && grep -qF "cd pill && cargo build --release --locked -p pill-release" "$tmp/err" && ok "  ... said, and the fix" || bad "  ... $(cat "$tmp/err")"
  exits "  ... given as --pill-release" 1 cv_run --pill-release "$cv/bin/pill-release"; cv_none
  [ ! -s "$cv/calls" ] && ok "  ... and nothing was asked" || bad "  ... $(cat "$cv/calls")"
done
echo "pill-release 999.0.0" >"$cv/says-version"
check "cask, verified: a later pill-release" cv_run
( unset HOME XDG_CACHE_HOME; cv_run ) >"$tmp/out" 2>"$tmp/err" && ok "cask, verified: with no HOME" || bad "cask, verified: with no HOME: $(cat "$tmp/err")"
mkdir -p "$cv/pill/target/release"
printf '#!/bin/sh\n[ "$*" != --version ] || { echo "pill-release %s"; exit 0; }\necho "checkout $*" >>"%s/calls"\nexit 1\n' "$cv_checkout" "$cv" >"$cv/pill/target/release/pill-release"
chmod 755 "$cv/pill/target/release/pill-release"
exits "cask, verified: this checkout's pill-release before PATH's" 1 cv_run; cv_none
[ "$(cut -d' ' -f1 "$cv/calls" | sort -u)" = checkout ] && ok "  ... it alone is asked" || bad "  ... $(cat "$cv/calls")"
check "  ... --pill-release's before it" cv_run --pill-release "$cv/bin/pill-release"
! grep -q '^checkout' "$cv/calls" && ok "  ... it is not asked" || bad "  ... $(cat "$cv/calls")"
echo "pill-release 0.0.9" >"$cv/says-version"
exits "  ... an older one on PATH is no matter" 1 cv_run; cv_none
[ "$(cut -d' ' -f1 "$cv/calls" | sort -u)" = checkout ] && ok "  ... it alone is asked" || bad "  ... $(cat "$cv/calls")"
rm -r "$cv/says-version" "$cv/pill/target"
exits "cask, verified: with --sha256" 2 cv_run --sha256 "$sha"; cv_none
exits "cask, verified: with --sums" 2 cv_run --sums "$tmp/SHA256SUMS"; cv_none
exits "cask, verified: a short commit" 2 cv_run --commit 0123456; cv_none
exits "cask, verified: not a repository" 2 cv_run --repo pill; cv_none
exits "cask, verified: a bundle that is not there" 2 cv_run --bundle "$cv/none"; cv_none
exits "cask, verified: a manifest that is not there" 2 cv_run --manifest "$cv/none"; cv_none
[ ! -s "$cv/calls" ] && ok "  ... and nothing was asked" || bad "  ... $(cat "$cv/calls")"
exits "cask, verified: no --sig" 2 "$bash_bin" "$cask" --dmg "$cv_dmg" --manifest "$cv/manifest.json"
exits "cask, verified: no --manifest" 2 "$bash_bin" "$cask" --dmg "$cv_dmg" --sig "$cv/manifest.json.sig"
# A check spoken of with a checksum taken on trust is one nobody made.
for f in "--manifest $cv/manifest.json" "--sig $cv/manifest.json.sig" "--bundle $cv/bundle.json" "--commit $cv_commit" "--repo o/r" "--root $cv/root.json" "--pill-release x" --deny-self-hosted-runners; do
  # shellcheck disable=SC2086 # an option and its value
  exits "cask: ${f%% *} without --dmg" 2 "$bash_bin" "$cask" --version 1.2.3 --sha256 "$sha" $f
done
# The real pill-release, where one is built: a release signed with a test key.
cv_pr="$pill/target/debug/pill-release"
if [ -x "$cv_pr" ]; then
  mkdir -p "$cv/real"
  cp "$cv_dmg" "$cv/real/"
  "$cv_pr" sums --dist "$cv/real" && "$cv_pr" root test >"$cv/root.json"
  # From a folder in no source tree: the commit is made up, and a checkout is
  # asked what it says of the oldest app.
  cv_sign() { (cd "$cv/real" && "$cv_pr" "$@"); }
  check "cask, verified: a release signed here" cv_sign sign v1.2.3 --dist "$cv/real" --seq 1 --test-key primary --no-attestation --commit "$cv_commit" --root "$cv/root.json" --protocol 1..1
  cv_real() { cv_run --dmg "$cv/real/Pill-v1.2.3-macos-universal.dmg" --manifest "$cv/real/manifest.json" --sig "$cv/real/manifest.json.sig" --pill-release "$cv_pr" "$@"; }
  check "  ... renders under its root" cv_real --root "$cv/root.json"
  exits "  ... not under the release keys" 1 cv_real; cv_none
  printf x >>"$cv/real/Pill-v1.2.3-macos-universal.dmg"
  exits "  ... nor with one byte more" 1 cv_real --root "$cv/root.json"; cv_none
else
  echo "skip cask, verified, with the real pill-release: none is built"
fi

# -------------------------------------------------- check-linux-packages.sh
# Stand-ins that answer as the real tools do for a whole package, so the
# checker's own logic runs end to end: what it is given is a bundle path
# relative to the folder it runs in, as .github/workflows/release.yml gives it.
root="$tmp/linux"
mkdir -p "$root/repo/bundle/deb" "$root/repo/bundle/rpm" "$root/repo/bundle/appimage" "$root/stubs" "$root/tree"
sidecars="pill-hub pill-node pill-gateway pill-watchdog pill-dictation-worker pill-shim pill-sendblue pill-linq pill-zoho-cliq pill-dropbox-sign pill-quickbooks pill-printenv pill-photon pill-whatsapp pill-telegram pill-sandbox-boat pill-sandbox-instabox pill-sandbox-daytona pill-sandbox-e2b pill-sandbox-boxd pill-sandbox-sprites pill-sandbox-modal pill-sandbox-blaxel pill-sandbox-morph pill-vm-krun pill-vm-net"
files="/usr/bin/pill-desktop /usr/lib/pill/libkrun.so.1 /usr/share/doc/pill/LICENSE-libkrun /usr/share/doc/pill/NOTICE-libkrun /etc/apparmor.d/pill-vm-krun /usr/lib/Pill/app/index.html"
files="$files /usr/lib/pill/cua-driver /usr/share/doc/pill/LICENSE-cua-driver /usr/share/doc/pill/THIRD_PARTY_NOTICES-cua-driver.md"
files="$files /usr/share/doc/pill/LICENSE /usr/share/doc/pill/NOTICE /usr/share/doc/pill/THIRD_PARTY_NOTICES.md /usr/share/doc/pill/LICENSES-pill-vm-net.txt"
for b in $sidecars; do files="$files /usr/bin/$b"; done
printf '%s\n' $files >"$root/files"
for f in $files; do mkdir -p "$root/tree$(dirname "$f")"; printf 'x' >"$root/tree$f"; done
chmod +x "$root/tree/usr/bin/"* "$root/tree/usr/lib/pill/cua-driver"
: >"$root/repo/bundle/deb/Pill_0.1.0_amd64.deb"
: >"$root/repo/bundle/rpm/Pill-0.1.0-1.x86_64.rpm"
cat >"$root/repo/bundle/appimage/Pill_0.1.0_amd64.AppImage" <<STUB
#!/bin/sh
# Extracts into the folder it is run from, as an AppImage does.
[ "\$1" = --appimage-extract ] || exit 3
echo "extracted in \$(pwd)" >>"$root/appimage.log"
mkdir -p squashfs-root && cp -R "$root/tree/." squashfs-root/
printf '[Desktop Entry]\nExec=pill-desktop\n' >squashfs-root/Pill.desktop
: >squashfs-root/Pill.png; : >squashfs-root/AppRun
STUB
chmod +x "$root/repo/bundle/appimage/Pill_0.1.0_amd64.AppImage"
cat >"$root/stubs/dpkg-deb" <<STUB
#!/bin/sh
case "\$1" in
  -I) printf ' Package: pill\n Depends: libwebkit2gtk-4.1-0\n' ;;
  -c) while IFS= read -r f; do if [ -x "$root/tree\$f" ]; then m=-rwxr-xr-x; else m=-rw-r--r--; fi; echo "\$m 0/0 1 2026-12-07 00:00 .\$f"; done <"$root/files" ;;
  -e) mkdir -p "\$3"; printf '#!/bin/sh\napparmor_parser -r x || true\n' >"\$3/postinst"; printf '#!/bin/sh\nexit 0\n' >"\$3/postrm"; chmod +x "\$3/postinst" "\$3/postrm" ;;
  # The AppImage's tree, unless a test gives the .deb one of its own.
  -x) mkdir -p "\$3"; t="$root/deb-tree"; [ -d "\$t" ] || t="$root/tree"; cp -R "\$t/." "\$3/" ;;
  *) exit 9 ;;
esac
STUB
cat >"$root/stubs/rpm" <<STUB
#!/bin/sh
case "\$*" in
  "-K --nosignature "*) echo "\$3: digests OK" ;;
  "-qp --info "*) echo "Name        : pill" ;;
  "-qp --requires "*) echo "libwebkit2gtk-4.1.so.0()(64bit)" ;;
  "-qp -l "*) cat "$root/files" ;;
  "-qp --scripts "*) printf 'postinstall scriptlet (using /bin/sh):\napparmor_parser -r x || true\npostuninstall scriptlet (using /bin/sh):\ncase "\$1" in remove | purge | 0) ;; *) exit 0 ;; esac\n' ;;
  *) exit 9 ;;
esac
STUB
cat >"$root/stubs/rpm2cpio" <<STUB
#!/bin/sh
cd "$root/tree" && find . | cpio -o -H newc 2>/dev/null
STUB
cat >"$root/stubs/file" <<'STUB'
#!/bin/sh
echo "$1: ELF 64-bit LSB pie executable"
STUB
# Finds the libkrun beside pill-vm-krun, until there is a `no-run-path`; and
# OpenSSL first of more libraries than a pipe holds, once there is an `openssl`.
# (`exec`, so that a pipe closed early ends the stub itself, not a child of it.)
awk 'BEGIN { print "\tlibssl.so.3 => /lib/libssl.so.3 (0x0)"; for (i = 0; i < 20000; i++) print "\tlibother" i ".so.1 => /lib/libother" i ".so.1 (0x0)" }' >"$root/openssl-libs"
cat >"$root/stubs/ldd" <<STUB
#!/bin/sh
case "\$1" in */pill-desktop) [ ! -e "$root/openssl" ] || exec cat "$root/openssl-libs" ;; esac
case "\$1" in */pill-vm-krun) [ -e "$root/no-run-path" ] || echo "	libkrun.so.1 => \${1%/*}/../lib/libkrun.so.1 (0x0)" ;; esac
STUB
chmod +x "$root/stubs/"*
if command -v cpio >/dev/null 2>&1; then
  (cd "$root/repo" && PATH="$root/stubs:$PATH" "$bash_bin" "$here/check-linux-packages.sh" bundle) >"$tmp/linux.out" 2>&1
  got=$?
  # On a case-insensitive file system (macOS's default) /usr/lib/pill and
  # /usr/lib/Pill are one folder, so the stand-in AppImage cannot hold both
  # spellings: that one line is the only failure allowed there.
  : >"$tmp/case-probe"
  others="$(grep '^FAIL' "$tmp/linux.out" | grep -v '/usr/lib/Pill/app/index.html' || true)"
  if [ "$got" = 0 ] && grep -q '^check-linux-packages: ok' "$tmp/linux.out"; then
    ok "linux packages: the checker passes with a relative bundle path"
  elif [ -e "$tmp/CASE-PROBE" ] && [ "$got" = 1 ] && [ -z "$others" ]; then
    ok "linux packages: the checker passes with a relative bundle path (case-insensitive file system: /usr/lib/Pill is /usr/lib/pill here)"
  else
    bad "linux packages: the checker exits $got with a relative bundle path: $(grep -E 'FAIL|No such|not found' "$tmp/linux.out" | head -5 | tr '\n' ' ')"
  fi
  grep -q "extracted in $root/repo" "$root/appimage.log" 2>/dev/null && bad "linux packages: the AppImage was extracted into the repo" || ok "linux packages: the AppImage is extracted in a scratch folder"
  grep -q 'rpm -K\|digests check' "$tmp/linux.out" && ok "linux packages: the .rpm's digests are checked" || bad "linux packages: the .rpm's digests are not checked"
  # Cua Driver that is not executable, or that lands in /usr/bin, is refused.
  chmod -x "$root/tree/usr/lib/pill/cua-driver"
  (cd "$root/repo" && PATH="$root/stubs:$PATH" "$bash_bin" "$here/check-linux-packages.sh" bundle) >"$tmp/linux-cua.out" 2>&1
  grep -q "^FAIL .deb's /usr/lib/pill/cua-driver is not executable" "$tmp/linux-cua.out" && ok "linux packages: a cua-driver that is not executable fails (.deb)" || bad "linux packages: a non-executable cua-driver passed the .deb check"
  grep -q "^FAIL .AppImage's /usr/lib/pill/cua-driver is missing or not executable" "$tmp/linux-cua.out" && ok "linux packages: ... and the AppImage" || bad "linux packages: a non-executable cua-driver passed the AppImage check"
  chmod +x "$root/tree/usr/lib/pill/cua-driver"
  echo /usr/bin/cua-driver >>"$root/files"; printf 'x' >"$root/tree/usr/bin/cua-driver"; chmod +x "$root/tree/usr/bin/cua-driver"
  (cd "$root/repo" && PATH="$root/stubs:$PATH" "$bash_bin" "$here/check-linux-packages.sh" bundle) >"$tmp/linux-cua.out" 2>&1
  grep -q "^FAIL .deb puts cua-driver in /usr/bin" "$tmp/linux-cua.out" && ok "linux packages: a cua-driver in /usr/bin fails" || bad "linux packages: a cua-driver in /usr/bin passed"
  sed -i.bak '\#^/usr/bin/cua-driver$#d' "$root/files"; rm -f "$root/tree/usr/bin/cua-driver"
  # So is a VM helper that finds no libkrun of the AppImage's by itself.
  : >"$root/no-run-path"
  (cd "$root/repo" && PATH="$root/stubs:$PATH" "$bash_bin" "$here/check-linux-packages.sh" bundle) >"$tmp/linux-krun.out" 2>&1
  grep -q "^FAIL .AppImage's pill-vm-krun does not find its own libkrun" "$tmp/linux-krun.out" && ok "linux packages: a pill-vm-krun that finds no libkrun fails" || bad "linux packages: a pill-vm-krun that finds no libkrun passed"
  rm "$root/no-run-path"
  # And a pill-desktop that links OpenSSL, however much else it links.
  : >"$root/openssl"
  (cd "$root/repo" && PATH="$root/stubs:$PATH" "$bash_bin" "$here/check-linux-packages.sh" bundle) >"$tmp/linux-ssl.out" 2>&1
  grep -q "^FAIL pill-desktop links OpenSSL" "$tmp/linux-ssl.out" && ok "linux packages: a pill-desktop that links OpenSSL fails" || bad "linux packages: a pill-desktop that links OpenSSL passed"
  rm "$root/openssl"
  # The static sidecars, on Linux: real ELF programs of this machine's arch,
  # written here byte by byte.
  case "$(uname -s)-$(uname -m)" in Linux-x86_64 | Linux-aarch64) elves=1 ;; *) elves=0 ;; esac
  if [ "$elves" = 1 ] && command -v readelf >/dev/null 2>&1 && command -v python3 >/dev/null 2>&1; then
    cat >"$root/elf.py" <<'PY'
# elf.py <out> <what it does: an exit code, or crash> [exec | [interp] [needed] [runpath[=<path>]] [rpath[=<path>]]]
# A program with a dynamic section and no interpreter, as a static-pie one is,
# unless told otherwise. exec: a static one that is not a pie, at an address of
# its own and with no dynamic section (pill-vm-net, and aarch64's sidecars).
import os, struct, sys
out, does, extra = sys.argv[1], sys.argv[2], sys.argv[3:]
x86 = os.uname().machine == "x86_64"
if does == "crash":  # a jump to 0
    code = bytes.fromhex("31c0ffe0") if x86 else struct.pack("<2I", 0xD2800000, 0xD61F0000)
elif x86:  # exit(does)
    code = b"\xb8\x3c\0\0\0\xbf" + struct.pack("<I", int(does)) + b"\x0f\x05"
else:
    code = struct.pack("<3I", 0xD2800BA8, 0xD2800000 | int(does) << 5, 0xD4000001)
static_exec = "exec" in extra
assert not static_exec or extra == ["exec"]
base = 0x400000 if static_exec else 0
names, paths = b"\0libc.so.6\0", []
for what, _, path in (e.partition("=") for e in extra):
    if what in ("runpath", "rpath"):
        paths.append(({"runpath": 29, "rpath": 15}[what], len(names)))
        names += (path or "$ORIGIN/../lib").encode() + b"\0"
interp = b"/nowhere/ld.so\0"
at = 64 + 56 * 3
code_at, at = at, at + len(code) + -len(code) % 8
names_at, at = at, at + len(names) + -len(names) % 8
interp_at, at = at, at + len(interp) + -len(interp) % 8
tags = [(5, names_at), (10, len(names))]
if "needed" in extra: tags.append((1, 1))
tags += paths
dyn = b"".join(struct.pack("<2Q", *t) for t in tags + [(0, 0)])
end = at + len(dyn)
seg = lambda kind, off, size: struct.pack("<2I6Q", kind, 5 if kind == 1 else 4, off, base + off, base + off, size, size, 0x10000 if kind == 1 else 8)
none = seg(0, 0, 0)
segs = seg(1, 0, end) + (none if static_exec else seg(2, at, len(dyn))) + (seg(3, interp_at, len(interp)) if "interp" in extra else none)
head = b"\x7fELF\2\1\1" + bytes(9) + struct.pack("<2HI3QI6H", 2 if static_exec else 3, 62 if x86 else 183, 1, base + code_at, 64, 0, 0, 64, 56, 3, 64, 0, 0)
body = bytearray(end)
for where, what in ((0, head + segs), (code_at, code), (names_at, names), (interp_at, interp), (at, dyn)):
    body[where:where + len(what)] = what
with open(out, "wb") as f: f.write(body)
os.chmod(out, 0o755)
PY
    elf() { python3 "$root/elf.py" "$@"; }
    lp_run() { (cd "$root/repo" && PATH="$root/stubs:$PATH" "$bash_bin" "$here/check-linux-packages.sh" bundle) >"$tmp/linux-static.out" 2>&1; }
    # <name> <a failure's words, or nothing>: the checker's only failures are the
    # lines with those words, or it passes.
    lp_says() {
      local name="$1" want="$2" got=0 fails
      lp_run || got=$?
      fails="$(grep '^FAIL' "$tmp/linux-static.out" || true)"
      if [ -z "$want" ]; then
        [ "$got" = 0 ] && [ -z "$fails" ] && ok "$name" || bad "$name: exit $got: $fails"
      elif [ "$got" = 1 ] && [ "$fails" = "FAIL $want" ]; then ok "$name"; else bad "$name: exit $got, not the one failure ($want): $fails"; fi
    }
    statics="pill-node pill-shim pill-printenv pill-zoho-cliq pill-quickbooks pill-dropbox-sign"
    for b in $statics; do elf "$root/tree/usr/bin/$b" 0; done
    elf "$root/tree/usr/bin/pill-vm-net" 0 exec
    for b in pill-hub pill-desktop; do elf "$root/tree/usr/bin/$b" crash interp needed; done
    cp -R "$root/tree" "$root/deb-tree"
    # What a bundler does to a program that is not static, and has to.
    for b in pill-hub pill-desktop; do elf "$root/tree/usr/bin/$b" crash interp needed runpath; done
    lp_says "linux packages: static sidecars that are the .deb's and run pass, and a dynamic one may differ" ""
    n=0; for b in $statics pill-vm-net; do grep -qxF "ok   .AppImage's static $b is the .deb's, byte for byte" "$tmp/linux-static.out" && grep -q "^ok   .AppImage's static $b runs (" "$tmp/linux-static.out" && n=$((n + 1)); done
    [ "$n" = 7 ] && ! grep -q "static pill-hub" "$tmp/linux-static.out" && ok "  ... each compared and run, the dynamic one not" || bad "  ... $n of 7 compared and run"
    grep -qxF "ok   .AppImage's pill-desktop has the rpath \$ORIGIN/../lib" "$tmp/linux-static.out" && ok "  ... and pill-desktop's rpath is looked at" || bad "  ... pill-desktop's rpath is not looked at"
    # pill-desktop with no rpath: what a patchelf that fails leaves, linuxdeploy exiting 0.
    elf "$root/tree/usr/bin/pill-desktop" crash interp needed
    lp_says "linux packages: a pill-desktop with no rpath fails" ".AppImage's pill-desktop has no rpath \$ORIGIN/../lib: none"
    for p in 'runpath=$ORIGIN/../lib64' 'runpath=/x/$ORIGIN/../lib' 'rpath=/usr/lib'; do
      elf "$root/tree/usr/bin/pill-desktop" crash interp needed "$p"
      got=0; lp_run || got=$?
      [ "$got" = 1 ] && [ "$(grep -c '^FAIL' "$tmp/linux-static.out")" = 1 ] && grep "^FAIL .AppImage's pill-desktop has no rpath " "$tmp/linux-static.out" | grep -qF "[${p#*=}]" && ok "linux packages: a pill-desktop with another rpath fails ($p)" || bad "linux packages: a pill-desktop with $p: exit $got: $(grep '^FAIL' "$tmp/linux-static.out")"
    done
    printf x >"$root/tree/usr/bin/pill-desktop"
    got=0; lp_run || got=$?
    [ "$got" = 1 ] && grep -q "^FAIL .AppImage's pill-desktop has no rpath " "$tmp/linux-static.out" && ok "linux packages: a pill-desktop that is ELF in the .deb alone fails" || bad "linux packages: a pill-desktop that is ELF in the .deb alone: exit $got"
    for p in rpath 'runpath=/x:$ORIGIN/../lib' 'runpath=$ORIGIN/../lib:/x'; do
      elf "$root/tree/usr/bin/pill-desktop" crash interp needed "$p"
      lp_says "linux packages: a pill-desktop with the rpath passes ($p)" ""
    done
    # A static program that is not a pie, changed, then dying of a signal.
    printf x >>"$root/tree/usr/bin/pill-vm-net"
    lp_says "linux packages: a static EXEC sidecar the AppImage changed fails" ".AppImage's static pill-vm-net is not the .deb's"
    elf "$root/tree/usr/bin/pill-vm-net" crash exec; cp "$root/tree/usr/bin/pill-vm-net" "$root/deb-tree/usr/bin/"
    lp_says "linux packages: a static EXEC sidecar that dies of a signal fails" ".AppImage's static pill-vm-net --help was killed by signal 11"
    elf "$root/tree/usr/bin/pill-vm-net" 0 exec; cp "$root/tree/usr/bin/pill-vm-net" "$root/deb-tree/usr/bin/"
    printf x >>"$root/tree/usr/bin/pill-shim"
    lp_says "linux packages: a static sidecar the AppImage changed fails" ".AppImage's static pill-shim is not the .deb's"
    elf "$root/tree/usr/bin/pill-shim" 0 runpath; cp "$root/tree/usr/bin/pill-shim" "$root/deb-tree/usr/bin/"
    got=0; lp_run || got=$?
    [ "$got" = 1 ] && grep -q "^FAIL .AppImage's static pill-shim has an rpath: .*RUNPATH" "$tmp/linux-static.out" && ok "linux packages: a static sidecar with a RUNPATH fails" || bad "linux packages: a static sidecar with a RUNPATH: exit $got: $(grep '^FAIL' "$tmp/linux-static.out")"
    elf "$root/tree/usr/bin/pill-shim" 0; cp "$root/tree/usr/bin/pill-shim" "$root/deb-tree/usr/bin/"
    elf "$root/tree/usr/bin/pill-node" crash; cp "$root/tree/usr/bin/pill-node" "$root/deb-tree/usr/bin/"
    lp_says "linux packages: a static sidecar that dies of a signal fails" ".AppImage's static pill-node --version was killed by signal 11"
    elf "$root/tree/usr/bin/pill-node" 3; cp "$root/tree/usr/bin/pill-node" "$root/deb-tree/usr/bin/"
    lp_says "linux packages: a static sidecar that exits 3 fails" ".AppImage's static pill-node --version exited 3: "
    rm -rf "$root/deb-tree"
    for b in $statics pill-vm-net pill-hub pill-desktop; do printf x >"$root/tree/usr/bin/$b"; done

    # appimage-patchelf.sh, with a patchelf that says how it was called.
    pe="$tmp/patchelf"; mkdir -p "$pe/bin" "$pe/deploy"
    printf '#!/bin/sh\necho "path $*"\n' >"$pe/bin/patchelf"; printf '#!/bin/sh\necho "own $*"\n' >"$pe/deploy/patchelf"
    chmod +x "$pe/bin/patchelf" "$pe/deploy/patchelf"
    elf "$pe/static-pie" 0; elf "$pe/static-exec" 0 exec; elf "$pe/library" 0 needed; elf "$pe/program" 0 interp
    pe_run() { PATH="$pe/bin:$PATH" "$here/appimage-patchelf.sh" "$@" 2>"$pe/err"; }
    # The two static shapes, by readelf: a DYN with a dynamic section, an EXEC with none.
    readelf -hlW "$pe/static-pie" | grep -q 'Type: *DYN' && readelf -lW "$pe/static-pie" | grep -q '^ *DYNAMIC ' && readelf -hW "$pe/static-exec" | grep -q 'Type: *EXEC' && ! readelf -lW "$pe/static-exec" | grep -Eq '^ *(DYNAMIC|INTERP) ' && ok "appimage-patchelf: the static programs tried are a static-pie and an EXEC" || bad "appimage-patchelf: the static programs tried are not a static-pie and an EXEC"
    for f in static-pie static-exec; do
      cp "$pe/$f" "$pe/before"
      got="$(pe_run --set-rpath '$ORIGIN/../lib' "$pe/$f")"; rc=$?
      [ "$rc" = 0 ] && [ -z "$got" ] && cmp -s "$pe/$f" "$pe/before" && ok "appimage-patchelf: no rpath on a $f program" || bad "appimage-patchelf: a $f program: exit $rc: $got $(cat "$pe/err")"
    done
    for f in library program; do
      got="$(pe_run --set-rpath '$ORIGIN/../lib' "$pe/$f")"
      [ "$got" = "path --set-rpath \$ORIGIN/../lib $pe/$f" ] && ok "appimage-patchelf: a $f gets its rpath" || bad "appimage-patchelf: a $f: $got $(cat "$pe/err")"
    done
    got="$(pe_run --print-rpath "$pe/static-pie")"
    [ "$got" = "path --print-rpath $pe/static-pie" ] && ok "appimage-patchelf: all else is patchelf's" || bad "appimage-patchelf: --print-rpath: $got"
    got="$(pe_run --set-rpath x "$pe/none")"; rc=$?
    [ "$rc" = 1 ] && [ -z "$got" ] && ok "appimage-patchelf: a file it cannot read fails" || bad "appimage-patchelf: a file it cannot read: exit $rc: $got"
    # Started by linuxdeploy, whose own patchelf is beside it.
    if cp "$(readlink -f "$bash_bin")" "$pe/deploy/linuxdeploy" 2>/dev/null; then
      got="$(PATH="$pe/bin:$PATH" "$pe/deploy/linuxdeploy" -c '"$1" --set-rpath x "$2"; exit $?' - "$here/appimage-patchelf.sh" "$pe/program" 2>&1)"
      [ "$got" = "own --set-rpath x $pe/program" ] && ok "appimage-patchelf: linuxdeploy's own patchelf comes first" || bad "appimage-patchelf: under linuxdeploy: $got"
    fi
  else
    echo "skip linux packages, static sidecars: Linux on x86_64 or aarch64, readelf and python3"
  fi
  # And the release makes its AppImage with it (linuxdeploy runs $PATCHELF as a program).
  [ -x "$here/appimage-patchelf.sh" ] && grep -qF 'export PATCHELF="$GITHUB_WORKSPACE/pill/scripts/appimage-patchelf.sh"' "$pill/../.github/workflows/release.yml" && ok "release.yml: the AppImage is made with appimage-patchelf.sh" || bad "release.yml: the AppImage is not made with appimage-patchelf.sh"
  # A bundle with no .rpm is refused, not passed.
  rm "$root/repo/bundle/rpm/"*.rpm
  exits "linux packages: a bundle with no .rpm" 1 env PATH="$root/stubs:$PATH" "$bash_bin" -c "cd '$root/repo' && '$bash_bin' '$here/check-linux-packages.sh' bundle"
  exits "linux packages: a bundle that is not a folder" 2 "$bash_bin" "$here/check-linux-packages.sh" "$root/no-such-bundle"
else
  echo "skip linux packages: no cpio"
fi

# ------------------------------- release.yml's read-back of the entitlements
# The lines as GitHub runs them, with a stand-in codesign that prints a plist
# (or fails): Pill.app's four entitlements, each true, and nothing more.
readback="$(awk '/^          entitled="\$\(codesign / { r = 1 } r && /# Signed by the team that notarizes/ { exit } r { sub(/^          /, ""); print }' "$pill/../.github/workflows/release.yml")"
if [ -n "$readback" ] && command -v python3 >/dev/null 2>&1; then
  eb="$tmp/readback"
  mkdir -p "$eb/bin"
  printf '#!/bin/sh\n[ -e "%s/refuses" ] && { echo "Pill.app: code object is not signed at all" >&2; exit 1; }\ncat "%s/signed"\n' "$eb" "$eb" >"$eb/bin/codesign"
  chmod +x "$eb/bin/codesign"
  read_back() { PATH="$eb/bin:$PATH" app=Pill.app "$bash_bin" --noprofile --norc -eo pipefail -c "$readback"; }
  refused() { # <name> <text the error holds>
    exits "release.yml: $1 is refused" 1 read_back
    grep -q '^::error::' "$tmp/out" && grep -qF -- "$2" "$tmp/out" && ok "  ... saying so" || bad "  ... saying so: $(cat "$tmp/out" "$tmp/err")"
  }
  mic=com.apple.security.device.audio-input
  cp "$pill/desktop/Pill.entitlements" "$eb/signed"
  exits "release.yml: Pill.app's own entitlements read back" 0 read_back
  awk -v k="<key>$mic</key>" '{ print } index($0, k) { getline; print "\t<false/>" }' "$pill/desktop/Pill.entitlements" >"$eb/signed"
  refused "an entitlement that is false" "not true: $mic"
  awk -v k="<key>$mic</key>" '{ print } index($0, k) { getline; print "\t<integer>1</integer>" }' "$pill/desktop/Pill.entitlements" >"$eb/signed"
  refused "an entitlement that is 1, not true" "not true: $mic"
  awk -v k="<key>$mic</key>" 'index($0, k) { getline; next } { print }' "$pill/desktop/Pill.entitlements" >"$eb/signed"
  refused "a missing entitlement" "missing: $mic"
  sed 's#^</dict>#<key>com.apple.security.cs.allow-jit</key><true/></dict>#' "$pill/desktop/Pill.entitlements" >"$eb/signed"
  refused "an entitlement more" "unexpected: com.apple.security.cs.allow-jit"
  : >"$eb/signed"
  refused "an app signed with none" "no plist of keys"
  head -n 6 "$pill/desktop/Pill.entitlements" >"$eb/signed"
  refused "a plist cut short" "no plist of keys"
  printf '<plist version="1.0"><array/></plist>' >"$eb/signed"
  refused "a plist that is no dictionary" "no plist of keys"
  cp "$pill/desktop/Pill.entitlements" "$eb/signed"; touch "$eb/refuses"
  refused "an app codesign cannot read" "codesign could not read"
else
  bad "release.yml: no read-back of Pill.app's entitlements (or no python3 to run it)"
fi

# ---------------------------------------- release.yml's advisory Cua check
# The step as GitHub runs it (bash --noprofile --norc -eo pipefail), with a
# stand-in check exiting 0, 1 and 2: it warns on 1 and 2, and never fails.
step="$(awk '/- name: Is the bundled Cua Driver current/ { f = 1 } f && /run: \|/ { r = 1; next } r && /^          / { sub(/^          /, ""); print; next } r { exit }' "$pill/../.github/workflows/release.yml")"
if [ -n "$step" ]; then
  ok "release.yml: the advisory Cua check step is found"
  for rc in 0 1 2; do
    sb="$tmp/cuastep-$rc"
    mkdir -p "$sb/pill/scripts"
    printf '#!/usr/bin/env bash\necho "stand-in --check"\nexit %s\n' "$rc" >"$sb/pill/scripts/sync-cua-driver.sh"
    (cd "$sb" && RUNNER_TEMP="$sb" GITHUB_STEP_SUMMARY="$sb/summary" "$bash_bin" --noprofile --norc -eo pipefail -c "$step") >"$sb/out" 2>&1
    got=$?
    if [ "$got" = 0 ]; then ok "release.yml: the Cua check step passes when --check exits $rc"; else bad "release.yml: the Cua check step fails ($got) when --check exits $rc: $(tail -3 "$sb/out")"; fi
    case "$rc" in
      0) grep -q '::warning::' "$sb/out" && bad "  ... and warns when current" || ok "  ... without a warning" ;;
      *) grep -q '::warning::' "$sb/out" && ok "  ... with a warning" || bad "  ... without the warning" ;;
    esac
  done
else
  bad "release.yml: no 'Is the bundled Cua Driver current' run block"
fi

# ------------------------------------------------------- check-macos-app.sh
# Pill.app's Cua Driver layout, on stand-in apps (pure file checks).
mapp="$tmp/mac/Pill.app"
mkdir -p "$mapp/Contents/MacOS" "$mapp/Contents/Helpers" "$mapp/Contents/Resources"
printf 'x' >"$mapp/Contents/Helpers/cua-driver"; chmod +x "$mapp/Contents/Helpers/cua-driver"
printf '\317\372\355\376stand-in' >"$mapp/Contents/MacOS/Pill"; chmod +x "$mapp/Contents/MacOS/Pill"
cp "$pill/packaging/cua-driver.LICENSE" "$mapp/Contents/Resources/LICENSE-cua-driver"
cp "$pill/packaging/cua-driver.THIRD_PARTY_NOTICES.md" "$mapp/Contents/Resources/THIRD_PARTY_NOTICES-cua-driver.md"
# Tauri merges pill/desktop/Info.plist into the app's own: the stand-in's is
# that file, so its purposes are checked where they are written.
cp "$pill/desktop/Info.plist" "$mapp/Contents/Info.plist"
unset PILL_I18N_CHINESE # the release's own, which says what its app has
check "macos app: Helpers, Resources, nothing in MacOS" "$bash_bin" "$here/check-macos-app.sh" "$mapp"
for key in NSAppleEventsUsageDescription NSMicrophoneUsageDescription NSCalendarsUsageDescription NSCalendarsFullAccessUsageDescription NSRemindersUsageDescription NSRemindersFullAccessUsageDescription NSContactsUsageDescription NSDesktopFolderUsageDescription NSDocumentsFolderUsageDescription NSDownloadsFolderUsageDescription NSRemovableVolumesUsageDescription NSNetworkVolumesUsageDescription; do
  sed "s#<key>$key</key>#<key>Nothing</key>#" "$pill/desktop/Info.plist" >"$mapp/Contents/Info.plist"
  exits "macos app: no $key fails" 1 "$bash_bin" "$here/check-macos-app.sh" "$mapp"
  [ "$(grep -c '^FAIL ' "$tmp/err")" = 1 ] && grep -q "^FAIL Info.plist has no $key" "$tmp/err" && ok "  ... for that alone" || bad "  ... for that alone: $(cat "$tmp/err")"
done
sed '/<key>NSMicrophoneUsageDescription</{n;s#<string>.*</string>#<string></string>#;}' "$pill/desktop/Info.plist" >"$mapp/Contents/Info.plist"
exits "macos app: an empty NSMicrophoneUsageDescription fails" 1 "$bash_bin" "$here/check-macos-app.sh" "$mapp"
sed "s#<string>Pill's agents look up#<string>pill.dev's agents look up#" "$pill/desktop/Info.plist" >"$mapp/Contents/Info.plist"
exits "macos app: a reason naming pill.dev fails" 1 "$bash_bin" "$here/check-macos-app.sh" "$mapp"
[ "$(grep -c '^FAIL ' "$tmp/err")" = 1 ] && grep -q "^FAIL Info.plist's reasons name pill.dev, not Pill: NSContactsUsageDescription" "$tmp/err" && ok "  ... for that alone" || bad "  ... for that alone: $(cat "$tmp/err")"
cp "$pill/desktop/Info.plist" "$mapp/Contents/Info.plist"
printf 'text' >"$mapp/Contents/MacOS/README.txt"
exits "macos app: a file in Contents/MacOS that is not code fails" 1 "$bash_bin" "$here/check-macos-app.sh" "$mapp"
rm "$mapp/Contents/MacOS/README.txt"
cp "$mapp/Contents/Helpers/cua-driver" "$mapp/Contents/MacOS/cua-driver"
exits "macos app: cua-driver in Contents/MacOS fails" 1 "$bash_bin" "$here/check-macos-app.sh" "$mapp"
rm "$mapp/Contents/MacOS/cua-driver"
chmod -x "$mapp/Contents/Helpers/cua-driver"
exits "macos app: a cua-driver that is not executable fails" 1 "$bash_bin" "$here/check-macos-app.sh" "$mapp"
chmod +x "$mapp/Contents/Helpers/cua-driver"
rm "$mapp/Contents/Resources/THIRD_PARTY_NOTICES-cua-driver.md"
exits "macos app: no THIRD_PARTY_NOTICES-cua-driver.md fails" 1 "$bash_bin" "$here/check-macos-app.sh" "$mapp"
cp "$pill/packaging/cua-driver.THIRD_PARTY_NOTICES.md" "$mapp/Contents/Resources/THIRD_PARTY_NOTICES-cua-driver.md"
# Its reasons in Chinese: there when the build says so, and only then.
in_chinese() { env PILL_I18N_CHINESE="$1" "$bash_bin" "$here/check-macos-app.sh" "$mapp"; }
exits "macos app: PILL_I18N_CHINESE=1 with no Chinese in it fails" 1 in_chinese 1
[ "$(grep -c '^FAIL Contents/Resources/.*\.lproj/InfoPlist.strings is missing' "$tmp/err")" = 3 ] && ok "  ... for each of the three" || bad "  ... for each of the three: $(cat "$tmp/err")"
cp -R "$pill/desktop/macos/"*.lproj "$mapp/Contents/Resources/"
check "macos app: PILL_I18N_CHINESE=1 with all three languages" in_chinese 1
for off in "" 0 true; do
  exits "macos app: Chinese in it with PILL_I18N_CHINESE='$off' fails" 1 in_chinese "$off"
  [ "$(grep -c '^FAIL Contents/Resources/.*\.lproj is there' "$tmp/err")" = 3 ] && ok "  ... for each of the three" || bad "  ... for each of the three: $(cat "$tmp/err")"
done
rm -r "$mapp/Contents/Resources/en.lproj"
exits "macos app: PILL_I18N_CHINESE=1 with no English fails" 1 in_chinese 1
cp -R "$pill/desktop/macos/en.lproj" "$mapp/Contents/Resources/"
sed '/^NSContactsUsageDescription/d' "$pill/desktop/macos/zh-Hant.lproj/InfoPlist.strings" >"$mapp/Contents/Resources/zh-Hant.lproj/InfoPlist.strings"
exits "macos app: PILL_I18N_CHINESE=1 with a reason left out fails" 1 in_chinese 1
grep -qF 'FAIL Contents/Resources/zh-Hant.lproj/InfoPlist.strings is missing, or does not say: NSContactsUsageDescription' "$tmp/err" && ok "  ... named" || bad "  ... named: $(cat "$tmp/err")"
rm -r "$mapp/Contents/Resources/"*.lproj
exits "macos app: not an app" 2 "$bash_bin" "$here/check-macos-app.sh" "$tmp/mac/none.app"

# -------------------------------------------- install.sh: safe_tarball
# install.sh's safe_tarball, run alone: a release's own files, folders and
# links pass; a link out of its folder, by either kind, and anything else is
# refused before a byte is unpacked.
sed -n '/^safe_tarball() {/,/^}/p' "$here/install.sh" >"$tmp/safe_tarball.sh"
grep -q '^safe_tarball "$tmp/$name" "$top" || exit 1$' "$here/install.sh" && ok "install.sh: checks the tarball before it unpacks it" || bad "install.sh: safe_tarball is not called"
[ "$(grep -n '^safe_tarball "' "$here/install.sh" | cut -d: -f1)" -lt "$(grep -n '^tar -xzf ' "$here/install.sh" | cut -d: -f1)" ] && ok "install.sh: ... and only then unpacks" || bad "install.sh: unpacks before it checks"
cat >"$tmp/safe.sh" <<'SAFE'
set -euo pipefail
die() { echo "pill install: $*" >&2; exit 1; }
# shellcheck disable=SC1090
. "$1"
safe_tarball "$2" "$3" || exit 1
echo safe
SAFE
safe() { "$bash_bin" "$tmp/safe.sh" "$tmp/safe_tarball.sh" "$tmp/safe/$1.tar.gz" top; }
safe_case() { # <name> <0 or 1> <commands, run in the release's folder>
  rm -rf "$tmp/safe/in"; mkdir -p "$tmp/safe/in/top/lib"
  echo x >"$tmp/safe/in/top/pill"; echo y >"$tmp/safe/in/top/lib/a"
  (cd "$tmp/safe/in/top" && eval "$3")
  (cd "$tmp/safe/in" && tar -czf "$tmp/safe/case.tar.gz" top) 2>/dev/null
  exits "install.sh: a tarball with $1" "$2" safe case
}
mkdir -p "$tmp/safe"
safe_case "files, folders and links within it" 0 'ln -s a lib/b; ln -s lib/a c; ln pill hard; ln -s lib Current'
safe_case "a link to a whole path" 1 'ln -s /etc/passwd lib/b'
safe_case "a link up and out" 1 'ln -s ../../../etc lib/b'
safe_case "a link up" 1 'ln -s ../pill lib/b'
safe_case "a link whose name holds an arrow" 1 'ln -s /etc "x -> y"'
safe_case "a pipe" 1 'mkfifo p'
# Entries no tar here would write, as tar says them.
mkdir -p "$tmp/safe/bin"
printf '#!/bin/sh\ncase "$1" in -tzf) echo top/pill ;; *) printf "%%s\\n" "$SAFE_LISTED" ;; esac\n' >"$tmp/safe/bin/tar"
chmod +x "$tmp/safe/bin/tar"
listed() { # <name> <0 or 1> <what tar -tv says>
  SAFE_LISTED="$3" PATH="$tmp/safe/bin:$PATH" exits "install.sh: $1" "$2" safe case
}
listed "a hard link within it" 0 'hrw-r--r-- a/b 0 2026-01-01 00:00 top/x link to top/pill'
listed "a hard link to a whole path" 1 'hrw-r--r-- a/b 0 2026-01-01 00:00 top/x link to /etc/passwd'
listed "a hard link up" 1 'hrw-r--r-- a/b 0 2026-01-01 00:00 top/x link to top/../../etc/passwd'
listed "a hard link to a path beside its folder" 1 'hrw-r--r-- a/b 0 2026-01-01 00:00 top/x link to other/x'
listed "a hard link that names two" 1 'hrw-r--r-- a/b 0 2026-01-01 00:00 top/x link to top/y link to /etc/passwd'
listed "a link that says no target" 1 'lrwxrwxrwx a/b 0 2026-01-01 00:00 top/x'
listed "a device" 1 'crw-r--r-- a/b 1,3 2026-01-01 00:00 top/null'
listed "a kind of its own" 1 'Vrw-r--r-- a/b 0 2026-01-01 00:00 top/x'

# ---------------------------------------------- install.sh: PillNode.app
# install.sh's place_app, run alone (the whole script needs a release signed
# by the release keys): a macOS tarball's PillNode.app goes whole into
# share/pill/PillNode.app, links, modes and times kept, the old one swapped
# out by rename with nothing left behind.
inst="$here/install.sh"
check "bash -n install.sh" "$bash_bin" -n "$inst"
sed -n '/^place_app() {/,/^}/p' "$inst" >"$tmp/place_app.sh"
grep -q '^place_app() {' "$tmp/place_app.sh" && ok "install.sh: place_app is there" || bad "install.sh: no place_app"
grep -q 'if \[ "$os" = macos \] && \[ -d "$src/PillNode.app" \]; then' "$inst" && ok "install.sh: places PillNode.app on macOS alone, when the tarball has one" || bad "install.sh: PillNode.app is not placed on macOS"
grep -q '^  place_app "$src/PillNode.app" "$share"$' "$inst" && ok "install.sh: into share/pill" || bad "install.sh: not into \$share"
cat >"$tmp/place.sh" <<'PLACE'
set -euo pipefail
die() { echo "pill install: $*" >&2; exit 1; }
# shellcheck disable=SC1090
. "$1"
place_app "$2" "$3"
PLACE
node_app() { # <dir> <version>: a stand-in PillNode.app made there
  local a="$1/PillNode.app" p
  rm -rf "$1"; mkdir -p "$a/Contents/MacOS" "$a/Contents/Helpers" "$a/Contents/Resources"
  for p in MacOS/pill-node Helpers/cua-driver; do
    if [ "$(uname -s)" = Darwin ]; then cp /usr/bin/true "$a/Contents/$p"; else printf '#!/bin/sh\necho %s\n' "$2" >"$a/Contents/$p"; fi
    chmod 755 "$a/Contents/$p"
  done
  printf '<?xml version="1.0" encoding="UTF-8"?>\n<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">\n<plist version="1.0"><dict><key>CFBundleExecutable</key><string>pill-node</string><key>CFBundleIdentifier</key><string>dev.pill.node</string><key>CFBundleShortVersionString</key><string>%s</string></dict></plist>\n' "$2" >"$a/Contents/Info.plist"
  printf 'notes %s' "$2" >"$a/Contents/Resources/version-$2.txt"
  touch -t 200001020304 "$a/Contents/Resources/version-$2.txt"
  ln -s "version-$2.txt" "$a/Contents/Resources/notes.txt"
}
same_tree() { # <a> <b>: the same names, links and bytes
  [ "$(tree_of "$1")" = "$(tree_of "$2")" ] || return 1
  local f
  while IFS= read -r f; do
    if [ -L "$1/$f" ]; then [ -L "$2/$f" ] && [ "$(readlink "$1/$f")" = "$(readlink "$2/$f")" ] || return 1
    elif [ -f "$1/$f" ]; then [ -f "$2/$f" ] && [ ! -L "$2/$f" ] && cmp -s "$1/$f" "$2/$f" || return 1
    fi
  done <<EOF_TREE
$(tree_of "$1")
EOF_TREE
}
tree_of() { (cd "$1" && find . | LC_ALL=C sort); }
share="$tmp/inst/share/pill"
mkdir -p "$share/cua" && printf 'kept' >"$share/cua/marker"
node_app "$tmp/rel1" 1.0.0
signed=0
if [ "$(uname -s)" = Darwin ] && command -v codesign >/dev/null 2>&1 && codesign --force --sign - "$tmp/rel1/PillNode.app" >/dev/null 2>&1; then signed=1; fi
check "install.sh: a fresh install places PillNode.app" "$bash_bin" "$tmp/place.sh" "$tmp/place_app.sh" "$tmp/rel1/PillNode.app" "$share"
pa="$share/PillNode.app"
[ -x "$pa/Contents/MacOS/pill-node" ] && ok "  ... Contents/MacOS/pill-node, executable" || bad "  ... no executable pill-node"
[ -x "$pa/Contents/Helpers/cua-driver" ] && ok "  ... its helpers keep their executable bit" || bad "  ... a helper lost its executable bit"
[ -L "$pa/Contents/Resources/notes.txt" ] && [ "$(readlink "$pa/Contents/Resources/notes.txt")" = version-1.0.0.txt ] && ok "  ... a link inside it stays the same link" || bad "  ... a link inside it was followed or changed"
same_tree "$tmp/rel1/PillNode.app" "$pa" && ok "  ... every file and link, byte for byte" || bad "  ... it differs from the tarball's"
touch -t 200101010000 "$tmp/stamp"
[ "$pa/Contents/Resources/version-1.0.0.txt" -ot "$tmp/stamp" ] && ok "  ... times kept (cp -p)" || bad "  ... times not kept"
if [ "$signed" = 1 ]; then
  exits "  ... its signature still verifies, deep and strict" 0 codesign --verify --strict --deep "$pa"
else
  [ "$(uname -s)" = Darwin ] && bad "  ... the stand-in app could not be signed ad hoc" || ok "  ... signature: skipped off macOS"
fi
[ "$(cat "$share/cua/marker")" = kept ] && ok "  ... share/pill's other folders untouched" || bad "  ... share/pill/cua was touched"
debris() { # how many .PillNode* work folders are beside the app
  local n=0 f
  for f in "$share"/.PillNode*; do [ -e "$f" ] && n=$((n + 1)); done
  echo "$n"
}
[ "$(debris)" = 0 ] && ok "  ... nothing left beside it" || bad "  ... left behind: $(ls -A "$share")"

node_app "$tmp/rel2" 2.0.0
check "install.sh: an upgrade replaces PillNode.app" "$bash_bin" "$tmp/place.sh" "$tmp/place_app.sh" "$tmp/rel2/PillNode.app" "$share"
grep -q '<string>2.0.0</string>' "$pa/Contents/Info.plist" && ok "  ... the new version" || bad "  ... still the old Info.plist"
[ -f "$pa/Contents/Resources/version-2.0.0.txt" ] && [ ! -e "$pa/Contents/Resources/version-1.0.0.txt" ] && ok "  ... replaced whole: nothing of the old one inside" || bad "  ... the old app's files stayed"
same_tree "$tmp/rel2/PillNode.app" "$pa" && ok "  ... exactly the new tree" || bad "  ... not the new tree"
[ "$(debris)" = 0 ] && ok "  ... no .old or .new left behind" || bad "  ... left behind: $(ls -A "$share")"

# A copy that cannot be made: the installed app is left as it was.
exits "install.sh: a missing PillNode.app is refused" 1 "$bash_bin" "$tmp/place.sh" "$tmp/place_app.sh" "$tmp/none/PillNode.app" "$share"
grep -q '<string>2.0.0</string>' "$pa/Contents/Info.plist" && ok "  ... the installed one untouched" || bad "  ... the installed one changed"
[ "$(debris)" = 0 ] && ok "  ... and nothing left behind" || bad "  ... left behind: $(ls -A "$share")"
if [ "$(id -u)" != 0 ]; then
  # A share folder it cannot write to: the copy is refused, the installed
  # app stays as it was.
  ro="$tmp/ro/share"; mkdir -p "$ro"; cp -Rp "$tmp/rel1/PillNode.app" "$ro/PillNode.app"; chmod 555 "$ro"
  exits "install.sh: a share folder it cannot write is refused" 1 "$bash_bin" "$tmp/place.sh" "$tmp/place_app.sh" "$tmp/rel2/PillNode.app" "$ro"
  grep -q '<string>1.0.0</string>' "$ro/PillNode.app/Contents/Info.plist" && ok "  ... the installed one untouched" || bad "  ... the installed one changed"
  chmod 755 "$ro"
fi

# ------------------------------- install.sh: the programs and the VM runtime
# install.sh's place_bins, run alone: every program the tarball has goes into
# the install folder, the Isolated VM's helpers (pill-vm-krun, pill-vm-darwin,
# pill-vm-net) and notices beside pill-node, libkrun in lib/ beside
# pill-vm-krun (its rpath), each renamed into place with its mode, nothing
# else in the folder touched, nothing left behind.
sed -n '/^place_bins() {/,/^}/p' "$inst" >"$tmp/place_bins.sh"
grep -q '^place_bins() {' "$tmp/place_bins.sh" && ok "install.sh: place_bins is there" || bad "install.sh: no place_bins"
grep -q '^place_bins "$src" "$install_dir"$' "$inst" && ok "install.sh: places the programs into the install folder" || bad "install.sh: place_bins is not run on \$install_dir"
cat >"$tmp/bins.sh" <<'BINS'
set -euo pipefail
die() { echo "pill install: $*" >&2; exit 1; }
# shellcheck disable=SC1090
. "$1"
place_bins "$2" "$3"
BINS
release_bins() { # <dir> <version>: a stand-in unpacked release, every file 0644
  local f
  rm -rf "$1"; mkdir -p "$1/lib" "$1/cua" "$1/app"
  for f in pill pill-hub pill-node pill-gateway pill-watchdog pill-dictation-worker pill-shim pill-printenv pill-telegram pill-sandbox-boat pill-sandbox-instabox pill-sandbox-daytona pill-sandbox-e2b pill-sandbox-boxd pill-sandbox-sprites pill-sandbox-modal pill-sandbox-blaxel pill-sandbox-morph pill-vm-krun pill-vm-darwin pill-vm-net \
    LICENSES-pill-vm-net.txt lib/libkrun.so.1 lib/libkrun.1.dylib lib/LICENSE-libkrun lib/NOTICE-libkrun cua/cua-driver app/index.html README.md; do
    printf '%s %s\n' "$f" "$2" >"$1/$f"
    chmod 644 "$1/$f"
  done
}
bins="$tmp/bins/bin"
mkdir -p "$bins/lib"
printf 'mine' >"$bins/lib/other.so"
printf 'mine' >"$bins/my-tool"
release_bins "$tmp/brel1" 1.0.0
check "install.sh: a fresh install places the programs" "$bash_bin" "$tmp/bins.sh" "$tmp/place_bins.sh" "$tmp/brel1" "$bins"
for f in pill pill-node pill-hub pill-dictation-worker pill-shim pill-printenv pill-sandbox-boat pill-sandbox-instabox pill-sandbox-daytona pill-sandbox-e2b pill-sandbox-boxd pill-sandbox-sprites pill-sandbox-modal pill-sandbox-blaxel pill-sandbox-morph pill-vm-krun pill-vm-darwin pill-vm-net lib/libkrun.so.1 lib/libkrun.1.dylib; do
  [ -f "$bins/$f" ] && [ -x "$bins/$f" ] && [ "$(cat "$bins/$f")" = "$f 1.0.0" ] && ok "  ... $f, executable" || bad "  ... $f missing, not executable or not the release's"
done
for f in LICENSES-pill-vm-net.txt lib/LICENSE-libkrun lib/NOTICE-libkrun; do
  [ -f "$bins/$f" ] && [ ! -x "$bins/$f" ] && [ "$(cat "$bins/$f")" = "$f 1.0.0" ] && ok "  ... $f, not executable" || bad "  ... $f missing or executable"
done
[ ! -e "$bins/cua" ] && [ ! -e "$bins/cua-driver" ] && [ ! -e "$bins/app" ] && [ ! -e "$bins/README.md" ] && ok "  ... nothing but the programs (cua/ goes to share/pill)" || bad "  ... more than the programs: $(ls -A "$bins")"
[ "$(cat "$bins/lib/other.so")" = mine ] && [ "$(cat "$bins/my-tool")" = mine ] && ok "  ... what else is in the folder and lib/ untouched" || bad "  ... another file was touched"
bins_debris() { # how many .<file>.new.<pid> are left in the folder or lib/
  local n=0 f
  for f in "$bins"/.*.new.* "$bins"/lib/.*.new.*; do [ -e "$f" ] && n=$((n + 1)); done
  echo "$n"
}
[ "$(bins_debris)" = 0 ] && ok "  ... nothing left behind" || bad "  ... left behind: $(ls -A "$bins" "$bins/lib")"
release_bins "$tmp/brel2" 2.0.0
rm "$tmp/brel2/pill-vm-darwin"
check "install.sh: an upgrade replaces the programs" "$bash_bin" "$tmp/bins.sh" "$tmp/place_bins.sh" "$tmp/brel2" "$bins"
for f in pill-node pill-vm-krun pill-vm-net LICENSES-pill-vm-net.txt lib/libkrun.so.1 lib/NOTICE-libkrun; do
  [ "$(cat "$bins/$f")" = "$f 2.0.0" ] && ok "  ... $f, the new one" || bad "  ... $f is not the new one"
done
[ "$(cat "$bins/pill-vm-darwin")" = "pill-vm-darwin 1.0.0" ] && ok "  ... one the tarball has not is left as it was" || bad "  ... pill-vm-darwin changed"
[ "$(bins_debris)" = 0 ] && ok "  ... nothing left behind" || bad "  ... left behind: $(ls -A "$bins" "$bins/lib")"
if [ "$(id -u)" != 0 ]; then
  ro="$tmp/robins"; mkdir -p "$ro/lib"; printf 'old' >"$ro/lib/libkrun.so.1"; chmod 555 "$ro/lib"
  exits "install.sh: a lib/ it cannot write is refused" 1 "$bash_bin" "$tmp/bins.sh" "$tmp/place_bins.sh" "$tmp/brel2" "$ro"
  [ "$(cat "$ro/lib/libkrun.so.1")" = old ] && ok "  ... the installed libkrun untouched" || bad "  ... the installed libkrun changed"
  chmod 755 "$ro/lib"
fi

# ----------------------------------------------- install.sh: --hub options
# Refused before anything is downloaded or written: the options alone, each
# for its own reason (never a download that failed after it slipped by).
hub_opts() { # <args...>: the real install.sh, against no mirror at all
  env -u PILL_HUB_ONLY -u PILL_NODE_DATA -u PILL_NONINTERACTIVE -u PILL_INSTALL_HUB -u PILL_HUB_DATA -u PILL_HUB_CLIENTS -u PILL_HUB_USER -u PILL_WORKSPACE -u PILL_OWNER -u XDG_CONFIG_HOME -u XDG_DATA_HOME \
    HOME="$tmp/opts-home" PILL_BASE_URL=file:///nonexistent "$bash_bin" "$inst" "$@"
}
refused() { # <name> <what stderr says> <args...>
  local name="$1" says="$2"
  shift 2
  exits "install.sh: $name" 1 hub_opts "$@"
  if grep -qF -- "$says" "$tmp/err" && ! grep -q 'could not download' "$tmp/err"; then ok "  ... refused for it: $says"; else bad "  ... refused for another reason (want: $says): $(cat "$tmp/err")"; fi
}
refused "an unknown option" "unknown option --hubb" --hubb
refused "--hub with --uninstall-hub" "--hub and --uninstall-hub do not go together" --hub --uninstall-hub
refused "--workspace with no value" "--workspace needs a value" --hub --workspace
refused "--data followed by another option" "--data needs a value" --hub --data --clients 127.0.0.1:1
refused "--owner= with nothing" "--owner needs a value" --hub --owner=
refused "--workspace without --hub" "--workspace goes with --hub" --workspace x
refused "--clients with --uninstall-hub" "--clients goes with --hub" --uninstall-hub --clients 127.0.0.1:1
refused "a newline in --workspace" "--workspace holds a newline or carriage return" --hub --workspace "$(printf 'a\nb')"
refused "a carriage return in --owner" "--owner holds a newline or carriage return" --hub "--owner=$(printf 'a\rb')"
refused "a newline in --data" "the hub's data folder holds a newline or carriage return" --hub --data "$(printf '/tmp/a\nb')"
refused "a relative --data" "must be an absolute path, not rel/hub" --hub --data rel/hub
refused "a --data with .." "must not hold . or .." --hub --data /var/lib/../tmp/hub
for c in 1.2.3.4 "[::1]" "::1:80" "host:0" "host:65536" "host:12x" "http://h:1" "h st:1" ":7420" "-h:1" \
  "999.999.999.999:1" "256.1.1.1:1" "1.2.3:1" "[:]:7420" "[...]:7420" "[:::]:7420" "[1::2::3]:1" "[1:2:3:4:5:6:7:8:9]:1" "[:1]:1" "[g::1]:1"; do
  refused "--clients=$c" "--clients must be <host>:<port>" --hub "--clients=$c"
done
refused "--service-user with a shell character" "--service-user a;b is not a user name" --hub --service-user 'a;b'
if [ "$(id -u)" != 0 ]; then
  refused "--service-user when not root" "--service-user needs root" --hub --service-user nobody
fi
exits "install.sh: a PILL_HUB_HEALTH_TIMEOUT that is no number" 1 env PILL_HUB_HEALTH_TIMEOUT=soon HOME="$tmp/opts-home" PILL_BASE_URL=file:///nonexistent "$bash_bin" "$inst" --hub
grep -qF 'PILL_HUB_HEALTH_TIMEOUT must be a number of seconds' "$tmp/err" && ! grep -q 'could not download' "$tmp/err" && ok "  ... refused for it" || bad "  ... $(cat "$tmp/err")"
for c in "[::1]:7420" "[fe80::1]:7420" "[::ffff:127.0.0.1]:1" "[1:2:3:4:5:6:7:8]:1" "my-hub.example:443" "255.255.255.255:65535"; do
  exits "install.sh: --clients=$c passes the checks (then the download fails)" 1 hub_opts --hub "--clients=$c"
  grep -q 'could not download' "$tmp/err" && ok "  ... taken" || bad "  ... $(cat "$tmp/err")"
done
exits "install.sh: a loopback [::1] --clients" 1 hub_opts --hub --clients "[::1]:7420"
! grep -q 'reached from other machines' "$tmp/err" && ok "  ... gives no warning" || bad "  ... $(cat "$tmp/err")"
exits "install.sh: --clients 0.0.0.0:7420 warns" 1 hub_opts --hub --clients 0.0.0.0:7420
grep -q 'reached from other machines' "$tmp/err" && ok "  ... that it can be reached from other machines" || bad "  ... no warning: $(cat "$tmp/err")"
[ ! -e "$tmp/opts-home/.config" ] && [ ! -e "$tmp/opts-home/.local" ] && [ ! -e "$tmp/opts-home/Library" ] && ok "install.sh: refused options wrote nothing" || bad "install.sh: refused options wrote: $(cd "$tmp/opts-home" && find . | head)"
check "install.sh: --help" hub_opts --help
grep -q -- '--uninstall-hub' "$tmp/out" && grep -q -- '--service-user' "$tmp/out" && ok "  ... lists the hub's options" || bad "  ... $(cat "$tmp/out")"
exits "install.sh: --help read from a pipe (curl | bash -s -- --help)" 0 "$bash_bin" -s -- --help <"$inst"
grep -q -- '--hub' "$tmp/out" && ok "  ... prints it all the same" || bad "  ... printed: $(cat "$tmp/out")"

# What a drop-in refusal adds when something in them is not plain (rc 2).
may_said="(or may: an EnvironmentFile=, an UnsetEnvironment=, a clearing Environment= or a line not plain)"
# A cat that cannot read a drop-in (*.conf): an unreadable one, as root too.
fc="$tmp/failcat"
mkdir -p "$fc"
printf '#!/bin/sh\ncase "$1" in *.conf) echo "cat: $1: Permission denied" >&2; exit 1 ;; esac\nexec %s "$@"\n' "$(command -v cat)" >"$fc/cat"
chmod 755 "$fc/cat"

# --------------------------------- install.sh: --hub, end to end, stand-ins
# The whole script, run on a release signed by a key made here (a copy of
# install.sh with that key baked in its place) from a file:// mirror, with
# stand-ins for systemctl, launchctl, loginctl, uname, id, curl's /healthz
# and the release's own programs: every step from the signature check to the
# pairing link, on Linux and (uname saying Darwin) macOS alike.
hs="$tmp/hub"
mkdir -p "$hs/stubs" "$hs/st" "$hs/rel/channels" "$hs/rel/v9.9.9"
hlog="$hs/log"
: >"$hlog"
# A stand-in plutil: plutil -convert xml1 -o - <file> prints <file>.xml, the
# XML plutil would write out for a binary or one-line plist; with no .xml
# beside it, the plist is taken for a corrupt one.
ps="$tmp/plutil-stub"
mkdir -p "$ps"
cat >"$ps/plutil" <<'STUB'
#!/bin/sh
[ "$1 $2 $3 $4" = "-convert xml1 -o -" ] || exit 64
[ -f "$5.xml" ] || { echo "$5: Property List error: Unexpected character" >&2; exit 1; }
cat "$5.xml"
STUB
chmod 755 "$ps/plutil"
e2e=1
if ! command -v ssh-keygen >/dev/null 2>&1 || ! ssh-keygen -q -t ed25519 -N '' -C hub-test -f "$hs/key" >/dev/null 2>&1; then
  e2e=0
  echo "skip install.sh --hub end to end: no ssh-keygen to sign a stand-in release"
fi
hub_sha() { if command -v sha256sum >/dev/null 2>&1; then sha256sum "$1" | cut -d' ' -f1; else shasum -a 256 "$1" | cut -d' ' -f1; fi; }
if [ "$e2e" = 1 ]; then
  awk -v key="pill-release namespaces=\"pill-release\" $(cut -d' ' -f1,2 "$hs/key.pub")" '
    /^# BEGIN PILL RELEASE KEYS/ { print; print key; skip = 1; next }
    /^# END PILL RELEASE KEYS/ { skip = 0 }
    !skip { print }' "$inst" >"$hs/install.sh"
  # The release: a tarball for each system, its programs stand-ins that say
  # what they were asked in the log.
  arts=""
  for sys in linux-x86_64 linux-aarch64 macos-universal; do
    top="pill-v9.9.9-$sys"
    d="$hs/build/$top"
    mkdir -p "$d/harnesses" "$d/app"
    # st/pill_pair: a release with pill's own screens.
    printf '#!/bin/sh\ncase "$1" in --version) echo "pill 9.9.9" ;; pair) [ -e "%s/st/pill_pair" ] ;; *) exit 1 ;; esac\n' "$hs" >"$d/pill"
    cat >"$d/pill-hub" <<HUB
#!/bin/sh
echo "pill-hub \$* PILL_HUB_DATA=\$PILL_HUB_DATA" >>"$hlog"
case "\$1" in
  init) [ ! -e "\$PILL_HUB_DATA/record.db" ] || exit 2; : >"\$PILL_HUB_DATA/record.db"; echo '{"ok":true,"owner":"mem_test"}' ;;
  get)
    if [ -e "$hs/st/devices" ]; then cat "$hs/st/devices"
    elif [ -e "$hs/st/paired" ]; then echo '{"ok":true,"result":[{"row":{"id":"dev_1","name":"phone","revoked":false}}],"has_more":false}'
    else echo '{"ok":true,"result":[],"has_more":false}'; fi ;;
  cmd) [ ! -e "$hs/st/paired" ] || { echo '{"ok":false,"error":"a device is already paired with this hub"}'; exit 1; }
    echo '{"ok":true,"output":{"kind":"enrollment","url":"https://hub.test/pair#one-time"}}' ;;
esac
HUB
    for b in pill-watchdog pill-node pill-gateway; do printf '#!/bin/sh\nexit 0\n' >"$d/$b"; done
    : >"$d/app/index.html"
    if [ "$sys" = macos-universal ]; then
      mkdir -p "$d/PillNode.app/Contents/MacOS"
      printf '#!/bin/sh\nexit 0\n' >"$d/PillNode.app/Contents/MacOS/pill-node"
      chmod 755 "$d/PillNode.app/Contents/MacOS/pill-node"
    fi
    chmod 755 "$d/pill" "$d/pill-hub" "$d/pill-watchdog" "$d/pill-node" "$d/pill-gateway"
    (cd "$hs/build" && tar -czf "$hs/rel/v9.9.9/$top.tar.gz" "$top")
    f="$hs/rel/v9.9.9/$top.tar.gz"
    os="${sys%%-*}" arch="${sys#*-}"
    arts="$arts    {\"os\":\"$os\",\"arch\":\"$arch\",\"kind\":\"cli\",\"name\":\"$top.tar.gz\",\"sha256\":\"$(hub_sha "$f")\",\"size\":$(wc -c <"$f" | tr -d ' ')},
"
  done
  printf '{\n  "channel": "stable",\n  "version": "9.9.9",\n  "manifest_seq": 7,\n  "expires_at": 4102444800,\n  "artifacts": [\n%s    {}\n  ],\n  "end": 0\n}\n' "$arts" >"$hs/rel/channels/stable.json"
  ssh-keygen -q -Y sign -f "$hs/key" -n pill-release "$hs/rel/channels/stable.json" >/dev/null 2>&1 || { e2e=0; echo "skip install.sh --hub end to end: this ssh-keygen cannot sign (-Y sign)"; }
fi
if [ "$e2e" = 1 ]; then
  realcurl="$(command -v curl)" realuname="$(command -v uname)" realid="$(command -v id)"
  cat >"$hs/stubs/systemctl" <<STUB
#!/bin/sh
echo "systemctl \$*" >>"$hlog"
[ "\$1" = --user ] && shift
case "\$1" in
  show-environment) [ ! -e "$hs/st/sd_down" ] ;;
  is-active | cat) [ -e "$hs/st/active" ] ;;
  enable | restart | reload | start) : >"$hs/st/active" ;;
  disable | stop) rm -f "$hs/st/active" ;;
esac
STUB
  cat >"$hs/stubs/launchctl" <<STUB
#!/bin/sh
echo "launchctl \$*" >>"$hlog"
case "\$1" in
  print | kill) [ -e "$hs/st/loaded" ] ;;
  bootstrap) : >"$hs/st/loaded" ;;
  bootout) rm -f "$hs/st/loaded" ;;
esac
STUB
  cat >"$hs/stubs/curl" <<STUB
#!/bin/sh
case "\$*" in
  */healthz*)
    echo "curl \$*" >>"$hlog"
    at="\$(printf '%s\n' "\$*" | sed -n 's|.*http://\([^/]*\)/healthz.*|\1|p')"
    # Something answers when the port is another's (busy, or busy_at that
    # address), or when the hub is up (started, or loaded) on the address
    # its unit or plist says (anywhere, with neither); a hub that never
    # comes up answers nothing.
    if [ ! -e "$hs/st/busy" ] && [ "\$(cat "$hs/st/busy_at" 2>/dev/null)" != "\$at" ]; then
      [ -e "$hs/st/health" ] && { [ -e "$hs/st/active" ] || [ -e "$hs/st/loaded" ]; } || exit 7
      u="\$HOME/.config/systemd/user/pill-hub.service" p="\$HOME/Library/LaunchAgents/dev.pill.hub.plist" on=""
      if [ -f "\$u" ]; then on="\$(sed -n 's/^Environment="PILL_HUB_CLIENTS=\(.*\)"\$/\1/p' "\$u")"; [ -n "\$on" ] || on=127.0.0.1:7420
      elif [ -f "\$p" ]; then on="\$(sed -n '/<key>PILL_HUB_CLIENTS<\/key>/{n;s/^ *<string>\(.*\)<\/string>\$/\1/p;}' "\$p")"; [ -n "\$on" ] || on=127.0.0.1:7420; fi
      on="\$(printf '%s\n' "\$on" | sed -e 's/^0\.0\.0\.0:/127.0.0.1:/' -e 's/^\[::\]:/[::1]:/' -e 's/:0*\([0-9][0-9]*\)\$/:\1/')"
      [ -z "\$on" ] || [ "\$on" = "\$at" ] || exit 7
    fi
    cat "$hs/st/health" 2>/dev/null || echo '{"ok":true,"phase":"healthy","version":"0.0.1-aaaaaaaaaaaa"}'
    exit 0 ;;
esac
exec "$realcurl" "\$@"
STUB
  printf '#!/bin/sh\necho no\n' >"$hs/stubs/loginctl"
  printf '#!/bin/sh\ncase "$1" in -s) cat "%s/st/os" ;; *) exec "%s" "$@" ;; esac\n' "$hs" "$realuname" >"$hs/stubs/uname"
  printf '#!/bin/sh\ncase "$1" in -u) echo 1000 ;; -un) echo tester ;; *) exec "%s" "$@" ;; esac\n' "$realid" >"$hs/stubs/id"
  chmod 755 "$hs/stubs/"*
  hub_run() { # <home> <args...>: the test copy of install.sh, the stand-ins first on PATH
    local home="$1"
    shift
    env -u PILL_HUB_ONLY -u PILL_NODE_DATA -u PILL_NONINTERACTIVE -u BASH_ENV -u XDG_DATA_HOME -u XDG_CONFIG_HOME -u PILL_INSTALL_DIR -u PILL_HOME -u PILL_HUB_DATA -u PILL_HUB_CLIENTS -u PILL_INSTALL_HUB \
      -u PILL_WORKSPACE -u PILL_OWNER -u PILL_HUB_USER -u PILL_VERSION -u PILL_SHA256 -u PILL_ALLOW_DOWNGRADE \
      HOME="$home" USER=tester PATH="$hs/stubs:$PATH" PILL_BASE_URL="${hub_base:-file://$hs/rel}" PILL_HUB_HEALTH_TIMEOUT="${hub_wait:-5}" \
      "$bash_bin" "$hs/install.sh" "$@"
  }
  # As a real hub answers: its built version, the commit behind it.
  healthy() { printf '{"ok":true,"phase":"healthy","phase_elapsed_ms":5,"version":"%s","app_version":"%s","gateway_upgrade":"none","local_node":true}' "${1:-9.9.9-1a2b3c4d5e6f}" "${1:-9.9.9-1a2b3c4d5e6f}" >"$hs/st/health"; }
  logged() { grep -qF -- "$1" "$hlog"; }
  fresh() { : >"$hlog"; rm -f "$hs/st/"*; echo "$1" >"$hs/st/os"; healthy; }
  inits() { grep -c '^pill-hub init' "$hlog"; }

  # Linux, the user's own systemd service.
  h="$tmp/hub-linux"
  unit="$h/.config/systemd/user/pill-hub.service"
  data="$h/.local/share/pill-hub"
  fresh Linux
  exits "install.sh --hub (Linux): a first install" 0 hub_run "$h" --hub --workspace "Test hive"
  [ -x "$h/.local/bin/pill-hub" ] && [ -x "$h/.local/bin/pill-watchdog" ] && ok "  ... the programs are in ~/.local/bin" || bad "  ... no programs"
  logged "pill-hub init --workspace=Test hive --owner=tester PILL_HUB_DATA=$data" && ok "  ... the workspace is made in ~/.local/share/pill-hub" || bad "  ... no init: $(cat "$hlog")"
  [ -f "$data/record.db" ] && [ "$(ls -ld "$data" | cut -c1-10)" = drwx------ ] && ok "  ... its folder is 0700" || bad "  ... data folder: $(ls -ld "$data")"
  [ -f "$unit" ] && ok "  ... the unit is ~/.config/systemd/user/pill-hub.service" || bad "  ... no unit"
  grep -qxF "ExecStart=\"$h/.local/bin/pill-watchdog\" -- pill-hub run" "$unit" && ok "  ... it runs pill-watchdog -- pill-hub run" || bad "  ... ExecStart: $(grep ExecStart "$unit")"
  grep -qxF "Environment=\"PILL_HUB_HARNESSES=$h/.local/share/pill/harnesses\"" "$unit" && grep -qxF "Environment=\"PILL_HUB_APP=$h/.local/share/pill/app\"" "$unit" && ok "  ... with the release's harnesses and app" || bad "  ... no harnesses/app: $(cat "$unit")"
  ! grep -q PILL_HUB_PLUGINS "$unit" && ok "  ... and no PILL_HUB_PLUGINS, the release having none" || bad "  ... PILL_HUB_PLUGINS names a folder that is not there"
  grep -qxF "Environment=\"PILL_HUB_LOCAL_NODE=$h/.local/bin/pill-node\"" "$unit" && grep -qxF "Environment=\"PILL_HUB_GATEWAY=$h/.local/bin/pill-gateway\"" "$unit" && ok "  ... the node and gateway beside it" || bad "  ... node/gateway"
  grep -qxF 'WantedBy=default.target' "$unit" && ! grep -q '^User=\|^LimitNOFILE=' "$unit" && ok "  ... a user's unit: default.target, no User=" || bad "  ... not a user unit"
  logged "systemctl --user daemon-reload" && logged "systemctl --user enable --now pill-hub.service" && ok "  ... daemon-reload, then enable --now" || bad "  ... systemctl: $(cat "$hlog")"
  logged "--proto =http" && logged "-g" && logged "http://127.0.0.1:7420/healthz" && ok "  ... waits on http://127.0.0.1:7420/healthz (curl -g --proto =http)" || bad "  ... no /healthz wait"
  logged "pill-hub cmd device.pair_link {}" && grep -qF 'https://hub.test/pair#one-time' "$tmp/out" && ok "  ... and prints a pairing link" || bad "  ... no pairing link: $(cat "$tmp/out")"
  ! grep -q '^  approve:' "$tmp/out" && ok "  ... naming no pill that this release does not have" || bad "  ... $(cat "$tmp/out")"
  grep -qF 'running at http://127.0.0.1:7420/' "$tmp/out" && grep -qF "$data" "$tmp/out" && grep -qF 'systemctl --user status pill-hub.service' "$tmp/out" && ok "  ... its address, data folder and status command" || bad "  ... $(cat "$tmp/out")"
  grep -qF 'tailscale serve --bg http://127.0.0.1:7420' "$tmp/out" && ok "  ... and how to reach it from elsewhere" || bad "  ... no remote step"
  grep -qF 'loginctl enable-linger tester' "$tmp/out" && ok "  ... and the linger note, linger being off" || bad "  ... no linger note"

  : >"$hlog"
  exits "install.sh --hub (Linux): run again, nothing changed" 0 hub_run "$h" --hub --workspace "Test hive"
  [ "$(inits)" = 0 ] && grep -qF "keeping the workspace in $data" "$tmp/out" && ok "  ... the workspace is kept, not made again" || bad "  ... init ran again: $(cat "$hlog")"
  logged "systemctl --user reload pill-hub.service" && ! logged "restart" && ok "  ... the running service is reloaded (SIGHUP), not restarted" || bad "  ... $(cat "$hlog")"

  : >"$hlog"
  exits "install.sh --hub (Linux): run again on another address ([::1]:7421)" 0 hub_run "$h" --hub --clients "[::1]:7421"
  grep -qxF 'Environment="PILL_HUB_CLIENTS=[::1]:7421"' "$unit" && ok "  ... the unit says the new address" || bad "  ... $(grep CLIENTS "$unit")"
  logged "systemctl --user restart pill-hub.service" && ! logged " reload " && ok "  ... and the changed unit restarts the service" || bad "  ... $(cat "$hlog")"
  logged "http://[::1]:7421/healthz" && ok "  ... /healthz asked on [::1]" || bad "  ... $(grep healthz "$hlog")"
  cp "$unit" "$hs/unit.before"

  : >"$hlog"
  exits "install.sh --hub (Linux): run again with a bare --hub" 0 hub_run "$h" --hub
  cmp -s "$unit" "$hs/unit.before" && ok "  ... keeps the unit's address ([::1]:7421), not the default" || bad "  ... the unit changed: $(grep CLIENTS "$unit")"
  logged "systemctl --user reload pill-hub.service" && ! logged "restart" && [ "$(inits)" = 0 ] && ok "  ... reload, no init" || bad "  ... $(cat "$hlog")"

  : >"$hlog"
  : >"$hs/st/paired"
  exits "install.sh --hub (Linux): run again with a device paired" 0 hub_run "$h" --hub
  grep -qF 'add another in Pill, Settings, Devices' "$tmp/out" && ! grep -qF 'device.pair_link' "$tmp/out" && ok "  ... says where the next is paired, no command the hub refuses" || bad "  ... $(cat "$tmp/out")"
  rm -f "$hs/st/paired"
  # A hub that makes a link whoever is paired (pairing over hub.sock): it is
  # not asked for one, so that none is left in what an upgrade prints.
  dev() { printf '{"row":{"id":"dev_%s","name":"%s","revoked":%s}}' "$1" "$2" "$3"; }
  : >"$hlog"
  printf '{"ok":true,"result":[%s,%s],"has_more":false}\n' "$(dev 1 old true)" "$(dev 2 phone false)" >"$hs/st/devices"
  exits "install.sh --hub (Linux): run again with a device paired, a hub that would make a link" 0 hub_run "$h" --hub
  grep -qF 'add another in Pill, Settings, Devices' "$tmp/out" && ! logged "device.pair_link" && ! grep -qF 'one-time' "$tmp/out" && ok "  ... no link asked for or printed" || bad "  ... $(cat "$tmp/out" "$hlog")"
  # Every device revoked, one named to look paired: the next is the first.
  printf '{"ok":true,"result":[%s],"has_more":false}\n' "$(dev 1 'x\",\"revoked\":false' true)" >"$hs/st/devices"
  : >"$hlog"
  exits "install.sh --hub (Linux): run again, every device revoked" 0 hub_run "$h" --hub
  grep -qF '\"revoked\":false' "$hs/st/devices" && grep -qF 'https://hub.test/pair#one-time' "$tmp/out" && ok "  ... prints a link" || bad "  ... $(cat "$hs/st/devices" "$tmp/out")"
  : >"$hs/st/pill_pair"
  exits "install.sh --hub (Linux): a link to open, with pill's own screens" 0 hub_run "$h" --hub
  grep -A1 '^  pair:    https://hub.test/pair#one-time' "$tmp/out" | grep -qxF "  approve: run 'pill' on this machine once you open the link" && ok "  ... says how the device that opens it is let in" || bad "  ... $(cat "$tmp/out")"
  rm -f "$hs/st/pill_pair"
  # Cut short, or of another shape: never taken for a hub with none.
  for c in '{"ok":false,"error":"busy"}' '{"ok":true,"result":[],"has_more":true}' '' \
    '{"has_more":false,"ok":true,"result":[{"id":"d1","name":"hello' '{"has_more":false,"ok":true,"result":[{"id":"d1","revoked":true},{"id":"d2","name":"cut' \
    '{"ok":true,"result":[{"id":"d1"}]}' '{"ok":true,"result":[]' '{"has_more":false,"ok":true,"result":[]' '{"ok":true,"result":[{"row":{"id":"d1","revoked":"true"}}]}'; do
    printf '%s\n' "$c" >"$hs/st/devices"
    : >"$hlog"
    exits "install.sh --hub (Linux): its devices not told ($c)" 0 hub_run "$h" --hub
    ! logged "device.pair_link" && ! grep -qF 'one-time' "$tmp/out" && grep -qF 'cmd device.pair_link' "$tmp/out" && ok "  ... no link made; how to make one said" || bad "  ... $(cat "$tmp/out" "$hlog")"
  done
  # v1.0.0 gives every row at once and says no has_more: whole, and none.
  echo '{"ok":true,"result":[]}' >"$hs/st/devices"
  exits "install.sh --hub (Linux): v1.0.0's answer, no device" 0 hub_run "$h" --hub
  grep -qF 'https://hub.test/pair#one-time' "$tmp/out" && ok "  ... prints a link" || bad "  ... $(cat "$tmp/out")"
  # Paired between the two: the hub's own refusal says it still.
  echo '{"ok":true,"result":[],"has_more":false}' >"$hs/st/devices"
  : >"$hs/st/paired"
  exits "install.sh --hub (Linux): a hub that refuses a link, a device paired" 0 hub_run "$h" --hub
  grep -qF 'add another in Pill, Settings, Devices' "$tmp/out" && ok "  ... says where the next is paired" || bad "  ... $(cat "$tmp/out")"
  rm -f "$hs/st/devices" "$hs/st/paired"

  : >"$hlog"
  rm -f "$hs/st/health"
  hub_wait=01 exits "install.sh --hub (Linux): a hub that never says healthy (PILL_HUB_HEALTH_TIMEOUT=01)" 1 hub_run "$h" --hub --clients "[::1]:7421"
  grep -qF 'did not say it was healthy within 1s' "$tmp/err" && grep -qF 'journalctl --user -u pill-hub.service' "$tmp/err" && ok "  ... fails, pointing at its log" || bad "  ... $(cat "$tmp/err")"
  healthy 9.9.8-1a2b3c4d5e6f
  hub_wait=1 exits "install.sh --hub (Linux): a hub healthy on another version (9.9.8-<commit>, put back)" 1 hub_run "$h" --hub --clients "[::1]:7421"
  grep -qF 'is healthy but is not 9.9.9' "$tmp/err" && ok "  ... fails, saying so" || bad "  ... $(cat "$tmp/err")"
  healthy 9.9.9+1a2b3c4d5e6f
  exits "install.sh --hub (Linux): a stamped hub (9.9.9+<commit>)" 0 hub_run "$h" --hub
  healthy

  # Running, and moved by --clients: the new address is asked first, as
  # for a hub not running; the same address said otherwise is no move.
  before_restart() { sed -n '1,/restart pill-hub.service/p' "$hlog"; }
  : >"$hlog"
  echo 127.0.0.1:7425 >"$hs/st/busy_at"
  exits "install.sh --hub (Linux): running, moved to an address something answers on" 1 hub_run "$h" --hub --clients 127.0.0.1:7425
  grep -qF 'something already answers on http://127.0.0.1:7425/' "$tmp/err" && ok "  ... refused, naming it" || bad "  ... $(cat "$tmp/err")"
  cmp -s "$unit" "$hs/unit.before" && [ -e "$hs/st/active" ] && ! logged restart && ok "  ... the unit untouched, the service left running" || bad "  ... $(grep CLIENTS "$unit"; cat "$hlog")"
  rm -f "$hs/st/busy_at"
  : >"$hlog"
  exits "install.sh --hub (Linux): running, moved to a free address" 0 hub_run "$h" --hub --clients 127.0.0.1:7426
  logged "systemctl --user restart pill-hub.service" && before_restart | grep -qF 'http://127.0.0.1:7426/healthz' && ok "  ... the new address asked before the restart" || bad "  ... $(cat "$hlog")"
  : >"$hlog"
  exits "install.sh --hub (Linux): running, the same address as 127.0.0.1:07426" 0 hub_run "$h" --hub --clients 127.0.0.1:07426
  logged "systemctl --user restart pill-hub.service" && ok "  ... not refused by the hub itself answering there; the changed unit restarts it" || bad "  ... $(cat "$hlog")"
  ! before_restart | grep -q healthz && ok "  ... with no /healthz asked before it" || bad "  ... $(cat "$hlog")"
  exits "install.sh --hub (Linux): back on [::1]:7421" 0 hub_run "$h" --hub --clients "[::1]:7421"

  : >"$hlog"
  hub_base=file:///nonexistent exits "install.sh --uninstall-hub (Linux)" 0 hub_run "$h" --uninstall-hub
  [ ! -e "$unit" ] && ok "  ... the unit is removed" || bad "  ... the unit is still there"
  logged "systemctl --user disable --now pill-hub.service" && logged "systemctl --user daemon-reload" && ok "  ... after disable --now, then daemon-reload" || bad "  ... $(cat "$hlog")"
  [ -f "$data/record.db" ] && grep -qF "its data is kept in $data" "$tmp/out" && ok "  ... the data is kept, and where it is said" || bad "  ... data: $(cat "$tmp/out")"
  ! grep -q '^pill-hub ' "$hlog" && ok "  ... and nothing was downloaded or run (no mirror at all)" || bad "  ... $(cat "$hlog")"
  hub_base=file:///nonexistent exits "install.sh --uninstall-hub with no hub set up" 0 hub_run "$h" --uninstall-hub
  grep -qF 'no hub service was set up here' "$tmp/out" && ok "  ... says there was none" || bad "  ... $(cat "$tmp/out")"

  # Set up with its own data folder and address: a bare --hub keeps both,
  # and --uninstall-hub names that folder.
  h="$tmp/hub-custom"
  unit="$h/.config/systemd/user/pill-hub.service"
  fresh Linux
  exits "install.sh --hub (Linux): --data and --clients of its own" 0 hub_run "$h" --hub --data "$tmp/custom data" --clients 127.0.0.1:7423
  grep -qxF "Environment=\"PILL_HUB_DATA=$tmp/custom data\"" "$unit" && [ -f "$tmp/custom data/record.db" ] && ok "  ... the workspace is made there" || bad "  ... $(grep DATA "$unit")"
  cp "$unit" "$hs/unit.custom"
  : >"$hlog"
  exits "install.sh --hub (Linux): run again with a bare --hub" 0 hub_run "$h" --hub
  cmp -s "$unit" "$hs/unit.custom" && logged "systemctl --user reload pill-hub.service" && [ "$(inits)" = 0 ] && [ ! -e "$h/.local/share/pill-hub" ] && ok "  ... the same unit (data, address), reloaded, no new workspace" || bad "  ... $(diff "$hs/unit.custom" "$unit"; cat "$hlog")"
  grep -qF 'running at http://127.0.0.1:7423/' "$tmp/out" && logged "http://127.0.0.1:7423/healthz" && ok "  ... on its own address" || bad "  ... $(cat "$tmp/out")"
  hub_base=file:///nonexistent exits "install.sh --uninstall-hub (Linux): its own data folder" 0 hub_run "$h" --uninstall-hub
  grep -qF "its data is kept in $tmp/custom data " "$tmp/out" && [ -f "$tmp/custom data/record.db" ] && ok "  ... named, and kept" || bad "  ... $(cat "$tmp/out")"

  # A unit written by hand that does not say its data folder plainly: --hub
  # never guesses (a default folder would be a new, empty workspace) and
  # asks for --data; --uninstall-hub removes it all the same.
  h="$tmp/hub-hand"
  unit="$h/.config/systemd/user/pill-hub.service"
  fresh Linux
  mkdir -p "$(dirname "$unit")"
  hand() { printf '%s\n' "[Service]" "ExecStart=/usr/bin/true" "$@" >"$unit"; }
  two="Environment=\"PILL_HUB_DATA=$tmp/hand data\" \"PILL_HUB_CLIENTS=127.0.0.1:7427\""
  hand "$two"
  exits "install.sh --hub (Linux): a hand-written unit setting two variables on one line" 1 hub_run "$h" --hub
  grep -qF "could not read PILL_HUB_DATA plainly from $unit" "$tmp/err" && grep -qF -- '--data <its folder>' "$tmp/err" && ok "  ... refused, asking for --data" || bad "  ... $(cat "$tmp/err")"
  [ ! -e "$h/.local" ] && [ ! -e "$tmp/hand data" ] && [ ! -s "$hlog" ] && ok "  ... before anything is downloaded, made or run" || bad "  ... $(cat "$hlog")"
  hand "Environment=\"PILL_HUB_DATA=$tmp/hand data\"" "EnvironmentFile=-/etc/pill-hub.env"
  exits "install.sh --hub (Linux): a hand-written unit with an EnvironmentFile=" 1 hub_run "$h" --hub
  grep -qF "could not read PILL_HUB_DATA" "$tmp/err" && ok "  ... refused, not guessed" || bad "  ... $(cat "$tmp/err")"
  grep -qF "could not read PILL_HUB_DATA plainly from $unit, set up before, nor PILL_HUB_CLIENTS:" "$tmp/err" && grep -qF -- '--data <its folder> --clients <host:port>' "$tmp/err" && [ "$(wc -l <"$tmp/err" | tr -d ' ')" = 1 ] \
    && ok "  ... in one refusal asking for --data and --clients both" || bad "  ... $(cat "$tmp/err")"
  hand "Environment=\"PILL_HUB_DATA=$tmp/hand data\"" "Environment=\"PILL_HUB_DATA=$tmp/other\""
  exits "install.sh --hub (Linux): a hand-written unit setting it twice" 1 hub_run "$h" --hub
  grep -qF "could not read PILL_HUB_DATA" "$tmp/err" && ok "  ... refused, not guessed" || bad "  ... $(cat "$tmp/err")"
  hand "$two"
  hub_base=file:///nonexistent exits "install.sh --uninstall-hub (Linux): that hand-written unit" 0 hub_run "$h" --uninstall-hub
  [ ! -e "$unit" ] && grep -qF 'its data folder was left untouched' "$tmp/out" && grep -qF "as it said: $two" "$tmp/out" && ok "  ... removed, its data folder said to be left alone" || bad "  ... $(cat "$tmp/out")"
  ! grep -qF "$h/.local/share/pill-hub" "$tmp/out" && ! grep -qF 'its data is kept in' "$tmp/out" && ok "  ... naming no default folder it was never in" || bad "  ... $(cat "$tmp/out")"
  hand "Environment=PILL_HUB_DATA=$tmp/bare%%x"
  hub_base=file:///nonexistent exits "install.sh --uninstall-hub (Linux): a bare Environment=KEY=value unit" 0 hub_run "$h" --uninstall-hub
  grep -qF "its data is kept in $tmp/bare%x " "$tmp/out" && ok "  ... names its folder, %% read as %" || bad "  ... $(cat "$tmp/out")"
  hand "Environment=PILL_HUB_DATA=data"
  hub_base=file:///nonexistent exits "install.sh --uninstall-hub (Linux): a unit naming a relative data folder" 0 hub_run "$h" --uninstall-hub
  [ ! -e "$unit" ] && grep -qF 'its data folder was left untouched' "$tmp/out" && grep -qF "that unit's PILL_HUB_DATA" "$tmp/out" && grep -qF 'as it said: Environment=PILL_HUB_DATA=data' "$tmp/out" && ok "  ... removed, not refused, the folder not named" || bad "  ... $(cat "$tmp/out" "$tmp/err")"
  # A drop-in that cannot be read: what the unit itself says is shown still.
  hand "$two"
  mkdir -p "$unit.d"
  printf '[Service]\nEnvironment=PILL_HUB_REDPILL=1\n' >"$unit.d/10-redpill.conf"
  PATH="$fc:$PATH" hub_base=file:///nonexistent exits "install.sh --uninstall-hub (Linux): a unit not plain, a drop-in cat cannot read" 0 hub_run "$h" --uninstall-hub
  [ ! -e "$unit" ] && grep -qF 'its data folder was left untouched' "$tmp/out" && grep -qF "as it said: $two" "$tmp/out" && ok "  ... removed, the unit's own line shown all the same" || bad "  ... $(cat "$tmp/out" "$tmp/err")"
  rm -rf "$unit.d"
  # A drop-in unsetting it: its UnsetEnvironment= shown with the rest.
  hand "Environment=\"PILL_HUB_DATA=$tmp/hand data\""
  mkdir -p "$unit.d"
  printf '[Service]\nUnsetEnvironment=PILL_HUB_REDPILL\n UnsetEnvironment = \n' >"$unit.d/override.conf"
  hub_base=file:///nonexistent exits "install.sh --uninstall-hub (Linux): a drop-in with an empty UnsetEnvironment=" 0 hub_run "$h" --uninstall-hub
  [ ! -e "$unit" ] && grep -qF 'its data folder was left untouched' "$tmp/out" && grep -qF 'as it said: UnsetEnvironment=PILL_HUB_REDPILL' "$tmp/out" && grep -qF 'as it said:  UnsetEnvironment = ' "$tmp/out" \
    && grep -qF "as it said: Environment=\"PILL_HUB_DATA=$tmp/hand data\"" "$tmp/out" && ok "  ... removed, its UnsetEnvironment= lines shown with the unit's" || bad "  ... $(cat "$tmp/out" "$tmp/err")"
  rm -rf "$unit.d"
  # Its address not said plainly: --hub asks for --clients, not the default.
  hand "Environment=\"PILL_HUB_DATA=$tmp/hand data\"" "Environment=\"PILL_HUB_CLIENTS=0.0.0.0:9000\" \"X=1\""
  : >"$hlog"
  exits "install.sh --hub (Linux): a hand-written unit whose address is not plain" 1 hub_run "$h" --hub --data "$tmp/hand data"
  grep -qF "could not read PILL_HUB_CLIENTS plainly from $unit" "$tmp/err" && grep -qF -- '--clients <host:port>' "$tmp/err" && [ ! -s "$hlog" ] && ok "  ... refused, asking for --clients" || bad "  ... $(cat "$tmp/err")"
  # A running hub whose unit names no address: the address is checked first.
  hand "Environment=\"PILL_HUB_DATA=$tmp/hand data\""
  : >"$hs/st/active"
  echo 127.0.0.1:7420 >"$hs/st/busy_at"
  exits "install.sh --hub (Linux): running, its unit naming no address" 1 hub_run "$h" --hub
  grep -qF 'something already answers on http://127.0.0.1:7420/' "$tmp/err" && ! logged restart && ok "  ... the new address checked before anything is restarted" || bad "  ... $(cat "$tmp/err" "$hlog")"
  grep -qF 'stop pill-hub.service first (systemctl --user stop pill-hub.service)' "$tmp/err" && grep -qF -- '--clients <host:port>' "$tmp/err" && ok "  ... saying how to stop the running service first" || bad "  ... $(cat "$tmp/err")"
  rm -f "$hs/st/busy_at" "$hs/st/active"
  # Running from a unit with an EnvironmentFile= (its address not known),
  # --data and --clients given where something answers: it may be that hub.
  hand "Environment=\"PILL_HUB_DATA=$tmp/hand data\"" "EnvironmentFile=-/etc/pill-hub.env"
  cp "$unit" "$hs/unit.envfile"
  : >"$hs/st/active"
  echo 127.0.0.1:7431 >"$hs/st/busy_at"
  : >"$hlog"
  exits "install.sh --hub (Linux): running, an EnvironmentFile= unit, --clients where something answers" 1 hub_run "$h" --hub --data "$tmp/hand data" --clients 127.0.0.1:7431
  grep -qF 'something already answers on http://127.0.0.1:7431/' "$tmp/err" && grep -qF 'stop pill-hub.service first (systemctl --user stop pill-hub.service)' "$tmp/err" && grep -qF -- '--clients <host:port>' "$tmp/err" \
    && ok "  ... refused, saying how to stop pill-hub.service first" || bad "  ... $(cat "$tmp/err")"
  cmp -s "$unit" "$hs/unit.envfile" && [ -e "$hs/st/active" ] && ! logged restart && ! logged daemon-reload && ok "  ... the unit untouched, the service left running" || bad "  ... $(cat "$hlog")"
  rm -f "$hs/st/busy_at" "$hs/st/active"
  : >"$hlog"
  hand "$two"
  exits "install.sh --hub (Linux): that hand-written unit, with --data and --clients" 0 hub_run "$h" --hub --data "$tmp/hand data" --clients 127.0.0.1:7427
  grep -qxF "Environment=\"PILL_HUB_DATA=$tmp/hand data\"" "$unit" && [ -f "$tmp/hand data/record.db" ] && ok "  ... set up on the folder given" || bad "  ... $(cat "$unit")"
  cp "$unit" "$hs/unit.hand"
  : >"$hlog"
  exits "install.sh --hub (Linux): then a bare --hub" 0 hub_run "$h" --hub
  cmp -s "$unit" "$hs/unit.hand" && [ "$(inits)" = 0 ] && logged "systemctl --user reload pill-hub.service" && ok "  ... reads its own unit back, and stays there" || bad "  ... $(cat "$hlog")"
  # Drop-ins (systemctl edit): one that sets something else is fine; one
  # that sets its data folder, address or user, or reads a file, is refused.
  mkdir -p "$unit.d"
  printf '[Service]\nEnvironment=PILL_HUB_REDPILL=1\n' >"$unit.d/10-redpill.conf"
  : >"$hlog"
  exits "install.sh --hub (Linux): a drop-in setting something else" 0 hub_run "$h" --hub
  cmp -s "$unit" "$hs/unit.hand" && logged "systemctl --user reload pill-hub.service" && ok "  ... taken, the unit kept" || bad "  ... $(cat "$tmp/err" "$hlog")"
  # Each: what the refusal names | 1 when it says "(or may: ...)" | the line.
  for c in "PILL_HUB_DATA|0|Environment=\"PILL_HUB_DATA=$tmp/elsewhere\"" "PILL_HUB_CLIENTS|0|Environment = PILL_HUB_CLIENTS=127.0.0.1:7429" \
    "PILL_HUB_DATA, PILL_HUB_CLIENTS|1|EnvironmentFile=-/etc/pill-hub.env" "PILL_HUB_DATA, PILL_HUB_CLIENTS|1|Environment=" \
    "PILL_HUB_DATA|1|UnsetEnvironment=PILL_HUB_DATA" "PILL_HUB_CLIENTS|1|UnsetEnvironment = PILL_HUB_CLIENTS" "PILL_HUB_DATA, PILL_HUB_CLIENTS|1|UnsetEnvironment="; do
    said="${c%%|*}"
    c="${c#*|}"
    if [ "${c%%|*}" = 1 ]; then said="$said $may_said"; fi
    over="${c#*|}"
    printf '[Service]\n%s\n' "$over" >"$unit.d/override.conf"
    : >"$hlog"
    # A bare --hub: the drop-in is named at once, never --data or
    # --clients asked for first (which it would refuse all the same).
    exits "install.sh --hub (Linux): a drop-in with $over" 1 hub_run "$h" --hub
    grep -qF "the drop-ins in $unit.d set $said, which would override" "$tmp/err" && [ "$(wc -l <"$tmp/err" | tr -d ' ')" = 1 ] && ! grep -qF 'plainly from' "$tmp/err" \
      && cmp -s "$unit" "$hs/unit.hand" && [ ! -s "$hlog" ] && ok "  ... refused, naming the drop-ins at once, nothing touched" || bad "  ... $(cat "$tmp/err" "$hlog")"
    # --data and --clients given: the drop-in still overrides the unit
    # --hub would write, so it is refused all the same.
    : >"$hlog"
    exits "  ... and with --data and --clients given" 1 hub_run "$h" --hub --data "$tmp/hand data" --clients 127.0.0.1:7427
    grep -qF "the drop-ins in $unit.d set $said, which would override" "$tmp/err" && [ "$(wc -l <"$tmp/err" | tr -d ' ')" = 1 ] && cmp -s "$unit" "$hs/unit.hand" && [ ! -s "$hlog" ] \
      && ok "  ... refused all the same, naming them, nothing touched" || bad "  ... $(cat "$tmp/err" "$hlog")"
  done
  rm -f "$unit.d/override.conf"
  hub_base=file:///nonexistent exits "install.sh --uninstall-hub (Linux): done with it" 0 hub_run "$h" --uninstall-hub
  grep -qF "its drop-ins in $unit.d are left in place" "$tmp/out" && [ -f "$unit.d/10-redpill.conf" ] && ok "  ... says its drop-ins are left in place" || bad "  ... $(cat "$tmp/out")"
  # Left behind, they apply to a hub set up later: one that would override
  # it is refused before anything is downloaded, written or run.
  printf '[Service]\nEnvironment="PILL_HUB_DATA=%s"\n' "$tmp/stale" >"$unit.d/override.conf"
  : >"$hlog"
  exits "install.sh --hub (Linux): no unit, a drop-in left behind setting PILL_HUB_DATA" 1 hub_run "$h" --hub
  grep -qF "the drop-ins in $unit.d set PILL_HUB_DATA" "$tmp/err" && [ ! -e "$unit" ] && [ ! -e "$tmp/stale" ] && [ ! -s "$hlog" ] && ok "  ... refused, no unit written, nothing run" || bad "  ... $(cat "$tmp/err" "$hlog")"
  rm -rf "$unit.d"

  # Something else answers on the port: refused before the service starts.
  h="$tmp/hub-busy"
  fresh Linux
  : >"$hs/st/busy"
  exits "install.sh --hub (Linux): another hub on the port" 1 hub_run "$h" --hub
  grep -qF 'something already answers on http://127.0.0.1:7420/' "$tmp/err" && grep -qF -- '--clients <host:port>' "$tmp/err" && ok "  ... refused, naming --clients" || bad "  ... $(cat "$tmp/err")"
  [ ! -e "$h/.config/systemd" ] && ! logged "enable" && ok "  ... before any unit is written or started" || bad "  ... $(cat "$hlog")"
  rm -f "$hs/st/busy"

  # No systemd to run it: the command to run it by hand, exit 1, no unit.
  h="$tmp/hub-nosd"
  fresh Linux
  : >"$hs/st/sd_down"
  exits "install.sh --hub (Linux): no systemd answering" 1 hub_run "$h" --hub
  grep -qF 'no service was set up' "$tmp/err" && grep -qF -- "-- pill-hub run" "$tmp/err" && grep -qF "PILL_HUB_DATA=" "$tmp/err" && ok "  ... says so, with the command to run it by hand" || bad "  ... $(cat "$tmp/err")"
  [ ! -e "$h/.config/systemd" ] && [ -f "$h/.local/share/pill-hub/record.db" ] && ok "  ... no unit written; the workspace is made, ready for it" || bad "  ... wrote a unit or made no workspace"
  ! logged "daemon-reload" && ok "  ... and no other systemctl call" || bad "  ... $(cat "$hlog")"

  # Without --hub: exactly what it did before, no service and no hub data.
  h="$tmp/hub-plain"
  fresh Linux
  exits "install.sh without --hub" 0 hub_run "$h"
  [ -x "$h/.local/bin/pill-hub" ] && [ ! -e "$h/.config" ] && [ ! -e "$h/.local/share/pill-hub" ] && ok "  ... installs the programs, and no service or hub data" || bad "  ... $(cd "$h" && find . -maxdepth 4 | head -20)"
  [ ! -s "$hlog" ] && ok "  ... runs no systemctl, launchctl or pill-hub" || bad "  ... $(cat "$hlog")"

  # The release is checked before any service is touched.
  h="$tmp/hub-tampered"
  fresh Linux
  cp "$hs/rel/channels/stable.json" "$hs/stable.json.good"
  sed 's/"manifest_seq": 7/"manifest_seq": 8/' "$hs/stable.json.good" >"$hs/rel/channels/stable.json"
  exits "install.sh --hub: a manifest that does not verify" 1 hub_run "$h" --hub
  grep -q 'does not verify' "$tmp/err" && [ ! -e "$h/.local" ] && [ ! -e "$h/.config" ] && [ ! -s "$hlog" ] && ok "  ... is refused with no program, data or service" || bad "  ... $(cat "$tmp/err") $(cat "$hlog")"
  cp "$hs/stable.json.good" "$hs/rel/channels/stable.json"

  # macOS, the user's own launchd agent.
  h="$tmp/hub-mac"
  plist="$h/Library/LaunchAgents/dev.pill.hub.plist"
  data="$h/.local/share/pill-hub"
  fresh Darwin
  exits "install.sh --hub (macOS): a first install" 0 hub_run "$h" --hub
  cp "$tmp/out" "$hs/mac-first.out"
  [ -f "$plist" ] && ok "  ... the plist is ~/Library/LaunchAgents/dev.pill.hub.plist" || bad "  ... no plist"
  grep -qF "<string>$h/.local/bin/pill-watchdog</string>" "$plist" && grep -qF '<string>--</string>' "$plist" && grep -qF '<string>run</string>' "$plist" && ok "  ... it runs pill-watchdog -- pill-hub run" || bad "  ... $(cat "$plist")"
  grep -qF "<string>$h/.local/share/pill/PillNode.app/Contents/MacOS/pill-node</string>" "$plist" && ok "  ... its node is PillNode.app's" || bad "  ... node: $(grep -A1 LOCAL_NODE "$plist")"
  grep -qF "<string>$data/logs/pill-hub.err.log</string>" "$plist" && [ -d "$data/logs" ] && ok "  ... logging into the data folder's logs/" || bad "  ... logs"
  ! grep -q UserName "$plist" && ok "  ... no UserName for a user's own agent" || bad "  ... UserName in a user's agent"
  if command -v plutil >/dev/null 2>&1; then check "  ... plutil -lint" plutil -lint "$plist"
  elif command -v xmllint >/dev/null 2>&1; then check "  ... well-formed XML" xmllint --noout "$plist"
  elif command -v python3 >/dev/null 2>&1; then check "  ... well-formed XML" python3 -I -c 'import sys, xml.dom.minidom; xml.dom.minidom.parse(sys.argv[1])' "$plist"
  else echo "skip   ... plist lint (no plutil, xmllint or python3)"; fi
  logged "launchctl bootstrap gui/1000 $plist" && logged "launchctl kickstart gui/1000/dev.pill.hub" && ok "  ... bootstrapped into gui/1000, then kickstarted" || bad "  ... $(cat "$hlog")"
  grep -qF 'launchctl print gui/1000/dev.pill.hub' "$hs/mac-first.out" && grep -qF 'https://hub.test/pair#one-time' "$hs/mac-first.out" && ok "  ... its status command and pairing link" || bad "  ... $(cat "$hs/mac-first.out")"
  : >"$hlog"
  exits "install.sh --hub (macOS): run again, nothing changed" 0 hub_run "$h" --hub
  logged "launchctl kill SIGHUP gui/1000/dev.pill.hub" && ! logged bootstrap && [ "$(inits)" = 0 ] && ok "  ... reloads it with SIGHUP; the workspace kept" || bad "  ... $(cat "$hlog")"
  : >"$hlog"
  exits "install.sh --hub (macOS): run again on another address" 0 hub_run "$h" --hub --clients 127.0.0.1:7422
  logged "launchctl bootout gui/1000/dev.pill.hub" && logged "launchctl bootstrap gui/1000 $plist" && logged "launchctl kickstart gui/1000/dev.pill.hub" && ok "  ... the changed plist: bootout, bootstrap, kickstart" || bad "  ... $(cat "$hlog")"
  : >"$hlog"
  exits "install.sh --hub (macOS): run again with a bare --hub" 0 hub_run "$h" --hub
  grep -qF '<string>127.0.0.1:7422</string>' "$plist" && logged "launchctl kill SIGHUP gui/1000/dev.pill.hub" && ! logged bootstrap && ok "  ... keeps the plist's address, reloads with SIGHUP" || bad "  ... $(cat "$hlog")"
  cp "$plist" "$hs/plist.before"
  : >"$hlog"
  echo 127.0.0.1:7424 >"$hs/st/busy_at"
  exits "install.sh --hub (macOS): loaded, moved to an address something answers on" 1 hub_run "$h" --hub --clients 127.0.0.1:7424
  grep -qF 'something already answers on http://127.0.0.1:7424/' "$tmp/err" && cmp -s "$plist" "$hs/plist.before" && [ -e "$hs/st/loaded" ] && ! logged bootout && ok "  ... refused; the plist untouched, the job left loaded" || bad "  ... $(cat "$tmp/err" "$hlog")"
  rm -f "$hs/st/busy_at"
  : >"$hlog"
  exits "install.sh --hub (macOS): loaded, the same address as 127.0.0.1:07422" 0 hub_run "$h" --hub --clients 127.0.0.1:07422
  logged "launchctl bootout gui/1000/dev.pill.hub" && ok "  ... not refused by the hub itself answering there; the changed plist reloaded" || bad "  ... $(cat "$hlog")"
  ! sed -n '1,/launchctl bootout/p' "$hlog" | grep -q healthz && ok "  ... with no /healthz asked before it" || bad "  ... $(cat "$hlog")"
  : >"$hlog"
  hub_base=file:///nonexistent exits "install.sh --uninstall-hub (macOS)" 0 hub_run "$h" --uninstall-hub
  logged "launchctl bootout gui/1000/dev.pill.hub" && [ ! -e "$plist" ] && [ -f "$data/record.db" ] && ok "  ... booted out and removed, its data kept" || bad "  ... $(cat "$hlog")"
  # A plist written by hand, tab-indented as plutil and Xcode write them.
  mplist() { printf '<?xml version="1.0" encoding="UTF-8"?>\n<plist version="1.0">\n<dict>\n\t<key>Label</key>\n\t<string>dev.pill.hub</string>\n\t<key>EnvironmentVariables</key>\n\t<dict>\n\t\t<key>PILL_HUB_DATA</key>\n\t\t<string>%s</string>\n\t</dict>\n</dict>\n</plist>\n' "$1" >"$plist"; }
  mplist "$tmp/mac tab"
  hub_base=file:///nonexistent exits "install.sh --uninstall-hub (macOS): a tab-indented plist" 0 hub_run "$h" --uninstall-hub
  grep -qF "its data is kept in $tmp/mac tab " "$tmp/out" && ok "  ... names its data folder" || bad "  ... $(cat "$tmp/out")"
  mplist "rel/data"
  hub_base=file:///nonexistent exits "install.sh --uninstall-hub (macOS): a plist naming a relative data folder" 0 hub_run "$h" --uninstall-hub
  grep -qF "that plist's PILL_HUB_DATA" "$tmp/out" && grep -qF 'as it said: 		<key>PILL_HUB_DATA</key>' "$tmp/out" && grep -qF 'as it said: 		<string>rel/data</string>' "$tmp/out" && ok "  ... the folder not named; the plist's key and value shown" || bad "  ... $(cat "$tmp/out" "$tmp/err")"
  # A binary plist (as defaults write leaves one), read through plutil.
  mbin() { mplist "$1"; mv "$plist" "$plist.xml"; printf 'bplist00\000\001\002' >"$plist"; }
  mbin "$tmp/mac bin"
  PATH="$ps:$PATH" hub_base=file:///nonexistent exits "install.sh --uninstall-hub (macOS): a binary plist, plutil there" 0 hub_run "$h" --uninstall-hub
  grep -qF "its data is kept in $tmp/mac bin " "$tmp/out" && [ ! -e "$plist" ] && ok "  ... names its data folder, read through plutil" || bad "  ... $(cat "$tmp/out" "$tmp/err")"
  mbin "rel/bin"
  PATH="$ps:$PATH" hub_base=file:///nonexistent exits "install.sh --uninstall-hub (macOS): a binary plist naming a relative data folder" 0 hub_run "$h" --uninstall-hub
  grep -qF 'as it said: 		<key>PILL_HUB_DATA</key>' "$tmp/out" && grep -qF 'as it said: 		<string>rel/bin</string>' "$tmp/out" && ok "  ... the key and value shown as plutil writes them out" || bad "  ... $(cat "$tmp/out" "$tmp/err")"
  rm -f "$plist.xml"
  # Loaded, its plist naming no address: what answers there may be itself.
  mplist "$tmp/mac tab"
  : >"$hs/st/loaded"
  echo 127.0.0.1:7420 >"$hs/st/busy_at"
  : >"$hlog"
  exits "install.sh --hub (macOS): loaded, its plist naming no address, something answering there" 1 hub_run "$h" --hub
  grep -qF 'something already answers on http://127.0.0.1:7420/' "$tmp/err" && grep -qF 'stop dev.pill.hub first (launchctl bootout gui/1000/dev.pill.hub)' "$tmp/err" && grep -qF -- '--clients <host:port>' "$tmp/err" \
    && ok "  ... refused, saying how to stop it first (launchctl bootout)" || bad "  ... $(cat "$tmp/err")"
  [ -e "$hs/st/loaded" ] && ! logged bootout && ! logged bootstrap && ok "  ... the job left loaded" || bad "  ... $(cat "$hlog")"
  rm -f "$hs/st/busy_at" "$hs/st/loaded" "$plist"
fi

# ------------------------------- install.sh: the hub's service, rendered
# The hub_* functions alone, as root and not, with a service user, and
# with folders whose names hold what a unit or a plist must escape.
sed -n '/^hub_[a-z0-9_]*() {/,/^}/p' "$inst" >"$tmp/hub_fns.sh"
grep -q '^hub_systemd_unit() {' "$tmp/hub_fns.sh" && grep -q '^hub_launchd_plist() {' "$tmp/hub_fns.sh" && ok "install.sh: the hub_* functions are there" || bad "install.sh: no hub_* functions"
grep -q '^if \[ "$hub" = 1 \]; then hub_provision; fi$' "$inst" && ok "install.sh: the hub is set up last, after the release is in place" || bad "install.sh: hub_provision is not called last"
cat >"$tmp/hub_fn.sh" <<'FN'
set -euo pipefail
die() { echo "pill install: $*" >&2; exit 1; }
warn() { echo "pill install: $*" >&2; }
# shellcheck disable=SC1090
. "$1"
shift
eval "$1"
FN
hub_fn() { "$bash_bin" "$tmp/hub_fn.sh" "$tmp/hub_fns.sh" "$1"; }
weird="$tmp/sd/a b%c\"d\\e\$f"
mkdir -p "$weird/bin" "$weird/share/pill/harnesses" "$weird/share/pill/plugins"
printf '#!/bin/sh\n' >"$weird/bin/pill-node"; chmod 755 "$weird/bin/pill-node"
vars="install_dir='$(printf '%s' "$weird" | sed "s/'/'\\\\''/g")/bin'; share=\"\$install_dir/../share/pill\"; hub_data='/var/lib/pill hub/100%'; clients=127.0.0.1:7420; service_user=svc; hub_os=linux; hub_uid=0"
check "install.sh: a system unit renders" hub_fn "$vars; hub_systemd_unit"
cp "$tmp/out" "$tmp/system.unit"
sd_weird="$(printf '%s' "$weird" | sed -e 's/\\/\\\\/g' -e 's/"/\\"/g' -e 's/%/%%/g')"
grep -qxF "ExecStart=\"$(printf '%s' "$sd_weird" | sed 's/\$/$$/g')/bin/pill-watchdog\" -- pill-hub run" "$tmp/system.unit" && ok "  ... ExecStart quoted, with \\ \" escaped, % and \$ doubled" || bad "  ... $(grep ExecStart "$tmp/system.unit")"
grep -qxF 'Environment="PILL_HUB_DATA=/var/lib/pill hub/100%%"' "$tmp/system.unit" && ok "  ... Environment= with a space and % (no specifier)" || bad "  ... $(grep DATA "$tmp/system.unit")"
grep -qxF "Environment=\"PATH=$sd_weird/bin:/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin\"" "$tmp/system.unit" && ok "  ... PATH with the install folder first" || bad "  ... $(grep PATH= "$tmp/system.unit")"
grep -qxF "Environment=\"PILL_HUB_LOCAL_NODE=$sd_weird/bin/pill-node\"" "$tmp/system.unit" && ! grep -q PILL_HUB_GATEWAY "$tmp/system.unit" && ok "  ... the node that is there, no gateway that is not" || bad "  ... node/gateway: $(grep -E 'NODE|GATEWAY' "$tmp/system.unit")"
grep -q 'PILL_HUB_HARNESSES=' "$tmp/system.unit" && grep -q 'PILL_HUB_PLUGINS=' "$tmp/system.unit" && ! grep -q 'PILL_HUB_APP=' "$tmp/system.unit" && ok "  ... harnesses and plugins (there), no app (not there)" || bad "  ... folders: $(grep -E 'APP|PLUGINS|HARNESSES' "$tmp/system.unit")"
lines_ok=1
for l in "[Unit]" "Description=Pill Hub" "After=network-online.target tailscaled.service" "Wants=network-online.target" "[Service]" "Type=simple" "User=svc" 'ExecReload=/bin/kill -HUP $MAINPID' "Restart=on-failure" "RestartSec=2" "KillMode=mixed" "TimeoutStopSec=30" "LimitNOFILE=65536" "[Install]" "WantedBy=multi-user.target"; do
  grep -qxF -- "$l" "$tmp/system.unit" || { bad "  ... no line: $l"; lines_ok=0; }
done
[ "$lines_ok" = 0 ] || ok "  ... [Unit], [Service] and [Install] as the spec has them (User=svc, LimitNOFILE, multi-user.target)"
[ "$(grep -c '^Environment=' "$tmp/system.unit")" = "$(grep -c '^Environment="[^"\\]*\(\\.[^"\\]*\)*"$' "$tmp/system.unit")" ] && ok "  ... every Environment= one quoted string" || bad "  ... an Environment= line is not one quoted string"
check "install.sh: a user unit renders" hub_fn "$vars; service_user=; hub_uid=1000; hub_systemd_unit"
grep -qxF 'WantedBy=default.target' "$tmp/out" && ! grep -q '^User=\|^LimitNOFILE=' "$tmp/out" && ok "  ... default.target, no User= or LimitNOFILE=" || bad "  ... $(cat "$tmp/out")"
check "install.sh: a harness folder that is not there is left out" hub_fn "install_dir=/nowhere/bin; share=/nowhere/share/pill; hub_data=/d; clients=127.0.0.1:7420; service_user=; hub_os=linux; hub_uid=1000; hub_systemd_unit"
! grep -q 'PILL_HUB_HARNESSES\|PILL_HUB_APP\|PILL_HUB_PLUGINS\|PILL_HUB_LOCAL_NODE\|PILL_HUB_GATEWAY' "$tmp/out" && ok "  ... with the app, plugins, node and gateway (the hub's built-in harnesses serve)" || bad "  ... $(grep PILL_HUB "$tmp/out")"

mkdir -p "$weird/share/pill/PillNode.app/Contents/MacOS"
printf '#!/bin/sh\n' >"$weird/share/pill/PillNode.app/Contents/MacOS/pill-node"; chmod 755 "$weird/share/pill/PillNode.app/Contents/MacOS/pill-node"
xvars="install_dir=/opt/pill/bin; share=/nowhere; hub_data=\"/Library/A&B <x> \\\"q\\\" 'y'\"; clients=127.0.0.1:7420; service_user=svc; hub_os=macos; hub_uid=0"
check "install.sh: a LaunchDaemon plist renders" hub_fn "$xvars; hub_launchd_plist"
grep -qF "<string>/Library/A&amp;B &lt;x&gt; &quot;q&quot; &apos;y&apos;/logs/pill-hub.out.log</string>" "$tmp/out" && ok "  ... & < > \" ' escaped" || bad "  ... $(grep out.log "$tmp/out")"
grep -qF '<key>UserName</key>' "$tmp/out" && grep -qF '<string>svc</string>' "$tmp/out" && ok "  ... UserName for --service-user" || bad "  ... no UserName"
grep -qF '<key>KeepAlive</key>' "$tmp/out" && grep -qF '<key>RunAtLoad</key>' "$tmp/out" && grep -qF '<string>dev.pill.hub</string>' "$tmp/out" && ok "  ... dev.pill.hub, RunAtLoad, KeepAlive" || bad "  ... $(cat "$tmp/out")"
! grep -q 'PILL_HUB_LOCAL_NODE' "$tmp/out" && ok "  ... no node when neither PillNode.app nor pill-node is there" || bad "  ... a node that is not there"
if command -v plutil >/dev/null 2>&1; then cp "$tmp/out" "$tmp/x.plist"; check "  ... plutil -lint" plutil -lint "$tmp/x.plist"
elif command -v xmllint >/dev/null 2>&1; then cp "$tmp/out" "$tmp/x.plist"; check "  ... well-formed XML" xmllint --noout "$tmp/x.plist"
elif command -v python3 >/dev/null 2>&1; then cp "$tmp/out" "$tmp/x.plist"; check "  ... well-formed XML" python3 -I -c 'import sys, xml.dom.minidom; xml.dom.minidom.parse(sys.argv[1])' "$tmp/x.plist"; fi
check "install.sh: a plist with PillNode.app and pill-node both there" hub_fn "install_dir='$(printf '%s' "$weird" | sed "s/'/'\\\\''/g")/bin'; share=\"\$install_dir/../share/pill\"; hub_data=/d; clients=127.0.0.1:7420; service_user=; hub_os=macos; hub_uid=501; hub_launchd_plist"
grep -q 'PillNode.app/Contents/MacOS/pill-node</string>' "$tmp/out" && ! grep -q '/bin/pill-node</string>' "$tmp/out" && ok "  ... prefers PillNode.app's" || bad "  ... $(grep -A1 LOCAL_NODE "$tmp/out")"
check "install.sh: on Linux PillNode.app is not looked for" hub_fn "install_dir='$(printf '%s' "$weird" | sed "s/'/'\\\\''/g")/bin'; share=\"\$install_dir/../share/pill\"; hub_data=/d; clients=127.0.0.1:7420; service_user=; hub_os=linux; hub_uid=1000; hub_env"
grep -q '^PILL_HUB_LOCAL_NODE=.*/bin/pill-node$' "$tmp/out" && ok "  ... the bare pill-node" || bad "  ... $(grep NODE "$tmp/out")"

# Where everything goes, as root and not.
check "install.sh: root's system service paths" hub_fn "hub_os=linux; hub_uid=0; hub_where; echo \"\$hub_unit\"; hub_os=macos; hub_where; echo \"\$hub_unit \$hub_domain\""
[ "$(sed -n 1p "$tmp/out")" = /etc/systemd/system/pill-hub.service ] && [ "$(sed -n 2p "$tmp/out")" = "/Library/LaunchDaemons/dev.pill.hub.plist system" ] && ok "  ... /etc/systemd/system, /Library/LaunchDaemons (system)" || bad "  ... $(cat "$tmp/out")"
check "install.sh: a user's service paths" env HOME=/home/u XDG_CONFIG_HOME=/home/u/cfg "$bash_bin" "$tmp/hub_fn.sh" "$tmp/hub_fns.sh" "hub_os=linux; hub_uid=1000; hub_where; echo \"\$hub_unit\"; hub_os=macos; hub_where; echo \"\$hub_unit \$hub_domain\""
[ "$(sed -n 1p "$tmp/out")" = /home/u/cfg/systemd/user/pill-hub.service ] && [ "$(sed -n 2p "$tmp/out")" = "/home/u/Library/LaunchAgents/dev.pill.hub.plist gui/1000" ] && ok "  ... XDG_CONFIG_HOME's systemd/user, ~/Library/LaunchAgents (gui/<uid>)" || bad "  ... $(cat "$tmp/out")"
check "install.sh: 0.0.0.0 is probed on 127.0.0.1" env HOME="$tmp/probe-home" "$bash_bin" "$tmp/hub_fn.sh" "$tmp/hub_fns.sh" "hub=1; hub_data=/d; install_dir=/b; workspace=w; owner=o; service_user=; clients=0.0.0.0:07420; hub_check; echo \"\$hub_probe\""
[ "$(tail -n 1 "$tmp/out")" = 127.0.0.1:7420 ] && ok "  ... 127.0.0.1:7420" || bad "  ... $(cat "$tmp/out")"
check "install.sh: [::] is probed on [::1]" env HOME="$tmp/probe-home" "$bash_bin" "$tmp/hub_fn.sh" "$tmp/hub_fns.sh" "hub=1; hub_data=/d; install_dir=/b; workspace=w; owner=o; service_user=; clients='[::]:7420'; hub_check; echo \"\$hub_probe\""
[ "$(tail -n 1 "$tmp/out")" = "[::1]:7420" ] && ok "  ... [::1]:7420" || bad "  ... $(cat "$tmp/out")"

# As root with --service-user: the data folder made (never through a link,
# only in a folder no one else may write) and given to that user; from then
# on nothing in it is written as root: logs/ and the workspace are made as
# that user, and a run again chowns nothing.
su_stubs="$tmp/su-stubs"
mkdir -p "$su_stubs"
cat >"$su_stubs/runuser" <<STUB
#!/bin/sh
echo "runuser \$*" >>"$tmp/su.log"
[ ! -e "$tmp/su-deny" ] || exit 1
[ "\$5 \$6" != "-w \$(cat "$tmp/su-deny-logf" 2>/dev/null)" ] || exit 1
case "\$*" in *"test -w $tmp/"*/logs*) [ ! -e "$tmp/su-deny-logs" ] || exit 1 ;; esac
shift 3
exec "\$@"
STUB
printf '#!/bin/sh\necho "chown $*" >>"%s/su.log"\n' "$tmp" >"$su_stubs/chown"
printf '#!/bin/sh\necho "pill-hub $* PILL_HUB_DATA=$PILL_HUB_DATA" >>"%s/su.log"\n[ "$1" = init ] && : >"$PILL_HUB_DATA/record.db"\nexit 0\n' "$tmp" >"$su_stubs/pill-hub"
chmod 755 "$su_stubs/"*
su_init() { # <data folder>: hub_init as root with --service-user svc, on macOS (logs/ too)
  env PATH="$su_stubs:$PATH" "$bash_bin" "$tmp/hub_fn.sh" "$tmp/hub_fns.sh" "install_dir='$su_stubs'; hub_data='$1'; workspace='W s'; owner=o; service_user=svc; hub_os=macos; hub_uid=0; hub_init"
}
: >"$tmp/su.log"
check "install.sh: init as --service-user" su_init "$tmp/su-data"
grep -qxF "runuser -u svc -- env PILL_HUB_DATA=$tmp/su-data $su_stubs/pill-hub init --workspace=W s --owner=o" "$tmp/su.log" && ok "  ... pill-hub init runs as svc" || bad "  ... $(cat "$tmp/su.log")"
[ "$(grep -c '^chown' "$tmp/su.log")" = 1 ] && grep -qxF "chown -h svc $tmp/su-data" "$tmp/su.log" && ok "  ... the new data folder (alone) given to svc, never following a link" || bad "  ... $(cat "$tmp/su.log")"
grep -qxF "runuser -u svc -- mkdir -p $tmp/su-data/logs" "$tmp/su.log" && ok "  ... logs/ made as svc" || bad "  ... $(cat "$tmp/su.log")"
[ "$(ls -ld "$tmp/su-data" | cut -c1-10)" = drwx------ ] && ok "  ... the data folder is 0700" || bad "  ... $(ls -ld "$tmp/su-data")"
rmdir "$tmp/su-data/logs"
: >"$tmp/su.log"
check "install.sh: init again as --service-user (logs/ gone)" su_init "$tmp/su-data"
! grep -q '^chown' "$tmp/su.log" && ! grep -q 'init' "$tmp/su.log" && ok "  ... with a record.db there: no init, and no chown as root" || bad "  ... $(cat "$tmp/su.log")"
grep -qxF "runuser -u svc -- test -r $tmp/su-data -a -w $tmp/su-data -a -x $tmp/su-data" "$tmp/su.log" && grep -qxF "runuser -u svc -- mkdir -p $tmp/su-data/logs" "$tmp/su.log" && ok "  ... checks svc can use it, and makes logs/ as svc" || bad "  ... $(cat "$tmp/su.log")"
: >"$tmp/su.log"
check "install.sh: init again as --service-user (logs/ there)" su_init "$tmp/su-data"
grep -qxF "runuser -u svc -- test -w $tmp/su-data/logs -a -x $tmp/su-data/logs" "$tmp/su.log" && ! grep -q '^chown\|mkdir' "$tmp/su.log" && ok "  ... checks svc can write in it (launchd logs there as svc)" || bad "  ... $(cat "$tmp/su.log")"
# The logs in it already: each one svc can write, and none a link.
lg="$tmp/su-data/logs"
: >"$lg/pill-hub.out.log"
: >"$lg/pill-hub.err.log"
: >"$tmp/su.log"
check "install.sh: init again as --service-user (its logs there)" su_init "$tmp/su-data"
grep -qxF "runuser -u svc -- test -w $lg/pill-hub.out.log" "$tmp/su.log" && grep -qxF "runuser -u svc -- test -w $lg/pill-hub.err.log" "$tmp/su.log" && ok "  ... checks svc can write each" || bad "  ... $(cat "$tmp/su.log")"
for lf in out err; do
  echo "$lg/pill-hub.$lf.log" >"$tmp/su-deny-logf"
  exits "install.sh: an existing pill-hub.$lf.log svc cannot write" 1 su_init "$tmp/su-data"
  grep -qF "$lg/pill-hub.$lf.log is there, but svc cannot write it: give it to svc" "$tmp/err" && ok "  ... is refused, saying what to do" || bad "  ... $(cat "$tmp/err")"
done
rm -f "$tmp/su-deny-logf" "$lg/pill-hub.out.log"
: >"$tmp/su-target.log"
ln -s "$tmp/su-target.log" "$lg/pill-hub.out.log"
exits "install.sh: a pill-hub.out.log that is a link" 1 su_init "$tmp/su-data"
grep -qF "$lg/pill-hub.out.log is a symbolic link: refusing it for --service-user" "$tmp/err" && ok "  ... is refused" || bad "  ... $(cat "$tmp/err")"
rm -f "$lg/pill-hub.out.log" "$lg/pill-hub.err.log"
ln -s "$tmp/no-such.log" "$lg/pill-hub.err.log"
: >"$tmp/su.log"
exits "install.sh: a pill-hub.err.log that is a link to nothing" 1 su_init "$tmp/su-data"
grep -qF "$lg/pill-hub.err.log is a symbolic link: refusing it for --service-user" "$tmp/err" && ! grep -q 'mkdir\|^chown' "$tmp/su.log" && ok "  ... is refused, nothing made or given" || bad "  ... $(cat "$tmp/err") $(cat "$tmp/su.log")"
rm -f "$lg/pill-hub.err.log"
: >"$tmp/su-deny-logs"
exits "install.sh: an existing logs/ svc cannot write in" 1 su_init "$tmp/su-data"
grep -qF "$tmp/su-data/logs is there, but svc cannot write in it" "$tmp/err" && ok "  ... is refused, saying what to do" || bad "  ... $(cat "$tmp/err")"
rm -f "$tmp/su-deny-logs"
: >"$tmp/su-deny"
exits "install.sh: an existing data folder svc cannot use" 1 su_init "$tmp/su-data"
grep -qF 'svc cannot read and write it' "$tmp/err" && ok "  ... is refused, saying what to do" || bad "  ... $(cat "$tmp/err")"
rm -f "$tmp/su-deny"
mkdir -p "$tmp/elsewhere"
ln -s "$tmp/elsewhere" "$tmp/su-link"
exits "install.sh: a data folder that is a link" 1 su_init "$tmp/su-link"
grep -qF 'is a symbolic link' "$tmp/err" && ok "  ... is refused" || bad "  ... $(cat "$tmp/err")"
mkdir -p "$tmp/su-data2"
ln -s "$tmp/elsewhere" "$tmp/su-data2/logs"
: >"$tmp/su.log"
exits "install.sh: a logs/ that is a link" 1 su_init "$tmp/su-data2"
grep -qF 'logs is a symbolic link' "$tmp/err" && ! grep -q 'mkdir\|^chown' "$tmp/su.log" && ok "  ... is refused, nothing made or given" || bad "  ... $(cat "$tmp/err") $(cat "$tmp/su.log")"
mkdir -p "$tmp/open"
chmod 777 "$tmp/open"
exits "install.sh: a data folder made in a folder anyone may write" 1 su_init "$tmp/open/hub"
grep -qF 'can be written by others (mode 777)' "$tmp/err" && [ ! -e "$tmp/open/hub" ] && ok "  ... is refused before it is made" || bad "  ... $(cat "$tmp/err")"
exits "install.sh: ... or under one, not made yet" 1 su_init "$tmp/open/new/hub"
grep -qF "$tmp/open can be written by others" "$tmp/err" && [ ! -e "$tmp/open/new" ] && ok "  ... refused, nothing made" || bad "  ... $(cat "$tmp/err")"
chmod 755 "$tmp/open"
ln -s "$tmp/elsewhere" "$tmp/linked-parent"
exits "install.sh: a data folder made through a linked parent" 1 su_init "$tmp/linked-parent/hub"
grep -qF "$tmp/linked-parent is a symbolic link (to $tmp/elsewhere)" "$tmp/err" && grep -qF -- "pass --data under $tmp/elsewhere instead" "$tmp/err" && [ ! -e "$tmp/elsewhere/hub" ] && ok "  ... is refused, naming its real path" || bad "  ... $(cat "$tmp/err")"
check "install.sh: without --service-user, a new folder's parents are made" env PATH="$su_stubs:$PATH" "$bash_bin" "$tmp/hub_fn.sh" "$tmp/hub_fns.sh" "install_dir='$su_stubs'; hub_data='$tmp/plain/a/b/hub'; workspace=W; owner=o; service_user=; hub_os=linux; hub_uid=1000; hub_init"
[ -f "$tmp/plain/a/b/hub/record.db" ] && [ ! -e "$tmp/plain/a/b/hub/logs" ] && ok "  ... and the workspace in it (no logs/ on Linux)" || bad "  ... $(find "$tmp/plain")"
# Without --service-user nothing is made for another user: storage moved
# elsewhere by a link (/var/lib/pill-hub -> /mnt/ssd/pill-hub) is taken.
plain_init() { # <data folder> <os>: hub_init as this user, no --service-user
  env PATH="$su_stubs:$PATH" "$bash_bin" "$tmp/hub_fn.sh" "$tmp/hub_fns.sh" "install_dir='$su_stubs'; hub_data='$1'; workspace=W; owner=o; service_user=; hub_os=$2; hub_uid=1000; hub_init"
}
mkdir -p "$tmp/ssd/hub"
ln -s "$tmp/ssd/hub" "$tmp/plain-link"
check "install.sh: without --service-user, a data folder that is a link" plain_init "$tmp/plain-link" linux
[ -f "$tmp/ssd/hub/record.db" ] && ok "  ... is taken, the workspace made where it points" || bad "  ... $(find "$tmp/ssd")"
mkdir -p "$tmp/plain-mac" "$tmp/ssd/logs"
ln -s "$tmp/ssd/logs" "$tmp/plain-mac/logs"
check "install.sh: without --service-user, a logs/ that is a link (macOS)" plain_init "$tmp/plain-mac" macos
[ -L "$tmp/plain-mac/logs" ] && [ -f "$tmp/plain-mac/record.db" ] && ok "  ... is taken" || bad "  ... $(ls -la "$tmp/plain-mac")"
# --service-user: every folder up to / is checked, not only the one the data
# folder is made in; a sticky one (as /tmp is) is taken further up, never
# as the folder it is made in.
mkdir -p "$tmp/poison/clean" "$tmp/tree" "$tmp/sticky/a"
chmod 777 "$tmp/poison"
chmod 1777 "$tmp/sticky"
exits "install.sh: --service-user, a clean folder under one others may write" 1 su_init "$tmp/poison/clean/hub"
grep -qF "$tmp/poison can be written by others" "$tmp/err" && [ ! -e "$tmp/poison/clean/hub" ] && ok "  ... refused for the folder above, nothing made" || bad "  ... $(cat "$tmp/err")"
exits "install.sh: --service-user, ... with folders still to make" 1 su_init "$tmp/poison/clean/new/hub"
grep -qF "$tmp/poison can be written by others" "$tmp/err" && [ ! -e "$tmp/poison/clean/new" ] && ok "  ... refused, nothing made" || bad "  ... $(cat "$tmp/err")"
chmod 755 "$tmp/poison"
check "install.sh: --service-user, a clean tree up to /" su_init "$tmp/tree/hub"
[ -f "$tmp/tree/hub/record.db" ] && ok "  ... the data folder made" || bad "  ... $(find "$tmp/tree")"
check "install.sh: --service-user, a clean tree, folders still to make" su_init "$tmp/tree/x/y/hub"
[ -f "$tmp/tree/x/y/hub/record.db" ] && ok "  ... made" || bad "  ... $(find "$tmp/tree")"
check "install.sh: --service-user, a sticky folder further up" su_init "$tmp/sticky/a/hub"
[ -f "$tmp/sticky/a/hub/record.db" ] && ok "  ... is taken" || bad "  ... $(find "$tmp/sticky")"
exits "install.sh: --service-user, a sticky folder made in" 1 su_init "$tmp/sticky/hub"
grep -qF "$tmp/sticky can be written by others" "$tmp/err" && [ ! -e "$tmp/sticky/hub" ] && ok "  ... is refused" || bad "  ... $(cat "$tmp/err")"
chmod 755 "$tmp/sticky"
# A folder neither root's nor this user's: root alone can make one.
if [ "$(id -u)" = 0 ] && id nobody >/dev/null 2>&1; then
  mkdir -p "$tmp/nobodys"
  chown nobody "$tmp/nobodys"
  chmod 755 "$tmp/nobodys"
  exits "install.sh: a data folder in a folder root does not own" 1 su_init "$tmp/nobodys/hub"
  grep -qF "$tmp/nobodys is not root's own" "$tmp/err" && grep -qF "Make $tmp/nobodys/hub as svc first" "$tmp/err" && grep -qF -- "--data under a folder root owns" "$tmp/err" && [ ! -e "$tmp/nobodys/hub" ] \
    && ok "  ... refused, saying how: make it as svc, or a root-owned --data" || bad "  ... $(cat "$tmp/err")"
  q="$tmp/nobodys/it's hub"
  exits "install.sh: ... its path holding a '" 1 env PATH="$su_stubs:$PATH" HUB_DATA_Q="$q" "$bash_bin" "$tmp/hub_fn.sh" "$tmp/hub_fns.sh" "install_dir='$su_stubs'; hub_data=\"\$HUB_DATA_Q\"; workspace=W; owner=o; service_user=svc; hub_os=linux; hub_uid=0; hub_init"
  grep -qF "mkdir -m 700 -p $(printf %q "$q"))" "$tmp/err" && ok "  ... the mkdir to copy quoted with printf %q" || bad "  ... $(cat "$tmp/err")"
else
  echo "skip install.sh: a data folder in a folder root does not own (needs root and a nobody user)"
fi

# What a unit or plist set up before says, read back as it was given.
odd="$tmp/odd/a b%c\"d\\e&f<g>'h"
check "install.sh: a unit's data, address and user read back" "$bash_bin" "$tmp/hub_fn.sh" "$tmp/hub_fns.sh" "install_dir=/opt/p/bin; share=/nowhere; hub_data='$(printf '%s' "$odd" | sed "s/'/'\\\\''/g")'; clients='[::1]:7421'; service_user=svc; hub_os=linux; hub_uid=0; hub_unit='$tmp/said.service'; hub_put \"\$hub_unit\" hub_systemd_unit; hub_said PILL_HUB_DATA; hub_said PILL_HUB_CLIENTS; hub_said User"
[ "$(sed -n 1p "$tmp/out")" = "$odd" ] && [ "$(sed -n 2p "$tmp/out")" = "[::1]:7421" ] && [ "$(sed -n 3p "$tmp/out")" = svc ] && ok "  ... unescaped (\\ \" %)" || bad "  ... $(cat "$tmp/out")"
check "install.sh: a plist's data, address and user read back" "$bash_bin" "$tmp/hub_fn.sh" "$tmp/hub_fns.sh" "install_dir=/opt/p/bin; share=/nowhere; hub_data='$(printf '%s' "$odd" | sed "s/'/'\\\\''/g")'; clients=127.0.0.1:7422; service_user=svc; hub_os=macos; hub_uid=0; hub_unit='$tmp/said.plist'; hub_put \"\$hub_unit\" hub_launchd_plist; hub_said PILL_HUB_DATA; hub_said PILL_HUB_CLIENTS; hub_said User"
[ "$(sed -n 1p "$tmp/out")" = "$odd" ] && [ "$(sed -n 2p "$tmp/out")" = 127.0.0.1:7422 ] && [ "$(sed -n 3p "$tmp/out")" = svc ] && ok "  ... unescaped (& < > \" ')" || bad "  ... $(cat "$tmp/out")"
# A unit's PILL_HUB_DATA, read only when one line says it plainly.
sd_key() { # <key> <name> <the value read, or rc1 (says none), rc2 (not plain)> <the unit's lines, printf %b>
  local got rc=0
  rm -rf "$tmp/case.service.d"
  printf '%b\n' "$4" >"$tmp/case.service"
  got="$(hub_fn "hub_os=linux; hub_unit='$tmp/case.service'; hub_said $1" 2>&1)" || rc=$?
  case "$3" in
    rc1 | rc2) [ -z "$got" ] && [ "rc$rc" = "$3" ] && ok "install.sh: unit $2: not read ($3)" || bad "install.sh: unit $2: read [$got], rc $rc, not $3" ;;
    *) [ "$rc" = 0 ] && [ "$got" = "$3" ] && ok "install.sh: unit $2: $3" || bad "install.sh: unit $2: read [$got], rc $rc, not [$3]" ;;
  esac
}
sd_case() { sd_key PILL_HUB_DATA "$@"; }
sd_case "quoted" /srv/pill 'Environment="PILL_HUB_DATA=/srv/pill"'
sd_case "bare, %% as %" /srv/p%x 'Environment=PILL_HUB_DATA=/srv/p%%x'
sd_case "indented, among others, a comment aside" /d '[Service]\n  Environment="PILL_HUB_CLIENTS=127.0.0.1:1"\n# Environment="PILL_HUB_DATA=/no"\n\tEnvironment="PILL_HUB_DATA=/d"  '
sd_case "an escaped quote and backslash kept" '/srv/a" b\' 'Environment="PILL_HUB_DATA=/srv/a\\" b\\\\"'
sd_case "two variables in one quoted line" rc2 'Environment="PILL_HUB_DATA=/srv/pill" "PILL_HUB_CLIENTS=127.0.0.1:1"'
sd_case "set second on a line" rc2 'Environment="PILL_HUB_CLIENTS=127.0.0.1:1" "PILL_HUB_DATA=/x"'
sd_case "two bare variables in one line" rc2 'Environment=PILL_HUB_DATA=/x PILL_HUB_CLIENTS=127.0.0.1:1'
sd_case "an escaped backslash, then an unescaped quote" rc2 'Environment="PILL_HUB_DATA=/a\\\\"b"'
sd_case "its closing quote escaped" rc2 'Environment="PILL_HUB_DATA=/a\\"'
sd_case "a \\n escape" rc2 'Environment="PILL_HUB_DATA=/a\\nb"'
sd_case "a % specifier" rc2 'Environment="PILL_HUB_DATA=/home/%u/hub"'
sd_case "bare, with a space" rc2 'Environment=PILL_HUB_DATA=/a b'
sd_case "bare, with a quote" rc2 'Environment=PILL_HUB_DATA=/a"b'
sd_case "single-quoted" rc2 "Environment='PILL_HUB_DATA=/a'"
sd_case "empty" rc2 'Environment="PILL_HUB_DATA="'
sd_case "set twice" rc2 'Environment="PILL_HUB_DATA=/a"\nEnvironment="PILL_HUB_DATA=/b"'
sd_case "with an EnvironmentFile=" rc2 'Environment="PILL_HUB_DATA=/a"\nEnvironmentFile=/etc/pill-hub.env'
sd_case "then cleared (Environment=)" rc2 'Environment="PILL_HUB_DATA=/a"\nEnvironment='
sd_case "cut onto the next line" rc2 'Environment=\\\n  "PILL_HUB_DATA=/a"'
sd_case "not set" rc1 'Environment="PILL_HUB_CLIENTS=127.0.0.1:1"'
sd_case "spaced around =, alone" "/a b" ' Environment = "PILL_HUB_DATA=/a b" '
sd_case "a ; comment aside" /yes '; Environment="PILL_HUB_DATA=/no"\nEnvironment="PILL_HUB_DATA=/yes"'
sd_case "then set again as Environment = (spaced)" rc2 'Environment="PILL_HUB_DATA=/a"\nEnvironment = "PILL_HUB_DATA=/b"'
sd_case "with an EnvironmentFile = (spaced)" rc2 'Environment="PILL_HUB_DATA=/a"\nEnvironmentFile = -/etc/pill-hub.env'
sd_case "with an UnsetEnvironment= of it" rc2 'Environment="PILL_HUB_DATA=/a"\nUnsetEnvironment=PILL_HUB_DATA'
sd_case "with an UnsetEnvironment = of another (spaced)" /a 'Environment="PILL_HUB_DATA=/a"\n  UnsetEnvironment = PILL_HUB_CLIENTS'
sd_case "with an UnsetEnvironment= of it among others" rc2 'Environment="PILL_HUB_DATA=/a"\nUnsetEnvironment=FOO PILL_HUB_DATA BAR'
sd_case "with an UnsetEnvironment= of it as an assignment" rc2 'Environment="PILL_HUB_DATA=/a"\nUnsetEnvironment=PILL_HUB_DATA=/a'
sd_case "with an UnsetEnvironment= of one it only starts" /a 'Environment="PILL_HUB_DATA=/a"\nUnsetEnvironment=PILL_HUB_DATAX'
sd_case "with an empty UnsetEnvironment=" rc2 'Environment="PILL_HUB_DATA=/a"\nUnsetEnvironment='
sd_case "with an UnsetEnvironment= quoted" rc2 'Environment="PILL_HUB_DATA=/a"\nUnsetEnvironment="FOO"'
sd_case "with an UnsetEnvironment= of a specifier" rc2 'Environment="PILL_HUB_DATA=/a"\nUnsetEnvironment=%i'
sd_case "with an UnsetEnvironment= escaped" rc2 'Environment="PILL_HUB_DATA=/a"\nUnsetEnvironment=FOO\\x20BAR'
sd_key PILL_HUB_CLIENTS "PILL_HUB_CLIENTS, then an UnsetEnvironment= of it" rc2 'Environment="PILL_HUB_CLIENTS=127.0.0.1:1"\nUnsetEnvironment=PILL_HUB_CLIENTS'
sd_case "another key that only starts like UnsetEnvironment" /a 'Environment="PILL_HUB_DATA=/a"\nUnsetEnvironmentX=PILL_HUB_DATA'
sd_key User "User=" svc 'User=svc'
sd_key User "User = (indented, spaced)" svc '  User = svc'
sd_key User "no User=" rc1 'Environment="PILL_HUB_DATA=/a"'
sd_key User "User= twice" rc2 'User=a\nUser=b'
sd_key User "User= a specifier" rc2 'User=%i'
sd_key User "User= quoted" rc2 'User="svc"'
sd_key User "User= empty" rc2 'User=svc\nUser='
sd_key User "User= and an EnvironmentFile=" svc 'User=svc\nEnvironmentFile=/etc/pill-hub.env'
sd_key User "User= and an UnsetEnvironment=" svc 'User=svc\nUnsetEnvironment=PILL_HUB_DATA PILL_HUB_CLIENTS'
# The unit's drop-ins are read with it, in order.
dropin() { # <name> <key> <the value read, or rc2> <drop-in lines>
  local got rc=0
  printf 'Environment="PILL_HUB_DATA=/a"\nUser=svc\n' >"$tmp/case.service"
  rm -rf "$tmp/case.service.d"
  mkdir -p "$tmp/case.service.d"
  printf '[Service]\nEnvironment=PILL_HUB_REDPILL=1' >"$tmp/case.service.d/10-redpill.conf"
  if [ -n "$4" ]; then printf '[Service]\n%b\n' "$4" >"$tmp/case.service.d/override.conf"; fi
  got="$(hub_fn "hub_os=linux; hub_unit='$tmp/case.service'; hub_said $2" 2>&1)" || rc=$?
  if [ "$3" = rc2 ]; then [ "$rc" = 2 ] && [ -z "$got" ] && ok "install.sh: $1: not read (rc2)" || bad "install.sh: $1: read [$got], rc $rc"
  else [ "$rc" = 0 ] && [ "$got" = "$3" ] && ok "install.sh: $1: $3" || bad "install.sh: $1: read [$got], rc $rc, not [$3]"; fi
}
dropin "a drop-in setting something else (no newline at its end)" PILL_HUB_DATA /a ""
dropin "... and User= read past it" User svc ""
dropin "a drop-in setting PILL_HUB_DATA" PILL_HUB_DATA rc2 'Environment="PILL_HUB_DATA=/b"'
dropin "a drop-in with an EnvironmentFile=" PILL_HUB_DATA rc2 'EnvironmentFile=/etc/pill-hub.env'
dropin "a drop-in with an UnsetEnvironment= of PILL_HUB_DATA" PILL_HUB_DATA rc2 'UnsetEnvironment=PILL_HUB_DATA'
dropin "a drop-in with an UnsetEnvironment= of PILL_HUB_CLIENTS" PILL_HUB_CLIENTS rc2 'UnsetEnvironment=PILL_HUB_CLIENTS'
dropin "... and User= read past it" User svc 'UnsetEnvironment=PILL_HUB_DATA PILL_HUB_CLIENTS'
dropin "a drop-in setting User=" User rc2 'User=other'
dropin "a drop-in saying the unit's User= again" User svc 'User=svc'
printf 'Environment="PILL_HUB_DATA=/a"\n' >"$tmp/case.service"
printf '[Service]\nUser=svc\n' >"$tmp/case.service.d/override.conf"
check "install.sh: a drop-in's User=, the unit naming none" hub_fn "hub_os=linux; hub_unit='$tmp/case.service'; hub_said User"
[ "$(cat "$tmp/out")" = svc ] && ok "  ... read back: svc" || bad "  ... $(cat "$tmp/out")"
# A drop-in (or the unit) that cannot be read: nothing read back, never
# the unit's value alone (pipefail no longer hides the failed read).
printf 'Environment="PILL_HUB_DATA=/a"\nEnvironment="PILL_HUB_CLIENTS=127.0.0.1:1"\nUser=svc\n' >"$tmp/case.service"
rm -f "$tmp/case.service.d/override.conf"
unread() { # <name> <PATH>: hub_said reads nothing (rc 2, no output) of all three
  local k got rc all=1 seen=""
  for k in PILL_HUB_DATA PILL_HUB_CLIENTS User; do
    rc=0
    got="$(env PATH="$2" "$bash_bin" "$tmp/hub_fn.sh" "$tmp/hub_fns.sh" "hub_os=linux; hub_unit='$tmp/case.service'; hub_said $k" 2>"$tmp/err")" || rc=$?
    { [ "$rc" = 2 ] && [ -z "$got" ]; } || { all=0; seen="$seen $k: rc $rc [$got];"; }
  done
  if [ "$all" = 1 ]; then ok "install.sh: $1: not read (rc 2)"; else bad "install.sh: $1:$seen"; fi
}
unread "a drop-in cat cannot read, the unit plain" "$fc:$PATH"
check "install.sh: ... the same unit, its drop-in read" hub_fn "hub_os=linux; hub_unit='$tmp/case.service'; hub_said PILL_HUB_DATA; hub_said PILL_HUB_CLIENTS; hub_said User"
[ "$(tr '\n' ' ' <"$tmp/out")" = "/a 127.0.0.1:1 svc " ] && ok "  ... read back when it can be read" || bad "  ... $(cat "$tmp/out")"
exits "install.sh: --hub, a drop-in cat cannot read" 1 env PATH="$fc:$PATH" HOME="$tmp/probe-home" "$bash_bin" "$tmp/hub_fn.sh" "$tmp/hub_fns.sh" "uname() { echo Linux; }; hub=1; hub_data=; clients=; service_user=; install_dir=/b; workspace=w; owner=o; hub_where() { hub_unit='$tmp/case.service'; }; hub_check"
grep -qF "could not read the drop-ins in $tmp/case.service.d, which apply over the unit --hub writes" "$tmp/err" && [ "$(wc -l <"$tmp/err" | tr -d ' ')" = 1 ] && ! grep -qF -- '--data <its folder>' "$tmp/err" \
  && ok "  ... one refusal, naming the drop-ins at once (no option could help)" || bad "  ... $(cat "$tmp/err")"
if [ "$(id -u)" != 0 ]; then
  chmod 000 "$tmp/case.service.d"
  unread "a drop-ins folder that cannot be read" "$PATH"
  chmod 755 "$tmp/case.service.d"
  chmod 000 "$tmp/case.service.d/10-redpill.conf"
  unread "a drop-in that cannot be read" "$PATH"
  chmod 644 "$tmp/case.service.d/10-redpill.conf"
  chmod 000 "$tmp/case.service"
  unread "a unit that cannot be read" "$PATH"
  chmod 644 "$tmp/case.service"
else
  echo "skip install.sh: unreadable unit, drop-in and drop-ins folder by mode (root reads them all; the failing cat covers it)"
fi
rm -rf "$tmp/case.service.d"
# Spaced, set twice in the unit, an unreadable address or user: --hub stops
# and asks for the option; --uninstall-hub still goes on.
hc() { # <hub: 1 or 0> <the unit's lines>: hub_check on Linux, as this user
  printf '%b\n' "$2" >"$tmp/case.service"
  env HOME="$tmp/probe-home" "$bash_bin" "$tmp/hub_fn.sh" "$tmp/hub_fns.sh" "uname() { echo Linux; }; hub=$1; hub_data=; clients=; service_user=; install_dir=/b; workspace=w; owner=o; hub_where() { hub_unit='$tmp/case.service'; }; hub_check; echo \"data=\$hub_data clients=\$clients prev=\$hub_prev_clients user=\$service_user\""
}
exits "install.sh: --hub, a unit whose address is set twice" 1 hc 1 'Environment="PILL_HUB_DATA=/a"\nEnvironment="PILL_HUB_CLIENTS=127.0.0.1:1"\nEnvironment = "PILL_HUB_CLIENTS=0.0.0.0:9"'
grep -qF -- 'could not read PILL_HUB_CLIENTS plainly' "$tmp/err" && grep -qF -- '--clients <host:port>' "$tmp/err" && ok "  ... refused, asking for --clients" || bad "  ... $(cat "$tmp/err")"
exits "install.sh: --hub, a unit whose User= is set twice" 1 hc 1 'Environment="PILL_HUB_DATA=/a"\nUser=a\n  User = b'
grep -qF -- 'pass --service-user <user>' "$tmp/err" && ok "  ... refused, asking for --service-user" || bad "  ... $(cat "$tmp/err")"
check "install.sh: --uninstall-hub, a spaced, indented User =" hc 0 'Environment="PILL_HUB_DATA=/a"\n  User = svc'
[ "$(tail -n 1 "$tmp/out")" = "data=/a clients=127.0.0.1:7420 prev= user=svc" ] && ok "  ... read back: svc; no address named, none taken as before" || bad "  ... $(cat "$tmp/out")"
check "install.sh: --uninstall-hub, a relative PILL_HUB_DATA" hc 0 'Environment=PILL_HUB_DATA=rel/hub'
[ "$(tail -n 1 "$tmp/out")" = "data= clients=127.0.0.1:7420 prev= user=" ] && ok "  ... not refused, and not named" || bad "  ... $(cat "$tmp/out")"
exits "install.sh: --hub, a relative PILL_HUB_DATA" 1 hc 1 'Environment=PILL_HUB_DATA=rel/hub'
grep -qF 'must be an absolute path' "$tmp/err" && ok "  ... refused" || bad "  ... $(cat "$tmp/err")"
# The unit the cause, its drop-ins not: the unit's refusal, as before.
mkdir -p "$tmp/case.service.d"
printf '[Service]\nEnvironment=PILL_HUB_REDPILL=1\n' >"$tmp/case.service.d/10-redpill.conf"
exits "install.sh: --hub, a unit whose address is set twice, a drop-in setting something else" 1 hc 1 'Environment="PILL_HUB_DATA=/a"\nEnvironment="PILL_HUB_CLIENTS=127.0.0.1:1"\nEnvironment = "PILL_HUB_CLIENTS=0.0.0.0:9"'
grep -qF "could not read PILL_HUB_CLIENTS plainly from $tmp/case.service and its drop-ins in $tmp/case.service.d, set up before: pass --clients <host:port>" "$tmp/err" && ! grep -qF 'the drop-ins in' "$tmp/err" \
  && ok "  ... refused, asking for --clients" || bad "  ... $(cat "$tmp/err")"
printf '[Service]\nUser=svc\n' >"$tmp/case.service.d/override.conf"
exits "install.sh: --hub, a unit whose User= is set twice, a drop-in naming User=svc" 1 hc 1 'Environment="PILL_HUB_DATA=/a"\nUser=a\n  User = b'
grep -qF 'pass --service-user <user>' "$tmp/err" && ! grep -qF 'the drop-ins in' "$tmp/err" && ok "  ... refused, asking for --service-user (the drop-in held to what is given)" || bad "  ... $(cat "$tmp/err")"
rm -rf "$tmp/case.service.d"
# The drop-ins alone, as root: whatever --data, --clients and --service-user
# say, one that sets the data folder, address or another user overrides the
# unit --hub writes, unit or no unit, and is refused; --uninstall-hub goes on.
hd() { # <hub: 1 or 0> <options set> <the drop-in's lines, printf %b> [no-unit]: hub_check on Linux as root
  rm -rf "$tmp/dd.service.d"
  if [ "${4:-}" = no-unit ]; then rm -f "$tmp/dd.service"
  else printf '[Service]\nUser=svc\nEnvironment="PILL_HUB_DATA=/a"\nEnvironment="PILL_HUB_CLIENTS=127.0.0.1:1"\n' >"$tmp/dd.service"; fi
  mkdir -p "$tmp/dd.service.d"
  printf '[Service]\n%b\n' "$3" >"$tmp/dd.service.d/override.conf"
  env HOME="$tmp/probe-home" "$bash_bin" "$tmp/hub_fn.sh" "$tmp/hub_fns.sh" "uname() { echo Linux; }; id() { [ \"\$1\" != -u ] || echo 0; }; hub=$1; hub_data=; clients=; service_user=; install_dir=/b; workspace=w; owner=o; $2; hub_where() { hub_unit='$tmp/dd.service'; }; hub_check; echo \"data=\$hub_data clients=\$clients user=\$service_user\""
}
dd="$tmp/dd.service.d"
all="hub_data=/x; clients=127.0.0.1:7420; service_user=svc"
hd_refused() { # <name> <what the refusal names> <1: "(or may: ...)" after it, 2: within it, 0: not> <options set> <the drop-in's lines> [no-unit]
  local said="$2"
  if [ "$3" = 1 ]; then said="$said $may_said"; fi
  exits "install.sh: --hub, $1" 1 hd 1 "$4" "$5" "${6:-}"
  grep -qF "the drop-ins in $dd set $said, which would override" "$tmp/err" && [ "$(wc -l <"$tmp/err" | tr -d ' ')" = 1 ] && grep -qF 'systemctl edit pill-hub.service' "$tmp/err" \
    && { [ "$3" != 0 ] || ! grep -qF '(or may' "$tmp/err"; } && [ "$(grep -o '(or may' "$tmp/err" | wc -l | tr -d ' ')" -le 1 ] && ok "  ... refused in one line, naming $said" || bad "  ... $(cat "$tmp/err")"
}
hd_refused "--data --clients --service-user given, a drop-in setting PILL_HUB_DATA" PILL_HUB_DATA 0 "$all" 'Environment="PILL_HUB_DATA=/elsewhere"'
hd_refused "... a drop-in setting PILL_HUB_CLIENTS (bare)" PILL_HUB_CLIENTS 0 "$all" 'Environment=PILL_HUB_CLIENTS=0.0.0.0:9'
hd_refused "... a drop-in with an EnvironmentFile=" "PILL_HUB_DATA, PILL_HUB_CLIENTS" 1 "$all" 'EnvironmentFile=-/etc/pill-hub.env'
hd_refused "... a drop-in clearing Environment=" "PILL_HUB_DATA, PILL_HUB_CLIENTS" 1 "$all" 'Environment='
hd_refused "... a drop-in naming another User=" "User=other (not svc)" 0 "$all" 'User=other'
hd_refused "--service-user other, a drop-in saying the unit's User=svc" "User=svc (not other)" 0 "hub_data=/x; clients=127.0.0.1:7420; service_user=other" 'User=svc'
hd_refused "... a drop-in whose User= is not plain" "the user it runs as (by a User= not plain, or more than one)" 0 "$all" 'User=%i'
hd_refused "... a drop-in naming two users" "the user it runs as (by a User= not plain, or more than one)" 0 "$all" 'User=a\nUser=b'
hd_refused "... a drop-in setting PILL_HUB_DATA and another User=" "PILL_HUB_DATA, User=other (not svc)" 0 "$all" 'Environment="PILL_HUB_DATA=/e"\nUser=other'
hd_refused "... a drop-in with an UnsetEnvironment= of PILL_HUB_DATA" "PILL_HUB_DATA" 1 "$all" 'UnsetEnvironment=PILL_HUB_DATA'
hd_refused "... a drop-in with an UnsetEnvironment = of PILL_HUB_CLIENTS (spaced)" "PILL_HUB_CLIENTS" 1 "$all" 'UnsetEnvironment = PILL_HUB_CLIENTS'
hd_refused "... a drop-in with an empty UnsetEnvironment=" "PILL_HUB_DATA, PILL_HUB_CLIENTS" 1 "$all" 'UnsetEnvironment='
# More than one named: what may set a variable follows the ones it is
# about, never a User= said plainly (nor the user it runs as, said not so).
hd_refused "... a drop-in with an EnvironmentFile= and another User=" "PILL_HUB_DATA, PILL_HUB_CLIENTS $may_said, User=other (not svc)" 2 "$all" 'EnvironmentFile=-/etc/pill-hub.env\nUser=other'
hd_refused "... a drop-in unsetting PILL_HUB_DATA, setting PILL_HUB_CLIENTS" "PILL_HUB_DATA $may_said, PILL_HUB_CLIENTS, User=other (not svc)" 2 "$all" 'UnsetEnvironment=PILL_HUB_DATA\nEnvironment=PILL_HUB_CLIENTS=0.0.0.0:9\nUser=other'
hd_refused "... a drop-in setting PILL_HUB_DATA, unsetting PILL_HUB_CLIENTS" "PILL_HUB_DATA, PILL_HUB_CLIENTS" 1 "$all" 'Environment="PILL_HUB_DATA=/e"\nUnsetEnvironment=PILL_HUB_CLIENTS'
hd_refused "... a drop-in setting PILL_HUB_DATA, its User= not plain" "PILL_HUB_DATA, the user it runs as (by a User= not plain, or more than one)" 0 "$all" 'Environment="PILL_HUB_DATA=/e"\nUser=%i'
# A bare --hub, its unit plain: the drop-in that is the cause named at
# once, held to the unit's own User=.
hd_refused "a bare --hub, a drop-in setting PILL_HUB_DATA" PILL_HUB_DATA 0 ":" 'Environment="PILL_HUB_DATA=/elsewhere"'
hd_refused "a bare --hub, a drop-in naming another User=" "User=other (not svc)" 0 ":" 'User=other'
hd_refused "a bare --hub, a drop-in with an UnsetEnvironment= of PILL_HUB_DATA" "PILL_HUB_DATA" 1 ":" 'UnsetEnvironment=PILL_HUB_DATA'
hd_refused "a bare --hub, a drop-in with an UnsetEnvironment= of PILL_HUB_CLIENTS" "PILL_HUB_CLIENTS" 1 ":" 'UnsetEnvironment=PILL_HUB_CLIENTS'
check "install.sh: a bare --hub, a drop-in with an UnsetEnvironment= of another variable" hd 1 ":" 'UnsetEnvironment=PILL_HUB_REDPILL'
[ "$(tail -n 1 "$tmp/out")" = "data=/a clients=127.0.0.1:1 user=svc" ] && ok "  ... taken, the unit read back" || bad "  ... $(cat "$tmp/out" "$tmp/err")"
check "install.sh: --hub, all given, a drop-in saying the same User=svc" hd 1 "$all" 'User=svc'
[ "$(tail -n 1 "$tmp/out")" = "data=/x clients=127.0.0.1:7420 user=svc" ] && ok "  ... taken" || bad "  ... $(cat "$tmp/out" "$tmp/err")"
check "install.sh: --hub, all given, a drop-in setting something else" hd 1 "$all" 'Environment=PILL_HUB_REDPILL=1\nLimitNOFILE=4096'
[ "$(tail -n 1 "$tmp/out")" = "data=/x clients=127.0.0.1:7420 user=svc" ] && ok "  ... taken" || bad "  ... $(cat "$tmp/out" "$tmp/err")"
# A unit that cannot be read and a drop-in naming User=svc: the unit is
# never taken as naming no user (so the drop-in is not blamed); --data,
# --clients and --service-user are asked for, as for any unit not read.
unit_unread() { # <name>: the refusal hd left
  grep -qF "could not read PILL_HUB_DATA plainly from $tmp/dd.service and its drop-ins in $dd, set up before, nor PILL_HUB_CLIENTS, nor the user it runs as:" "$tmp/err" \
    && grep -qF -- 'pass --data <its folder> --clients <host:port> --service-user <user>' "$tmp/err" && ! grep -qF 'the drop-ins in' "$tmp/err" && [ "$(wc -l <"$tmp/err" | tr -d ' ')" = 1 ] \
    && ok "  ... $1" || bad "  ... $(cat "$tmp/err")"
}
fcu="$tmp/failcat-unit"
mkdir -p "$fcu"
printf '#!/bin/sh\ncase "$1" in *.service) echo "cat: $1: Permission denied" >&2; exit 1 ;; esac\nexec %s "$@"\n' "$(command -v cat)" >"$fcu/cat"
chmod 755 "$fcu/cat"
PATH="$fcu:$PATH" exits "install.sh: a bare --hub, a unit cat cannot read, a drop-in naming User=svc" 1 hd 1 ":" 'User=svc'
unit_unread "asks for all three, the drop-in not blamed"
PATH="$fcu:$PATH" exits "install.sh: a bare --hub, a unit cat cannot read, a drop-in naming User=other" 1 hd 1 ":" 'User=other'
unit_unread "asks for all three (what it is held to is not known)"
if [ "$(id -u)" != 0 ]; then
  # Unreadable by mode: a redirect from it fails as a unit naming no user did.
  hd_unreadable() { rm -rf "$dd"; mkdir -p "$dd"; printf '[Service]\nUser=svc\n' >"$dd/override.conf"
    printf '[Service]\nUser=svc\n' >"$tmp/dd.service"; chmod 000 "$tmp/dd.service"
    env HOME="$tmp/probe-home" "$bash_bin" "$tmp/hub_fn.sh" "$tmp/hub_fns.sh" "uname() { echo Linux; }; id() { [ \"\$1\" != -u ] || echo 0; }; hub=1; hub_data=; clients=; service_user=; install_dir=/b; workspace=w; owner=o; hub_where() { hub_unit='$tmp/dd.service'; }; hub_check"
    local rc=$?; chmod 644 "$tmp/dd.service"; return "$rc"; }
  exits "install.sh: a bare --hub, a unit that cannot be read (mode 000), a drop-in naming User=svc" 1 hd_unreadable
  unit_unread "asks for all three, the drop-in not blamed"
else
  echo "skip install.sh: a unit unreadable by mode (root reads it; the failing cat covers it)"
fi
PATH="$fc:$PATH" exits "install.sh: --hub, all given, a drop-in cat cannot read" 1 hd 1 "$all" 'Environment=PILL_HUB_REDPILL=1'
grep -qF "could not read the drop-ins in $dd" "$tmp/err" && [ "$(wc -l <"$tmp/err" | tr -d ' ')" = 1 ] && ok "  ... refused, naming them" || bad "  ... $(cat "$tmp/err")"
hd_refused "no unit, a bare --hub, a drop-in left behind naming User=svc" "User=svc" 0 ":" 'User=svc' no-unit
hd_refused "no unit, a bare --hub, a drop-in left behind setting PILL_HUB_DATA" "PILL_HUB_DATA" 0 ":" 'Environment="PILL_HUB_DATA=/old"' no-unit
check "install.sh: --hub --service-user svc, no unit, a drop-in left behind naming User=svc" hd 1 "service_user=svc" 'User=svc' no-unit
[ "$(tail -n 1 "$tmp/out")" = "data=/var/lib/pill-hub clients=127.0.0.1:7420 user=svc" ] && ok "  ... taken" || bad "  ... $(cat "$tmp/out" "$tmp/err")"
check "install.sh: --uninstall-hub, a drop-in setting PILL_HUB_DATA and another User=" hd 0 ":" 'Environment="PILL_HUB_DATA=/e"\nUser=other'
[ "$(tail -n 1 "$tmp/out")" = "data= clients=127.0.0.1:1 user=" ] && ok "  ... not refused (the service is removed all the same)" || bad "  ... $(cat "$tmp/out" "$tmp/err")"
check "install.sh: --uninstall-hub, a drop-in with an UnsetEnvironment=" hd 0 ":" 'UnsetEnvironment=PILL_HUB_DATA'
[ "$(tail -n 1 "$tmp/out")" = "data= clients=127.0.0.1:1 user=svc" ] && ok "  ... no data folder named, the address and User= read back still" || bad "  ... $(cat "$tmp/out" "$tmp/err")"
rm -rf "$dd" "$tmp/dd.service"
printf '<plist>\n<dict>\n  <key>PILL_HUB_CLIENTS</key>\n  <string>127.0.0.1:1</string>\n</dict>\n</plist>\n' >"$tmp/case.plist"
exits "install.sh: a plist with no PILL_HUB_DATA" 1 hub_fn "hub_os=macos; hub_unit='$tmp/case.plist'; hub_said PILL_HUB_DATA"
[ ! -s "$tmp/out" ] && ok "  ... is read as nothing (exit 1)" || bad "  ... read $(cat "$tmp/out")"
printf '<plist>\n<dict>\n\t<key>UserName</key>\n\t<string>svc</string>\n\t<key>EnvironmentVariables</key>\n\t<dict>\n\t\t<key>PILL_HUB_DATA</key> \n\t\t<string>/a &amp; b</string>\t\n\t</dict>\n</dict>\n</plist>\n' >"$tmp/case.plist"
check "install.sh: a tab-indented plist" hub_fn "hub_os=macos; hub_unit='$tmp/case.plist'; hub_said PILL_HUB_DATA; hub_said User"
[ "$(sed -n 1p "$tmp/out")" = "/a & b" ] && [ "$(sed -n 2p "$tmp/out")" = svc ] && ok "  ... read back: its data folder and user" || bad "  ... $(cat "$tmp/out")"
# A plist that is binary (defaults write leaves one so), on one line, or
# not plain: written out as XML by plutil where it is (macOS), never parsed
# raw. Without plutil (np: the tools hub_said uses, and no plutil, even on
# macOS) only an XML plist with a key or value a line is read.
np="$tmp/no-plutil"
mkdir -p "$np"
ln -s "$bash_bin" "$np/bash"
for c in sed grep head cat tr cmp id; do ln -s "$(command -v "$c")" "$np/$c"; done
said3() { # <name> <PATH> <plist> <want: "data|clients|user", or rc2 for all three>
  local k got rc want i=0 all=1 seen=""
  for k in PILL_HUB_DATA PILL_HUB_CLIENTS User; do
    i=$((i + 1))
    rc=0
    got="$(env PATH="$2" "$bash_bin" "$tmp/hub_fn.sh" "$tmp/hub_fns.sh" "hub_os=macos; hub_unit='$3'; hub_said $k" 2>"$tmp/err")" || rc=$?
    if [ "$4" = rc2 ]; then
      { [ "$rc" = 2 ] && [ -z "$got" ] && [ ! -s "$tmp/err" ]; } || { all=0; seen="$seen $k: rc $rc [$got] $(cat "$tmp/err");"; }
    else
      want="$(printf '%s\n' "$4" | cut -d'|' -f"$i")"
      { [ "$rc" = 0 ] && [ "$got" = "$want" ]; } || { all=0; seen="$seen $k: rc $rc [$got], not [$want];"; }
    fi
  done
  if [ "$all" = 1 ]; then ok "install.sh: $1"; else bad "install.sh: $1:$seen"; fi
}
xdata="/Library/A&B <x> \"q\" 'y'"
hub_fn "$xvars; hub_launchd_plist" >"$tmp/ref.plist"
printf 'bplist00\000\001\002\003<key>PILL_HUB_DATA</key>\n<string>/x</string>\n' >"$tmp/bin.plist"
said3 "a binary plist, no plutil: data, address and user not read (rc 2), no warning" "$np" "$tmp/bin.plist" rc2
cp "$tmp/ref.plist" "$tmp/bin.plist.xml"
said3 "a binary plist, plutil there: read back through it" "$ps:$np" "$tmp/bin.plist" "$xdata|127.0.0.1:7420|svc"
tr -d '\n' <"$tmp/ref.plist" >"$tmp/one.plist"
said3 "a plist on one line, no plutil: not read (rc 2)" "$np" "$tmp/one.plist" rc2
cp "$tmp/ref.plist" "$tmp/one.plist.xml"
said3 "a plist on one line, plutil there: read back through it" "$ps:$np" "$tmp/one.plist" "$xdata|127.0.0.1:7420|svc"
said3 "a plist plutil cannot read (corrupt): not read (rc 2)" "$ps:$np" "$tmp/ref.plist" rc2
printf 'PILL_HUB_DATA=/x\n' >"$tmp/text.plist"
said3 "a file that is no plist, no plutil: not read (rc 2)" "$np" "$tmp/text.plist" rc2
printf '<?xml version="1.0"?>\n<plist version="1.0">\n<dict>\n\000\n</dict>\n</plist>\n' >"$tmp/nul.plist"
said3 "an XML plist holding a NUL byte, no plutil: not read (rc 2)" "$np" "$tmp/nul.plist" rc2
said3 "a rendered plist, no plutil: read back" "$np" "$tmp/ref.plist" "$xdata|127.0.0.1:7420|svc"
if [ "$(id -u)" != 0 ]; then
  cp "$tmp/ref.plist" "$tmp/unreadable.plist"
  chmod 000 "$tmp/unreadable.plist"
  said3 "an unreadable plist, no plutil: not read (rc 2)" "$np" "$tmp/unreadable.plist" rc2
  rm -f "$tmp/unreadable.plist"
fi
if command -v plutil >/dev/null 2>&1; then
  cp "$tmp/ref.plist" "$tmp/real-bin.plist"
  check "install.sh: plutil -convert binary1 a rendered plist" plutil -convert binary1 "$tmp/real-bin.plist"
  [ "$(LC_ALL=C head -c 6 "$tmp/real-bin.plist")" = bplist ] && ok "  ... it is binary" || bad "  ... not binary"
  said3 "a real binary plist: read back through plutil" "$PATH" "$tmp/real-bin.plist" "$xdata|127.0.0.1:7420|svc"
  said3 "a real binary plist, no plutil: not read (rc 2)" "$np" "$tmp/real-bin.plist" rc2
  said3 "a real plist on one line: read back through plutil" "$PATH" "$tmp/one.plist" "$xdata|127.0.0.1:7420|svc"
else
  echo "skip install.sh: a real binary or one-line plist read through plutil (no plutil: not macOS)"
fi
plain_key() { # <name> <key> <the plist's dict lines, printf %b>: not plain, rc 2 (no plutil)
  local got rc=0
  printf '<?xml version="1.0" encoding="UTF-8"?>\n<plist version="1.0">\n<dict>\n%b\n</dict>\n</plist>\n' "$3" >"$tmp/key.plist"
  got="$(env PATH="$np" "$bash_bin" "$tmp/hub_fn.sh" "$tmp/hub_fns.sh" "hub_os=macos; hub_unit='$tmp/key.plist'; hub_said $2" 2>&1)" || rc=$?
  [ "$rc" = 2 ] && [ -z "$got" ] && ok "install.sh: plist $1: not read (rc 2)" || bad "install.sh: plist $1: read [$got], rc $rc, not rc 2"
}
plain_key "<string/> for UserName" User '\t<key>UserName</key>\n\t<string/>'
plain_key "an empty <string></string>" User '\t<key>UserName</key>\n\t<string></string>'
plain_key "an <integer> for UserName" User '\t<key>UserName</key>\n\t<integer>1</integer>'
plain_key "UserName twice" User '\t<key>UserName</key>\n\t<string>a</string>\n\t<key>UserName</key>\n\t<string>b</string>'
plain_key "PILL_HUB_DATA twice, the same" PILL_HUB_DATA '\t<key>PILL_HUB_DATA</key>\n\t<string>/a</string>\n\t<key>PILL_HUB_DATA</key>\n\t<string>/a</string>'
plain_key "a key and string on one line" PILL_HUB_DATA '\t<key>PILL_HUB_DATA</key><string>/a</string>'
plain_key "a string cut over two lines" PILL_HUB_DATA '\t<key>PILL_HUB_DATA</key>\n\t<string>/a\nb</string>'
plain_key "two strings on the line after" PILL_HUB_DATA '\t<key>PILL_HUB_DATA</key>\n\t<string>/a</string><string>/b</string>'
plain_key "an entity split by another (&am&lt;p;)" PILL_HUB_DATA '\t<key>PILL_HUB_DATA</key>\n\t<string>/a&am&lt;p;b</string>'
plain_key "a numeric entity" PILL_HUB_DATA '\t<key>PILL_HUB_DATA</key>\n\t<string>/a&#38;b</string>'
plain_key "CDATA" PILL_HUB_DATA '\t<key>PILL_HUB_DATA</key>\n\t<string><![CDATA[/a]]></string>'
plain_key "the key in a comment, no string after" PILL_HUB_DATA '\t<!-- <key>PILL_HUB_DATA</key> -->\n\t<key>PILL_HUB_CLIENTS</key>\n\t<string>127.0.0.1:1</string>'
# --hub on such a plist: what it needs asked for in one refusal, never a
# UserName dropped silently.
hcm() { # <plist> <options set>: hub_check as root on macOS, no plutil
  env PATH="$np" HOME="$tmp/probe-home" "$bash_bin" "$tmp/hub_fn.sh" "$tmp/hub_fns.sh" "uname() { echo Darwin; }; id() { echo 0; }; hub=1; hub_data=; clients=; service_user=; install_dir=/b; workspace=w; owner=o; $2; hub_where() { hub_unit='$1'; }; hub_check"
}
exits "install.sh: --hub, a binary plist, no plutil" 1 hcm "$tmp/bin.plist" ":"
grep -qF "could not read PILL_HUB_DATA plainly from $tmp/bin.plist, set up before, nor PILL_HUB_CLIENTS, nor the user it runs as:" "$tmp/err" && grep -qF -- 'pass --data <its folder> --clients <host:port> --service-user <user>' "$tmp/err" && [ "$(wc -l <"$tmp/err" | tr -d ' ')" = 1 ] \
  && ok "  ... one refusal, asking for --data, --clients and --service-user" || bad "  ... $(cat "$tmp/err")"
exits "install.sh: --hub --data /x, a binary plist, no plutil" 1 hcm "$tmp/bin.plist" "hub_data=/x"
grep -qF "could not read PILL_HUB_CLIENTS plainly from $tmp/bin.plist, set up before, nor the user it runs as:" "$tmp/err" && grep -qF -- 'pass --clients <host:port> --service-user <user>' "$tmp/err" && ! grep -qF -- '--data' "$tmp/err" \
  && ok "  ... refused, asking for --clients and --service-user (UserName never dropped)" || bad "  ... $(cat "$tmp/err")"
exits "install.sh: --hub --data /x --clients, a binary plist, no plutil" 1 hcm "$tmp/bin.plist" "hub_data=/x; clients=127.0.0.1:7420"
grep -qF "could not read the user it runs as plainly from $tmp/bin.plist, set up before: pass --service-user <user>" "$tmp/err" && ok "  ... refused, asking for --service-user" || bad "  ... $(cat "$tmp/err")"
# Is --clients ($2) a move from what the service was set up on ($1, none
# for the default)? The free-port check runs on a running hub only then.
mv_case() { # <before, empty when it named none> <--clients> <0: a move, 1: none>
  exits "install.sh: $2 after ${1:-a unit naming no address} is $([ "$3" = 0 ] && echo a move || echo no move)" "$3" hub_fn "hub_prev_clients='$1'; clients='$2'; hub_moved"
}
mv_case 127.0.0.1:7420 127.0.0.1:07420 1
mv_case 127.0.0.1:7420 0.0.0.0:7420 1
mv_case 127.0.0.1:7420 localhost:7420 1
mv_case "[::1]:7421" "[::]:7421" 1
mv_case 127.0.0.1:7420 127.0.0.1:8080 0
mv_case 127.0.0.1:7420 "[::1]:7420" 0
mv_case 127.0.0.1:7420 127.0.0.1:7421 0
mv_case "" 127.0.0.1:7420 0

# The release a hub's /healthz version names (release::release_version).
for pair in "9.9.9 9.9.9-1a2b3c4d5e6f 9.9.9" "9.9.9 9.9.9+1a2b3c4d5e6f 9.9.9" "9.9.9 9.9.9-1a2b3c4d5e6f0123 9.9.9" "9.9.9 9.9.9 9.9.9" \
  "9.9.9 9.9.9-rc.1+1a2b3c4d5e6f 9.9.9-rc.1" "9.9.9-rc.1 9.9.9-rc.1+1a2b3c4d5e6f 9.9.9-rc.1" "9.9.9 9.9.9-1a2b3c4 9.9.9-1a2b3c4" \
  "9.9.9 9.9.9-1A2B3C4D5E6F 9.9.9-1A2B3C4D5E6F" "9.9.9 9.9.8-1a2b3c4d5e6f 9.9.8" "9.9.9-redpill.1 9.9.9-redpill.1+1a2b3c4d5e6f 9.9.9-redpill.1"; do
  set -- $pair
  check "install.sh: /healthz version $2 (installing $1)" "$bash_bin" "$tmp/hub_fn.sh" "$tmp/hub_fns.sh" "version=$1; hub_release_of $2"
  [ "$(cat "$tmp/out")" = "$3" ] && ok "  ... names $3" || bad "  ... names $(cat "$tmp/out"), not $3"
done
hz="$tmp/hz-stubs"
mkdir -p "$hz"
printf '#!/bin/sh\ncat "%s/hz.body"\n' "$tmp" >"$hz/curl"
chmod 755 "$hz/curl"
hz() { # <installing> <body>: does hub_healthy take it?
  printf '%s' "$2" >"$tmp/hz.body"
  env PATH="$hz:$PATH" "$bash_bin" "$tmp/hub_fn.sh" "$tmp/hub_fns.sh" "version=$1; hub_probe=127.0.0.1:1; hub_healthy"
}
exits "install.sh: healthy, 9.9.9-<commit> for 9.9.9" 0 hz 9.9.9 '{"ok":true,"phase":"healthy","phase_elapsed_ms":1,"version":"9.9.9-1a2b3c4d5e6f","app_version":"0.0.1+x"}'
exits "install.sh: healthy, 9.9.9+<commit> for 9.9.9" 0 hz 9.9.9 '{"ok":true,"phase":"healthy","version":"9.9.9+1a2b3c4d5e6f","app_version":null}'
exits "install.sh: healthy, 9.9.9-rc.1+<commit> for 9.9.9-rc.1" 0 hz 9.9.9-rc.1 '{"ok":true,"phase":"healthy","version":"9.9.9-rc.1+1a2b3c4d5e6f"}'
exits "install.sh: healthy, 9.9.9-rc.1+<commit> for 9.9.9 is refused" 1 hz 9.9.9 '{"ok":true,"phase":"healthy","version":"9.9.9-rc.1+1a2b3c4d5e6f"}'
exits "install.sh: healthy, 9.9.8-<commit> for 9.9.9 is refused" 1 hz 9.9.9 '{"ok":true,"phase":"healthy","version":"9.9.8-1a2b3c4d5e6f"}'
exits "install.sh: app_version alone matching is refused" 1 hz 9.9.9 '{"ok":true,"phase":"healthy","version":"9.9.8-1a2b3c4d5e6f","app_version":"9.9.9-1a2b3c4d5e6f"}'
exits "install.sh: booting, the right version, is not healthy" 1 hz 9.9.9 '{"ok":false,"phase":"booting","version":"9.9.9-1a2b3c4d5e6f"}'
# Something answers where a loaded hub's address is not known: how to stop
# it first is said as its status is, sudo for root's LaunchDaemon.
pf() { # <hub_os and hub_uid set>: hub_port_free 1, something answering
  printf '{"ok":true}' >"$tmp/hz.body"
  env HOME=/Users/u PATH="$hz:$PATH" "$bash_bin" "$tmp/hub_fn.sh" "$tmp/hub_fns.sh" "$1; hub_where; hub_probe=127.0.0.1:7420; hub_prev_clients=; hub_port_free 1"
}
exits "install.sh: macOS as root, something answering where the loaded hub may be" 1 pf "hub_os=macos; hub_uid=0"
grep -qF 'stop dev.pill.hub first (sudo launchctl bootout system/dev.pill.hub)' "$tmp/err" && ok "  ... says to stop it with sudo launchctl bootout system/dev.pill.hub" || bad "  ... $(cat "$tmp/err")"
exits "install.sh: macOS as a user, the same" 1 pf "hub_os=macos; hub_uid=501"
grep -qF 'stop dev.pill.hub first (launchctl bootout gui/501/dev.pill.hub)' "$tmp/err" && ! grep -q sudo "$tmp/err" && ok "  ... says launchctl bootout gui/501/dev.pill.hub, no sudo" || bad "  ... $(cat "$tmp/err")"

# PILL_HUB_HEALTH_TIMEOUT with a leading zero is decimal; root alone is warned.
check "install.sh: PILL_HUB_HEALTH_TIMEOUT=09" env HOME="$tmp/probe-home" PILL_HUB_HEALTH_TIMEOUT=09 "$bash_bin" "$tmp/hub_fn.sh" "$tmp/hub_fns.sh" "hub=1; hub_data=/d; install_dir=/b; workspace=w; owner=o; service_user=; clients=127.0.0.1:7420; hub_check; echo \"\$hub_wait\""
[ "$(tail -n 1 "$tmp/out")" = 9 ] && ok "  ... is 9 seconds" || bad "  ... $(cat "$tmp/out" "$tmp/err")"
root_stubs="$tmp/root-stubs"
mkdir -p "$root_stubs"
printf '#!/bin/sh\n[ "$1" = -u ] && { echo 0; exit 0; }\nexec %s "$@"\n' "$(command -v id)" >"$root_stubs/id"
chmod 755 "$root_stubs/id"
check "install.sh: as root, no --service-user" env PATH="$root_stubs:$PATH" HOME="$tmp/probe-home" "$bash_bin" "$tmp/hub_fn.sh" "$tmp/hub_fns.sh" "hub=1; hub_data=/d; install_dir=/b; workspace=w; owner=o; service_user=; clients=127.0.0.1:7420; hub_where() { hub_unit=/nonexistent/pill-hub.service; }; hub_check"
grep -qF 'every agent will run as root: --service-user <user>' "$tmp/err" && ok "  ... warns to use --service-user" || bad "  ... $(cat "$tmp/err")"

# A system service under systemd: systemctl with no --user, root's unit.
if [ "$e2e" = 1 ]; then
  rm -f "$hs/st/"*
  : >"$hlog"
  check "install.sh: a system service starts with systemctl (no --user)" env PATH="$hs/stubs:$PATH" "$bash_bin" "$tmp/hub_fn.sh" "$tmp/hub_fns.sh" "install_dir=/opt/p/bin; share=/nowhere; hub_data=/var/lib/pill-hub; clients=127.0.0.1:7420; service_user=svc; hub_os=linux; hub_uid=0; hub_unit='$tmp/sys/pill-hub.service'; hub_systemd"
  logged "systemctl show-environment" && logged "systemctl daemon-reload" && logged "systemctl enable --now pill-hub.service" && ! grep -qF -- "--user" "$hlog" && ok "  ... daemon-reload, enable --now" || bad "  ... $(cat "$hlog")"
  grep -qxF 'User=svc' "$tmp/sys/pill-hub.service" && ok "  ... its unit runs as svc" || bad "  ... no User=svc"
  ! grep -q 'enable-linger' "$tmp/out" && ok "  ... no linger note for a system service" || bad "  ... a linger note for root"
fi

# --service-user, the programs root's own: the hub cannot update itself in
# place, so it is said how it is updated.
if [ "$e2e" = 1 ] && [ "$(id -u)" != 0 ]; then
  rm -f "$hs/st/"*
  healthy
  : >"$hlog"
  pb="$tmp/p22/bin"
  mkdir -p "$pb"
  cp "$su_stubs/pill-hub" "$pb/pill-hub"
  chmod 555 "$pb"
  p22() { env PATH="$su_stubs:$hs/stubs:$PATH" "$bash_bin" "$tmp/hub_fn.sh" "$tmp/hub_fns.sh" "version=9.9.9; install_dir='$pb'; share=/nowhere; hub_data='$tmp/p22/data'; clients=127.0.0.1:7420; hub_prev_clients=127.0.0.1:7420; hub_probe=127.0.0.1:7420; hub_wait=3; workspace=W; owner=o; service_user=svc; hub_os=linux; hub_uid=0; hub_unit='$tmp/p22/pill-hub.service'; hub_provision"; }
  check "install.sh: a --service-user hub, its programs root's own" p22
  grep -qF '  updates: re-run this installer as root (in-app self-update needs a service-user-writable install dir)' "$tmp/out" && ok "  ... says updates come from running this installer again" || bad "  ... $(cat "$tmp/out")"
  logged "systemctl enable --now pill-hub.service" && grep -qF 'running at http://127.0.0.1:7420/' "$tmp/out" && ok "  ... started, healthy" || bad "  ... $(cat "$hlog")"
  chmod 755 "$pb"
  check "install.sh: ... a folder svc may write" p22
  ! grep -q 'updates:' "$tmp/out" && logged "systemctl reload pill-hub.service" && ok "  ... no such line; reloaded" || bad "  ... $(cat "$tmp/out")"
fi

# pill-node join run by something that does not end with it (runuser, sudo):
# the node itself is ended, by force when it will not, never left holding
# the data folder beside the service.
sed -n '/^node_[a-z0-9_]*() {/,/^}/p' "$inst" >"$tmp/node_fns.sh"
if command -v ps >/dev/null 2>&1; then
  mkdir -p "$tmp/kin"
  printf '#!/bin/sh\n%s\necho "$$" >"%s/kin/pid"\nwhile :; do sleep 1; done\n' "trap '' TERM" "$tmp" >"$tmp/kin/pill-node"
  chmod 755 "$tmp/kin/pill-node"
  printf '#!/bin/sh\n"%s/kin/pill-node" &\nwait\n' "$tmp" >"$tmp/kin/as-user"
  chmod 755 "$tmp/kin/as-user"
  check "install.sh: a pill-node that outlives what ran it" hub_fn ". '$tmp/node_fns.sh'; '$tmp/kin/as-user' & join_pid=\$!; until [ -s '$tmp/kin/pid' ]; do sleep 1; done; node_join_end 2"
  ! kill -0 "$(cat "$tmp/kin/pid")" 2>/dev/null && ok "  ... is ended all the same" || { bad "  ... still runs"; kill -9 "$(cat "$tmp/kin/pid")"; }
  # Interrupted before its pid is kept (join_pid): it is ended still.
  check "install.sh: a pill-node just started, its pid not kept yet" hub_fn ". '$tmp/node_fns.sh'; join_pid=; joining=1; sleep 60 & echo \"\$!\"; node_join_end 2"
  ! kill -0 "$(cat "$tmp/out")" 2>/dev/null && ok "  ... is ended" || { bad "  ... still runs"; kill "$(cat "$tmp/out")"; }
  check "install.sh: nothing started yet" hub_fn ". '$tmp/node_fns.sh'; join_pid=; joining=1; node_join_end 2"
  # Interrupted while the node is started again: cleanup starts it still.
  : >"$tmp/kin/starts"
  exits "install.sh: interrupted as the node is started again" 143 hub_fn ". '$tmp/node_fns.sh'; node_logs() { echo log; }; node_start() { echo x >>'$tmp/kin/starts'; if [ \"\$(wc -l <'$tmp/kin/starts' | tr -d ' ')\" = 1 ]; then kill -TERM \$\$; exit 1; fi; }; trap 'trap \"\" TERM; node_back; exit 143' TERM; node_stopped=1; node_back"
  [ "$(wc -l <"$tmp/kin/starts" | tr -d ' ')" = 2 ] && grep -qF 'the node runs again' "$tmp/err" && ok "  ... started once more, and said" || bad "  ... $(cat "$tmp/kin/starts" "$tmp/err")"
else
  echo "skip install.sh: a pill-node that outlives what ran it (no ps)"
fi
mkdir -p "$tmp/order.d"
for c in a B c.off _; do : >"$tmp/order.d/$c.conf"; done
check "install.sh: drop-ins in systemd's order, whatever the locale" env LC_ALL=en_US.UTF-8 "$bash_bin" "$tmp/hub_fn.sh" "$tmp/hub_fns.sh" "hub_sd_files_in '$tmp/order.d'"
[ "$(sed 's|.*/||' "$tmp/out" | tr '\n' ' ')" = "B.conf _.conf a.conf c.off.conf " ] && ok "  ... by their bytes" || bad "  ... $(cat "$tmp/out")"

# ------------------- install.sh: a signal that comes as a $(...) is read
# Sent from one $(...) of a word, so that it waits as bash comes to the next:
# bash 5.2 reads the trap as part of that one (and by chance on any Ctrl-C).
# The traps are each script's own, cut from it. INT waits so only while bash
# reads what the first says, hence the sleep.
signals_sh() { # <file>: a script with the traps on stdin, that sends itself $1, `within` a word or `between` two ($2)
  {
    echo 'trap "echo cleaned" EXIT'
    cat
    echo 'if [ "$2" = within ]; then x="$(kill -"$1" $$; sleep 0.3)$(echo x)"; else kill -"$1" $$; fi'
    echo 'echo "went on"'
  } >"$1"
}
# As pty.py, and for every signal sent: bash can never trap one that was
# ignored as it started, as Ctrl-C is in the background (CI) and HUP is under
# nohup.
as_terminal() { # <command...>
  python3 -I -c 'import os, signal, sys
for s in signal.SIGHUP, signal.SIGINT, signal.SIGTERM: signal.signal(s, signal.SIG_DFL)
os.execvp(sys.argv[1], sys.argv[1:])' "$@"
}
signalled() { # <name> <script> <signal> <code> [<all it says>]
  local at
  for at in within between; do
    exits "$1: SIG$3 $at \$(...)s" "$4" as_terminal "$bash_bin" "$2" "$3" "$at"
    [ "$(cat "$tmp/out")" = "${5:-cleaned}" ] && [ ! -s "$tmp/err" ] && ok "  ... cleaned up once, nothing else said" || bad "  ... $(cat "$tmp/out" "$tmp/err")"
  done
}
if command -v python3 >/dev/null 2>&1; then
  { sed -n -e '/^interrupted() {/p' -e '/^interrupts() {/,/^}$/p' "$inst"; echo interrupts; } | signals_sh "$tmp/signals.sh"
  for c in "HUP 129" "INT 130" "TERM 143"; do signalled "install.sh" "$tmp/signals.sh" "${c% *}" "${c#* }"; done
  # The menu's own, said here to stdout: there may be no terminal.
  sed -n "/^  trap 'printf .*Nothing was installed/{p;n;/^)/p;}" "$inst" | sed 's|>/dev/tty||' | signals_sh "$tmp/menu-signals.sh"
  grep -q 'Nothing was installed' "$tmp/menu-signals.sh" && ok "install.sh: the menu's trap is there" || bad "install.sh: no menu trap"
  signalled "install.sh, at the menu" "$tmp/menu-signals.sh" INT 130 "$(printf '\n  Nothing was installed.\ncleaned')"
  # The other scripts' that end on a signal. One left without its ) would not
  # be cut out, and bash ends on most signals by itself: looked for first.
  # Each set of traps, one after the other, is signalled by itself: together,
  # the last set would stand in for those before it.
  trap_sets() { # <script> [<n>]: how many it has, or the nth
    awk -v n="${2:-0}" '
      /^ *trap .exit [0-9]+$/ { if (NR != last + 1) k++; last = NR; open = 1; if (k == n) print; next }
      open && /^\). [A-Z ]+$/ { last = NR; if (k == n) print }
      { open = 0 }
      END { if (!n) print k + 0 }' "$1"
  }
  while read -r s sets sigs; do
    ! grep -Eq "exit [0-9]+' .*(HUP|INT|TERM)" "$pill/$s" && ok "$s: each trap has its )" || bad "$s: $(grep -En "exit [0-9]+' .*(HUP|INT|TERM)" "$pill/$s")"
    [ "$(trap_sets "$pill/$s")" = "$sets" ] && ok "  ... in $sets set(s)" || bad "  ... in $(trap_sets "$pill/$s") set(s), not $sets"
    for ((n = 1; n <= sets; n++)); do
      trap_sets "$pill/$s" "$n" | signals_sh "$tmp/other-signals.sh"
      for c in $sigs; do signalled "$s, set $n" "$tmp/other-signals.sh" "${c%:*}" "${c#*:}"; done
    done
  done <<'SCRIPTS'
e2e/scripts/release-connect-matrix-gate.sh 1 INT:130 TERM:143 HUP:143
scripts/release-connect-gate.sh 2 INT:130 TERM:143 HUP:143
scripts/boat-hub-tests.sh 1 INT:130 TERM:143
scripts/sync-cua-driver.sh 1 INT:130 TERM:143
scripts/pill-deploy 4 INT:130 TERM:143
scripts/pill-redpill-release 2 INT:130 TERM:143 HUP:129
scripts/home-rust 1 INT:130 TERM:143 HUP:129
client/app/test/webkit-qa/sheet-cell-edit-perf-boat.sh 1 INT:130 TERM:130 HUP:130
SCRIPTS
  # Its warm save's go on instead, with no ): bash would come to it. So it
  # reads no $(...) while they are set, and a signal waits for the save.
  sed -n '/^save_builder() {$/,/^}$/p' "$here/pill-redpill-release" >"$tmp/save_builder.sh"
  grep -q "trap 'caught=" "$tmp/save_builder.sh" && ! grep -v '^ *#' "$tmp/save_builder.sh" | grep -q '[$<>](\|`' && ok "pill-redpill-release: its warm save reads no \$(...)" || bad "pill-redpill-release: its warm save: $(grep -n '[$<>](\|`\|caught=' "$tmp/save_builder.sh")"
  printf '#!/bin/sh\nkill -"$SIG" "$RUN"\nsleep 0.5\necho saved >&2\n' >"$tmp/save-cli"
  chmod 755 "$tmp/save-cli"
  {
    echo 'set -euo pipefail; say() { echo "$*" >&2; }; id=vm box_out=/out cli="$2"; export SIG="$1" RUN=$$'
    trap_sets "$here/pill-redpill-release" 1
    cat "$tmp/save_builder.sh"
    echo 'save_builder; echo "went on"'
  } >"$tmp/save-signals.sh"
  for c in "HUP 129" "INT 130" "TERM 143"; do
    exits "pill-redpill-release: SIG${c% *} in the warm save" "${c#* }" as_terminal "$bash_bin" "$tmp/save-signals.sh" "${c% *}" "$tmp/save-cli"
    [ ! -s "$tmp/out" ] && [ "$(cat "$tmp/err")" = "$(printf 'saving the warm builder from vm (a signal now waits for the save to end)\nsaved\nstopped by a signal once the save ended')" ] && ok "  ... ends the run once it is saved, nothing else said" || bad "  ... $(cat "$tmp/out" "$tmp/err")"
  done
fi
# A child bash forked can come to run cleanup too: it is left to the script.
{
  echo 'node_join_end() { echo ended; }; node_back() { echo back; }; unmount() { :; }; tmp="$1"'
  sed -n '/^cleanup() {/,/^}$/p' "$inst"
  echo 'x="$(cleanup)"; (cleanup); [ -z "$x" ] && [ -d "$tmp" ] && echo kept; cleanup; [ -d "$tmp" ] || echo removed'
} >"$tmp/cleanup.sh"
mkdir "$tmp/cleaned"
check "install.sh: cleanup in a subshell" "$bash_bin" "$tmp/cleanup.sh" "$tmp/cleaned"
[ "$(tr '\n' ' ' <"$tmp/out")" = "kept ended back removed " ] && ok "  ... does nothing, and the script's own does it all" || bad "  ... $(cat "$tmp/out" "$tmp/err")"

# --------------- install.sh: what to install, the desktop app and the node
# The whole script again, on a release that has desktop installers and a pill
# with setup and join of its own, signed by the same key made here. Asked at
# a real terminal (a pty python3 makes, the script piped in as curl | bash
# does), and told by options and run with none.
un="$tmp/uni"
if [ "$e2e" = 1 ]; then
  mkdir -p "$un/stubs" "$un/bin" "$un/rel/channels" "$un/rel/v9.9.9" "$un/build"
  arts=""
  un_art() { # <file> <os> <arch> <kind>: a line of the manifest's artifacts
    arts="$arts    {\"os\":\"$2\",\"arch\":\"$3\",\"kind\":\"$4\",\"name\":\"$(basename "$1")\",\"sha256\":\"$(hub_sha "$1")\",\"size\":$(wc -c <"$1" | tr -d ' ')},
"
  }
  for sys in linux-x86_64 linux-aarch64 macos-universal; do
    top="pill-v9.9.9-$sys"
    d="$un/build/$top"
    mkdir -p "$d"
    cp -Rp "$hs/build/$top/." "$d/"
    # st/old_pill: a release from before pill setup and pill join.
    cat >"$d/pill" <<PILL
#!/bin/sh
case "\$1" in
  --version) echo "pill 9.9.9" ;;
  setup | join)
    [ ! -e "$hs/st/old_pill" ] || { echo "nothing to do" >&2; exit 2; }
    [ "\$2" != --help ] || exit 0
    echo "pill \$* tty=\$([ -t 0 ] && echo yes || echo no)" >>"$hlog" ;;
  *) exit 2 ;;
esac
PILL
    # As pill-node says it: st/join_refused, st/join_ends, st/join_deaf,
    # st/join_mute.
    cat >"$d/pill-node" <<NODE
#!/bin/sh
echo "pill-node \$* PILL_NODE_DATA=\$PILL_NODE_DATA" >>"$hlog"
[ "\$1" = join ] || exit 0
IFS= read -r token
echo "\$token" >"$hs/st/joined_with"
env >"$hs/st/joined_env"
[ ! -e "$hs/st/join_ends" ] || { echo "pill-node: the disk is full"; exit 1; }
if [ -e "$hs/st/join_refused" ]; then echo "WARN hub: closed: the join token was refused: used already"
elif [ -e "$hs/st/join_deaf" ]; then printf '2026-12-26T06:30:53.0Z  INFO pill_node::link: hub: not connected error=no \033[31manswer\n2026-12-26T06:30:54.0Z  INFO pill_node::vm::linux: no KVM device: a VM inside a VM needs nested virtualisation kvm=/dev/kvm\n'
elif [ -e "$hs/st/join_mute" ]; then echo "2026-12-26T06:30:54.0Z  INFO pill_node::vm::linux: no KVM device: a VM inside a VM needs nested virtualisation kvm=/dev/kvm"
else data="\${PILL_NODE_DATA:-\$HOME/.pill/node}"; mkdir -p "\$data" && : >"\$data/node.sqlite3"; echo "INFO pill_node::link: hub: connected hub=ws://hub.test:7801"; fi
echo \$\$ >"$hs/st/join_pid"
exec sleep 60
NODE
    chmod 755 "$d/pill" "$d/pill-node"
    [ ! -d "$d/PillNode.app" ] || cp "$d/pill-node" "$d/PillNode.app/Contents/MacOS/pill-node"
    (cd "$un/build" && tar -czf "$un/rel/v9.9.9/$top.tar.gz" "$top")
    un_art "$un/rel/v9.9.9/$top.tar.gz" "${sys%%-*}" "${sys#*-}" cli
  done
  for f in macos-universal.dmg linux-x86_64.deb linux-aarch64.deb linux-x86_64.rpm linux-aarch64.rpm; do printf 'installer %s\n' "$f" >"$un/rel/v9.9.9/Pill-v9.9.9-$f"; done
  for a in x86_64 aarch64; do
    cat >"$un/rel/v9.9.9/Pill-v9.9.9-linux-$a.AppImage" <<AI
#!/bin/sh
[ "\$1" = --appimage-extract ] || { : >"$hs/st/opened"; exit 0; }
mkdir -p squashfs-root/usr/share/icons/hicolor/128x128/apps && printf png >squashfs-root/usr/share/icons/hicolor/128x128/apps/pill-desktop.png
AI
  done
  for f in "$un/rel/v9.9.9/"Pill-*; do
    b="${f##*/Pill-v9.9.9-}"; b="${b%.*}"
    un_art "$f" "${b%%-*}" "${b#*-}" installer
  done
  un_sign() { # <artifacts' lines>: the channel's manifest, signed
    printf '{\n  "channel": "stable",\n  "version": "9.9.9",\n  "manifest_seq": 7,\n  "expires_at": 4102444800,\n  "artifacts": [\n%s    {}\n  ],\n  "end": 0\n}\n' "$1" >"$un/rel/channels/stable.json"
    rm -f "$un/rel/channels/stable.json.sig"
    ssh-keygen -q -Y sign -f "$hs/key" -n pill-release "$un/rel/channels/stable.json" >/dev/null 2>&1
  }
  un_sign "$arts"

  # systemctl and launchctl that hold the hub's service and the node's apart.
  cat >"$un/stubs/systemctl" <<STUB
#!/bin/sh
echo "systemctl \$*" >>"$hlog"
[ "\$1" = --user ] && shift
on="$hs/st/active"
case "\$*" in *pill-node.service*) on="$hs/st/node_active" ;; esac
case "\$1" in
  show-environment) [ ! -e "$hs/st/sd_down" ] ;;
  # st/node_crashes: started again and again, its process gone each time.
  is-active)
    [ -e "\$on" ] || exit 3
    if [ -e "$hs/st/node_crashes" ]; then w=activating rc=3; else w=active rc=0; fi
    [ "\$2" = --quiet ] || echo "\$w"
    exit "\$rc" ;;
  show) if [ -e "\$on" ]; then echo "MainPID=\$(cat "$hs/st/node_flaps" 2>/dev/null || echo 4242)"; else echo MainPID=0; fi
    [ ! -e "$hs/st/node_flaps" ] || echo "\$((\$(cat "$hs/st/node_flaps") + 1))" >"$hs/st/node_flaps" ;;
  cat) [ -e "\$on" ] ;;
  restart | reload | start) [ -e "$hs/st/node_dies" ] || : >"\$on" ;;
  enable) case "\$*" in *--now*) : >"\$on" ;; esac ;;
  disable | stop) rm -f "\$on" ;;
esac
STUB
  cat >"$un/stubs/launchctl" <<STUB
#!/bin/sh
echo "launchctl \$*" >>"$hlog"
on="$hs/st/loaded"
case "\$*" in *dev.pill.node*) on="$hs/st/node_loaded" ;; esac
case "\$1" in
  kill) [ -e "\$on" ] ;;
  print)
    [ -e "\$on" ] || exit 113
    if [ -e "$hs/st/node_crashes" ]; then printf 'x = {\n\tstate = spawn scheduled\n\truns = 9\n\tlast exit code = 1\n}\n'
    else printf 'x = {\n\tstate = running\n\tpid = 4242\n}\n'; fi ;;
  bootstrap) : >"\$on" ;;
  bootout) rm -f "\$on" ;;
esac
STUB
  # The disk image: mounted, it holds a Pill.app (unless st/dmg_empty).
  mkdir -p "$un/dmg/Pill.app/Contents/MacOS"
  printf '<?xml version="1.0"?>\n<plist version="1.0">\n<dict>\n  <key>CFBundleShortVersionString</key>\n  <string>9.9.9</string>\n</dict>\n</plist>\n' >"$un/dmg/Pill.app/Contents/Info.plist"
  printf '#!/bin/sh\n' >"$un/dmg/Pill.app/Contents/MacOS/Pill"
  chmod 755 "$un/dmg/Pill.app/Contents/MacOS/Pill"
  cat >"$un/stubs/hdiutil" <<STUB
#!/bin/sh
echo "hdiutil \$*" >>"$hlog"
case "\$1" in
  attach)
    [ ! -e "$hs/st/dmg_bad" ] || exit 1
    while [ "\$1" != -mountpoint ]; do shift; done
    echo "\$2" >"$hs/st/mounted"
    [ -e "$hs/st/dmg_empty" ] || cp -Rp "$un/dmg/." "\$2/" ;;
  detach) rm -rf "\$2/Pill.app"; rm -f "$hs/st/mounted" ;;
esac
STUB
  printf '#!/bin/sh\necho "open $*" >>"%s"\n' "$hlog" >"$un/stubs/open"
  printf '#!/bin/sh\ncase "$*" in *ppid*) exec "%s" "$@" ;; esac\ncat "%s/st/ps" 2>/dev/null\nexit 0\n' "$(type -P ps || echo true)" "$hs" >"$un/stubs/ps"
  # A second is waited in fifths: what is waited for here takes none.
  printf '#!/bin/sh\n[ "$1" != 1 ] || set -- 0.2\nexec "%s" "$@"\n' "$(type -P sleep)" >"$un/stubs/sleep"
  printf '#!/bin/sh\necho "sudo $*" >>"%s"\nif [ "$1" = -n ]; then [ ! -e "%s/st/sudo_asks" ] || exit 1; shift; fi\nexec "$@"\n' "$hlog" "$hs" >"$un/stubs/sudo"
  chmod 755 "$un/stubs/"*
  # Only the tools it needs, so that what package manager is found is said
  # here (un_pm), never by the machine the test runs on.
  for c in bash sh env cat sed grep awk cut tr head tail mktemp rm mkdir mv cp chmod ln ls date sleep wc dirname basename tar gzip ssh-keygen ssh sha256sum shasum perl stat find cmp od openssl readlink sort touch fold tty stty true; do
    p="$(type -P "$c")" && ln -sf "$p" "$un/bin/$c"
  done
  un_pm() { # <programs...>: the package managers there are; each logs its call
    local c
    rm -rf "$un/pm"; mkdir -p "$un/pm"
    for c in "$@"; do
      case "$c" in
        dpkg-query) printf '#!/bin/sh\n[ -e "%s/st/pkg_now" ] || exit 1\necho "$(cat "%s/st/pkg_state" 2>/dev/null || echo installed) $(cat "%s/st/pkg_now")"\n' "$hs" "$hs" "$hs" ;;
        rpm) printf '#!/bin/sh\nif [ "$1" = -W ] || [ "$1" = -q ]; then [ -e "%s/st/pkg_now" ] && cat "%s/st/pkg_now"; exit; fi\necho "%s $*" >>"%s"\n' "$hs" "$hs" "$c" "$hlog" ;;
        *) printf '#!/bin/sh\necho "%s $*" >>"%s"\nif [ "$1" = update ]; then rm -f "%s/st/pkg_stale"; exit 0; fi\n[ ! -e "%s/st/pkg_stale" ] || exit 100\nfor f in "$@"; do :; done\n[ -f "$f" ] && cp "$f" "%s/st/installed" 2>/dev/null\n[ ! -e "%s/st/pkg_fails" ]\n' "$c" "$hlog" "$hs" "$hs" "$hs" "$hs" ;;
      esac >"$un/pm/$c"
      chmod 755 "$un/pm/$c"
    done
  }
  un_env() { # <home> <command...>: a machine with those tools alone
    local home="$1"
    shift
    env -i HOME="$home" USER=tester TERM=dumb LC_ALL=C TMPDIR="$tmp" PATH="$un/pm:$un/stubs:$hs/stubs:$un/bin" PILL_BASE_URL="file://$un/rel" PILL_HUB_HEALTH_TIMEOUT=5 \
      PILL_NODE_JOIN_TIMEOUT="${join_wait:-10}" "$@"
  }
  un_run() { # <home> <args...>: with no terminal to ask on
    local home="$1"
    shift
    mkdir -p "$home"
    un_env "$home" "$bash_bin" "$hs/install.sh" "$@" </dev/null
  }
  un_programs() { [ -x "$1/.local/bin/pill" ] && [ -x "$1/.local/bin/pill-node" ]; }
  un_none() { [ ! -e "$1/.local" ] && [ ! -e "$1/.config" ] && [ ! -e "$1/Library" ] && [ ! -e "$1/Applications" ] && [ ! -e "$1/.pill" ]; }
  un_pm

  # Options that do not go together, or with what is not there.
  fresh Linux
  refused "--desktop with --hub" "--desktop and --hub do not go together" --desktop --hub
  refused "--node with --cli-only" "--node and --cli-only do not go together" --node --cli-only
  refused "--node with --uninstall-node" "--node and --uninstall-node do not go together" --node --uninstall-node
  refused "--hub-only with --with-node" "--hub-only and --with-node do not go together" --hub-only --with-node
  refused "--with-node with --hub-only" "--with-node and --hub-only do not go together" --hub --with-node --hub-only
  refused "--with-node without --hub" "--with-node goes with --hub" --with-node
  refused "--data with --node" "--data goes with --hub" --node --data /x
  refused "--hub-url without --node" "--hub-url goes with --node" --hub --hub-url ws://h:1
  refused "--join-stdin with --uninstall-node" "--join-stdin goes with --node" --uninstall-node --join-stdin
  refused "--service-user with --cli-only" "--service-user goes with --hub or --node" --cli-only --service-user nobody
  refused "two places for the token" "the join token comes from one place" --node --join-stdin --join-file /x
  refused "--node with no address" "--node needs the hub's address" --node
  for c in http://h:1 https://h h:1 ws:// "ws://a b" 'ws://h"x' "ws://h:1x" 'ws://h/%s\' ws://user@h:1 ws://h:0 ws://h:99999 ws://1.2.3.999:1 "ws://[::1::]:1" "ws://h/$(printf 'a\033[31m')" "$(printf 'ws://h\033:1')"; do refused "--hub-url $(printf '%s' "$c" | tr -d '\033')" "--hub-url must be a ws:// or wss:// address" --node "--hub-url=$c"; done
  refused "--node with no token" "--node needs the join token the hub gave" --node --hub-url ws://hub.test:7801
  refused "--join-file that is not there" "is not a file that can be read" --node --hub-url ws://hub.test:7801 --join-file "$tmp/no-token"
  printf 'pj_test\n' >"$tmp/token"; chmod 644 "$tmp/token"
  refused "--join-file others can read" "chmod 600 it first" --node --hub-url ws://hub.test:7801 --join-file "$tmp/token"
  chmod 600 "$tmp/token"
  ln -s "$tmp/token" "$tmp/token-link"
  refused "--join-file a link" "is a symbolic link" --node --hub-url ws://hub.test:7801 --join-file "$tmp/token-link"
  printf 'pj_a b\n' >"$tmp/token2"; chmod 600 "$tmp/token2"
  refused "a token of two words" "must be one word" --node --hub-url ws://hub.test:7801 --join-file "$tmp/token2"
  refused "a relative --node-data" "the node's data folder must be an absolute path" --node --hub-url ws://h:1 --node-data rel --join-file "$tmp/token"
  exits "install.sh: --join-stdin with nothing there (as under curl | bash)" 1 un_env "$tmp/opts-home" "$bash_bin" -s -- --node --hub-url ws://hub.test:7801 --join-stdin <"$hs/install.sh"
  grep -qF 'no join token on standard input' "$tmp/err" && ok "  ... says so, naming --join-file" || bad "  ... $(cat "$tmp/err")"
  for c in wss://hub.example.com ws://my_hub:65535 ws://127.0.0.1:7801 "ws://[::1]:7801" wss://hub.example.com/nodes; do
    exits "install.sh: --hub-url $c passes the checks (then the download fails)" 1 hub_opts --node --hub-url "$c" --join-file "$tmp/token"
    grep -q 'could not download' "$tmp/err" && ok "  ... taken" || bad "  ... $(cat "$tmp/err")"
  done

  # No terminal and no option, or told not to ask: the programs alone.
  fresh Linux
  h="$tmp/uni-bare"
  exits "install.sh, no terminal, no option" 0 un_run "$h"
  un_programs "$h" && [ ! -e "$h/.config" ] && [ ! -s "$hlog" ] && ok "  ... the programs alone, nothing run" || bad "  ... $(cat "$tmp/err" "$hlog")"
  for c in --cli-only --non-interactive; do
    rm -rf "$h"
    exits "install.sh $c" 0 un_run "$h" "$c"
    un_programs "$h" && [ ! -e "$h/.config" ] && [ ! -s "$hlog" ] && ok "  ... the programs alone" || bad "  ... $(cat "$tmp/err" "$hlog")"
  done
  rm -rf "$h"
  exits "install.sh --cli-only, PILL_INSTALL_HUB=1 and PILL_HUB_ONLY=1 set" 0 un_env "$h" PILL_INSTALL_HUB=1 PILL_HUB_ONLY=1 "$bash_bin" "$hs/install.sh" --cli-only
  un_programs "$h" && [ ! -e "$h/.config" ] && ok "  ... the option says it" || bad "  ... $(cat "$tmp/err")"

  # ----- at a terminal
  cat >"$un/pty.py" <<'PY'
# <out> [<wait for> <then type>]... -- <command...>: the command on a new
# terminal that is its controlling one. Exits as it does; 124 when it has
# not ended in 40 s (it waited for a key it was not given).
import fcntl, os, pty, select, signal, struct, sys, termios, time
out, rest = sys.argv[1], sys.argv[2:]
cut = rest.index("--")
steps, cmd = [rest[i:i + 2] for i in range(0, cut, 2)], rest[cut + 1:]
pid, fd = pty.fork()
if pid == 0:
    # As a login shell starts it: a run in the background (CI) has Ctrl-C
    # ignored, which bash can then never trap.
    signal.signal(signal.SIGINT, signal.SIG_DFL)
    fcntl.ioctl(0, termios.TIOCSWINSZ, struct.pack("HHHH", 24, int(os.environ.get("un_columns", "0")), 0, 0))
    os.execvp(cmd[0], cmd)
said, seen, end = b"", 0, time.time() + 40
while True:
    if steps and steps[0][0].encode() in said[seen:]:
        seen = len(said)
        # As someone types: after bash, which says a prompt first, reads (and
        # shows no token). But at once where it is no prompt that is said.
        if "joining ws://" != steps[0][0]:
            time.sleep(0.3)
        os.write(fd, steps.pop(0)[1].encode())
    if time.time() > end:
        os.kill(pid, 9)
        break
    if not select.select([fd], [], [], 0.2)[0]:
        continue
    try:
        got = os.read(fd, 4096)
    except OSError:
        break
    if not got:
        break
    said += got
open(out, "wb").write(said.replace(b"\r\n", b"\n"))
status = os.waitpid(pid, 0)[1]
sys.exit(124 if time.time() > end else os.WEXITSTATUS(status) if os.WIFEXITED(status) else 128)
PY
  if command -v python3 >/dev/null 2>&1; then
    py="$(command -v python3)"
    un_tty() { # <home> [<wait for> <type>]... [-- <args>...]: piped into bash, at a terminal
      local home="$1" steps=()
      shift
      mkdir -p "$home"
      while [ "$#" -gt 0 ] && [ "$1" != -- ]; do steps+=("$1"); shift; done
      [ "$#" = 0 ] || shift
      un_env "$home" ${tty_env[@]+"${tty_env[@]}"} "$py" -I "$un/pty.py" "$un/tty" ${steps[@]+"${steps[@]}"} -- "$bash_bin" -c 'cat "$0" | "$BASH" -s -- "$@"' "$hs/install.sh" "$@"
    }
    q="  Press Enter for "
    fresh Linux
    h="$tmp/uni-tty"
    tty_env=()
    exits "install.sh at a terminal: 2, Server" 0 un_tty "$h" "$q" "2
"
    grep -qxF '  pill.dev' "$un/tty" && grep -qxF '  v9.9.9, Signature verified' "$un/tty" && grep -qF '   1  Desktop app             Pill in its own window' "$un/tty" && grep -qF '   2  Server                  Always on' "$un/tty" && grep -qF '   3  Join an existing hub    Lets your hub' "$un/tty" && ok "  ... offered the three, and the version checked" || bad "  ... $(cat "$un/tty")"
    un_programs "$h" && grep -qxF 'pill setup --from-installer tty=yes' "$hlog" && ok "  ... the programs, then pill setup --from-installer on the terminal" || bad "  ... $(cat "$un/tty" "$hlog")"
    ! ls -d "$tmp"/tmp.* >/dev/null 2>&1 && ok "  ... its work folder removed before it hands over" || bad "  ... left: $(ls -d "$tmp"/tmp.*)"
    fresh Linux
    exits "install.sh at a terminal: 3, Join an Existing Hub" 0 un_tty "$tmp/uni-tty3" "$q" "3
"
    un_programs "$tmp/uni-tty3" && grep -qxF 'pill join --from-installer tty=yes' "$hlog" && ok "  ... pill join --from-installer on the terminal" || bad "  ... $(cat "$un/tty" "$hlog")"
    fresh Linux
    for c in "$(printf '\003')|Ctrl-C" "$(printf '\004')|the end of input (Ctrl-D)"; do
      fresh Linux
      exits "install.sh at a terminal: ${c#*|}" 130 un_tty "$tmp/uni-ttyq" "$q" "${c%%|*}"
      grep -qF 'Nothing was installed.' "$un/tty" && un_none "$tmp/uni-ttyq" && [ ! -s "$hlog" ] && ! ls -d "$tmp"/tmp.* >/dev/null 2>&1 && ok "  ... nothing installed, nothing left" || bad "  ... $(cat "$un/tty")"
    done
    exits "install.sh at a terminal: 9, then 3" 0 un_tty "$tmp/uni-tty9" "$q" "9
" "$q" "3
"
    grep -qF 'Type 1, 2 or 3' "$un/tty" && grep -qF 'pill join --from-installer' "$hlog" && ok "  ... asks again" || bad "  ... $(cat "$un/tty")"
    # Colour and the mark, where the terminal has them and nobody said no.
    tty_env=(TERM=xterm LC_ALL=C.UTF-8)
    exits "install.sh at a terminal with colour and UTF-8" 0 un_tty "$tmp/uni-ttyc" "$q" "3
"
e="$(printf '\033')" up="$(printf '\342\226\200')" low="$(printf '\342\226\204')"
    grep -qxF "  ${e}[38;5;202m${low}${e}[48;5;202m  ${e}[49m${low}${e}[0m" "$un/tty" && grep -qxF "  ${e}[38;5;202m${e}[48;5;253m${up}$up${up}$up${e}[0m  ${e}[1mpill.dev${e}[0m" "$un/tty" && grep -qF "  ${e}[38;5;253m${up}${e}[48;5;253m  ${e}[49m${up}${e}[0m  ${e}[2mv9.9.9" "$un/tty" && ok "  ... the capsule beside the name" || bad "  ... $(cat "$un/tty")"
    # Pill's own orange and cream where the terminal has every colour.
    for c in truecolor 24bit; do
      tty_env=(TERM=xterm LC_ALL=C.UTF-8 "COLORTERM=$c")
      exits "install.sh at a terminal with COLORTERM=$c" 0 un_tty "$tmp/uni-ttyc" "$q" "3
"
      o="2;255;64;25m" k="2;218;213;200m"
      grep -qxF "  ${e}[38;$o${low}${e}[48;$o  ${e}[49m${low}${e}[0m" "$un/tty" && grep -qxF "  ${e}[38;$o${e}[48;$k${up}$up${up}$up${e}[0m  ${e}[1mpill.dev${e}[0m" "$un/tty" && grep -qF "  ${e}[38;$k${up}${e}[48;$k  ${e}[49m${up}${e}[0m  ${e}[2mv9.9.9" "$un/tty" && ! grep -qF '8;5;' "$un/tty" && ok "  ... the capsule in Pill's own colours" || bad "  ... $(cat "$un/tty")"
    done
    tty_env=(TERM=xterm LC_ALL=C.UTF-8 COLORTERM=yes)
    exits "install.sh at a terminal with 256 colours" 0 un_tty "$tmp/uni-ttyc" "$q" "3
"
    grep -qF "${e}[38;5;202m" "$un/tty" && ! grep -qF '8;2;' "$un/tty" && ok "  ... the nearest of 256" || bad "  ... $(cat "$un/tty")"
    grep -qF "  ${e}[32m$(printf '\342\234\223')${e}[0m  Verified                 ${e}[2mSignature" "$un/tty" && grep -qF "  ${e}[1;7m 2  Server                ${e}[0m  ${e}[2mAlways on" "$un/tty" && grep -qF "   1  Desktop app             ${e}[2mPill in" "$un/tty" && grep -qF "   3  Join an existing hub    ${e}[2mLets your" "$un/tty" && grep -qF "Downloading Pill 9.9.9 $(printf '\302\267 1 MB\033[0m\r\033[K')" "$un/tty" && ok "  ... a tick, the default row alone turned round, and what is waited for taken back" || bad "  ... $(cat "$un/tty")"
    tty_env=(TERM=xterm LC_ALL=C.UTF-8 NO_COLOR=1)
    exits "install.sh at a terminal with NO_COLOR" 0 un_tty "$tmp/uni-ttyc" "$q" "3
"
    [ "$(grep -c "$e" "$un/tty")" = 1 ] && ok "  ... no escape but the default row's, turned round and bold" || bad "  ... $(cat "$un/tty")"
    dot="$(printf '\302\267')" tick="$(printf '\342\234\223')"
    printf '%s\n' "  Checking the release" "" "  pill.dev" "  v9.9.9 $dot Signature verified" "" \
      "   1  Desktop app             Pill in its own window on this computer" \
      "  ${e}[1;7m 2  Server                ${e}[0m  Always on, opened from your phone or browser" \
      "   3  Join an existing hub    Lets your hub run agents on this machine" "" \
      "  Press Enter for Server, or type 1 or 3: 3" "" "  Downloading Pill 9.9.9 $dot 1 MB" \
      "  $tick  Downloaded               Pill 9.9.9 $dot 1 MB" "  $tick  Verified                 Signature and checksum" >"$un/want"
    head -n 14 "$un/tty" | cmp -s - "$un/want" && ok "  ... the menu, word for word as designed" || bad "  ... $(diff "$un/want" "$un/tty")"
    # What is set up here already is the default, and is updated.
    tty_env=(DISPLAY=:0)
    fresh Linux
    un_run "$tmp/uni-ttyu" --hub-only >/dev/null 2>&1
    : >"$hlog"
    exits "install.sh at a terminal: a hub set up here before" 0 un_tty "$tmp/uni-ttyu" "$q" "
"
    grep -qF '2  Server                  Installed, v9.9.9' "$un/tty" && grep -qF "${q}Server, or type 1 or 3: " "$un/tty" && logged "reload pill-hub.service" && ! logged from-installer && grep -qxF 'Environment="PILL_HUB_LOCAL_NODE=off"' "$tmp/uni-ttyu/.config/systemd/user/pill-hub.service" \
      && ok "  ... said, the default, and updated as --hub does, still the hub alone" || bad "  ... $(cat "$un/tty" "$hlog")"
    fresh Linux
    un_run "$tmp/uni-ttyn3" --node --hub-url ws://hub.test:7801 --join-file "$tmp/token" >/dev/null 2>&1
    : >"$hlog"
    exits "install.sh at a terminal: a node set up here before" 0 un_tty "$tmp/uni-ttyn3" "$q" "
"
    grep -qF '3  Join an existing hub    Installed, v9.9.9' "$un/tty" && grep -qF "${q}Join an existing hub, or type 1 or 2: " "$un/tty" && grep -qF 'already running 9.9.9' "$un/tty" && ! logged from-installer && ok "  ... said, the default, and updated as --node does" || bad "  ... $(cat "$un/tty" "$hlog")"
    un_run "$tmp/uni-ttya" --desktop >/dev/null 2>&1
    tty_env=()
    exits "install.sh at a terminal: the desktop app here before, no display" 0 un_tty "$tmp/uni-ttya" "$q" "
"
    ! grep -qF 'Open Pill now?' "$un/tty" && ok "  ... not asked to open it, there being no display" || bad "  ... $(cat "$un/tty")"
    grep -qF '1  Desktop app             Installed, v9.9.9' "$un/tty" && grep -qF 'Installed                '"$tmp/uni-ttya/.local/bin/Pill.AppImage" "$un/tty" && ok "  ... said, the default, and installed again" || bad "  ... $(cat "$un/tty")"
    # The default: the hub with no desktop or over SSH, else the app.
    for c in "Server||a server" "Desktop app|DISPLAY=:0|a Linux desktop" "Server|DISPLAY=:0 SSH_CONNECTION=x|a Linux desktop over SSH"; do
      b="${c#*|}"
      # shellcheck disable=SC2206 # words of its own
      tty_env=(${b%%|*})
      exits "install.sh at a terminal: the default on ${b#*|}" 130 un_tty "$tmp/uni-ttyd" "$q" "$(printf '\003')"
      grep -qF "$q${c%%|*}, or type" "$un/tty" && ok "  ... is ${c%%|*}" || bad "  ... $(cat "$un/tty")"
    done
    tty_env=()
    fresh Darwin
    exits "install.sh at a terminal: the default on a Mac" 130 un_tty "$tmp/uni-ttyd" "$q" "$(printf '\003')"
    grep -qF "${q}Desktop app, or type 2 or 3: " "$un/tty" && ok "  ... is 1" || bad "  ... $(cat "$un/tty")"
    # A narrow terminal is given the names alone.
    fresh Linux
    tty_env=(un_columns=60)
    exits "install.sh at a terminal of 60 columns" 130 un_tty "$tmp/uni-ttyd" "$q" "$(printf '\003')"
    grep -q '^   2  Server *$' "$un/tty" && ! grep -qF 'Always on' "$un/tty" && ok "  ... no descriptions" || bad "  ... $(cat "$un/tty")"
    tty_env=()
    # Never asked, a terminal there or not: told what, or told not to.
    fresh Linux
    for c in --cli-only --non-interactive; do
      rm -rf "$tmp/uni-ttyn"
      exits "install.sh at a terminal with $c" 0 un_tty "$tmp/uni-ttyn" -- "$c"
      ! grep -qF "$q" "$un/tty" && un_programs "$tmp/uni-ttyn" && [ ! -s "$hlog" ] && ok "  ... asks nothing" || bad "  ... $(cat "$un/tty" "$hlog")"
    done
    rm -rf "$tmp/uni-ttyn"
    tty_env=(PILL_NONINTERACTIVE=1)
    exits "install.sh at a terminal with PILL_NONINTERACTIVE=1" 0 un_tty "$tmp/uni-ttyn"
    ! grep -qF "$q" "$un/tty" && un_programs "$tmp/uni-ttyn" && ok "  ... asks nothing" || bad "  ... $(cat "$un/tty")"
    tty_env=()
    rm -rf "$tmp/uni-ttyn"
    mkdir -p "$tmp/uni-ttyn"
    exits "install.sh at a terminal, what it says captured (CI, an agent)" 0 un_env "$tmp/uni-ttyn" "$py" -I "$un/pty.py" "$un/tty" -- "$bash_bin" -c '"$BASH" "$0" >"$1" 2>&1' "$hs/install.sh" "$un/captured"
    grep -qF 'pill 9.9.9 installed in' "$un/captured" && ! grep -qF "$q" "$un/tty" && ok "  ... asks nothing, the programs alone" || bad "  ... $(cat "$un/tty" "$un/captured")"
    for c in --hub --hub-only --uninstall-hub --uninstall-node; do
      exits "install.sh at a terminal with $c" 0 un_tty "$tmp/uni-ttyn" -- "$c"
      ! grep -qF "$q" "$un/tty" && ! grep -qF 'from-installer' "$hlog" && ok "  ... asks nothing" || bad "  ... $(cat "$un/tty" "$hlog")"
    done
    # A manifest that does not verify is never asked about.
    cp "$un/rel/channels/stable.json" "$un/good.json"
    sed 's/"manifest_seq": 7/"manifest_seq": 8/' "$un/good.json" >"$un/rel/channels/stable.json"
    exits "install.sh at a terminal: a manifest that does not verify" 1 un_tty "$tmp/uni-ttyt"
    grep -q 'does not verify' "$un/tty" && ! grep -qF "$q" "$un/tty" && un_none "$tmp/uni-ttyt" && ok "  ... refused before anything is asked" || bad "  ... $(cat "$un/tty")"
    cp "$un/good.json" "$un/rel/channels/stable.json"
    # A release from before pill setup and pill join: done from here.
    fresh Linux; : >"$hs/st/old_pill"
    exits "install.sh at a terminal: 2, a release with no pill setup" 0 un_tty "$tmp/uni-old" "$q" "2
"
    [ -f "$tmp/uni-old/.config/systemd/user/pill-hub.service" ] && grep -qF 'https://hub.test/pair#one-time' "$un/tty" && ok "  ... the hub's service set up as --hub does" || bad "  ... $(cat "$un/tty" "$hlog")"
    fresh Linux; : >"$hs/st/old_pill"
    exits "install.sh at a terminal: 3, a release with no pill join" 0 un_tty "$tmp/uni-old3" "$q" "3
" "Hub address" "ws://hub.test:7801
" "Join token" "pj_typed
"
    [ -f "$tmp/uni-old3/.config/systemd/user/pill-node.service" ] && [ "$(cat "$hs/st/joined_with")" = pj_typed ] && ok "  ... joined, and the node's service set up" || bad "  ... $(cat "$un/tty" "$hlog")"
    ! grep -qF pj_typed "$un/tty" && ok "  ... the token typed is not shown" || bad "  ... it is shown"
    # The app's Add machine gives two lines to paste: this script's, then
    # the join. Into a shell at a terminal, as they are pasted: the bare line
    # hubs before --cli-only give, whose menu gets the second as its answer,
    # and the line they give now.
    paste_in() { # <home> <install.sh's options> <the second line> [<then wait for> <type>]...
      local home="$1" one="cat '$hs/install.sh' | '$bash_bin'$2" two="$3"
      shift 3
      mkdir -p "$home"
      un_env "$home" PS1='READY> ' PATH="$home/.local/bin:$un/pm:$un/stubs:$hs/stubs:$un/bin" "$py" -I "$un/pty.py" "$un/tty" "READY> " "$one
$two
" "$@" "READY> " "exit 0
" -- "$bash_bin" --norc --noprofile --noediting -i
    }
    joins="printf '%s' 'pj_paste-1' | pill-node join --join-stdin --hub ws://hub.test:7801"
    fresh Linux
    h="$tmp/uni-paste"
    exits "install.sh: Add machine's two lines pasted, the bare line of a hub before --cli-only" 0 paste_in "$h" "" "$joins"
    [ "$(cat "$hs/st/joined_with")" = pj_paste-1 ] && grep -qxF 'Environment="PILL_HUB=ws://hub.test:7801"' "$h/.config/systemd/user/pill-node.service" && [ -e "$hs/st/node_active" ] && ok "  ... joins that hub, as a service" || bad "  ... $(cat "$un/tty" "$hlog")"
    [ ! -e "$h/.config/systemd/user/pill-hub.service" ] && ! logged pill-hub && ! grep -qF 'Type 1, 2 or 3' "$un/tty" && ! logged from-installer && ok "  ... no hub of its own, the menu not at a loss" || bad "  ... $(cat "$un/tty" "$hlog")"
    ! grep -rqF pj_paste-1 "$h" && ok "  ... the token kept nowhere" || bad "  ... it is in $(grep -rlF pj_paste-1 "$h")"
    fresh Linux
    h="$tmp/uni-paste2"
    exits "install.sh: Add machine's two lines pasted, with --cli-only" 0 paste_in "$h" " -s -- --cli-only" "$joins" "hub: connected" "$(printf '\003')"
    ! grep -qF "$q" "$un/tty" && [ "$(cat "$hs/st/joined_with")" = pj_paste-1 ] && [ -f "$h/.pill/node/node.sqlite3" ] && un_programs "$h" && [ ! -e "$h/.config" ] && ok "  ... asks nothing, and the second line joins" || bad "  ... $(cat "$un/tty" "$hlog")"
    fresh Linux
    h="$tmp/uni-paste3"
    exits "install.sh: Move the hub's lines pasted, the bare line first" 0 paste_in "$h" "" "pill-hub move-in ~/pill-hub-move-1 --token hm_x --standalone"
    un_programs "$h" && [ ! -e "$h/.config" ] && ! logged pill-hub && grep -qF 'paste it again' "$un/tty" && ok "  ... the programs alone, and to paste it again" || bad "  ... $(cat "$un/tty" "$hlog")"
    # Read as text and held to its shape: anything more is no answer.
    for c in "$joins; touch $tmp/ran" "$joins && true" "printf '%s' 'pj_x' | pill-node join --join-stdin --hub http://h:1" "printf '%s' '\$(touch $tmp/ran)' | pill-node join --join-stdin --hub ws://h:1"; do
      fresh Linux
      exits "install.sh at a terminal: $c" 130 un_tty "$tmp/uni-ttyj" "$q" "$c
" "$q" "$(printf '\003')"
      grep -qF 'Type 1, 2 or 3' "$un/tty" && [ ! -e "$tmp/ran" ] && un_none "$tmp/uni-ttyj" && ok "  ... not taken, not run" || bad "  ... $(cat "$un/tty")"
    done
    fresh Linux; : >"$hs/st/old_pill"
    exits "install.sh at a terminal: 3, then the join command" 0 un_tty "$tmp/uni-old4" "$q" "3
" "or the join command" "$joins
"
    [ "$(cat "$hs/st/joined_with")" = pj_paste-1 ] && [ -e "$hs/st/node_active" ] && ok "  ... joins with it" || bad "  ... $(cat "$un/tty" "$hlog")"
    # The desktop app from the menu, on a Mac: opened when asked.
    if [ ! -w /Applications ]; then
      fresh Darwin
      exits "install.sh at a terminal: 1, Desktop App on a Mac" 0 un_tty "$tmp/uni-mac1" "$q" "
" "Open Pill now?" "
"
      [ -x "$tmp/uni-mac1/Applications/Pill.app/Contents/MacOS/Pill" ] && logged "open $tmp/uni-mac1/Applications/Pill.app" && ok "  ... installed, and opened" || bad "  ... $(cat "$un/tty" "$hlog")"
      exits "install.sh at a terminal: 1, and not opened" 0 un_tty "$tmp/uni-mac2" "$q" "1
" "Open Pill now?" "n
"
      ! logged "open $tmp/uni-mac2" && ok "  ... left closed" || bad "  ... $(cat "$hlog")"
    fi
    fresh Linux; un_pm
    tty_env=(DISPLAY=:0 LC_ALL=C.UTF-8)
    exits "install.sh at a terminal: 1, the AppImage, on a desktop" 0 un_tty "$tmp/uni-ttyo" "$q" "
" "Open Pill now? [Y/n] " "
"
    for _ in 1 2 3 4 5; do [ ! -e "$hs/st/opened" ] || break; sleep 1; done
    [ -e "$hs/st/opened" ] && grep -qF "  $(printf '\342\234\223')  Installed                $tmp/uni-ttyo/.local/bin/Pill.AppImage" "$un/tty" && ok "  ... installed, and opened when asked" || bad "  ... $(cat "$un/tty")"
    tty_env=()
    fresh Linux; un_pm dpkg dpkg-query apt apt-get; : >"$hs/st/sudo_asks"
    exits "install.sh at a terminal: 1, Desktop App on Debian" 0 un_tty "$tmp/uni-deb1" "$q" "1
"
    grep -q '^sudo apt install -y ' "$hlog" && grep -q '^  sudo apt install -y /.*\.deb$' "$un/tty" && grep -qF '  Installed                /usr/bin/pill-desktop' "$un/tty" && ok "  ... with sudo, which may ask for a password there, its command shown first" || bad "  ... $(cat "$un/tty" "$hlog")"
    un_pm
  else
    echo "skip install.sh at a terminal (no python3)"
  fi

  # ----- the desktop app on Linux
  # No case inside $( ): bash 3.2 ends it at the first ).
  case "$(uname -m)" in aarch64 | arm64) want_deb=aarch64 ;; *) want_deb=x86_64 ;; esac
  want_deb="$un/rel/v9.9.9/Pill-v9.9.9-linux-$want_deb"
  [ -s "$want_deb.deb" ] && [ -s "$want_deb.rpm" ] && [ -s "$want_deb.AppImage" ] && ok "install.sh --desktop: this machine's installers are in the release" || bad "install.sh --desktop: no $want_deb.*"
  fresh Linux; un_pm dpkg dpkg-query apt-get
  h="$tmp/uni-deb"
  exits "install.sh --desktop (Debian)" 0 un_run "$h" --desktop
  cmp -s "$hs/st/installed" "$want_deb.deb" && grep -q '^sudo -n env DEBIAN_FRONTEND=noninteractive apt-get install -y ' "$hlog" && ok "  ... the .deb, by apt-get, with sudo that never asks" || bad "  ... $(cat "$tmp/err" "$hlog")"
  [ ! -e "$h/.local/bin" ] && [ -s "$h/.local/share/pill/manifest_seq" ] && ok "  ... none of the programs; the manifest's sequence kept" || bad "  ... $(cd "$h" && find . | head)"
  : >"$hlog"; : >"$hs/st/pkg_fails"
  exits "install.sh --desktop: apt-get fails" 1 un_run "$tmp/uni-deb-f" --desktop
  grep -qF 'could not install Pill-v9.9.9-linux-' "$tmp/err" && [ ! -e "$tmp/uni-deb-f/.local/share/pill/manifest_seq" ] && ok "  ... said, nothing taken as installed" || bad "  ... $(cat "$tmp/err")"
  fresh Linux; : >"$hs/st/pkg_stale"
  exits "install.sh --desktop: package lists never updated" 0 un_run "$tmp/uni-deb-u" --desktop
  [ "$(grep -c '^apt-get ' "$hlog")" = 3 ] && logged "apt-get update" && cmp -s "$hs/st/installed" "$want_deb.deb" && ok "  ... updated once, then installed" || bad "  ... $(cat "$tmp/err" "$hlog")"
  fresh Linux; : >"$hs/st/sudo_asks"
  exits "install.sh --desktop: sudo would ask for a password" 1 un_run "$tmp/uni-deb-s" --desktop
  ! logged "apt-get" && cmp -s "$want_deb.deb" "$tmp/uni-deb-s/.local/share/pill/downloads/$(basename "$want_deb").deb" && grep -qF "sudo env DEBIAN_FRONTEND=noninteractive apt-get install -y $tmp/uni-deb-s/.local/share/pill/downloads/" "$tmp/err" \
    && ok "  ... the checked package kept, and the command that installs it" || bad "  ... $(cat "$tmp/err" "$hlog")"
  echo mine >"$tmp/mine"
  ln -sf "$tmp/mine" "$tmp/uni-deb-s/.local/share/pill/downloads/$(basename "$want_deb").deb"
  exits "install.sh --desktop: kept again, a link in its place" 1 un_run "$tmp/uni-deb-s" --desktop
  [ "$(cat "$tmp/mine")" = mine ] && [ ! -L "$tmp/uni-deb-s/.local/share/pill/downloads/$(basename "$want_deb").deb" ] && [ "$(ls -A "$tmp/uni-deb-s/.local/share/pill/downloads")" = "$(basename "$want_deb").deb" ] && ok "  ... not written through" || bad "  ... $(cat "$tmp/mine"; ls -lA "$tmp/uni-deb-s/.local/share/pill/downloads")"
  fresh Linux
  mkdir -p "$tmp/uni-rel/rel-tmp"
  rel_tmp() { (cd "$tmp/uni-rel" && un_env "$tmp/uni-rel" TMPDIR=rel-tmp "$bash_bin" "$hs/install.sh" --desktop </dev/null); }
  exits "install.sh --desktop, a relative TMPDIR" 0 rel_tmp
  # macOS's mktemp -d takes no TMPDIR that is not whole: its own folder then.
  if [ "$("$realuname" -s)" = Darwin ]; then b='/.*'; else b='/.*/rel-tmp/.*'; fi
  grep -Eq "^apt-get install -y $b\.deb\$" "$hlog" && [ -z "$(ls -A "$tmp/uni-rel/rel-tmp")" ] && ok "  ... the package named by its whole path" || bad "  ... $(cat "$hlog")"
  fresh Linux; echo 10.0.0 >"$hs/st/pkg_now"
  exits "install.sh --desktop: older than the one installed" 1 un_run "$tmp/uni-deb-o" --desktop
  grep -qF '9.9.9 is older than Pill 10.0.0' "$tmp/err" && [ ! -s "$hs/st/installed" ] && ok "  ... refused" || bad "  ... $(cat "$tmp/err")"
  echo config-files >"$hs/st/pkg_state"
  exits "install.sh --desktop: a newer one removed since, its settings left (dpkg's config-files)" 0 un_run "$tmp/uni-deb-r" --desktop
  rm "$hs/st/pkg_state"
  exits "install.sh --desktop --allow-downgrade" 0 un_run "$tmp/uni-deb-o" --desktop --allow-downgrade
  logged "apt-get install -y --allow-downgrades" && ok "  ... taken" || bad "  ... $(cat "$hlog")"
  fresh Linux; un_pm rpm dnf dpkg
  exits "install.sh --desktop (Fedora, dpkg there as well)" 0 un_run "$tmp/uni-rpm" --desktop
  cmp -s "$hs/st/installed" "$want_deb.rpm" && logged "dnf install -y " && ok "  ... the .rpm, by dnf" || bad "  ... $(cat "$tmp/err" "$hlog")"
  grep -v '^ *#' "$inst" >"$tmp/inst.code"
  fresh Linux; un_pm rpm zypper
  exits "install.sh --desktop (openSUSE)" 0 un_run "$tmp/uni-zyp" --desktop
  cmp -s "$hs/st/installed" "$want_deb.rpm" && logged "zypper --non-interactive install --allow-unsigned-rpm " && ! grep -q -- '--no-gpg-checks' "$hlog" "$tmp/inst.code" && ok "  ... the .rpm, by zypper, that file alone let by unsigned" || bad "  ... $(cat "$tmp/err" "$hlog")"
  fresh Linux; un_pm
  h="$tmp/uni app%1"
  exits "install.sh --desktop (no package manager it knows)" 0 un_run "$h" --desktop
  entry="$h/.local/share/applications/dev.pill.app.desktop"
  cmp -s "$h/.local/bin/Pill.AppImage" "$want_deb.AppImage" && [ -x "$h/.local/bin/Pill.AppImage" ] && [ ! -s "$hlog" ] && ok "  ... the AppImage, in ~/.local/bin, with no sudo" || bad "  ... $(cat "$tmp/err" "$hlog")"
  grep -qxF "Exec=\"$tmp/uni app%%1/.local/bin/Pill.AppImage\"" "$entry" && grep -qxF 'X-AppImage-Version=9.9.9' "$entry" && grep -qxF 'StartupWMClass=pill-desktop' "$entry" && grep -qxF "Icon=$h/.local/share/icons/dev.pill.app.png" "$entry" && [ -f "$h/.local/share/icons/dev.pill.app.png" ] \
    && ok "  ... and an entry in the menu, quoted, with its icon" || bad "  ... $(cat "$entry")"
  printf '#!/bin/sh\necho "update-desktop-database $*" >>"%s"\nexit 1\n' "$hlog" >"$un/pm/update-desktop-database"; chmod 755 "$un/pm/update-desktop-database"
  exits "install.sh --desktop (AppImage): run again" 0 un_run "$h" --desktop
  logged "update-desktop-database $h/.local/share/applications" && ok "  ... the menu told of it, where it can be, and no harm where that fails" || bad "  ... $(cat "$hlog")"
  [ "$(ls -A "$h/.local/bin")" = Pill.AppImage ] && [ "$(ls -A "$h/.local/share/applications")" = dev.pill.app.desktop ] && ok "  ... nothing left beside it" || bad "  ... $(ls -A "$h/.local/bin" "$h/.local/share/applications")"
  sed 's/^X-AppImage-Version=.*/X-AppImage-Version=10.0.0/' "$entry" >"$tmp/entry" && cp "$tmp/entry" "$entry"
  exits "install.sh --desktop (AppImage): older than the one there" 1 un_run "$h" --desktop
  grep -qF 'is older than Pill 10.0.0' "$tmp/err" && ok "  ... refused" || bad "  ... $(cat "$tmp/err")"
  un_pm dpkg dpkg-query apt-get
  un_sign "$(printf '%s' "$arts" | grep -v '\.deb"')
"
  exits "install.sh --desktop (Debian), a release with no .deb" 0 un_run "$tmp/uni-nodeb" --desktop
  [ -x "$tmp/uni-nodeb/.local/bin/Pill.AppImage" ] && ok "  ... the AppImage instead" || bad "  ... $(cat "$tmp/err")"
  un_sign "$(printf '%s' "$arts" | grep -v '"kind":"installer"')
"
  exits "install.sh --desktop, a release with no desktop app" 1 un_run "$tmp/uni-noapp" --desktop
  grep -qF 'release 9.9.9 has no desktop app for linux' "$tmp/err" && un_none "$tmp/uni-noapp" && ok "  ... said, nothing written" || bad "  ... $(cat "$tmp/err")"
  un_sign "$arts"

  # Each installer held to the signed manifest: one byte changed, one more,
  # none there, another PILL_SHA256.
  tampered() { # <name> <file> <os> <programs there>
    local f="$un/rel/v9.9.9/$2" was="$tmp/was" h="$tmp/uni-bad"
    fresh "$3"
    # shellcheck disable=SC2086 # program names
    un_pm $4
    [ -s "$f" ] && cp "$f" "$was" || { bad "install.sh --desktop: $1: no $f to change"; return; }
    rm -rf "$h"
    { LC_ALL=C tr 'n' 'm' <"$was"; } >"$f"
    ! cmp -s "$f" "$was" || bad "install.sh --desktop: $1 was not changed"
    exits "install.sh --desktop: $1 changed" 1 un_run "$h" --desktop
    grep -qF "$2 does not match the manifest's SHA-256" "$tmp/err" && un_none "$h" && [ ! -s "$hlog" ] && ok "  ... refused, never opened, nothing written" || bad "  ... $(cat "$tmp/err" "$hlog")"
    { cat "$was"; echo x; } >"$f"
    exits "install.sh --desktop: $1 longer" 1 un_run "$h" --desktop
    grep -qF "$2 is not the size the manifest says" "$tmp/err" && un_none "$h" && [ ! -s "$hlog" ] && ok "  ... refused, never opened, nothing written" || bad "  ... $(cat "$tmp/err" "$hlog")"
    rm "$f"
    exits "install.sh --desktop: $1 missing" 1 un_run "$h" --desktop
    grep -qF "could not download $2" "$tmp/err" && un_none "$h" && ok "  ... said" || bad "  ... $(cat "$tmp/err")"
    cp "$was" "$f"
    mkdir -p "$h"
    exits "install.sh --desktop: $1, another PILL_SHA256" 1 un_env "$h" PILL_SHA256="$sha" "$bash_bin" "$hs/install.sh" --desktop
    grep -qF "$2 does not match PILL_SHA256" "$tmp/err" && un_none "$h" && ok "  ... refused" || bad "  ... $(cat "$tmp/err")"
  }
  b="$(basename "$want_deb")"
  tampered "the .deb" "$b.deb" Linux "dpkg dpkg-query apt-get"
  tampered "the .rpm" "$b.rpm" Linux "rpm dnf"
  tampered "the AppImage" "$b.AppImage" Linux ""
  tampered "the .dmg" Pill-v9.9.9-macos-universal.dmg Darwin ""
  un_pm

  # ----- the desktop app on a Mac: in ~/Applications here, /Applications
  # being no folder this user may write.
  if [ ! -w /Applications ]; then
    fresh Darwin
    h="$tmp/uni-mac"
    at="$h/Applications/Pill.app"
    exits "install.sh --desktop (macOS)" 0 un_run "$h" --desktop
    same_tree "$un/dmg/Pill.app" "$at" && [ "$(ls -A "$h/Applications")" = Pill.app ] && ok "  ... Pill.app whole in ~/Applications, nothing beside it" || bad "  ... $(cat "$tmp/err"; ls -A "$h/Applications")"
    grep -q '^hdiutil attach -nobrowse -readonly -quiet ' "$hlog" && [ ! -e "$hs/st/mounted" ] && ok "  ... mounted read-only out of sight, and unmounted" || bad "  ... $(cat "$hlog")"
    ! logged "open " && grep -qF "open $at" "$tmp/out" && ok "  ... not opened, how to said" || bad "  ... $(cat "$tmp/out" "$hlog")"
    printf old >"$at/Contents/old"
    exits "install.sh --desktop (macOS): run again" 0 un_run "$h" --desktop
    [ ! -e "$at/Contents/old" ] && same_tree "$un/dmg/Pill.app" "$at" && ok "  ... replaced whole" || bad "  ... $(cat "$tmp/err")"
    printf '/sbin/launchd\n%s/Contents/MacOS/Pill --x\n' "$at" >"$hs/st/ps"
    : >"$hlog"
    exits "install.sh --desktop (macOS): Pill is running" 1 un_run "$h" --desktop
    grep -qF "Pill is running from $at: quit it" "$tmp/err" && [ ! -s "$hlog" ] && ok "  ... refused before the download" || bad "  ... $(cat "$tmp/err")"
    rm "$hs/st/ps"
    sed 's/9\.9\.9/10.0.0/' "$un/dmg/Pill.app/Contents/Info.plist" >"$at/Contents/Info.plist"
    if ! command -v plutil >/dev/null 2>&1; then
      exits "install.sh --desktop (macOS): older than the one there" 1 un_run "$h" --desktop
      grep -qF 'is older than Pill 10.0.0' "$tmp/err" && ok "  ... refused" || bad "  ... $(cat "$tmp/err")"
    fi
    for c in "dmg_bad|could not mount" "dmg_empty|holds no Pill.app"; do
      : >"$hs/st/${c%%|*}"
      exits "install.sh --desktop (macOS): an image that ${c#*|}" 1 un_run "$tmp/uni-mac-bad" --desktop
      grep -qF "${c#*|}" "$tmp/err" && [ ! -e "$hs/st/mounted" ] && [ ! -e "$tmp/uni-mac-bad/Applications/Pill.app" ] && ok "  ... refused, nothing left mounted" || bad "  ... $(cat "$tmp/err")"
      rm "$hs/st/${c%%|*}"
    done
  else
    echo "skip install.sh --desktop (macOS): /Applications can be written here, and is left alone"
  fi

  # ----- the hub alone (--hub-only)
  fresh Linux
  h="$tmp/uni-only"
  unit="$h/.config/systemd/user/pill-hub.service"
  off='Environment="PILL_HUB_LOCAL_NODE=off"'
  beside="Environment=\"PILL_HUB_LOCAL_NODE=$h/.local/bin/pill-node\""
  is_mode() { [ "$(grep -c PILL_HUB_LOCAL_NODE "$unit")" = 1 ] && grep -qxF "$1" "$unit"; }
  exits "install.sh --hub-only (Linux)" 0 un_run "$h" --hub-only
  is_mode "$off" && grep -qF 'mode:    hub only' "$tmp/out" && ok "  ... PILL_HUB_LOCAL_NODE=off in the unit, and said" || bad "  ... $(cat "$tmp/err" "$unit")"
  : >"$hlog"
  exits "  ... then a bare --hub" 0 un_run "$h" --hub
  is_mode "$off" && logged "reload pill-hub.service" && ok "  ... stays the hub alone, only reloaded" || bad "  ... $(cat "$unit" "$hlog")"
  exits "  ... then --hub --with-node" 0 un_run "$h" --hub --with-node
  is_mode "$beside" && logged "restart pill-hub.service" && ok "  ... a node beside it, restarted" || bad "  ... $(cat "$unit" "$hlog")"
  exits "  ... then a bare --hub" 0 un_run "$h" --hub
  is_mode "$beside" && ok "  ... keeps the node" || bad "  ... $(cat "$unit")"
  exits "  ... then PILL_HUB_ONLY=1 alone" 0 un_env "$h" PILL_HUB_ONLY=1 "$bash_bin" "$hs/install.sh"
  is_mode "$off" && ok "  ... the hub alone" || bad "  ... $(cat "$unit")"
  exits "  ... then --hub --with-node, PILL_HUB_ONLY=1 set" 0 un_env "$h" PILL_HUB_ONLY=1 "$bash_bin" "$hs/install.sh" --hub --with-node
  is_mode "$beside" && ok "  ... the option says it" || bad "  ... $(cat "$unit")"
  # Where it takes other machines: no option of its own, so written back.
  exits "install.sh --hub-only, no PILL_HUB_NODES" 0 un_run "$h" --hub-only
  grep -qF 'nodes:   other machines cannot join yet' "$tmp/out" && grep -qF 'systemctl --user edit pill-hub.service' "$tmp/out" && grep -qxF '               Environment=PILL_HUB_NODES=<address>:<port>' "$tmp/out" && grep -qF 'systemctl --user restart pill-hub.service' "$tmp/out" \
    && ok "  ... says what other machines need to join, and where it is set" || bad "  ... $(cat "$tmp/out")"
  # Set there as it says: read, and no longer said.
  mkdir -p "$unit.d"
  printf '[Service]\nEnvironment=PILL_HUB_NODES=100.64.0.1:7421\n' >"$unit.d/override.conf"
  exits "install.sh --hub, PILL_HUB_NODES in that drop-in" 0 un_run "$h" --hub
  ! grep -qF 'nodes:' "$tmp/out" && ! grep -q PILL_HUB_NODES "$unit" && ok "  ... taken, and left there" || bad "  ... $(cat "$tmp/out" "$unit")"
  rm -rf "$unit.d"
  { sed '/PILL_HUB_CLIENTS/a\
Environment="PILL_HUB_NODES=100.64.0.1:7421"\
Environment="PILL_HUB_NODES_URL=ws://atlas.example.ts.net:7421"' "$unit"; } >"$tmp/nodes" && cp "$tmp/nodes" "$unit"
  cp "$unit" "$hs/unit.before"
  : >"$hlog"
  exits "install.sh --hub, a unit with PILL_HUB_NODES and _URL" 0 un_run "$h" --hub
  cmp -s "$unit" "$hs/unit.before" && logged "reload pill-hub.service" && ! grep -qF 'nodes:' "$tmp/out" && ok "  ... both kept, the hub only reloaded" || bad "  ... $(diff "$hs/unit.before" "$unit"; cat "$tmp/out")"
  sed 's/^Environment="PILL_HUB_NODES=.*/Environment="PILL_HUB_NODES=100.64.0.1:7421" "X=1"/' "$hs/unit.before" >"$unit"
  cp "$unit" "$hs/unit.odd"
  exits "install.sh --hub, a unit whose PILL_HUB_NODES is not plain" 1 un_run "$h" --hub
  grep -qF 'could not read PILL_HUB_NODES plainly' "$tmp/err" && cmp -s "$unit" "$hs/unit.odd" && ok "  ... refused, never dropped in silence" || bad "  ... $(cat "$tmp/err")"
  # Plain, but a file is read over it: that is named, not the plain line.
  sed 's|^Environment="PILL_HUB_NODES=.*|&\
EnvironmentFile=-/etc/pill-hub.env|' "$hs/unit.before" >"$unit"
  cp "$unit" "$hs/unit.odd"
  exits "install.sh --hub, PILL_HUB_NODES plain beside an EnvironmentFile=" 1 un_run "$h" --hub --with-node --data "$h/.local/share/pill-hub" --clients 127.0.0.1:7420
  grep -qF "take the EnvironmentFile= line out of $unit" "$tmp/err" && ! grep -qF 'one plain line' "$tmp/err" && [ "$(wc -l <"$tmp/err" | tr -d ' ')" = 1 ] && cmp -s "$unit" "$hs/unit.odd" && ok "  ... refused, saying what to take out" || bad "  ... $(cat "$tmp/err")"
  grep -v '^EnvironmentFile=' "$hs/unit.odd" >"$unit"
  exits "  ... and once it is" 0 un_run "$h" --hub
  cp "$hs/unit.before" "$unit"
  exits "install.sh --hub --with-node, PILL_HUB_NODES set" 0 un_run "$h" --hub --with-node
  is_mode "$beside" && grep -qxF 'Environment="PILL_HUB_NODES=100.64.0.1:7421"' "$unit" && ok "  ... kept whatever else changes" || bad "  ... $(cat "$unit")"
  # Drop-ins that say it: the last one is what systemd applies.
  mkdir -p "$unit.d"
  drop="$unit.d/20-node.conf"
  printf '[Service]\nEnvironment=PILL_HUB_LOCAL_NODE=off\n' >"$drop"
  cp "$unit" "$hs/unit.before"
  : >"$hlog"
  exits "install.sh --hub --with-node, a drop-in saying off" 1 un_run "$h" --hub --with-node
  grep -qF "the drop-in $drop sets PILL_HUB_LOCAL_NODE=off, which would override --with-node: take that line out of $drop" "$tmp/err" && [ "$(wc -l <"$tmp/err" | tr -d ' ')" = 1 ] && cmp -s "$unit" "$hs/unit.before" && [ ! -s "$hlog" ] \
    && ok "  ... refused by its path, nothing touched" || bad "  ... $(cat "$tmp/err" "$hlog")"
  exits "  ... a bare --hub" 0 un_run "$h" --hub
  is_mode "$off" && ok "  ... stays what the drop-in made it, the hub alone" || bad "  ... $(cat "$tmp/err" "$unit")"
  exits "  ... --hub-only" 0 un_run "$h" --hub-only
  is_mode "$off" && ok "  ... agrees with it" || bad "  ... $(cat "$tmp/err")"
  printf '[Service]\nEnvironment="PILL_HUB_LOCAL_NODE=/opt/pill-node"\n' >"$unit.d/30-later.conf"
  exits "install.sh --hub-only, a later drop-in naming a node" 1 un_run "$h" --hub-only
  grep -qF "the drop-in $unit.d/30-later.conf sets PILL_HUB_LOCAL_NODE=/opt/pill-node, which would override --hub-only" "$tmp/err" && ok "  ... refused, naming that one" || bad "  ... $(cat "$tmp/err")"
  rm "$unit.d/30-later.conf"
  for c in 'UnsetEnvironment=PILL_HUB_LOCAL_NODE' 'Environment="PILL_HUB_LOCAL_NODE=off" "X=1"'; do
    printf '[Service]\n%s\n' "$c" >"$drop"
    exits "install.sh --hub, a drop-in with $c" 1 un_run "$h" --hub
    grep -qF "the drop-in $drop sets or unsets PILL_HUB_LOCAL_NODE" "$tmp/err" && [ "$(wc -l <"$tmp/err" | tr -d ' ')" = 1 ] && ok "  ... refused by its path" || bad "  ... $(cat "$tmp/err")"
  done
  rm -rf "$unit.d"
  # A unit that says it twice is not guessed at.
  { sed '/PILL_HUB_LOCAL_NODE/d' "$unit"; printf '[Service]\n%s\n%s\n' "$off" "$beside"; } >"$tmp/twice" && cp "$tmp/twice" "$unit"
  exits "install.sh --hub, a unit that says it twice" 1 un_run "$h" --hub
  grep -qF 'pass --hub-only (no node on this machine) or --with-node' "$tmp/err" && ok "  ... refused, asking which" || bad "  ... $(cat "$tmp/err")"
  exits "  ... with --hub-only" 0 un_run "$h" --hub-only
  is_mode "$off" && ok "  ... taken" || bad "  ... $(cat "$unit")"
  : >"$hs/st/sd_down"
  exits "install.sh --hub-only, no systemd" 1 un_run "$tmp/uni-only-nosd" --hub-only
  grep -qF 'PILL_HUB_LOCAL_NODE=off ' "$tmp/err" && ok "  ... the command to run by hand says it too" || bad "  ... $(cat "$tmp/err")"
  fresh Darwin
  h="$tmp/uni-only-mac"
  plist="$h/Library/LaunchAgents/dev.pill.hub.plist"
  mac_off() { grep -A 1 '<key>PILL_HUB_LOCAL_NODE</key>' "$plist" | grep -qxF '    <string>off</string>'; }
  exits "install.sh --hub-only (macOS)" 0 un_run "$h" --hub-only
  mac_off && ok "  ... PILL_HUB_LOCAL_NODE off in the plist" || bad "  ... $(cat "$tmp/err" "$plist")"
  grep -qF "to EnvironmentVariables in $plist" "$tmp/out" && grep -qF 'launchctl bootout gui/1000/dev.pill.hub' "$tmp/out" && grep -qF 'launchctl bootstrap gui/1000 ' "$tmp/out" && ok "  ... and where PILL_HUB_NODES is set" || bad "  ... $(cat "$tmp/out")"
  if ! command -v plutil >/dev/null 2>&1 || [ "$("$(command -v uname)" -s)" = Darwin ]; then
    exits "  ... then a bare --hub" 0 un_run "$h" --hub
    mac_off && logged "launchctl kill SIGHUP gui/1000/dev.pill.hub" && ok "  ... stays the hub alone, reloaded" || bad "  ... $(cat "$tmp/err" "$plist")"
    exits "  ... then --hub --with-node" 0 un_run "$h" --hub --with-node
    ! mac_off && grep -qF 'PillNode.app/Contents/MacOS/pill-node</string>' "$plist" && ok "  ... PillNode.app's node beside it" || bad "  ... $(cat "$tmp/err" "$plist")"
    awk '/<key>PILL_HUB_CLIENTS</ { print "    <key>PILL_HUB_NODES</key>\n    <string>100.64.0.1:7421</string>" } { print }' "$plist" >"$tmp/nodes" && cp "$tmp/nodes" "$plist"
    exits "  ... then a bare --hub, PILL_HUB_NODES in its plist" 0 un_run "$h" --hub
    grep -A 1 '<key>PILL_HUB_NODES</key>' "$plist" | grep -qxF '    <string>100.64.0.1:7421</string>' && ok "  ... kept" || bad "  ... $(cat "$tmp/err" "$plist")"
  fi

  # ----- this machine as a node (--node)
  fresh Linux
  h="$tmp/uni-node"
  unit="$h/.config/systemd/user/pill-node.service"
  data="$h/.pill/node"
  node_new() { un_run "$h" --node --hub-url ws://hub.test:7801 --join-file "$tmp/token"; }
  no_token() { ! grep -rqF pj_test "$h" "$hlog" "$tmp/out" "$tmp/err" 2>/dev/null; }
  join_gone() { [ ! -e "$hs/st/join_pid" ] || ! kill -0 "$(cat "$hs/st/join_pid")" 2>/dev/null; }
  exits "install.sh --node (Linux)" 0 node_new
  [ "$(cat "$hs/st/joined_with")" = pj_test ] && logged "pill-node join --join-stdin --hub ws://hub.test:7801 PILL_NODE_DATA=$data" && ok "  ... joins the hub, the token on standard input" || bad "  ... $(cat "$tmp/err" "$hlog")"
  no_token && ! grep -qF pj_test "$hs/st/joined_env" && ok "  ... which is in no argument, variable, file or message" || bad "  ... the token is left somewhere"
  join_gone && ok "  ... that pill-node ended, for the service to take over" || bad "  ... it still runs"
  grep -qxF "ExecStart=\"$h/.local/bin/pill-node\" run" "$unit" && grep -qxF 'Environment="PILL_HUB=ws://hub.test:7801"' "$unit" && grep -qxF "Environment=\"PILL_NODE_DATA=$data\"" "$unit" && grep -qxF Restart=on-failure "$unit" && ok "  ... its unit: pill-node run, the hub, its data" || bad "  ... $(cat "$unit")"
  sed -n '/pill-node join/,$p' "$hlog" | grep -qF 'systemctl --user restart pill-node.service' && logged "systemctl --user enable pill-node.service" && ok "  ... enabled and started once joined" || bad "  ... $(cat "$hlog")"
  [ "$(ls -ld "$data" | cut -c1-10)" = drwx------ ] && ! logged pill-hub && [ ! -e "$h/.config/systemd/user/pill-hub.service" ] && ok "  ... its data folder 0700, and no hub" || bad "  ... $(ls -ld "$data"; cat "$hlog")"
  grep -qF 'loginctl enable-linger tester' "$tmp/out" && ok "  ... and the linger note" || bad "  ... $(cat "$tmp/out")"
  cp "$unit" "$hs/node.before"
  : >"$hlog"
  exits "install.sh --node: run again, nothing changed" 0 un_run "$h" --node
  cmp -s "$unit" "$hs/node.before" && ! logged restart && ! logged "pill-node join" && ok "  ... no token asked for, the running node left alone" || bad "  ... $(cat "$tmp/err" "$hlog")"
  printf '#!/bin/sh\n# older\n' >"$h/.local/bin/pill-node"
  : >"$hlog"
  exits "install.sh --node: an upgrade" 0 un_run "$h" --node
  cmp -s "$unit" "$hs/node.before" && logged "restart pill-node.service" && ok "  ... restarted on the new program, set up as it was" || bad "  ... $(cat "$tmp/err" "$hlog")"
  mkdir -p "$unit.d"
  for c in 'Environment=PILL_HUB=ws://other:1|PILL_HUB' 'Environment="PILL_NODE_DATA=/x"|PILL_NODE_DATA' 'EnvironmentFile=/etc/x|PILL_HUB' 'User=other|the user the node runs as'; do
    printf '[Service]\n%s\n' "${c%|*}" >"$unit.d/o.conf"
    : >"$hlog"
    exits "install.sh --node, a drop-in with ${c%|*}" 1 un_run "$h" --node
    grep -qF "the drop-in $unit.d/o.conf sets" "$tmp/err" && grep -qF "${c#*|}, which would override" "$tmp/err" && [ ! -s "$hlog" ] && cmp -s "$unit" "$hs/node.before" && ok "  ... refused by its path, nothing touched" || bad "  ... $(cat "$tmp/err" "$hlog")"
  done
  printf '[Service]\nEnvironment=PILL_THREAD_SCOPES=0\n' >"$unit.d/o.conf"
  exits "install.sh --node, a drop-in setting something else" 0 un_run "$h" --node
  # Joined again where it runs: stopped for it, and back when it fails.
  : >"$hlog"; : >"$hs/st/join_refused"
  exits "install.sh --node, running, a token the hub refuses" 1 node_new
  grep -qF 'the hub refused the join token' "$tmp/err" && [ -e "$hs/st/node_active" ] && cmp -s "$unit" "$hs/node.before" && join_gone && ok "  ... said, the node running again as before" || bad "  ... $(cat "$tmp/err" "$hlog")"
  rm "$hs/st/join_refused"
  # Interrupted while it joins: the service it stopped is started again.
  : >"$hs/st/join_deaf"
  if command -v python3 >/dev/null 2>&1; then
    # Typed as soon as it says it joins, once or twice, so that it falls
    # anywhere from before pill-node is started on. Exit 1: the join ended
    # by it first, and said to have failed.
    for c in 1 2 1 2 1 2; do
      rm -f "$hs/st/join_pid"
      : >"$hs/st/node_active"
      un_env "$h" PILL_NODE_JOIN_TIMEOUT=30 "$py" -I "$un/pty.py" "$un/tty" "joining ws://" "$(printf '\003\003' | head -c "$c")" -- "$bash_bin" "$hs/install.sh" --node --hub-url ws://hub.test:7801 --join-file "$tmp/token" >"$tmp/out" 2>"$tmp/err"
      b=$?
      sleep 0.3
      { [ "$b" = 130 ] || [ "$b" = 1 ]; } && [ -e "$hs/st/node_active" ] && join_gone && grep -qF 'the node runs again as it was set up before' "$un/tty" && cmp -s "$unit" "$hs/node.before" \
        && ok "install.sh --node, running, Ctrl-C ($c) as it joins again: the node runs again as before, and it is said" || bad "install.sh --node, Ctrl-C ($c): exit $b $(cat "$un/tty" "$hlog")"
    done
  fi
  for c in TERM HUP; do
    rm -f "$hs/st/join_pid"
    un_env "$h" PILL_NODE_JOIN_TIMEOUT=30 "$bash_bin" -c 'echo "$$" >"$0"; exec "$BASH" "$@"' "$hs/st/pid" "$hs/install.sh" --node --hub-url ws://hub.test:7801 --join-file "$tmp/token" </dev/null >"$tmp/out" 2>"$tmp/err" &
    b=$!
    for _ in $(seq 100); do [ ! -e "$hs/st/join_pid" ] || break; sleep 0.2; done
    kill -"$c" "$(cat "$hs/st/pid")"
    wait "$b"
    [ -e "$hs/st/node_active" ] && join_gone && grep -qF 'the node runs again as it was set up before' "$tmp/err" && ok "install.sh --node, running, SIG$c as it joins again: the node runs again as before" || bad "install.sh --node, SIG$c: $(cat "$tmp/err" "$hlog")"
  done
  rm "$hs/st/join_deaf"
  exits "install.sh --node, running, another hub's address and token" 0 un_run "$h" --node --hub-url ws://new.test:7801 --join-file "$tmp/token"
  grep -qF 'this machine is a node of the hub at ws://hub.test:7801 now: moving it to ws://new.test:7801' "$tmp/err" && grep -qxF 'Environment="PILL_HUB=ws://new.test:7801"' "$unit" && ok "  ... moved, the hub it leaves named" || bad "  ... $(cat "$tmp/err" "$unit")"
  sed 's|^Environment="PILL_HUB=.*|Environment="PILL_HUB=ws://me:s3cret@old.test:7801"|' "$unit" >"$tmp/unit.pw" && cat "$tmp/unit.pw" >"$unit"
  exits "  ... and back" 0 node_new
  grep -qF 'this machine is a node of another hub now: moving it to ws://hub.test:7801' "$tmp/err" && ! grep -qF s3cret "$tmp/err" "$tmp/out" && ok "  ... no password in the old address shown" || bad "  ... $(cat "$tmp/err")"
  exits "  ... and to the hub it is with" 0 node_new
  ! grep -qF 'moving it' "$tmp/err" && ok "  ... nothing said of a move" || bad "  ... $(cat "$tmp/err")"
  : >"$hlog"
  hub_base='' exits "install.sh --uninstall-node" 0 un_env "$h" PILL_BASE_URL=file:///nonexistent "$bash_bin" "$hs/install.sh" --uninstall-node
  [ ! -e "$unit" ] && logged "systemctl --user disable --now pill-node.service" && logged "systemctl --user daemon-reload" && ok "  ... disabled and removed, with nothing downloaded" || bad "  ... $(cat "$tmp/err" "$hlog")"
  [ -f "$data/node.sqlite3" ] && grep -qF "its data is kept in $data" "$tmp/out" && grep -qF "its drop-ins in $unit.d are left in place" "$tmp/out" && ok "  ... its data and drop-ins kept, and said" || bad "  ... $(cat "$tmp/out")"
  rm -rf "$unit.d"
  exits "install.sh --uninstall-node with none set up" 0 un_run "$h" --uninstall-node
  grep -qF 'no node service was set up here' "$tmp/out" && ok "  ... says so" || bad "  ... $(cat "$tmp/out")"
  exits "install.sh --node after it, with no token" 0 un_run "$h" --node --hub-url ws://hub.test:7801
  ! logged "pill-node join" && [ -f "$unit" ] && ok "  ... runs again with the key it kept" || bad "  ... $(cat "$tmp/err" "$hlog")"
  # A join that does not work leaves no service.
  for c in "join_refused|the hub refused the join token" "join_ends|pill-node ended before the hub let it in: pill-node: the disk is full" "join_deaf|did not let this machine in within 2s: hub: not connected error=no [31manswer" "join_mute|did not let this machine in within 2s"; do
    fresh Linux; : >"$hs/st/${c%%|*}"
    h="$tmp/uni-node-${c%%|*}"
    join_wait=2 exits "install.sh --node: ${c#*|}" 1 node_new
    grep -qF "${c#*|}" "$tmp/err" && [ ! -e "$h/.config" ] && ! grep -qF KVM "$tmp/err" && ! logged enable && join_gone && no_token && ok "  ... said, no service left, nothing still running" || bad "  ... $(cat "$tmp/err" "$hlog")"
  done
  fresh Linux; : >"$hs/st/sd_down"
  h="$tmp/uni-node-nosd"
  exits "install.sh --node, no systemd" 1 node_new
  grep -qF 'the join token was not used' "$tmp/err" && grep -qF 'join --join-file' "$tmp/err" && [ ! -e "$hs/st/joined_with" ] && no_token && ok "  ... the token not spent, how to run it by hand said" || bad "  ... $(cat "$tmp/err")"
  fresh Linux; : >"$hs/st/node_dies"
  h="$tmp/uni-node-dies"
  exits "install.sh --node: a service that does not stay up" 1 node_new
  grep -qF 'the node did not stay up: see journalctl --user -u pill-node.service' "$tmp/err" && ok "  ... said, with its log" || bad "  ... $(cat "$tmp/err")"
  for c in "node_crashes|keeps failing" "node_flaps|is another process each time"; do
    fresh Linux; echo 1 >"$hs/st/${c%%|*}"
    h="$tmp/uni-node-${c%%|*}"
    exits "install.sh --node: a service that ${c#*|}" 1 node_new
    grep -qF 'the node did not stay up' "$tmp/err" && ! grep -qF 'runs as a service' "$tmp/out" && ok "  ... said" || bad "  ... $(cat "$tmp/out" "$tmp/err")"
  done
  # The token on standard input, the script a file.
  fresh Linux
  h="$tmp/uni-node-stdin"
  mkdir -p "$h"
  printf 'pj_test' >"$tmp/token3"
  exits "install.sh --node --join-stdin --node-data" 0 un_env "$h" "$bash_bin" "$hs/install.sh" --node --hub-url wss://hub.test/nodes --join-stdin --node-data "$h/my node" <"$tmp/token3"
  [ "$(cat "$hs/st/joined_with")" = pj_test ] && grep -qxF "Environment=\"PILL_NODE_DATA=$h/my node\"" "$h/.config/systemd/user/pill-node.service" && ok "  ... joined, its data where it was told" || bad "  ... $(cat "$tmp/err")"
  # One set up another way, its key in it: never written over or removed.
  h="$tmp/uni-node-foreign"
  unit="$h/.config/systemd/user/pill-node.service"
  mkdir -p "$(dirname "$unit")"
  printf '[Service]\nExecStart=/x/pill-node\nEnvironment=PILL_NODE_KEY_FILE=/x/key\n' >"$unit"
  cp "$unit" "$hs/node.foreign"
  for c in "--node --hub-url ws://h:1 --join-file $tmp/token" --uninstall-node; do
    # shellcheck disable=SC2086 # options
    exits "install.sh ${c%% *}, a unit with a key of its own" 1 un_run "$h" $c
    grep -qF 'was not set up by this installer' "$tmp/err" && cmp -s "$unit" "$hs/node.foreign" && ok "  ... left alone" || bad "  ... $(cat "$tmp/err")"
  done
  # Its key said some other way: the options it would ask for do not make it
  # this installer's to write over.
  own_unit() { printf '[Service]\nExecStart="/x/pill-node" run\nEnvironment="PILL_HUB=ws://h:1"\nEnvironment="PILL_NODE_DATA=/x/data"\n'; }
  for c in 'EnvironmentFile=/x/env' ' EnvironmentFile = -/x/env' 'LoadCredential=key:/x/key' 'Environment=PILL_ENGINE_PORT=1' 'ExecStartPre=/x/setup'; do
    { own_unit; printf '%s\n' "$c"; } >"$unit"
    cp "$unit" "$hs/node.foreign"
    : >"$hlog"
    exits "install.sh --node --node-data, a unit with $c" 1 un_run "$h" --node --hub-url ws://h:1 --node-data "$h/data" --join-file "$tmp/token"
    grep -qF 'was not set up by this installer' "$tmp/err" && cmp -s "$unit" "$hs/node.foreign" && [ ! -s "$hlog" ] && ok "  ... left alone" || bad "  ... $(cat "$tmp/err")"
  done
  # Longer than a pipe holds, what tells it apart at its start: read whole.
  long="$(printf '%070000d' 0)"
  { printf '[Service]\nEnvironmentFile=/x/env\n'; own_unit | sed 1d; printf '# %s\n' "$long" "$long" "$long"; } >"$unit"
  cp "$unit" "$hs/node.foreign"
  exits "install.sh --node --node-data, a long unit with an EnvironmentFile=" 1 un_run "$h" --node --hub-url ws://h:1 --node-data "$h/data" --join-file "$tmp/token"
  grep -qF 'was not set up by this installer' "$tmp/err" && cmp -s "$unit" "$hs/node.foreign" && ok "  ... left alone" || bad "  ... $(cut -c1-300 "$tmp/err")"
  { own_unit; printf '# %s\n' "$long" "$long" "$long"; } >"$unit"
  exits "install.sh --uninstall-node, a long unit of its own" 0 un_run "$h" --uninstall-node
  [ ! -e "$unit" ] && ok "  ... known for its own, and removed" || bad "  ... $(cut -c1-300 "$tmp/err")"
  # Run by another program, which gives it its key: quoted or not.
  for c in '"/usr/bin/op" "run" "--env-file=/x/env" "--" "/x/pill-node" run' '"/usr/bin/op" run --env-file=/x/env -- "/x/pill-node" run' '/usr/bin/op run --env-file=/x/env -- /x/pill-node run'; do
    own_unit | sed "s|^ExecStart=.*|ExecStart=$c|" >"$unit"
    cp "$unit" "$hs/node.foreign"
    for b in "--node" "--node --hub-url ws://h:1 --node-data $h/data --join-file $tmp/token" --uninstall-node; do
      : >"$hlog"
      # shellcheck disable=SC2086 # options
      exits "install.sh ${b%% *}, a unit with ExecStart=$c" 1 un_run "$h" $b
      grep -qF 'was not set up by this installer' "$tmp/err" && cmp -s "$unit" "$hs/node.foreign" && [ ! -s "$hlog" ] && ok "  ... left alone" || bad "  ... $(cat "$tmp/err")"
    done
  done
  printf '[Service]\nExecStart=/x/start-my-node\n' >"$unit"
  exits "install.sh --uninstall-node, a unit that runs something else" 1 un_run "$h" --uninstall-node
  [ -e "$unit" ] && ok "  ... left alone" || bad "  ... removed"
  rm "$unit"
  # Its drop-ins not to be read: asked of before anything else, unit or not.
  mkdir -p "$unit.d"
  printf '[Service]\nEnvironment=PILL_HUB=ws://other:1\n' >"$unit.d/o.conf"
  exits "install.sh --node, a drop-in cat cannot read" 1 un_env "$h" PATH="$fc:$un/pm:$un/stubs:$hs/stubs:$un/bin" "$bash_bin" "$hs/install.sh" --node --hub-url ws://h:1 --join-file "$tmp/token"
  grep -qF "could not read the drop-ins in $unit.d" "$tmp/err" && ok "  ... refused" || bad "  ... $(cat "$tmp/err")"
  if [ "$(id -u)" != 0 ]; then
    for c in 000 444; do
      chmod "$c" "$unit.d"
      exits "install.sh --node, a drop-ins folder of mode $c" 1 un_run "$h" --node --hub-url ws://h:1 --join-file "$tmp/token"
      grep -qF "could not read the drop-ins in $unit.d" "$tmp/err" && [ ! -e "$unit" ] && ok "  ... refused, not passed over" || bad "  ... $(cat "$tmp/err")"
      chmod 755 "$unit.d"
    done
  fi
  # macOS: a LaunchAgent, PillNode.app's program.
  fresh Darwin
  h="$tmp/uni-node-mac"
  plist="$h/Library/LaunchAgents/dev.pill.node.plist"
  exits "install.sh --node (macOS)" 0 node_new
  grep -qF "<string>$h/.local/share/pill/PillNode.app/Contents/MacOS/pill-node</string>" "$plist" && grep -qF '<key>SuccessfulExit</key><false/>' "$plist" && [ -d "$h/.pill/node/logs" ] && no_token && ok "  ... PillNode.app's node, kept alive after a failure, its logs/ made" || bad "  ... $(cat "$tmp/err" "$plist")"
  logged "launchctl bootstrap gui/1000 $plist" && logged "launchctl kickstart gui/1000/dev.pill.node" && ok "  ... bootstrapped into gui/1000" || bad "  ... $(cat "$hlog")"
  if command -v plutil >/dev/null 2>&1; then check "  ... plutil -lint" plutil -lint "$plist"
  elif command -v python3 >/dev/null 2>&1; then check "  ... well-formed XML" python3 -I -c 'import plistlib, sys; assert plistlib.load(open(sys.argv[1], "rb"))["KeepAlive"] == {"SuccessfulExit": False}' "$plist"; fi
  : >"$hlog"
  exits "install.sh --node (macOS): run again" 0 un_run "$h" --node
  ! logged bootout && ! logged "pill-node join" && ok "  ... left running" || bad "  ... $(cat "$tmp/err" "$hlog")"
  : >"$hs/st/node_crashes"
  exits "install.sh --node (macOS): run again, the job loaded and failing" 1 un_run "$h" --node
  grep -qF 'the node did not stay up' "$tmp/err" && ! grep -qF 'already running' "$tmp/out" && ok "  ... not said to run" || bad "  ... $(cat "$tmp/out" "$tmp/err")"
  rm "$hs/st/node_crashes"
  cp "$plist" "$hs/node.plist"
  sed 's|<string>run</string>|<string>run</string><string>--x</string>|' "$hs/node.plist" >"$plist"
  exits "install.sh --node (macOS): a plist changed since" 1 un_run "$h" --node
  grep -qF 'was not set up by this installer' "$tmp/err" && ok "  ... left alone" || bad "  ... $(cat "$tmp/err")"
  awk '/<key>ProgramArguments</ { print; getline; print; print "    <string>/usr/local/bin/op</string>\n    <string>run</string>\n    <string>--env-file=/x/env</string>\n    <string>--</string>"; next } { print }' "$hs/node.plist" >"$plist"
  cp "$plist" "$hs/node.foreign"
  for c in --node --uninstall-node; do
    : >"$hlog"
    exits "install.sh $c (macOS): a plist that runs it by op run" 1 un_run "$h" "$c"
    grep -qF '<string>--env-file=/x/env</string>' "$plist" && grep -qF 'was not set up by this installer' "$tmp/err" && cmp -s "$plist" "$hs/node.foreign" && [ ! -s "$hlog" ] && ok "  ... left alone" || bad "  ... $(cat "$tmp/err" "$plist")"
  done
  cp "$hs/node.plist" "$plist"
  exits "install.sh --uninstall-node (macOS)" 0 un_run "$h" --uninstall-node
  [ ! -e "$plist" ] && logged "launchctl bootout gui/1000/dev.pill.node" && [ -f "$h/.pill/node/node.sqlite3" ] && ok "  ... booted out and removed, its data kept" || bad "  ... $(cat "$tmp/err" "$hlog")"
  ! logged dev.pill.hub && ok "  ... the hub's job never touched" || bad "  ... $(cat "$hlog")"
  # Its own, in a folder whose name has what a unit or plist escapes.
  for c in "Linux|.config/systemd/user/pill-node.service" "Darwin|Library/LaunchAgents/dev.pill.node.plist"; do
    fresh "${c%%|*}"
    h="$tmp/uni node a&b \$c \"q\" ${c%%|*}"
    exits "install.sh --node (${c%%|*}), a home with spaces and quotes" 0 node_new
    exits "  ... run again" 0 un_run "$h" --node
    [ -f "$h/${c#*|}" ] && grep -qF 'already running' "$tmp/out" && ok "  ... known for its own" || bad "  ... $(cat "$tmp/out" "$tmp/err" "$h/${c#*|}")"
    exits "  ... --uninstall-node" 0 un_run "$h" --uninstall-node
    [ ! -e "$h/${c#*|}" ] && ok "  ... removed" || bad "  ... $(cat "$tmp/err")"
  done
fi

# A real pill-hub (PILL_HUB_BIN, e.g. pill/target/debug/pill-hub): its own
# /healthz, as it says its built version (X.Y.Z-<commit>), taken by
# hub_healthy for the release it is, refused for another.
if [ -n "${PILL_HUB_BIN:-}" ] && [ -x "${PILL_HUB_BIN:-}" ]; then
  rh="$tmp/real-hub"
  mkdir -p "$rh"
  rport=$((20000 + $$ % 20000))
  rkey="$(od -An -tx1 -N32 /dev/urandom | tr -d ' \n')"
  if env PILL_HUB_DATA="$rh" PILL_KEYCHAIN=0 PILL_MASTER_KEY_HEX="$rkey" "$PILL_HUB_BIN" init --workspace=Smoke --owner=smoke >/dev/null 2>"$tmp/rh.err"; then
    ok "real pill-hub: init"
    env PILL_HUB_DATA="$rh" PILL_HUB_CLIENTS="127.0.0.1:$rport" PILL_HUB_GATEWAY=off PILL_HUB_LOCAL_NODE=off PILL_KEYCHAIN=0 PILL_MASTER_KEY_HEX="$rkey" \
      "$PILL_HUB_BIN" run >"$tmp/rh.log" 2>&1 &
    rpid=$!
    rbody=""
    for _ in $(seq 120); do
      rbody="$(curl -g --proto '=http' --noproxy '*' -fsS --max-time 2 "http://127.0.0.1:$rport/healthz" 2>/dev/null)" && case "$rbody" in *'"phase":"healthy"'*) break ;; esac
      rbody=""
      kill -0 "$rpid" 2>/dev/null || break
      sleep 1
    done
    if [ -n "$rbody" ]; then
      rver="$("$PILL_HUB_BIN" --version | sed -n 's/^pill-hub //p')"
      ok "real pill-hub: healthy on 127.0.0.1:$rport, /healthz $(printf '%s' "$rbody" | sed -n 's/.*\("version":"[^"]*"\).*/\1/p'), --version $rver"
      exits "real pill-hub: hub_healthy takes it for $rver" 0 "$bash_bin" "$tmp/hub_fn.sh" "$tmp/hub_fns.sh" "version='$rver'; hub_probe=127.0.0.1:$rport; hub_healthy"
      exits "real pill-hub: hub_healthy refuses it for 0.0.1" 1 "$bash_bin" "$tmp/hub_fn.sh" "$tmp/hub_fns.sh" "version=0.0.1; hub_probe=127.0.0.1:$rport; hub_healthy"
    else
      bad "real pill-hub: never healthy on 127.0.0.1:$rport: $(tail -5 "$tmp/rh.log")"
    fi
    kill "$rpid" 2>/dev/null
    wait "$rpid" 2>/dev/null
  else
    bad "real pill-hub: init failed: $(cat "$tmp/rh.err")"
  fi
else
  echo "skip real pill-hub /healthz (set PILL_HUB_BIN to a built pill-hub)"
fi

# ---------------------------------------- install.sh's WebAuthn signatures
# A release signed on a YubiKey in a browser: install.sh's own functions, cut
# from it, under every awk here (macOS's, gawk, mawk and busybox's differ),
# then a whole install with a signature made here by an openssl key.
wa="$tmp/webauthn"
mkdir -p "$wa"
wa_fn() { sed -n "/^$1() {/,/^}\$/p" "$inst"; }
for f in webauthn_bytes webauthn_hex webauthn_client webauthn_ok; do wa_fn "$f"; done >"$wa/fns.sh"
wa_c="AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA" wa_o="https://release-sign.pill.dev"
wa_all="\"type\":\"webauthn.get\",\"challenge\":\"$wa_c\",\"origin\":\"$wa_o\""
wa_json() { # <0 or 1, what it answers> <name> <printf format of clientDataJSON>
  # shellcheck disable=SC2059
  printf "$3" >"$wa/json"
  # shellcheck disable=SC2016
  PATH="$wa/$wa_awk:$PATH" exits "webauthn_client ($wa_awk): $2" "$1" "$bash_bin" -c 'set -uo pipefail; . "$1"; webauthn_client "$2" "$3" <"$4"' _ "$wa/fns.sh" "$wa_c" "$wa_o" "$wa/json"
}
for wa_awk in awk gawk mawk original-awk busybox; do
  command -v "$wa_awk" >/dev/null 2>&1 || continue
  mkdir -p "$wa/$wa_awk"
  if [ "$wa_awk" = busybox ]; then
    busybox awk 'BEGIN { exit 0 }' >/dev/null 2>&1 || continue
    printf '#!/bin/sh\nexec busybox awk "$@"\n' >"$wa/$wa_awk/awk"
  else
    printf '#!/bin/sh\nexec "%s" "$@"\n' "$(command -v "$wa_awk")" >"$wa/$wa_awk/awk"
  fi
  chmod 755 "$wa/$wa_awk/awk"
  wa_json 0 "as a browser writes it" "{$wa_all,\"crossOrigin\":false}"
  wa_json 0 "no crossOrigin" "{$wa_all}"
  wa_json 0 "in another order, spaced" " {\\n \"origin\" : \"$wa_o\" ,\\t\"challenge\":\"$wa_c\", \"type\":\"webauthn.get\"} \\n"
  wa_json 0 "members of its own beside them" "{$wa_all,\"other\":{\"type\":\"no\",\"a\":[1,-2.5e+3,0,true,null,{},[]]},\"s\":\"\\303\\251 \\\\ud83d\\\\ude00\"}"
  wa_json 0 "a name written with an escape" "{\"\\\\u0074ype\":\"webauthn.get\",\"challenge\":\"$wa_c\",\"origin\":\"$wa_o\"}"
  wa_json 1 "type twice" "{$wa_all,\"type\":\"webauthn.get\"}"
  wa_json 1 "type twice, once as an escape" "{$wa_all,\"\\\\u0074ype\":\"webauthn.get\"}"
  wa_json 1 "challenge twice" "{\"challenge\":\"x\",$wa_all}"
  wa_json 1 "origin twice" "{$wa_all,\"origin\":\"$wa_o\"}"
  wa_json 1 "crossOrigin twice" "{$wa_all,\"crossOrigin\":false,\"crossOrigin\":false}"
  wa_json 1 "crossOrigin true" "{$wa_all,\"crossOrigin\":true}"
  wa_json 1 "crossOrigin null" "{$wa_all,\"crossOrigin\":null}"
  wa_json 1 "crossOrigin \"false\"" "{$wa_all,\"crossOrigin\":\"false\"}"
  wa_json 1 "crossOrigin 0" "{$wa_all,\"crossOrigin\":0}"
  wa_json 1 "webauthn.create" "{\"type\":\"webauthn.create\",\"challenge\":\"$wa_c\",\"origin\":\"$wa_o\"}"
  wa_json 1 "another case (Type)" "{\"Type\":\"webauthn.get\",\"challenge\":\"$wa_c\",\"origin\":\"$wa_o\"}"
  wa_json 1 "another origin" "{\"type\":\"webauthn.get\",\"challenge\":\"$wa_c\",\"origin\":\"$wa_o.example\"}"
  wa_json 1 "the right words inside a string" "{\"x\":\"{\\\\\"type\\\\\":\\\\\"webauthn.get\\\\\",\\\\\"challenge\\\\\":\\\\\"$wa_c\\\\\",\\\\\"origin\\\\\":\\\\\"$wa_o\\\\\"}\",\"type\":\"webauthn.get\",\"challenge\":\"x\",\"origin\":\"$wa_o\"}"
  wa_json 1 "the right words one object down" "{\"x\":{$wa_all}}"
  wa_json 1 "an array around it" "[{$wa_all}]"
  wa_json 1 "a second object after it" "{$wa_all}{}"
  wa_json 1 "a NUL after it" "{$wa_all}\\000"
  wa_json 1 "a comma after the last member" "{$wa_all,}"
  wa_json 1 "cut short" "{$wa_all"
  wa_json 1 "no type" "{\"challenge\":\"$wa_c\",\"origin\":\"$wa_o\"}"
  wa_json 1 "a name with no quotes" "{$wa_all,a:1}"
  wa_json 1 "a number with a leading zero" "{$wa_all,\"a\":01}"
  wa_json 1 "a comment" "{$wa_all/**/}"
  wa_json 1 "a newline inside a string" "{$wa_all,\"a\":\"\\n\"}"
  wa_json 1 "half a surrogate pair" "{$wa_all,\"a\":\"\\\\ud83d\"}"
  wa_json 1 "bytes that are not UTF-8" "{$wa_all,\"a\":\"\\377\"}"
  wa_json 1 "an overlong encoding" "{$wa_all,\"a\":\"\\300\\257\"}"
  wa_json 1 "a byte order mark" "\\357\\273\\277{$wa_all}"
  wa_json 1 "nested past any browser's" "{$wa_all,\"a\":$(printf '%0100d' 0 | tr 0 '[')$(printf '%0100d' 0 | tr 0 ']')}"
  wa_json 1 "nothing" ""
done

if [ "$e2e" = 1 ] && command -v openssl >/dev/null 2>&1 && openssl ecparam -name prime256v1 -genkey -noout -out "$wa/key.pem" 2>/dev/null; then
  openssl ecparam -name prime256v1 -genkey -noout -out "$wa/stranger.pem" 2>/dev/null
  wa_pub() { openssl pkey -in "$1" -pubout 2>/dev/null | sed '/^---/d' | tr -d '\n'; }
  wa_b64() { openssl enc -base64 | tr '+/' '-_' | tr -d '=\n'; }
  wa_sha() { openssl dgst -sha256 -binary; }
  # A signature over $wa/rel's manifest as a browser and a YubiKey make one.
  wa_sign() { # <key> <flags, octal> <high or low> [clientDataJSON's type] [namespace]
    local chal n=0 form
    chal="$({ printf 'pill-webauthn-v1\000%s\000' "${5:-pill-release}"; wa_sha <"$wa/rel/channels/stable.json"; } | wa_sha | wa_b64)"
    printf '{"type":"%s","challenge":"%s","origin":"https://release-sign.pill.dev","crossOrigin":false}' "${4:-webauthn.get}" "$chal" >"$wa/c"
    # shellcheck disable=SC2059
    { printf release-sign.pill.dev | wa_sha; printf "\\$2\000\000\000\011"; } >"$wa/a"
    { cat "$wa/a"; wa_sha <"$wa/c"; } >"$wa/over"
    # openssl makes either form of s, as a YubiKey does: again until it is
    # the one asked for. n/2 starts 7FFFFFFF: a first digit of 8 or more
    # (and all 64 there) is the high one.
    while [ "$n" -lt 60 ]; do
      n=$((n + 1))
      openssl dgst -sha256 -sign "$1" -out "$wa/s" "$wa/over"
      case "$(openssl asn1parse -inform DER -in "$wa/s" | sed -n '3s/.*://p')" in
        [89A-F]???????????????????????????????????????????????????????????????) form=high ;;
        *) form=low ;;
      esac
      [ "$form" != "$3" ] || break
    done
    [ "$form" = "$3" ] || return 1
    printf '%s\n' "-----BEGIN PILL WEBAUTHN SIGNATURE-----" v=1 alg=ES256 "ns=${5:-pill-release}" rp=release-sign.pill.dev "pub=$(wa_pub "$1")" "auth=$(wa_b64 <"$wa/a")" \
      "client=$(wa_b64 <"$wa/c")" "sig=$(wa_b64 <"$wa/s")" "-----END PILL WEBAUTHN SIGNATURE-----" >"$wa/rel/channels/stable.json.sig"
  }
  cp -R "$hs/rel" "$wa/rel"
  # The key baked in as check-install-keys.sh --write bakes it, given a
  # pill-release that answers with it.
  cp "$hs/install.sh" "$wa/install.sh"
  printf '#!/bin/sh\ncase "$1" in\n  allowed-signers) echo '\''pill-release namespaces="pill-release" %s'\'' ;;\n  webauthn-keys) [ -e "%s/none" ] || echo "yubikey-ipad release-sign.pill.dev 1 %s" ;;\nesac\n' \
    "$(cut -d' ' -f1,2 "$hs/key.pub")" "$wa" "$(wa_pub "$wa/key.pem")" >"$wa/pill-release"
  chmod 755 "$wa/pill-release"
  cp "$here/install.ps1" "$wa/install.ps1"
  PILL_RELEASE_BIN="$wa/pill-release" exits "check-install-keys.sh: a WebAuthn key not baked in is told" 1 "$bash_bin" "$here/check-install-keys.sh" "$wa/install.sh"
  PILL_RELEASE_BIN="$wa/pill-release" exits "check-install-keys.sh --write bakes both blocks into both scripts" 0 "$bash_bin" "$here/check-install-keys.sh" --write "$wa/install.sh" "$wa/install.ps1"
  PILL_RELEASE_BIN="$wa/pill-release" exits "  ... and they are then as the root says" 0 "$bash_bin" "$here/check-install-keys.sh" "$wa/install.sh" "$wa/install.ps1"
  : >"$wa/none"
  PILL_RELEASE_BIN="$wa/pill-release" exits "  ... a WebAuthn key the root no longer names is told" 1 "$bash_bin" "$here/check-install-keys.sh" "$wa/install.sh"
  grep -v 'PILL WEBAUTHN KEYS' "$hs/install.sh" >"$wa/unmarked.sh"
  PILL_RELEASE_BIN="$wa/pill-release" exits "  ... and a script with no WebAuthn block is refused, with no such key either" 1 "$bash_bin" "$here/check-install-keys.sh" "$wa/unmarked.sh"
  printf '#!/bin/sh\n[ "$1" = allowed-signers ] && echo x\n' >"$wa/old-pill-release"
  chmod 755 "$wa/old-pill-release"
  PILL_RELEASE_BIN="$wa/old-pill-release" exits "  ... and so is a pill-release that knows no webauthn-keys" 1 "$bash_bin" "$here/check-install-keys.sh" "$wa/install.sh"
  rm -f "$wa/none"

  # No ssh-keygen on PATH: this path needs none.
  mkdir -p "$wa/bin"
  printf '#!/bin/sh\necho "ssh-keygen was run" >&2\nexit 9\n' >"$wa/bin/ssh-keygen"
  chmod 755 "$wa/bin/ssh-keygen"
  wa_n=0
  wa_run() { # installs into a new home each time
    wa_n=$((wa_n + 1))
    env -u BASH_ENV -u PILL_VERSION -u PILL_SHA256 -u PILL_ALLOW_DOWNGRADE -u PILL_INSTALL_HUB PATH="$wa/bin:$PATH" HOME="$wa/h$wa_n" \
      PILL_HOME="$wa/h$wa_n/data" PILL_INSTALL_DIR="$wa/h$wa_n/bin" PILL_BASE_URL="file://$wa/rel" "$bash_bin" "$wa/install.sh"
  }
  wa_refused() { # <name> <what it says>
    exits "install.sh: $1" 1 wa_run
    if grep -qF "$2" "$tmp/err" && [ ! -e "$wa/h$wa_n/bin" ]; then ok "  ... refused, nothing installed"; else bad "  ... $(cat "$tmp/err")"; fi
  }
  no_match="the release signature does not verify" no_pin="touched and its PIN given"
  for form in low high; do
    check "openssl signs a release with a $form s" wa_sign "$wa/key.pem" 005 "$form"
    exits "install.sh: signed in a browser, $form s" 0 wa_run
    [ -x "$wa/h$wa_n/bin/pill" ] && ok "  ... installed" || bad "  ... not installed: $(cat "$tmp/err")"
  done
  cp "$wa/rel/channels/stable.json.sig" "$wa/good.sig"
  cp "$wa/s" "$wa/s.good"
  wa_sig() { cp "$wa/good.sig" "$wa/rel/channels/stable.json.sig"; }
  sed 's/$/\r/' "$wa/good.sig" >"$wa/rel/channels/stable.json.sig"; wa_refused "its lines ending in CRLF" "$no_match"
  wa_sig; echo x >>"$wa/rel/channels/stable.json.sig"; wa_refused "a line after the signature" "$no_match"
  sed 's/^v=1$/v=2/' "$wa/good.sig" >"$wa/rel/channels/stable.json.sig"; wa_refused "another version of it" "$no_match"
  sed '5{h;d;};6{G;}' "$wa/good.sig" >"$wa/rel/channels/stable.json.sig"; wa_refused "its lines in another order" "$no_match"
  # 1 byte, and past the 72 that openssl reads of a signature.
  for more in 1 9; do
    { cat "$wa/s.good"; printf '%0*d' "$more" 0; } >"$wa/s.long"
    sed "s/^sig=.*/sig=$(wa_b64 <"$wa/s.long")/" "$wa/good.sig" >"$wa/rel/channels/stable.json.sig"; wa_refused "$more after the DER signature" "$no_match"
  done
  sed '/^client=e/s/=e/=\\145/' "$wa/good.sig" >"$wa/rel/channels/stable.json.sig"; wa_refused "an awk escape in its base64url" "$no_match"
  sed 's/^-----BEGIN PILL WEBAUTHN/-----BEGIN OTHER/' "$wa/good.sig" >"$wa/rel/channels/stable.json.sig"; wa_refused "a signature of no kind known" "$no_match"
  wa_sig; cp "$wa/rel/channels/stable.json" "$wa/manifest"; sed 's/"manifest_seq": 7/"manifest_seq": 8/' "$wa/manifest" >"$wa/rel/channels/stable.json"; wa_refused "a manifest edited after it was signed" "$no_match"
  cp "$wa/manifest" "$wa/rel/channels/stable.json"
  wa_sign "$wa/stranger.pem" 005 low; wa_refused "signed by a key that is not baked in" "$no_match"
  sed "s|^pub=.*|pub=$(wa_pub "$wa/key.pem")|" "$wa/rel/channels/stable.json.sig" >"$wa/x"; cp "$wa/x" "$wa/rel/channels/stable.json.sig"; wa_refused "  ... though it says it is" "$no_match"
  wa_sign "$wa/key.pem" 001 low; wa_refused "touched, no PIN" "$no_pin"
  wa_sign "$wa/key.pem" 004 low; wa_refused "PIN, no touch" "$no_pin"
  wa_sign "$wa/key.pem" 005 low webauthn.create; wa_refused "an enrollment, not a signature" "$no_match"
  wa_sign "$wa/key.pem" 005 low webauthn.get pill-whats-new; wa_refused "signed as What's New" "$no_match"
  sed 's/^ns=.*/ns=pill-release/' "$wa/rel/channels/stable.json.sig" >"$wa/x"; cp "$wa/x" "$wa/rel/channels/stable.json.sig"; wa_refused "  ... and said to be a release" "$no_match"
  # A script with no WebAuthn key baked in takes none.
  wa_sig
  : >"$wa/none"
  PILL_RELEASE_BIN="$wa/pill-release" "$bash_bin" "$here/check-install-keys.sh" --write "$wa/install.sh" >/dev/null
  rm -f "$wa/none"
  wa_refused "a good signature, with no WebAuthn key baked in" "$no_match"
else
  echo "skip install.sh on a WebAuthn signature end to end: no openssl, or no stand-in release"
fi

# ------------------------------------------- the release workflows' own gates
# The steps that decide what is released and mirrored, cut from the workflows
# and run on a repository made here: a release started by hand (release.yml,
# mode release), a signed tag pushed, a tag with no signature (mirror.yml,
# deploy-app-pages.yml), and each of them on a release/vX.Y.Z branch.
wf="$tmp/workflows"
wf_step() { # <workflow> <step's name, as written>: its run block
  awk -v name="      - name: $2" '
    $0 == name { f = 1; next }
    f && /^      - / { exit }
    f && /^        run: \|/ { r = 1; next }
    r && /^          / { sub(/^          /, ""); print; next }
    r && /^$/ { print; next }
    r { exit }' "$pill/../.github/workflows/$1"
}
if command -v git >/dev/null 2>&1 && command -v ssh-keygen >/dev/null 2>&1 && python3 -c 'import tomllib' 2>/dev/null; then
  mkdir -p "$wf/repo/pill/crates/node" "$wf/repo/pill/desktop" "$wf/repo/pill/scripts" "$wf/t"
  g() { git -C "$wf/repo" -c user.name=T -c user.email=t@example.com -c commit.gpgsign=false -c tag.gpgsign=false "$@"; }
  printf '[workspace.package]\nversion = "1.2.3"\n' | tee "$wf/repo/pill/Cargo.toml" "$wf/repo/pill/crates/node/Cargo.toml" "$wf/repo/pill/desktop/Cargo.toml" >/dev/null
  echo '{"version":"1.2.3"}' >"$wf/repo/pill/desktop/tauri.conf.json"
  ssh-keygen -q -t ed25519 -N '' -C t -f "$wf/maintainer" >/dev/null 2>&1
  ssh-keygen -q -t ed25519 -N '' -C t -f "$wf/other" >/dev/null 2>&1
  echo "t@example.com namespaces=\"git\" $(cut -d' ' -f1,2 "$wf/maintainer.pub")" >"$wf/repo/pill/scripts/maintainers_allowed_signers"
  git -c init.defaultBranch=main init -q "$wf/repo"
  g add -A && g commit -qm one && g commit -q --allow-empty -m two
  wf_old="$(g rev-parse HEAD~1)" wf_head="$(g rev-parse HEAD)"
  git clone -q --bare "$wf/repo" "$wf/origin.git"
  g remote add origin "$wf/origin.git"

  wf_step release.yml Version >"$wf/version.sh"
  wf_step release.yml "The commit is on the default branch or its release branch and the version is free" >"$wf/free.sh"
  wf_step release.yml "The tag is signed by a maintainer and on the default branch or its release branch" >"$wf/push.sh"
  wf_step mirror.yml "The tag is on the default branch or its release branch, and signed by a maintainer if signed at all" >"$wf/mirror.sh"
  wf_step deploy-app-pages.yml "The tag is on the default branch or its release branch, and signed by a maintainer if signed at all" >"$wf/pages.sh"
  for f in version free push mirror pages; do [ -s "$wf/$f.sh" ] && check "workflows: the $f step is found and is bash" "$bash_bin" -n "$wf/$f.sh" || bad "workflows: no $f step"; done

  wf_run() { # <step> <env...>
    local step="$1"; shift
    : >"$wf/out"; : >"$wf/env"
    (cd "$wf/repo" && env GITHUB_OUTPUT="$wf/out" GITHUB_ENV="$wf/env" RUNNER_TEMP="$wf/t" DEFAULT_BRANCH=main "$@" "$bash_bin" -e "$wf/$step.sh")
  }
  wf_why() { grep -qF -- "$1" "$tmp/out" && ok "  ... as $1" || bad "  ... not for '$1': $(cat "$tmp/out" "$tmp/err")"; }
  wf_by_hand() { # <mode> <version> <commit> [<ref>] [<sha it runs on>]
    wf_run version GITHUB_EVENT_NAME=workflow_dispatch GITHUB_REF="${4:-refs/heads/main}" GITHUB_REF_NAME=main GITHUB_SHA="${5:-$wf_head}" INPUT_MODE="$1" INPUT_VERSION="$2" INPUT_COMMIT="$3"
  }
  exits "release.yml by hand: main's head, its version" 0 wf_by_hand release 1.2.3 "$wf_head"
  grep -qx dry_run=false "$wf/out" && grep -qx tag=v1.2.3 "$wf/out" && grep -qx "commit_sha=$wf_head" "$wf/out" && ok "  ... is a release of that commit" || bad "  ... $(cat "$wf/out")"
  exits "release.yml by hand: dry_run needs nothing said" 0 wf_by_hand dry_run "" ""
  grep -qx dry_run=true "$wf/out" && ok "  ... and is a dry run" || bad "  ... $(cat "$wf/out")"
  exits "release.yml by hand: dry_run stays one whatever else is said" 0 wf_by_hand dry_run 1.2.3 "$wf_head"
  grep -qx dry_run=true "$wf/out" && ok "  ... a dry run" || bad "  ... $(cat "$wf/out")"
  exits "release.yml by hand: no version" 1 wf_by_hand release "" "$wf_head"
  exits "release.yml by hand: another version than the tree's" 1 wf_by_hand release 1.2.4 "$wf_head"
  exits "release.yml by hand: a Redpill version" 1 wf_by_hand release 1.2.3-redpill.1 "$wf_head"
  exits "release.yml by hand: a Redpill version in capitals" 1 wf_by_hand release 1.2.3-RedPill.1 "$wf_head"
  grep -q "Redpill build's" "$tmp/out" && ok "  ... told as one" || bad "  ... $(cat "$tmp/out")"
  exits "release.yml by hand: no commit" 1 wf_by_hand release 1.2.3 ""
  exits "release.yml by hand: a short commit" 1 wf_by_hand release 1.2.3 "$(printf %s "$wf_head" | cut -c1-12)"
  exits "release.yml by hand: a commit in capitals" 1 wf_by_hand release 1.2.3 "$(printf %s "$wf_head" | tr a-f A-F | sed 's/^./A/')"
  exits "release.yml by hand: another commit than it runs on" 1 wf_by_hand release 1.2.3 "$wf_old"
  exits "release.yml by hand: another branch" 1 wf_by_hand release 1.2.3 "$wf_head" refs/heads/wip
  exits "release.yml by hand: a tag" 1 wf_by_hand release 1.2.3 "$wf_head" refs/tags/v1.2.3
  exits "release.yml by hand: no such mode" 1 wf_by_hand Release 1.2.3 "$wf_head"
  exits "release.yml: any other event" 1 wf_run version GITHUB_EVENT_NAME=schedule GITHUB_REF=refs/heads/main GITHUB_REF_NAME=main GITHUB_SHA="$wf_head" INPUT_MODE= INPUT_VERSION= INPUT_COMMIT=

  wf_free() { wf_run free TAG="${3:-v1.2.3}" GITHUB_REF="${2-refs/heads/main}" GITHUB_SHA="$1"; } # <commit> [<ref>] [<tag>]
  exits "release.yml by hand: no such tag yet" 0 wf_free "$wf_head"
  git -C "$wf/origin.git" tag v1.2.3 "$wf_old"
  exits "release.yml by hand: the tag is another commit's" 1 wf_free "$wf_head"
  git -C "$wf/origin.git" tag -f v1.2.3 "$wf_head" >/dev/null
  exits "release.yml by hand: the tag is this commit's" 0 wf_free "$wf_head"
  git -C "$wf/origin.git" -c user.name=T -c user.email=t@example.com -c tag.gpgsign=false tag -f -a -m x v1.2.3 "$wf_head" >/dev/null
  exits "release.yml by hand: the tag is this commit's, and annotated" 1 wf_free "$wf_head"
  git -C "$wf/origin.git" tag -d v1.2.3 >/dev/null
  git -C "$wf/origin.git" tag v1.2.30 "$wf_old"
  exits "release.yml by hand: another tag that starts the same" 0 wf_free "$wf_head"
  git -C "$wf/origin.git" tag -d v1.2.30 >/dev/null
  g remote set-url origin "$wf/none.git"
  exits "release.yml by hand: origin does not answer" 128 wf_free "$wf_head"
  g remote set-url origin "$wf/origin.git"
  g checkout -q -b side && g commit -q --allow-empty -m side
  wf_side="$(g rev-parse HEAD)"
  exits "release.yml by hand: a commit that is not on main" 1 wf_free "$wf_side"
  g push -q origin side
  exits "release.yml by hand: a commit on another branch, run from it" 1 wf_free "$wf_side" refs/heads/side
  wf_why "runs from main or release/v1.2.3, not refs/heads/side"

  # A release cut from an earlier commit: release/v1.2.3, from before main's
  # head, with a commit of its own. That commit names another maintainer's key,
  # which nothing may take from it.
  wf_branch() { # <tag> [<commit>]: origin's release/<tag>, there or not
    if [ -n "${2:-}" ]; then g push -qf origin "$2:refs/heads/release/$1"; else git -C "$wf/origin.git" update-ref -d "refs/heads/release/$1"; fi
  }
  g checkout -q --detach "$wf_old"
  echo "t@example.com namespaces=\"git\" $(cut -d' ' -f1,2 "$wf/other.pub")" >>"$wf/repo/pill/scripts/maintainers_allowed_signers"
  g commit -qam "the release's own"
  wf_rel="$(g rev-parse HEAD)" wf_orphan="$(g commit-tree -m orphan 'HEAD^{tree}')"
  exits "release.yml by hand: its release branch" 0 wf_by_hand release 1.2.3 "$wf_rel" refs/heads/release/v1.2.3 "$wf_rel"
  grep -qx dry_run=false "$wf/out" && grep -qx tag=v1.2.3 "$wf/out" && grep -qx "commit_sha=$wf_rel" "$wf/out" && ok "  ... is a release of that commit" || bad "  ... $(cat "$wf/out")"
  exits "release.yml by hand: its release branch, moved since" 1 wf_by_hand release 1.2.3 "$wf_rel" refs/heads/release/v1.2.3 "$wf_head"
  wf_why "refs/heads/release/v1.2.3 has moved"
  for ref in refs/heads/release/v1.2.4 refs/heads/release/v1.2.30 refs/heads/release/v1.2.3-redpill.1 refs/heads/release/foo refs/heads/release/v1.2.3/x \
    refs/heads/release/1.2.3 refs/heads/release/ refs/heads/release-hold/v1.2.3 refs/heads/wip/release/v1.2.3 refs/tags/release/v1.2.3 release/v1.2.3; do
    exits "release.yml by hand: from $ref" 1 wf_by_hand release 1.2.3 "$wf_rel" "$ref" "$wf_rel"
    wf_why "runs from main or release/v1.2.3, not $ref"
  done
  exits "release.yml by hand: a Redpill version, from its release branch" 1 wf_by_hand release 1.2.3-redpill.1 "$wf_rel" refs/heads/release/v1.2.3-redpill.1 "$wf_rel"
  wf_why "Redpill build's"
  for v in 1.2.3-rc..1 1.2.3-.1 1.2.3-rc. 1.2.3- 1.2 1.2.3/x '1.2.3 ' '*' $'1.2.3\nx'; do
    exits "release.yml by hand: version $(printf %q "$v")" 1 wf_by_hand release "$v" "$wf_rel" "refs/heads/release/v$v" "$wf_rel"
    wf_why "is not a version"
    exits "release.yml: a dry run of version $(printf %q "$v")" 1 wf_by_hand dry_run "$v" ""
    wf_why "is not a version"
  done

  wf_on="refs/heads/release/v1.2.3"
  exits "release.yml by hand: a release branch origin has not" 1 wf_free "$wf_rel" "$wf_on"
  wf_why "origin has no release/v1.2.3"
  git -C "$wf/origin.git" fetch -q "$wf/repo" "$wf_rel:refs/tags/release/v1.2.3"
  exits "release.yml by hand: a tag of the release branch's name" 1 wf_free "$wf_rel" "$wf_on"
  wf_why "origin has no release/v1.2.3"
  git -C "$wf/origin.git" update-ref -d refs/tags/release/v1.2.3
  wf_branch v1.2.3 "$wf_rel"
  exits "release.yml by hand: a commit on its release branch, from an earlier one of main's" 0 wf_free "$wf_rel" "$wf_on"
  exits "release.yml by hand: ... run from main" 1 wf_free "$wf_rel"
  wf_why "is not on main"
  exits "release.yml by hand: ... run from another version's" 1 wf_free "$wf_rel" refs/heads/release/v1.2.4
  wf_why "runs from main or release/v1.2.3, not refs/heads/release/v1.2.4"
  exits "release.yml by hand: ... run from a ref that is not said" 1 wf_free "$wf_rel" ""
  wf_why "not <unset>"
  wf_unset() { (unset GITHUB_REF; wf_run free TAG=v1.2.3 GITHUB_SHA="$wf_rel"); }
  exits "release.yml by hand: ... run from no ref at all" 1 wf_unset
  wf_why "not <unset>"
  exits "release.yml by hand: ... for a Redpill tag" 1 wf_free "$wf_rel" refs/heads/release/v1.2.3-RedPill.1 v1.2.3-RedPill.1
  wf_why "Redpill build's"
  exits "release.yml by hand: ... for no version's tag" 1 wf_free "$wf_rel" refs/heads/release/v1.2.3-rc..1 v1.2.3-rc..1
  wf_why "is not a release tag"
  git -C "$wf/origin.git" tag v1.2.3 "$wf_head"
  exits "release.yml by hand: ... and the tag another commit's" 1 wf_free "$wf_rel" "$wf_on"
  wf_why "v1.2.3 is already $wf_head"
  git -C "$wf/origin.git" tag -d v1.2.3 >/dev/null
  g checkout -q --detach "$wf_side"
  exits "release.yml by hand: a commit that is not on the release branch" 1 wf_free "$wf_side" "$wf_on"
  wf_why "is not on release/v1.2.3"
  g checkout -q --detach "$wf_orphan"
  wf_branch v1.2.3 "$wf_orphan"
  exits "release.yml by hand: a release branch with none of main's history" 1 wf_free "$wf_orphan" "$wf_on"
  wf_why "shares no history with main"
  wf_branch v1.2.3
  g checkout -q main

  # The hold and the tag, on an origin that refuses what GitHub refuses
  # GITHUB_TOKEN: a new ref at a commit that is no ref's own, once main has
  # other workflow files than the commit.
  wf_step release.yml "A branch at the commit" >"$wf/hold.sh"
  wf_step release.yml "The tag of a release started by hand" >"$wf/tag.sh"
  for f in hold tag; do [ -s "$wf/$f.sh" ] && check "workflows: the $f step is found and is bash" "$bash_bin" -n "$wf/$f.sh" || bad "workflows: no $f step"; done
  mkdir -p "$wf/stub"
  printf '#!/bin/sh\n[ "$*" = "auth setup-git" ]\n' >"$wf/stub/gh"
  chmod 755 "$wf/stub/gh"
  git clone -q --bare "$wf/origin.git" "$wf/strict.git"
  cat >"$wf/strict.git/hooks/pre-receive" <<'HOOK'
#!/bin/sh
while read -r old new ref; do
  case "$new" in *[!0]*) ;; *) continue ;; esac
  [ -z "$(git for-each-ref --points-at "$new")" ] || continue
  [ "$(git rev-parse -q --verify "$new:.github/workflows")" = "$(git rev-parse -q --verify "refs/heads/main:.github/workflows")" ] \
    || { echo "refusing to allow a GitHub App to create or update workflow without 'workflows' permission" >&2; exit 1; }
done
HOOK
  chmod 755 "$wf/strict.git/hooks/pre-receive"
  git clone -q "$wf/strict.git" "$wf/work" 2>/dev/null
  git -C "$wf/work" checkout -q --detach "$wf_head"
  wf_moves() { # main goes on, with another workflow file (as a member pushes it: past the hook)
    local blob tree
    blob="$(echo moved | git -C "$wf/strict.git" hash-object -w --stdin)"
    tree="$(GIT_DIR="$wf/strict.git" GIT_INDEX_FILE="$wf/index" sh -c "git read-tree main && git update-index --add --cacheinfo 100644,$blob,.github/workflows/x.yml && git write-tree")"
    git -C "$wf/strict.git" update-ref refs/heads/main "$(git -C "$wf/strict.git" -c user.name=T -c user.email=t@example.com -c commit.gpgsign=false commit-tree -p main -m moved "$tree")"
  }
  wf_ref() { git -C "$wf/strict.git" rev-parse -q --verify "refs/$1" || echo none; }
  wf_do() { (cd "$wf/work" && env PATH="$wf/stub:$PATH" TAG="${2:-v2.0.0}" COMMIT_SHA="${3:-$wf_head}" "$bash_bin" -e "$wf/$1.sh"); } # <step> [<tag>] [<commit>]
  exits "release.yml by hand: the commit is held while it is main's" 0 wf_do hold
  [ "$(wf_ref heads/release-hold/v2.0.0)" = "$wf_head" ] && ok "  ... by a branch at it" || bad "  ... $(wf_ref heads/release-hold/v2.0.0)"
  wf_moves
  exits "release.yml by hand: a workflow file changes on main, and it is tagged all the same" 0 wf_do tag
  [ "$(wf_ref tags/v2.0.0)" = "$wf_head" ] && [ "$(wf_ref heads/release-hold/v2.0.0)" = none ] && ok "  ... at the commit, and held no more" || bad "  ... $(wf_ref tags/v2.0.0) $(wf_ref heads/release-hold/v2.0.0)"
  exits "release.yml by hand: the tag there already, the job run again" 0 wf_do tag
  git -C "$wf/strict.git" update-ref -d refs/tags/v2.0.0
  exits "release.yml by hand: with nothing held, it would be refused" 1 wf_do tag
  grep -q "refusing to allow" "$tmp/err" && [ "$(wf_ref tags/v2.0.0)" = none ] && ok "  ... as GitHub refuses it" || bad "  ... $(cat "$tmp/err")"
  exits "release.yml by hand: held too late, it is told at once" 1 wf_do hold v2.0.1
  git -C "$wf/strict.git" update-ref refs/tags/v2.0.0 "$wf_old"
  exits "release.yml by hand: a tag made at another commit meanwhile" 1 wf_do tag
  [ "$(wf_ref tags/v2.0.0)" = "$wf_old" ] && ok "  ... is not moved" || bad "  ... $(wf_ref tags/v2.0.0)"
  git -C "$wf/strict.git" -c user.name=T -c user.email=t@example.com -c tag.gpgsign=false tag -f -a -m x v2.0.0 "$wf_head" >/dev/null
  exits "release.yml by hand: an annotated tag made at it meanwhile" 1 wf_do tag
  # The same of a release branch's commit, main's workflow files being others
  # from the start, and the branch itself gone on before the tag is made.
  git -C "$wf/strict.git" update-ref -d refs/tags/v2.0.0
  wf_cut() { git -C "$wf/strict.git" -c user.name=T -c user.email=t@example.com -c commit.gpgsign=false commit-tree -p "$1" -m cut "$1^{tree}"; }
  wf_cut1="$(wf_cut "$wf_old")"
  git -C "$wf/strict.git" update-ref refs/heads/release/v2.0.0 "$wf_cut1"
  git -C "$wf/work" fetch -q origin && git -C "$wf/work" checkout -q --detach "$wf_cut1"
  exits "release.yml by hand: a release branch's commit is held" 0 wf_do hold v2.0.0 "$wf_cut1"
  [ "$(wf_ref heads/release-hold/v2.0.0)" = "$wf_cut1" ] && ok "  ... by a branch at it" || bad "  ... $(wf_ref heads/release-hold/v2.0.0)"
  git -C "$wf/strict.git" update-ref refs/heads/release/v2.0.0 "$(wf_cut "$wf_cut1")"
  wf_moves
  exits "release.yml by hand: ... and tagged, though both branches have moved" 0 wf_do tag v2.0.0 "$wf_cut1"
  [ "$(wf_ref tags/v2.0.0)" = "$wf_cut1" ] && [ "$(wf_ref heads/release-hold/v2.0.0)" = none ] && ok "  ... at the commit, and held no more" || bad "  ... $(wf_ref tags/v2.0.0) $(wf_ref heads/release-hold/v2.0.0)"
  [ "$(wf_ref heads/release/v2.0.0)" != none ] && ok "  ... its release branch left as it is" || bad "  ... its release branch is gone"

  # The tag as GitHub makes it (no signature), a maintainer's, another's.
  wf_tag() { # <name> <commit> [<key>]
    git -C "$wf/repo" tag -d "$1" >/dev/null 2>&1
    if [ -n "${3:-}" ]; then g -c gpg.format=ssh -c user.signingkey="$3" tag -s -m "$1" "$1" "$2"; else g tag "$1" "$2"; fi
    g push -qf origin "refs/tags/$1"
  }
  # A signed tag pushed: release.yml's own check.
  wf_push() { wf_run push GITHUB_REF_NAME="${1:-v1.2.3}" GITHUB_SHA="${2:-$(g rev-parse "refs/tags/${1:-v1.2.3}^{commit}")}"; } # [<tag>] [<commit>]
  wf_tag v1.2.3 "$wf_head" "$wf/maintainer"
  exits "push: a maintainer's tag on main" 0 wf_push
  exits "push: ... that has moved since" 1 wf_push v1.2.3 "$wf_old"
  wf_why "the tag moved"
  wf_tag v1.2.3 "$wf_head"
  exits "push: a tag with no signature" 1 wf_push
  wf_why "lightweight tag"
  wf_tag v1.2.3 "$wf_head" "$wf/other"
  exits "push: a tag signed by someone else" 1 wf_push
  wf_why "does not verify"
  wf_tag v1.2.3-rc..1 "$wf_head" 2>/dev/null
  exits "push: no version's tag" 1 wf_push v1.2.3-rc..1 "$wf_head"
  wf_why "is not a release tag"
  wf_tag v1.2.3 "$wf_side" "$wf/maintainer"
  exits "push: a maintainer's, on neither main nor a release branch" 1 wf_push
  wf_why "origin has no release/v1.2.3"
  # A tag that git would read `origin/main` as, before the branch.
  g tag origin/main "$wf_side"
  exits "push: ... with a tag named origin/main there" 1 wf_push
  g tag -d origin/main >/dev/null
  wf_branch v1.2.3 "$wf_rel"
  exits "push: a maintainer's, not on the release branch there is" 1 wf_push
  wf_why "is not on main or release/v1.2.3"
  wf_tag v1.2.3 "$wf_rel" "$wf/maintainer"
  exits "push: a maintainer's tag on its release branch" 0 wf_push
  wf_tag v1.2.3 "$wf_rel"
  exits "push: ... with no signature" 1 wf_push
  wf_why "lightweight tag"
  wf_tag v1.2.3 "$wf_rel" "$wf/other"
  exits "push: ... signed by a key the release branch alone names" 1 wf_push
  wf_why "does not verify"
  wf_tag v1.2.4 "$wf_rel" "$wf/maintainer"
  exits "push: a maintainer's tag on another version's release branch" 1 wf_push v1.2.4
  wf_why "origin has no release/v1.2.4"
  wf_tag v1.2.3-redpill.1 "$wf_rel" "$wf/maintainer"
  wf_branch v1.2.3-redpill.1 "$wf_rel"
  exits "push: a Redpill tag on a release branch of its name" 1 wf_push v1.2.3-redpill.1
  wf_why "Redpill build's"
  wf_branch v1.2.3 "$wf_orphan"
  wf_tag v1.2.3 "$wf_orphan" "$wf/maintainer"
  exits "push: a maintainer's, on a release branch with none of main's history" 1 wf_push
  wf_why "shares no history with main"
  wf_branch v1.2.3

  for step in mirror pages; do
    wf_says() { wf_run "$step" TAG="${1:-v1.2.3}"; }
    wf_tag v1.2.3 "$wf_head" "$wf/maintainer"
    exits "$step: a maintainer's tag" 0 wf_says
    grep -qx signed=true "$wf/out" && ok "  ... needs nothing more" || bad "  ... $(cat "$wf/out")"
    wf_tag v1.2.3 "$wf_head"
    exits "$step: a tag with no signature" 0 wf_says
    grep -qx signed=false "$wf/out" && cat "$wf/out" "$wf/env" | grep -qi "^tag_sha=$wf_head\$" && ok "  ... is left to the signed manifest, for its commit" || bad "  ... $(cat "$wf/out" "$wf/env")"
    wf_tag v1.2.3 "$wf_head" "$wf/other"
    exits "$step: a tag signed by someone else" 1 wf_says
    wf_tag v1.2.3 "$wf_side"
    exits "$step: a tag that is not on main" 1 wf_says
    wf_tag v1.2.3 "$wf_side" "$wf/maintainer"
    exits "$step: a maintainer's, not on main" 1 wf_says
    wf_why "origin has no release/v1.2.3"
    wf_branch v1.2.3 "$wf_rel"
    exits "$step: ... nor on the release branch there is" 1 wf_says
    wf_why "is not on the default branch or release/v1.2.3"
    wf_tag v1.2.3 "$wf_rel" "$wf/maintainer"
    exits "$step: a maintainer's tag on its release branch" 0 wf_says
    grep -qx signed=true "$wf/out" && cat "$wf/out" "$wf/env" | grep -qi "^tag_sha=$wf_rel\$" && ok "  ... needs nothing more" || bad "  ... $(cat "$wf/out" "$wf/env")"
    wf_tag v1.2.3 "$wf_rel"
    exits "$step: a tag with no signature on its release branch" 0 wf_says
    grep -qx signed=false "$wf/out" && cat "$wf/out" "$wf/env" | grep -qi "^tag_sha=$wf_rel\$" && ok "  ... is left to the signed manifest, for its commit" || bad "  ... $(cat "$wf/out" "$wf/env")"
    wf_tag v1.2.3 "$wf_rel" "$wf/other"
    exits "$step: a tag signed by a key the release branch alone names" 1 wf_says
    wf_why "does not verify"
    wf_tag v1.2.4 "$wf_rel"
    exits "$step: a tag on another version's release branch" 1 wf_says v1.2.4
    wf_why "origin has no release/v1.2.4"
    wf_tag v1.2.3-redpill.1 "$wf_rel" "$wf/maintainer"
    wf_branch v1.2.3-redpill.1 "$wf_rel"
    exits "$step: a Redpill tag on a release branch of its name" 1 wf_says v1.2.3-redpill.1
    wf_why "Redpill build's"
    exits "$step: no version's tag" 1 wf_says v1.2.3-rc..1
    wf_why "is not a release tag"
    wf_branch v1.2.3 "$wf_orphan"
    for key in "" "$wf/maintainer"; do
      wf_tag v1.2.3 "$wf_orphan" "$key"
      exits "$step: a tag on a release branch with none of main's history${key:+, a maintainer\'s}" 1 wf_says
      wf_why "shares no history with the default branch"
    done
    wf_branch v1.2.3
  done
  # What then stands in for the signature: the manifest a YubiKey signed
  # (pill-release's to say, a stand-in here), of this very tag and commit.
  if command -v jq >/dev/null 2>&1; then
    wf_step mirror.yml "Verify the manifest and every artifact" >"$wf/verify.sh"
    wf_step deploy-app-pages.yml "\"An unsigned tag: the release's YubiKey-signed manifest names its commit\"" >"$wf/unsigned.sh"
    for f in verify unsigned; do [ -s "$wf/$f.sh" ] && check "workflows: the $f step is found and is bash" "$bash_bin" -n "$wf/$f.sh" || bad "workflows: no $f step"; done
    mkdir -p "$wf/bin" "$wf/repo/dist" "$wf/repo/pill/target/release"
    ln -s . "$wf/repo/trusted"
    # Refuses what is asked with the text of <workflows>/unverified in it: all, where it is empty.
    cat >"$wf/repo/pill/target/release/pill-release" <<FAKE
#!/bin/sh
echo "\$*" >>"$wf/pr-calls"
[ -e "$wf/unverified" ] || exit 0
case "\$*" in *"\$(cat "$wf/unverified")"*) exit 1 ;; esac
FAKE
    printf '#!/bin/sh\nexit 0\n' >"$wf/bin/cargo"
    # gh release download <tag> … --dir <dir>, the last word.
    # Its attestation verify: refused where <workflows>/unattested has text of
    # what is asked.
    cat >"$wf/bin/gh" <<FAKE
#!/bin/sh
[ "\$1" != --version ] || { cat "$wf/gh-version"; exit 0; }
if [ "\$1" = attestation ]; then
  echo "\$*" >>"$wf/gh-calls"
  [ ! -e "$wf/unattested" ] || case "\$*" in *"\$(cat "$wf/unattested")"*) exit 1 ;; esac
  exit 0
fi
for to; do :; done
mkdir -p "\$to" && cp "$wf/repo/dist/manifest.json" "$wf/repo/dist/manifest.json.sig" "\$to/"
FAKE
    chmod 755 "$wf/bin/"* "$wf/repo/pill/target/release/pill-release"
    : >"$wf/repo/dist/manifest.json.sig"
    printf 'gh version 2.102.0 (2026-09-29)\nhttps://github.com/cli/cli/releases/tag/v2.102.0\n' >"$wf/gh-version"
    wf_manifest() { # <version> <channel> <commit>
      printf '{"version":"%s","channel":"%s","commit":"%s","manifest_seq":3,"published_at":5,"expires_at":9,"artifacts":[{"name":"a.tar.gz"}]}\n' "$1" "$2" "$3" >"$wf/repo/dist/manifest.json"
    }
    for step in verify unsigned; do
      wf_stands() { wf_run "$step" PATH="$wf/bin:$PATH" TAG=v1.2.3 TAG_SHA="$wf_head" TAG_SIGNED="${1-false}" GITHUB_REPOSITORY=o/r HOSTED_ONLY="${2-true}"; }
      wf_manifest 1.2.3 stable "$wf_head"
      exits "$step: an unsigned tag, its manifest naming its commit" 0 wf_stands
      : >"$wf/unverified"
      exits "$step: ... that does not verify" 1 wf_stands
      rm -f "$wf/unverified"
      wf_manifest 1.2.3 stable "$wf_old"
      exits "$step: ... naming another commit" 1 wf_stands
      wf_manifest 1.2.3 stable "$(printf %s "$wf_head" | cut -c1-12)"
      exits "$step: ... naming a short commit" 1 wf_stands
      wf_manifest 1.2.3 stable ""
      exits "$step: ... naming none" 1 wf_stands
      wf_manifest 1.2.3 redpill "$wf_head"
      exits "$step: ... of redpill" 1 wf_stands
      wf_manifest 1.2.4 stable "$wf_head"
      exits "$step: ... of another version" 1 wf_stands
    done
    grep -q "^verify --now 5 --channel stable " "$wf/pr-calls" && ok "unsigned: verified as of when it was published" || bad "unsigned: $(cat "$wf/pr-calls")"
    printf '{"version":"1.2.3","channel":"stable","commit":"%s"}\n' "$wf_head" >"$wf/repo/dist/manifest.json"
    exits "unsigned: ... which it must say" 1 wf_stands

    # And every file's SLSA provenance: release.yml's, of the tag's commit.
    step=verify
    wf_manifest 1.2.3 stable "$wf_head"
    wf_by="--repo o/r --signer-workflow o/r/.github/workflows/release.yml --source-digest $wf_head"
    wf_asked() { [ "$(cat "$wf/gh-calls")" = "$(printf '%s\n' "$@")" ] && ok "  ... asked of each" || bad "  ... asked: $(cat "$wf/gh-calls")"; }
    rm -f "$wf/gh-calls"
    exits "mirror: each artifact's provenance, on a hosted runner" 0 wf_stands
    wf_asked "attestation verify dist/a.tar.gz $wf_by --deny-self-hosted-runners"
    rm -f "$wf/gh-calls"
    exits "mirror: ... or any runner while the repository is private" 0 wf_stands false false
    wf_asked "attestation verify dist/a.tar.gz $wf_by"
    exits "mirror: ... and never without saying which" 1 wf_stands false ""
    echo x >"$wf/repo/dist/SHA256SUMS"; echo '{}' >"$wf/repo/dist/slsa-provenance.sigstore.json"
    rm -f "$wf/gh-calls"
    exits "mirror: the sums' too, and by the bundle released with them" 0 wf_stands true
    wf_with=" --bundle dist/slsa-provenance.sigstore.json"
    wf_asked "attestation verify dist/a.tar.gz $wf_by --deny-self-hosted-runners" "attestation verify dist/a.tar.gz $wf_by --deny-self-hosted-runners$wf_with" \
      "attestation verify dist/SHA256SUMS $wf_by --deny-self-hosted-runners" "attestation verify dist/SHA256SUMS $wf_by --deny-self-hosted-runners$wf_with"
    for no in dist/a.tar.gz dist/SHA256SUMS --bundle; do
      echo "$no" >"$wf/unattested"
      exits "mirror: a maintainer's tag, refused with no provenance ($no)" 1 wf_stands true
    done
    rm -f "$wf/unattested" "$wf/repo/dist/SHA256SUMS" "$wf/repo/dist/slsa-provenance.sigstore.json"
    # A newer Sigstore root, by the release keys: with its signature, or neither.
    sg=sigstore-trusted-root.json
    wf_root_asked() { grep -cxF "sigstore-root verify --root pill/crates/release/keys/root.json dist/$sg" "$wf/pr-calls"; }
    : >"$wf/pr-calls"
    exits "mirror: a release with no Sigstore root" 0 wf_stands true
    [ "$(wf_root_asked)" = 0 ] && ok "  ... is asked of none" || bad "  ... asked: $(cat "$wf/pr-calls")"
    echo '{}' >"$wf/repo/dist/$sg"; echo sig >"$wf/repo/dist/$sg.sig"
    : >"$wf/pr-calls"
    exits "mirror: a release with a Sigstore root and its signature" 0 wf_stands true
    [ "$(wf_root_asked)" = 1 ] && ok "  ... checked by the default branch's keys" || bad "  ... asked: $(cat "$wf/pr-calls")"
    echo "sigstore-root verify" >"$wf/unverified"
    exits "mirror: ... that does not verify" 1 wf_stands true
    rm -f "$wf/unverified"
    for f in "$sg" "$sg.sig"; do
      mv "$wf/repo/dist/$f" "$wf/kept"; : >"$wf/pr-calls"
      exits "mirror: ... without its $f" 1 wf_stands true
      [ "$(wf_root_asked)" = 0 ] && ok "  ... refused for that" || bad "  ... asked: $(cat "$wf/pr-calls")"
      mv "$wf/kept" "$wf/repo/dist/$f"
    done
    rm -f "$wf/repo/dist/$sg" "$wf/repo/dist/$sg.sig"
    # By a gh that matches the whole of the workflow's name: 2.102.0 on.
    for v in 2.102.0:0 2.102.1:0 2.107.0:0 2.1000.0:0 3.0.0:0 2.101.0:1 2.97.0:1 2.45.0:1 1.200.0:1 DEV:1 :1; do
      echo "gh version ${v%:*} (2026-12-10)" >"$wf/gh-version"; rm -f "$wf/gh-calls"
      exits "mirror: gh ${v%:*}" "${v#*:}" wf_stands true
      [ "${v#*:}" = 0 ] || { [ ! -e "$wf/gh-calls" ] && ok "  ... is not asked" || bad "  ... is asked: $(cat "$wf/gh-calls")"; }
    done
    echo 'gh version 2.107.0 (2026-12-10)' >"$wf/gh-version"
    # The bundle is written as JSON, before the manifest that is read first.
    wf_step mirror.yml "Mirror to R2" >"$wf/r2.sh"
    # A bucket of its own: what is read back is what was put at that key, and
    # a file that is not there, on either side, is an error. One whose key ends
    # as <workflows>/garbled says is not kept as it was put.
    cat >"$wf/bin/aws" <<FAKE
#!/bin/sh
echo "\$*" >>"$wf/aws-calls"
case "\$3" in
  s3://*) cp "$wf/r2/\${3#s3://}" "\$4" ;;
  *) to="$wf/r2/\${4#s3://}"; mkdir -p "\${to%/*}" && cp "\$3" "\$to"
    [ ! -e "$wf/garbled" ] || case "\$to" in *"\$(cat "$wf/garbled")") echo x >>"\$to" ;; esac ;;
esac
FAKE
    chmod 755 "$wf/bin/aws"
    echo a.tar.gz >"$wf/t/names"; echo tarball >"$wf/repo/dist/a.tar.gz"
    # The installers, where the step before this one leaves them.
    mkdir -p "$wf/t/installers"
    for f in install.sh install.ps1; do echo "the $f" >"$wf/t/installers/$f"; done
    # The keys written, in turn.
    wf_puts() { awk '$4 ~ /^s3:/ { sub("^s3://b/", "", $4); print $4 }' "$wf/aws-calls"; }
    wf_put_in_turn() { [ "$(wf_puts)" = "$(printf '%s\n' "$@")" ] && ok "  ... each in its turn" || bad "  ... put: $(wf_puts | tr '\n' ' ')"; }
    wf_r2() { : >"$wf/aws-calls"; rm -rf "$wf/r2"; wf_run r2 PATH="$wf/bin:$PATH" AWS_ACCESS_KEY_ID=k R2_ENDPOINT=https://r2 BUCKET=b PUBLIC_BASE=p TAG=v1.2.3 CHANNEL=stable MOVE=true CARRIED=false GITHUB_STEP_SUMMARY="$wf/summary"; }
    exits "mirror: a release with no bundle is still mirrored" 0 wf_r2
    ! grep -q slsa-provenance "$wf/aws-calls" && ok "  ... without one" || bad "  ... $(cat "$wf/aws-calls")"
    wf_put_in_turn v1.2.3/a.tar.gz v1.2.3/install.sh v1.2.3/install.ps1 v1.2.3/manifest.json.sig v1.2.3/manifest.json \
      channels/stable.json.sig channels/stable.json channels/stable/install.sh channels/stable/install.ps1
    for f in install.sh install.ps1; do
      cmp -s "$wf/t/installers/$f" "$wf/r2/b/v1.2.3/$f" && cmp -s "$wf/t/installers/$f" "$wf/r2/b/channels/stable/$f" \
        && ok "  ... $f byte for byte, its own and pill.dev's" || bad "  ... $f: $(cat "$wf/aws-calls")"
    done
    echo '{}' >"$wf/repo/dist/slsa-provenance.sigstore.json"
    exits "mirror: a release with its bundle" 0 wf_r2
    grep -q '^s3 cp dist/slsa-provenance.sigstore.json s3://b/v1.2.3/slsa-provenance.sigstore.json .*--content-type application/json' "$wf/aws-calls" && ok "  ... beside its artifacts, as JSON" || bad "  ... $(cat "$wf/aws-calls")"
    wf_put_in_turn v1.2.3/a.tar.gz v1.2.3/install.sh v1.2.3/install.ps1 v1.2.3/slsa-provenance.sigstore.json v1.2.3/manifest.json.sig v1.2.3/manifest.json \
      channels/stable.json.sig channels/stable.json channels/stable/install.sh channels/stable/install.ps1
    # A newer Sigstore root: both files beside the bundle, before the manifest
    # that names the release, and read back.
    echo '{"root":1}' >"$wf/repo/dist/$sg"; echo "its signatures" >"$wf/repo/dist/$sg.sig"
    exits "mirror: a release with its bundle and a Sigstore root" 0 wf_r2
    wf_put_in_turn v1.2.3/a.tar.gz v1.2.3/install.sh v1.2.3/install.ps1 v1.2.3/slsa-provenance.sigstore.json "v1.2.3/$sg" "v1.2.3/$sg.sig" v1.2.3/manifest.json.sig v1.2.3/manifest.json \
      channels/stable.json.sig channels/stable.json channels/stable/install.sh channels/stable/install.ps1
    for f in "$sg application/json" "$sg.sig text/plain"; do
      kind="${f#* }" f="${f% *}"
      grep -qF "s3 cp dist/$f s3://b/v1.2.3/$f --endpoint-url https://r2 --cache-control public, max-age=31536000, immutable --content-type $kind " "$wf/aws-calls" && ok "  ... $f, for good, as $kind" || bad "  ... $f: $(cat "$wf/aws-calls")"
      grep -q "^s3 cp s3://b/v1.2.3/$f " "$wf/aws-calls" && cmp -s "$wf/repo/dist/$f" "$wf/r2/b/v1.2.3/$f" && ok "  ... $f read back" || bad "  ... $f: $(cat "$wf/aws-calls")"
    done
    for f in "$sg" "$sg.sig"; do
      echo "/$f" >"$wf/garbled"
      exits "mirror: $f not read back as it was put" 1 wf_r2
      ! wf_puts | grep -q 'manifest\|channels/' && ok "  ... names no release" || bad "  ... put: $(wf_puts | tr '\n' ' ')"
      rm -f "$wf/garbled"
      mv "$wf/repo/dist/$f" "$wf/kept"
      exits "mirror: a Sigstore root without its $f" 1 wf_r2
      ! wf_puts | grep -q 'sigstore-trusted-root\|manifest\|channels/' && ok "  ... is not mirrored, nor the release named" || bad "  ... put: $(wf_puts | tr '\n' ' ')"
      mv "$wf/kept" "$wf/repo/dist/$f"
    done
    rm -f "$wf/repo/dist/$sg" "$wf/repo/dist/$sg.sig"
    rm -f "$wf/repo/dist/slsa-provenance.sigstore.json" "$wf/repo/dist/a.tar.gz"

    # mirror.yml takes a published release that is no prerelease.
    wf_step mirror.yml "Download the published release" >"$wf/download.sh"
    cp "$wf/bin/gh" "$wf/gh-kept"
    for state in "false false:0" "true false:1" "false true:1" "false null:1" ":1"; do
      printf '#!/bin/sh\ncase "$2" in view) echo "%s" ;; esac\n' "${state%:*}" >"$wf/bin/gh"
      exits "mirror: a release whose draft and prerelease are '${state%:*}'" "${state##*:}" wf_run download PATH="$wf/bin:$PATH" TAG=v1.2.3 GITHUB_REPOSITORY=o/r
    done
    cp "$wf/gh-kept" "$wf/bin/gh"
    step=verify
    wf_manifest 1.2.3 stable abc
    exits "verify: a maintainer's tag, whatever commit an older manifest names" 0 wf_stands true
    exits "verify: ... which is not taken when the tag's answer is missing" 1 wf_stands ""
  else
    echo "skip the unsigned tag's manifest: no jq"
  fi
else
  echo "skip the release workflows' gates: no git, ssh-keygen or Python 3.11"
fi

# ------------------------------------------------ check-macos-entitlements.sh
# codesign (macOS alone) takes every entitlements plist git tracks; a plist
# with `--` in a comment (which plutil passes) is refused.
if [ "$(uname -s)" = Darwin ]; then
  check "entitlements: every checked-in plist signs" "$bash_bin" "$here/check-macos-entitlements.sh" --require
  printf '<?xml version="1.0" encoding="UTF-8"?>\n<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">\n<!-- codesign -d --entitlements - -->\n<plist version="1.0"><dict><key>com.apple.security.automation.apple-events</key><true/></dict></plist>\n' >"$tmp/bad.entitlements"
  exits "entitlements: a comment holding -- is refused" 1 "$bash_bin" "$here/check-macos-entitlements.sh" --require "$tmp/bad.entitlements"
else
  check "entitlements: skipped off macOS" "$bash_bin" "$here/check-macos-entitlements.sh"
  exits "entitlements: --require off macOS fails" 1 "$bash_bin" "$here/check-macos-entitlements.sh" --require
fi

echo "installers: $passed passed, $failed failed"
[ "$failed" = 0 ]
