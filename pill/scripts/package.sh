#!/usr/bin/env bash
# Packs one CLI release tarball, byte for byte the same on every rebuild of a
# commit: pill-v<version>-<os>-<arch>.tar.gz holding one folder of the same
# name, with the binaries, the web app the hub serves (app/), the built-in
# plugins (plugins/: each one's manifest and icon, not its tests), LICENSE and
# README.md; also the Isolated VM's helpers
# (pill-vm-krun with lib/libkrun, on Windows with krun.dll and libkrunfw.dll
# beside it, and pill-vm-darwin on macOS) and libkrun's licence and notice. Cua Driver (cua-driver, from trycua/cua:
# pill/packaging/cua-driver.json, taken from <bin-dir>/cua/) is in a folder of Pill's own, cua/, with its MIT licence (LICENSE-cua-driver)
# and its own third-party notices (THIRD_PARTY_NOTICES-cua-driver.md):
# install.sh puts it in share/pill/cua/, never on PATH, where a person's own
# cua-driver may be.
#
#   SOURCE_DATE_EPOCH=$(git log -1 --pretty=%ct) \
#     pill/scripts/package.sh <version> <os> <arch> <bin-dir> <app-dist> <out-dir>
#
#   os    linux | macos | windows   (windows binaries end in .exe; the tarball is .tar.gz there too:
#                                    Windows 10 and later unpack it with the tar.exe they ship)
#   arch  x86_64 | aarch64 | universal
#
# Deterministic: entries sorted by name, every mtime SOURCE_DATE_EPOCH, owner
# and group 0 with numeric ids, no atime/ctime pax records, modes fixed
# (0755 programs and folders, 0644 the rest), gzip without a name or time.
# Needs GNU tar (gtar on macOS: brew install gnu-tar).
#
# PILL_PACKAGE_ALLOW_MISSING=1 packs whatever binaries exist (dry runs while a
# program is not built yet); otherwise every one of them is required.
set -euo pipefail
export LC_ALL=C
# No AppleDouble (`._*`) files on macOS: neither `cp` nor tar carries a
# file's extended attributes as files of their own into the tarball, where
# one inside PillNode.app would break its code seal once unpacked.
export COPYFILE_DISABLE=1

[ "$#" -eq 6 ] || { echo "usage: package.sh <version> <os> <arch> <bin-dir> <app-dist> <out-dir>" >&2; exit 2; }
version="${1#v}" os="$2" arch="$3" bin_dir="$4" app_dist="$5" out_dir="$6"
[[ "$version" =~ ^[0-9]+\.[0-9]+\.[0-9]+(-[0-9A-Za-z.-]+)?$ ]] || { echo "package.sh: $1 is not a version" >&2; exit 2; }
case "$os" in linux | macos | windows) ;; *) echo "package.sh: os is linux, macos or windows" >&2; exit 2 ;; esac
case "$arch" in x86_64 | aarch64 | universal) ;; *) echo "package.sh: arch is x86_64, aarch64 or universal" >&2; exit 2 ;; esac
[ -n "${SOURCE_DATE_EPOCH:-}" ] || { echo "package.sh: SOURCE_DATE_EPOCH is not set (git log -1 --pretty=%ct)" >&2; exit 2; }

here="$(cd "$(dirname "$0")" && pwd)"
pill="$(cd "$here/.." && pwd)"
repo="$(cd "$pill/.." && pwd)"

# Read whole, then matched: no early-closed pipe under pipefail.
is_gnu_tar() { [[ "$("$1" --version 2>/dev/null)" == *'GNU tar'* ]]; }
tar=tar
is_gnu_tar tar || tar=gtar
is_gnu_tar "$tar" || { echo "package.sh: GNU tar is needed (gtar on macOS)" >&2; exit 2; }

exe=""
[ "$os" = windows ] && exe=".exe"
top="pill-v$version-$os-$arch"
stage="$(mktemp -d)"
trap 'rm -rf "$stage"' EXIT
mkdir -p "$stage/$top"

missing=()
for bin in pill pill-hub pill-node pill-gateway pill-watchdog pill-dictation-worker pill-shim pill-sendblue pill-linq pill-zoho-cliq pill-dropbox-sign pill-quickbooks pill-printenv pill-photon pill-whatsapp pill-telegram pill-sandbox-boat pill-sandbox-instabox pill-sandbox-daytona pill-sandbox-e2b pill-sandbox-boxd pill-sandbox-sprites pill-sandbox-modal pill-sandbox-blaxel pill-sandbox-morph; do
  if [ -f "$bin_dir/$bin$exe" ]; then
    cp "$bin_dir/$bin$exe" "$stage/$top/$bin$exe"
  else
    missing+=("$bin$exe")
  fi
done
# Cua Driver, in Pill's own cua/ folder.
if [ -f "$bin_dir/cua/cua-driver$exe" ]; then
  mkdir -p "$stage/$top/cua"
  cp "$bin_dir/cua/cua-driver$exe" "$stage/$top/cua/cua-driver$exe"
