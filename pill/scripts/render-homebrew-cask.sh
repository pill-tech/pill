#!/usr/bin/env bash
# Renders the Homebrew Cask for pill-tech/homebrew-tap (Casks/pill.rb) from
# pill/packaging/homebrew/pill.rb.tmpl, for one release's universal disk
# image, published with each stable release.
#
# To publish to the tap, verified (the only way a cask goes there):
#
#   pill/scripts/render-homebrew-cask.sh --dmg <Pill-v<X.Y.Z>-macos-universal.dmg>
#       --manifest <manifest.json> --sig <manifest.json.sig>
#       [--version <X.Y.Z>] [--root <root.json>] [--repo <owner/repo>]
#       [--commit <sha>] [--bundle <slsa-provenance.sigstore.json>]
#       [--deny-self-hosted-runners] [--pill-release <bin>] [--out <path>]
#
# The cask is written only once, in this order:
#   1. `pill-release verify` says the manifest is signed by the stable
#      channel's release keys (the YubiKeys; --root stands in for the root
#      built in), is in date, and names this disk image with this SHA-256
#      and size;
#   2. the release is the one asked for (--version, else the manifest's), and
#      the disk image is that version's by name;
#   3. `gh attestation verify` says <repo>'s release.yml built the disk image
#      (--repo, default pill-tech/pill) from the commit the signed manifest
#      names, which --commit, when given, must be too (it is needed for a
#      manifest that names none), and attested it on a GitHub-hosted runner
#      with --deny-self-hosted-runners. --bundle reads the attestation the
#      release carries, not GitHub's API.
# The SHA-256 in the cask is the disk image's, read before the first check:
# the signed manifest must say the same, and it must still be the same after
# the last. The cask is put in place whole, or not at all. A cask has
# no hook of its own that checks anything: Homebrew holds the download to
# this SHA-256, so what it is worth is what was checked before it was written.
# pill-release is --pill-release's, else the one on PATH; gh is on PATH.
#
# With a checksum taken on trust (tests, and a look at what it renders):
#
#   pill/scripts/render-homebrew-cask.sh --version <X.Y.Z> --sha256 <hex> [--out <path>]
#   pill/scripts/render-homebrew-cask.sh --version <X.Y.Z> --sums <SHA256SUMS> [--out <path>]
#
# --sums takes the release's SHA256SUMS and reads the line of
# Pill-v<version>-macos-universal.dmg. Neither verifies anything.
#
# Without --out the cask goes to stdout; an --out that is there already must
# be a regular file (no link, pipe or folder), checked before anything is
# verified and again before the cask is written. Exits 2 on a bad argument, 1
# when the checksum cannot be found or anything does not verify; no cask is
# written then.
set -euo pipefail
export LC_ALL=C

usage() {
  {
    echo "usage: render-homebrew-cask.sh --dmg <file> --manifest <manifest.json> --sig <manifest.json.sig> [--version <X.Y.Z>] [--root <root.json>] [--repo <owner/repo>] [--commit <sha>] [--bundle <file>] [--deny-self-hosted-runners] [--pill-release <bin>] [--out <path>]"
    echo "       render-homebrew-cask.sh --version <X.Y.Z> (--sha256 <hex> | --sums <SHA256SUMS>) [--out <path>]"
  } >&2
  exit 2
}
bad_use() { echo "render-homebrew-cask.sh: $*" >&2; exit 2; }
refuse() { echo "render-homebrew-cask.sh: $*; no cask is written" >&2; exit 1; }
# The cask is moved into place: it would replace a link or a pipe, not write
# to it.
check_out() {
  [ -n "$out" ] || return 0
  [ ! -d "$out" ] || bad_use "$out is a folder"
  if [ -e "$out" ] || [ -L "$out" ]; then
    [ -f "$out" ] && [ ! -L "$out" ] || bad_use "$out is there and is not a regular file"
  fi
}
sha256_of() {
  local said
  if command -v sha256sum >/dev/null 2>&1; then said="$(sha256sum <"$1")"; else said="$(shasum -a 256 <"$1")"; fi || return 1
  printf '%s\n' "${said%% *}"
}
here="$(cd "$(dirname "$0")" && pwd)"
template="${PILL_CASK_TEMPLATE:-$here/../packaging/homebrew/pill.rb.tmpl}"

