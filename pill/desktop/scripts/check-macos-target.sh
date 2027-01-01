#!/usr/bin/env bash
# Type-checks (cargo clippy) the desktop shell's macOS code on a Linux build
# box. Nothing is linked or run: what the dependencies compile in C and
# Objective-C is left empty, as a check reads none of it.
#
#   bash pill/desktop/scripts/check-macos-target.sh
set -euo pipefail
here="$(cd "$(dirname "$0")/.." && pwd)"
target=aarch64-apple-darwin
cd "$here"
[ -f "$HOME/.cargo/env" ] && . "$HOME/.cargo/env"
rustup target add "$target" >&2
empty="$(mktemp -d)"
trap 'rm -rf "$empty"' EXIT
# A compiler, and an archiver, that write an empty file wherever they are told to.
cat > "$empty/cc" <<'CC'
#!/usr/bin/env bash
while [ $# -gt 0 ]; do
  case "$1" in -o) : > "$2"; shift ;; *.a) : > "$1" ;; esac
  shift
done
CC
chmod +x "$empty/cc"
export CC_aarch64_apple_darwin="$empty/cc" CXX_aarch64_apple_darwin="$empty/cc" AR_aarch64_apple_darwin="$empty/cc" RANLIB_aarch64_apple_darwin=true SDKROOT="$empty"
bash "$here/scripts/placeholders.sh" --target "$target"
cargo clippy --locked --all-targets --target "$target" "$@"
