#!/usr/bin/env bash
# Cross-builds pill-vm-krun for Windows (internal pre-release): the Windows
# Hypervisor Platform build of libkrun v2.0.0 (libkrun-windows.lock), Pill's
# kernel provider pill-krunfw (krunfw/) and the helper, all x86_64 MSVC with
# the C runtime linked in (+crt-static), into <out>:
#
#   <out>/pill-vm-krun.exe    the helper; imports krun.dll
#   <out>/krun.dll            libkrun 2.0.0 (blk, net, ffi), + krun.dll.lib
#   <out>/libkrunfw.dll       pill-krunfw: the name libkrun loads
#   <out>/LICENSE-libkrun, <out>/NOTICE-libkrun
#
#   ./build-windows.sh --out <dir> [--fs-tests]
#
# pill-vm-krun.exe carries its name, maker and version
# (pill/crates/win_versioninfo.rs): PILL_BUILD_VERSION when set, else Pill's
# own, from pill/Cargo.toml.
#
# Every build runs patch 0011's tests (which memory is mapped ahead), which are
# arithmetic alone, on the machine it builds on.
#
# --fs-tests also builds libkrun's devices, utils and vmm tests as patched (the
# Windows virtio-fs passthrough's, epoll's and patch 0011's among them) into
# <out>/tests/libkrun-{devices,utils,vmm}.exe, to run on a Windows
# machine.
#
# Runs on Linux (a boat.dev sandbox, size xlarge, or any Ubuntu box), never a
# Mac. Needs curl, tar, patch, cargo with the x86_64-pc-windows-msvc target,
# cargo-xwin exactly CARGO_XWIN_VERSION, and Clang 19 or newer with
# llvm-objdump in /usr/lib/llvm-19/bin (or PILL_LLVM_BIN): the toolchain and
# the MSVC CRT / Windows SDK pins of pill/scripts/ci/check-windows-msvc.sh,
# which sets them up. XWIN_ACCEPT_LICENSE=1 accepts Microsoft's CRT and SDK
# licence for cargo-xwin's download, used to build only.
#
# libkrun gets patches 0002 (a guest's names stay in its folders), 0003
# (the Windows passthrough: names Windows reads as another entry or a
# device, 8.3 short-name aliases, host junctions out of the share), 0004
# (why a vCPU could not go on is logged), 0005 (no wait on a handle another
# thread closed, which ends an AppContainer), 0006 (a share may have one fixed
# owner, so its guest may cache attributes), 0007 (an inode whose file the
# host deleted or replaced is ESTALE, so the guest looks its name up again),
# 0008 (a share's free space is asked through its own handles: the confined VMM
# may not open the volume's root), 0009 (a file the host resized in place is
# ESTALE to an open, once, so no read of it is cut short), 0010 (the guest
# deletes and replaces files it holds open, from libkrun's pull request 1068,
# and a file the host renamed is ESTALE to an open by its old name) and 0011
# (the memory a guest writes as it boots is mapped at once, not a page at a
# time). 0003 to 0011 are those in patches/windows/. 0001 is what v2.0.0's
# krun_fs_device_set_cache_timeouts does (pill-vm-krun calls it).
# patches/0009-vsock-host-end-is-told-at-once.patch and
# patches/0010-virtio-fs-macos-append-to-the-end.patch are libkrun 1.19's
# alone, which Linux and macOS keep (libkrun.sh, build.sh).
#
# Each PE file is checked with llvm-readobj and llvm-objdump: no dynamic C runtime import
# (vcruntime*, msvcp*, ucrtbase*, concrt*, vcomp*, api-ms-win-crt-*);
# pill-vm-krun.exe delay-loads krun.dll (in its delay-import table, not its
# imports: `probe` runs on a machine without WinHvPlatform.dll);
# libkrunfw.dll exports the libkrunfw ABI 6 symbols; none names a PDB (no
# CodeView debug record, whose GUID would differ on every build); none holds
# a path of this build (its temporary folder, this folder, CARGO_HOME,
# RUSTUP_HOME or the xwin cache, its links resolved or not) or of the
# toolchain's rust-src. So two builds are byte for byte the same, from any
# checkout, home or temporary folder, whether or not the rust-src component is
# installed:
# .github/workflows/vm-krun-windows.yml builds twice and compares.
set -euo pipefail