version="" sha="" sums="" out=""
dmg="" manifest="" sig="" root="" repo="" commit="" bundle="" deny=0 pill_release=""
# The options that only a verified render has: given without --dmg, they
# would be a check nobody made.
verified_only=""
while [ "$#" -gt 0 ]; do
  case "$1" in
    --deny-self-hosted-runners) deny=1; verified_only="$1"; shift; continue ;;
    -h | --help) usage ;;
    --version | --sha256 | --sums | --out | --dmg | --manifest | --sig | --root | --repo | --commit | --bundle | --pill-release)
      [ "$#" -ge 2 ] || usage
      [ -n "$2" ] || bad_use "$1 is empty" ;;
    *) echo "render-homebrew-cask.sh: unknown argument $1" >&2; usage ;;
  esac
  case "$1" in
    --version) version="${2#v}" ;;
    --sha256) sha="$2" ;;
    --sums) sums="$2" ;;
    --out) out="$2" ;;
    --dmg) dmg="$2" ;;
    --manifest) manifest="$2"; verified_only="$1" ;;
    --sig) sig="$2"; verified_only="$1" ;;
    --root) root="$2"; verified_only="$1" ;;
    --repo) repo="$2"; verified_only="$1" ;;
    --commit) commit="$2"; verified_only="$1" ;;
    --bundle) bundle="$2"; verified_only="$1" ;;
    --pill-release) pill_release="$2"; verified_only="$1" ;;
  esac
  shift 2
done
check_out

version_re='^[0-9]+\.[0-9]+\.[0-9]+(-[0-9A-Za-z.-]+)?$'
if [ -n "$dmg" ]; then
  [ -z "$sha" ] && [ -z "$sums" ] || bad_use "--dmg is verified and hashed here: --sha256 and --sums do not go with it"
  [ -n "$manifest" ] && [ -n "$sig" ] || bad_use "--dmg needs the release's signed manifest: --manifest and --sig"
  for f in "$dmg" "$manifest" "$sig" ${root:+"$root"} ${bundle:+"$bundle"}; do
    [ -f "$f" ] && [ -r "$f" ] || bad_use "$f cannot be read"
  done
  [ -z "$version" ] || [[ "$version" =~ $version_re ]] || bad_use "$version is not a version"
  [ -z "$commit" ] || [[ "$commit" =~ ^[0-9a-f]{40}$ ]] || bad_use "--commit is the full commit (40 lowercase hex digits), not $commit"
  repo="${repo:-pill-tech/pill}"
  [[ "$repo" =~ ^[A-Za-z0-9_-][A-Za-z0-9._-]*/[A-Za-z0-9_-][A-Za-z0-9._-]*$ ]] || bad_use "$repo is not <owner>/<repo>"
  # A path of this folder is never read as an option.
  case "$dmg" in /*) ;; *) dmg="./$dmg" ;; esac
  pill_release="${pill_release:-pill-release}"
  for tool in "$pill_release" gh; do
    command -v "$tool" >/dev/null 2>&1 || refuse "$tool is needed to verify the release"
  done

  sha="$(sha256_of "$dmg")" || refuse "$dmg cannot be read"
  said="$("$pill_release" verify --channel stable ${root:+--root "$root"} --manifest "$manifest" --sig "$sig" --artifact "$dmg")" \
    || refuse "the signed manifest, or $(basename "$dmg") against it, does not verify"
  # {"channel":"stable","commit":"<hex>","manifest_seq":3,"ok":true,"sha256":"<hex>","version":"1.2.3"}
  said_of() { printf '%s\n' "$said" | sed -n 's/.*"'"$1"'" *: *"\([^"]*\)".*/\1/p'; }
  signed="$(said_of version)"
  [[ "$signed" =~ $version_re ]] || refuse "$pill_release verify named no version"
  [ -z "$version" ] || [ "$version" = "$signed" ] || refuse "the signed manifest is v$signed's, not v$version's"
  version="$signed"
  [ "$(basename "$dmg")" = "Pill-v$version-macos-universal.dmg" ] || refuse "$(basename "$dmg") is not Pill-v$version-macos-universal.dmg, the cask's disk image"
  [ "$(said_of sha256)" = "$sha" ] || refuse "the signed manifest does not say the SHA-256 of $(basename "$dmg"), $sha (or this pill-release does not: build it from this checkout)"
  signed_commit="$(said_of commit)"
  if [[ "$signed_commit" =~ ^[0-9a-f]{40}$ ]]; then
    [ -z "$commit" ] || [ "$commit" = "$signed_commit" ] || refuse "the signed manifest is of the commit $signed_commit, not $commit"
    commit="$signed_commit"
  else
    [ -n "$commit" ] || refuse "the signed manifest names no full commit: say which v$version was built from with --commit"
    echo "render-homebrew-cask.sh: the signed manifest names no full commit; its provenance is checked against --commit $commit" >&2
  fi

  provenance=(--repo "$repo" --signer-workflow "$repo/.github/workflows/release.yml" --source-digest "$commit")
  [ -z "$bundle" ] || provenance+=(--bundle "$bundle")
  [ "$deny" = 0 ] || provenance+=(--deny-self-hosted-runners)
  gh attestation verify "$dmg" "${provenance[@]}" >&2 \
    || refuse "$(basename "$dmg") has no SLSA provenance of $repo's release.yml at $commit"
  [ "$(sha256_of "$dmg")" = "$sha" ] || refuse "$(basename "$dmg") changed while it was checked"
