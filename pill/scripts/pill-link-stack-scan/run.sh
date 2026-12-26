#!/usr/bin/env bash
# Builds the stack scan with the versions in pill/Cargo.lock and runs it on
# this machine's CPU, then under qemu-user on the others: README.md. Linux
# only. Extra arguments go to `cargo build`.
#
#   TARGETS="x86_64-unknown-linux-musl aarch64-unknown-linux-musl" \
#     bash pill/scripts/pill-link-stack-scan/run.sh
#
# Exits 0 when every scan ran, every wipe was seen and nothing was left on the
# stack, 1 when something was left or a wipe was not seen, and 2 when a scan
# could not do its job or did not run, whatever the others found.
set -uo pipefail
cd "$(dirname "$0")" || exit 2
host="$(rustc -vV | sed -n 's/^host: //p')"
export CARGO_TARGET_AARCH64_UNKNOWN_LINUX_MUSL_LINKER="${CARGO_TARGET_AARCH64_UNKNOWN_LINUX_MUSL_LINKER:-rust-lld}"
built="${CARGO_TARGET_DIR:-target}"
worst=0

# Pill's lock, which cargo cuts down to what this crate uses. It must not add
# a version that Pill does not ship.
pins() { awk '/^name = /{ name = $3 } /^version = "/{ print name, $3 }' "$1" | sort -u; }
cp ../../Cargo.lock Cargo.lock && cargo metadata --format-version 1 >/dev/null || exit 2
strays="$(comm -13 <(pins ../../Cargo.lock) <(pins Cargo.lock) | grep -v '^"pill-link-stack-scan" ')"
[ -z "$strays" ] || { printf 'not in pill/Cargo.lock:\n%s\n' "$strays" >&2; exit 2; }

run() { # what, then the command
  echo "== $1"
  shift
  "$@"
  local code=$?
  [ "$code" -le 1 ] || code=2 # a crash too
  [ "$code" -le "$worst" ] || worst=$code
}

skip() { # what, why
  echo "== $1: NOT SCANNED, $2"
  worst=2
}

qemu() { command -v "qemu-$1-static" || command -v "qemu-$1"; }

for target in ${TARGETS:-$host}; do
  scan="$target/release/pill-link-stack-scan"
  arch="${target%%-*}"
  case "$arch" in
    x86_64 | aarch64) ;;
    *) skip "$target" "the scan knows only x86_64 and aarch64"; continue ;;
  esac
  emulator="$(qemu "$arch")"
  native=
  [ "$arch" != "${host%%-*}" ] || native=1
  [ -n "$native$emulator" ] || { skip "$target" "no qemu-$arch"; continue; }

  cargo build --locked --release --target "$target" "$@" || exit 2
  # Each scan is told which AES backend it is there for, and exits 2 on another.
  avx512=
  [ -z "$native" ] || ! grep -qw avx512f /proc/cpuinfo || ! grep -qw vaes /proc/cpuinfo || avx512=vaes512
  [ -z "$native" ] || run "$target, this CPU" "$built/$scan" $avx512
  [ "$arch$avx512" != x86_64 ] || skip "$target, AVX-512" "this CPU has none and qemu does not emulate it"
  [ -n "$emulator" ] || { skip "$target, other CPUs" "no qemu-$arch"; continue; }
  case "$arch" in
    x86_64)
      run "$target, VAES without AVX-512" "$emulator" -cpu max "$built/$scan" vaes256
      run "$target, AES-NI" "$emulator" -cpu max,vaes=off,vpclmulqdq=off "$built/$scan" aes
      run "$target, software AES" "$emulator" -cpu max,aes=off,vaes=off,pclmulqdq=off,vpclmulqdq=off "$built/$scan" software
      ;;
    aarch64)
      run "$target, AES" "$emulator" -cpu max "$built/$scan" aes
      # Cargo ignores RUSTFLAGS while CARGO_ENCODED_RUSTFLAGS is set, so this
      # build does without that one.
      env -u CARGO_ENCODED_RUSTFLAGS RUSTFLAGS="${RUSTFLAGS:-} --cfg aes_backend=\"soft\" --cfg polyval_backend=\"soft\"" \
        cargo build --locked --release --target "$target" --target-dir "$built/software-aes" "$@" || exit 2
      run "$target, software AES" "$emulator" -cpu max "$built/software-aes/$scan" software
      ;;
  esac
done
exit "$worst"
