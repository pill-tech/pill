#!/usr/bin/env bash
# Renders the AUR package pill-bin (PKGBUILD and .SRCINFO, for Arch Linux and
# Omarchy) from pill/packaging/aur/*.tmpl, for one stable release's two .deb
# packages (x86_64 and aarch64), published with each stable release.
#
# To publish to the AUR, verified (the only way a package goes there):
#
#   pill/scripts/render-aur-pkgbuild.sh
#       --deb-x86_64 <Pill-v<X.Y.Z>-linux-x86_64.deb>
#       --deb-aarch64 <Pill-v<X.Y.Z>-linux-aarch64.deb>
#       --manifest <manifest.json> --sig <manifest.json.sig>
#       [--version <X.Y.Z>] [--pkgrel <N>] [--root <root.json>]
#       [--repo <owner/repo>] [--commit <sha>]
#       [--bundle <slsa-provenance.sigstore.json>]
#       [--deny-self-hosted-runners] [--pill-release <bin>] --out-dir <dir>
#
# The two files are written only once, in this order:
#   1. `pill-release verify` says, for each .deb, that the manifest is signed
#      by the stable channel's release keys (the YubiKeys; --root stands in
#      for the root built in), is in date, and names this .deb with this
#      SHA-256 and size;
#   2. the release is the one asked for (--version, else the manifest's), a
#      stable one, the same for both, and each .deb is that version's and its
#      architecture's by name;
#   3. `gh attestation verify` says, for each .deb, that <repo>'s release.yml
#      built it (--repo, default pill-tech/pill) from the commit the signed
#      manifest names, which --commit, when given, must be too (it is needed
#      for a manifest that names none), and attested it on a GitHub-hosted
#      runner with --deny-self-hosted-runners. --bundle reads the attestation
#      the release carries, not GitHub's API.
# The SHA-256s in the package are the .debs', read before the first check: the
# signed manifest must say the same, and they must still be the same after the
# last. makepkg holds each download to its SHA-256 and checks nothing else, so
# what the package is worth is what was checked before it was written.
# pill-release is --pill-release's, else the one on PATH; gh is on PATH.
#
# With checksums taken on trust (tests, and a look at what it renders):
#
#   pill/scripts/render-aur-pkgbuild.sh --version <X.Y.Z> [--pkgrel <N>]
#       (--sha256-x86_64 <hex> --sha256-aarch64 <hex> | --sums <SHA256SUMS>)
#       --out-dir <dir>
#
# --sums takes the release's SHA256SUMS and reads the lines of both .debs.
# Neither verifies anything.
#
# --pkgrel (default 1) is raised when the package changes and the release does
# not. The package follows the stable channel: a pre-release is refused.
#
# --out-dir (the AUR package's Git checkout) is made when it is not there. A
# PKGBUILD or .SRCINFO there already must be a regular file (no link, pipe or
# folder), checked before anything is verified and again before either is
# written. Exits 2 on a bad argument, 1 when a checksum cannot be found or
# anything does not verify; neither file is written then.
set -euo pipefail
export LC_ALL=C

usage() {
  {
    echo "usage: render-aur-pkgbuild.sh --deb-x86_64 <file> --deb-aarch64 <file> --manifest <manifest.json> --sig <manifest.json.sig> [--version <X.Y.Z>] [--pkgrel <N>] [--root <root.json>] [--repo <owner/repo>] [--commit <sha>] [--bundle <file>] [--deny-self-hosted-runners] [--pill-release <bin>] --out-dir <dir>"
    echo "       render-aur-pkgbuild.sh --version <X.Y.Z> [--pkgrel <N>] (--sha256-x86_64 <hex> --sha256-aarch64 <hex> | --sums <SHA256SUMS>) --out-dir <dir>"
  } >&2
  exit 2
}
bad_use() { echo "render-aur-pkgbuild.sh: $*" >&2; exit 2; }
refuse() { echo "render-aur-pkgbuild.sh: $*; no package is written" >&2; exit 1; }
# Each file is moved into place: it would replace a link or a pipe, not write
# to it.
check_out() {
  local f
  if [ -e "$out_dir" ] || [ -L "$out_dir" ]; then
    [ -d "$out_dir" ] || bad_use "$out_dir is there and is not a folder"
  fi
  for f in "$out_dir/PKGBUILD" "$out_dir/.SRCINFO"; do
    if [ -e "$f" ] || [ -L "$f" ]; then
      [ -f "$f" ] && [ ! -L "$f" ] || bad_use "$f is there and is not a regular file"
    fi
  done
}
sha256_of() {
  local said
  if command -v sha256sum >/dev/null 2>&1; then said="$(sha256sum <"$1")"; else said="$(shasum -a 256 <"$1")"; fi || return 1
  printf '%s\n' "${said%% *}"
}
here="$(cd "$(dirname "$0")" && pwd)"
templates="${PILL_AUR_TEMPLATES:-$here/../packaging/aur}"

