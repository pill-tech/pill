#!/usr/bin/env bash
# Tests of pill/scripts/build-release.sh's plan, offline: what it would build
# (PILL_RELEASE_PLAN_ONLY=1 stops it before anything is compiled). Checks
# that a release is built as it always was by default (one codegen unit;
# macOS aarch64, x86_64 and universal), that PILL_RELEASE_MODE=fast and
# PILL_MACOS_ARCHES=<arch> are taken for a Redpill version alone and say
# exactly what they do (16 codegen units; that arch alone, no universal),
# that an unknown value, or one for the wrong os, stops the build, the
# Isolated VM's helpers each arch gets (libkrun on aarch64 alone on macOS,
# pill-vm-darwin and pill-vm-net for every Mac target), and that the
# checkout, Cargo home and rustup home are remapped for rustc and for the
# C and C++ cc-rs compiles alike (CFLAGS_<target>, CXXFLAGS_<target>,
# after any already set), and for the host's rustc (proc macros, build
# scripts) through the RUSTC_WRAPPER it writes, tested here on its own, that
# std's files keep rustc's own name for them where rust-src is installed, and
# that cargo is run through the link at one fixed path, under a lock that
# lets one release build at a time through and stops a build that lost it
# before it packs. And the Redpill speedup's two: a prebuilt web app
# (--app-dist, PILL_PREBUILT_APP_DIST) taken only when it holds index.html
# and assets/, and the libkrun cache (--libkrun-cache,
# PILL_LIBKRUN_CACHE_DIR) read by a fast Redpill build alone, never with
# libkrun.sh's own test stand-ins (vm_helpers, taken out and run on its
# own); and pill/crates/node/vm/krun/libkrun.sh's cache itself, with
# stand-in curl, cargo and rustc: a miss builds and stores, a hit builds
# nothing, any input changing (rustc, RUSTFLAGS, a patch, the lock) is a
# miss, an entry that does not check out is rebuilt, a cache that cannot be
# written is never said stored, and a reproducible or stable build never
# reads it. And Linux's static musl build: its targets, the musl C and C++
# compilers (pill/scripts/ci/setup-musl.sh: where it installs, what it
# hands cargo and cc-rs, a download that does not match its pin refused,
# nothing half installed, a warm cache used with no network, the wrapper
# taking out cc-rs's --target=), +crt-static in the musl target's own
# rustflags alone, Cua Driver's -gnu pin, and the static-ELF gate
# (static_elf, taken out and run on its own: a program interpreter or a
# NEEDED library fails it, and so does a machine with no readelf), and
# where each program is staged from (stage_bins, taken out and run on its
# own: on Linux the node's programs from the musl folders alone, so a dry
# run whose musl build failed leaves them out rather than pack a glibc
# twin). Runs under macOS's /bin/bash 3.2 too.
#
#   bash pill/scripts/tests/build-release.sh
set -uo pipefail
here="$(cd "$(dirname "$0")/.." && pwd)"
script="$here/build-release.sh"
# No folder, no tests: never a trap that removes an empty or unknown path.
tmp="$(mktemp -d "${TMPDIR:-/tmp}/pill-build-release-test.XXXXXX")" || exit 1
[ -n "$tmp" ] || exit 1
tmp="$(cd "$tmp" && pwd)" || exit 1
[ -n "$tmp" ] || exit 1
trap 'rm -rf "$tmp"' EXIT
failed=0 passed=0

ok() { passed=$((passed + 1)); echo "ok   $1"; }
bad() { failed=$((failed + 1)); echo "FAIL $1" >&2; }
exits() { # <name> <code> <command...>: passes when the command exits with code
  local name="$1" want="$2"; shift 2
  "$@" >"$tmp/out" 2>"$tmp/err"
  local got=$?
  if [ "$got" = "$want" ]; then ok "$name"; else bad "$name: exit $got, not $want ($(tail -n 5 "$tmp/err"))"; fi
}
says() { # <name> <file> <line>: passes when the file holds the whole line
  if grep -qxF -- "$3" "$2"; then ok "$1"; else bad "$1: '$3' not in $(basename "$2"): $(tail -n 5 "$2")"; fi
}
says_text() { # <name> <file> <text>
  if grep -qF -- "$3" "$2"; then ok "$1"; else bad "$1: '$3' not in $(basename "$2"): $(tail -n 5 "$2")"; fi
}
check() { # <name> <command...>: passes when the command succeeds
  local name="$1"; shift
  if "$@" >"$tmp/check.out" 2>&1; then ok "$name"; else bad "$name: $(tail -n 5 "$tmp/check.out")"; fi
}

mkdir -p "$tmp/app"
printf '<!doctype html>' >"$tmp/app/index.html"

# A rustc that says the sysroot and commit it is told to: no Rust needed.
mkdir -p "$tmp/rustbin"
cat >"$tmp/rustbin/rustc" <<'RUSTC'
#!/bin/sh
case "$*" in
  "--print sysroot") echo "$STUB_SYSROOT" ;;
  -vV) echo "rustc 1.2.3"; [ -z "$STUB_COMMIT" ] || echo "commit-hash: $STUB_COMMIT"; echo "host: x" ;;
  *) echo "stub rustc: $*" >&2; exit 1 ;;
esac
RUSTC
chmod +x "$tmp/rustbin/rustc"
stub_rust=(PATH="$tmp/rustbin:$PATH" STUB_SYSROOT=/rh/toolchains/t/ STUB_COMMIT=c0ffee)

# The plan alone, with nothing inherited that would change it.
plan() { # [VAR=value...] -- version os
  local -a vars=()
  while [ "$1" != -- ]; do vars+=("$1"); shift; done
  shift
  env -u PILL_RELEASE_MODE -u PILL_MACOS_ARCHES -u PILL_BUILD_VERSION -u CARGO_PROFILE_RELEASE_CODEGEN_UNITS \
    -u RUSTC_WRAPPER -u CARGO_BUILD_RUSTC_WRAPPER \
    -u CFLAGS_aarch64_apple_darwin -u CXXFLAGS_aarch64_apple_darwin -u CFLAGS_x86_64_apple_darwin -u CXXFLAGS_x86_64_apple_darwin \
    -u CFLAGS_x86_64_unknown_linux_gnu -u CXXFLAGS_x86_64_unknown_linux_gnu -u CFLAGS_aarch64_unknown_linux_gnu -u CXXFLAGS_aarch64_unknown_linux_gnu \
    -u CFLAGS_x86_64_unknown_linux_musl -u CXXFLAGS_x86_64_unknown_linux_musl -u CFLAGS_aarch64_unknown_linux_musl -u CXXFLAGS_aarch64_unknown_linux_musl \
    -u CARGO_TARGET_X86_64_UNKNOWN_LINUX_MUSL_RUSTFLAGS -u CARGO_TARGET_AARCH64_UNKNOWN_LINUX_MUSL_RUSTFLAGS -u PILL_EXTRA_RUSTFLAGS \
    -u PILL_PREBUILT_APP_DIST -u PILL_LIBKRUN_CACHE_DIR -u CL_FLAGS -u PILL_XWIN_CACHE \
    SOURCE_DATE_EPOCH=1700000000 PILL_RELEASE_PLAN_ONLY=1 PILL_MUSL_CACHE_DIR="$tmp/musl-cache" \
    "${stub_rust[@]}" ${vars[@]+"${vars[@]}"} \
    bash "$script" "$1" "$2" "$tmp/app" "$tmp/out-dir"
}

exits "bash -n build-release.sh" 0 bash -n "$script"

# ------------------------------------------------- the defaults: unchanged
for v in 0.1.1 0.1.1-redpill.2; do
  exits "macos $v by default" 0 plan -- "$v" macos
  says "  ... reproducible" "$tmp/out" "mode: reproducible"
  says "  ... one codegen unit" "$tmp/out" "CARGO_PROFILE_RELEASE_CODEGEN_UNITS=1"
  says "  ... both Macs" "$tmp/out" "targets: aarch64-apple-darwin x86_64-apple-darwin"
  says "  ... and universal" "$tmp/out" "arches: aarch64 x86_64 universal"
done
cua_tag="$(jq -r '.tag // empty' "$here/../packaging/cua-driver.json")"
exits "the plan names the bundled cua-driver" 0 plan -- 0.1.1 linux
case "$cua_tag" in cua-driver-rs-v[0-9]*) ok "  ... pill/packaging/cua-driver.json pins a cua-driver-rs tag" ;; *) bad "  ... no cua-driver-rs tag pinned: '$cua_tag'" ;; esac
says "  ... the pinned tag" "$tmp/out" "cua-driver: $cua_tag"
exits "a stable build with an inherited CARGO_PROFILE_RELEASE_CODEGEN_UNITS" 0 plan CARGO_PROFILE_RELEASE_CODEGEN_UNITS=8 -- 0.1.1 macos
says "  ... is one codegen unit all the same" "$tmp/out" "CARGO_PROFILE_RELEASE_CODEGEN_UNITS=1"
exits "PILL_MACOS_ARCHES=all and reproducible, said outright, for stable" 0 plan PILL_RELEASE_MODE=reproducible PILL_MACOS_ARCHES=all -- 0.1.1 macos
says "  ... every arch" "$tmp/out" "arches: aarch64 x86_64 universal"
exits "linux by default" 0 plan -- 0.1.1 linux
says "  ... one codegen unit" "$tmp/out" "CARGO_PROFILE_RELEASE_CODEGEN_UNITS=1"
case "$(uname -m)" in aarch64 | arm64) la=aarch64 ;; *) la=x86_64 ;; esac
says "  ... the hub's side: this host's arch, glibc" "$tmp/out" "targets: $la-unknown-linux-gnu"
says "  ... the node's: its static musl twin" "$tmp/out" "node-targets: $la-unknown-linux-musl"

# -------------------------------------------------- Redpill's fast build
for a in aarch64 x86_64; do
  exits "a Redpill macos build, fast, $a alone" 0 plan PILL_RELEASE_MODE=fast PILL_MACOS_ARCHES="$a" -- 0.1.1-redpill.2 macos
  says "  ... fast" "$tmp/out" "mode: fast"
  says "  ... codegen in parallel" "$tmp/out" "CARGO_PROFILE_RELEASE_CODEGEN_UNITS=16"
  says "  ... $a's target alone" "$tmp/out" "targets: $a-apple-darwin"
  says "  ... and no universal" "$tmp/out" "arches: $a"
done
exits "a leading v on a Redpill version" 0 plan PILL_RELEASE_MODE=fast PILL_MACOS_ARCHES=aarch64 -- v0.1.1-redpill.12 macos
says "  ... taken" "$tmp/out" "targets: aarch64-apple-darwin"
exits "fast alone keeps every Mac arch" 0 plan PILL_RELEASE_MODE=fast -- 0.1.1-redpill.2 macos
says "  ... 16 units" "$tmp/out" "CARGO_PROFILE_RELEASE_CODEGEN_UNITS=16"
says "  ... and universal" "$tmp/out" "arches: aarch64 x86_64 universal"
exits "one arch, reproducible" 0 plan PILL_MACOS_ARCHES=aarch64 -- 0.1.1-redpill.2 macos
says "  ... one unit" "$tmp/out" "CARGO_PROFILE_RELEASE_CODEGEN_UNITS=1"
says "  ... aarch64 alone" "$tmp/out" "arches: aarch64"
exits "a Redpill linux build, fast" 0 plan PILL_RELEASE_MODE=fast -- 0.1.1-redpill.2 linux
says "  ... 16 units" "$tmp/out" "CARGO_PROFILE_RELEASE_CODEGEN_UNITS=16"

# ------------------------------------------- stable is never built fast
for v in 0.1.1 1.0.0 0.1.1-rc.1 0.1.1-redpill.0 0.1.1-redpill 0.1.1-redpill.1+abc; do
  exits "PILL_RELEASE_MODE=fast for $v is refused" 2 plan PILL_RELEASE_MODE=fast -- "$v" macos
  says_text "  ... a Redpill build's alone" "$tmp/err" "is for a Redpill build alone"
  exits "PILL_MACOS_ARCHES=aarch64 for $v is refused" 2 plan PILL_MACOS_ARCHES=aarch64 -- "$v" macos
done
exits "fast for stable linux is refused too" 2 plan PILL_RELEASE_MODE=fast -- 0.1.1 linux

# ----------------------------------------------- unknown values stop it
for m in Fast FAST quick 1 ""; do
  [ -n "$m" ] || continue
  exits "PILL_RELEASE_MODE=$m is refused" 2 plan PILL_RELEASE_MODE="$m" -- 0.1.1-redpill.2 macos
  says_text "  ... naming the values" "$tmp/err" "PILL_RELEASE_MODE is reproducible or fast"
done
for a in universal arm64 host x86_64,aarch64 "aarch64 x86_64"; do
  exits "PILL_MACOS_ARCHES='$a' is refused" 2 plan PILL_MACOS_ARCHES="$a" -- 0.1.1-redpill.2 macos
  says_text "  ... naming the values" "$tmp/err" "PILL_MACOS_ARCHES is all, aarch64 or x86_64"
done
exits "PILL_MACOS_ARCHES for a linux build is refused" 2 plan PILL_MACOS_ARCHES=aarch64 -- 0.1.1-redpill.2 linux
says_text "  ... macos alone" "$tmp/err" "is for macos builds alone"
exits "PILL_BUILD_VERSION not the version packed" 2 plan PILL_BUILD_VERSION=0.1.1-redpill.3 -- 0.1.1-redpill.2 macos

# ------------------------------------------------------ PillNode.app
exits "macos packs PillNode.app in every arch" 0 plan -- 0.1.1 macos
says "  ... each tarball's" "$tmp/out" "node app: PillNode.app in aarch64 x86_64 universal"
exits "a Redpill macos build packs it for its arch" 0 plan PILL_RELEASE_MODE=fast PILL_MACOS_ARCHES=aarch64 -- 0.1.1-redpill.2 macos
says "  ... aarch64's" "$tmp/out" "node app: PillNode.app in aarch64"
exits "linux has no node app" 0 plan -- 0.1.1 linux
says "  ... none" "$tmp/out" "node app: none"

