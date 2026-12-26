#!/usr/bin/env bash
# Puts the workflow's pinned toolchain (RUSTUP_TOOLCHAIN) in place for a CI
# job, with the components and targets it asks for, on any runner the
# workflows use:
#
#   bash pill/scripts/ci/setup-rust.sh [--own-rustup] [--component <name>]... [--target <triple>]...
#
# --own-rustup: a rustup in CARGO_HOME itself, whatever rustup the runner has,
# and only in the homes given (release.yml's rebuild jobs, whose homes must be
# apart from the first build's; and the scripts that put Rust on a box with
# none, which pill/scripts/tests/rustup-bootstrap.sh runs).
#
# - GitHub's hosted runners (macos-15, ubuntu-*-arm): rustup in the runner
#   user's home; only the toolchain is installed.
# - A Boat CI VM (runs-on: boat*): a system rustup in /usr/local/cargo whose
#   home (/usr/local/rustup, RUSTUP_HOME in /etc/environment) belongs to the
#   image's own user. When the job cannot write it, the toolchain goes into a
#   rustup home of the job's own ($HOME/.rustup), run by the same rustup.
# - A bare container (release.yml's ubuntu:22.04): no rustup at all; the
#   upstream rustup-init, pinned by version and SHA-256 below, installs it
#   into $HOME (needs curl).
# - A boat.dev job_start sandbox (job_start(sandbox: {})): a system rustup in
#   /usr/local/cargo/bin and RUSTUP_HOME=/usr/local/rustup, both the job
#   user's, with CARGO_HOME unset; the toolchain goes into /usr/local/rustup
#   and `cargo install` into $HOME/.cargo/bin.
#
# rustup is never updated here (--no-self-update): a rustup outside the
# CARGO_HOME used (the sandbox's and a Boat CI VM's, in /usr/local/cargo)
# cannot update itself there and fails the install with "rustup is not
# installed at '$HOME/.cargo'", and CI wants the same rustup each run anyway.
#
# RUSTUP_HOME and CARGO_HOME are always handed to the later steps
# (GITHUB_ENV), so build-release.sh remaps exactly the homes the build used,
# and any directory a tool lands in goes on their PATH (GITHUB_PATH). Safe
# to run again.
set -euo pipefail

toolchain="${RUSTUP_TOOLCHAIN:?setup-rust.sh: RUSTUP_TOOLCHAIN (the pinned toolchain) is not set}"
own=0
components=()
targets=()
while [ "$#" -gt 0 ]; do
  case "$1" in
    --own-rustup) own=1; shift ;;
    --component) [ "$#" -ge 2 ] || { echo "setup-rust.sh: --component needs a value" >&2; exit 2; }; components+=("$2"); shift 2 ;;
    --target) [ "$#" -ge 2 ] || { echo "setup-rust.sh: --target needs a value" >&2; exit 2; }; targets+=("$2"); shift 2 ;;
    *) echo "usage: setup-rust.sh [--own-rustup] [--component <name>]... [--target <triple>]..." >&2; exit 2 ;;
  esac
done

set_env() { # NAME VALUE: for this script and the job's later steps
  export "$1=$2"
  [ -z "${GITHUB_ENV:-}" ] || printf '%s=%s\n' "$1" "$2" >>"$GITHUB_ENV"
}
add_path() { # DIR: first on PATH, here and in the job's later steps
  export PATH="$1:$PATH"
  [ -z "${GITHUB_PATH:-}" ] || printf '%s\n' "$1" >>"$GITHUB_PATH"
}
writable() { # DIR: it, or the nearest folder above it that exists, can be written
  local d="$1"
  while [ ! -e "$d" ]; do d="$(dirname "$d")"; done
  [ -w "$d" ]
}
verify_sha256() { # SUM FILE
  if command -v sha256sum >/dev/null 2>&1; then
    echo "$1  $2" | sha256sum -c --quiet -
  else
    echo "$1  $2" | shasum -a 256 -c - >/dev/null
  fi
}

