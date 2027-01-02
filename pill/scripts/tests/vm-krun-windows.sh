#!/usr/bin/env bash
# Tests of pill/crates/node/vm/krun/build-windows.sh run on its own, offline,
# with stand-ins for rustc, cargo-xwin and LLVM: the path maps it gives rustc
# (std's files keep rustc's own name for them where the rust-src component is
# installed, that map after the rustup home's, which it is inside), and that
# a rustc which does not say its sysroot or commit stops it before anything
# is fetched or built. The stand-in curl writes down the flags and ends the
# run there. Then a whole run, of stand-ins that build nothing, for the last
# of its checks: no path of the xwin cache in what was built, as given or with
# its links resolved. vm-krun-windows.yml builds the real thing.
#
#   bash pill/scripts/tests/vm-krun-windows.sh
set -uo pipefail
here="$(cd "$(dirname "$0")/.." && pwd)"
script="$here/../crates/node/vm/krun/build-windows.sh"
# No folder, no tests: never a trap that removes an empty or unknown path.
tmp="$(mktemp -d "${TMPDIR:-/tmp}/pill-vm-krun-windows-test.XXXXXX")" || exit 1
[ -n "$tmp" ] || exit 1
trap 'rm -rf "$tmp"' EXIT
failed=0 passed=0
ok() { passed=$((passed + 1)); echo "ok   $1"; }
bad() { failed=$((failed + 1)); echo "FAIL $1" >&2; }
exits() { # <name> <code> <command...>
  local name="$1" want="$2" got; shift 2
  "$@" >"$tmp/out" 2>"$tmp/err"; got=$?
  if [ "$got" = "$want" ]; then ok "$name"; else bad "$name: exit $got, not $want ($(tail -n 5 "$tmp/err"))"; fi
}
says() { # <name> <file> <text>
  if grep -qF -- "$3" "$2"; then ok "$1"; else bad "$1: '$3' not in $(basename "$2"): $(tail -n 5 "$2")"; fi
}

mkdir -p "$tmp/bin" "$tmp/llvm"
cat >"$tmp/bin/rustc" <<'STUB'
#!/bin/sh
case "$*" in
  "--print sysroot") [ -z "$STUB_SYSROOT" ] || echo "$STUB_SYSROOT" ;;
  -vV) echo "rustc 1.2.3"; [ -z "$STUB_COMMIT" ] || echo "commit-hash: $STUB_COMMIT"; echo "host: x" ;;
  --version) echo "rustc 1.2.3" ;;
  *) echo "stub rustc: $*" >&2; exit 1 ;;