# ------------------------------------------ the Isolated VM's helpers
exits "macos, every arch" 0 plan -- 0.1.1 macos
says "  ... libkrun on aarch64 alone; darwin and net for both" "$tmp/out" "vm: aarch64=libkrun+darwin+net x86_64=darwin+net"
exits "a Redpill macos build, aarch64 alone" 0 plan PILL_RELEASE_MODE=fast PILL_MACOS_ARCHES=aarch64 -- 0.1.1-redpill.2 macos
says "  ... libkrun, darwin and net" "$tmp/out" "vm: aarch64=libkrun+darwin+net"
exits "a Redpill macos build, x86_64 alone" 0 plan PILL_RELEASE_MODE=fast PILL_MACOS_ARCHES=x86_64 -- 0.1.1-redpill.2 macos
says "  ... darwin and net, no libkrun" "$tmp/out" "vm: x86_64=darwin+net"
exits "linux" 0 plan -- 0.1.1 linux
says "  ... libkrun and net on this host's arch, no darwin" "$tmp/out" "vm: $la=libkrun+net"
exits "windows" 0 plan -- 0.1.1 windows
says "  ... libkrun's Windows build and net" "$tmp/out" "vm: x86_64=libkrun+net"
says_text "  ... the C runtime linked in, no PDB named" "$tmp/out" "CARGO_TARGET_X86_64_PC_WINDOWS_MSVC_RUSTFLAGS=-C target-feature=+crt-static -C link-arg=/DEBUG:NONE --remap-path-prefix="
if grep -q '^RUSTFLAGS=' "$tmp/out"; then bad "  ... and no RUSTFLAGS, which would take their place"; else ok "  ... and no RUSTFLAGS, which would take their place"; fi
says "  ... and the desktop app's installer" "$tmp/out" "desktop installer: pill-desktop-v0.1.1-windows-x86_64.exe"
exits "windows, a version its programs would not say" 2 env -u PILL_BUILD_VERSION SOURCE_DATE_EPOCH=1700000000 TMPDIR=/nonexistent PILL_RELEASE_PLAN_ONLY=0 "${stub_rust[@]}" bash "$script" 9.8.7 windows "$tmp/app" "$tmp/out-dir"
if [ "$(uname -s)" = Linux ]; then says_text "  ... said, before anything is built" "$tmp/err" "not 9.8.7: set PILL_BUILD_VERSION=9.8.7; nothing was built"; fi
check "every program built for windows is held to the version packed" grep -qF -- '--check-versioninfo --expected-version "$version" "$out/bin/x86_64" || exit 1' "$script"
# The Tauri CLI on Linux packs nothing, for Windows either, where pkg-config
# finds no tray library: put there, and looked for before anything is built.
tray="$(grep -n 'apt-install.sh" nsis .*pkg-config.* libayatana-appindicator3-dev' "$script" | cut -d: -f1)"
looked="$(grep -n '^  pkg-config --exists ayatana-appindicator3-0.1 || .*exit 1' "$script" | cut -d: -f1)"
built="$(grep -n '^  rustc --version$' "$script" | cut -d: -f1)"
check "windows' tools have what the Tauri CLI packs with, before anything is built" test "${tray:-0}" -gt 0 -a "${tray:-0}" -lt "${looked:-0}" -a "${looked:-0}" -lt "${built:-0}"
# Every program packed for Windows is one a package named for it builds.
for p in $(sed -n 's/^windows_pkgs=(\(.*\))$/\1/p' "$script"); do
  toml="$(grep -lxF "name = \"$p\"" "$here"/../crates/*/Cargo.toml | head -n 1)"
  sed -n '/^\[\[bin\]\]/,/^name/s/^name = "\(.*\)"/\1/p' "$toml"
done | sort -u >"$tmp/windows-bins"
sed -n '/^\[\[bin\]\]/,/^name/s/^name = "\(.*\)"/\1/p' "$here/../crates/node/Cargo.toml" >>"$tmp/windows-bins"
for b in $(sed -n 's/^bins=(\(.*\))$/\1/p' "$script"); do
  grep -qxF "$b" "$tmp/windows-bins" || bad "windows builds no $b"
done
check "windows builds every program that is packed" test "$(sed -n 's/^bins=(\(.*\))$/\1/p' "$script" | wc -w)" -ge 24

# ------------------------------- the paths remapped, rustc's and C/C++'s
# cc-rs (ring, libsqlite3-sys, luau0-src, ...) is given the same three maps
# as rustc, per target, after whatever C flags were already set.
repo="$(cd "$here/../.." && pwd)"
maps="-ffile-prefix-map=$repo=/build -ffile-prefix-map=/tmp/pill-release-src=/build -ffile-prefix-map=/ch=/cargo -ffile-prefix-map=/rh=/rustup"
exits "macos, the paths remapped" 0 plan CARGO_HOME=/ch RUSTUP_HOME=/rh -- 0.1.1 macos
says_text "  ... rustc's checkout" "$tmp/out" "--remap-path-prefix=$repo=/build"
says_text "  ... rustc's link to it" "$tmp/out" "--remap-path-prefix=/tmp/pill-release-src=/build"
says "  ... cargo through the link at one fixed path" "$tmp/out" "cargo runs through: /tmp/pill-release-src (a link to the checkout)"
says_text "  ... rustc's Cargo home" "$tmp/out" "--remap-path-prefix=/ch=/cargo"
says_text "  ... rustc's rustup home" "$tmp/out" "--remap-path-prefix=/rh=/rustup"
says_text "  ... and rust-src, inside it, after it" "$tmp/out" "--remap-path-prefix=/rh=/rustup --remap-path-prefix=/rh/toolchains/t/lib/rustlib/src/rust=/rustc/c0ffee "
for t in aarch64_apple_darwin x86_64_apple_darwin; do
  says "  ... CFLAGS_$t" "$tmp/out" "CFLAGS_$t=$maps"
  says "  ... CXXFLAGS_$t" "$tmp/out" "CXXFLAGS_$t=$maps"
done
exits "linux, the paths remapped" 0 plan CARGO_HOME=/ch RUSTUP_HOME=/rh -- 0.1.1 linux
# The programs' musl target, with the Zig toolchain's folder mapped too; and
# this runner's glibc triple, which the Isolated VM's helpers (libkrun's C)
# are compiled for, with the three maps as before.
musl_dir="$(PILL_MUSL_CACHE_DIR="$tmp/musl-cache" bash "$here/ci/setup-musl.sh" --dir)"
lt="${la}_unknown_linux_musl"
lg="${la}_unknown_linux_gnu"
says "  ... CFLAGS_$lt" "$tmp/out" "CFLAGS_$lt=$maps -ffile-prefix-map=$musl_dir=/musl"
says "  ... CXXFLAGS_$lt" "$tmp/out" "CXXFLAGS_$lt=$maps -ffile-prefix-map=$musl_dir=/musl"
says "  ... CFLAGS_$lg (libkrun)" "$tmp/out" "CFLAGS_$lg=$maps"
says "  ... CXXFLAGS_$lg (libkrun)" "$tmp/out" "CXXFLAGS_$lg=$maps"
exits "C flags already set for the target" 0 plan CARGO_HOME=/ch RUSTUP_HOME=/rh CFLAGS_aarch64_apple_darwin="-O2 -g0" CXXFLAGS_aarch64_apple_darwin=-Wall -- 0.1.1 macos
says "  ... kept, the maps after them" "$tmp/out" "CFLAGS_aarch64_apple_darwin=-O2 -g0 $maps"
says "  ... C++'s too" "$tmp/out" "CXXFLAGS_aarch64_apple_darwin=-Wall $maps"
says "  ... the other target's untouched" "$tmp/out" "CFLAGS_x86_64_apple_darwin=$maps"
# Windows: the same maps and link. cargo-xwin writes CFLAGS_<target> over any
# that is set, and reads CL_FLAGS, clang-cl's.
cl_maps="/clang:-ffile-prefix-map=$repo=/build /clang:-ffile-prefix-map=/tmp/pill-release-src=/build /clang:-ffile-prefix-map=/ch=/cargo /clang:-ffile-prefix-map=/rh=/rustup /clang:-ffile-prefix-map=/xw=/xwin"
exits "windows (MSVC), the paths remapped" 0 plan CARGO_HOME=/ch RUSTUP_HOME=/rh PILL_XWIN_CACHE=/xw/ -- 0.1.1 windows
says "  ... rustc's, in the target's own flags" "$tmp/out" "CARGO_TARGET_X86_64_PC_WINDOWS_MSVC_RUSTFLAGS=-C target-feature=+crt-static -C link-arg=/DEBUG:NONE --remap-path-prefix=$repo=/build --remap-path-prefix=/tmp/pill-release-src=/build --remap-path-prefix=/ch=/cargo --remap-path-prefix=/rh=/rustup --remap-path-prefix=/rh/toolchains/t/lib/rustlib/src/rust=/rustc/c0ffee"
says "  ... clang-cl's, and Microsoft's headers" "$tmp/out" "CL_FLAGS=$cl_maps"
if grep -q '^C\(XX\)\{0,1\}FLAGS_' "$tmp/out"; then bad "  ... none where cargo-xwin would write over them"; else ok "  ... none where cargo-xwin would write over them"; fi
says "  ... the host's rustc, through the wrapper" "$tmp/out" "host rustc: the same maps, through RUSTC_WRAPPER (then rustc itself)"
says "  ... cargo through the link at one fixed path" "$tmp/out" "cargo runs through: /tmp/pill-release-src (a link to the checkout)"
exits "CL_FLAGS already set" 0 plan CARGO_HOME=/ch RUSTUP_HOME=/rh PILL_XWIN_CACHE=/xw CL_FLAGS=/W0 -- 0.1.1 windows
says "  ... kept, the maps after them" "$tmp/out" "CL_FLAGS=/W0 $cl_maps"
# cargo-xwin resolves the links in the cache's path, so the map names what they lead to.
xw="$(mkdir -p "$tmp/xwin/real" && cd "$tmp/xwin" && pwd -P)"
ln -s real "$tmp/xwin/link"
for to in "" /not/yet; do
  exits "an xwin cache through a link${to:+, its end not made yet}" 0 plan CARGO_HOME=/ch RUSTUP_HOME=/rh PILL_XWIN_CACHE="$tmp/xwin/link$to/" -- 0.1.1 windows
  says "  ... mapped as cargo-xwin names it" "$tmp/out" "CL_FLAGS=${cl_maps%/xw=/xwin}$xw/real$to=/xwin"
done
check "  ... and no folder made by a plan" test ! -e "$tmp/xwin/real/not"
# Both of Windows' cargo builds and the desktop app's go through the link, and
# it is checked once more after the last.
check "windows' cargo builds go through the link" test "$(grep -c 'cargo xwin build .*--manifest-path "$src/pill/' "$script")" = 2 -a "$(grep -c 'cargo xwin build' "$script")" = 2
check "  ... and the desktop app's" grep -qF 'PILL_SRC_LINK="$src_link" bash "$here/build-windows-desktop.sh"' "$script"
desktop="$(grep -nF 'PILL_SRC_LINK="$src_link" bash' "$script" | cut -d: -f1)"
again="$(grep -nF 'check_src_link || { rm -f "$out/dist/$installer"; exit 1; }' "$script" | cut -d: -f1)"
summed="$(grep -nF 'sha256sum "$installer"' "$script" | cut -d: -f1)"
check "  ... the link checked after it, before its installer is summed" test "${desktop:-0}" -gt 0 -a "${desktop:-0}" -lt "${again:-0}" -a "${again:-0}" -lt "${summed:-0}"
exits "the host's rustc (proc macros, build scripts)" 0 plan -- 0.1.1 linux
says "  ... remapped through the wrapper" "$tmp/out" "host rustc: the same maps, through RUSTC_WRAPPER (then rustc itself)"
exits "a RUSTC_WRAPPER already set" 0 plan RUSTC_WRAPPER=/opt/sccache -- 0.1.1 linux
says "  ... is handed on to" "$tmp/out" "host rustc: the same maps, through RUSTC_WRAPPER (then /opt/sccache)"
exits "a CARGO_BUILD_RUSTC_WRAPPER already set" 0 plan CARGO_BUILD_RUSTC_WRAPPER=/opt/sccache2 -- 0.1.1 linux
says "  ... is handed on to too" "$tmp/out" "host rustc: the same maps, through RUSTC_WRAPPER (then /opt/sccache2)"
exits "both set" 0 plan RUSTC_WRAPPER=/opt/a CARGO_BUILD_RUSTC_WRAPPER=/opt/b -- 0.1.1 linux
says "  ... RUSTC_WRAPPER first, as cargo takes it" "$tmp/out" "host rustc: the same maps, through RUSTC_WRAPPER (then /opt/a)"
exits "homes given with a trailing /" 0 plan CARGO_HOME=/ch/ RUSTUP_HOME=/rh// -- 0.1.1 linux
says_text "  ... rustc's maps without it" "$tmp/out" "--remap-path-prefix=/ch=/cargo --remap-path-prefix=/rh=/rustup"
says "  ... the C maps too" "$tmp/out" "CFLAGS_$lg=$maps"
exits "a home that is / itself" 0 plan CARGO_HOME=/ RUSTUP_HOME=/rh -- 0.1.1 linux
says_text "  ... stays /" "$tmp/out" "--remap-path-prefix=/=/cargo"
# A rustc that does not say where rust-src would be, or its own name for it.
exits "no sysroot stops the build" 1 plan STUB_SYSROOT= -- 0.1.1 linux
says_text "  ... and says so" "$tmp/err" "rustc does not say its sysroot ('') and commit-hash ('c0ffee')"
exits "no commit-hash stops the build" 1 plan STUB_COMMIT= -- 0.1.1 linux
says_text "  ... and says so" "$tmp/err" "rustc does not say its sysroot ('/rh/toolchains/t') and commit-hash ('')"

# ------------------------- windows: rustc is asked once its tools are set up
# check-windows-msvc.sh --setup-only installs Rust on a box with none, and puts
# the pinned one ahead of a box's own. A copy of build-release.sh, with
# stand-ins for what it sets up and a link of its own, up to `rustc --version`,
# whose stand-in says the maps it was given; then no secret stops the build.
w="$tmp/win"
mkdir -p "$w/pill/scripts/ci" "$w/pill/crates/node/vm/net" "$w/bin" "$w/llvm" "$w/own" "$w/pinned"
sed "s|^src_link=/tmp/pill-release-src\$|src_link=$w/src|" "$script" >"$w/pill/scripts/build-release.sh"
check "the copy builds through a link of its own" grep -qxF "src_link=$w/src" "$w/pill/scripts/build-release.sh"
echo 'toolchain go1.2.3' >"$w/pill/crates/node/vm/net/go.mod"
cat >"$w/pill/scripts/ci/check-windows-msvc.sh" <<'SETUP'
XWIN_VERSION=1
XWIN_CRT_VERSION=2
XWIN_SDK_VERSION=3
echo setup >>"$WIN_LOG"
mkdir -p "$HOME/.cargo"
echo "export PATH=\"$WIN_PINNED:\$PATH\"" >"$HOME/.cargo/env"
SETUP
for s in apt-install setup-go; do : >"$w/pill/scripts/ci/$s.sh"; done
for b in jq makensis 7z cargo-tauri cargo-xwin go pkg-config; do printf '#!/bin/sh\n' >"$w/bin/$b"; done
printf '#!/bin/sh\necho tauri-cli %s\n' "$(sed -n 's/^TAURI_CLI_VERSION=//p' "$script")" >"$w/bin/cargo"
printf '#!/bin/sh\necho Linux\n' >"$w/bin/uname"
printf '#!/bin/sh\n' >"$w/llvm/llvm-readobj"
cat >"$w/pinned/rustc" <<'RUSTC'
#!/bin/sh
echo "pinned $*" >>"$WIN_LOG"
case "$*" in
  "--print sysroot") echo /rh/toolchains/pinned ;;
  -vV) echo "commit-hash: $WIN_COMMIT" ;;
  --version) echo "$CARGO_TARGET_X86_64_PC_WINDOWS_MSVC_RUSTFLAGS"; echo "RUSTFLAGS ${RUSTFLAGS-unset}"; echo "wrapper $PILL_REMAP_RUST_SRC=$PILL_REMAP_RUST_SRC_AS" ;;
esac
RUSTC
chmod +x "$w"/bin/* "$w/llvm/llvm-readobj" "$w/pinned/rustc"
win() { # rustc's exit code before the setup (127: none there) [VAR=value...]: the copy, for windows
  local code="$1"; shift
  rm -rf "${w:?}/home" "$w/log"; mkdir -p "$w/home"
  printf '#!/bin/sh\necho "own $*" >>"$WIN_LOG"\n[ %s = 0 ] || exit %s\ncase "$*" in -vV) echo "commit-hash: 0ld" ;; *) echo /own ;; esac\n' "$code" "$code" >"$w/own/rustc"
  chmod +x "$w/own/rustc"
  env -u PILL_RELEASE_MODE -u PILL_MACOS_ARCHES -u PILL_MACOS_PART -u PILL_PREBUILT_APP_DIST -u PILL_LIBKRUN_CACHE_DIR -u PILL_EXTRA_RUSTFLAGS \
    -u RUSTC_WRAPPER -u CARGO_BUILD_RUSTC_WRAPPER -u CL_FLAGS -u PILL_XWIN_CACHE -u PILL_RELEASE_PLAN_ONLY \
    -u PILL_HUB_GOOGLE_ANTIGRAVITY_CLIENT_SECRET -u PILL_ALLOW_MISSING_PROVIDER_SECRETS -u PILL_PACKAGE_ALLOW_MISSING \
    SOURCE_DATE_EPOCH=1700000000 PILL_GIT_SHA=t PILL_BUILD_VERSION=0.1.1 HOME="$w/home" CARGO_HOME=/ch RUSTUP_HOME=/rh PILL_LLVM_BIN="$w/llvm" \
    WIN_LOG="$w/log" WIN_PINNED="$w/pinned" WIN_COMMIT=c0ffee PATH="$w/own:$w/bin:$PATH" "$@" \
    bash "$w/pill/scripts/build-release.sh" 0.1.1 windows "$tmp/app" "$w/out"
}
for own in 127 0; do
  if [ "$own" = 0 ]; then name="a windows build on a box with a Rust of its own"; else name="a windows build on a box with no Rust"; fi
  exits "$name gets to the missing secret" 1 win "$own"
  says_text "  ... that one" "$tmp/err" "PILL_HUB_GOOGLE_ANTIGRAVITY_CLIENT_SECRET is not set"
  says "  ... Windows' tools set up first, and the Rust they leave asked alone" <(tr '\n' ';' <"$w/log"; echo) "setup;pinned --print sysroot;pinned -vV;pinned --version;"
  says "  ... its rust-src in the target's own flags, after rustup's" "$tmp/out" "-C target-feature=+crt-static -C link-arg=/DEBUG:NONE --remap-path-prefix=$w=/build --remap-path-prefix=$w/src=/build --remap-path-prefix=/ch=/cargo --remap-path-prefix=/rh=/rustup --remap-path-prefix=/rh/toolchains/pinned/lib/rustlib/src/rust=/rustc/c0ffee"
  says "  ... no RUSTFLAGS, which would take their place" "$tmp/out" "RUSTFLAGS unset"
  says "  ... and the wrapper's" "$tmp/out" "wrapper /rh/toolchains/pinned/lib/rustlib/src/rust=/rustc/c0ffee"
done
exits "no commit-hash once they are set up stops it" 1 win 127 WIN_COMMIT=
says_text "  ... and says so" "$tmp/err" "rustc does not say its sysroot ('/rh/toolchains/pinned') and commit-hash ('')"

# ----------------------------------------------- the rustc wrapper itself
# Taken out of build-release.sh as it writes it, and run with a stand-in for
# rustc that prints its arguments, one a line.
sed -n "/<<'RUSTC_REMAP'\$/,/^RUSTC_REMAP\$/p" "$script" | sed '1d;$d' >"$tmp/rustc-remap"
printf '#!/bin/sh\nfor a in "$@"; do echo "$a"; done\n' >"$tmp/rustc"
printf '#!/bin/sh\necho inner; exec "$@"\n' >"$tmp/inner"
chmod +x "$tmp/rustc-remap" "$tmp/rustc" "$tmp/inner"
wrap() { env PILL_REMAP_REPO=/r/repo PILL_REMAP_SRC=/tmp/pill-release-src PILL_REMAP_CARGO_HOME="/c h" PILL_REMAP_RUSTUP_HOME=/u PILL_REMAP_RUST_SRC=/u/t/src/rust PILL_REMAP_RUST_SRC_AS=/rustc/c0ffee "$@"; }
exits "the wrapper is a shell script" 0 sh -n "$tmp/rustc-remap"
exits "a compile through the wrapper" 0 wrap "$tmp/rustc-remap" "$tmp/rustc" --crate-name serde_derive --edition=2021 src/lib.rs
says "  ... keeps rustc's arguments" "$tmp/out" "src/lib.rs"
says "  ... the checkout" "$tmp/out" "--remap-path-prefix=/r/repo=/build"
says "  ... the link cargo runs through" "$tmp/out" "--remap-path-prefix=/tmp/pill-release-src=/build"
says "  ... the Cargo home, a space and all" "$tmp/out" "--remap-path-prefix=/c h=/cargo"
says "  ... the rustup home" "$tmp/out" "--remap-path-prefix=/u=/rustup"
says "  ... after rustc's own arguments, rust-src after the rustup home it is in" <(tail -n 2 "$tmp/out" | tr '\n' ' ' | sed 's/ $//') "--remap-path-prefix=/u=/rustup --remap-path-prefix=/u/t/src/rust=/rustc/c0ffee"
check "build-release.sh gives the wrapper both" grep -qF 'export PILL_REMAP_RUST_SRC="$rust_src" PILL_REMAP_RUST_SRC_AS="$rust_src_as"' "$script"
exits "a compile before rust-src is known (Windows' tools, set up)" 0 wrap PILL_REMAP_RUST_SRC= PILL_REMAP_RUST_SRC_AS= "$tmp/rustc-remap" "$tmp/rustc" --crate-name t lib.rs
says "  ... has the other maps and no empty one" <(tail -n 1 "$tmp/out") "--remap-path-prefix=/u=/rustup"
exits "rustc -vV through the wrapper" 0 wrap "$tmp/rustc-remap" "$tmp/rustc" -vV
if grep -q remap-path-prefix "$tmp/out"; then bad "  ... as it is"; else ok "  ... as it is"; fi
exits "an inner RUSTC_WRAPPER" 0 wrap PILL_REMAP_INNER_WRAPPER="$tmp/inner" "$tmp/rustc-remap" "$tmp/rustc" --crate-name t lib.rs
says "  ... runs" "$tmp/out" "inner"
says "  ... with the maps" "$tmp/out" "--remap-path-prefix=/r/repo=/build"

# --------------------------------- the link cargo runs through, its lock
# build-release.sh's lock block (take_src_link, check_src_link,
# release_src_link, cleanup), taken out as it is and run by a child build
# against a scratch path, never /tmp/pill-release-src. lockchild.sh <dir>
# <mode>: src_link is <dir>/src, its lock <dir>/src.lock, the checkout
# <dir>/repo; it takes the link, prints what it saw, and exits as <mode>
# says (check*: as check_src_link, before packing, does; 4 when it fails).
sed -n '/# --- src_link lock: begin/,/# --- src_link lock: end/p' "$script" >"$tmp/lock-block.sh"
cat >"$tmp/lockchild.sh" <<'CHILD'
set -euo pipefail
dir="$1" mode="${2:-ok}"
src_link="$dir/src" src_lock="$dir/src.lock" repo="$dir/repo" remap_dir="$dir/remap"
mkdir -p "$remap_dir"
# shellcheck source=/dev/null
. "$LOCK_BLOCK"
trap cleanup EXIT
[ "$mode" != self ] || ln -s "$$" "$src_lock"
take_src_link || exit 1
echo "pid=$$ lock=$(readlink "$src_lock") link=$(readlink "$src_link")"
case "$mode" in
  fail) exit 3 ;;
  steal) rm -f "$src_lock"; ln -s 999999999 "$src_lock" ;;
  ro) chmod 555 "$dir" ;;
  check) check_src_link || exit 4 ;;
  check-stolen) rm -f "$src_lock"; ln -s 999999999 "$src_lock"; check_src_link || exit 4 ;;
  check-gone) rm -f "$src_lock"; check_src_link || exit 4 ;;
  check-repointed) ln -sfn "$dir/other" "$src_link"; check_src_link || exit 4 ;;
esac
exit 0
CHILD
lk() { # <name> <want-exit> <dir> <mode>
  local name="$1" want="$2" dir="$3" mode="$4"
  LOCK_BLOCK="$tmp/lock-block.sh" bash "$tmp/lockchild.sh" "$dir" "$mode" >"$tmp/out" 2>"$tmp/err"
  local got=$?
  if [ "$got" = "$want" ]; then ok "$name"; else bad "$name: exit $got, not $want ($(cat "$tmp/err"))"; fi
}
gone() { if [ -e "$2" ] || [ -L "$2" ]; then bad "$1: $2 is still there"; else ok "$1"; fi; }
points() { if [ "$(readlink "$3" 2>/dev/null)" = "$2" ]; then ok "$1"; else bad "$1: $3 -> '$(readlink "$3" 2>/dev/null)', not '$2'"; fi; }
fresh() { rm -rf "$tmp/lk"; mkdir -p "$tmp/lk/repo"; echo "$tmp/lk"; }
exits "the lock block is a shell script" 0 bash -n "$tmp/lock-block.sh"
# The build checks the lock and the link after both cargo builds of a
# target and before anything built is copied out to be packed.
node_build="$(grep -n 'cargo build .*crates/node/Cargo.toml' "$script" | head -n 1 | cut -d: -f1)"
checked="$(grep -n 'check_src_link || exit 1' "$script" | head -n 1 | cut -d: -f1)"
# stage_bins, defined above the loop, copies: its call is what counts.
sed -n '/^stage_bins() {/,/^}/p' "$script" >"$tmp/stage-cp.sh"
check "stage_bins is what copies out" grep -qF 'cp "$dir/$b$exe" "$out/bin/$a/$b$exe"' "$tmp/stage-cp.sh"
copied="$(grep -nF 'stage_bins "$t" "$nt" "$a"' "$script" | head -n 1 | cut -d: -f1)"
if [ -n "$node_build" ] && [ -n "$checked" ] && [ -n "$copied" ] && [ "$node_build" -lt "$checked" ] && [ "$checked" -lt "$copied" ]; then
  ok "the lock and the link are checked after cargo, before packing"
else
  bad "the lock and the link are checked after cargo, before packing: cargo $node_build, check $checked, copy $copied"
fi

d="$(fresh)"
lk "1) no lock: the link is taken" 0 "$d" ok
says_text "  ... the link points to the checkout" "$tmp/out" "link=$d/repo"
if grep -Eq '^pid=([0-9]+) lock=\1 ' "$tmp/out"; then ok "  ... the lock names the build's pid"; else bad "  ... the lock names the build's pid: $(cat "$tmp/out")"; fi
gone "  ... the link is gone after" "$d/src"
gone "  ... the lock too" "$d/src.lock"
gone "  ... and the wrapper's folder" "$d/remap"

d="$(fresh)"; sleep 60 & live=$!
ln -s "$live" "$d/src.lock"; ln -s /elsewhere "$d/src"
lk "2) a live build holds the lock: refused" 1 "$d" ok
says_text "  ... naming the lock to look at" "$tmp/err" "$d/src.lock"
points "  ... its lock untouched" "$live" "$d/src.lock"
points "  ... its link untouched" /elsewhere "$d/src"
kill "$live" 2>/dev/null; wait "$live" 2>/dev/null

d="$(fresh)"; (exit 0) & dead=$!; wait "$dead"
ln -s "$dead" "$d/src.lock"; ln -s /elsewhere "$d/src"
lk "3) the holder is gone: taken over" 0 "$d" ok
says_text "  ... the link now the checkout's" "$tmp/out" "link=$d/repo"
gone "  ... the link is gone after" "$d/src"
gone "  ... the lock too" "$d/src.lock"
d="$(fresh)"
lk "3b) a lock naming this very pid (reused): taken over" 0 "$d" self
gone "  ... and let go after" "$d/src.lock"

d="$(fresh)"; : >"$d/src.lock"
lk "4) an empty file where the lock goes: refused" 1 "$d" ok
if [ -f "$d/src.lock" ] && [ ! -L "$d/src.lock" ] && [ ! -s "$d/src.lock" ]; then ok "  ... and left as it is"; else bad "  ... and left as it is"; fi
gone "  ... no link made" "$d/src"
for v in abc 12x -1; do
  d="$(fresh)"; ln -s -- "$v" "$d/src.lock"
  lk "4) a lock naming '$v', no pid: refused" 1 "$d" ok
  points "  ... and left as it is" "$v" "$d/src.lock"
  gone "  ... no link made" "$d/src"
done
d="$(fresh)"; mkdir "$d/src.lock"; echo 123 >"$d/src.lock/pid"
lk "4b) a folder where the lock goes (an older build's): refused" 1 "$d" ok
if [ -f "$d/src.lock/pid" ]; then ok "  ... and left as it is"; else bad "  ... and left as it is"; fi

d="$(fresh)"; echo keep >"$d/src"
lk "5) a file where the link goes: refused" 1 "$d" ok
if [ -f "$d/src" ] && [ ! -L "$d/src" ] && [ "$(cat "$d/src")" = keep ]; then ok "  ... the file left as it was"; else bad "  ... the file left as it was"; fi
gone "  ... the lock let go" "$d/src.lock"
d="$(fresh)"; mkdir "$d/src"; echo keep >"$d/src/f"
lk "5b) a folder where the link goes: refused" 1 "$d" ok
if [ -d "$d/src" ] && [ ! -L "$d/src" ] && [ -f "$d/src/f" ]; then ok "  ... the folder left as it was"; else bad "  ... the folder left as it was"; fi
gone "  ... the lock let go" "$d/src.lock"

d="$(fresh)"
lk "6) the lock taken by another build while this one ran" 0 "$d" steal
points "  ... is not this build's to remove" 999999999 "$d/src.lock"
points "  ... nor the link, the other build's to take down" "$d/repo" "$d/src"

d="$(fresh)"
lk "6b) before packing, the lock and the link still this build's: on" 0 "$d" check
gone "  ... the link let go after" "$d/src"
gone "  ... the lock too" "$d/src.lock"
d="$(fresh)"
lk "6c) before packing, the lock taken over: stopped" 4 "$d" check-stolen
says_text "  ... naming the lock" "$tmp/err" "$d/src.lock names '999999999', not this build"
points "  ... the other build's lock untouched" 999999999 "$d/src.lock"
points "  ... and the link" "$d/repo" "$d/src"
d="$(fresh)"
lk "6d) before packing, the lock gone: stopped" 4 "$d" check-gone
says_text "  ... naming the lock" "$tmp/err" "$d/src.lock names '', not this build"
d="$(fresh)"
lk "6e) before packing, the link pointing elsewhere: stopped" 4 "$d" check-repointed
says_text "  ... naming the link" "$tmp/err" "$d/src points to '$d/other', not $d/repo"
gone "  ... and lets go of the lock" "$d/src.lock"

d="$(fresh)"
lk "7) a build that fails keeps its exit code" 3 "$d" fail
gone "  ... and lets go of the lock" "$d/src.lock"
d="$(fresh)"
lk "7b) a cleanup that cannot remove anything keeps exit 0" 0 "$d" ro
chmod 755 "$d"
# ------------------------------------------------ a prebuilt web app
mkdir -p "$tmp/pre/assets" "$tmp/noassets" "$tmp/noindex/assets"
printf '<!doctype html>' >"$tmp/pre/index.html"
printf '<!doctype html>' >"$tmp/noassets/index.html"
pre() { # [VAR=value...] -- args...: build-release.sh's plan, as given
  local -a vars=()
  while [ "$1" != -- ]; do vars+=("$1"); shift; done
  shift
  env -u PILL_RELEASE_MODE -u PILL_MACOS_ARCHES -u PILL_BUILD_VERSION -u PILL_PREBUILT_APP_DIST -u PILL_LIBKRUN_CACHE_DIR \
    SOURCE_DATE_EPOCH=1700000000 PILL_RELEASE_PLAN_ONLY=1 "${stub_rust[@]}" ${vars[@]+"${vars[@]}"} bash "$script" "$@"
}
exits "the web app given as <app-dist>, as always" 0 pre -- 0.1.1 linux "$tmp/app" "$tmp/out-dir"
says "  ... said" "$tmp/out" "app-dist: $tmp/app"
exits "--app-dist, and no <app-dist>" 0 pre -- --app-dist "$tmp/pre" 0.1.1-redpill.2 linux "$tmp/out-dir"
says "  ... prebuilt" "$tmp/out" "app-dist: prebuilt $tmp/pre"
exits "PILL_PREBUILT_APP_DIST" 0 pre PILL_PREBUILT_APP_DIST="$tmp/pre" -- 0.1.1-redpill.2 linux "$tmp/out-dir"
says "  ... prebuilt" "$tmp/out" "app-dist: prebuilt $tmp/pre"
exits "--app-dist and the same <app-dist>" 0 pre -- --app-dist "$tmp/pre" 0.1.1 macos "$tmp/pre" "$tmp/out-dir"
says "  ... prebuilt" "$tmp/out" "app-dist: prebuilt $tmp/pre"
exits "--app-dist and another <app-dist> is refused" 2 pre -- --app-dist "$tmp/pre" 0.1.1 macos "$tmp/app" "$tmp/out-dir"
says_text "  ... two web apps" "$tmp/err" "are two web apps"
exits "--app-dist with no assets/ is refused" 2 pre -- --app-dist "$tmp/noassets" 0.1.1 linux "$tmp/out-dir"
says_text "  ... not a built web app" "$tmp/err" "is not a built web app"
exits "--app-dist with no index.html is refused" 2 pre -- --app-dist "$tmp/noindex" 0.1.1 linux "$tmp/out-dir"
exits "--app-dist that is not there is refused" 2 pre -- --app-dist "$tmp/nope" 0.1.1 linux "$tmp/out-dir"
exits "three arguments with no prebuilt web app" 2 pre -- 0.1.1 linux "$tmp/out-dir"
exits "an unknown option" 2 pre -- --fast 0.1.1 linux "$tmp/app" "$tmp/out-dir"

# ------------------------------------------- the libkrun cache, planned
exits "no cache asked: off" 0 plan PILL_RELEASE_MODE=fast -- 0.1.1-redpill.2 linux
says "  ... off" "$tmp/out" "libkrun-cache: off"
exits "a fast Redpill build with PILL_LIBKRUN_CACHE_DIR" 0 plan PILL_RELEASE_MODE=fast PILL_LIBKRUN_CACHE_DIR="$tmp/kc" -- 0.1.1-redpill.2 linux
says "  ... reads it" "$tmp/out" "libkrun-cache: $tmp/kc"
check "  ... a plan writes nothing" test ! -e "$tmp/kc"
exits "--libkrun-cache" 0 pre PILL_RELEASE_MODE=fast -- --libkrun-cache "$tmp/kc" 0.1.1-redpill.2 macos "$tmp/app" "$tmp/out-dir"
says "  ... reads it" "$tmp/out" "libkrun-cache: $tmp/kc"
exits "a reproducible Redpill build with the cache" 0 plan PILL_LIBKRUN_CACHE_DIR="$tmp/kc" -- 0.1.1-redpill.2 linux
says_text "  ... bypasses it" "$tmp/out" "libkrun-cache: bypassed (reproducible 0.1.1-redpill.2"
exits "a stable build with the cache" 0 plan PILL_LIBKRUN_CACHE_DIR="$tmp/kc" -- 0.1.1 linux
says_text "  ... bypasses it" "$tmp/out" "libkrun-cache: bypassed (reproducible 0.1.1"
exits "a stable build, fast, with the cache, is still refused" 2 plan PILL_RELEASE_MODE=fast PILL_LIBKRUN_CACHE_DIR="$tmp/kc" -- 0.1.1 linux

# --------------------------------- libkrun.sh's cache, with stand-ins
krun="$here/../crates/node/vm/krun/libkrun.sh"
kb="$tmp/kbin"
mkdir -p "$kb" "$tmp/ksrc/libkrun-1.0.0/include" "$tmp/kpatches"
printf 'FULL_VERSION=1.0.0\n' >"$tmp/ksrc/libkrun-1.0.0/Makefile"
printf '/* libkrun */\n' >"$tmp/ksrc/libkrun-1.0.0/include/libkrun.h"
printf 'Apache-2.0\n' >"$tmp/ksrc/libkrun-1.0.0/LICENSE"
printf 'one\n' >"$tmp/ksrc/libkrun-1.0.0/fs.rs"
(cd "$tmp/ksrc" && COPYFILE_DISABLE=1 tar -czf "$tmp/libkrun.tar.gz" libkrun-1.0.0)
ksum() { if command -v sha256sum >/dev/null; then sha256sum "$1" | cut -d' ' -f1; else shasum -a 256 "$1" | cut -d' ' -f1; fi; }
printf 'LIBKRUN_VERSION=1.0.0\nLIBKRUN_COMMIT=abc\nLIBKRUN_URL=https://example.com/libkrun.tar.gz\nLIBKRUN_SHA256=%s\n' "$(ksum "$tmp/libkrun.tar.gz")" >"$tmp/klock"
cat >"$tmp/kpatches/0001-fs.patch" <<'EOF'
--- a/fs.rs
+++ b/fs.rs
@@ -1 +1 @@
-one
+two
EOF
cat >"$kb/curl" <<'EOF'
#!/usr/bin/env bash
o=""; while [ $# -gt 0 ]; do case "$1" in -o) o="$2"; shift 2 ;; *) shift ;; esac; done
cp "$FAKE_TARBALL" "$o"
EOF
cat >"$kb/cargo" <<'EOF'
#!/usr/bin/env bash
echo "cargo $*" >>"$KCALLS"
mkdir -p "$CARGO_TARGET_DIR/release"
printf 'lib built by %s\n' "$(cat fs.rs)" >"$CARGO_TARGET_DIR/release/libkrun.so"
cp "$CARGO_TARGET_DIR/release/libkrun.so" "$CARGO_TARGET_DIR/release/libkrun.dylib"
EOF
cat >"$kb/rustc" <<'EOF'
#!/usr/bin/env bash
printf 'rustc %s\nhost: x86_64-unknown-linux-gnu\nLLVM version: 19\n' "${FAKE_RUSTC:-1.90.0}"
EOF
printf '#!/bin/sh\nexit 0\n' >"$kb/install_name_tool"
chmod +x "$kb"/*
klog="$tmp/kcalls"
kr() { # [VAR=value...] -- args: libkrun.sh with the stand-ins
  local -a vars=()
  while [ "$1" != -- ]; do vars+=("$1"); shift; done
  shift
  env -u PILL_RELEASE_MODE -u PILL_BUILD_VERSION -u PILL_LIBKRUN_CACHE_DIR PATH="$kb:$PATH" KCALLS="$klog" \
    FAKE_TARBALL="$tmp/libkrun.tar.gz" PILL_LIBKRUN_LOCK="$tmp/klock" PILL_LIBKRUN_PATCHES="$tmp/kpatches" \
    ${vars[@]+"${vars[@]}"} bash "$krun" "$@"
}
so="$(bash -c ". '$krun'; libkrun_soname")"
ln_="$(bash -c ". '$krun'; libkrun_linkname")"
kc="$tmp/krun-cache"
entries() { find "$kc" -mindepth 1 -maxdepth 1 -type d ! -name '.tmp-*' 2>/dev/null | wc -l | tr -d ' '; }
check "bash -n libkrun.sh" bash -n "$krun"
: >"$klog"
exits "libkrun.sh, no cache" 0 kr -- --out "$tmp/k0"
says_text "  ... built" "$klog" "cargo build --release --locked -p libkrun"
check "  ... patched" grep -q 'lib built by two' "$tmp/k0/lib/$so"
check "  ... the link-time name a symlink" test -L "$tmp/k0/lib/$ln_"
: >"$klog"
exits "a fast build with a cache: a miss" 0 kr PILL_RELEASE_MODE=fast -- --out "$tmp/k1" --cache-dir "$kc"
says_text "  ... says so" "$tmp/err" "cache miss"
says_text "  ... builds" "$klog" "cargo build"
says_text "  ... stores it" "$tmp/out" "stored in the cache"
check "  ... one entry" test "$(entries)" = 1
check "  ... no temporary folder left" sh -c "[ -z \"\$(find '$kc' -name '.tmp-*')\" ]"
key1="$(ls "$kc")"
: >"$klog"
exits "the same again: a hit" 0 kr PILL_RELEASE_MODE=fast PILL_BUILD_VERSION=0.1.1-redpill.3 -- --out "$tmp/k2" --cache-dir "$kc"
says_text "  ... from the cache" "$tmp/out" "from the cache ($key1)"
check "  ... nothing built" test ! -s "$klog"
check "  ... the same library" cmp -s "$tmp/k1/lib/$so" "$tmp/k2/lib/$so"
check "  ... the link-time name a symlink" sh -c "[ -L '$tmp/k2/lib/$ln_' ] && [ \"\$(readlink '$tmp/k2/lib/$ln_')\" = '$so' ]"
check "  ... the header, licence and notice" sh -c "[ -f '$tmp/k2/include/libkrun.h' ] && [ -f '$tmp/k2/LICENSE-libkrun' ] && [ -f '$tmp/k2/NOTICE-libkrun' ]"
: >"$klog"
exits "PILL_LIBKRUN_CACHE_DIR, fast: a hit too" 0 kr PILL_RELEASE_MODE=fast PILL_LIBKRUN_CACHE_DIR="$kc" -- --out "$tmp/k3"
check "  ... nothing built" test ! -s "$klog"
: >"$klog"
exits "a reproducible build with the cache" 0 kr PILL_RELEASE_MODE=reproducible -- --out "$tmp/k4" --cache-dir "$kc"
says_text "  ... bypasses it" "$tmp/err" "bypassed: PILL_RELEASE_MODE=reproducible builds libkrun clean"
says_text "  ... builds clean" "$klog" "cargo build"
: >"$klog"
exits "no PILL_RELEASE_MODE (reproducible) with the cache" 0 kr -- --out "$tmp/k4" --cache-dir "$kc"
says_text "  ... bypasses it" "$tmp/err" "bypassed"
says_text "  ... builds clean" "$klog" "cargo build"
: >"$klog"
exits "a stable version, even said fast, with the cache" 0 kr PILL_RELEASE_MODE=fast PILL_BUILD_VERSION=0.1.1 -- --out "$tmp/k4" --cache-dir "$kc"
says_text "  ... bypasses it" "$tmp/err" "0.1.1 is not a Redpill build"
says_text "  ... builds clean" "$klog" "cargo build"
check "  ... still one entry" test "$(entries)" = 1
: >"$klog"
exits "another rustc: a miss" 0 kr PILL_RELEASE_MODE=fast FAKE_RUSTC=1.91.0 -- --out "$tmp/k5" --cache-dir "$kc"
says_text "  ... builds" "$klog" "cargo build"
check "  ... a second entry" test "$(entries)" = 2
printf -- '--- a/fs.rs\n+++ b/fs.rs\n@@ -1 +1 @@\n-one\n+three\n' >"$tmp/kpatches/0001-fs.patch"
: >"$klog"
exits "a changed patch: a miss" 0 kr PILL_RELEASE_MODE=fast -- --out "$tmp/k6" --cache-dir "$kc"
says_text "  ... builds" "$klog" "cargo build"
check "  ... with the new patch" grep -q 'lib built by three' "$tmp/k6/lib/$so"
check "  ... a third entry" test "$(entries)" = 3
printf '# moved\n' >>"$tmp/klock"
: >"$klog"
exits "a changed lock: a miss" 0 kr PILL_RELEASE_MODE=fast -- --out "$tmp/k7" --cache-dir "$kc"
says_text "  ... builds" "$klog" "cargo build"
key7="$(PATH="$kb:$PATH" PILL_LIBKRUN_LOCK="$tmp/klock" PILL_LIBKRUN_PATCHES="$tmp/kpatches" bash -c ". '$krun'; libkrun_cache_key")"
check "  ... the key is deterministic" test -d "$kc/$key7"
printf 'tampered' >>"$kc/$key7/lib/$so"
: >"$klog"
exits "an entry whose library changed" 0 kr PILL_RELEASE_MODE=fast -- --out "$tmp/k8" --cache-dir "$kc"
says_text "  ... does not check out" "$tmp/err" "does not check out; building it again"
says_text "  ... rebuilt" "$klog" "cargo build"
check "  ... and replaced with a good one" bash -c ". '$krun'; libkrun_cache_valid '$kc/$key7' '$key7'"
check "  ... no tampered bytes out" sh -c "! grep -q tampered '$tmp/k8/lib/$so'"
rm -f "$kc/$key7/lib/$ln_"; ln -s elsewhere "$kc/$key7/lib/$ln_"
check "an entry whose link points elsewhere does not check out" bash -c ". '$krun'; ! libkrun_cache_valid '$kc/$key7' '$key7'"
check "an entry of another key does not check out" bash -c ". '$krun'; ! libkrun_cache_valid '$kc/$key1' '$key7'"
check "a half-written entry (no sums) does not check out" bash -c "mkdir -p '$tmp/half'; . '$krun'; ! libkrun_cache_valid '$tmp/half' '$key7'"
exits "libkrun.sh: an unknown argument" 2 kr -- --out "$tmp/k9" --fast
: >"$klog"
exits "libkrun.sh --test, a cache given" 0 kr PILL_RELEASE_MODE=fast -- --test --cache-dir "$kc"
says_text "  ... runs the patches' tests" "$klog" "cargo test --locked -p krun-devices"
check "  ... and builds no library" sh -c "! grep -q 'cargo build' '$klog'"
exits "libkrun.sh --test takes no --out" 2 kr -- --test --out "$tmp/k9"

# A cache entry with an extra file: restored, the named files alone (M2).
: >"$klog"
exits "a fresh entry, for the restore checks" 0 kr PILL_RELEASE_MODE=fast -- --out "$tmp/k10" --cache-dir "$tmp/kc2"
k10="$(ls "$tmp/kc2")"
printf 'not shipped' >"$tmp/kc2/$k10/lib/extra.so"
printf 'not shipped' >"$tmp/kc2/$k10/include/extra.h"
exits "a hit from an entry holding more" 0 kr PILL_RELEASE_MODE=fast -- --out "$tmp/k11" --cache-dir "$tmp/kc2"
says_text "  ... from the cache" "$tmp/out" "from the cache"
check "  ... copies the named files alone" sh -c "[ ! -e '$tmp/k11/lib/extra.so' ] && [ ! -e '$tmp/k11/include/extra.h' ] && [ -f '$tmp/k11/lib/$so' ] && [ -L '$tmp/k11/lib/$ln_' ]"
# A cache that cannot be written: the build goes on, nothing is said stored,
# nothing written anywhere else (M2). A file where the folder would be fails
# for root too.
printf 'a file' >"$tmp/kc-file"
: >"$klog"
exits "a cache path that is a file" 1 kr PILL_RELEASE_MODE=fast -- --out "$tmp/k12" --cache-dir "$tmp/kc-file"
check "  ... refused before any build (mkdir)" sh -c "! grep -q 'cargo build' '$klog'"
mkdir -p "$tmp/kc-ro"
k12="$(PATH="$kb:$PATH" PILL_LIBKRUN_LOCK="$tmp/klock" PILL_LIBKRUN_PATCHES="$tmp/kpatches" bash -c ". '$krun'; libkrun_cache_key")"
check "libkrun_cache_store into a file's path fails" bash -c ". '$krun'; ! libkrun_cache_store '$tmp/k10' '$tmp/kc-file/sub' '$k12'"
check "  ... writing nothing beside it" sh -c "[ \"\$(cat '$tmp/kc-file')\" = 'a file' ]"
check "libkrun_cache_store with no cache folder named fails" bash -c ". '$krun'; ! libkrun_cache_store '$tmp/k10' '' '$k12'"
check "libkrun_cache_store of an install with no library fails, leaving nothing" bash -c "mkdir -p '$tmp/empty-out' '$tmp/kc-e'; . '$krun'; ! libkrun_cache_store '$tmp/empty-out' '$tmp/kc-e' '$k12' && [ -z \"\$(ls -A '$tmp/kc-e')\" ]"
if [ "$(id -u)" != 0 ]; then
  chmod 0555 "$tmp/kc-ro"
  : >"$klog"
  exits "a read-only cache: the build goes on" 0 kr PILL_RELEASE_MODE=fast -- --out "$tmp/k13" --cache-dir "$tmp/kc-ro"
  says_text "  ... builds" "$klog" "cargo build"
  says_text "  ... says it was not stored" "$tmp/err" "could not store the build in the cache"
  says_not_text() { if grep -qF -- "$3" "$2"; then bad "$1: '$3' is in $(basename "$2")"; else ok "$1"; fi; }
  says_not_text "  ... never says stored" "$tmp/out" "stored in the cache"
  check "  ... the install is whole" sh -c "[ -f '$tmp/k13/lib/$so' ] && [ -L '$tmp/k13/lib/$ln_' ]"
  check "  ... nothing in the cache" sh -c "[ -z \"\$(ls -A '$tmp/kc-ro')\" ]"
  chmod 0755 "$tmp/kc-ro"
else
  ok "a read-only cache: skipped as root (a file's path covers it)"
fi

# RUSTFLAGS shape the key, the checkout's remapped path does not (M5).
rf_key() { PATH="$kb:$PATH" PILL_LIBKRUN_LOCK="$tmp/klock" PILL_LIBKRUN_PATCHES="$tmp/kpatches" RUSTFLAGS="$1" bash -c ". '$krun'; libkrun_cache_key"; }
k_plain="$(rf_key '')"
check "the remap of a checkout's path leaves the key as it is" test "$(rf_key '--remap-path-prefix=/a/pill=/build --remap-path-prefix=/home/x/.cargo=/cargo')" = "$k_plain"
check "  ... so does another checkout's" test "$(rf_key ' --remap-path-prefix=/b/other=/build  --remap-path-prefix /c=/d')" = "$k_plain"
check "an extra flag (PILL_EXTRA_RUSTFLAGS) changes the key" test "$(rf_key '--remap-path-prefix=/a=/build -C target-cpu=native')" != "$k_plain"
check "  ... and two extra flags differ from one" test "$(rf_key '-C target-cpu=native -C opt-level=2')" != "$(rf_key '-C target-cpu=native')"
: >"$klog"
exits "a fast build with an extra RUSTFLAG: a miss" 0 kr PILL_RELEASE_MODE=fast RUSTFLAGS='-C target-cpu=native' -- --out "$tmp/k14" --cache-dir "$tmp/kc2"
says_text "  ... builds" "$klog" "cargo build"
: >"$klog"
exits "  ... and the same flag again: a hit" 0 kr PILL_RELEASE_MODE=fast RUSTFLAGS='--remap-path-prefix=/elsewhere=/build -C target-cpu=native' -- --out "$tmp/k15" --cache-dir "$tmp/kc2"
check "  ... nothing built" test ! -s "$klog"

# build-release.sh never hands libkrun.sh its test stand-ins (P2-1): a
# release with PILL_LIBKRUN_LOCK and PILL_LIBKRUN_PATCHES set still builds
# this checkout's pin and patches. vm_helpers (and the helpers it calls) is
# taken out of build-release.sh as it is and run on its own against a
# stand-in tree whose libkrun.sh prints what it was given: never a real
# release run, which takes the machine's /tmp/pill-release-src.
{
  for f in arch_of goarch; do grep -E "^$f\(\) \{.*\}$" "$script"; done
  for f in vm_parts vm_helpers; do sed -n "/^$f() {/,/^}/p" "$script"; done
} >"$tmp/vm-helpers.sh"
vt="$tmp/vmtree"
mkdir -p "$vt/crates/node/vm/krun" "$vt/crates/node/vm/net" "$vt/crates/node/vm/darwin"
cat >"$vt/crates/node/vm/krun/libkrun.sh" <<'STUB'
echo "libkrun.sh $* lock=${PILL_LIBKRUN_LOCK-unset} patches=${PILL_LIBKRUN_PATCHES-unset} cache=${PILL_LIBKRUN_CACHE_DIR-unset} mode=${PILL_RELEASE_MODE-unset}"
STUB
for f in krun/build.sh net/build.sh darwin/build.sh; do printf 'exit 0\n' >"$vt/crates/node/vm/$f"; done
vh() { # mode cache-use: vm_helpers for linux, with the stand-ins in the environment
  env PILL_LIBKRUN_LOCK=/stand-in/lock PILL_LIBKRUN_PATCHES=/stand-in/patches PILL_LIBKRUN_CACHE_DIR=/stand-in/cache \
    bash -c 'set -euo pipefail; . "$1"; pill="$2" out="$3" os=linux targets=(x86_64-unknown-linux-gnu) mode="$4" libkrun_cache_use="$5"; vm_helpers' \
    _ "$tmp/vm-helpers.sh" "$vt" "$tmp/vm-out" "$1" "$2"
}
exits "vm_helpers, taken out of build-release.sh, is a shell script" 0 bash -n "$tmp/vm-helpers.sh"
check "  ... and holds the libkrun call" grep -q 'libkrun.sh' "$tmp/vm-helpers.sh"
exits "a fast Redpill build's libkrun, the stand-ins set" 0 vh fast /cache/here
says_text "  ... no PILL_LIBKRUN_LOCK, PILL_LIBKRUN_PATCHES or inherited cache" "$tmp/out" "lock=unset patches=unset cache=unset mode=fast"
says_text "  ... the cache build-release.sh chose, alone" "$tmp/out" "--cache-dir /cache/here"
exits "a reproducible build's libkrun, the stand-ins set" 0 vh reproducible ""
says_text "  ... none of them" "$tmp/out" "lock=unset patches=unset cache=unset mode=reproducible"
if grep -q -- '--cache-dir' "$tmp/out"; then bad "  ... and no cache"; else ok "  ... and no cache"; fi

# ------------------------------------------- Linux: static musl programs
LT="$(printf '%s' "$lt" | tr '[:lower:]' '[:upper:]')"
rmaps="--remap-path-prefix=$repo=/build --remap-path-prefix=/tmp/pill-release-src=/build --remap-path-prefix=/ch=/cargo --remap-path-prefix=/rh=/rustup --remap-path-prefix=/rh/toolchains/t/lib/rustlib/src/rust=/rustc/c0ffee"
rm -rf "$tmp/musl-cache"
exits "linux, static" 0 plan CARGO_HOME=/ch RUSTUP_HOME=/rh -- 0.1.1 linux
says "  ... +crt-static in the musl target's own rustflags, with the maps" "$tmp/out" "CARGO_TARGET_${LT}_RUSTFLAGS=$rmaps -C target-feature=+crt-static -C link-self-contained=no"
if grep '^RUSTFLAGS=' "$tmp/out" | grep -q 'crt-static'; then bad "  ... never in RUSTFLAGS (libkrun.so.1, pill-vm-krun)"; else ok "  ... never in RUSTFLAGS (libkrun.so.1, pill-vm-krun)"; fi
says "  ... CC for the musl target alone" "$tmp/out" "CC_$lt=$musl_dir/bin/$la-linux-musl-cc"
says "  ... CXX" "$tmp/out" "CXX_$lt=$musl_dir/bin/$la-linux-musl-c++"
says "  ... AR" "$tmp/out" "AR_$lt=$musl_dir/bin/$la-linux-musl-ar"
says "  ... RANLIB" "$tmp/out" "RANLIB_$lt=$musl_dir/bin/$la-linux-musl-ranlib"
says "  ... libc++, statically" "$tmp/out" "CXXSTDLIB_$lt=c++"
says "  ... the linker" "$tmp/out" "CARGO_TARGET_${LT}_LINKER=$musl_dir/bin/$la-linux-musl-cc"
if grep -q "CARGO_TARGET_$(printf '%s' "$lg" | tr '[:lower:]' '[:upper:]')_RUSTFLAGS\|CC_$lg=" "$tmp/out"; then bad "  ... the hub's glibc target keeps the system's cc and RUSTFLAGS"; else ok "  ... the hub's glibc target keeps the system's cc and RUSTFLAGS"; fi
says "  ... the node's programs and helpers checked static, and only they" "$tmp/out" "static: pill-node pill-shim pill-printenv pill-zoho-cliq pill-dropbox-sign pill-quickbooks (readelf: no INTERP, no NEEDED)"
exits "macos: the node's targets are the hub's" 0 plan -- 0.1.1 macos
says "  ... the same" "$tmp/out" "node-targets: aarch64-apple-darwin x86_64-apple-darwin"
check "  ... a plan installs nothing" test ! -e "$tmp/musl-cache"
exits "PILL_EXTRA_RUSTFLAGS" 0 plan CARGO_HOME=/ch RUSTUP_HOME=/rh PILL_EXTRA_RUSTFLAGS="-C target-cpu=x86-64-v2" -- 0.1.1 linux
says "  ... in the musl target's flags too" "$tmp/out" "CARGO_TARGET_${LT}_RUSTFLAGS=$rmaps -C target-cpu=x86-64-v2 -C target-feature=+crt-static -C link-self-contained=no"
exits "macos" 0 plan -- 0.1.1 macos
if grep -q 'crt-static\|musl' "$tmp/out"; then bad "  ... nothing of musl's"; else ok "  ... nothing of musl's"; fi
says_text "  ... macOS RUSTFLAGS suppresses pre-strip N_OSO debug stabs for deterministic LC_UUID" "$tmp/out" "-C link-arg=-Wl,-S -C link-arg=-Wl,-reproducible"
exits "linux has no macOS ld flags" 0 plan -- 0.1.1 linux
if grep '^RUSTFLAGS=' "$tmp/out" | grep -q -- '-Wl,-S\|-Wl,-reproducible'; then bad "  ... never on Linux"; else ok "  ... never on Linux"; fi
check "  ... libkrun.sh canonicalizes mktemp dir via pwd -P (macOS /var -> /private/var)" grep -qF 'work="$(cd "$(mktemp -d)" && pwd -P)"' "$krun"
check "  ... build-release.sh resolves PILL_GIT_SHA with safe.directory=* for container builds" grep -qF "git -C \"\$repo\" -c safe.directory='*' rev-parse --short=12 HEAD" "$script"
check "  ... crates/engine/build.rs honors PILL_GIT_SHA and safe.directory=*" grep -qF 'from_env("PILL_GIT_SHA")' "$repo/crates/engine/build.rs"
check "  ... macOS arm64 hub build falls back to ld_classic on Xcode 15-16 ld-prime (FB20884404)" grep -qF 'export RUSTFLAGS="$RUSTFLAGS -C link-arg=-Wl,-ld_classic"' "$script"
check "  ... the node's cargo runs without RUSTFLAGS" grep -q 'node_cargo_env=(env -u RUSTFLAGS -u CARGO_ENCODED_RUSTFLAGS)' "$script"
check "  ... the node's workspace through it, for its own target" grep -qF '${node_cargo_env[@]+"${node_cargo_env[@]}"} cargo build --release --locked --target "$nt" --bins --manifest-path "$src/pill/crates/node/Cargo.toml"' "$script"
check "  ... the hub's workspace with RUSTFLAGS, for the glibc target" grep -qF '(cd "$pill" && cargo build --release --locked --target "$t" --workspace --exclude pill-workspace-hack --bins --manifest-path "$src/pill/Cargo.toml")' "$script"
check "  ... the node's helpers from the hub's workspace, for the node's target" grep -qF '${node_cargo_env[@]+"${node_cargo_env[@]}"} cargo build --release --locked --target "$nt" -p pill-plugin --bin pill-zoho-cliq --bin pill-dropbox-sign --bin pill-quickbooks --manifest-path "$src/pill/Cargo.toml"' "$script"
check "  ... both targets added" grep -qF 'for want in "$t" "$nt"; do' "$script"
# Where each program is taken from (stage_bins): run on its own below.
check "  ... each target's programs copied out by stage_bins" grep -qF 'stage_bins "$t" "$nt" "$a"' "$script"
check "  ... static_elf on the node's programs alone" grep -qF 'for b in "${static_bins[@]}"; do [ ! -f "$out/bin/$a/$b" ] || built+=("$out/bin/$a/$b"); done' "$script"

# setup-musl.sh: the Zig that compiles the musl programs' C and C++.
sm="$here/ci/setup-musl.sh"
exits "bash -n setup-musl.sh" 0 bash -n "$sm"
for host in x86_64 aarch64; do
  sum="$(sed -n "s/^  $host.*zig_sum=\([0-9a-f]*\) ;;\$/\1/p" "$sm")"
  case "$sum" in ????????????????????????????????????????????????????????????????) ok "  ... $host's Zig pinned by a SHA-256" ;; *) bad "  ... $host's Zig pinned by a SHA-256: '$sum'" ;; esac
done
check "  ... one Zig version" grep -qE '^ZIG_VERSION=[0-9]+\.[0-9]+\.[0-9]+$' "$sm"
exits "--env of another target is refused" 2 bash "$sm" --env x86_64-unknown-linux-gnu
says_text "  ... naming the targets" "$tmp/err" "takes x86_64-unknown-linux-musl or aarch64-unknown-linux-musl"
exits "an unknown option is refused" 2 bash "$sm" --fast
exits "--env with no target is refused" 2 bash "$sm" --env
exits "--dir" 0 env PILL_MUSL_CACHE_DIR="$tmp/mc/" bash "$sm" --dir
smdir="$(cat "$tmp/out")"
ptmp="$(cd "$tmp" && pwd -P)"
case "$smdir" in "$ptmp/mc/zig-$la-linux-"*) ok "  ... in PILL_MUSL_CACHE_DIR, its trailing / off" ;; *) bad "  ... in PILL_MUSL_CACHE_DIR: $smdir" ;; esac
check "  ... and nothing installed" test ! -e "$tmp/mc"
# The physical path, as Zig finds its own lib/ (/proc/self/exe), so the
# /musl map matches: a link in the cache's path resolved.
mkdir -p "$tmp/realcache"
ln -s "$tmp/realcache" "$tmp/linkcache"
exits "a cache folder through a link" 0 env PILL_MUSL_CACHE_DIR="$tmp/linkcache/sub" bash "$sm" --dir
case "$(cat "$tmp/out")" in "$ptmp/realcache/sub/zig-$la-linux-"*) ok "  ... named by its physical path" ;; *) bad "  ... named by its physical path: $(cat "$tmp/out")" ;; esac
for weird in "$tmp/a b" "$tmp/a\$b" "$tmp/a\"b" "$tmp/a;b" "$tmp/a'b" "$tmp/a\`b"; do
  exits "a cache folder '${weird#"$tmp"/}' is refused" 2 env PILL_MUSL_CACHE_DIR="$weird" bash "$sm" --env-only "$la-unknown-linux-musl"
  says_text "  ... saying what it may hold" "$tmp/err" "set PILL_MUSL_CACHE_DIR to a plain path"
done
exits "--dir by default" 0 env -u PILL_MUSL_CACHE_DIR HOME=/h bash "$sm" --dir
says_text "  ... under ~/.cache/pill-musl-toolchain" "$tmp/out" "/h/.cache/pill-musl-toolchain/zig-$la-linux-"
exits "--env-only aarch64 (Zig cross-compiles)" 0 env PILL_MUSL_CACHE_DIR="$tmp/mc" bash "$sm" --env-only aarch64-unknown-linux-musl
says "  ... CC" "$tmp/out" "CC_aarch64_unknown_linux_musl=$smdir/bin/aarch64-linux-musl-cc"
says "  ... the linker" "$tmp/out" "CARGO_TARGET_AARCH64_UNKNOWN_LINUX_MUSL_LINKER=$smdir/bin/aarch64-linux-musl-cc"
check "  ... and nothing installed" test ! -e "$tmp/mc"
if [ "$(uname -s)" = Linux ]; then
  # A tarball that is not the pinned one: refused before it is unpacked,
  # nothing left in the cache but the cache itself.
  mkdir -p "$tmp/mirror"
  printf 'not zig' >"$tmp/mirror/zig.tar.xz"
  exits "a download that does not match its pin is refused" 1 env PILL_MUSL_CACHE_DIR="$tmp/mc" PILL_MUSL_ZIG_URL="file://$tmp/mirror/zig.tar.xz" bash "$sm"
  says_text "  ... saying so" "$tmp/err" "SHA-256 mismatch"
  says_text "  ... and that nothing is installed" "$tmp/err" "nothing installed"
  check "  ... nothing installed" test ! -e "$smdir"
  check "  ... no scratch left behind" test -z "$(ls -A "$tmp/mc")"
  exits "a download that fails" 1 env PILL_MUSL_CACHE_DIR="$tmp/mc" PILL_MUSL_ZIG_URL="file://$tmp/mirror/none.tar.xz" bash "$sm" --env "$la-unknown-linux-musl"
  says_text "  ... installs nothing" "$tmp/err" "download failed"
  check "  ... nothing installed" test ! -e "$smdir"
  # A warm cache: used as it is, no download (the URL goes nowhere).
  mkdir -p "$smdir/zig" "$smdir/bin"
  printf '#!/bin/sh\necho 0.17.1\n' >"$smdir/zig/zig"; chmod +x "$smdir/zig/zig"
  sed -n 's/^ZIG_VERSION=//p' "$sm" >"$tmp/zv"
  printf 'zig %s %s %s\n' "$(cat "$tmp/zv")" "$la" "$(sed -n "s/^  $la.*zig_sum=\([0-9a-f]*\) ;;\$/\1/p" "$sm")" >"$smdir/.pill-musl-ok"
  : >"$tmp/genv"
  exits "a warm cache" 0 env PILL_MUSL_CACHE_DIR="$tmp/mc" PILL_MUSL_ZIG_URL="file://$tmp/mirror/none.tar.xz" GITHUB_ENV="$tmp/genv" bash "$sm" --env "$la-unknown-linux-musl"
  says "  ... its settings" "$tmp/out" "CXX_$lt=$smdir/bin/$la-linux-musl-c++"
  says "  ... handed to the job's later steps" "$tmp/genv" "PILL_MUSL_TOOLCHAIN=$smdir"
  printf 'zig 0.0.1 %s %s\n' "$la" 0000 >"$smdir/.pill-musl-ok"
  exits "a cache of another pin is refused" 1 env PILL_MUSL_CACHE_DIR="$tmp/mc" PILL_MUSL_ZIG_URL="file://$tmp/mirror/none.tar.xz" bash "$sm" --env "$la-unknown-linux-musl"
  says_text "  ... saying to remove it" "$tmp/err" "remove it and run again"
else
  ok "setup-musl.sh installs on Linux alone (not $(uname -s)): its install is tested there"
fi
# The wrapper, written by setup-musl.sh and run against a stand-in zig:
# cc-rs's --target=<rust triple> taken out, Zig's own -target given.
{
  sed -n '/^write_wrapper() {/,/^}/p' "$sm"
} >"$tmp/ww.sh"
exits "write_wrapper, taken out of setup-musl.sh, is a shell script" 0 bash -n "$tmp/ww.sh"
mkdir -p "$tmp/ww/zig"
printf '#!/bin/sh\nfor a do printf "[%%s]" "$a"; done; echo; echo "cache=$ZIG_GLOBAL_CACHE_DIR"\n' >"$tmp/ww/zig/zig"; chmod +x "$tmp/ww/zig/zig"
bash -c '. "$1"; dir="$2" ZIG_VERSION=test; write_wrapper "$2/cc" cc aarch64-linux-musl; write_wrapper "$2/ar" ar aarch64-linux-musl' _ "$tmp/ww.sh" "$tmp/ww"
exits "the cc wrapper" 0 env -u ZIG_GLOBAL_CACHE_DIR -u ZIG_LOCAL_CACHE_DIR "$tmp/ww/cc" --target=aarch64-unknown-linux-musl -O2 -c "a b.c"
says "  ... --target= out, -target in, arguments kept whole" "$tmp/out" "[cc][-target][aarch64-linux-musl][-O2][-c][a b.c]"
exits "the cc wrapper, linking as rustc does for aarch64" 0 "$tmp/ww/cc" -Wl,--fix-cortex-a53-843419 a.o -Wl,-O1 -Wl,--gc-sections -o out
says "  ... what Zig's linker refuses or ignores taken out" "$tmp/out" "[cc][-target][aarch64-linux-musl][a.o][-Wl,--gc-sections][-o][out]"
exits "the cc wrapper, linking static-pie as rustc does for x86_64" 0 "$tmp/ww/cc" a.o -static-pie -o out
says "  ... said as Zig hears it (-static -pie: ASLR kept)" "$tmp/out" "[cc][-target][aarch64-linux-musl][a.o][-static][-pie][-o][out]"
exits "the cc wrapper, no Zig cache set" 0 env -u ZIG_GLOBAL_CACHE_DIR -u ZIG_LOCAL_CACHE_DIR "$tmp/ww/cc" -c a.c
says "  ... Zig's cache in the toolchain's folder" "$tmp/out" "cache=$tmp/ww/cache"
exits "the cc wrapper, ZIG_GLOBAL_CACHE_DIR set (a read-only toolchain)" 0 env ZIG_GLOBAL_CACHE_DIR=/elsewhere/zig-cache "$tmp/ww/cc" -c a.c
says "  ... that cache, kept" "$tmp/out" "cache=/elsewhere/zig-cache"
exits "the ar wrapper" 0 "$tmp/ww/ar" cq lib.a x.o
says "  ... zig ar, as given" "$tmp/out" "[ar][cq][lib.a][x.o]"

# The static-ELF gate: static_elf, taken out of build-release.sh as it is,
# run against files a stand-in readelf describes (the logic), and against
# this machine's own programs where it has a real readelf.
sed -n '/^static_elf() {/,/^}/p' "$script" >"$tmp/static-elf.sh"
exits "static_elf, taken out of build-release.sh, is a shell script" 0 bash -n "$tmp/static-elf.sh"
check "  ... and asks readelf for INTERP and NEEDED" grep -q 'readelf -lW' "$tmp/static-elf.sh"
mkdir -p "$tmp/re/bin" "$tmp/re/f"
cat >"$tmp/re/bin/readelf" <<'STUB'
#!/bin/sh
# Stand-in readelf: the file's second line says what it is.
kind="$(sed -n 2p "$2")"
case "$1" in
  -lW)
    echo "Program Headers:"
    echo "  LOAD           0x000000 0x0000000000400000 0x0000000000400000 0x001000 0x001000 R E 0x1000"
    [ "$kind" != interp ] || { echo "  INTERP         0x000318 0x0000000000000318 0x0000000000000318 0x00001c 0x00001c R   0x1"; echo "      [Requesting program interpreter: /lib64/ld-linux-x86-64.so.2]"; }
    ;;
  -dW)
    case "$kind" in
      static) echo "There is no dynamic section in this file." ;;
      static-pie) echo "Dynamic section at offset 0x1000 contains 2 entries:"; echo " 0x000000000000001e (FLAGS)              BIND_NOW" ;;
      interp | needed) echo " 0x0000000000000001 (NEEDED)             Shared library: [libc.so.6]"; echo " 0x0000000000000001 (NEEDED)             Shared library: [libstdc++.so.6]" ;;
    esac
    ;;
esac
STUB
chmod +x "$tmp/re/bin/readelf"
for k in static static-pie interp needed; do printf '\177ELF\n%s\n' "$k" >"$tmp/re/f/$k"; done
printf '#!/bin/sh\n' >"$tmp/re/f/script"
se() { # file...: static_elf with the stand-in readelf
  PATH="$tmp/re/bin:$PATH" bash -c '. "$1"; shift; static_elf "$@"' _ "$tmp/static-elf.sh" "$@"
}
exits "a static ELF passes" 0 se "$tmp/re/f/static"
exits "a static-pie ELF (a dynamic section, nothing NEEDED) passes" 0 se "$tmp/re/f/static" "$tmp/re/f/static-pie"
exits "a program interpreter fails it" 1 se "$tmp/re/f/static" "$tmp/re/f/interp"
says_text "  ... naming the program and its interpreter" "$tmp/err" "interp is not static: it asks for a program interpreter (/lib64/ld-linux-x86-64.so.2)"
exits "a NEEDED library fails it" 1 se "$tmp/re/f/needed"
says_text "  ... naming what it needs" "$tmp/err" "needed is not static: it needs libc.so.6 libstdc++.so.6"
exits "a file that is no ELF fails it" 1 se "$tmp/re/f/script"
says_text "  ... saying so" "$tmp/err" "script is not an ELF file"
# No readelf at all: fails closed. PATH holds what static_elf needs but it.
mkdir -p "$tmp/re/nobin"
for c in head od tr grep sed; do p="$(command -v "$c")" && ln -sf "$p" "$tmp/re/nobin/$c"; done
exits "no readelf: fails rather than pass unchecked" 1 env PATH="$tmp/re/nobin" "$BASH" -c '. "$1"; shift; static_elf "$@"' _ "$tmp/static-elf.sh" "$tmp/re/f/static"
says_text "  ... saying so" "$tmp/err" "readelf is not here to check that the Linux programs are static"
if command -v readelf >/dev/null 2>&1 && [ "$(uname -s)" = Linux ]; then
  # This machine's own: a dynamic program (sh) fails it for real.
  sh_path="$(command -v sh)"; sh_path="$(readlink -f "$sh_path")"
  exits "the real readelf: a dynamic program ($sh_path) fails it" 1 bash -c '. "$1"; shift; static_elf "$@"' _ "$tmp/static-elf.sh" "$sh_path"
  says_text "  ... its interpreter named" "$tmp/err" "it asks for a program interpreter (/"
  ldc=""
  for c in /sbin/ldconfig /usr/sbin/ldconfig /usr/sbin/ldconfig.real /sbin/ldconfig.real; do
    if [ -f "$c" ] && readelf -h "$c" >/dev/null 2>&1 && ! readelf -lW "$c" 2>/dev/null | grep -q '^ *INTERP ' && ! readelf -dW "$c" 2>/dev/null | grep -q '(NEEDED)'; then ldc="$c"; break; fi
  done
  if [ -n "$ldc" ]; then
    exits "the real readelf: a static program ($ldc) passes" 0 bash -c '. "$1"; shift; static_elf "$@"' _ "$tmp/static-elf.sh" "$ldc"
  else
    ok "the real readelf: no static program on this machine to pass (stand-in tested above)"
  fi
fi

# Staging: stage_bins, taken out of build-release.sh as it is, over
# stand-in target folders. Both workspaces build pill-shim: on Linux the
# node's musl folder is looked in first (its static pill-shim wins over
# a musl one the hub's folder may hold), then the hub's musl folder
# (pill-zoho-cliq, pill-dropbox-sign, pill-quickbooks), then its glibc programs. The node's programs
# (static_bins) never come from the glibc folder: a dry run whose musl
# build failed (PILL_PACKAGE_ALLOW_MISSING=1) leaves them out rather than
# pack a dynamic twin, which static_elf would refuse.
sed -n '/^stage_bins() {/,/^}/p' "$script" >"$tmp/stage-bins.sh"
exits "stage_bins, taken out of build-release.sh, is a shell script" 0 bash -n "$tmp/stage-bins.sh"
sb_t=x86_64-unknown-linux-gnu sb_nt=x86_64-unknown-linux-musl
sb_fresh() { # [glibc|musl-hub|musl-hub-shim|musl-node]...: those folders, each holding what cargo leaves there
  rm -rf "$tmp/sb"
  mkdir -p "$tmp/sb/pill/target/$sb_t/release" "$tmp/sb/pill/target/$sb_nt/release" "$tmp/sb/pill/crates/node/target/$sb_nt/release" "$tmp/sb/out"
  local w b
  for w in "$@"; do
    case "$w" in
      # The hub's --workspace --bins, on glibc: the dynamic twins of
      # pill-shim, pill-zoho-cliq, pill-dropbox-sign and pill-quickbooks. pill-node is not the hub's workspace's
      # (pill/crates/node is its own): its glibc copy here is a stray
      # stand-in, there to show the glibc folder is never looked in for it.
      glibc) for b in pill pill-hub pill-node pill-shim pill-printenv pill-zoho-cliq pill-dropbox-sign pill-quickbooks pill-telegram; do echo "glibc $b" >"$tmp/sb/pill/target/$sb_t/release/$b"; done ;;
      musl-hub) for b in pill-zoho-cliq pill-dropbox-sign pill-quickbooks; do echo "musl-hub $b" >"$tmp/sb/pill/target/$sb_nt/release/$b"; done ;;
      # A static pill-shim in the hub's musl folder too (an earlier build's,
      # say): the node's own must still win, its folder looked in first.
      musl-hub-shim) echo "musl-hub pill-shim" >"$tmp/sb/pill/target/$sb_nt/release/pill-shim" ;;
      musl-node) for b in pill-node pill-shim pill-printenv; do echo "musl-node $b" >"$tmp/sb/pill/crates/node/target/$sb_nt/release/$b"; done ;;
    esac
  done
}
sb() { # os target node-target: stage_bins for x86_64, as build-release.sh calls it
  bash -c 'set -euo pipefail; . "$1"; pill="$2" out="$3" os="$4" exe=""
    bins=(pill pill-hub pill-node pill-shim pill-printenv pill-zoho-cliq pill-dropbox-sign pill-quickbooks pill-telegram)
    static_bins=(); [ "$os" != linux ] || static_bins=(pill-node pill-shim pill-printenv pill-zoho-cliq pill-dropbox-sign pill-quickbooks)
    stage_bins "$5" "$6" x86_64' _ "$tmp/stage-bins.sh" "$tmp/sb/pill" "$tmp/sb/out" "$@"
}
staged() { # <name> <program> <what it holds, or "none">
  local f="$tmp/sb/out/bin/x86_64/$2"
  if [ "$3" = none ]; then
    if [ -e "$f" ]; then bad "$1: $2 staged ($(cat "$f")), not left out"; else ok "$1"; fi
  elif [ "$(cat "$f" 2>/dev/null)" = "$3" ]; then ok "$1"; else bad "$1: $2 holds '$(cat "$f" 2>/dev/null)', not '$3'"; fi
}
sb_fresh glibc musl-hub musl-node
exits "linux, every build: staged" 0 sb linux "$sb_t" "$sb_nt"
staged "  ... pill-node, the node's static one" pill-node "musl-node pill-node"
staged "  ... pill-shim, the node's static one (not the hub's)" pill-shim "musl-node pill-shim"
staged "  ... pill-printenv, the node's static one" pill-printenv "musl-node pill-printenv"
for b in pill-zoho-cliq pill-dropbox-sign pill-quickbooks; do staged "  ... $b, the hub's musl one" "$b" "musl-hub $b"; done
staged "  ... the hub's programs, glibc" pill-hub "glibc pill-hub"
staged "  ... the CLI, glibc" pill "glibc pill"
# The node's musl folder before the hub's: both hold a static pill-shim.
sb_fresh glibc musl-hub musl-hub-shim musl-node
exits "linux, a musl pill-shim in both workspaces: staged" 0 sb linux "$sb_t" "$sb_nt"
staged "  ... pill-shim, the node's (its folder first), not the hub's" pill-shim "musl-node pill-shim"
for b in pill-zoho-cliq pill-dropbox-sign pill-quickbooks; do staged "  ... $b, the hub's musl one" "$b" "musl-hub $b"; done
sb_fresh glibc musl-hub musl-hub-shim
exits "linux dry run, the node's not built, the hub's musl pill-shim there: staged" 0 sb linux "$sb_t" "$sb_nt"
staged "  ... pill-shim, the hub's musl one, never the glibc one" pill-shim "musl-hub pill-shim"
staged "  ... pill-node left out, never the glibc one" pill-node none
sb_fresh glibc musl-hub
exits "linux dry run, the node's workspace not built for musl: staged" 0 sb linux "$sb_t" "$sb_nt"
staged "  ... pill-node left out, never the glibc one" pill-node none
staged "  ... pill-shim left out, never the glibc one" pill-shim none
staged "  ... pill-printenv left out, never the glibc one" pill-printenv none
for b in pill-zoho-cliq pill-dropbox-sign pill-quickbooks; do staged "  ... $b, the hub's musl one" "$b" "musl-hub $b"; done
staged "  ... the hub's programs still packed" pill-hub "glibc pill-hub"
sb_fresh glibc musl-node
exits "linux dry run, the integration helpers not built for musl: staged" 0 sb linux "$sb_t" "$sb_nt"
for b in pill-zoho-cliq pill-dropbox-sign pill-quickbooks; do staged "  ... $b left out, never the glibc one" "$b" none; done
staged "  ... pill-node, the node's static one" pill-node "musl-node pill-node"
staged "  ... pill-telegram, glibc" pill-telegram "glibc pill-telegram"
sb_fresh glibc
exits "linux dry run, no musl build at all: staged" 0 sb linux "$sb_t" "$sb_nt"
for b in pill-node pill-shim pill-printenv pill-zoho-cliq pill-dropbox-sign pill-quickbooks; do staged "  ... $b left out" "$b" none; done
staged "  ... the hub's programs still packed" pill-hub "glibc pill-hub"
# What static_elf is then given (the loop's own line): only what was staged.
if [ ! -e "$tmp/sb/out/bin/x86_64/pill-node" ] && [ ! -e "$tmp/sb/out/bin/x86_64/pill-shim" ] && [ ! -e "$tmp/sb/out/bin/x86_64/pill-printenv" ] && [ ! -e "$tmp/sb/out/bin/x86_64/pill-zoho-cliq" ] && [ ! -e "$tmp/sb/out/bin/x86_64/pill-dropbox-sign" ] && [ ! -e "$tmp/sb/out/bin/x86_64/pill-quickbooks" ]; then
  ok "  ... so static_elf is given no glibc twin to refuse"
else
  bad "  ... so static_elf is given no glibc twin to refuse"
fi
# Elsewhere the hub's folder first, as always: the node's target is the hub's.
sb_mac=aarch64-apple-darwin
rm -rf "$tmp/sb"; mkdir -p "$tmp/sb/pill/target/$sb_mac/release" "$tmp/sb/pill/crates/node/target/$sb_mac/release" "$tmp/sb/out"
echo "hub pill-shim" >"$tmp/sb/pill/target/$sb_mac/release/pill-shim"
echo "node pill-shim" >"$tmp/sb/pill/crates/node/target/$sb_mac/release/pill-shim"
echo "node pill-node" >"$tmp/sb/pill/crates/node/target/$sb_mac/release/pill-node"
echo "node pill-printenv" >"$tmp/sb/pill/crates/node/target/$sb_mac/release/pill-printenv"
echo "hub pill-hub" >"$tmp/sb/pill/target/$sb_mac/release/pill-hub"
exits "macos: staged" 0 sb macos "$sb_mac" "$sb_mac"
staged "  ... pill-shim, the hub's first" pill-shim "hub pill-shim"
staged "  ... pill-node, from the node's folder" pill-node "node pill-node"
staged "  ... pill-printenv, from the node's folder" pill-printenv "node pill-printenv"
staged "  ... pill-hub" pill-hub "hub pill-hub"

# Antigravity's client secret: check_provider_secrets, taken out of
# build-release.sh as it is. A release without it fails; a dry run or an
# explicit opt-out goes on, saying so; the value is never printed.
sed -n '/^# provider-secrets-begin$/,/^# provider-secrets-end$/p' "$script" >"$tmp/provider-secrets.sh"
exits "check_provider_secrets, taken out of build-release.sh, is a shell script" 0 bash -n "$tmp/provider-secrets.sh"
ps_not() { if grep -qF -- "$3" "$2"; then bad "$1: '$3' is in $(basename "$2")"; else ok "$1"; fi; }
ps_run() { env -u PILL_HUB_GOOGLE_ANTIGRAVITY_CLIENT_SECRET -u PILL_ALLOW_MISSING_PROVIDER_SECRETS -u PILL_PACKAGE_ALLOW_MISSING "$@" bash -c ". '$tmp/provider-secrets.sh'; check_provider_secrets"; }
exits "a release with no Antigravity client secret fails" 1 ps_run
says_text "  ... saying so, and that nothing was built" "$tmp/err" "PILL_HUB_GOOGLE_ANTIGRAVITY_CLIENT_SECRET is not set"
exits "an empty one is none" 1 ps_run PILL_HUB_GOOGLE_ANTIGRAVITY_CLIENT_SECRET=
exits "PILL_ALLOW_MISSING_PROVIDER_SECRETS=1 builds without it" 0 ps_run PILL_ALLOW_MISSING_PROVIDER_SECRETS=1
says_text "  ... warning" "$tmp/err" "cannot sign new Antigravity accounts in"
exits "a dry run (PILL_PACKAGE_ALLOW_MISSING=1) builds without it" 0 ps_run PILL_PACKAGE_ALLOW_MISSING=1
exits "with it, quietly" 0 ps_run PILL_HUB_GOOGLE_ANTIGRAVITY_CLIENT_SECRET=installed-app-secret-canary
ps_not "  ... never printing it" "$tmp/err" "installed-app-secret-canary"
ps_not "  ... nor on stdout" "$tmp/out" "installed-app-secret-canary"

# Pill's own Telegram app: check_telegram_app, taken out of build-release.sh.
# A release with no app, half of one or one that is not Telegram's fails; a dry
# run or an explicit opt-out goes on, saying so; never the values.
sed -n '/^# telegram-app-begin$/,/^# telegram-app-end$/p' "$script" >"$tmp/telegram-app.sh"
exits "check_telegram_app, taken out of build-release.sh, is a shell script" 0 bash -n "$tmp/telegram-app.sh"
holds_line() { if grep -qxF "$2" "$script"; then ok "$1"; else bad "$1"; fi; }
# Joining a macOS release's parts compiles nothing, so it alone needs neither.
holds_line "  ... and a release stops on it" '[ "$mac_part" = join ] || check_telegram_app || exit 1'
holds_line "  ... as on Antigravity's secret" '[ "$mac_part" = join ] || check_provider_secrets || exit 1'
tg_run() { env -u PILL_TELEGRAM_API_ID -u PILL_TELEGRAM_API_HASH -u PILL_ALLOW_MISSING_PROVIDER_SECRETS -u PILL_PACKAGE_ALLOW_MISSING "$@" bash -euo pipefail -c ". '$tmp/telegram-app.sh'; check_telegram_app; echo went on"; }
tg_hash=fedcba9876543210fedcba9876543210
exits "a release with no Telegram app fails" 1 tg_run
says_text "  ... saying so" "$tmp/err" "PILL_TELEGRAM_API_ID and PILL_TELEGRAM_API_HASH not set: a release's pill-node is built with Pill's own Telegram app"
ps_not "  ... going no further" "$tmp/out" "went on"
exits "half of one fails" 1 tg_run PILL_TELEGRAM_API_ID=7654321 PILL_TELEGRAM_API_HASH=
says_text "  ... naming the other half alone" "$tmp/err" "build-release.sh: PILL_TELEGRAM_API_HASH not set"
ps_not "  ... never printing the one given" "$tmp/err" "7654321"
exits "one that is not Telegram's fails" 1 tg_run PILL_TELEGRAM_API_ID=7654321 PILL_TELEGRAM_API_HASH=telegram-app-canary
says_text "  ... saying so" "$tmp/err" "do not read as an api_id and api_hash"
ps_not "  ... never printing it" "$tmp/err" "telegram-app-canary"
for allow in PILL_ALLOW_MISSING_PROVIDER_SECRETS PILL_PACKAGE_ALLOW_MISSING; do
  exits "$allow=1 builds without it" 0 tg_run "$allow=1"
  says_text "  ... to its end" "$tmp/out" "went on"
  says_text "  ... saying what this pill-node cannot do" "$tmp/err" "warning: PILL_TELEGRAM_API_ID and PILL_TELEGRAM_API_HASH not set; this pill-node is built without Pill's own Telegram app and cannot sign in to Telegram by QR code or phone"
done
exits "with both, quietly" 0 tg_run PILL_TELEGRAM_API_ID=7654321 PILL_TELEGRAM_API_HASH="$tg_hash"
ps_not "  ... with no warning" "$tmp/err" "warning"
ps_not "  ... nor its hash" "$tmp/out" "$tg_hash"

# ------------------------------------- PillNode.app checked as packed
# packed_node_app, taken out of build-release.sh as it is: the packed
# tarball's PillNode.app unpacked into a folder of its own and checked whole
# by check-macos-app.sh (package.sh sets every mode afresh, so the check of
# the app before packing says nothing of what a Mac unpacks:
# 0.1.1-redpill.35 shipped pill-zoho-cliq 0644 past it). Its folder is gone
# after, passed or failed. And build-release.sh runs it on each macOS
# tarball, right after package.sh packs it.
sed -n '/^packed_node_app() {/,/^}/p' "$script" >"$tmp/packed-node-app.sh"
exits "packed_node_app, taken out of build-release.sh, is a shell script" 0 bash -n "$tmp/packed-node-app.sh"
check "  ... not empty" test -s "$tmp/packed-node-app.sh"
check "build-release.sh runs it on each macOS tarball, after package.sh" grep -qF 'packed_node_app "$tarball" || refuse_tarballs "$tarball"' "$script"
pack_at="$(grep -nF 'bash "$here/package.sh" "$version" "$os" "$a"' "$script" | cut -d: -f1)"
check_at="$(grep -nF 'packed_node_app "$tarball" ||' "$script" | cut -d: -f1)"
check "  ... right after it, in the loop that packs" test -n "$pack_at" -a -n "$check_at" -a "$((${check_at:-0} - ${pack_at:-0}))" -gt 0 -a "$((${check_at:-0} - ${pack_at:-0}))" -le 3
# The loop itself, taken out of build-release.sh as it is, for the systems
# that share it with macOS: package.sh failing stops the build and leaves no
# half of a tarball, and nothing else in dist is touched.
sed -n '/^workers=() unrun=()$/,/^done$/p' "$script" >"$tmp/pack-loop.sh"
exits "the loop that packs, taken out of build-release.sh, is a shell script" 0 bash -n "$tmp/pack-loop.sh"
check "  ... whole" grep -qF 'bash "$here/package.sh"' "$tmp/pack-loop.sh"
mkdir -p "$tmp/pack"
cat >"$tmp/pack/package.sh" <<'FAKE'
echo half >"$6/pill-v$1-$2-$3.tar.gz"
[ -z "${FAKE_PACK_BAD:-}" ] || { echo "package.sh: no space left" >&2; exit 3; }
FAKE
pack_loop() { # <os> [VAR=value...]: the loop for it, one arch, in $tmp/pack/out; "went on" past it
  local pack_os="$1"; shift
  rm -rf "$tmp/pack/out"; mkdir -p "$tmp/pack/out/dist"; echo other >"$tmp/pack/out/dist/other"
  env "$@" here="$tmp/pack" out="$tmp/pack/out" os="$pack_os" version=1.2.3 app_dist="$tmp/app" \
    bash -euo pipefail -c 'arches=(x86_64); . "$1"; echo "went on"' _ "$tmp/pack-loop.sh"
}
for o in linux windows; do
  exits "$o: a tarball packed" 0 pack_loop "$o"
  says_text "  ... and the build goes on" "$tmp/out" "went on"
  check "  ... the tarball left" test -f "$tmp/pack/out/dist/pill-v1.2.3-$o-x86_64.tar.gz"
  exits "$o: package.sh failing stops the build" 1 pack_loop "$o" FAKE_PACK_BAD=1
  says_text "  ... saying why" "$tmp/err" "package.sh: no space left"
  ps_not "  ... going no further" "$tmp/out" "went on"
  check "  ... no half of a tarball left, and nothing else removed" test "$(ls "$tmp/pack/out/dist")" = other
done
pn="$tmp/pn"
mkdir -p "$pn/bin/cua" "$pn/bin/lib" "$pn/scratch"
stub() { mkdir -p "$(dirname "$1")"; printf '\317\372\355\376stand-in' >"$1"; chmod 755 "$1"; }
for b in pill-node pill-shim pill-zoho-cliq pill-dropbox-sign pill-quickbooks pill-printenv pill-vm-darwin pill-vm-krun pill-vm-net cua/cua-driver lib/libkrun.1.dylib; do stub "$pn/bin/$b"; done
printf 'licences of pill-vm-net' >"$pn/bin/LICENSES-pill-vm-net.txt"
printf 'Apache License' >"$pn/bin/lib/LICENSE-libkrun"
printf 'libkrun notice' >"$pn/bin/lib/NOTICE-libkrun"
exits "a stand-in PillNode.app made" 0 bash "$here/make-macos-node-app.sh" "$pn/bin" "$pn/bin" --version 0.1.1-redpill.36
exits "  ... that check-macos-app.sh passes" 0 bash "$here/check-macos-app.sh" "$pn/bin/PillNode.app"
pnt=pill-v0.1.1-redpill.36-macos-aarch64
# A tarball laid out as package.sh packs it, with <file in Contents> 0644
# (or none), or no PillNode.app at all (none-app).
pnpack() { # <name> [0644-file | none-app]
  rm -rf "$pn/s"; mkdir -p "$pn/s/$pnt" "$pn/t"
  printf 'bin' >"$pn/s/$pnt/pill-node"
  if [ "${2:-}" != none-app ]; then
    cp -R "$pn/bin/PillNode.app" "$pn/s/$pnt/PillNode.app"
    [ -z "${2:-}" ] || chmod 0644 "$pn/s/$pnt/PillNode.app/Contents/$2"
  fi
  tar -czf "$pn/t/$1.tar.gz" -C "$pn/s" "$pnt"
  # Named as package.sh names it, in a folder of its own.
  mkdir -p "$pn/t/$1"; mv "$pn/t/$1.tar.gz" "$pn/t/$1/$pnt.tar.gz"
}
pnrun() { # <name>: packed_node_app on it, TMPDIR the scratch folder
  env TMPDIR="$pn/scratch" here="$here" bash -c '. "$1"; packed_node_app "$2"' _ "$tmp/packed-node-app.sh" "$pn/t/$1/$pnt.tar.gz"
}
pnclean() { # <name>: the scratch folder is empty after
  if [ -z "$(ls -A "$pn/scratch")" ]; then ok "$1"; else bad "$1: left $(ls -A "$pn/scratch")"; fi
}
pnpack good
exits "a packed app whose programs are 0755 passes" 0 pnrun good
pnclean "  ... its folder gone after"
pnpack zoho MacOS/pill-zoho-cliq
exits "a packed app with MacOS/pill-zoho-cliq 0644 fails (0.1.1-redpill.35)" 1 pnrun zoho
says_text "  ... naming it" "$tmp/err" "Contents/MacOS/pill-zoho-cliq is missing or not an executable file"
says_text "  ... and the tarball" "$tmp/err" "$pnt.tar.gz packs PillNode.app wrong"
pnclean "  ... its folder gone after"
pnpack node MacOS/pill-node
exits "a packed app with MacOS/pill-node 0644 fails" 1 pnrun node
says_text "  ... naming it" "$tmp/err" "Contents/MacOS/pill-node is missing or not an executable file"
pnpack cua Helpers/cua-driver
exits "a packed app with Helpers/cua-driver 0644 fails" 1 pnrun cua
says_text "  ... naming it" "$tmp/err" "Contents/Helpers/cua-driver is missing or not an executable file"
pnclean "  ... its folder gone after"
# Those check-macos-app.sh has no line for, and libkrun.
for f in MacOS/pill-shim MacOS/pill-vm-krun MacOS/pill-vm-darwin MacOS/pill-vm-net Frameworks/libkrun.1.dylib; do
  pnpack unlisted "$f"
  exits "a packed app with $f 0644 fails" 1 pnrun unlisted
  says_text "  ... naming it" "$tmp/err" "${f##*/} ("
done
for b in pill-dropbox-sign pill-quickbooks pill-printenv; do
  pnpack "$b" "MacOS/$b"
  exits "a packed app with MacOS/$b 0644 fails" 1 pnrun "$b"
  says_text "  ... naming it" "$tmp/err" "Contents/MacOS/$b is missing or not an executable file"
done
pnpack noapp none-app
exits "a macOS tarball with no PillNode.app fails" 1 pnrun noapp
says_text "  ... saying so" "$tmp/err" "no PillNode.app could be unpacked from $pnt.tar.gz to check"
says_text "  ... in tar's words" "$tmp/err" "Not found in archive"
pnclean "  ... its folder gone after"
# A tarball cut short is not one without the app: tar says which.
mkdir -p "$pn/t/cut"; head -c 200 "$pn/t/good/$pnt.tar.gz" >"$pn/t/cut/$pnt.tar.gz"
exits "a tarball cut short fails" 1 pnrun cut
check "  ... in tar's or gzip's words" grep -Eiq "^build-release.sh: $pnt.tar.gz: .*(unexpected end|unexpected eof|truncated)" "$tmp/err"
pnclean "  ... its folder gone after"
# What the check says beside its FAIL lines, whatever stopped it, and none of
# what passed.
mkdir -p "$pn/stop"
printf '#!/bin/sh\necho "ok   one thing"\necho "check-macos-app: stopped for a reason" >&2\nexit 2\n' >"$pn/stop/check-macos-app.sh"
exits "a check that cannot run fails" 1 env TMPDIR="$pn/scratch" here="$pn/stop" bash -c '. "$1"; packed_node_app "$2"' _ "$tmp/packed-node-app.sh" "$pn/t/good/$pnt.tar.gz"
says_text "  ... saying why" "$tmp/err" "$pnt.tar.gz: check-macos-app: stopped for a reason"
ps_not "  ... without what passed" "$tmp/err" "ok   one thing"
exits "a tarball that is not there fails" 1 env TMPDIR="$pn/scratch" here="$here" bash -c '. "$1"; packed_node_app "$2"' _ "$tmp/packed-node-app.sh" "$pn/t/none/$pnt.tar.gz"
# GNU tar's words, or bsdtar's (macOS's).
check "  ... in tar's words" grep -Eq "^build-release.sh: $pnt.tar.gz: .*(No such file|Failed to open)" "$tmp/err"
pnclean "  ... its folder gone after"
# package.sh's own tarball (GNU tar, gtar on macOS), its app's modes lost on
# the way in: packed 0755 again, and passed as packed.
gtar=tar
tar --version 2>/dev/null | grep -q 'GNU tar' || gtar=gtar
if "$gtar" --version 2>/dev/null | grep -q 'GNU tar'; then
  rm -rf "$pn/pkg"; mkdir -p "$pn/pkg/bin" "$pn/pkg/out"
  cp -R "$pn/bin/PillNode.app" "$pn/pkg/bin/PillNode.app"
  find "$pn/pkg/bin/PillNode.app" -type f -exec chmod 0644 {} +
  exits "package.sh packs a macOS tarball with PillNode.app" 0 env SOURCE_DATE_EPOCH=1700000000 PILL_PACKAGE_ALLOW_MISSING=1 \
    bash "$here/package.sh" 0.1.1-redpill.36 macos aarch64 "$pn/pkg/bin" "$tmp/app" "$pn/pkg/out"
  exits "  ... and packed_node_app passes it" 0 env TMPDIR="$pn/scratch" here="$here" bash -c '. "$1"; packed_node_app "$2"' _ "$tmp/packed-node-app.sh" "$pn/pkg/out/$pnt.tar.gz"
  pnclean "  ... its folder gone after"
else
  ok "package.sh's tarball checked as packed: skipped (GNU tar, gtar on macOS)"
fi

echo "$passed passed, $failed failed"
[ "$failed" = 0 ]