CARGO_XWIN_VERSION=0.25.0
XWIN_VERSION=17
XWIN_CRT_VERSION=14.44.17.14
XWIN_SDK_VERSION=10.0.26100
TARGET=x86_64-pc-windows-msvc
# Windows-only patches live in patches/windows/: libkrun.sh applies every
# patches/*.patch to Linux and macOS's libkrun 1.19.
PATCHES=(0002-virtio-fs-names-stay-in-the-share.patch windows/0003-virtio-fs-windows-names.patch windows/0004-vcpu-error-logged.patch windows/0005-epoll-delete-waits-for-the-waiter.patch windows/0006-virtio-fs-fixed-owner.patch windows/0007-virtio-fs-gone-is-stale.patch windows/0008-virtio-fs-statfs-by-handle.patch windows/0009-virtio-fs-resized-is-stale.patch windows/0010-virtio-fs-posix-delete.patch windows/0011-boot-memory-is-mapped-at-once.patch)
FEATURES=blk,net,ffi

here="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
lock="$here/libkrun-windows.lock"
out=""
fs_tests=0
while [ $# -gt 0 ]; do
  case "$1" in
    --fs-tests) fs_tests=1; shift ;;
    --out) [ $# -ge 2 ] || { echo "build-windows.sh: --out needs a folder" >&2; exit 2; }; out="$2"; shift 2 ;;
    --out=*) out="${1#--out=}"; shift ;;
    -h|--help) awk 'NR == 1 { next } /^#/ { sub(/^# ?/, ""); print; next } { exit }' "${BASH_SOURCE[0]}"; exit 0 ;;
    *) echo "build-windows.sh: unknown argument $1" >&2; exit 2 ;;
  esac
done
[ -n "$out" ] || { echo "build-windows.sh: --out <dir> is required" >&2; exit 2; }

# shellcheck source=libkrun-windows.lock
. "$lock"
for v in LIBKRUN_VERSION LIBKRUN_COMMIT LIBKRUN_URL LIBKRUN_SHA256; do
  [ -n "${!v:-}" ] || { echo "build-windows.sh: $lock sets no $v" >&2; exit 1; }
done

# This crate's own version is no release's.
if [ -z "${PILL_BUILD_VERSION:-}" ]; then
  PILL_BUILD_VERSION="$(sed -n '/^\[workspace\.package\]/,/^\[/s/^version *= *"\(.*\)"$/\1/p' "$here/../../../../Cargo.toml")"
  [ -n "$PILL_BUILD_VERSION" ] || { echo "build-windows.sh: pill/Cargo.toml names no version" >&2; exit 1; }
  export PILL_BUILD_VERSION
fi

# Pill's pinned Rust for every part, libkrun's too: its source is unpacked
# outside the repository, where rust-toolchain.toml would not reach.
toolchain_file="$here/../../../../../rust-toolchain.toml"
if [ -z "${RUSTUP_TOOLCHAIN:-}" ] && [ -f "$toolchain_file" ]; then
  RUSTUP_TOOLCHAIN="$(sed -n 's/^channel *= *"\(.*\)"/\1/p' "$toolchain_file")"
  export RUSTUP_TOOLCHAIN
fi
if command -v rustup >/dev/null && [ -n "${RUSTUP_TOOLCHAIN:-}" ]; then
  rustup target add --toolchain "$RUSTUP_TOOLCHAIN" "$TARGET" >&2
fi
echo "build-windows.sh: $(rustc --version)" >&2

