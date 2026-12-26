#!/usr/bin/env bash
# Tests of the AUR package pill-bin: render-aur-pkgbuild.sh (by checksum, and
# verified, against stand-in pill-release and gh), and the PKGBUILD and
# .SRCINFO it renders. Offline, on any system, under macOS's /bin/bash 3.2 too:
#
#   bash pill/scripts/tests/aur-pkgbuild.sh
#
# And in Arch Linux itself (Docker and a network; not a part of the above):
#
#   bash pill/scripts/tests/aur-pkgbuild.sh --arch
#   bash pill/scripts/tests/aur-pkgbuild.sh --arch <package-dir> <deb-dir>
#
# where makepkg must print the .SRCINFO byte for byte, every dependency must
# be a package Arch has, and makepkg must build the package for both
# architectures. The first form builds it, as a --pkgrel 2, from stand-in
# .debs laid out as check-linux-packages.sh holds the real ones to; the second takes a rendered
# PKGBUILD and .SRCINFO and that release's two .debs, builds from those, then
# installs the x86_64 package and checks that every program finds the
# libraries it links.
#
# `a && ok ... || bad ...` is what these tests are written in: ok does not
# fail. The functions are run by check and exits, by name, and the folders
# listed hold names given here.
# shellcheck disable=SC2010,SC2012,SC2015,SC2329
set -uo pipefail
# A host's BASH_ENV would be sourced by every bash run here.
unset BASH_ENV
bash_bin="$(command -v "${BASH:-bash}")"
here="$(cd "$(dirname "$0")/.." && pwd)"
pill="$(cd "$here/.." && pwd)"
render="$here/render-aur-pkgbuild.sh"
mode="${1:-}"

if [ "$mode" = --arch ]; then
  mounts=(-v "$pill:/pill:ro")
  if [ "$#" -gt 1 ]; then
    [ "$#" = 3 ] && [ -f "$2/PKGBUILD" ] && [ -f "$2/.SRCINFO" ] && [ -d "$3" ] \
      || { echo "usage: aur-pkgbuild.sh --arch [<package-dir> <deb-dir>]" >&2; exit 2; }
    mounts+=(-v "$(cd "$2" && pwd):/package:ro" -v "$(cd "$3" && pwd):/debs:ro")
  fi
  exec docker run --rm --platform linux/amd64 "${mounts[@]}" "${PILL_ARCH_IMAGE:-archlinux:latest}" \
    bash /pill/scripts/tests/aur-pkgbuild.sh --in-arch
fi
[ -z "$mode" ] || [ "$mode" = --in-arch ] || { echo "usage: aur-pkgbuild.sh [--arch [<package-dir> <deb-dir>]]" >&2; exit 2; }

# Each step fails closed before the trap is set: bash 3.2's `cd ""` succeeds
# where it is, so a failed mktemp would make tmp this folder, and the trap
# remove it.
tmp="$(mktemp -d "${TMPDIR:-/tmp}/pill-aur-test.XXXXXX")" || exit 1
[ -n "$tmp" ] || exit 1
tmp="$(cd "$tmp" && pwd -P)" || exit 1
[ -n "$tmp" ] || exit 1
trap 'rm -rf "$tmp"' EXIT
failed=0 passed=0

ok() { passed=$((passed + 1)); echo "ok   $1"; }
bad() { failed=$((failed + 1)); echo "FAIL $1" >&2; }
check() { # <name> <command...>: passes when the command succeeds
  local name="$1"; shift
  if "$@" >"$tmp/out" 2>"$tmp/err"; then ok "$name"; else bad "$name: $(tail -30 "$tmp/err")"; fi
}
exits() { # <name> <code> <command...>: passes when the command exits with code
  local name="$1" want="$2"; shift 2
  "$@" >"$tmp/out" 2>"$tmp/err"
  local got=$?
  if [ "$got" = "$want" ]; then ok "$name"; else bad "$name: exit $got, not $want ($(cat "$tmp/err"))"; fi
}
holds() { # <name> <command...>: as check, for a test of what is there
  local name="$1"; shift
  if "$@" >/dev/null 2>&1; then ok "$name"; else bad "$name"; fi
}
said() { # <words>: what the last command said on stderr
  if grep -qF -- "$1" "$tmp/err"; then ok "  ... said"; else bad "  ... did not say '$1': $(cat "$tmp/err")"; fi
}
finish() {
  echo "aur-pkgbuild: $passed passed, $failed failed"
  [ "$failed" = 0 ]
  exit
}

