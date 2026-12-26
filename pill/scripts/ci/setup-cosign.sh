#!/usr/bin/env bash
# Gives a CI job the cosign that verifies the bundled Cua Driver's Sigstore
# provenance (pill/scripts/sync-cua-driver.sh, for build-release.sh with
# PILL_CUA_SIGSTORE=require): the official release binary, pinned by version
# and SHA-256, in $HOME/.local/cosign, handed to the job's later steps as
# COSIGN (GITHUB_ENV). A cosign already on the runner is not used: what says
# a program may ship is this one, by its hash. No sudo. Safe to run again.
#
#   bash pill/scripts/ci/setup-cosign.sh
#
# The sums are those of pill/plugins/integrations/cosign/pill-plugin.json,
# whose AUDIT.md says how they were checked: bump both together.
set -euo pipefail

version=3.1.7
case "$(uname -s)-$(uname -m)" in
  Linux-x86_64) on=linux-amd64; sum=51c91de4d1a42872db0067b48518175e8cb08f6c1d53c21bdc8cb1c552f53afe ;;
  Linux-aarch64 | Linux-arm64) on=linux-arm64; sum=c84ae4e7cf6e53144927a255cc74f160d737d916332d2e78eec681ec33b90977 ;;
  Darwin-x86_64) on=darwin-amd64; sum=95e7b4de8ede9874d7e3550e80ba792341490fa6ad33b8dd704dec9fa86943b6 ;;
  Darwin-arm64) on=darwin-arm64; sum=b631fe3891235e5359c0564b789b958862b36cb16ef476954caac7e57c150522 ;;
  *) echo "setup-cosign.sh: no cosign for $(uname -sm)" >&2; exit 1 ;;
esac

verify_sha256() { # sum file
  if command -v sha256sum >/dev/null 2>&1; then
    echo "$1  $2" | sha256sum -c - >/dev/null 2>&1
  else
    echo "$1  $2" | shasum -a 256 -c - >/dev/null 2>&1
  fi
}

dest="$HOME/.local/cosign"
bin="$dest/cosign"
if ! { [ -f "$bin" ] && verify_sha256 "$sum" "$bin"; }; then
  mkdir -p "$dest"
  new="$(mktemp "$dest/.cosign.XXXXXX")"
  trap 'rm -f "$new"' EXIT
  curl --proto '=https' --proto-redir '=https' --tlsv1.2 -fsSL --retry 3 -o "$new" "https://github.com/sigstore/cosign/releases/download/v$version/cosign-$on"
  verify_sha256 "$sum" "$new" || { echo "setup-cosign.sh: SHA-256 mismatch for cosign $version ($on); nothing installed" >&2; exit 1; }
  mv -f "$new" "$bin"
fi
chmod 755 "$bin"
[ -z "${GITHUB_ENV:-}" ] || echo "COSIGN=$bin" >>"$GITHUB_ENV"
"$bin" version