rustup_home="${RUSTUP_HOME:-$HOME/.rustup}"
cargo_home="${CARGO_HOME:-$HOME/.cargo}"
if [ "$own" = 1 ] && ! { writable "$rustup_home" && writable "$cargo_home"; }; then
  echo "setup-rust.sh: --own-rustup, and $rustup_home or $cargo_home is not this job's to write" >&2
  exit 1
fi
if ! writable "$rustup_home"; then
  echo "setup-rust.sh: $rustup_home is not this job's to write; using $HOME/.rustup"
  rustup_home="$HOME/.rustup"
fi
if ! writable "$cargo_home"; then
  echo "setup-rust.sh: $cargo_home is not this job's to write; using $HOME/.cargo"
  cargo_home="$HOME/.cargo"
fi
mkdir -p "$rustup_home" "$cargo_home/bin"
set_env RUSTUP_HOME "$rustup_home"
set_env CARGO_HOME "$cargo_home"
# `cargo install` puts its programs here (tauri-cli in release.yml).
add_path "$cargo_home/bin"

if [ "$own" = 1 ]; then have="$cargo_home/bin/rustup"; else have=rustup; fi
if ! command -v "$have" >/dev/null 2>&1; then
  command -v curl >/dev/null 2>&1 || { echo "setup-rust.sh: rustup is not installed and curl is not here to fetch it" >&2; exit 1; }
  # https://static.rust-lang.org/rustup/archive/<version>/<triple>/rustup-init.sha256
  rustup_version=1.29.4
  machine="$(uname -s)-$(uname -m)"
  # An Apple Silicon Mac says x86_64 to a shell under Rosetta; it gets its own
  # rustup all the same, as from rustup's installer. An Intel Mac has no such name.
  if [ "$machine" = Darwin-x86_64 ] && [ "$(sysctl -n hw.optional.arm64 2>/dev/null || true)" = 1 ]; then machine=Darwin-arm64; fi
  case "$machine" in
    Linux-x86_64) triple=x86_64-unknown-linux-gnu; sum=dd881cd289f588cae10e098b675fe77e2dc66cba7246a2ef2381f33a0f363c13 ;;
    Linux-aarch64 | Linux-arm64) triple=aarch64-unknown-linux-gnu; sum=62688ed6e38d7331725d3d7d6029811188350be85d74f07f6edf22929a8a9125 ;;
    Darwin-x86_64) triple=x86_64-apple-darwin; sum=f97e49b1b02ec47930267463c8f1167971e1cef8b664ef98eabb891cdd420d40 ;;
    Darwin-arm64) triple=aarch64-apple-darwin; sum=217d1f3386b158fa54c14e234bf59b060abfb955d511e2603e94ace0467796f8 ;;
    *) echo "setup-rust.sh: no pinned rustup-init for $(uname -sm): add it here" >&2; exit 1 ;;
  esac
  work="$(mktemp -d)"
  trap 'rm -rf "$work"' EXIT
  # Its own name: rustup-init goes by the name it is run as.
  init="$work/rustup-init"
  curl --proto '=https' --tlsv1.2 -fsSL --retry 3 -o "$init" "https://static.rust-lang.org/rustup/archive/$rustup_version/$triple/rustup-init"
  verify_sha256 "$sum" "$init" || { echo "setup-rust.sh: SHA-256 mismatch for rustup-init $rustup_version ($triple); nothing installed" >&2; exit 1; }
  chmod +x "$init"
  "$init" -y --profile minimal --default-toolchain none --no-modify-path
fi

args=(--profile minimal --no-self-update)
for c in ${components[@]+"${components[@]}"}; do args+=(--component "$c"); done
for t in ${targets[@]+"${targets[@]}"}; do args+=(--target "$t"); done
rustup toolchain install "$toolchain" "${args[@]}"
rustc --version
cargo --version