# ------------------------------------------------------------ in Arch Linux
# Run as root in a container of no worth; makepkg runs as `builder`.
version=1.0.1
in_arch() {
  local real=0 pkg=/home/builder/pkg pkgrel arch names
  [ -d /package ] && real=1
  # Docker's seccomp profile refuses the sandbox pacman downloads in.
  sed -i 's/^#\?DisableSandbox.*/DisableSandbox/' /etc/pacman.conf
  grep -q '^DisableSandbox' /etc/pacman.conf || sed -i 's/^\[options\]$/&\nDisableSandbox/' /etc/pacman.conf
  pacman -Syu --noconfirm --needed base-devel >"$tmp/pacman.log" 2>&1 || { tail -30 "$tmp/pacman.log" >&2; bad "arch: base-devel installs"; finish; }
  useradd -m builder
  mkdir "$pkg"
  if [ "$real" = 1 ]; then
    cp /package/PKGBUILD /package/.SRCINFO /debs/*.deb "$pkg/"
    version="$(sed -n 's/^pkgver=//p' "$pkg/PKGBUILD")"
  else
    stand_in_deb "$pkg/Pill-v$version-linux-x86_64.deb" gz with-class
    stand_in_deb "$pkg/Pill-v$version-linux-aarch64.deb" zst
    (cd "$pkg" && sha256sum ./*.deb | sed 's|\./||') >"$tmp/SHA256SUMS"
    check "arch: renders" bash "$render" --version "$version" --pkgrel 2 --sums "$tmp/SHA256SUMS" --out-dir "$pkg"
  fi
  # makepkg names what it builds by both.
  pkgrel="$(sed -n 's/^pkgrel=//p' "$pkg/PKGBUILD")"
  echo "arch: pill-bin $version-$pkgrel"
  chown -R builder: "$pkg"

  as_builder "$pkg" makepkg --printsrcinfo >"$tmp/srcinfo" 2>"$tmp/err" || bad "arch: makepkg --printsrcinfo: $(cat "$tmp/err")"
  if diff -u "$pkg/.SRCINFO" "$tmp/srcinfo" >&2 && cmp "$pkg/.SRCINFO" "$tmp/srcinfo"; then
    ok "arch: .SRCINFO is makepkg --printsrcinfo's, byte for byte"
  else
    bad "arch: .SRCINFO is not makepkg --printsrcinfo's"
  fi
  names="$(sed -n -e 's/^\t\(opt\)\{0,1\}depends = //p' "$pkg/.SRCINFO" | sed 's/:.*//')"
  for name in $names; do
    holds "arch: a package Arch has: $name" pacman -Si "$name"
  done

  for arch in x86_64 aarch64; do
    build_for "$pkg" "$arch" || { bad "arch: makepkg builds for $arch: $(tail -30 "$tmp/build.log")"; continue; }
    ok "arch: makepkg builds for $arch"
    grep -q "Pill-v$version-linux-$arch.deb ... Passed" "$tmp/build.log" && ok "  ... its .deb held to its SHA-256" || bad "  ... $(cat "$tmp/build.log")"
    holds_package "$pkg/pill-bin-$version-$pkgrel-$arch.pkg.tar.zst" "$arch"
  done

  if [ "$real" = 1 ]; then
    installs "$pkg/pill-bin-$version-$pkgrel-x86_64.pkg.tar.zst"
  else
    refused_debs "$pkg"
  fi
}
as_builder() { # <folder> <command...>
  local dir="$1"; shift
  (cd "$dir" && runuser -u builder -- "$@")
}
build_for() { # <package folder> <arch>: nothing is compiled, so either is packed here
  { cat /etc/makepkg.conf; echo "CARCH=$2"; echo "PKGEXT=.pkg.tar.zst"; } >"$tmp/makepkg-$2.conf"
  chmod 755 "$tmp"; chmod 644 "$tmp/makepkg-$2.conf"
  as_builder "$1" makepkg --config "$tmp/makepkg-$2.conf" --nodeps --force --cleanbuild >"$tmp/build.log" 2>&1
}
stand_in_deb() { # <file> <gz|zst> [with-class] [cua-in-bin] [cua-link] [no-data] [two-data] [twin-data] [no-license] [no-hub] [no-vm-krun] [no-libkrun]
  local file="$1" by="$2" root f; shift 2
  local opts=" $* "
  root="$(mktemp -d "$tmp/deb.XXXXXX")"
  mkdir -p "$root/files"/{usr/bin,usr/lib/pill,usr/lib/Pill/app,usr/share/applications,usr/share/doc/pill,usr/share/icons/hicolor/32x32/apps,etc/apparmor.d}
  for f in $(sed -n 's/^sidecars=(\(.*\))$/\1/p' "$here/check-linux-packages.sh") pill-desktop; do
    printf '#!/bin/sh\necho %s\n' "$f" >"$root/files/usr/bin/$f"
  done
  for f in cua-driver cua-cursor-theme; do printf '#!/bin/sh\necho %s\n' "$f" >"$root/files/usr/lib/pill/$f"; done
  chmod 755 "$root/files/usr/bin"/* "$root/files/usr/lib/pill"/*
  echo krun >"$root/files/usr/lib/pill/libkrun.so.1"
  echo '<!doctype html>' >"$root/files/usr/lib/Pill/app/index.html"
  echo png >"$root/files/usr/share/icons/hicolor/32x32/apps/pill-desktop.png"
  for f in LICENSE NOTICE THIRD_PARTY_NOTICES.md LICENSE-libkrun NOTICE-libkrun LICENSE-cua-driver THIRD_PARTY_NOTICES-cua-driver.md LICENSES-pill-vm-net.txt; do
    echo "$f" >"$root/files/usr/share/doc/pill/$f"
  done
  echo 'profile pill-vm-krun {}' >"$root/files/etc/apparmor.d/pill-vm-krun"
  # As Tauri writes it, or as one that names no class and has a group after.
  { printf '[Desktop Entry]\nExec=pill-desktop\n'
    case "$opts" in *" with-class "*) echo StartupWMClass=pill-desktop ;; esac
    printf 'Icon=pill-desktop\nName=Pill\nType=Application\n'
    case "$opts" in *" with-class "*) ;; *) printf '\n[Desktop Action new]\nName=New\nExec=pill-desktop\n' ;; esac
  } >"$root/files/usr/share/applications/Pill.desktop"
  case "$opts" in *" cua-in-bin "*) cp "$root/files/usr/lib/pill/cua-driver" "$root/files/usr/bin/" ;; esac
  case "$opts" in *" cua-link "*) ln -s /nowhere "$root/files/usr/bin/cua-driver" ;; esac
  case "$opts" in *" no-license "*) rm "$root/files/usr/share/doc/pill/LICENSE" ;; esac
  case "$opts" in *" no-hub "*) rm "$root/files/usr/bin/pill-hub" ;; esac
  case "$opts" in *" no-vm-krun "*) rm "$root/files/usr/bin/pill-vm-krun" ;; esac
  case "$opts" in *" no-libkrun "*) rm "$root/files/usr/lib/pill/libkrun.so.1" ;; esac
  echo 2.0 >"$root/debian-binary"
  mkdir "$root/control"; printf 'Package: pill\n' >"$root/control/control"
  bsdtar -czf "$root/control.tar.gz" -C "$root/control" control
  # An owner of its own, which the package must not keep.
  bsdtar -caf "$root/data.tar.$by" --uid 1234 --gid 1234 -C "$root/files" usr etc
  cp "$root/data.tar.$by" "$root/data.tar.other"
  case "$opts" in
    *" no-data "*) set -- debian-binary control.tar.gz ;;
    *" two-data "*) set -- debian-binary control.tar.gz "data.tar.$by" data.tar.other ;;
    *) set -- debian-binary control.tar.gz "data.tar.$by" ;;
  esac
  (cd "$root" && ar rc deb "$@") || return 1
  # ar q: a second of the same name, not in place of the first.
  case "$opts" in *" twin-data "*) (cd "$root" && ar q deb "data.tar.$by") || return 1 ;; esac
  mv "$root/deb" "$file"
}
holds_package() { # <package> <arch>
  local package="$1" root="$tmp/package-$2" f
  mkdir "$root"
  bsdtar -xpf "$package" -C "$root" || { bad "  ... extracts"; return; }
  bsdtar -tvf "$package" >"$tmp/list"
  # A release has the sidecars of its day: which, its .deb says (below).
  for f in pill-desktop pill-hub pill-node pill-vm-krun; do holds "  ... /usr/bin/$f" [ -f "$root/usr/bin/$f" ]; done
  holds "  ... every program in /usr/bin is 755" [ -z "$(find "$root/usr/bin" -mindepth 1 ! \( -type f -perm 755 \))" ]
  for f in cua-driver cua-cursor-theme; do holds "  ... /usr/lib/pill/$f, 755" [ "$(stat -c %a "$root/usr/lib/pill/$f")" = 755 ]; done
  holds "  ... /usr/lib/pill/libkrun.so.1, readable" [ "$(stat -c %a "$root/usr/lib/pill/libkrun.so.1")" = 644 ]
  holds "  ... no /usr/bin/cua-driver" [ -z "$(find "$root/usr/bin" -name cua-driver)" ]
  for f in usr/lib/Pill/app/index.html etc/apparmor.d/pill-vm-krun usr/share/icons/hicolor/32x32/apps/pill-desktop.png; do holds "  ... /$f" [ -s "$root/$f" ]; done
  holds "  ... the desktop entry's own group says StartupWMClass=pill-desktop, once" \
    [ "$(awk '/^\[/ { g = $0 } /^StartupWMClass=/ { print g $0 }' "$root/usr/share/applications/Pill.desktop")" = "[Desktop Entry]StartupWMClass=pill-desktop" ]
  for f in LICENSE NOTICE THIRD_PARTY_NOTICES.md LICENSE-libkrun NOTICE-libkrun LICENSE-cua-driver THIRD_PARTY_NOTICES-cua-driver.md LICENSES-pill-vm-net.txt; do
    holds "  ... /usr/share/licenses/pill-bin/$f" cmp "$root/usr/share/licenses/pill-bin/$f" "$root/usr/share/doc/pill/$f"
  done
  holds "  ... everything root's" [ "$(awk '{ print $3, $4 }' "$tmp/list" | sort -u)" = "root root" ]
  holds "  ... nothing setuid or writable by all" [ -z "$(find "$root" ! -type l -perm /6002)" ]
  # `options`: the programs are the .deb's, byte for byte.
  mkdir "$root.deb"
  bsdtar -xOf "$(dirname "$package")/Pill-v$version-linux-$2.deb" 'data.tar*' | bsdtar -xf - -C "$root.deb"
  holds "  ... its programs are the .deb's, byte for byte" diff -r "$root.deb/usr/bin" "$root/usr/bin"
  holds "  ... and its /usr/lib" diff -r "$root.deb/usr/lib" "$root/usr/lib"
  rm -rf "$root" "$root.deb"
}
refused_debs() { # <package folder>: what makepkg makes no package of
  local pkg="$1" what why
  local deb="$pkg/Pill-v$version-linux-x86_64.deb"
  rm -f "$pkg"/*.pkg.tar.*
  printf x >>"$deb"
  build_for "$pkg" x86_64 && bad "arch: a .deb with one byte more is built from" || ok "arch: a .deb with one byte more is refused"
  grep -q 'One or more files did not pass the validity check' "$tmp/build.log" && ok "  ... by its SHA-256" || bad "  ... $(cat "$tmp/build.log")"
  while read -r what why; do
    stand_in_deb "$deb" gz with-class "$what"
    (cd "$pkg" && sha256sum ./*.deb | sed 's|\./||') >"$tmp/SHA256SUMS"
    bash "$render" --version "$version" --sums "$tmp/SHA256SUMS" --out-dir "$pkg" || bad "arch: renders for $what"
    chown -R builder: "$pkg"
    build_for "$pkg" x86_64 && bad "arch: a .deb with $what is built from" || ok "arch: a .deb with $what is refused"
    grep -q 'A failure occurred in package()' "$tmp/build.log" && grep -qF -- "$why" "$tmp/build.log" && ok "  ... as it is packed: $why" || bad "  ... not for '$why': $(cat "$tmp/build.log")"
  done <<'WHY'
cua-in-bin the .deb puts cua-driver in /usr/bin
cua-link the .deb puts cua-driver in /usr/bin
no-data the .deb has 0 data.tar, not one
two-data the .deb has 2 data.tar, not one
twin-data the .deb has 2 data.tar, not one
no-hub the .deb has no program /usr/bin/pill-hub
no-vm-krun the .deb has no program /usr/bin/pill-vm-krun
no-libkrun the .deb has no /usr/lib/pill/libkrun.so.1
no-license usr/share/doc/pill/LICENSE
WHY
  holds "arch: and no package is left of any" [ -z "$(find "$pkg" -name '*.pkg.tar.*')" ]
}
installs() { # <package>: a real one
  local f missing=""
  pacman -U --noconfirm "$1" >"$tmp/pacman.log" 2>&1 && ok "arch: pacman -U installs it with its dependencies" || { bad "arch: pacman -U: $(tail -30 "$tmp/pacman.log")"; return; }
  for f in /usr/bin/pill-* /usr/lib/pill/*; do
    if ldd "$f" 2>/dev/null | grep 'not found'; then missing="$missing $f"; fi
  done
  [ -z "$missing" ] && ok "arch: every program finds the libraries it links" || bad "arch: a library is missing for$missing"
  # What a program links is a dependency of the package's own, not of another's.
  pacman -S --noconfirm --needed namcap >"$tmp/pacman.log" 2>&1 || bad "arch: namcap installs"
  if namcap "$1" >"$tmp/namcap" 2>&1; then ok "arch: namcap runs"; else bad "arch: namcap exits $?: $(tail -30 "$tmp/namcap")"; fi
  grep 'Dependency' "$tmp/namcap" | cut -c1-160
  # Opened as the app runs, so linked by nothing: namcap says so once it has
  # looked at what is linked.
  holds "arch: namcap looked at the dependencies" grep -q "Dependency included.*libayatana-appindicator" "$tmp/namcap"
  if grep 'E: Dependency .* detected and not included' "$tmp/namcap" >&2; then bad "arch: namcap finds a dependency not named"; else ok "arch: namcap finds no dependency not named"; fi
  holds "arch: pacman owns /usr/bin/pill-desktop" pacman -Qo /usr/bin/pill-desktop
  holds "arch: pacman -R removes it" pacman -R --noconfirm pill-bin
  holds "  ... and its files" [ ! -e /usr/bin/pill-desktop ] && holds "  ... and /usr/lib/pill" [ ! -e /usr/lib/pill ]
}
if [ "$mode" = --in-arch ]; then
  in_arch
  finish
fi

# ------------------------------------------------------------- by checksum
check "bash -n render-aur-pkgbuild.sh" "$bash_bin" -n "$render"
holds "render-aur-pkgbuild.sh is executable" [ -x "$render" ]
sha="$(printf '0123456789abcdef%.0s' 1 2 3 4)"
sha2="$(printf 'fedcba9876543210%.0s' 1 2 3 4)"
by_sha() { "$bash_bin" "$render" --sha256-x86_64 "$sha" --sha256-aarch64 "$sha2" "$@"; }
check "renders" by_sha --version 1.2.3 --out-dir "$tmp/aur/pill-bin"
pb="$tmp/aur/pill-bin/PKGBUILD" si="$tmp/aur/pill-bin/.SRCINFO"
[ "$(ls -A "$tmp/aur/pill-bin" | sort | tr '\n' ' ')" = ".SRCINFO PKGBUILD " ] && ok "  ... the two files, nothing beside them" || bad "  ... $(ls -lA "$tmp/aur/pill-bin")"
[ "$(ls -lA "$tmp/aur/pill-bin" | grep -c '^-rw-r--r--')" = 2 ] && ok "  ... readable by all" || bad "  ... $(ls -lA "$tmp/aur/pill-bin")"
holds "  ... no placeholder left" [ -z "$(grep '@[A-Z0-9_]*@' "$pb" "$si")" ]
check "PKGBUILD: bash -n" "$bash_bin" -n "$pb"

# What makepkg reads: the PKGBUILD's own variables, each said here as
# `<name> <value>`.
vars() { # <PKGBUILD>
  # shellcheck disable=SC2016 # expanded by the bash that sources it
  env -i PATH="$PATH" "$bash_bin" -c '
    . "$1"
    for n in pkgname pkgver pkgrel pkgdesc url; do printf "%s %s\n" "$n" "${!n}"; done
    for n in arch license depends optdepends provides conflicts noextract options source_x86_64 sha256sums_x86_64 source_aarch64 sha256sums_aarch64; do
      ref="$n[@]"
      printf "$n %s\n" "${!ref}"
    done' _ "$1"
}
vars "$pb" >"$tmp/vars"
is() { # <name> <value...>
  local name="$1"; shift
  [ "$(sed -n "s/^$name //p" "$tmp/vars")" = "$(printf '%s\n' "$@")" ] && ok "PKGBUILD: $name" || bad "PKGBUILD: $name is $(sed -n "s/^$name //p" "$tmp/vars")"
}
at=https://releases.pill.dev/v1.2.3
x=Pill-v1.2.3-linux-x86_64.deb a=Pill-v1.2.3-linux-aarch64.deb
is pkgname pill-bin
is pkgver 1.2.3
is pkgrel 1
is arch x86_64 aarch64
is url https://pill.dev
is license MIT
is provides pill
is conflicts pill
is options '!strip' '!debug'
is noextract "$x" "$a"
is source_x86_64 "$x::$at/$x"
is source_aarch64 "$a::$at/$a"
is sha256sums_x86_64 "$sha"
is sha256sums_aarch64 "$sha2"
is optdepends 'libsecret: OS keyring integration for device token and vault key' 'apparmor: Isolated VM AppArmor confinement'
for d in webkit2gtk-4.1 gtk3 libayatana-appindicator hicolor-icon-theme; do holds "PKGBUILD: depends on $d" grep -qxF "depends $d" "$tmp/vars"; done
holds "PKGBUILD: no OpenSSL, which Pill does not link" [ -z "$(grep openssl "$tmp/vars")" ]
# The .SRCINFO, as makepkg --printsrcinfo writes it (--arch asks makepkg).
{
  echo "pkgbase = pill-bin"
  for n in pkgdesc pkgver pkgrel url arch license depends optdepends provides conflicts noextract options source_x86_64 sha256sums_x86_64 source_aarch64 sha256sums_aarch64; do
    sed -n "s/^$n /	$n = /p" "$tmp/vars"
  done
  printf '\npkgname = pill-bin\n'
} >"$tmp/srcinfo"
diff -u "$tmp/srcinfo" "$si" >&2 && ok ".SRCINFO: says what the PKGBUILD does" || bad ".SRCINFO: is not the PKGBUILD's"
# shellcheck disable=SC2016 # release.yml's own words
grep -q 'cp "$bundle"/deb/\*.deb "$out/Pill-v$VERSION-linux-$ARCH.deb"' "$pill/../.github/workflows/release.yml" && ok "the .debs are named as release.yml names them" || bad "release.yml names the .debs otherwise"

check "--pkgrel" by_sha --version v1.2.3 --pkgrel 12 --out-dir "$tmp/pkgrel"
holds "  ... in both" grep -qx 'pkgrel=12' "$tmp/pkgrel/PKGBUILD"
holds "  ... files" grep -qx '	pkgrel = 12' "$tmp/pkgrel/.SRCINFO"
for n in 0 01 -1 1.1 x '1;id' '1/g'; do exits "--pkgrel $n" 2 by_sha --version 1.2.3 --pkgrel "$n" --out-dir "$tmp/no"; done

upper="$(printf '%s' "$sha" | tr 'a-f' 'A-F')"
printf '%s  %s\n' "$(printf 'f%.0s' $(seq 64))" Pill-v1.2.3-macos-universal.dmg "$upper" "$x" "$sha2" "$a" >"$tmp/SHA256SUMS"
check "--sums reads both .debs' lines" "$bash_bin" "$render" --version 1.2.3 --sums "$tmp/SHA256SUMS" --out-dir "$tmp/sums"
holds "  ... the same package as by hand" diff -r "$tmp/aur/pill-bin" "$tmp/sums"
printf '%s *%s\n' "$sha" "$x" "$sha2" "$a" >"$tmp/SUMS-binary"
check "--sums reads sha256sum's binary marker" "$bash_bin" "$render" --version 1.2.3 --sums "$tmp/SUMS-binary" --out-dir "$tmp/sums"
holds "  ... the same package as by hand" diff -r "$tmp/aur/pill-bin" "$tmp/sums"

# Nothing refused below makes the folder it was to write to.
no() { "$bash_bin" "$render" --out-dir "$tmp/no" "$@"; }
for n in x86_64 aarch64; do
  grep -v "linux-$n" "$tmp/SHA256SUMS" >"$tmp/SUMS-without-$n"
  exits "--sums with no line for $n" 1 no --version 1.2.3 --sums "$tmp/SUMS-without-$n"
  said "has no line for Pill-v1.2.3-linux-$n.deb"
done
exits "--sums with no line for the version" 1 no --version 9.9.9 --sums "$tmp/SHA256SUMS"
exits "--sums that is not there" 2 no --version 1.2.3 --sums "$tmp/none"
exits "--sums and a checksum" 2 no --version 1.2.3 --sums "$tmp/SHA256SUMS" --sha256-aarch64 "$sha"
exits "no version" 2 no --sha256-x86_64 "$sha" --sha256-aarch64 "$sha2"
for v in 1.0.2-redpill.1 1.2.3-rc.1 1.2 1.2.3.4 'x"; id' '1.2.3
1.2.4'; do
  exits "a version that is no stable one: $(printf '%s' "$v" | tr '\n' ' ')" 2 no --version "$v" --sha256-x86_64 "$sha" --sha256-aarch64 "$sha2"
done
exits "no checksum" 2 no --version 1.2.3
exits "x86_64's checksum alone" 2 no --version 1.2.3 --sha256-x86_64 "$sha"
exits "aarch64's checksum alone" 2 no --version 1.2.3 --sha256-aarch64 "$sha"
for n in abc123 "$(printf 'z%.0s' $(seq 64))" "${sha}0"; do
  exits "x86_64: no SHA-256: $n" 2 no --version 1.2.3 --sha256-x86_64 "$n" --sha256-aarch64 "$sha2"
  exits "aarch64: no SHA-256: $n" 2 no --version 1.2.3 --sha256-x86_64 "$sha" --sha256-aarch64 "$n"
done
exits "an unknown flag" 2 no --version 1.2.3 --sums "$tmp/SHA256SUMS" --aur x
exits "an option without its value" 2 no --version
exits "an empty option" 2 no --version ""
exits "--version v, of an empty variable" 2 no --version v --sums "$tmp/SHA256SUMS"
said "v is not a stable version"
# (With a line's end after it.)
exits "x86_64: a SHA-256 and a newline" 2 no --version 1.2.3 --sha256-x86_64 "$sha"$'\n' --sha256-aarch64 "$sha2"
exits "aarch64: a SHA-256 and a newline" 2 no --version 1.2.3 --sha256-x86_64 "$sha" --sha256-aarch64 "$sha2"$'\n'
exits "no --out-dir" 2 "$bash_bin" "$render" --version 1.2.3 --sums "$tmp/SHA256SUMS"
mkdir "$tmp/templates"
cp "$pill/packaging/aur/.SRCINFO.tmpl" "$tmp/templates/"
{ cat "$pill/packaging/aur/PKGBUILD.tmpl"; echo '# @NEW@'; } >"$tmp/templates/PKGBUILD.tmpl"
exits "a placeholder nothing fills" 1 env PILL_AUR_TEMPLATES="$tmp/templates" "$bash_bin" "$render" --version 1.2.3 --sums "$tmp/SHA256SUMS" --out-dir "$tmp/no"
holds "nothing refused wrote anything" [ ! -e "$tmp/no" ]
in_tmp() { (cd "$tmp" && by_sha "$@"); }
check "an --out-dir that looks like an option" in_tmp --version 1.2.3 --out-dir -aur
holds "  ... is a folder" [ -f "$tmp/-aur/PKGBUILD" ]

# --------------------------------------------------------------- verified
# The package published to the AUR: from two .debs pill-release and gh both
# vouch for. Each a stand-in here, logging what it was asked: pill-release
# answers as the real one does, for the channel, version and commit in
# $v/channel, $v/version and $v/commit and the SHA-256 in $v/sha256-<arch>;
# either refuses the file whose name holds what $v/<name>-refuses says, or runs
# $v/<name>-does as it answers for it (with $arch the .deb's); and pill-release
# answers in full, then fails, for what $v/pill-release-fails says.
v="$tmp/verified"
mkdir -p "$v/bin"
dx="$v/$x" da="$v/$a"
debs_afresh() { printf 'the x86_64 .deb' >"$dx"; printf 'the aarch64 .deb' >"$da"; }
debs_afresh
sum() { if command -v sha256sum >/dev/null 2>&1; then sha256sum <"$1"; else shasum -a 256 <"$1"; fi | cut -d' ' -f1; }
for f in manifest.json manifest.json.sig root.json bundle.json; do echo x >"$v/$f"; done
cat >"$v/bin/pill-release" <<FAKE
#!/bin/sh
echo "pill-release \$*" >>"$v/calls"
case "\$*" in *x86_64.deb*) arch=x86_64 ;; *) arch=aarch64 ;; esac
[ ! -e "$v/pill-release-refuses" ] || [ "\$(cat "$v/pill-release-refuses")" != "\$arch" ] || { echo "pill-release: does not verify" >&2; exit 1; }
[ ! -e "$v/pill-release-does" ] || . "$v/pill-release-does"
printf '{"channel":"%s","commit":"%s","manifest_seq":3,"ok":true,"sha256":"%s","version":"%s"}\n' "\$(cat "$v/channel")" "\$(cat "$v/commit")" "\$(cat "$v/sha256-\$arch")" "\$(cat "$v/version")"
[ ! -e "$v/pill-release-fails" ] || [ "\$(cat "$v/pill-release-fails")" != "\$arch" ] || exit 1
FAKE
cat >"$v/bin/gh" <<FAKE
#!/bin/sh
echo "gh \$*" >>"$v/calls"
echo "Loaded digest"
case "\$*" in *x86_64.deb*) arch=x86_64 ;; *) arch=aarch64 ;; esac
[ ! -e "$v/gh-refuses" ] || [ "\$(cat "$v/gh-refuses")" != "\$arch" ] || exit 1
[ ! -e "$v/gh-does" ] || . "$v/gh-does"
FAKE
chmod 755 "$v/bin/pill-release" "$v/bin/gh"
commit=0123456789abcdef0123456789abcdef01234567
other="$(printf 'f%.0s' $(seq 40))"
told() { # the stand-ins' answers, as for a release that verifies
  echo stable >"$v/channel"; echo 1.2.3 >"$v/version"; echo "$commit" >"$v/commit"
  sum "$dx" >"$v/sha256-x86_64"; sum "$da" >"$v/sha256-aarch64"
}
told
run() { # <more arguments...>: a verified render of the two
  : >"$v/calls"; rm -rf "$v/out"
  env PATH="$v/bin:$PATH" "$bash_bin" "$render" --deb-x86_64 "$dx" --deb-aarch64 "$da" --manifest "$v/manifest.json" --sig "$v/manifest.json.sig" --out-dir "$v/out" "$@"
}
none() { [ ! -e "$v/out" ] && ok "  ... nothing is written" || bad "  ... written: $(ls -lA "$v/out")"; }
calls() { # <what> <line...>: exactly what the two were asked, in order
  local what="$1"; shift
  [ "$(cat "$v/calls")" = "$(printf '%s\n' "$@")" ] && ok "  ... $what" || bad "  ... $what: $(cat "$v/calls")"
}
asked_nothing() { [ ! -s "$v/calls" ] && ok "  ... before anything was asked" || bad "  ... asked: $(cat "$v/calls")"; }
pr="pill-release verify --channel stable --manifest $v/manifest.json --sig $v/manifest.json.sig --artifact"
by="--repo pill-tech/pill --signer-workflow pill-tech/pill/.github/workflows/release.yml --source-digest $commit"

check "verified: renders" run
holds "  ... with nothing of gh's on stdout" [ ! -s "$tmp/out" ]
calls "the signed manifest first, for both, then the provenance of both" "$pr $dx" "$pr $da" "gh attestation verify $dx $by" "gh attestation verify $da $by"
"$bash_bin" "$render" --version 1.2.3 --sha256-x86_64 "$(sum "$dx")" --sha256-aarch64 "$(sum "$da")" --out-dir "$v/by-hand"
holds "  ... the .debs' own SHA-256s: the same package as by hand" diff -r "$v/by-hand" "$v/out"
check "verified: every option" run --version v1.2.3 --pkgrel 2 --root "$v/root.json" --repo o/r --commit "$commit" --bundle "$v/bundle.json" --deny-self-hosted-runners --pill-release "$v/bin/pill-release"
opts="--repo o/r --signer-workflow o/r/.github/workflows/release.yml --source-digest $commit --bundle $v/bundle.json --deny-self-hosted-runners"
rooted="pill-release verify --channel stable --root $v/root.json --manifest $v/manifest.json --sig $v/manifest.json.sig --artifact"
calls "each handed on" "$rooted $dx" "$rooted $da" "gh attestation verify $dx $opts" "gh attestation verify $da $opts"
holds "  ... and --pkgrel" grep -qx 'pkgrel=2' "$v/out/PKGBUILD"

for n in x86_64 aarch64; do
  echo "$n" >"$v/pill-release-refuses"
  exits "verified: $n: a signature, or a checksum, that does not verify" 1 run; none
  holds "  ... gh is not asked" [ -z "$(grep '^gh' "$v/calls")" ]
  rm "$v/pill-release-refuses"
  echo "$n" >"$v/pill-release-fails"
  exits "verified: $n: pill-release says all is well, and fails" 1 run; none
  said "Pill-v1.2.3-linux-$n.deb against it, does not verify"
  holds "  ... gh is not asked" [ -z "$(grep '^gh' "$v/calls")" ]
  rm "$v/pill-release-fails"
  echo "$n" >"$v/gh-refuses"
  exits "verified: $n: no SLSA provenance" 1 run; none
  said "Pill-v1.2.3-linux-$n.deb has no SLSA provenance"
  exits "verified: $n: no SLSA provenance in the bundle" 1 run --bundle "$v/bundle.json"; none
  rm "$v/gh-refuses"
  for c in "" "$other"; do
    echo "$c" >"$v/sha256-$n"
    exits "verified: $n: a manifest whose SHA-256 is '$c'" 1 run; none
    said "does not say the SHA-256 of Pill-v1.2.3-linux-$n.deb"
  done
  told
  # Each .deb is held from the first check to after the last, whichever is
  # being checked as it changes.
  for tool in pill-release gh; do
    for while_of in x86_64 aarch64; do
      echo "[ \$arch != $while_of ] || printf x >>'$v/Pill-v1.2.3-linux-$n.deb'" >"$v/$tool-does"
      exits "verified: $n: changes while $tool checks $while_of" 1 run; none
      said "Pill-v1.2.3-linux-$n.deb changed while it was checked"
      rm "$v/$tool-does"; debs_afresh
    done
  done
done

# The commit: the signed manifest's, --commit's only where it names none.
exits "verified: another commit than the signed manifest's" 1 run --commit "$other"; none
holds "  ... gh is not asked" [ -z "$(grep '^gh' "$v/calls")" ]
for c in "" abc123; do
  echo "$c" >"$v/commit"
  exits "verified: a manifest whose commit is '$c', and no --commit" 1 run; none
  check "  ... with --commit" run --commit "$commit"
  said "names no full commit"
  calls "which gh is asked for" "$pr $dx" "$pr $da" "gh attestation verify $dx $by" "gh attestation verify $da $by"
done
told

for c in "" redpill; do
  echo "$c" >"$v/channel"
  exits "verified: a manifest whose channel is '$c'" 1 run; none
  said "named another channel than stable"
done
told

exits "verified: another version than asked for" 1 run --version 1.2.4; none
echo 1.2.4 >"$v/version"
exits "verified: a manifest of another version than the .debs'" 1 run; none
# (The last as JSON writes 1.2.3"; id.)
for c in "" 1.0.2-redpill.1 '1.2.3\"; id'; do
  printf '%s\n' "$c" >"$v/version"
  exits "verified: a manifest whose version is '$c'" 1 run; none
  said "named no stable version"
done
told
# One manifest for both: not one for x86_64 and another for aarch64.
echo "[ \$arch != aarch64 ] || echo 1.2.4 >'$v/version'" >"$v/pill-release-does"
exits "verified: a manifest that becomes another version's" 1 run; none
said "the signed manifest changed while it was checked"
told
echo "[ \$arch != aarch64 ] || echo $other >'$v/commit'" >"$v/pill-release-does"
exits "verified: a manifest that becomes another commit's" 1 run; none
said "the signed manifest changed while it was checked"
rm "$v/pill-release-does"; told

exits "verified: each .deb given as the other" 1 run --deb-x86_64 "$da" --deb-aarch64 "$dx"; none
exits "verified: one .deb given as both" 1 run --deb-aarch64 "$dx"; none
said "is not Pill-v1.2.3-linux-aarch64.deb"
cp "$dx" "$v/Pill-v1.2.3-linux-x86_64.rpm"
exits "verified: another of the release's files" 1 run --deb-x86_64 "$v/Pill-v1.2.3-linux-x86_64.rpm"; none
exits "verified: no pill-release" 1 run --pill-release "$v/none"; none
asked_nothing
for f in "--version 1.0.2-redpill.1" "--version v" "--pkgrel 0" "--sha256-x86_64 $sha" "--sha256-aarch64 $sha" "--sums $tmp/SHA256SUMS" "--commit 0123456" "--repo pill" \
  "--bundle $v/none" "--manifest $v/none" "--sig $v/none" "--root $v/none" "--deb-x86_64 $v/none" "--deb-aarch64 $v/none"; do
  # shellcheck disable=SC2086 # an option and its value
  exits "verified: $f" 2 run $f; none
  asked_nothing
done
exits "verified: no --sig" 2 no --deb-x86_64 "$dx" --deb-aarch64 "$da" --manifest "$v/manifest.json"
exits "verified: no --manifest" 2 no --deb-x86_64 "$dx" --deb-aarch64 "$da" --sig "$v/manifest.json.sig"
exits "verified: no --deb-aarch64" 2 no --deb-x86_64 "$dx" --manifest "$v/manifest.json" --sig "$v/manifest.json.sig"
exits "verified: no --deb-x86_64" 2 no --deb-aarch64 "$da" --manifest "$v/manifest.json" --sig "$v/manifest.json.sig"
# A check spoken of with a checksum taken on trust is one nobody made.
for f in "--manifest $v/manifest.json" "--sig $v/manifest.json.sig" "--bundle $v/bundle.json" "--commit $commit" "--repo o/r" "--root $v/root.json" "--pill-release x" --deny-self-hosted-runners; do
  # shellcheck disable=SC2086 # an option and its value
  exits "${f%% *} with --sums" 2 no --version 1.2.3 --sums "$tmp/SHA256SUMS" $f
  # shellcheck disable=SC2086
  exits "${f%% *} with checksums" 2 no --version 1.2.3 --sha256-x86_64 "$sha" --sha256-aarch64 "$sha2" $f
done
holds "nothing refused wrote anything" [ ! -e "$tmp/no" ]

# ------------------------------------------------------- what is there already
o="$tmp/there"
keep() { env PATH="$v/bin:$PATH" "$bash_bin" "$render" --deb-x86_64 "$dx" --deb-aarch64 "$da" --manifest "$v/manifest.json" --sig "$v/manifest.json.sig" --out-dir "$o"; }
mkdir "$o"; echo old >"$o/PKGBUILD"; echo old >"$o/.SRCINFO"; echo mine >"$o/.gitignore"
old_kept() { [ "$(cat "$o/PKGBUILD" "$o/.SRCINFO" "$o/.gitignore")" = "$(printf 'old\nold\nmine')" ] && [ "$(ls -A "$o" | wc -l | tr -d ' ')" = 3 ] && ok "  ... what was there is kept" || bad "  ... $(ls -lA "$o")"; }
echo aarch64 >"$v/gh-refuses"
exits "refused, over a package there already" 1 keep; old_kept
rm "$v/gh-refuses"
check "over a package there already" keep
holds "  ... which is replaced" diff "$v/by-hand/PKGBUILD" "$o/PKGBUILD"
holds "  ... whole" diff "$v/by-hand/.SRCINFO" "$o/.SRCINFO"
holds "  ... and nothing else" [ "$(cat "$o/.gitignore")" = mine ]
echo target >"$tmp/target"
for name in PKGBUILD .SRCINFO; do
  for kind in link dangling pipe folder; do
    rm -rf "$o"; mkdir "$o"
    case "$kind" in
      link) ln -s "$tmp/target" "$o/$name" ;;
      dangling) ln -s none "$o/$name" ;;
      pipe) mkfifo "$o/$name" ;;
      folder) mkdir "$o/$name" ;;
    esac
    was="$(ls -lA "$o")"
    exits "$name there is a $kind" 2 by_sha --version 1.2.3 --out-dir "$o"
    said "$o/$name is there and is not a regular file"
    : >"$v/calls"
    exits "  ... on a verified render" 2 keep
    asked_nothing
    holds "  ... left as it was, nothing beside it" [ "$(ls -lA "$o")" = "$was" ]
  done
  # And again before either is written: a link put there while gh checks.
  rm -rf "$o"; mkdir "$o"
  echo "[ -L '$o/$name' ] || ln -s '$tmp/target' '$o/$name'" >"$v/gh-does"
  exits "$name becomes a link while the .debs are checked" 2 keep
  rm "$v/gh-does"
  holds "  ... the link left as it was, nothing beside it" [ "$(ls -A "$o")" = "$name" ]
done
holds "what the links name is as it was" [ "$(cat "$tmp/target")" = target ]
echo file >"$tmp/file"
exits "--out-dir is a file" 2 by_sha --version 1.2.3 --out-dir "$tmp/file"
ln -s none "$tmp/dangling"
exits "--out-dir is a link to nothing" 2 by_sha --version 1.2.3 --out-dir "$tmp/dangling"

# The real pill-release, where one is built: a release signed with a test key.
real_pr="$pill/../target/debug/pill-release"
[ -x "$real_pr" ] || real_pr="$pill/target/debug/pill-release"
if [ -x "$real_pr" ]; then
  mkdir "$v/real"
  cp "$dx" "$da" "$v/real/"
  "$real_pr" sums --dist "$v/real" && "$real_pr" root test >"$v/root.json"
  check "a release signed here" "$real_pr" sign v1.2.3 --dist "$v/real" --seq 1 --test-key primary --no-attestation --commit "$commit" --root "$v/root.json" --protocol 1..1
  real() { run --deb-x86_64 "$v/real/$x" --deb-aarch64 "$v/real/$a" --manifest "$v/real/manifest.json" --sig "$v/real/manifest.json.sig" --pill-release "$real_pr" "$@"; }
  check "  ... renders under its root" real --root "$v/root.json"
  exits "  ... not under the release keys" 1 real; none
  printf x >>"$v/real/$a"
  exits "  ... nor with one byte more in one" 1 real --root "$v/root.json"; none
else
  echo "skip verified, with the real pill-release: none is built"
fi
finish
