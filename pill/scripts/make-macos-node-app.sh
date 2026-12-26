#!/usr/bin/env bash
# Builds PillNode.app, the macOS host app of a node that runs without the
# desktop app, from a release's
# binaries:
#
#   pill/scripts/make-macos-node-app.sh <bin-dir> <out-dir> --version <v>
#
#   <bin-dir>   build-release.sh's bin/<arch>/: pill-node, cua/cua-driver and
#               cua/cua-cursor-theme (required); pill-shim, pill-zoho-cliq,
#               pill-dropbox-sign, pill-quickbooks, pill-printenv, pill-vm-krun,
#               pill-vm-darwin, pill-vm-net and lib/libkrun.1.dylib when
#               there (the node's helpers, beside it as in Pill.app)
#   <out-dir>   where <out-dir>/PillNode.app is made (an old one is replaced)
#
# Layout (the locked Slice 1 path contract, as Pill.app has it):
#
#   Contents/Info.plist              pill/packaging/macos-node/Info.plist,
#                                    @VERSION@ set (dev.pill.node, "Pill
#                                    Node", LSUIElement, Apple Events' purpose)
#   Contents/Resources/en.lproj/InfoPlist.strings
#                                    the name macOS shows, "Pill Node": without
#                                    it, it shows the file's own, "PillNode"
#   Contents/Resources/icon.icns     Pill's icon (pill/desktop/icons)
#   Contents/MacOS/pill-node         the bundle's executable: the node itself,
#                                    so macOS charges it, and the cua-driver
#                                    it spawns directly, to this one app
#   Contents/MacOS/<helpers>         pill-shim, what the node runs for its
#                                    integrations (pill-zoho-cliq,
#                                    pill-dropbox-sign, pill-quickbooks,
#                                    pill-printenv) and the Isolated VM's programs
#   Contents/Frameworks/libkrun.1.dylib
#   Contents/Helpers/cua-driver, cua-cursor-theme
#   Contents/Resources/LICENSE-cua-driver, THIRD_PARTY_NOTICES-cua-driver.md,
#                    LICENSES-pill-vm-net.txt, LICENSE-libkrun, NOTICE-libkrun
#
# Contents/MacOS holds programs alone: a file there that is not code (a
# licence) makes the bundle's signature fail ("code object is not signed at
# all"), so every licence and notice goes to Contents/Resources.
#
# No launcher in between: launchd (or a person) runs Contents/MacOS/pill-node
# itself, never `open`, which goes through LaunchServices. Signing is
# pill/scripts/macos-sign.sh --node-app's; checking, check-macos-app.sh's.
# Copies keep each file's signature (cp -p). Pure file work: runs anywhere.
# Runs under macOS's /bin/bash 3.2.
set -euo pipefail
export LC_ALL=C

usage() { echo "usage: make-macos-node-app.sh <bin-dir> <out-dir> --version <v>" >&2; exit 2; }
[ "$#" -eq 4 ] || usage
bin_dir="$1" out_dir="$2"
[ "$3" = --version ] || usage
version="${4#v}"
case "$version" in
  [0-9]*.[0-9]*.[0-9]*) ;;
  *) echo "make-macos-node-app.sh: $4 is not a version" >&2; exit 2 ;;
esac
# A version with anything but what a plist and a bundle version may hold
# is refused, never written into the plist.
if printf '%s' "$version" | grep -q '[^0-9A-Za-z.+-]'; then
  echo "make-macos-node-app.sh: $4 is not a version" >&2
  exit 2
fi
here="$(cd "$(dirname "$0")" && pwd)"
pill="$(cd "$here/.." && pwd)"
template="$pill/packaging/macos-node/Info.plist"
names="$pill/packaging/macos-node/en.lproj/InfoPlist.strings"
icon="$pill/desktop/icons/icon.icns"
[ -d "$bin_dir" ] || { echo "make-macos-node-app.sh: no folder at $bin_dir" >&2; exit 1; }
[ -f "$template" ] || { echo "make-macos-node-app.sh: no Info.plist at $template" >&2; exit 1; }
[ -f "$names" ] || { echo "make-macos-node-app.sh: no InfoPlist.strings at $names" >&2; exit 1; }
[ -f "$icon" ] || { echo "make-macos-node-app.sh: no icon at $icon" >&2; exit 1; }
for f in pill-node cua/cua-driver cua/cua-cursor-theme; do
  [ -f "$bin_dir/$f" ] || { echo "make-macos-node-app.sh: $bin_dir has no $f: PillNode.app carries the node and Cua Driver" >&2; exit 1; }
done

mkdir -p "$out_dir"
out_dir="$(cd "$out_dir" && pwd)"
app="$out_dir/PillNode.app"
# Made beside, then moved in: never half an app where the old one was.
work="$(mktemp -d "$out_dir/.PillNode.XXXXXX")"
trap 'rm -rf "$work"' EXIT
new="$work/PillNode.app"
mkdir -p "$new/Contents/MacOS" "$new/Contents/Helpers" "$new/Contents/Resources/en.lproj"

sed "s/@VERSION@/$version/g" "$template" >"$new/Contents/Info.plist"
printf 'APPL????' >"$new/Contents/PkgInfo"
cp "$names" "$new/Contents/Resources/en.lproj/InfoPlist.strings"
cp "$icon" "$new/Contents/Resources/icon.icns"
cp -p "$bin_dir/pill-node" "$new/Contents/MacOS/pill-node"
for f in pill-shim pill-zoho-cliq pill-dropbox-sign pill-quickbooks pill-printenv pill-vm-krun pill-vm-darwin pill-vm-net; do
  [ ! -f "$bin_dir/$f" ] || cp -p "$bin_dir/$f" "$new/Contents/MacOS/$f"
done
for f in LICENSES-pill-vm-net.txt lib/LICENSE-libkrun lib/NOTICE-libkrun; do
  [ ! -f "$bin_dir/$f" ] || cp "$bin_dir/$f" "$new/Contents/Resources/$(basename "$f")"
done
if [ -f "$bin_dir/lib/libkrun.1.dylib" ]; then
  mkdir -p "$new/Contents/Frameworks"
  cp -p "$bin_dir/lib/libkrun.1.dylib" "$new/Contents/Frameworks/libkrun.1.dylib"
fi
for f in cua-driver cua-cursor-theme; do
  cp -p "$bin_dir/cua/$f" "$new/Contents/Helpers/$f"
done
cp "$pill/packaging/cua-driver.LICENSE" "$new/Contents/Resources/LICENSE-cua-driver"
cp "$pill/packaging/cua-driver.THIRD_PARTY_NOTICES.md" "$new/Contents/Resources/THIRD_PARTY_NOTICES-cua-driver.md"

# Fixed modes: programs and folders 0755, the rest 0644.
find "$new" -type d -exec chmod 0755 {} +
find "$new" -type f -exec chmod 0644 {} +
for f in MacOS/pill-node MacOS/pill-shim MacOS/pill-zoho-cliq MacOS/pill-dropbox-sign MacOS/pill-quickbooks MacOS/pill-printenv MacOS/pill-vm-krun MacOS/pill-vm-darwin MacOS/pill-vm-net Helpers/cua-driver Helpers/cua-cursor-theme Frameworks/libkrun.1.dylib; do
  [ ! -f "$new/Contents/$f" ] || chmod 0755 "$new/Contents/$f"
done

rm -rf "$app"
mv "$new" "$app"
echo "made $app (version $version)"
