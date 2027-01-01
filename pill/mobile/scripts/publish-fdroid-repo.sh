#!/usr/bin/env bash
# Builds Pill's own F-Droid repository, https://fdroid.pill.dev/repo, and its landing page from a signed Pill-foss.apk,
# and with --publish uploads them to Cloudflare R2. See docs/fdroid.md.
#
#   PILL_FDROID_REPO_KEYSTORE_PASS=... \
#   scripts/publish-fdroid-repo.sh --apk build/android/Pill-foss.apk --repo-keystore /path/repo.p12 --out /tmp/site
#
#   --apk <file>                  the signed foss APK (scripts/build-android.sh --flavor foss)
#   --repo-keystore <file>        the key that signs the repository's index: never the APK's own
#   --repo-key-alias <name>       its alias (or PILL_FDROID_REPO_KEY_ALIAS; default pill-fdroid-repo)
#   --out <folder>                where the site goes: a new or empty folder
#   --expected-apk-sha256 <hex>   the SHA-256 of the certificate the APK must be signed with (or
#                                 PILL_FDROID_APK_SIGNING_SHA256). Needed with --publish
#   --existing-repo <folder>      a copy of the repository as it is now: its APKs stay, with the days they were added
#   --fastlane-dir <folder>       the store texts and pictures, a folder for each language (default fastlane/metadata/android)
#   --icon <file.png>             the repository's icon (default the en-US one there, else the web client's)
#   --repo-url <url>              default https://fdroid.pill.dev/repo
#   --container                   run fdroidserver in the pinned container: the default
#   --local-fdroid                run the `fdroid` on PATH instead; refused with --publish
#   --dry-run                     build and check the site, and upload nothing: the default
#   --publish                     then upload it to R2
#   --skip-elf-check, --skip-dex-check   for made-up APKs in tests; refused with --publish
#
# Passwords are read from the environment alone: PILL_FDROID_REPO_KEYSTORE_PASS, and PILL_FDROID_REPO_KEY_PASS when the
# key's own differs. --publish takes PILL_FDROID_R2_BUCKET (default fdroid-pill-dev), R2_ENDPOINT, AWS_ACCESS_KEY_ID and
# AWS_SECRET_ACCESS_KEY.
#
# Needs python3, Node 22.18 or newer, a JDK, the Android SDK's build tools (apksigner, aapt2, dexdump), Docker unless
# --local-fdroid, and the AWS CLI to publish. The container is F-Droid's build machine, which holds all that fdroidserver
# needs but not fdroidserver itself, so the release is fetched beside it. Both are pinned by SHA-256, and the container,
# which is given the key, has no network.
set -euo pipefail

MOBILE="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
ROOT="$(cd "$MOBILE/../.." && pwd)"
SCRIPTS="$MOBILE/scripts"

IMAGE="registry.gitlab.com/fdroid/fdroidserver:buildserver-trixie@sha256:dee12d536b891127ee984a699ce6542486f652b740f9f8ed56a9fa5b9c8a2bf2"
FDROIDSERVER=2.4.6
FDROIDSERVER_URL="https://files.pythonhosted.org/packages/58/6e/47a66cc5a6d8530e3ffe54ae75a6ea4c203c40a7226d538fbcf00c36300a/fdroidserver-2.4.6.tar.gz"
FDROIDSERVER_SHA256=7670265ee239665eb8cbaa98839e6e863aca9f2f13a41fd1c26a2cc379e22984

fail() {
  echo "publish-fdroid-repo: $*" >&2
  exit 1
}
helper() { python3 -I "$MOBILE/fdroid/repo.py" "$@"; }
sha256() { python3 -I -c 'import hashlib, sys; print(hashlib.sha256(open(sys.argv[1], "rb").read()).hexdigest())' "$1"; }