version="" pkgrel=1 sha_x86_64="" sha_aarch64="" sums="" out_dir=""
deb_x86_64="" deb_aarch64="" manifest="" sig="" root="" repo="" commit="" bundle="" deny=0 pill_release=""
# The options that only a verified render has: given without the .debs, they
# would be a check nobody made.
verified_only=""
while [ "$#" -gt 0 ]; do
  case "$1" in
    --deny-self-hosted-runners) deny=1; verified_only="$1"; shift; continue ;;
    -h | --help) usage ;;
    --version | --pkgrel | --sha256-x86_64 | --sha256-aarch64 | --sums | --out-dir | --deb-x86_64 | --deb-aarch64 | --manifest | --sig | --root | --repo | --commit | --bundle | --pill-release)
      [ "$#" -ge 2 ] || usage
      [ -n "$2" ] || bad_use "$1 is empty" ;;
    *) echo "render-aur-pkgbuild.sh: unknown argument $1" >&2; usage ;;
  esac
  case "$1" in
    --version)
      version="${2#v}"
      # `v$v` with no $v asks for a version too, not for any.
      [ -n "$version" ] || bad_use "$2 is not a stable version (X.Y.Z)" ;;
    --pkgrel) pkgrel="$2" ;;
    --sha256-x86_64) sha_x86_64="$2" ;;
    --sha256-aarch64) sha_aarch64="$2" ;;
    --sums) sums="$2" ;;
    --out-dir) out_dir="$2" ;;
    --deb-x86_64) deb_x86_64="$2" ;;
    --deb-aarch64) deb_aarch64="$2" ;;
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
[ -n "$out_dir" ] || { echo "render-aur-pkgbuild.sh: --out-dir is needed" >&2; usage; }
# A path of this folder is never read as an option.
case "$out_dir" in /*) ;; *) out_dir="./$out_dir" ;; esac
check_out

# Stable releases alone: a pkgver has no hyphen, and pill-bin has no
# pre-releases.
version_re='^[0-9]+\.[0-9]+\.[0-9]+$'
[ -z "$version" ] || [[ "$version" =~ $version_re ]] || bad_use "$version is not a stable version (X.Y.Z)"
[[ "$pkgrel" =~ ^[1-9][0-9]*$ ]] || bad_use "--pkgrel is a whole number from 1, not $pkgrel"

if [ -n "$deb_x86_64" ] || [ -n "$deb_aarch64" ]; then
  [ -n "$deb_x86_64" ] && [ -n "$deb_aarch64" ] || bad_use "the package is for both architectures: --deb-x86_64 and --deb-aarch64"
  [ -z "$sha_x86_64" ] && [ -z "$sha_aarch64" ] && [ -z "$sums" ] || bad_use "the .debs are verified and hashed here: --sha256-x86_64, --sha256-aarch64 and --sums do not go with them"
  [ -n "$manifest" ] && [ -n "$sig" ] || bad_use "the .debs need the release's signed manifest: --manifest and --sig"
  for f in "$deb_x86_64" "$deb_aarch64" "$manifest" "$sig" ${root:+"$root"} ${bundle:+"$bundle"}; do
    [ -f "$f" ] && [ -r "$f" ] || bad_use "$f cannot be read"
  done
  [ -z "$commit" ] || [[ "$commit" =~ ^[0-9a-f]{40}$ ]] || bad_use "--commit is the full commit (40 lowercase hex digits), not $commit"
  repo="${repo:-pill-tech/pill}"
  [[ "$repo" =~ ^[A-Za-z0-9_-][A-Za-z0-9._-]*/[A-Za-z0-9_-][A-Za-z0-9._-]*$ ]] || bad_use "$repo is not <owner>/<repo>"
  case "$deb_x86_64" in /*) ;; *) deb_x86_64="./$deb_x86_64" ;; esac
  case "$deb_aarch64" in /*) ;; *) deb_aarch64="./$deb_aarch64" ;; esac
  pill_release="${pill_release:-pill-release}"
  for tool in "$pill_release" gh; do
    command -v "$tool" >/dev/null 2>&1 || refuse "$tool is needed to verify the release"
  done

  sha_x86_64="$(sha256_of "$deb_x86_64")" || refuse "$deb_x86_64 cannot be read"
  sha_aarch64="$(sha256_of "$deb_aarch64")" || refuse "$deb_aarch64 cannot be read"

  # {"channel":"stable","commit":"<hex>","manifest_seq":3,"ok":true,"sha256":"<hex>","version":"1.2.3"}
  said_of() { printf '%s\n' "$said" | sed -n 's/.*"'"$1"'" *: *"\([^"]*\)".*/\1/p'; }
  # The version and commit the signed manifest names, the same for both.
  signed="" signed_commit=""
  signed_for() { # <deb> <arch> <sha256>
    local name said_version
    name="$(basename "$1")"
    said="$("$pill_release" verify --channel stable ${root:+--root "$root"} --manifest "$manifest" --sig "$sig" --artifact "$1")" \
      || refuse "the signed manifest, or $name against it, does not verify"
    [ "$(said_of channel)" = stable ] || refuse "$pill_release verify named another channel than stable"
    said_version="$(said_of version)"
    [[ "$said_version" =~ $version_re ]] || refuse "$pill_release verify named no stable version (X.Y.Z)"
    if [ -z "$signed" ]; then
      signed="$said_version"
      signed_commit="$(said_of commit)"
    fi
    [ "$said_version" = "$signed" ] && [ "$(said_of commit)" = "$signed_commit" ] || refuse "the signed manifest changed while it was checked"
    [ -z "$version" ] || [ "$version" = "$signed" ] || refuse "the signed manifest is v$signed's, not v$version's"
    [ "$name" = "Pill-v$signed-linux-$2.deb" ] || refuse "$name is not Pill-v$signed-linux-$2.deb, the package's .deb for $2"
    [ "$(said_of sha256)" = "$3" ] || refuse "the signed manifest does not say the SHA-256 of $name, $3 (or this pill-release does not: build it from this checkout)"
  }
  signed_for "$deb_x86_64" x86_64 "$sha_x86_64"
  signed_for "$deb_aarch64" aarch64 "$sha_aarch64"
  version="$signed"
  if [[ "$signed_commit" =~ ^[0-9a-f]{40}$ ]]; then
    [ -z "$commit" ] || [ "$commit" = "$signed_commit" ] || refuse "the signed manifest is of the commit $signed_commit, not $commit"
    commit="$signed_commit"
  else
    [ -n "$commit" ] || refuse "the signed manifest names no full commit: say which v$version was built from with --commit"
    echo "render-aur-pkgbuild.sh: the signed manifest names no full commit; its provenance is checked against --commit $commit" >&2
  fi

  provenance=(--repo "$repo" --signer-workflow "$repo/.github/workflows/release.yml" --source-digest "$commit")
  [ -z "$bundle" ] || provenance+=(--bundle "$bundle")
  [ "$deny" = 0 ] || provenance+=(--deny-self-hosted-runners)
  for deb in "$deb_x86_64" "$deb_aarch64"; do
    gh attestation verify "$deb" "${provenance[@]}" >&2 \
      || refuse "$(basename "$deb") has no SLSA provenance of $repo's release.yml at $commit"
  done
  [ "$(sha256_of "$deb_x86_64")" = "$sha_x86_64" ] || refuse "$(basename "$deb_x86_64") changed while it was checked"
  [ "$(sha256_of "$deb_aarch64")" = "$sha_aarch64" ] || refuse "$(basename "$deb_aarch64") changed while it was checked"
