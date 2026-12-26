#!/usr/bin/env bash
# The release workflow's reproducibility check, on one machine: builds this
# platform's tarballs (web app included) in this checkout, then again in a
# copy at another path with another Cargo home, and compares them byte for
# byte. For a maintainer, or a build box, before tagging.
#
#   pill/scripts/repro-check.sh [version]      (default: pill/Cargo.toml's)
#
# PILL_PACKAGE_ALLOW_MISSING=1 while some binary is not built yet.
set -euo pipefail
export LC_ALL=C
here="$(cd "$(dirname "$0")" && pwd)"
pill="$(cd "$here/.." && pwd)"
repo="$(cd "$pill/.." && pwd)"
version="${1:-$(sed -n 's/^version = "\(.*\)"$/\1/p' "$pill/Cargo.toml" | head -n 1)}"
case "$(uname -s)" in Linux) os=linux ;; Darwin) os=macos ;; *) os=windows ;; esac
SOURCE_DATE_EPOCH="${SOURCE_DATE_EPOCH:-$(git -C "$repo" log -1 --pretty=%ct)}"
export SOURCE_DATE_EPOCH

if ! command -v cargo >/dev/null 2>&1 && [ -f "$HOME/.cargo/env" ]; then . "$HOME/.cargo/env"; fi
if ! command -v cargo >/dev/null 2>&1; then
  echo "repro-check: installing rustup (no cargo on this machine)" >&2
  RUSTUP_TOOLCHAIN="$(sed -n 's/^channel = "\(.*\)"$/\1/p' "$repo/rust-toolchain.toml")" bash "$here/ci/setup-rust.sh" --own-rustup >&2
  . "$HOME/.cargo/env"
fi

work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT

# Both builds are made the same way, with Antigravity's client secret
# (PILL_HUB_GOOGLE_ANTIGRAVITY_CLIENT_SECRET) and Pill's own Telegram app
# (PILL_TELEGRAM_API_ID, PILL_TELEGRAM_API_HASH), or both without what is not
# in this environment: a check of this machine's builds needs neither.
if [ -z "${PILL_HUB_GOOGLE_ANTIGRAVITY_CLIENT_SECRET:-}" ] || [ -z "${PILL_TELEGRAM_API_ID:-}" ] || [ -z "${PILL_TELEGRAM_API_HASH:-}" ]; then
  export PILL_ALLOW_MISSING_PROVIDER_SECRETS=1
fi

app() { # <checkout>
  npm --prefix "$1/pill/client/sync" ci --ignore-scripts --no-audit --no-fund >&2
  npm --prefix "$1/pill/client/app" ci --ignore-scripts --no-audit --no-fund >&2
  npm --prefix "$1/pill/client/app" run build >&2
}

echo "repro-check: first build, in $repo" >&2
app "$repo"
bash "$pill/scripts/build-release.sh" "$version" "$os" "$pill/client/app/dist" "$work/first"

echo "repro-check: second build, in a copy at another path" >&2
mkdir -p "$work/elsewhere/source"
tar -C "$repo" --exclude='./target' --exclude='*/target' --exclude='node_modules' --exclude='*/node_modules' --exclude='./pill/client/app/dist' -cf - . | tar -C "$work/elsewhere/source" -xf -
app "$work/elsewhere/source"
CARGO_HOME="$work/cargo" bash "$work/elsewhere/source/pill/scripts/build-release.sh" "$version" "$os" "$work/elsewhere/source/pill/client/app/dist" "$work/second"

sum() { if command -v sha256sum >/dev/null 2>&1; then sha256sum "$@"; else shasum -a 256 "$@"; fi; }
(cd "$work/first/dist" && sum ./*) >"$work/first.sums"
(cd "$work/second/dist" && sum ./*) >"$work/second.sums"
cat "$work/first.sums"
if diff -u "$work/first.sums" "$work/second.sums"; then
  echo "repro-check: the same bytes"
else
  mkdir -p "$pill/target/repro-check"
  cp "$work"/first/dist/* "$pill/target/repro-check/" 2>/dev/null || true
  for f in "$work"/second/dist/*; do cp "$f" "$pill/target/repro-check/second-$(basename "$f")"; done
  echo "repro-check: the builds differ; both kept in pill/target/repro-check (diffoscope them)" >&2
  exit 1
fi