apk="" keystore="" out="" existing="" fastlane="$ROOT/fastlane/metadata/android" icon=""
alias_="${PILL_FDROID_REPO_KEY_ALIAS:-pill-fdroid-repo}"
expected="${PILL_FDROID_APK_SIGNING_SHA256:-}"
url="https://fdroid.pill.dev/repo"
publish=0 local_fdroid=0 skip_elf=0 skip_dex=0
while [[ $# -gt 0 ]]; do
  case "$1" in
    --dry-run) publish=0 ;;
    --publish) publish=1 ;;
    --local-fdroid) local_fdroid=1 ;;
    --container) local_fdroid=0 ;;
    --skip-elf-check) skip_elf=1 ;;
    --skip-dex-check) skip_dex=1 ;;
    --apk | --repo-keystore | --repo-key-alias | --out | --expected-apk-sha256 | --existing-repo | --fastlane-dir | --icon | --repo-url)
      [[ -n "${2:-}" ]] || fail "$1 needs a value"
      case "$1" in
        --apk) apk="$2" ;;
        --repo-keystore) keystore="$2" ;;
        --repo-key-alias) alias_="$2" ;;
        --out) out="$2" ;;
        --expected-apk-sha256) expected="$2" ;;
        --existing-repo) existing="$2" ;;
        --fastlane-dir) fastlane="$2" ;;
        --icon) icon="$2" ;;
        --repo-url) url="$2" ;;
      esac
      shift
      ;;
    *) fail "unknown argument: $1" ;;
  esac
  shift
done