else
  [ -z "$verified_only" ] || bad_use "$verified_only is for a verified package: --deb-x86_64 and --deb-aarch64 are needed"
  [ -n "$version" ] || { echo "render-aur-pkgbuild.sh: --version is needed" >&2; usage; }
  if [ -n "$sums" ]; then
    [ -z "$sha_x86_64" ] && [ -z "$sha_aarch64" ] || bad_use "--sha256-x86_64 and --sha256-aarch64, or --sums, not both"
    [ -f "$sums" ] && [ -r "$sums" ] || bad_use "$sums cannot be read"
    # `<hex>  <name>` or `<hex> *<name>`, as sha256sum writes it.
    sum_of() { awk -v name="$1" '{ n = $2; sub(/^\*/, "", n); if (n == name) { print $1; exit } }' <"$sums"; }
    sha_x86_64="$(sum_of "Pill-v$version-linux-x86_64.deb")"
    sha_aarch64="$(sum_of "Pill-v$version-linux-aarch64.deb")"
    [ -n "$sha_x86_64" ] || refuse "$sums has no line for Pill-v$version-linux-x86_64.deb"
    [ -n "$sha_aarch64" ] || refuse "$sums has no line for Pill-v$version-linux-aarch64.deb"
  fi
  [ -n "$sha_x86_64" ] && [ -n "$sha_aarch64" ] || { echo "render-aur-pkgbuild.sh: both .debs, both --sha256-x86_64 and --sha256-aarch64, or --sums are needed" >&2; usage; }