llvm_bin="${PILL_LLVM_BIN:-/usr/lib/llvm-19/bin}"
export PATH="$llvm_bin:$PATH"
objdump="$llvm_bin/llvm-objdump"
readobj="$llvm_bin/llvm-readobj"
for t in "$objdump" "$readobj"; do
  [ -x "$t" ] || { echo "build-windows.sh: no $(basename "$t") in $llvm_bin (LLVM 19; PILL_LLVM_BIN names another folder)" >&2; exit 2; }
done
"$llvm_bin/clang" --version >/dev/null 2>&1 || { echo "build-windows.sh: no clang in $llvm_bin" >&2; exit 2; }
found="$(cargo xwin --version 2>/dev/null | awk '{ print $NF }' || true)"
[ "$found" = "$CARGO_XWIN_VERSION" ] || { echo "build-windows.sh: cargo-xwin ${found:-missing}, not the pinned $CARGO_XWIN_VERSION (pill/scripts/ci/check-windows-msvc.sh installs it)" >&2; exit 2; }
export XWIN_ACCEPT_LICENSE=1 XWIN_ARCH=x86_64 XWIN_VERSION XWIN_CRT_VERSION XWIN_SDK_VERSION
export XWIN_CACHE_DIR="${PILL_XWIN_CACHE:-$HOME/.cache/pill-xwin}/vs$XWIN_VERSION-crt$XWIN_CRT_VERSION-sdk$XWIN_SDK_VERSION"

sum() { if command -v sha256sum >/dev/null; then sha256sum "$1" | cut -d' ' -f1; else shasum -a 256 "$1" | cut -d' ' -f1; fi; }

mkdir -p "$out"
out="$(cd "$out" && pwd)"
work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT

# The same bytes on every rebuild: no timestamps, the build folders and the
# cargo and rustup homes remapped out (as build-release.sh does: =/cargo,
# =/rustup), one codegen unit, no PDB; and the C runtime linked in. rustc
# applies the last matching --remap-path-prefix, so the wider folders come
# first ($work/src inside $work). RUSTFLAGS from outside would take the
# place of the target's flags, so it is cleared.
# lld-link writes the COFF timestamp from SOURCE_DATE_EPOCH. /DEBUG:NONE (the
# last /DEBUG wins) links no PDB: lld names a PDB in the file's CodeView
# record by a GUID hashed from the PDB, which holds the $work paths of every
# object and so differs on each build; nobody keeps the PDB anyway. /Brepro
# would make it worse: a timestamp hashed from a file holding that GUID.
unset RUSTFLAGS CARGO_ENCODED_RUSTFLAGS
export SOURCE_DATE_EPOCH="${SOURCE_DATE_EPOCH:-0}"
export CARGO_PROFILE_RELEASE_CODEGEN_UNITS=1 CARGO_INCREMENTAL=0
# A path's trailing / would keep a map from matching: taken off, / kept.
trim_slash() { local p="$1"; while [ "${#p}" -gt 1 ] && [ "${p%/}" != "$p" ]; do p="${p%/}"; done; printf '%s' "$p"; }
cargo_home="$(trim_slash "${CARGO_HOME:-$HOME/.cargo}")"
rustup_home="$(trim_slash "${RUSTUP_HOME:-$HOME/.rustup}")"
# std's files are /rustc/<commit>/... to rustc, but where they are on disk
# when the optional rust-src component is installed, which rustup's map would
# then name /rustup/toolchains/...: named the first way again, so a machine
# with it makes the bytes of one without. Inside rustup's home, so its map
# comes after rustup's. build-release.sh does the same, and its RUSTC_WRAPPER
# hands this build the same map; run on its own, this is the only one.
sysroot="$(trim_slash "$(rustc --print sysroot || true)")"
rustc_commit="$(rustc -vV | sed -n 's/^commit-hash: //p' || true)"
if [ -z "$sysroot" ] || [ -z "$rustc_commit" ]; then
  echo "build-windows.sh: rustc does not say its sysroot ('$sysroot') and commit-hash ('$rustc_commit')" >&2
  exit 1