[[ -n "$apk" && -n "$keystore" && -n "$out" ]] || fail "--apk, --repo-keystore and --out are needed"
[[ -f "$apk" ]] || fail "no such file: $apk"
[[ -f "$keystore" ]] || fail "no keystore at $keystore"
[[ -n "${PILL_FDROID_REPO_KEYSTORE_PASS:-}" ]] || fail "PILL_FDROID_REPO_KEYSTORE_PASS is not set"
[[ -z "$existing" || -d "$existing" ]] || fail "no such folder: $existing"
[[ -d "$fastlane" ]] || fail "no such folder: $fastlane"
[[ "$alias_" =~ ^[A-Za-z0-9][A-Za-z0-9._-]*$ ]] || fail "not a key alias: $alias_"
[[ "$url" =~ ^https://[a-z0-9-]+(\.[a-z0-9-]+)+(/[A-Za-z0-9-]+(\.[A-Za-z0-9-]+)*)*/repo$ ]] || fail "--repo-url must be https://.../repo, not $url"
[[ ! -e "$out" || -d "$out" ]] || fail "not a folder: $out"
[[ ! -d "$out" || -z "$(ls -A "$out")" ]] || fail "$out is not empty: name a new folder"
# As apksigner prints it. keytool and Play write it with colons and capitals.
expected="$(printf '%s' "$expected" | tr -d ':' | tr 'A-F' 'a-f')"
[[ -z "$expected" || "$expected" =~ ^[0-9a-f]{64}$ ]] || fail "--expected-apk-sha256 is not a SHA-256"
bucket="${PILL_FDROID_R2_BUCKET:-fdroid-pill-dev}"
if [[ "$publish" == 1 ]]; then
  [[ -n "$expected" ]] || fail "--publish needs --expected-apk-sha256: the certificate every published APK is signed with"
  # Whatever is on PATH would be given the key, the R2 credentials and a network.
  [[ "$local_fdroid" == 0 ]] || fail "--publish takes no --local-fdroid: the index comes from the pinned container"
  [[ "$skip_elf$skip_dex" == 00 ]] || fail "--publish takes no --skip-elf-check or --skip-dex-check"
  [[ -n "${R2_ENDPOINT:-}" && -n "${AWS_ACCESS_KEY_ID:-}" && -n "${AWS_SECRET_ACCESS_KEY:-}" ]] ||
    fail "--publish needs R2_ENDPOINT, AWS_ACCESS_KEY_ID and AWS_SECRET_ACCESS_KEY"
  [[ "$bucket" =~ ^[a-z0-9][a-z0-9-]*$ ]] || fail "not a bucket: $bucket"
fi
if [[ -z "$icon" ]]; then
  icon="$fastlane/en-US/images/icon.png"
  [[ -f "$icon" ]] || icon="$ROOT/pill/client/app/public/icon-512.png"
fi
[[ -f "$icon" ]] || fail "no such file: $icon"

# The newest build tools have it, unless it is on PATH.
SDK="${ANDROID_HOME:-${ANDROID_SDK_ROOT:-}}"
sdk_tool() {
  command -v "$1" && return
  [[ -z "$SDK" ]] || ls -1d "$SDK"/build-tools/*/"$1" 2>/dev/null | sort -V | tail -n 1
}
APKSIGNER="$(sdk_tool apksigner || true)"
AAPT2="$(sdk_tool aapt2 || true)"
[[ -n "$APKSIGNER" && -n "$AAPT2" ]] || fail "apksigner and aapt2 not found: set ANDROID_HOME to an Android SDK with build tools"
tools=(python3 node keytool jarsigner)
if [[ "$local_fdroid" == 1 ]]; then tools+=(fdroid); else tools+=(docker curl tar); fi
if [[ "$publish" == 1 ]]; then tools+=(aws); fi
for tool in "${tools[@]}"; do command -v "$tool" >/dev/null || fail "$tool not found"; done

WORK="$(mktemp -d)"
trap 'rm -rf "$WORK"' EXIT
chmod 700 "$WORK"
mkdir "$WORK/in" "$WORK/build" "$WORK/site"

# Checks one APK and adds it to apks.tsv. It reads a copy, so what is checked is what is published.
take() { # <file> <what>
  local copy report certificate version
  copy="$WORK/in/$(wc -l <"$WORK/apks.tsv" | tr -d ' ').apk"
  cp "$1" "$copy"
  report="$("$SCRIPTS/check-foss-apk.sh" "$copy")" || fail "$2 is not fit for F-Droid: $1"
  [[ "$report" == *"(signing block: "* ]] || fail "$2 is not signed: $1"
  # From Android 8, the oldest Pill runs on, whatever the APK says: a v1 signature alone does not pass.
  certificate="$("$APKSIGNER" verify --min-sdk-version 26 --print-certs "$copy" 2>"$WORK/apksigner.err")" ||
    fail "$2's signature does not verify: $1"$'\n'"$certificate"$'\n'"$(cat "$WORK/apksigner.err")"
  certificate="$(helper signer <<<"$certificate")" || fail "$2's signer was not read: $1"
  [[ -z "$expected" || "$certificate" == "$expected" ]] ||
    fail "$2 is signed with the wrong key: $1"$'\n'"  its certificate  $certificate"$'\n'"  expected         $expected"
  version="$("$AAPT2" dump badging "$copy")" || fail "aapt2 cannot read $2: $1"
  version="$(helper badging dev.pill.app <<<"$version")" || fail "$2 cannot be published: $1"
  printf '%s\t%s\t%s\t%s\t%s\n' "$copy" "${version%% *}" "${version#* }" "$(sha256 "$copy")" "$certificate" >>"$WORK/apks.tsv"
}

echo "==> Checking the APK"
: >"$WORK/apks.tsv"
take "$apk" "the APK"
IFS=$'\t' read -r new code name new_sha256 certificate <"$WORK/apks.tsv"
if [[ "$skip_elf" == 0 ]]; then "$SCRIPTS/check-elf-alignment.sh" "$new" || fail "native libraries in $apk are not 16 KB aligned"; fi
if [[ "$skip_dex" == 0 ]]; then "$SCRIPTS/check-release-dex.sh" "$new" || fail "$apk lacks classes the app needs"; fi
echo "==> dev.pill.app $name ($code), signed with $certificate"
[[ -n "$expected" ]] || echo "==> No --expected-apk-sha256: nothing says that this is the right key"

if [[ -n "$existing" ]]; then
  for old in "$existing"/*.apk; do
    [[ -f "$old" ]] || continue
    [[ "$(sha256 "$old")" == "$new_sha256" ]] || take "$old" "an APK of --existing-repo"
  done
  # Clients take only one signer for an app, so a change of key is never a new version.
  [[ "$(cut -f 5 "$WORK/apks.tsv" | sort -u | wc -l | tr -d ' ')" == 1 ]] || fail "the APKs of --existing-repo are signed with another key"
fi

echo "==> Reading the repository's key"
export PILL_FDROID_REPO_KEYSTORE_PASS
export PILL_FDROID_REPO_KEY_PASS="${PILL_FDROID_REPO_KEY_PASS:-$PILL_FDROID_REPO_KEYSTORE_PASS}"
keystore="$(cd "$(dirname "$keystore")" && pwd)/$(basename "$keystore")"
keytool -exportcert -keystore "$keystore" -alias "$alias_" -storepass:env PILL_FDROID_REPO_KEYSTORE_PASS -file "$WORK/repo.der" >"$WORK/keytool.out" 2>&1 ||
  fail "keytool cannot read $alias_ in $keystore: $(cat "$WORK/keytool.out")"
fingerprint="$(sha256 "$WORK/repo.der")"
[[ "$fingerprint" != "$certificate" ]] || fail "the repository's key is the APK's own: they must be two keys"

# The SHA-256 of the certificate a jar is signed with.
jar_signer() { # <jar> [JVM option]
  local jar="$1"
  shift
  keytool -J-Duser.language=en "$@" -printcert -jarfile "$jar" | sed -n 's/^[[:space:]]*SHA256: //p' | sort -u | tr -d ':' | tr 'A-F' 'a-f'
}

echo "==> Building the index"
config_keystore="$keystore"
[[ "$local_fdroid" == 1 ]] || config_keystore=/repo.keystore
python3 -I - "$WORK/options.json" "$url" "$config_keystore" "$alias_" "$icon" "$fastlane" "$existing" "$MOBILE/docs/dev.pill.app.yml" <<'PY'
import json, sys
keys = ("url", "keystore", "alias", "icon", "fastlane", "existing", "recipe")
json.dump(dict(zip(keys, sys.argv[2:])), open(sys.argv[1], "w"))
PY
helper prepare "$WORK/build" "$WORK/apks.tsv" "$WORK/options.json" || fail "the repository cannot be laid out"
if [[ "$local_fdroid" == 1 ]]; then
  (cd "$WORK/build" && fdroid update --pretty) || fail "fdroid update failed"
else
  curl --proto '=https' --tlsv1.2 --connect-timeout 30 --max-time 300 -fsSL --retry 3 -o "$WORK/fdroidserver.tar.gz" "$FDROIDSERVER_URL" || fail "fdroidserver $FDROIDSERVER could not be fetched"
  [[ "$(sha256 "$WORK/fdroidserver.tar.gz")" == "$FDROIDSERVER_SHA256" ]] || fail "fdroidserver $FDROIDSERVER is not the file expected (SHA-256)"
  mkdir "$WORK/fdroidserver" "$WORK/home"
  tar -xzf "$WORK/fdroidserver.tar.gz" -C "$WORK/fdroidserver" --strip-components=1
  docker run --rm --platform linux/amd64 --network none --user "$(id -u):$(id -g)" \
    --cap-drop ALL --security-opt no-new-privileges \
    --mount "type=bind,src=$WORK/fdroidserver,dst=/fdroidserver,readonly" \
    --mount "type=bind,src=$keystore,dst=/repo.keystore,readonly" \
    --mount "type=bind,src=$WORK/build,dst=/build" \
    --mount "type=bind,src=$WORK/home,dst=/home/fdroid" \
    -e HOME=/home/fdroid -e PYTHONDONTWRITEBYTECODE=1 \
    -e PILL_FDROID_REPO_KEYSTORE_PASS -e PILL_FDROID_REPO_KEY_PASS \
    -w /build "$IMAGE" python3 /fdroidserver/fdroid update --pretty || fail "fdroid update failed"
fi
# How the run went and on what machine, for F-Droid's own monitoring.
rm -rf "$WORK/build/repo/status"

echo "==> Checking the index"
helper verify "$WORK/build" "$WORK/apks.tsv" "$WORK/options.json" || fail "the index is not the one expected"
# With -strict, 4 is a good signature by a key no authority vouches for, which is what a repository's is. 0 is no proof:
# jarsigner gives it for a jar that is not signed at all. A certificate out of its dates, or soon to be, is 4 too, so its
# words are read. Soon is jarsigner's six months: keytool's own default is 90 days, and a new key has to be added by hand
# on every phone.
signed() { # <name> [JVM option]
  local jar="$WORK/build/repo/$1" name="$1" status=0
  shift
  jarsigner -J-Duser.language=en "$@" -verify -strict "$jar" >"$WORK/jarsigner.out" 2>&1 || status=$?
  [[ "$status" == 4 ]] || fail "$name's signature does not verify (jarsigner: $status)"$'\n'"$(cat "$WORK/jarsigner.out")"
  ! grep -qE 'has expired|not yet valid' "$WORK/jarsigner.out" || fail "$name is signed with a certificate that has expired or is not valid yet"
  ! grep -q 'will expire within six months' "$WORK/jarsigner.out" ||
    fail "$name is signed with a certificate that expires within six months: make the repository's key with -validity 10000 (see docs/fdroid.md)"
  grep -q 'PKIX path building failed' "$WORK/jarsigner.out" || fail "$name's certificate is not as expected"$'\n'"$(cat "$WORK/jarsigner.out")"
  [[ "$(jar_signer "$jar" "$@")" == "$fingerprint" ]] || fail "$name is not signed with $alias_"
}
signed entry.jar
# fdroidserver signs index-v1.jar with SHA-1, as the oldest clients need, and does not notice when that fails. Java takes
# such a jar for unsigned unless it is told that no algorithm is disabled.
printf '%s=\n' jdk.jar.disabledAlgorithms jdk.certpath.disabledAlgorithms jdk.security.legacyAlgorithms >"$WORK/java.security"
signed index-v1.jar "-J-Djava.security.properties=$WORK/java.security"

echo "==> Making the landing page"
mv "$WORK/build/repo" "$WORK/site/repo"
cp "$icon" "$WORK/site/icon.png"
node "$MOBILE/fdroid/render-site.mjs" "$WORK/site" "$url" "$fingerprint" "$name" "$code" "$new_sha256" || fail "the landing page was not made"
helper secrets "$WORK/site" PILL_FDROID_REPO_KEYSTORE_PASS PILL_FDROID_REPO_KEY_PASS AWS_SECRET_ACCESS_KEY || fail "a secret is in the site"
helper plan "$WORK/site" >"$WORK/plan.tsv" || fail "the site cannot be uploaded as it is"
chmod -R u=rwX,go=rX "$WORK/site"
mkdir -p "$out"
cp -R "$WORK/site/." "$out/"
echo "==> $out: $(wc -l <"$WORK/plan.tsv" | tr -d ' ') files, repository key $(tr 'a-f' 'A-F' <<<"$fingerprint")"

if [[ "$publish" == 0 ]]; then
  echo "==> Dry run: nothing uploaded"
  exit 0
fi

# As .github/workflows/mirror.yml: R2 does not take the checksums newer AWS CLIs send unasked.
export AWS_DEFAULT_REGION=auto AWS_REQUEST_CHECKSUM_CALCULATION=when_required AWS_RESPONSE_CHECKSUM_VALIDATION=when_required
r2() { aws s3 cp "$@" --endpoint-url "$R2_ENDPOINT" --only-show-errors </dev/null; }

# The bucket itself, not the CDN: only a missing file means there is no repository yet.
live() { # <path> <to>
  r2 "s3://$bucket/$1" "$2" 2>"$WORK/r2.err" && return
  grep -qE '\((404|NoSuchKey)\)' "$WORK/r2.err" || fail "could not read $1 from $bucket; nothing uploaded"$'\n'"$(cat "$WORK/r2.err")"
  return 1
}
echo "==> Reading the live repository"
if live repo/entry.jar "$WORK/live-entry.jar"; then
  # Every phone that has added the repository holds its fingerprint and takes no other key.
  [[ "$(jar_signer "$WORK/live-entry.jar")" == "$fingerprint" ]] || fail "the live repository is signed with another key; nothing uploaded"
  live repo/index-v2.json "$WORK/live-index.json" || fail "the live repository has an entry.jar and no index-v2.json; nothing uploaded"
  helper forward "$WORK/live-index.json" "$WORK/site/repo/index-v2.json" || fail "nothing uploaded"
elif live repo/index-v2.json "$WORK/live-index.json"; then
  # A repository that lost its entry.jar, or a first upload cut short: a person has to say which.
  fail "$bucket has an index-v2.json and no entry.jar; nothing uploaded (see docs/fdroid.md)"
else
  echo "==> None yet: this is the first"
fi

put() { # <phase>...
  local phase cache type path
  while IFS=$'\t' read -r phase cache type path; do
    [[ " $* " == *" $phase "* ]] || continue
    echo "    $path"
    r2 "$WORK/site/$path" "s3://$bucket/$path" --cache-control "$cache" --content-type "$type" || fail "$path was not uploaded"
  done <"$WORK/plan.tsv"
}
back() { # <path>
  r2 "s3://$bucket/$1" "$WORK/back" || fail "$1 could not be read back"
  cmp "$WORK/site/$1" "$WORK/back" || fail "$1 in $bucket is not what was uploaded"
}
echo "==> Uploading to $bucket"
# entry.jar is what a client reads first: last of the repository, once everything it leads to is there.
put 1 2 3 4
put 5
back repo/entry.jar
back repo/index-v2.json
put 6
echo "==> Published $url, dev.pill.app $name ($code)"