fi
# As given: $(...) below would drop a line's end.
for sha in "$sha_x86_64" "$sha_aarch64"; do
  [[ "$sha" =~ ^[0-9A-Fa-f]{64}$ ]] || bad_use "$sha is not a SHA-256"
done
sha_x86_64="$(printf '%s' "$sha_x86_64" | tr 'A-F' 'a-f')"
sha_aarch64="$(printf '%s' "$sha_aarch64" | tr 'A-F' 'a-f')"

render() { # <template>
  sed -e "s/@VERSION@/$version/g" -e "s/@PKGREL@/$pkgrel/g" -e "s/@SHA256_X86_64@/$sha_x86_64/g" -e "s/@SHA256_AARCH64@/$sha_aarch64/g" "$1"
}
for f in "$templates/PKGBUILD.tmpl" "$templates/.SRCINFO.tmpl"; do
  [ -f "$f" ] && [ -r "$f" ] || bad_use "$f cannot be read"
done
pkgbuild="$(render "$templates/PKGBUILD.tmpl")"
srcinfo="$(render "$templates/.SRCINFO.tmpl")"
if grep -q '@[A-Z0-9_]*@' <<<"$pkgbuild$srcinfo"; then
  refuse "a template has a placeholder left unfilled"
fi

# Again: verifying takes a while, and it may have changed since.
check_out
mkdir -p "$out_dir"
# Each whole or not at all: both written beside their places, then moved.
new_pkgbuild="" new_srcinfo=""
trap 'rm -f ${new_pkgbuild:+"$new_pkgbuild"} ${new_srcinfo:+"$new_srcinfo"}' EXIT
new_pkgbuild="$(mktemp "$out_dir/.pill-aur.XXXXXX")"
new_srcinfo="$(mktemp "$out_dir/.pill-aur.XXXXXX")"
printf '%s\n' "$pkgbuild" >"$new_pkgbuild"
printf '%s\n' "$srcinfo" >"$new_srcinfo"
chmod 644 "$new_pkgbuild" "$new_srcinfo"
mv -f "$new_pkgbuild" "$out_dir/PKGBUILD"
mv -f "$new_srcinfo" "$out_dir/.SRCINFO"