else
  missing+=("cua/cua-driver$exe")
fi
# PillNode.app (macOS): the node's own app, so macOS charges what it and
# its Cua Driver do to one app, "Pill Node" (pill/packaging/macos-node).
# Made and signed by build-release.sh (make-macos-node-app.sh, macos-sign.sh
# --node-app); copied whole, its signature with it.
if [ "$os" = macos ]; then
  if [ -d "$bin_dir/PillNode.app" ]; then
    cp -R "$bin_dir/PillNode.app" "$stage/$top/PillNode.app"
  else
    missing+=("PillNode.app")
  fi
fi
# The Isolated VM's helpers: libkrun's helper and the
# library beside it (lib/, found through the helper's rpath) where libkrun
# runs (Linux, Apple silicon), Virtualization.framework's on every Mac.
vm=()
case "$os-$arch" in
  linux-*) vm=(pill-vm-krun lib/libkrun.so.1 lib/LICENSE-libkrun lib/NOTICE-libkrun pill-vm-net LICENSES-pill-vm-net.txt) ;;
  macos-aarch64 | macos-universal) vm=(pill-vm-krun lib/libkrun.1.dylib lib/LICENSE-libkrun lib/NOTICE-libkrun pill-vm-darwin pill-vm-net LICENSES-pill-vm-net.txt) ;;
  macos-x86_64) vm=(pill-vm-darwin pill-vm-net LICENSES-pill-vm-net.txt) ;;
  # Windows looks for a program's DLLs beside it.
  windows-x86_64) vm=(pill-vm-krun.exe krun.dll libkrunfw.dll lib/LICENSE-libkrun lib/NOTICE-libkrun pill-vm-net.exe LICENSES-pill-vm-net.txt) ;;
esac
for f in "${vm[@]}"; do
  if [ -f "$bin_dir/$f" ]; then
    mkdir -p "$stage/$top/$(dirname "$f")"
    cp "$bin_dir/$f" "$stage/$top/$f"
  else
    missing+=("$f")
  fi
done
if [ "${#missing[@]}" -gt 0 ]; then
  if [ "${PILL_PACKAGE_ALLOW_MISSING:-0}" = 1 ]; then
    echo "package.sh: warning: not built, left out: ${missing[*]}" >&2
  else
    echo "package.sh: not built: ${missing[*]} (in $bin_dir)" >&2
    exit 1
  fi
fi
[ -f "$app_dist/index.html" ] || { echo "package.sh: $app_dist has no index.html (npm run build in pill/client/app)" >&2; exit 1; }
cp -R "$app_dist" "$stage/$top/app"
# The built-in plugins (Sendblue, Linq, Photon, WhatsApp, Telegram), without their tests.
mkdir -p "$stage/$top/plugins"
for plugin in sendblue linq photon whatsapp telegram; do
  [ -f "$pill/plugins/$plugin/pill-plugin.json" ] || { echo "package.sh: pill/plugins/$plugin has no pill-plugin.json" >&2; exit 1; }
  mkdir -p "$stage/$top/plugins/$plugin"
  (cd "$pill/plugins/$plugin" && find . -path ./tests -prune -o -type f -print | LC_ALL=C sort | while IFS= read -r f; do
    mkdir -p "$stage/$top/plugins/$plugin/$(dirname "$f")"
    cp "$f" "$stage/$top/plugins/$plugin/$f"
  done)
done
# The built-in integrations (plugins/integrations/<id>/): each one's manifest
# and icon alone (never its tests, audit notes or a stray editor file). The
# hub also carries them in its program, so one updated without plugins/ still
# has them.
[ -d "$pill/plugins/integrations" ] || { echo "package.sh: pill/plugins/integrations is missing" >&2; exit 1; }
mkdir -p "$stage/$top/plugins/integrations"
for dir in $(cd "$pill/plugins/integrations" && find . -mindepth 1 -maxdepth 1 -type d -print | sed 's|^\./||' | LC_ALL=C sort); do
  [ -f "$pill/plugins/integrations/$dir/pill-plugin.json" ] || continue
  mkdir -p "$stage/$top/plugins/integrations/$dir"
  for f in pill-plugin.json icon.svg; do
    [ ! -f "$pill/plugins/integrations/$dir/$f" ] || cp "$pill/plugins/integrations/$dir/$f" "$stage/$top/plugins/integrations/$dir/$f"
  done
done
packed="$(find "$stage/$top/plugins/integrations" -mindepth 2 -maxdepth 2 -name pill-plugin.json | wc -l | tr -d ' ')"
[ "$packed" -gt 0 ] || { echo "package.sh: no built-in integration packed from pill/plugins/integrations" >&2; exit 1; }
cp "$repo/LICENSE" "$stage/$top/LICENSE"
# The upstream copyright notices and the third-party licences the programs
# carry, which every copy must keep beside them.
for f in NOTICE THIRD_PARTY_NOTICES.md; do
  [ -f "$repo/$f" ] || { echo "package.sh: $f is missing" >&2; exit 1; }
  cp "$repo/$f" "$stage/$top/$f"
