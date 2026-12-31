#!/usr/bin/env bash
# Tests of pill/crates/node/vm/krun/build-windows.sh run on its own, offline,
# with stand-ins for rustc, cargo-xwin and LLVM: the path maps it gives rustc
# (std's files keep rustc's own name for them where the rust-src component is
# installed, that map after the rustup home's, which it is inside), and that
# a rustc which does not say its sysroot or commit stops it before anything
# is fetched or built. The stand-in curl writes down the flags and ends the
# run there; vm-krun-windows.yml builds the real thing.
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

echo "$passed passed, $failed failed"
[ "$failed" = 0 ]