fi
rustflags="-C target-feature=+crt-static -C link-arg=/DEBUG:NONE --remap-path-prefix=$cargo_home=/cargo --remap-path-prefix=$rustup_home=/rustup --remap-path-prefix=$sysroot/lib/rustlib/src/rust=/rustc/$rustc_commit --remap-path-prefix=$work=/build --remap-path-prefix=$work/src=/libkrun-$LIBKRUN_VERSION --remap-path-prefix=$here=/pill-vm-krun"
export CARGO_TARGET_X86_64_PC_WINDOWS_MSVC_RUSTFLAGS="$rustflags"

echo "build-windows.sh: libkrun $LIBKRUN_VERSION ($LIBKRUN_COMMIT)" >&2
curl -fsSL "$LIBKRUN_URL" -o "$work/libkrun.tar.gz"
got="$(sum "$work/libkrun.tar.gz")"
if [ "$got" != "$LIBKRUN_SHA256" ]; then
  echo "build-windows.sh: $LIBKRUN_URL has sum $got, not the pinned $LIBKRUN_SHA256" >&2
  exit 1
fi
mkdir "$work/src"
tar -xzf "$work/libkrun.tar.gz" -C "$work/src" --strip-components=1
grep -q "^FULL_VERSION=$LIBKRUN_VERSION\$" "$work/src/Makefile" || { echo "build-windows.sh: the tarball is not libkrun $LIBKRUN_VERSION" >&2; exit 1; }
for p in "${PATCHES[@]}"; do
  patch -p1 -s -d "$work/src" < "$here/patches/$p" || { echo "build-windows.sh: $p does not apply to libkrun $LIBKRUN_VERSION" >&2; exit 1; }
done

# Patch 0011's function and its tests, out of the patched source: the rest of
# that file is Windows', and this is not.
echo "build-windows.sh: patch 0011's tests" >&2
vstate="$work/src/src/libkrun/src/vmm/windows/vstate.rs"
{ sed -n '/^fn boot_ranges(/,/^}/p' "$vstate"; sed -n '/^#\[cfg(test)\]$/,$p' "$vstate"; } > "$work/boot_ranges.rs"
rustc --edition 2021 --test -o "$work/boot_ranges" "$work/boot_ranges.rs"
ran="$("$work/boot_ranges")" || { echo "$ran" >&2; echo "build-windows.sh: patch 0011's tests failed" >&2; exit 1; }
grep -q '^test result: ok\. [1-9]' <<<"$ran" || { echo "$ran" >&2; echo "build-windows.sh: none of patch 0011's tests ran" >&2; exit 1; }