done
# Windows' also carries the offer of source for what is under the GPL and the
# LGPL, with this release named, as its installer does.
if [ "$os" = windows ]; then
  sed "s/<RELEASE_VERSION>/$version/g" "$pill/packaging/WRITTEN_OFFER.txt" >"$stage/$top/WRITTEN_OFFER.txt"
fi
cp "$pill/README.md" "$stage/$top/README.md"
# Cua Driver's MIT licence and notices, which its copies must carry: beside
# it in cua/, so they are installed with it.
for f in cua-driver.LICENSE cua-driver.THIRD_PARTY_NOTICES.md; do
  [ -f "$pill/packaging/$f" ] || { echo "package.sh: pill/packaging/$f is missing" >&2; exit 1; }
done
mkdir -p "$stage/$top/cua"
cp "$pill/packaging/cua-driver.LICENSE" "$stage/$top/cua/LICENSE-cua-driver"
cp "$pill/packaging/cua-driver.THIRD_PARTY_NOTICES.md" "$stage/$top/cua/THIRD_PARTY_NOTICES-cua-driver.md"

# Fixed modes, whatever the checkout's umask or the runner's filesystem did.
find "$stage/$top" -type d -exec chmod 0755 {} +
find "$stage/$top" -type f -exec chmod 0644 {} +
for bin in pill pill-hub pill-node pill-gateway pill-watchdog pill-dictation-worker pill-shim pill-sendblue pill-linq pill-zoho-cliq pill-dropbox-sign pill-quickbooks pill-printenv pill-photon pill-whatsapp pill-telegram pill-sandbox-boat pill-sandbox-instabox pill-sandbox-daytona pill-sandbox-e2b pill-sandbox-boxd pill-sandbox-sprites pill-sandbox-modal pill-sandbox-blaxel pill-sandbox-morph cua/cua-driver pill-vm-krun pill-vm-darwin pill-vm-net lib/libkrun.so.1 lib/libkrun.1.dylib; do
  [ ! -f "$stage/$top/$bin$exe" ] || chmod 0755 "$stage/$top/$bin$exe"
done
for dll in krun.dll libkrunfw.dll; do
  [ ! -f "$stage/$top/$dll" ] || chmod 0755 "$stage/$top/$dll"
done
# PillNode.app: every file right in Contents/MacOS and Contents/Helpers is a
# program (check-macos-app.sh refuses anything else in MacOS), and the dylibs
# right in Contents/Frameworks are loaded as programs are: all 0755, found
# rather than listed, so a helper the app gains later is never packed 0644
# (as pill-zoho-cliq once was, and failed with Permission denied once
# unpacked). The top of each folder alone: what a folder there holds (a
# nested app's Info.plist, a framework's resources) is no program for being
# there. Below that, a file is 0755 when it is Mach-O code (a nested app's
# executable, a framework's binary), read by its first four bytes as
# check-macos-app.sh reads them, and 0644 otherwise.
macho() { # file
  local magic
  magic="$(od -An -tx1 -N4 "$1" 2>/dev/null | tr -d ' \n')"
  case "$magic" in cffaedfe | cefaedfe | feedfacf | feedface | cafebabe | cafebabf | bebafeca | bfbafeca) return 0 ;; *) return 1 ;; esac
}
app_contents="$stage/$top/PillNode.app/Contents"
if [ -d "$app_contents" ]; then
  for d in MacOS Helpers; do
    [ ! -d "$app_contents/$d" ] || find "$app_contents/$d" -mindepth 1 -maxdepth 1 -type f -exec chmod 0755 {} +
  done
  [ ! -d "$app_contents/Frameworks" ] || find "$app_contents/Frameworks" -mindepth 1 -maxdepth 1 -type f -name '*.dylib' -exec chmod 0755 {} +
  while IFS= read -r -d '' f; do
    if macho "$f"; then chmod 0755 "$f"; fi
  done < <(find "$app_contents" -type f -print0)
fi

mkdir -p "$out_dir"
out="$(cd "$out_dir" && pwd)/$top.tar.gz"
"$tar" --exclude='._*' --sort=name --format=pax --mtime="@$SOURCE_DATE_EPOCH" --owner=0 --group=0 --numeric-owner \
  --pax-option=exthdr.name=%d/PaxHeaders/%f,delete=atime,delete=ctime \
  -C "$stage" -cf - "$top" | gzip -n -9 >"$out"

if command -v sha256sum >/dev/null 2>&1; then sum="$(sha256sum "$out" | cut -d' ' -f1)"; else sum="$(shasum -a 256 "$out" | cut -d' ' -f1)"; fi
echo "$sum  $(basename "$out")"