esac
STUB
cat >"$tmp/bin/cargo" <<'STUB'
#!/bin/sh
[ "$*" = "xwin --version" ] && { echo "cargo-xwin-xwin $STUB_XWIN"; exit 0; }
echo "stub cargo: $*" >&2; exit 1
STUB
# The first thing the script does once its flags are set.
cat >"$tmp/bin/curl" <<'STUB'
#!/bin/sh
printf '%s\n' "$CARGO_TARGET_X86_64_PC_WINDOWS_MSVC_RUSTFLAGS" >"$STUB_FLAGS"
exit 97
STUB
printf '#!/bin/sh\nexit 0\n' | tee "$tmp/bin/rustup" "$tmp/llvm/clang" "$tmp/llvm/llvm-objdump" >"$tmp/llvm/llvm-readobj"
chmod +x "$tmp"/bin/* "$tmp"/llvm/*
xwin="$(sed -n 's/^CARGO_XWIN_VERSION=//p' "$script")"

build() { # [VAR=value...]: up to the download
  rm -f "$tmp/flags"
  env -u CARGO_TARGET_X86_64_PC_WINDOWS_MSVC_RUSTFLAGS -u RUSTC_WRAPPER -u CARGO_BUILD_RUSTC_WRAPPER \
    PATH="$tmp/bin:$PATH" PILL_LLVM_BIN="$tmp/llvm" PILL_XWIN_CACHE="$tmp/xwin" PILL_BUILD_VERSION=1.2.3 \
    CARGO_HOME=/ch/ RUSTUP_HOME=/rh/ STUB_XWIN="$xwin" STUB_FLAGS="$tmp/flags" \
    STUB_SYSROOT=/rh/toolchains/t/ STUB_COMMIT=c0ffee "$@" \
    bash "$script" --out "$tmp/built"
}

exits "bash -n build-windows.sh" 0 bash -n "$script"
exits "on its own, it goes as far as the download" 97 build
says "  ... rust-src, inside the rustup home, mapped after it to rustc's own name" "$tmp/flags" \
  " --remap-path-prefix=/rh=/rustup --remap-path-prefix=/rh/toolchains/t/lib/rustlib/src/rust=/rustc/c0ffee "
exits "a sysroot outside the rustup home (a Rust of the box's own)" 97 build STUB_SYSROOT=/opt/rust
says "  ... is mapped the same" "$tmp/flags" " --remap-path-prefix=/opt/rust/lib/rustlib/src/rust=/rustc/c0ffee "

for none in STUB_SYSROOT STUB_COMMIT; do
  exits "a rustc with no ${none#STUB_} stops the build" 1 build "$none="
  says "  ... saying so" "$tmp/err" "build-windows.sh: rustc does not say its sysroot ("
  if [ -e "$tmp/flags" ]; then bad "  ... but only after the download began"; else ok "  ... before anything is fetched"; fi
done

# --- A whole run: a copy of the script's folder whose lock names a stand-in
# source, and tools that write programs with $STUB_HOLDS in the last of them.
whole="$tmp/whole"
mkdir -p "$whole/bin" "$whole/llvm" "$whole/from/libkrun/src/libkrun/src/vmm/windows" "$whole/real"
cp -R "$(dirname "$script")" "$whole/krun"
ln -s "$whole/real" "$whole/link"
real="$(cd "$whole/real" && pwd -P)"
# shellcheck source=/dev/null
echo "FULL_VERSION=$(. "$whole/krun/libkrun-windows.lock" && echo "$LIBKRUN_VERSION")" >"$whole/from/libkrun/Makefile"
echo licence >"$whole/from/libkrun/LICENSE"
echo '// nothing' >"$whole/from/libkrun/src/libkrun/src/vmm/windows/vstate.rs"
tar -czf "$whole/libkrun.tar.gz" -C "$whole/from" libkrun
if command -v sha256sum >/dev/null; then sum="$(sha256sum "$whole/libkrun.tar.gz")"; else sum="$(shasum -a 256 "$whole/libkrun.tar.gz")"; fi
echo "LIBKRUN_SHA256=${sum%% *}" >>"$whole/krun/libkrun-windows.lock"
cat >"$whole/bin/curl" <<'STUB'
#!/bin/sh
while [ "$1" != -o ]; do shift; done
cp "$STUB_TARBALL" "$2"
STUB
cat >"$whole/bin/rustc" <<'STUB'
#!/bin/sh
case "$*" in
  "--print sysroot") echo /rh/toolchains/t ;;
  -vV) echo "commit-hash: c0ffee" ;;
  --version) echo "rustc 1.2.3" ;;
  *" --test -o "*) while [ "$1" != -o ]; do shift; done
    printf '#!/bin/sh\necho "test result: ok. 1 passed"\n' >"$2"; chmod +x "$2" ;;
esac
STUB
# It makes its cache's folder, as cargo-xwin does.
cat >"$whole/bin/cargo" <<'STUB'
#!/bin/sh
[ "$*" = "xwin --version" ] && { echo "cargo-xwin-xwin $STUB_XWIN"; exit 0; }
at="$CARGO_TARGET_DIR/x86_64-pc-windows-msvc/release"
mkdir -p "$at" "$XWIN_CACHE_DIR"
for f in krun.dll krun.dll.lib pill_krunfw.dll; do echo built >"$at/$f"; done
printf 'built\0%s\0' "$STUB_HOLDS" >"$at/pill-vm-krun.exe"
STUB
cat >"$whole/llvm/llvm-readobj" <<'STUB'
#!/bin/sh
[ "$1" = --coff-imports ] || exit 0
printf 'Import {\n  Name: KERNEL32.dll\n}\nDelayImport {\n  Name: krun.dll\n}\nDelayImport {\n  Name: userenv.dll\n}\n'
STUB
cat >"$whole/llvm/llvm-objdump" <<'STUB'
#!/bin/sh
printf 'Export Table:\n 1 0x1000 krunfw_get_version\n 2 0x1000 krunfw_get_kernel\n\n'
STUB
printf '#!/bin/sh\nexit 0\n' | tee "$whole/bin/rustup" "$whole/bin/patch" >"$whole/llvm/clang"
chmod +x "$whole"/bin/* "$whole"/llvm/*
pins="$(sed -n 's/^XWIN_VERSION=/vs/p; s/^XWIN_CRT_VERSION=/-crt/p; s/^XWIN_SDK_VERSION=/-sdk/p' "$script" | tr -d '\n')"
whole_run() { # cache what-the-program-holds
  env -u RUSTC_WRAPPER -u CARGO_BUILD_RUSTC_WRAPPER PATH="$whole/bin:$PATH" PILL_LLVM_BIN="$whole/llvm" PILL_XWIN_CACHE="$1" PILL_BUILD_VERSION=1.2.3 \
    CARGO_HOME=/ch RUSTUP_HOME=/rh STUB_XWIN="$xwin" STUB_TARBALL="$whole/libkrun.tar.gz" STUB_HOLDS="$2" bash "$whole/krun/build-windows.sh" --out "$whole/built"
}
exits "a whole run, its xwin cache by a link" 0 whole_run "$whole/link" "/xwin/$pins/crt/include/vector"
exits "  ... a program that holds the cache's path as given is refused" 1 whole_run "$whole/link" "$whole/link/$pins/crt/include/vector"
says "  ... naming it" "$tmp/err" "pill-vm-krun.exe holds the build path $whole/link/$pins: its bytes"
exits "  ... and one that holds it with the link resolved, as cargo-xwin names it" 1 whole_run "$whole/link" "$real/$pins/crt/include/vector"
says "  ... naming it" "$tmp/err" "pill-vm-krun.exe holds the build path $real/$pins: its bytes"
exits "a cache given with a / at its end" 1 whole_run "$real/" "$real/$pins/crt/include/vector"
says "  ... is found by its path without" "$tmp/err" "pill-vm-krun.exe holds the build path $real/$pins: its bytes"
exits "a cache with no link in its path" 1 whole_run "$real" "$real/$pins/crt/include/vector"
if [ "$(grep -c 'holds the build path' "$tmp/err")" = 1 ]; then ok "  ... is said once"; else bad "  ... is said once: $(grep 'holds the build path' "$tmp/err")"; fi

echo "$passed passed, $failed failed"
[ "$failed" = 0 ]
