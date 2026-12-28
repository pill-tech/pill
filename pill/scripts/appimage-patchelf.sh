#!/usr/bin/env bash
# The patchelf an AppImage is made with: patchelf itself, but for a static
# program, which it leaves as it is. linuxdeploy (Tauri's AppImage bundler
# runs it) takes this one from $PATCHELF:
#
#   PATCHELF=<absolute path of this file> cargo tauri build --bundles appimage
#
# linuxdeploy sets an rpath on every program in the AppImage. It passes over
# one it knows to be static, by its having neither a program interpreter nor a
# dynamic section, but a static-pie program (pill-node and the other musl
# sidecars, on x86_64) has a dynamic section: its own start-up code reads it
# to relocate the program. patchelf moves that section to add the rpath, and
# the program then dies of SIGSEGV before main (v1.0.2's x86_64 AppImage).
#
# An rpath says where to look for the libraries a file asks for, so a file
# with no interpreter that asks for none (no NEEDED) has no use for one:
# --set-rpath does nothing to it. A shared library has no interpreter either,
# but asks for others, and gets its rpath. All else goes to patchelf as it came:
# linuxdeploy's own, the one it would have run, else the one on PATH.
set -euo pipefail
export LC_ALL=C

if [ "$#" = 3 ] && [ "$1" = --set-rpath ]; then
  # A file that cannot be read is never guessed about: this fails, and the file
  # is left with no rpath. That does not stop the bundling: linuxdeploy logs
  # "Failed to set rpath in ELF file", goes on and exits 0. So
  # check-linux-packages.sh looks for the rpath in the AppImage's pill-desktop.
  segments="$(readelf -lW "$3")" && dynamic="$(readelf -dW "$3")" || { echo "appimage-patchelf.sh: readelf cannot read $3" >&2; exit 1; }
  if ! grep -Eq '^ *INTERP ' <<<"$segments" && ! grep -q '(NEEDED)' <<<"$dynamic"; then
    echo "appimage-patchelf.sh: $3 is static: left as it is" >&2
    exit 0
  fi
fi

patchelf=""
parent="$(readlink "/proc/$PPID/exe" 2>/dev/null || true)"
if [ "${parent##*/}" = linuxdeploy ] && [ -x "${parent%/*}/patchelf" ]; then
  patchelf="${parent%/*}/patchelf"
else
  patchelf="$(command -v patchelf || true)"
fi
[ -n "$patchelf" ] || { echo "appimage-patchelf.sh: no patchelf beside linuxdeploy or on PATH" >&2; exit 1; }
exec "$patchelf" "$@"
