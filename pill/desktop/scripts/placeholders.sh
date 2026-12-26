#!/usr/bin/env bash
# The git-ignored files tauri-build wants before `cargo check` / `cargo test`
# of the desktop shell: a placeholder for every externalBin sidecar
# (binaries/<name>-<host triple>), the Cua Driver files (cua/, on macOS and
# Linux) and resources/app and resources/plugins. The release workflow puts
# the real ones in. Anything already there, real, placeholder or a link (even
# to nothing), is left as it is, so it runs any number of times, from any folder.
#
#   bash pill/desktop/scripts/placeholders.sh                       the host's own triple
#   bash pill/desktop/scripts/placeholders.sh --target <triple>     another's (a cross-check)
#
# For a Windows triple (`*-windows-*`): each sidecar as `<name>-<triple>.exe`,
# the Isolated VM's (pill-vm-krun, pill-vm-net) and Cua Driver's
# (cua-driver, cua-cursor-theme) among them, and lib/krun.dll,
# lib/libkrunfw.dll and their notices, which tauri.windows.conf.json takes.
# For a Mac triple (`*-apple-darwin`): lib/libkrun.1.dylib and the same
# notices, which tauri.macos.conf.json takes.
set -euo pipefail
target=""
while [ $# -gt 0 ]; do
  case "$1" in
    --target) [ $# -ge 2 ] || { echo "placeholders.sh: --target needs a triple" >&2; exit 2; }; target="$2"; shift 2 ;;
    --target=*) target="${1#--target=}"; shift ;;
    *) echo "placeholders.sh: unknown argument $1 (--target <triple>)" >&2; exit 2 ;;
  esac
done
here="$(cd "$(dirname "$0")/.." && pwd)"
cd "$here"
if ! command -v rustc >/dev/null 2>&1; then
  [ -f "$HOME/.cargo/env" ] && . "$HOME/.cargo/env"
fi
triple="$target"
if [ -z "$triple" ]; then
  command -v rustc >/dev/null 2>&1 || { echo "placeholders.sh: rustc is not on PATH (nor in ~/.cargo/env)" >&2; exit 1; }
  triple="$(rustc -vV | sed -n 's/^host: //p')"
  [ -n "$triple" ] || { echo "placeholders.sh: no host triple in \`rustc -vV\`" >&2; exit 1; }
fi
# The system the triple is for: the host's own when none was given, as
# before; else the one the triple names.
if [ -z "$target" ]; then
  system="$(uname -s)"
else
  case "$triple" in
    *-windows-*) system=Windows ;;
    *-apple-darwin) system=Darwin ;;
    *-linux-*) system=Linux ;;
    *) system=other ;;
  esac
fi
# Whether anything is at a path: `-e` alone says no of a link to nothing, and
# a write would go through it and make what it points at.
present() { [ -e "$1" ] || [ -L "$1" ]; }
exe=""
mkdir -p binaries
sidecars="pill-hub pill-node pill-gateway pill-watchdog pill-shim pill-sendblue pill-linq pill-zoho-cliq pill-dropbox-sign pill-quickbooks pill-printenv pill-photon pill-whatsapp pill-telegram pill-sandbox-boat pill-sandbox-instabox pill-sandbox-daytona pill-sandbox-e2b pill-sandbox-boxd pill-sandbox-sprites pill-sandbox-modal pill-sandbox-blaxel pill-sandbox-morph"
case "$system" in Linux) sidecars="$sidecars pill-vm-krun pill-vm-net" ;; Darwin) sidecars="$sidecars pill-vm-krun pill-vm-darwin pill-vm-net" ;; esac
case "$triple" in *-windows-*) sidecars="$sidecars pill-vm-krun pill-vm-net"; exe=".exe" ;; esac
# Cua Driver: the bundle's files from cua/ (Contents/Helpers on macOS,
# /usr/lib/pill on Linux); a sidecar on Windows alone.
case "$system" in Darwin | Linux) cua_dir=cua ;; *) sidecars="$sidecars cua-driver cua-cursor-theme"; cua_dir="" ;; esac
for b in $sidecars; do
  present "binaries/$b-$triple$exe" || { printf '#!/bin/sh\nexit 1\n' >"binaries/$b-$triple$exe"; chmod +x "binaries/$b-$triple$exe"; }
done
# libkrun beside the program, and the notices that go with it: its DLLs on
# Windows (tauri.windows.conf.json's resources), its dylib on macOS
# (tauri.macos.conf.json's frameworks and files).
libs=""
if [ -n "$exe" ]; then libs="krun.dll libkrunfw.dll"; elif [ "$system" = Darwin ]; then libs="libkrun.1.dylib"; fi
if [ -n "$libs" ]; then
  mkdir -p lib
  for f in $libs LICENSE-libkrun NOTICE-libkrun LICENSES-pill-vm-net.txt; do
    present "lib/$f" || : >"lib/$f"
  done
fi
if [ -n "$cua_dir" ]; then
  mkdir -p "$cua_dir"
  for b in cua-driver cua-cursor-theme; do
    present "$cua_dir/$b" || { printf '#!/bin/sh\nexit 1\n' >"$cua_dir/$b"; chmod +x "$cua_dir/$b"; }
  done
fi
mkdir -p resources/app resources/plugins
present resources/app/index.html || printf '<!doctype html><title>Pill</title>\n' >resources/app/index.html
present resources/plugins/.keep || : >resources/plugins/.keep