(cd "$work/src" && CARGO_TARGET_DIR="$work/libkrun-target" cargo xwin build --release --locked --target "$TARGET" -p libkrun --no-default-features --features "$FEATURES")
built="$work/libkrun-target/$TARGET/release"
install -m 0755 "$built/krun.dll" "$out/krun.dll"
install -m 0644 "$built/krun.dll.lib" "$out/krun.dll.lib"
if [ "$fs_tests" = 1 ]; then
  mkdir -p "$out/tests"
  for part in devices utils vmm; do
    echo "build-windows.sh: libkrun's $part tests" >&2
    package="krun-$part" lib="krun_$part" features=()
    case "$part" in
      devices) features=(--features blk,net) ;;
      # libkrun's own crate, which the vmm is a module of.
      vmm) package=libkrun lib=krun features=(--no-default-features --features "$FEATURES") ;;
    esac
    exe="$(cd "$work/src" && CARGO_TARGET_DIR="$work/libkrun-target" cargo xwin test --release --locked --no-run --target "$TARGET" -p "$package" --lib ${features[@]+"${features[@]}"} --message-format=json-render-diagnostics \
      | sed -n 's/.*"name":"'"$lib"'".*"executable":"\([^"]*\)".*/\1/p' | head -n1)"
    [ -n "$exe" ] && [ -f "$exe" ] || { echo "build-windows.sh: no $part test executable was built" >&2; exit 1; }
    install -m 0755 "$exe" "$out/tests/libkrun-$part.exe"
  done
fi
# The helper links `krun`: MSVC looks for krun.lib.
mkdir -p "$work/lib"
cp "$built/krun.dll.lib" "$work/lib/krun.lib"

echo "build-windows.sh: pill-krunfw" >&2
CARGO_TARGET_DIR="$work/krunfw-target" cargo xwin build --release --locked --target "$TARGET" --manifest-path "$here/krunfw/Cargo.toml"
install -m 0755 "$work/krunfw-target/$TARGET/release/pill_krunfw.dll" "$out/libkrunfw.dll"

echo "build-windows.sh: pill-vm-krun" >&2
LIBKRUN_LIB_DIR="$work/lib" CARGO_TARGET_DIR="$work/helper-target" cargo xwin build --release --locked --target "$TARGET" --manifest-path "$here/Cargo.toml"
install -m 0755 "$work/helper-target/$TARGET/release/pill-vm-krun.exe" "$out/pill-vm-krun.exe"

install -m 0644 "$work/src/LICENSE" "$out/LICENSE-libkrun"
cat > "$out/NOTICE-libkrun" <<NOTICE
libkrun $LIBKRUN_VERSION (https://github.com/libkrun/libkrun, commit $LIBKRUN_COMMIT)
Copyright the libkrun authors (see AUTHORS in its source).
Licensed under the Apache License, Version 2.0 (LICENSE-libkrun).
Modified by pill: patches 0002 and windows/0003 to windows/0011 in pill/crates/node/vm/krun/patches (a guest's names stay inside the folders it was given, and name one entry as Windows reads them; a vCPU's error is logged; no thread waits on a handle another closed; a share may have one fixed owner; an inode whose file is gone is stale; a share's free space is asked through its own handles; an inode whose file was resized or renamed is stale to an open; a guest deletes and replaces files it holds open; the memory a guest writes as it boots is mapped at once).
Built by pill with: cargo xwin build --release --target $TARGET -p libkrun --no-default-features --features $FEATURES (+crt-static)
Source: $LIBKRUN_URL (sha256 $LIBKRUN_SHA256)
NOTICE

# What each PE file imports (load-time and delay-loaded) and exports, and
# that none needs the C runtime's DLLs. llvm-readobj lists both import
# tables (llvm-objdump -p shows no delay imports).
# The DLL names of one import table: `load` (the loader resolves them at
# start) or `delay` (resolved on first call).
table() { # file load|delay
  "$readobj" --coff-imports "$1" | awk -v want="$2" '
    /^Import \{/ { t = "load"; next }
    /^DelayImport \{/ { t = "delay"; next }
    /^  Name: / { if (t == want) { sub(/^  Name: /, ""); print }; next }' | sort -u
}
imports() { { table "$1" load; table "$1" delay; } | sort -u; }
exports() { "$objdump" -p "$1" | awk '/^Export Table:/ { on = 1; next } on && /^$/ { exit } on' | grep -oE '[A-Za-z_][A-Za-z0-9_]*$' | grep -viE '^(name|dll|ordinal|rva)$' | sort -u || true; }
# cargo-xwin resolves the links in its cache's path before it names a file in
# it, so a leak may be of the path as given or as resolved: both are looked for.
xwin_cache="$(cd "$XWIN_CACHE_DIR" && pwd -P)" || { echo "build-windows.sh: no xwin cache at $XWIN_CACHE_DIR after the build: its path cannot be looked for" >&2; exit 1; }
xwin_paths=("$XWIN_CACHE_DIR")
[ "$xwin_cache" = "$XWIN_CACHE_DIR" ] || xwin_paths+=("$xwin_cache")
failed=0
for f in pill-vm-krun.exe krun.dll libkrunfw.dll; do
  dlls="$(imports "$out/$f" | tr '\n' ' ')"
  echo "build-windows.sh: $f imports: $dlls" >&2
  # Every PE file here imports KERNEL32.dll at load: one whose load table
  # reads as without it means the tables were not read, and the C runtime
  # check below would pass on nothing.
  # Each table is read whole, then matched, here and below: a pipe grep -q
  # closes early reads as no match under pipefail.
  if ! grep -qixE 'kernel32(\.dll)?' <<<"$(table "$out/$f" load)"; then
    echo "build-windows.sh: $f lists no KERNEL32.dll among its load-time imports: its import tables were not read" >&2
    failed=1
  fi
  if grep -iqE '^(vcruntime|msvcp|ucrtbase|concrt|vcomp|api-ms-win-crt-)' <<<"$(imports "$out/$f")"; then
    echo "build-windows.sh: $f imports the C runtime's DLLs; it must link it in (+crt-static)" >&2
    failed=1
  fi
  # A CodeView record names a PDB by a GUID that differs on every build.
  debug="$("$readobj" --coff-debug-directory "$out/$f")"
  if grep -q 'Type: CodeView' <<<"$debug"; then
    echo "build-windows.sh: $f names a PDB (a CodeView debug record): it was linked with /DEBUG, so no two builds are the same" >&2
    failed=1
  fi
  # A folder of this build left in the file makes its bytes depend on where
  # it was built (a remap missed: a crate's panic paths name CARGO_HOME's
  # registry), and so does rust-src's, which rustup's map alone would leave as
  # /rustup/toolchains/<name>/lib/rustlib/src/rust.
  for p in "$work" "$here" "$cargo_home" "$rustup_home" "${xwin_paths[@]}" lib/rustlib/src/rust; do
    [ "${#p}" -gt 1 ] || continue
    if LC_ALL=C grep -aqF -- "$p" "$out/$f"; then
      echo "build-windows.sh: $f holds the build path $p: its bytes depend on where it was built" >&2
      failed=1
    fi
  done
done
echo "build-windows.sh: pill-vm-krun.exe imports at load: $(table "$out/pill-vm-krun.exe" load | tr '\n' ' '); delay-loads: $(table "$out/pill-vm-krun.exe" delay | tr '\n' ' ')" >&2
grep -qix 'krun.dll' <<<"$(table "$out/pill-vm-krun.exe" delay)" || { echo "build-windows.sh: pill-vm-krun.exe does not delay-load krun.dll" >&2; failed=1; }
if grep -qix 'krun.dll' <<<"$(table "$out/pill-vm-krun.exe" load)"; then
  echo "build-windows.sh: pill-vm-krun.exe imports krun.dll at load: probe would fail without WinHvPlatform.dll" >&2
  failed=1
fi
# As krun.dll: delay-loaded (build.rs says why), and seen to be.
grep -qix 'userenv.dll' <<<"$(table "$out/pill-vm-krun.exe" delay)" || { echo "build-windows.sh: pill-vm-krun.exe does not delay-load userenv.dll" >&2; failed=1; }
if grep -qix 'userenv.dll' <<<"$(table "$out/pill-vm-krun.exe" load)"; then
  echo "build-windows.sh: pill-vm-krun.exe imports userenv.dll at load: a worker with a restricted token would end before main (0xC0000135)" >&2
  failed=1
fi
for s in krunfw_get_version krunfw_get_kernel; do
  grep -qx "$s" <<<"$(exports "$out/libkrunfw.dll")" || { echo "build-windows.sh: libkrunfw.dll does not export $s" >&2; failed=1; }
done
echo "build-windows.sh: libkrunfw.dll exports: $(exports "$out/libkrunfw.dll" | tr '\n' ' ')" >&2
echo "build-windows.sh: krun.dll exports $(exports "$out/krun.dll" | grep -c '^krun_') krun_* symbols" >&2
[ "$failed" = 0 ] || exit 1
echo "build-windows.sh: pill-vm-krun.exe, krun.dll and libkrunfw.dll in $out" >&2