else
  [ -z "$verified_only" ] || bad_use "$verified_only is for a verified cask: --dmg is needed"
  [ -n "$version" ] || { echo "render-homebrew-cask.sh: --version is needed" >&2; usage; }
  [[ "$version" =~ $version_re ]] || bad_use "$version is not a version"
  if [ -n "$sha" ] && [ -n "$sums" ]; then bad_use "--sha256 or --sums, not both"; fi
  if [ -n "$sums" ]; then
    [ -r "$sums" ] || bad_use "$sums cannot be read"
    # `<hex>  <name>` or `<hex> *<name>`, as sha256sum writes it.
    name="Pill-v$version-macos-universal.dmg"
    sha="$(awk -v name="$name" '{ n = $2; sub(/^\*/, "", n); if (n == name) { print $1; exit } }' "$sums")"
    [ -n "$sha" ] || { echo "render-homebrew-cask.sh: $sums has no line for $name" >&2; exit 1; }
  fi
  [ -n "$sha" ] || { echo "render-homebrew-cask.sh: --dmg, --sha256 or --sums is needed" >&2; usage; }
fi
sha="$(printf '%s' "$sha" | tr 'A-F' 'a-f')"
[[ "$sha" =~ ^[0-9a-f]{64}$ ]] || bad_use "$sha is not a SHA-256"
[ -r "$template" ] || bad_use "$template cannot be read"

rendered="$(sed -e "s/@VERSION@/$version/g" -e "s/@SHA256@/$sha/g" "$template")"
if grep -q '@[A-Z0-9_]*@' <<<"$rendered"; then
  echo "render-homebrew-cask.sh: the template has a placeholder left unfilled" >&2
  exit 1
fi
if [ -n "$out" ]; then
  # Again: verifying takes a while, and it may have changed since.
  check_out
  mkdir -p "$(dirname "$out")"
  # Whole or not at all: written beside it, then moved into place.
  new="$(mktemp "$(dirname "$out")/.pill-cask.XXXXXX")"
  trap 'rm -f "$new"' EXIT
  printf '%s\n' "$rendered" >"$new"
  chmod 644 "$new"
  mv -f "$new" "$out"
else
  printf '%s\n' "$rendered"
fi
