#!/usr/bin/env bash
# Gives a CI job the GitHub CLI that checks a release's SLSA provenance
# (mirror.yml's `gh attestation verify`): the official release, pinned by
# version and SHA-256, in $HOME/.local/gh and first on the later steps' PATH
# (GITHUB_PATH). A gh already on the runner is not used, and never apt's:
# Ubuntu 24.04's is 2.45, which has no `attestation verify`, and until 2.102.0
# --signer-workflow was matched as the start of a workflow's name, so another
# workflow could pass (GHSA-wjmr-j3rp-mh2g). Linux. No sudo. Safe to run again.
#
#   bash pill/scripts/ci/setup-gh.sh
#
# The sums are those of pill/plugins/integrations/github/pill-plugin.json
# (and of the release's gh_<version>_checksums.txt): bump both together,
# never below 2.102.0.
set -euo pipefail

version=2.107.0
case "$(uname -s)-$(uname -m)" in
  Linux-x86_64) on=linux_amd64; sum=3ff57ee1d323cf8ccb836f8fa4e59b9490aec0ebf596478e90f2ddd796bbb270 ;;
  Linux-aarch64 | Linux-arm64) on=linux_arm64; sum=2aa49071b5cc4665ae6f3af7d513f874fa9a648daf0aa4107f0630444ffbca1f ;;
  *) echo "setup-gh.sh: Linux x86_64 or aarch64 only, not $(uname -sm)" >&2; exit 1 ;;
esac

# Unpacked afresh each time: the sum is the archive's, not the program's.
dest="$HOME/.local/gh"
work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT
curl --proto '=https' --proto-redir '=https' --tlsv1.2 -fsSL --retry 3 -o "$work/gh.tar.gz" "https://github.com/cli/cli/releases/download/v$version/gh_${version}_$on.tar.gz"
echo "$sum  $work/gh.tar.gz" | sha256sum -c - >/dev/null 2>&1 || { echo "setup-gh.sh: SHA-256 mismatch for gh $version ($on); nothing installed" >&2; exit 1; }
tar -xzf "$work/gh.tar.gz" -C "$work" "gh_${version}_$on/bin/gh"
mkdir -p "$dest"
install -m 0755 "$work/gh_${version}_$on/bin/gh" "$dest/gh"
[ -z "${GITHUB_PATH:-}" ] || echo "$dest" >>"$GITHUB_PATH"
"$dest/gh" --version
