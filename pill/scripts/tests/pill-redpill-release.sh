#!/usr/bin/env bash
# Tests of pill/scripts/pill-redpill-release, offline: stand-in pill-release,
# curl (the live channel), security (the keychain) and home-rust on
# PATH, so nothing reaches the network, R2, a sandbox or a real key. Checks
# the hard refusals (any channel but redpill, any version not
# X.Y.Z-redpill.N, a core not above pill/Cargo.toml's), the changelog checked
# before any build, the live seq and --next (a live manifest with no numeric
# seq stops it, --seq or not), the key (a given one that is not there
# refused; the keychain's checked early, read just before signing, 0600,
# never printed, gone after), the tarballs checked for pill, pill-hub and
# pill-node (a Linux one's pill-shim, pill-zoho-cliq, pill-dropbox-sign and
# pill-quickbooks too, --allow-missing or not; --allow-missing itself
# refused without --dry-run), Cua Driver in
# cua/ and the Isolated VM's helpers (all but an --allow-missing dry run;
# the no-Home-Sandbox job_start recipe never leaves them out, and the macOS
# build never inherits PILL_PACKAGE_ALLOW_MISSING) and a web app
# built as their hub's version, the mobile apps' web UI signed for no app
# older than pill/mobile/ota-compat.json's (a lower --min-native-version
# refused) and held to it before a build, packed from a checked
# tarball's web app and never taken from --dist, a dry run that signs
# a copy and uploads nothing, a publish's arguments and AWS environment (the
# R2 keys alone), no sandbox left behind by a failed build, and --include-macos: this Mac's arch alone with parallel
# codegen by default, every arch with one codegen unit for --all-arches or
# --reproducible, who signs it (ad hoc, or a Developer ID with a secure
# timestamp: --sign-macos, PILL_MACOS_SIGN_IDENTITY; never with
# --reproducible), and exactly the tarballs it meant to build (a stale macOS
# tarball of another arch in --dist refused too), the hardware's arch read
# through $SYSCTL (/usr/sbin/sysctl), never PATH's. And the release speedup:
# Linux built fast (PILL_RELEASE_MODE=fast, the libkrun cache) unless
# --reproducible, which shapes both builds; --builder home | auto (the
# Home Sandbox's warm builder, saved after a good build; auto failing
# before any build, pointing to --dist, when home is not there or will not
# make it) and --builder boat refused as retired; with --build and
# --include-macos the web app built once first and the two builds run at
# once, either one's failure (or a TERM) stopping the other and deleting
# the builder. And the Isolated VM's guest images: keyed by what they are
# made from, re-packed from the cache as the release's version when the
# key is unchanged (with --dist or --build), built on the builder when it
# is not (or --rebuild-vm-image) and kept in the cache after, taken from
# --dist when it brings them, refused with --dist when there are none, and
# none with --skip-vm-image (a dry run's, or a release's whose live one
# carries both arches' and whose guest, wire and image did not change since;
# else only with --allow-stale-vm-image; --dist's left out too); --print-job
# printing a job for each the cache lacks, whose files seed the cache when
# shipped; the cache's refused for a --commit of other inputs, and --dist's
# when an earlier cut's; built on the builder apart from the release's own
# build, whose failure keeps that build and says to build the images with
# --print-job's jobs; vm-image-release.sh's keys (the image's, and the
# kernel's alone; the same with no git), its build (the cache's image,
# else the cache's kernel and a new root, else both; each arch's newest two
# kept); with a built pill-release (PILL_RELEASE_REAL),
# a redpill manifest signed and verified for real with both vm-image and
# vm-source in it. And the Connect-Matrix gate (release-connect-gate.sh,
# stood in for): not due, nothing changes; due, --print-job prints its job and
# the ship run takes its gate.json, a --dist publish without one is refused
# before anything is done, a --build publish runs it on a VM of its own once
# the build's is saved and gone, and one that does not pass, or a gate.json of
# other bytes, signs nothing and keeps the files. And the pill-release it
# runs: this checkout's before PATH's, refused before anything is done when
# older than pill/Cargo.toml's version or not saying one; and the signed
# manifest held to the release's files, so one that leaves out the web UI or
# any other never gets to publish, dry run or not; what was built kept when
# that, sign or verify fails. Runs under macOS's
# /bin/bash 3.2 too.
#
#   bash pill/scripts/tests/pill-redpill-release.sh
set -uo pipefail
here="$(cd "$(dirname "$0")/.." && pwd)"
script="$here/pill-redpill-release"
# Normalized as the script normalizes --dist (cd && pwd): a TMPDIR with a
# trailing slash (macOS's) would otherwise give paths with //. Each step
# fails closed before the trap is set: bash 3.2's `cd ""` succeeds where it
# is, so a failed mktemp would make tmp this folder, and the trap remove it.
tmp="$(mktemp -d "${TMPDIR:-/tmp}/pill-redpill-test.XXXXXX")" || exit 1
[ -n "$tmp" ] || exit 1
tmp="$(cd "$tmp" && pwd)" || exit 1
# The page of a stand-in web app: the policy the real one gives itself, which
# pack-web-ui.py wants kept.
APP_PAGE="<!doctype html>$(grep -F '<meta http-equiv="Content-Security-Policy"' "$here/../client/app/index.html")"
export APP_PAGE
[ -n "$tmp" ] || exit 1
trap 'rm -rf "$tmp"' EXIT
failed=0 passed=0
# Lists are compared sorted, by byte: the same order in any locale.
export LC_ALL=C
# The guest images' cache is this run's alone, both arches.
unset XDG_CACHE_HOME PILL_VM_IMAGE_ARCHES
export PILL_VM_IMAGE_CACHE="$tmp/vm-cache"
vm_tool="$here/vm-image-release.sh"

ok() { passed=$((passed + 1)); echo "ok   $1"; }
bad() { failed=$((failed + 1)); echo "FAIL $1" >&2; }
check() { # <name> <command...>: passes when the command succeeds
  local name="$1"; shift
  if "$@" >"$tmp/out" 2>"$tmp/err"; then ok "$name"; else bad "$name: $(cat "$tmp/err" "$tmp/out" | tail -n 5)"; fi
}
exits() { # <name> <code> <command...>: passes when the command exits with code
  local name="$1" want="$2"; shift 2
  "$@" >"$tmp/out" 2>"$tmp/err"
  local got=$?
  if [ "$got" = "$want" ]; then ok "$name"; else bad "$name: exit $got, not $want ($(cat "$tmp/err" | tail -n 5))"; fi
}
says() { # <name> <file> <text>: passes when the file holds the text
  if grep -qF -- "$3" "$2"; then ok "$1"; else bad "$1: '$3' not in $(basename "$2"): $(tail -n 5 "$2")"; fi
}
first_before() { # <file> <line a> <line b>: both there as whole lines, a first
  awk -v a="$2" -v b="$3" '$0 == a && !ia { ia = NR } $0 == b && !ib { ib = NR } END { exit !(ia && ib && ia < ib) }' "$1"
}
holds() { # <name> <command...>: as check, leaving $tmp/out and $tmp/err as they are
  local name="$1"; shift
  if "$@" >"$tmp/hold" 2>&1; then ok "$name"; else bad "$name: $(tail -n 5 "$tmp/hold")"; fi
}
says_not() { # <name> <file> <text>
  if grep -qF -- "$3" "$2"; then bad "$1: '$3' is in $(basename "$2")"; else ok "$1"; fi
}

# ------------------------------------------------------------ stand-ins
bin="$tmp/bin"
mkdir -p "$bin" "$tmp/home"
log="$tmp/calls.log"

# sync-cua-driver.sh: --check exits FAKE_CUA_CHECK (0 current, 2 an update,
# 1 no answer); --update writes FAKE_CUA_BUMP's tag into the pin, when set.
# Exported for every run below, so no test asks GitHub.
cat >"$bin/sync-cua-driver" <<'STUB'
#!/usr/bin/env bash
echo "sync-cua-driver $*" >>"$CALLS"
case "$1" in
  --check) exit "${FAKE_CUA_CHECK:-0}" ;;
  --update) [ -z "${FAKE_CUA_BUMP:-}" ] || printf '{"tag":"%s"}\n' "$FAKE_CUA_BUMP" >"$PILL_CUA_MANIFEST"; exit "${FAKE_CUA_UPDATE:-0}" ;;
esac
exit 9
STUB
export PILL_CUA_SYNC="$bin/sync-cua-driver" PILL_CUA_MANIFEST="$tmp/cua-pin.json"
printf '{"tag":"cua-driver-rs-v0.1.0"}\n' >"$PILL_CUA_MANIFEST"

# release-connect-gate.sh: scope prints FAKE_GATE_SCOPE (skip, not due, unless
# set) or fails with none (FAKE_GATE_SCOPE=broken); stage makes the folder with
# the tarball in it; check passes a gate.json that holds `pass` and the
# tarball's own cksum.
cat >"$bin/connect-gate" <<'STUB'
#!/usr/bin/env bash
set -euo pipefail
echo "connect-gate $*" >>"$CALLS"
cmd="$1"; shift
opt() { local want="$1"; shift; while [ $# -gt 0 ]; do [ "$1" = "$want" ] && { echo "$2"; return; }; shift; done; }
tarball="$(opt --tarball "$@")"
case "$cmd" in
  scope) [ "${FAKE_GATE_SCOPE:-skip}" != broken ] || exit 1; echo "${FAKE_GATE_SCOPE:-skip}" ;;
  stage) into="$(opt --into "$@")"; mkdir -p "$into/connect-gate"; cp "$tarball" "$into/connect-gate/" ;;
  check) [ "$(cat "$(opt --receipt "$@")")" = "pass $(cksum <"$tarball")" ] || { echo "does not clear this release" >&2; exit 1; } ;;
  *) exit 9 ;;
esac
STUB
export PILL_CONNECT_GATE="$bin/connect-gate"
unset FAKE_GATE_SCOPE

# The parts of a guest image as build.sh leaves them (tiny), each named by
# its sum in the manifest: mkparts <dir> <arch> [tag].
cat >"$bin/mkparts" <<'PARTS'
#!/usr/bin/env bash
set -euo pipefail
d="$1" a="$2" tag="${3:-built}"
sha() { if command -v sha256sum >/dev/null 2>&1; then sha256sum "$1" | awk '{print $1}'; else shasum -a 256 "$1" | awk '{print $1}'; fi; }
mkdir -p "$d"
printf 'kernel %s %s' "$a" "$tag" >"$d/vmlinux"
printf 'rootfs %s %s' "$a" "$tag" >"$d/rootfs.img"
printf '{"name":"linux"}\n' >"$d/kernel-source.json"
printf '{"name":"alpine-rootfs"}\n' >"$d/rootfs-source.json"
bz=""
if [ "$a" = x86_64 ]; then
  head -c 1024 /dev/zero >"$d/bzImage"
  bz="\"bzimage_sha256\": \"$(sha "$d/bzImage")\", "
fi
printf '{"version": "2026.12.1", "kernel_sha256": "%s", %s"rootfs_sha256": "%s", "arch": "%s", "kernel_format": "raw", "cmdline": "console=hvc0"}\n' \
  "$(sha "$d/vmlinux")" "$bz" "$(sha "$d/rootfs.img")" "$a" >"$d/manifest.json"
PARTS

# The brand icon gate alone is stood in for (check-brand-icons.test.mjs tests
# it): FAKE_ICONS_RC is its exit code for this checkout, FAKE_ICONS_COMMIT_RC
# for a commit laid out with --root. The mobile bridge's guard is the real one
# (ota-compat-guard.test.mjs tests it), logged, unless FAKE_MOBILE_RC, or
# FAKE_MOBILE_COMMIT_RC for a commit laid out, is its exit code. It takes
# seconds, every run below past --print-next asks it, and this checkout is the
# same in each: once it has passed this checkout, that pass is given again,
# with what it said. A failure, and any other tree, is checked each time. Any
# other node is the real one.
real_node="$(command -v node)"
this_checkout="$(cd "$here/../.." && pwd)"
cat >"$bin/node" <<STUB
#!/usr/bin/env bash
case "\$1" in
  */check-brand-icons.mjs) ;;
  */check-mobile-ota-compat.mjs)
    echo "mobile-gate \$* secrets=\${PILL_HUB_GOOGLE_ANTIGRAVITY_CLIENT_SECRET-}\${R2_SECRET_ACCESS_KEY-}" >>"\$CALLS"
    case "\${3:-}" in */icons) rc="\${FAKE_MOBILE_COMMIT_RC:-}" ;; *) rc="\${FAKE_MOBILE_RC:-}" ;; esac
    [ -z "\$rc" ] || exit "\$rc"
    [ "\$#:\$2:\$3" = '3:--root:$this_checkout' ] || exec '$real_node' "\$@"
    if [ ! -e '$tmp/mobile-gate.passed' ]; then
      '$real_node' "\$@" >"$tmp/mobile-gate.\$\$" 2>&1 || { rc=\$?; cat "$tmp/mobile-gate.\$\$" >&2; exit "\$rc"; }
      mv "$tmp/mobile-gate.\$\$" '$tmp/mobile-gate.passed'
    fi
    cat '$tmp/mobile-gate.passed' >&2
    exit 0 ;;
  *) exec '$real_node' "\$@" ;;
esac
echo "brand-icons \$* secrets=\${PILL_HUB_GOOGLE_ANTIGRAVITY_CLIENT_SECRET-}\${R2_SECRET_ACCESS_KEY-}" >>"\$CALLS"
if [ "\${2:-}" = --root ]; then echo "brand-icons-tree \$(ls "\$3" | tr '\n' ' ')" >>"\$CALLS"; exit "\${FAKE_ICONS_COMMIT_RC:-0}"; fi
exit "\${FAKE_ICONS_RC:-0}"
STUB

cat >"$bin/pill-release" <<'EOF'
#!/usr/bin/env bash
# Stand-in pill-release: logs each call, does what the script relies on.
# --version says FAKE_PILL_RELEASE_VERSION (0.1.0), or exits with
# FAKE_PILL_RELEASE_VERSION_RC. sign names every release file in the
# manifest, as the real one does, but for: FAKE_SIGN_DROP_WEB_UI=1 and
# FAKE_SIGN_DROP_ARTIFACT=<name>, left out as an older build leaves out what
# it does not know (a line on stderr, exit 0); FAKE_SIGN_BAD_WEB_UI_SHA=1;
# FAKE_SIGN_DUP_WEB_UI=1, named twice; FAKE_SIGN_DROP_MIN_NATIVE=1. sign
# exits FAKE_SIGN_RC (0) once it has written, verify FAKE_VERIFY_RC (0).
set -euo pipefail
echo "pill-release $*" >>"$CALLS"
if [ "$*" = --version ]; then
  [ "${FAKE_PILL_RELEASE_VERSION_RC:-0}" = 0 ] || { echo "pill-release: --version needs a value" >&2; exit "$FAKE_PILL_RELEASE_VERSION_RC"; }
  echo "pill-release ${FAKE_PILL_RELEASE_VERSION:-0.1.0}"; exit 0
fi
sha() { if command -v sha256sum >/dev/null 2>&1; then sha256sum "$1" | awk '{print $1}'; else shasum -a 256 "$1" | awk '{print $1}'; fi; }
opt() { local want="$1"; shift; while [ $# -gt 0 ]; do [ "$1" = "$want" ] && { echo "$2"; return; }; shift; done; }
case "$1 ${2:-}" in
  "whats-new validate") jq -e '.schema == 1 and (.releases | type == "array")' "$3" >/dev/null || { echo "bad feed" >&2; exit 1; }; echo '{"ok":true}' ;;
  "whats-new render")
    v="$(opt --version "$@")"; v="${v#v}"
    jq -e --arg v "$v" '[.releases[].version] | index($v) != null' "$3" >/dev/null || { echo "no entry for v$v" >&2; exit 1; }
    printf '## Notes of %s\n\nSomething better.\n' "$v" ;;
  sums*)
    d="$(opt --dist "$@")"; : >"$d/SHA256SUMS.tmp"
    for f in "$d"/*; do case "$(basename "$f")" in SHA256SUMS*|manifest.json*) continue ;; esac; echo "$(sha "$f")  $(basename "$f")" >>"$d/SHA256SUMS.tmp"; done
    mv "$d/SHA256SUMS.tmp" "$d/SHA256SUMS" ;;
  sign*)
    d="$(opt --dist "$@")"; k="$(opt --key "$@")"; f="$(opt --whats-new "$@")"
    echo "keypath=$k" >>"$CALLS"
    echo "keyperm=$(ls -l "$k" | cut -c1-10)" >>"$CALLS"
    echo "keyhead=$(head -n 1 "$k")" >>"$CALLS"
    echo "dist-files=$(cd "$d" && ls -1 | tr '\n' ' ')" >>"$CALLS"
    for ui in "$d"/pill-web-ui-v*.zip; do
      [ -f "$ui" ] || continue
      echo "web-ui-in-release $(basename "$ui") $(python3 -I -c 'import sys, zipfile; z = zipfile.ZipFile(sys.argv[1]); print("files=" + ",".join(z.namelist()), "of=" + z.read("assets/i.js").decode())' "$ui")" >>"$CALLS"
    done
    for vm in "$d"/pill-vm-image-v*.tar.gz; do
      [ -f "$vm" ] || continue
      echo "vm-in-release $(basename "$vm") version=$(tar -xzOf "$vm" manifest.json | jq -r .version) files=$(tar -tzf "$vm" | sed 's#^\./##' | sort | tr '\n' ',')" >>"$CALLS"
    done
    v="${2#v}" listed=""
    for a in "$d"/*; do
      n="$(basename "$a")"
      case "$n" in
        SHA256SUMS* | manifest.json* | node-manifest.json*) continue ;;
        "pill-web-ui-v$v.zip") kind=web-ui ;;
        "pill-v$v-"*.tar.gz | "pill-v$v-"*.zip) kind=cli ;;
        "pill-desktop-v$v-"*.tar.gz | "pill-desktop-v$v-windows-"*.exe) kind=desktop ;;
        "pill-vm-image-v$v-"*.tar.gz) kind=vm-image ;;
        "pill-vm-source-v$v-"*.json) kind=vm-source ;;
        "pill-vm-gpl-sources-v$v-"*.tar) kind=vm-gpl-sources ;;
        *"-v$v-"*.dmg | *"-v$v-"*.msi | *"-v$v-"*.AppImage | *"-v$v-"*.deb | *"-v$v-"*.rpm) kind=installer ;;
        *) kind="" ;;
      esac
      if [ "$kind" = web-ui ] && [ "${FAKE_SIGN_DROP_WEB_UI:-0}" = 1 ]; then kind=""; fi
      if [ "$n" = "${FAKE_SIGN_DROP_ARTIFACT:-}" ]; then kind=""; fi
      [ -n "$kind" ] || { echo "pill-release: $n is not a release artifact of v$v; left out of the manifest" >&2; continue; }
      target="${n#*-v"$v"-}"; target="${target%%.*}"; os="${target%%-*}" arch="${target#*-}" sum="$(sha "$a")"
      if [ "$kind" = web-ui ]; then
        os=any arch=any
        [ "${FAKE_SIGN_BAD_WEB_UI_SHA:-0}" = 0 ] || sum="$(printf '%064d' 0)"
        [ "${FAKE_SIGN_DUP_WEB_UI:-0}" = 0 ] || listed="$listed$n $kind $os $arch $sum"$'\n'
      fi
      listed="$listed$n $kind $os $arch $sum"$'\n'
    done
    oldest="$(opt --min-native-version "$@")"
    [ "${FAKE_SIGN_DROP_MIN_NATIVE:-0}" = 0 ] || oldest=""
    printf '%s' "$listed" | jq -Rn --arg channel "$(opt --channel "$@")" --arg version "$v" --argjson seq "$(opt --seq "$@")" --arg oldest "$oldest" \
      '{channel: $channel, version: $version, manifest_seq: $seq}
        + (if $oldest == "" then {} else {min_native_version: $oldest} end)
        + {artifacts: [inputs | split(" ") | {name: .[0], kind: .[1], os: .[2], arch: .[3], sha256: .[4]}]}' >"$d/manifest.json"
    echo sig >"$d/manifest.json.sig"; echo sig >"$f.sig"
    exit "${FAKE_SIGN_RC:-0}" ;;
  verify*) [ "${FAKE_VERIFY_RC:-0}" = 0 ] || exit "$FAKE_VERIFY_RC"; echo '{"ok":true}' ;;
  publish*)
    echo "aws s3 cp manifest.json s3://releases-pill-dev/channels/redpill.json"
    echo "publish-env AWS_ACCESS_KEY_ID=${AWS_ACCESS_KEY_ID-unset} AWS_SESSION_TOKEN=${AWS_SESSION_TOKEN-unset} AWS_PROFILE=${AWS_PROFILE-unset} AWS_DEFAULT_REGION=${AWS_DEFAULT_REGION-unset}" >>"$CALLS"
    case " $* " in *" --dry-run "*) ;; *) echo "PUBLISHED $*" >>"$CALLS" ;; esac ;;
  *) echo "stand-in pill-release: $*" >&2; exit 2 ;;
esac
EOF

cat >"$bin/curl" <<'EOF'
#!/usr/bin/env bash
# Stand-in curl: the live channel is $FAKE_LIVE (a file), or a 404; a
# release's file (v<version>/<name>) is $FAKE_RELEASES/v<version>/<name>,
# or a 404.
echo "curl $*" >>"$CALLS"
out=""; url=""
while [ $# -gt 0 ]; do case "$1" in -o) out="$2"; shift 2 ;; -w | --max-time | -A | --user-agent) shift 2 ;; -*) shift ;; *) url="$1"; shift ;; esac; done
if [[ "$url" =~ /(v[^/]+/[^/]+)$ ]]; then
  file="${FAKE_RELEASES:-/nonexistent}/${BASH_REMATCH[1]}"
  if [ -f "$file" ]; then cp "$file" "$out"; printf 200; else echo 'not found' >"$out"; printf 404; fi
elif [ -n "${FAKE_LIVE:-}" ]; then cp "$FAKE_LIVE" "$out"; printf 200; else echo 'not found' >"$out"; printf 404; fi
EOF

cat >"$bin/security" <<'EOF'
#!/usr/bin/env bash
# Stand-in keychain: -s pill-redpill-release-key gives $FAKE_KEY, an -a
# account gives $FAKE_R2_<account>; anything else is not there (44).
# find-identity lists $FAKE_IDENTITIES' lines, as it prints identities.
echo "security $*" >>"$CALLS"
if [ "${1:-}" = find-identity ]; then
  n=0
  while IFS= read -r line; do
    [ -n "$line" ] || continue
    n=$((n + 1))
    printf '  %d) %s\n' "$n" "$line"
  done <<<"${FAKE_IDENTITIES:-}"
  printf '     %d valid identities found\n' "$n"
  exit 0
fi
acct=""; svc=""; while [ $# -gt 0 ]; do case "$1" in -a) acct="$2"; shift 2 ;; -s) svc="$2"; shift 2 ;; *) shift ;; esac; done
if [ -n "$acct" ]; then v="FAKE_R2_$acct"; [ -n "${!v:-}" ] || exit 44; printf '%s\n' "${!v}"; exit 0; fi
if [ "$svc" = pill-hub-google-antigravity-client-secret ]; then [ -n "${FAKE_AG_SECRET:-}" ] || exit 44; printf '%s\n' "$FAKE_AG_SECRET"; exit 0; fi
[ -n "${FAKE_KEY:-}" ] && [ "$svc" = pill-redpill-release-key ] || exit 44
printf '%s\n' "$FAKE_KEY"
EOF

# Stand-in home-rust: a fake VM whose files live under $FAKE_BOX. probe
# exits FAKE_HOME_PROBE (0, the host there, unless set; 1 says none is
# configured); new exits FAKE_HOME_NEW_RC or prints the id; run reads the build script's first line
# (its settings) and lays out what the real one would (the web app for step
# app, out.tar.gz for linux, vm-<arch>.tar.gz for vm), FAKE_APP_RC,
# FAKE_BUILD_RC and FAKE_VM_RC failing them and FAKE_LINUX_SLEEP holding
# the Linux build; get copies off $FAKE_BOX; save exits FAKE_SAVE_RC.
cat >"$bin/home-rust" <<'EOF'
#!/usr/bin/env bash
set -euo pipefail
me="$(basename "$0")"
echo "$me $*" >>"$CALLS"
sha() { if command -v sha256sum >/dev/null 2>&1; then sha256sum "$1" | awk '{print $1}'; else shasum -a 256 "$1" | awk '{print $1}'; fi; }
case "$1" in
  probe)
    rc="${FAKE_HOME_PROBE:-0}"; [ "$rc" = 0 ] || echo "$me: no home host is configured" >&2; exit "$rc" ;;
  new)
    [ "${FAKE_HOME_NEW_RC:-0}" = 0 ] || { echo "$me: would not make a VM" >&2; exit "$FAKE_HOME_NEW_RC"; }
    case "$*" in
      *" --name pill-redpill-gate "*)
        [ "${FAKE_GATE_NEW_RC:-0}" = 0 ] || { echo "$me: would not make a VM" >&2; exit "$FAKE_GATE_NEW_RC"; }
        # What it was sent, for its run.
        rm -rf "$FAKE_BOX/gate-tree"; cp -R "$2" "$FAKE_BOX/gate-tree"; echo hsb-gate ;;
      *) echo hsb-test1 ;;
    esac ;;
  run)
    if [ "$2" = hsb-gate ]; then
      if [ "${*:3}" = "bash scripts/ci/setup-uv.sh" ]; then exit "${FAKE_UV_RC:-0}"; fi
      [ "$3 $4 $5" = "bash scripts/release-connect-gate.sh run" ] || { echo "$me stand-in: unexpected on the gate's VM: ${*:3}" >&2; exit 99; }
      shift 5 # run hsb-gate bash scripts/release-connect-gate.sh run
      while [ $# -gt 0 ]; do case "$1" in --tarball) t="$2" ;; --out) o="$2" ;; esac; shift 2; done
      [ "${FAKE_GATE_RC:-0}" = 0 ] || { echo "new: tier2 exa:stuck-disabled" >&2; exit "$FAKE_GATE_RC"; }
      mkdir -p "$FAKE_BOX$o"
      # A gate that passed on other bytes than the release's.
      [ "${FAKE_GATE_OTHER:-0}" = 0 ] || { echo "pass 1 2" >"$FAKE_BOX$o/gate.json"; exit 0; }
      printf 'pass %s\n' "$(cksum <"$FAKE_BOX/gate-tree/pill/$t" 2>/dev/null || cksum <"$FAKE_BOX/gate-tree/${t#../}")" >"$FAKE_BOX$o/gate.json"
      exit 0
    fi
    script="$5"
    eval "$(head -n 1 <<<"$script")"
    # What the builder was handed of Antigravity's client secret.
    mkdir -p "$FAKE_BOX"; printf '%s' "${tgid:-}|${tghash:-}" >"$FAKE_BOX/tg-seen"; printf '%s' "${agsecret:-}" >"$FAKE_BOX/ag-seen"; printf '%s' "${ag_optout:-0}" >"$FAKE_BOX/ag-optout"
    # And whether it may leave out what it did not build (a dry run's alone).
    printf '%s' "${allow_missing:-0}" >"$FAKE_BOX/allow-missing"
    box="$FAKE_BOX$out"
    if [ "$step" = vm ]; then
      echo "vm-build need=[$vm_need] keys=[$vm_keys] rebuild=$vm_rebuild" >>"$CALLS"
      [ "${FAKE_VM_RC:-0}" = 0 ] || { echo "build-kernel.sh: make failed" >&2; exit "$FAKE_VM_RC"; }
      for a in $vm_need; do
        rm -rf "$box/vm-parts-$a"
        mkparts "$box/vm-parts-$a" "$a" "on-the-builder"
        [ "${FAKE_VM_BAD:-}" != "$a" ] || printf 'tampered' >"$box/vm-parts-$a/rootfs.img"
        tar -czf "$box/vm-$a.tar.gz" -C "$box/vm-parts-$a" .
        echo "$(sha "$box/vm-$a.tar.gz")  vm-$a.tar.gz" >"$box/vm-$a.tar.gz.sha256"
      done
      exit 0
    fi
    echo "leg-start linux-$step mode=$mode $(date +%s)" >>"$CALLS"
    echo "leg-sccache linux-$step ${PILL_HOME_BUILDER_SCCACHE-unset}" >>"$CALLS"
    if [ "$step" != linux ]; then
      [ "${FAKE_APP_RC:-0}" = 0 ] || exit "$FAKE_APP_RC"
      rm -rf "$box"; mkdir -p "$box/a/assets"
      printf '%s' "$APP_PAGE" >"$box/a/index.html"; printf 'x' >"$box/a/assets/i.js"
      printf '{"app_version":"%s"}\n' "${FAKE_APP_VERSION:-$app}" >"$box/a/pill-build.json"
      tar -czf "$box/app-dist.tar.gz" -C "$box/a" .
      echo "$(sha "$box/app-dist.tar.gz")  app-dist.tar.gz" >"$box/app-dist.tar.gz.sha256"
    fi
    if [ "$step" != app ]; then
      sleep "${FAKE_LINUX_SLEEP:-0}"
      [ "${FAKE_BUILD_RC:-0}" = 0 ] || { echo "cargo: error: the build broke" >&2; exit "$FAKE_BUILD_RC"; }
      top="pill-v$ver-linux-x86_64"
      rm -rf "$box/s"; mkdir -p "$box/s/$top/app" "$box/ship/dist"
      # As package.sh packs it: the programs, Cua Driver in cua/ (with its
      # licence, always) and the VM's helpers with their licence and notice
      # files, less FAKE_LINUX_MISSING's (what a build that may leave them
      # out did not build).
      mkdir -p "$box/s/$top/cua"; printf 'MIT' >"$box/s/$top/cua/LICENSE-cua-driver"
      for b in pill pill-hub pill-node pill-shim pill-zoho-cliq pill-dropbox-sign pill-quickbooks pill-printenv cua/cua-driver pill-vm-krun pill-vm-net lib/libkrun.so.1 lib/LICENSE-libkrun lib/NOTICE-libkrun LICENSES-pill-vm-net.txt; do
        case " ${FAKE_LINUX_MISSING:-} " in *" $b "*) continue ;; esac
        mkdir -p "$(dirname "$box/s/$top/$b")"; printf bin >"$box/s/$top/$b"
      done
      printf '{"app_version":"%s"}\n' "$app" >"$box/s/$top/app/pill-build.json"
      mkdir "$box/s/$top/app/assets"; printf '%s' "$APP_PAGE" >"$box/s/$top/app/index.html"; printf 'x' >"$box/s/$top/app/assets/i.js"
      mkdir "$box/s/$top/app/licenses"; printf 'OFL' >"$box/s/$top/app/licenses/OFL.txt"
      tar -czf "$box/ship/dist/$top.tar.gz" -C "$box/s" "$top"
      mkdir -p "$box/ship/app-dist"; printf '{"app_version":"%s"}\n' "$app" >"$box/ship/app-dist/pill-build.json"
      tar -czf "$box/out.tar.gz" -C "$box/ship" .
      echo "$(sha "$box/out.tar.gz")  out.tar.gz" >"$box/out.tar.gz.sha256"
      echo "building linux" >&2
    fi
    echo "leg-end linux-$step $(date +%s)" >>"$CALLS" ;;
  get) cp "$FAKE_BOX$3" "$4" ;;
  save)
    echo "save-start $(date +%s)" >>"$CALLS"
    sleep "${FAKE_SAVE_SLEEP:-0}"
    echo "save-end $(date +%s)" >>"$CALLS"
    exit "${FAKE_SAVE_RC:-0}" ;;
  delete) ;;
esac
EOF

cat >"$bin/aws" <<'EOF'
#!/usr/bin/env bash
echo "aws $*" >>"$CALLS"
EOF

# gh, for the harness smoke gate: `run list`, a run's artifact list and an
# artifact's zip alone (any other call fails loudly, exit 99). run list prints FAKE_GH_RUNS (a file)
# when set, else one passing run on the --commit asked for (FAKE_GH_LIST_RC
# fails it). The artifact list is FAKE_GH_ARTIFACTS (a file) when set, else
# one page with one artifact, 9000 + the run's id (FAKE_GH_ARTIFACTS_RC fails
# it). An artifact's zip is FAKE_GH_ZIPS/<its id>.zip when that folder is set,
# else FAKE_GH_REPORT_DIR (a folder) zipped when set, else a passing report
# for the commit last listed: its pins (and their sha256) read from
# PILL_HARNESS_SMOKE_GIT (else this checkout) at that commit, every harness
# passing; FAKE_GH_DOWNLOAD_RC fails it.
cat >"$bin/gh" <<'STUB'
#!/usr/bin/env bash
set -euo pipefail
echo "gh $*" >>"$CALLS"
state="${FAKE_GH_STATE:-${TMPDIR:-/tmp}/fake-gh-commit}"
sha() { if command -v sha256sum >/dev/null 2>&1; then sha256sum "$1" | awk '{print $1}'; else shasum -a 256 "$1" | awk '{print $1}'; fi; }
opt() { local want="$1"; shift; while [ $# -gt 0 ]; do [ "$1" = "$want" ] && { echo "$2"; return; }; shift; done; }
case "${1:-} ${2:-}" in
  "run list")
    [ "${FAKE_GH_LIST_RC:-0}" = 0 ] || { echo "gh: HTTP 401: Bad credentials" >&2; exit "$FAKE_GH_LIST_RC"; }
    c="$(opt --commit "$@")"
    [ "$(opt --workflow "$@")" = harness-smoke.yml ] || { echo "gh stand-in: unexpected workflow $*" >&2; exit 99; }
    printf '%s' "$c" >"$state"
    if [ -n "${FAKE_GH_RUNS:-}" ]; then cat "$FAKE_GH_RUNS"; exit 0; fi
    printf '[{"databaseId":101,"headSha":"%s","status":"completed","conclusion":"success","event":"push","url":"https://github.com/pill-tech/pill/actions/runs/101"}]\n' "$c"
    ;;
  "api --paginate")
    [[ "$#" = 4 && "$3" = --slurp && "$4" =~ ^repos/pill-tech/pill/actions/runs/([0-9]+)/artifacts\?name=harness-smoke-report\&per_page=100$ ]] \
      || { echo "gh stand-in: unexpected call: gh $*" >&2; exit 99; }
    [ "${FAKE_GH_ARTIFACTS_RC:-0}" = 0 ] || { echo "gh: HTTP 502: Bad Gateway" >&2; exit "$FAKE_GH_ARTIFACTS_RC"; }
    if [ -n "${FAKE_GH_ARTIFACTS:-}" ]; then cat "$FAKE_GH_ARTIFACTS"; exit 0; fi
    printf '[{"total_count":1,"artifacts":[{"id":%s,"name":"harness-smoke-report","expired":false,"created_at":"2027-01-02T10:00:00Z","updated_at":"2027-01-02T10:00:00Z"}]}]\n' "$((9000 + BASH_REMATCH[1]))"
    ;;
  "api repos/"*)
    [[ "$#" = 2 && "$2" =~ ^repos/pill-tech/pill/actions/artifacts/([0-9]+)/zip$ ]] || { echo "gh stand-in: unexpected call: gh $*" >&2; exit 99; }
    [ "${FAKE_GH_DOWNLOAD_RC:-0}" = 0 ] || { echo "gh: HTTP 410: Artifact has expired" >&2; exit "$FAKE_GH_DOWNLOAD_RC"; }
    if [ -n "${FAKE_GH_ZIPS:-}" ]; then cat "$FAKE_GH_ZIPS/${BASH_REMATCH[1]}.zip"; exit 0; fi
    d="$(mktemp -d "${TMPDIR:-/tmp}/fake-gh-report.XXXXXX")"
    trap 'rm -rf "$d"' EXIT
    mkdir "$d/report"
    if [ -n "${FAKE_GH_REPORT_DIR:-}" ]; then cp "$FAKE_GH_REPORT_DIR"/* "$d/report/"
    else
      c="$(cat "$state")"
      git -C "${PILL_HARNESS_SMOKE_GIT:-$FAKE_GH_REPO}" show "$c:pill/packaging/harness-pins.json" >"$d/pins.json"
      jq --arg c "$c" --arg s "$(sha "$d/pins.json")" \
        '{schema: 1, commit: $c, mode: "pinned", pins_sha256: $s, contracts: "pass", overall_status: "pass", harnesses: (.harnesses | map_values({status: "pass"}))}' "$d/pins.json" >"$d/report/report.json"
      printf '| harness | status |\n| --- | --- |\n| fake | pass |\n' >"$d/report/pass-table.md"
    fi
    python3 -I -c 'import shutil, sys; shutil.make_archive(sys.argv[1], "zip", sys.argv[2])' "$d/artifact" "$d/report"
    cat "$d/artifact.zip"
    ;;
  *) echo "gh stand-in: unexpected call: gh $*" >&2; exit 99 ;;
esac
STUB
export GH="$bin/gh" FAKE_GH_REPO="$here/../.." FAKE_GH_STATE="$tmp/fake-gh-commit" PILL_HARNESS_SMOKE_DIR="$tmp/smoke-tables"
chmod +x "$bin"/*
cargo="$tmp/Cargo.toml"
printf '[workspace]\nmembers = []\n\n[workspace.package]\nversion = "0.1.0"\nedition = "2021"\n' >"$cargo"
# Every run reads this stand-in, never the real pill/Cargo.toml, so a
# version bump there leaves the hardcoded 0.1.1-redpill.N runs valid.
export PILL_REDPILL_CARGO_TOML="$cargo"
# Unset, pill/Cargo.toml of the checkout the script is in (<checkout>/pill/scripts/..).
mkdir -p "$tmp/checkout/pill/scripts"; cp "$script" "$tmp/checkout/pill/scripts/pill-redpill-release"
cargo_toml_of() { env -u PILL_REDPILL_CARGO_TOML bash -c '. "$1"; printf "%s" "$cargo_toml"' _ "$1"; }
holds "PILL_REDPILL_CARGO_TOML unset: <checkout>/pill/Cargo.toml" test "$(cargo_toml_of "$tmp/checkout/pill/scripts/pill-redpill-release")" = "$tmp/checkout/pill/Cargo.toml"
holds "  ... this checkout's own" test "$(cargo_toml_of "$script")" = "$(cd "$here/../.." && pwd)/pill/Cargo.toml"
holds "  ... set, it wins" test "$(PILL_REDPILL_CARGO_TOML="$cargo" bash -c '. "$1"; printf "%s" "$cargo_toml"' _ "$tmp/checkout/pill/scripts/pill-redpill-release")" = "$cargo"

# A run of the script with only the stand-ins: its own HOME (no real
# ~/.ssh key), no inherited R2 keys or key path.
run() {
  env -u PILL_REDPILL_KEY -u R2_ACCESS_KEY_ID -u R2_SECRET_ACCESS_KEY -u R2_ENDPOINT -u AWS_ACCESS_KEY_ID -u AWS_SECRET_ACCESS_KEY \
    -u PILL_RELEASES_BASE -u PILL_RELEASE_BIN \
    -u PILL_REDPILL_BUILDER -u PILL_MACOS_SIGN_TIMESTAMP \
    HOME="$tmp/home" PATH="$bin:$PATH" CALLS="$log" PILL_HOME_RUST="$bin/home-rust" \
    FAKE_BOX="$tmp/box" PILL_REDPILL_CARGO_TOML="$cargo" \
    bash "$script" --pill-release "$bin/pill-release" "$@"
}

# Antigravity's client secret, which every build of pill-hub is handed: a
# canary here (one test below takes it away).
AG=ag-client-secret-canary-0f9e2d
export PILL_HUB_GOOGLE_ANTIGRAVITY_CLIENT_SECRET="$AG"
# Pill's own Telegram app, which every build of pill-node is handed: each test
# that builds a release gives it; none is taken from whoever runs this.
unset TELEGRAM_APP_CREDS_IN TG_API_ID_IN TG_API_HASH_IN PILL_TELEGRAM_API_ID PILL_TELEGRAM_API_HASH
TG_ID=7654321 TG_HASH=fedcba9876543210fedcba9876543210
TG_JSON="{\"v\":1,\"kind\":\"custom\",\"fields\":{\"api_id\":\"$TG_ID\",\"api_hash\":\"$TG_HASH\"}}"

feed="$tmp/redpill.json"
cat >"$feed" <<'EOF'
{"schema":1,"channel":"redpill","releases":[
  {"version":"0.1.1-redpill.2","title":"Two","summary":"s","released_at":"2026-12-09","highlights":[],"sections":[]},
  {"version":"0.1.1-redpill.1","title":"One","summary":"s","released_at":"2026-12-08","highlights":[],"sections":[]}
]}
EOF
printf '{"schema":1,"channel":"stable","releases":[{"version":"0.1.1-redpill.2"}]}\n' >"$tmp/stable.json"
printf '{"schema":1,"channel":"redpill","releases":[' >"$tmp/broken.json"
live1="$tmp/live1.json"
printf '{"channel":"redpill","version":"0.1.1-redpill.1","manifest_seq":7}\n' >"$live1"
live2="$tmp/live2.json"
printf '{"channel":"redpill","version":"0.1.1-redpill.2","manifest_seq":9}\n' >"$live2"
key="$tmp/rp-key"
printf -- '-----BEGIN OPENSSH PRIVATE KEY-----\nTESTKEYBODY\n-----END OPENSSH PRIVATE KEY-----\n' >"$key"
chmod 0600 "$key"
# A release tarball as package.sh lays it out: <top>/pill, pill-hub,
# pill-node (less <missing>), and app/pill-build.json built as <app>.
# A Linux one carries pill-shim, pill-zoho-cliq, pill-dropbox-sign and
# pill-quickbooks too, a macOS one
# PillNode.app (less <missing> PillNode.app, or one of its files), its
# programs 0755 as package.sh packs them, the rest 0644; a <missing> of
# mode0644:<file in Contents> packs that one 0644. Each carries Cua Driver in cua/ (its
# licence always there, cua-driver less <missing>) and
# the Isolated VM's helpers of its target with their licence and notice
# files (pill/scripts/package.sh's, less <missing>).
mkdist() { # dir version os-arch app [missing]
  local top="pill-v$2-$3" f b
  local -a bs=(pill pill-hub pill-node pill-gateway)
  rm -rf "$tmp/stage"
  mkdir -p "$tmp/stage/$top/app" "$tmp/stage/$top/cua" "$1"
  printf 'MIT' >"$tmp/stage/$top/cua/LICENSE-cua-driver"
  case "$3" in
    linux-*) bs+=(pill-shim pill-zoho-cliq pill-dropbox-sign pill-quickbooks pill-printenv cua/cua-driver pill-vm-krun pill-vm-net lib/libkrun.so.1 lib/LICENSE-libkrun lib/NOTICE-libkrun LICENSES-pill-vm-net.txt) ;;
    macos-aarch64 | macos-universal) bs+=(cua/cua-driver pill-vm-krun pill-vm-darwin pill-vm-net lib/libkrun.1.dylib lib/LICENSE-libkrun lib/NOTICE-libkrun LICENSES-pill-vm-net.txt) ;;
    macos-x86_64) bs+=(cua/cua-driver pill-vm-darwin pill-vm-net LICENSES-pill-vm-net.txt) ;;
  esac
  for b in "${bs[@]}"; do
    [ "$b" != "${5:-}" ] || continue
    mkdir -p "$(dirname "$tmp/stage/$top/$b")"
    printf 'bin' >"$tmp/stage/$top/$b"
  done
  case "$3" in macos-*)
    if [ "${5:-}" != PillNode.app ]; then
      for f in Info.plist Resources/LICENSE-cua-driver MacOS/pill-node MacOS/pill-zoho-cliq MacOS/pill-dropbox-sign MacOS/pill-quickbooks MacOS/pill-printenv Helpers/cua-driver Frameworks/libkrun.1.dylib Frameworks/README; do
        [ "$f" != "${5:-}" ] || continue
        # libkrun runs on Apple silicon alone: an Intel app has none.
        case "$3 $f" in "macos-x86_64 Frameworks/libkrun.1.dylib") continue ;; esac
        mkdir -p "$(dirname "$tmp/stage/$top/PillNode.app/Contents/$f")"
        printf 'x' >"$tmp/stage/$top/PillNode.app/Contents/$f"
        case "$f" in MacOS/* | Helpers/* | *.dylib) chmod 0755 "$tmp/stage/$top/PillNode.app/Contents/$f" ;; *) chmod 0644 "$tmp/stage/$top/PillNode.app/Contents/$f" ;; esac
        [ "mode0644:$f" != "${5:-}" ] || chmod 0644 "$tmp/stage/$top/PillNode.app/Contents/$f"
      done
    fi ;;
  esac
  printf '%s' "$APP_PAGE" >"$tmp/stage/$top/app/index.html"
  # Its web app says which tarball it is of; less <missing>, too.
  if [ "${5:-}" != app/assets ]; then mkdir "$tmp/stage/$top/app/assets"; printf '%s' "$3" >"$tmp/stage/$top/app/assets/i.js"; fi
  if [ "${5:-}" != app/licenses ]; then mkdir "$tmp/stage/$top/app/licenses"; printf 'OFL' >"$tmp/stage/$top/app/licenses/OFL.txt"; fi
  printf '{"commit":null,"dirty":null,"app_version":"%s"}\n' "$4" >"$tmp/stage/$top/app/pill-build.json"
  tar -czf "$1/$top.tar.gz" -C "$tmp/stage" "$top"
}
dist="$tmp/dist"
mkdist "$dist" 0.1.1-redpill.2 linux-x86_64 0.1.1-redpill.2
printf 'stale' >"$dist/manifest.json"
# The guest images of this checkout in the cache, as an earlier release
# built them: every release below re-packs them unless it says otherwise.
repo_root="$(cd "$here/../.." && pwd)"
kx="$(bash "$vm_tool" key "$repo_root" x86_64)"
ka="$(bash "$vm_tool" key "$repo_root" aarch64)"
kkx="$(bash "$vm_tool" kernel-key "$repo_root" x86_64)"
kka="$(bash "$vm_tool" kernel-key "$repo_root" aarch64)"
"$bin/mkparts" "$PILL_VM_IMAGE_CACHE/x86_64-$kx" x86_64 cached
"$bin/mkparts" "$PILL_VM_IMAGE_CACHE/aarch64-$ka" aarch64 cached
sha_of() { if command -v sha256sum >/dev/null 2>&1; then sha256sum "$1" | awk '{print $1}'; else shasum -a 256 "$1" | awk '{print $1}'; fi; }

# ---------------------------------------------------------------- syntax
check "bash -n pill-redpill-release" bash -n "$script"
check "pill-redpill-release is executable" test -x "$script"
check "--help" bash "$script" --help

# ------------------------------------------------------- the hard refusals
exits "no arguments" 2 run
exits "an unknown flag" 2 run --version 0.1.1-redpill.2 --sparkle
exits "--channel stable is refused" 2 run --channel stable --version 0.1.1-redpill.2 --changelog "$feed" --dry-run
says "  ... saying redpill alone" "$tmp/err" "redpill channel alone"
exits "--channel Redpill (case) is refused" 2 run --channel Redpill --version 0.1.1-redpill.2 --changelog "$feed" --dry-run
for v in 0.1.1 0.1.1-redpill.0 0.1.1-redpill.01 0.1.1-redpill 0.1.1-rc.1 0.1-redpill.1 0.1.1-redpill.1+abc 0.1.1-REDPILL.1 "0.1.1-redpill.1 "; do
  exits "--version '$v' is refused" 2 run --version "$v" --changelog "$feed" --dry-run
done
exits "--version and --next" 2 run --version 0.1.1-redpill.2 --next --changelog "$feed" --dry-run
exits "--seq 0" 2 run --version 0.1.1-redpill.2 --seq 0 --changelog "$feed" --dry-run
exits "--seq not a number" 2 run --version 0.1.1-redpill.2 --seq x --changelog "$feed" --dry-run
exits "--dist and --build" 2 run --version 0.1.1-redpill.2 --dist "$dist" --build --changelog "$feed" --dry-run
exits "a missing changelog" 2 run --version 0.1.1-redpill.2 --changelog "$tmp/none.json" --dry-run
exits "a webhook-ish base (not http)" 2 run --version 0.1.1-redpill.2 --changelog "$feed" --releases-base "ftp://x" --dry-run
exits "a plain-http base is refused" 2 run --version 0.1.1-redpill.2 --changelog "$feed" --releases-base "http://releases.pill.dev" --dry-run
exits "--github-release is gone (R2 alone)" 2 run --version 0.1.1-redpill.2 --changelog "$feed" --github-release --dry-run
printf '{"schema":1,"channel":"redpill","releases":[{"version":"0.1.0-redpill.3","title":"t","summary":"s","released_at":"2026-12-09","highlights":[],"sections":[]}]}\n' >"$tmp/below.json"
: >"$log"
exits "a version not above Cargo.toml's (0.1.0-redpill.1 < 0.1.0)" 1 run --version 0.1.0-redpill.1 --changelog "$tmp/below.json" --dry-run
says "  ... saying nodes would never take it" "$tmp/err" "nodes would never take it; use 0.1.1-redpill.N"
check "  ... before the changelog or the live channel" sh -c "! grep -Eq '^(curl|pill-release)' '$log'"
exits "--next to a version not above Cargo.toml's" 1 run --print-next --changelog "$tmp/below.json"
says "  ... refused too" "$tmp/err" "is not above 0.1.0"
printf '[workspace.package]\nversion = "0.1.1"\n' >"$tmp/Cargo-011.toml"
exits "0.1.1-redpill.2 against a 0.1.1 Cargo.toml" 1 env PILL_REDPILL_CARGO_TOML="$tmp/Cargo-011.toml" HOME="$tmp/home" PATH="$bin:$PATH" CALLS="$log" \
  bash "$script" --pill-release "$bin/pill-release" --version 0.1.1-redpill.2 --changelog "$feed" --dry-run
check "core_cmp: 0.10.0 above 0.9.9" bash -c ". '$script'; [ \"\$(core_cmp 0.10.0 0.9.9)\" = 1 ]"
check "core_cmp: a pre-release's core is its release's" bash -c ". '$script'; [ \"\$(core_cmp 0.1.0-redpill.4 0.1.0)\" = 0 ]"
check "cargo_version reads [workspace.package]" bash -c ". '$script'; [ \"\$(cargo_version '$cargo')\" = 0.1.0 ]"
: >"$log"
exits "nothing ran for a refusal" 2 run --channel stable --version 0.1.1-redpill.2 --changelog "$feed" --dry-run
check "  ... no call at all" test ! -s "$log"

# --------------------------------------------- the changelog, fail-fast
: >"$log"
exits "a stable changelog is refused" 1 run --version 0.1.1-redpill.2 --changelog "$tmp/stable.json" --key "$key"
check "  ... before any build or curl" sh -c "! grep -Eq '^(home-rust|curl|pill-release sign)' '$log'"
: >"$log"
exits "a changelog that does not validate" 1 run --version 0.1.1-redpill.2 --changelog "$tmp/broken.json" --key "$key"
check "  ... before any build" sh -c "! grep -Eq '^home-rust' '$log'"
: >"$log"
exits "a version with no entry fails closed" 1 env R2_ACCESS_KEY_ID=a R2_SECRET_ACCESS_KEY=b R2_ENDPOINT=https://r2.test \
  HOME="$tmp/home" PATH="$bin:$PATH" CALLS="$log" PILL_HOME_RUST="$bin/home-rust" FAKE_BOX="$tmp/box" \
  bash "$script" --pill-release "$bin/pill-release" --version 0.1.1-redpill.3 --changelog "$feed" --key "$key" --allow-dirty
says "  ... saying to write it first" "$tmp/err" "has no entry for v0.1.1-redpill.3"
check "  ... before any build" sh -c "! grep -Eq '^home-rust' '$log'"

# ------------------------------------------------- live seq and --next
exits "--print-next with no live release: the newest entry" 0 run --print-next --changelog "$feed"
says "  ... is 0.1.1-redpill.2" "$tmp/out" "0.1.1-redpill.2"
exits "--print-next past live .1" 0 env FAKE_LIVE="$live1" HOME="$tmp/home" PATH="$bin:$PATH" CALLS="$log" \
  bash "$script" --pill-release "$bin/pill-release" --print-next --changelog "$feed"
says "  ... is 0.1.1-redpill.2" "$tmp/out" "0.1.1-redpill.2"
# The releases site's analytics count the publisher's own reads as internal by
# this user agent, never as downloads or update checks.
says "  ... the live channel read as pill-ci/1" "$log" "curl -sS -A pill-ci/1 --max-time 20 -o "
holds "  ... every read of the site as pill-ci/1" sh -c "grep '^curl ' '$log' >'$tmp/curls' && ! grep -v ' -A pill-ci/1 ' '$tmp/curls'"
exits "--next when live is the newest entry fails closed" 1 env FAKE_LIVE="$live2" HOME="$tmp/home" PATH="$bin:$PATH" CALLS="$log" \
  bash "$script" --pill-release "$bin/pill-release" --next --changelog "$feed" --key "$key" --dry-run
says "  ... saying to write the next one" "$tmp/err" "write the next one's What's New first"
exits "a version at the live one is refused" 1 env FAKE_LIVE="$live2" HOME="$tmp/home" PATH="$bin:$PATH" CALLS="$log" \
  bash "$script" --pill-release "$bin/pill-release" --version 0.1.1-redpill.2 --changelog "$feed" --key "$key" --dry-run
exits "a version below the live one is refused" 1 env FAKE_LIVE="$live2" HOME="$tmp/home" PATH="$bin:$PATH" CALLS="$log" \
  bash "$script" --pill-release "$bin/pill-release" --version 0.1.1-redpill.1 --changelog "$feed" --key "$key" --dry-run
exits "--seq at the live seq is refused" 2 env FAKE_LIVE="$live1" HOME="$tmp/home" PATH="$bin:$PATH" CALLS="$log" \
  bash "$script" --pill-release "$bin/pill-release" --version 0.1.1-redpill.2 --seq 7 --changelog "$feed" --key "$key" --dry-run
exits "--seq above the live seq" 0 env FAKE_LIVE="$live1" HOME="$tmp/home" PATH="$bin:$PATH" CALLS="$log" \
  bash "$script" --pill-release "$bin/pill-release" --version 0.1.1-redpill.2 --seq 8 --changelog "$feed" --key "$key" --dry-run
printf '{"channel":"redpill","version":"0.1.1-redpill.1"}\n' >"$tmp/live-noseq.json"
printf '{"channel":"redpill","version":"0.1.1-redpill.1","manifest_seq":"7a"}\n' >"$tmp/live-badseq.json"
for bad_live in live-noseq live-badseq; do
  for with_seq in "" "--seq 50"; do
    # shellcheck disable=SC2086 # the seq flag splits on purpose
    exits "a live manifest $bad_live ${with_seq:-(no --seq)} fails closed" 1 env FAKE_LIVE="$tmp/$bad_live.json" HOME="$tmp/home" PATH="$bin:$PATH" CALLS="$log" \
      bash "$script" --pill-release "$bin/pill-release" --version 0.1.1-redpill.2 $with_seq --changelog "$feed" --key "$key" --dist "$dist" --dry-run
    says "  ... saying the seq is no number" "$tmp/err" "manifest_seq is not a number"
    says_not "  ... nothing signed" "$tmp/out" "release:"
  done
done
# A changelog without the live release (a stale checkout's) would replace
# the live feed with one that drops the notes already out: refused.
printf '{"schema":1,"channel":"redpill","releases":[{"version":"0.1.1-redpill.3","title":"t","summary":"s","released_at":"2026-12-10","highlights":[],"sections":[]},{"version":"0.1.1-redpill.1","title":"t","summary":"s","released_at":"2026-12-08","highlights":[],"sections":[]}]}\n' >"$tmp/stale.json"
: >"$log"
exits "a changelog without the live release is refused" 1 env FAKE_LIVE="$live2" HOME="$tmp/home" PATH="$bin:$PATH" CALLS="$log" \
  bash "$script" --pill-release "$bin/pill-release" --version 0.1.1-redpill.3 --changelog "$tmp/stale.json" --key "$key" --dry-run
says "  ... naming the live release" "$tmp/err" "has no entry for the live v0.1.1-redpill.2: publishing it would drop the notes already out"
says "  ... and where to sync it from" "$tmp/err" "/channels/redpill-whats-new.json"
exits "a changelog with the live release goes on" 0 env FAKE_LIVE="$live1" HOME="$tmp/home" PATH="$bin:$PATH" CALLS="$log" \
  bash "$script" --pill-release "$bin/pill-release" --version 0.1.1-redpill.2 --changelog "$feed" --key "$key" --dry-run
says "  ... noting notes kept outside the checkout" "$tmp/err" "is not pill/changelog/redpill.json: copy it there and commit it"
# The checked-in changelog: valid, Redpill's, each version once, every
# 0.1.1-redpill.N from .1 to its newest with none skipped (at least .36),
# newest first by version on any core (0.1.2-redpill.1 above
# 0.1.1-redpill.40): the web app bundles it; the live feed is synced into it.
repo_feed="$here/../changelog/redpill.json"
newest_first='[.releases[].version | capture("^(?<a>[0-9]+)[.](?<b>[0-9]+)[.](?<c>[0-9]+)-redpill[.](?<n>[0-9]+)$") | [.a, .b, .c, .n] | map(tonumber)] as $k | $k == ($k | sort | reverse)'
check "the checked-in changelog is valid JSON of the redpill channel" jq -e '.schema == 1 and .channel == "redpill" and (.releases | type == "array")' "$repo_feed"
check "  ... each version X.Y.Z-redpill.N, once" jq -e '[.releases[].version] as $v | all($v[]; test("^[0-9]+[.][0-9]+[.][0-9]+-redpill[.][1-9][0-9]*$")) and ($v | unique | length) == ($v | length)' "$repo_feed"
check "  ... every 0.1.1-redpill.1 to its newest (at least .36)" jq -e '[.releases[].version | select(startswith("0.1.1-redpill.")) | ltrimstr("0.1.1-redpill.") | tonumber] as $n | ($n | max) >= 36 and ($n | sort) == [range(1; ($n | max) + 1)]' "$repo_feed"
check "  ... newest first, by version on any core" jq -e "$newest_first" "$repo_feed"
# The ordering check itself, on a feed crossing cores: newest first passes,
# and a new core's .1 below the old core's newest fails.
printf '{"releases":[{"version":"0.1.2-redpill.1"},{"version":"0.1.1-redpill.40"},{"version":"0.1.1-redpill.9"}]}\n' >"$tmp/cores.json"
printf '{"releases":[{"version":"0.1.1-redpill.40"},{"version":"0.1.2-redpill.1"}]}\n' >"$tmp/cores-bad.json"
check "  ... (0.1.2-redpill.1 above 0.1.1-redpill.40, .40 above .9)" jq -e "$newest_first" "$tmp/cores.json"
exits "  ... (an older core first is out of order)" 1 jq -e "$newest_first" "$tmp/cores-bad.json"
check "  ... each with a title, summary and a day or UTC time" jq -e 'all(.releases[]; (.title | length) > 0 and (.summary | length) > 0 and (.released_at | test("^[0-9]{4}-[0-9]{2}-[0-9]{2}(T[0-9]{2}:[0-9]{2}:[0-9]{2}([.][0-9]+)?Z)?$")))' "$repo_feed"
# The notice is for notes kept outside the checkout alone: the checkout's
# own changelog (and an identical copy elsewhere) goes on without it.
repo_feed_abs="$(cd "$here/../changelog" && pwd)/redpill.json"
repo_newest="$(jq -r '.releases[0].version' "$repo_feed")"
printf '{"channel":"redpill","version":"%s","manifest_seq":7}\n' "$(jq -r '.releases[1].version' "$repo_feed")" >"$tmp/live-repo.json"
exits "the checkout's own changelog goes on" 0 env FAKE_LIVE="$tmp/live-repo.json" HOME="$tmp/home" PATH="$bin:$PATH" CALLS="$log" PILL_REDPILL_CARGO_TOML="$cargo" \
  bash "$script" --pill-release "$bin/pill-release" --version "$repo_newest" --changelog "$repo_feed_abs" --key "$key" --dry-run
says "  ... the newest entry" "$tmp/out" "release:   v$repo_newest on redpill, seq 8"
says_not "  ... with no outside-checkout notice" "$tmp/err" "copy it there and commit it"
says_not "  ... (nor on stdout)" "$tmp/out" "copy it there and commit it"
cp "$repo_feed" "$tmp/repo-copy.json"
exits "an identical copy outside the checkout goes on" 0 env FAKE_LIVE="$tmp/live-repo.json" HOME="$tmp/home" PATH="$bin:$PATH" CALLS="$log" PILL_REDPILL_CARGO_TOML="$cargo" \
  bash "$script" --pill-release "$bin/pill-release" --version "$repo_newest" --changelog "$tmp/repo-copy.json" --key "$key" --dry-run
says_not "  ... with no notice either" "$tmp/err" "copy it there and commit it"
exits "the seq after live 7" 0 env FAKE_LIVE="$live1" HOME="$tmp/home" PATH="$bin:$PATH" CALLS="$log" \
  bash "$script" --pill-release "$bin/pill-release" --version v0.1.1-redpill.2 --changelog "$feed" --key "$key" --dry-run
says "  ... is 8, a leading v dropped" "$tmp/out" "release:   v0.1.1-redpill.2 on redpill, seq 8"
says "  ... the notes shown" "$tmp/out" "| ## Notes of 0.1.1-redpill.2"
exits "a 404 is the first release: seq 1" 0 run --version 0.1.1-redpill.2 --changelog "$feed" --key "$key" --dry-run
says "  ... seq 1" "$tmp/out" "seq 1"
says "  ... no build or signing without --dist" "$tmp/out" "give --dist (or --build)"

# Helpers, sourced.
check "sourced: helpers alone, nothing run" bash -c ". '$script'; type version_cmp >/dev/null"
check "version_cmp orders N as a number" bash -c ". '$script'; [ \"\$(version_cmp 0.1.1-redpill.10 0.1.1-redpill.9)\" = 1 ]"
check "version_cmp orders the core first" bash -c ". '$script'; [ \"\$(version_cmp 0.1.1-redpill.9 0.2.0-redpill.1)\" = -1 ]"
check "version_cmp: equal" bash -c ". '$script'; [ \"\$(version_cmp 1.2.3-redpill.4 1.2.3-redpill.4)\" = 0 ]"
check "highest_version skips what is not Redpill" bash -c ". '$script'; [ \"\$(printf '0.1.1-redpill.2\n9.9.9\n0.1.1-redpill.10\nv0.1.1-redpill.3\n' | highest_version)\" = 0.1.1-redpill.10 ]"
# An entry is found however long the changelog: this one's versions are more
# than a pipe holds, the newest first, so a reader that ended at the match
# (grep -q) would kill what writes to it, and pipefail say there is no entry.
jq -n '{schema: 1, channel: "redpill", releases: [range(20000; 0; -1) | {version: "0.1.1-redpill.\(.)"}]}' >"$tmp/long.json"
has() { bash -c '. "$1"; changelog_has "$2" "$3"' _ "$script" "$1" "$2"; }
exits "changelog_has: the newest entry of a long changelog" 0 has "$tmp/long.json" 0.1.1-redpill.20000
exits "  ... its oldest" 0 has "$tmp/long.json" 0.1.1-redpill.1
exits "  ... none it does not have" 1 has "$tmp/long.json" 0.1.1-redpill.20001
printf '{"releases":[{"title":"no version"},{"version":"v0.1.1-redpill.30"}]}\n' >"$tmp/vees.json"
exits "  ... one written with a v, past one with no version" 0 has "$tmp/vees.json" 0.1.1-redpill.30
exits "  ... never by a part of it" 1 has "$tmp/vees.json" 0.1.1-redpill.3
exits "  ... never by a pattern" 1 has "$tmp/vees.json" 0.1.1-redpill..0
exits "  ... none in a changelog with no releases" 1 has "$live1" 0.1.1-redpill.1
check "next_seq after none is 1" bash -c ". '$script'; [ \"\$(next_seq none /dev/null)\" = 1 ]"
check "next_seq after 7 is 8" bash -c ". '$script'; [ \"\$(next_seq found '$live1')\" = 8 ]"

# ------------------------------------------------------------- the key
exits "no key and no keychain entry" 1 run --version 0.1.1-redpill.2 --changelog "$feed" --dry-run
says "  ... says so" "$tmp/err" "no Redpill signing key"
exits "a --key that is not there is refused, keychain or not" 1 env FAKE_KEY="x" HOME="$tmp/home" PATH="$bin:$PATH" CALLS="$log" \
  bash "$script" --pill-release "$bin/pill-release" --version 0.1.1-redpill.2 --changelog "$feed" --key "$tmp/no-such-key" --dry-run
says "  ... names it" "$tmp/err" "no-such-key (--key or PILL_REDPILL_KEY) is not there"
exits "a PILL_REDPILL_KEY that is not there is refused too" 1 env FAKE_KEY="x" PILL_REDPILL_KEY="$tmp/no-such-key" HOME="$tmp/home" PATH="$bin:$PATH" CALLS="$log" \
  bash "$script" --pill-release "$bin/pill-release" --version 0.1.1-redpill.2 --changelog "$feed" --dry-run
says "  ... names it" "$tmp/err" "is not there"
: >"$log"
secret='-----BEGIN OPENSSH PRIVATE KEY-----
KEYCHAINSECRETBODY
-----END OPENSSH PRIVATE KEY-----'
exits "the key from the keychain, a dry run with --dist" 0 env FAKE_KEY="$secret" HOME="$tmp/home" PATH="$bin:$PATH" CALLS="$log" \
  PILL_HOME_RUST="$bin/home-rust" FAKE_BOX="$tmp/box" \
  bash "$script" --pill-release "$bin/pill-release" --version 0.1.1-redpill.2 --changelog "$feed" --dist "$dist" --dry-run
says_not "  ... never printed (stdout)" "$tmp/out" "KEYCHAINSECRETBODY"
says_not "  ... never printed (stderr)" "$tmp/err" "KEYCHAINSECRETBODY"
says "  ... a 0600 file" "$log" "keyperm=-rw-------"
says "  ... the key itself" "$log" "keyhead=-----BEGIN OPENSSH PRIVATE KEY-----"
keypath="$(sed -n 's/^keypath=//p' "$log" | head -n 1)"
check "  ... in a temporary folder, gone after" sh -c "[ -n '$keypath' ] && [ ! -e '$keypath' ] && [ ! -e \"\$(dirname '$keypath')\" ]"
hex="$(printf '%s\n' "$secret" | od -An -tx1 | tr -d ' \n')"
: >"$log"
exits "a hex keychain entry is decoded" 0 env FAKE_KEY="$hex" HOME="$tmp/home" PATH="$bin:$PATH" CALLS="$log" \
  bash "$script" --pill-release "$bin/pill-release" --version 0.1.1-redpill.2 --changelog "$feed" --dist "$dist" --dry-run
says "  ... to the key" "$log" "keyhead=-----BEGIN OPENSSH PRIVATE KEY-----"

# ------------------------------------------------------------- dry run
: >"$log"
cp "$feed" "$tmp/feed-before.json"
exits "a dry run with --dist" 0 run --version 0.1.1-redpill.2 --changelog "$feed" --dist "$dist" --key "$key" --dry-run
says "  ... validates" "$log" "pill-release whats-new validate $feed"
says "  ... renders" "$log" "pill-release whats-new render $feed --version v0.1.1-redpill.2"
says "  ... signs for redpill, no attestation" "$log" "--channel redpill --dist"
says "  ... at seq 1" "$log" "--seq 1"
says "  ... with the key" "$log" "--key $key"
says "  ... and the What's New" "$log" "--no-attestation"
says "  ... verifies" "$log" "pill-release verify --manifest"
says "  ... publish as a dry run" "$log" "--dry-run"
says_not "  ... nothing published" "$log" "PUBLISHED"
says_not "  ... no aws" "$log" "aws "
says_not "  ... no builder" "$log" "home-rust"
check "  ... no .sig beside the changelog" test ! -e "$feed.sig"
check "  ... the changelog unchanged" cmp -s "$feed" "$tmp/feed-before.json"
check "  ... --dist not written into" sh -c "[ ! -e '$dist/SHA256SUMS' ] && [ \"\$(cat '$dist/manifest.json')\" = stale ]"
mkdir -p "$tmp/otherdist"
printf 'x' >"$tmp/otherdist/pill-v0.1.1-redpill.1-linux-x86_64.tar.gz"
exits "a --dist with no file of the version" 1 run --version 0.1.1-redpill.2 --changelog "$feed" --dist "$tmp/otherdist" --key "$key" --dry-run
says "  ... checked the tarballs" "$tmp/err" "no release file of v0.1.1-redpill.2"

# ------------------------------------------------- what the tarballs hold
for missing in pill pill-hub pill-node pill-shim pill-zoho-cliq pill-dropbox-sign pill-quickbooks pill-printenv; do
  for allow in "" --allow-missing; do
    rm -rf "$tmp/nodist"; mkdist "$tmp/nodist" 0.1.1-redpill.2 linux-x86_64 0.1.1-redpill.2 "$missing"
    : >"$log"
    # shellcheck disable=SC2086
    exits "a tarball with no $missing ${allow:-(as built)} is refused" 1 run --version 0.1.1-redpill.2 --changelog "$feed" --dist "$tmp/nodist" --key "$key" $allow --dry-run
    says "  ... naming it" "$tmp/err" "has no $missing"
    says_not "  ... before sums" "$log" "pill-release sums"
  done
done
# pill-shim, pill-zoho-cliq, pill-dropbox-sign and pill-quickbooks are the
# Linux tarball's alone: a macOS one without them (its node's helpers live in
# PillNode.app) is taken below.
rm -rf "$tmp/macdist"; mkdist "$tmp/macdist" 0.1.1-redpill.2 macos-aarch64 0.1.1-redpill.2 PillNode.app
exits "a macOS tarball with no PillNode.app is refused" 1 run --version 0.1.1-redpill.2 --changelog "$feed" --dist "$tmp/macdist" --key "$key" --dry-run
says "  ... naming it" "$tmp/err" "has no PillNode.app/Contents/Info.plist"
rm -rf "$tmp/macdist"; mkdist "$tmp/macdist" 0.1.1-redpill.2 macos-aarch64 0.1.1-redpill.2
exits "a macOS tarball with PillNode.app is taken" 0 run --version 0.1.1-redpill.2 --changelog "$feed" --dist "$tmp/macdist" --key "$key" --dry-run
# PillNode.app as packed: its helpers there, and every program executable
# in the tarball itself (0.1.1-redpill.35 shipped pill-zoho-cliq 0644).
for f in MacOS/pill-zoho-cliq MacOS/pill-dropbox-sign MacOS/pill-quickbooks MacOS/pill-printenv; do
  rm -rf "$tmp/macdist"; mkdist "$tmp/macdist" 0.1.1-redpill.2 macos-aarch64 0.1.1-redpill.2 "$f"
  : >"$log"
  exits "a macOS tarball with no PillNode.app/Contents/$f is refused" 1 run --version 0.1.1-redpill.2 --changelog "$feed" --dist "$tmp/macdist" --key "$key" --dry-run
  says "  ... naming it" "$tmp/err" "has no PillNode.app/Contents/$f"
  says_not "  ... before sums" "$log" "pill-release sums"
done
for f in MacOS/pill-node MacOS/pill-zoho-cliq MacOS/pill-dropbox-sign MacOS/pill-quickbooks MacOS/pill-printenv Helpers/cua-driver Frameworks/libkrun.1.dylib; do
  rm -rf "$tmp/macdist"; mkdist "$tmp/macdist" 0.1.1-redpill.2 macos-aarch64 0.1.1-redpill.2 "mode0644:$f"
  : >"$log"
  exits "a macOS tarball packing PillNode.app's $f 0644 is refused" 1 run --version 0.1.1-redpill.2 --changelog "$feed" --dist "$tmp/macdist" --key "$key" --dry-run
  says "  ... naming it and its mode" "$tmp/err" "packs PillNode.app's $f (-rw-r--r--) without +x"
  says_not "  ... before sums" "$log" "pill-release sums"
done
# An unlisted helper the app gains later is held to it too.
rm -rf "$tmp/macdist"; mkdist "$tmp/macdist" 0.1.1-redpill.2 macos-aarch64 0.1.1-redpill.2
mkdir -p "$tmp/mx"; tar -xzf "$tmp/macdist/pill-v0.1.1-redpill.2-macos-aarch64.tar.gz" -C "$tmp/mx"
printf 'x' >"$tmp/mx/pill-v0.1.1-redpill.2-macos-aarch64/PillNode.app/Contents/Helpers/pill-new-helper"
chmod 0644 "$tmp/mx/pill-v0.1.1-redpill.2-macos-aarch64/PillNode.app/Contents/Helpers/pill-new-helper"
tar -czf "$tmp/macdist/pill-v0.1.1-redpill.2-macos-aarch64.tar.gz" -C "$tmp/mx" pill-v0.1.1-redpill.2-macos-aarch64
rm -rf "$tmp/mx"
exits "a macOS tarball packing an unlisted Helpers/ program 0644 is refused" 1 run --version 0.1.1-redpill.2 --changelog "$feed" --dist "$tmp/macdist" --key "$key" --dry-run
says "  ... naming it" "$tmp/err" "packs PillNode.app's Helpers/pill-new-helper (-rw-r--r--) without +x"
# So is a link, which `tar -tv` ends with its target, not its name.
relink() { # <file in Contents> <ln's arguments>: a macOS tarball with that link
  local t=pill-v0.1.1-redpill.2-macos-aarch64 at="$1"; shift
  rm -rf "$tmp/macdist" "$tmp/mx"; mkdist "$tmp/macdist" 0.1.1-redpill.2 macos-aarch64 0.1.1-redpill.2
  mkdir -p "$tmp/mx"; tar -xzf "$tmp/macdist/$t.tar.gz" -C "$tmp/mx"
  (cd "$tmp/mx/$t/PillNode.app/Contents" && rm -rf "$at" && ln "$@" "$at")
  tar -czf "$tmp/macdist/$t.tar.gz" -C "$tmp/mx" "$t"
  rm -rf "$tmp/mx"
}
for f in MacOS/pill-printenv Helpers/alias Frameworks/libkrun.1.dylib; do
  relink "$f" -s ../Resources/LICENSE-cua-driver
  : >"$log"
  exits "a macOS tarball with PillNode.app's $f a symbolic link is refused" 1 run --version 0.1.1-redpill.2 --changelog "$feed" --dist "$tmp/macdist" --key "$key" --dry-run
  says "  ... naming it, not its target" "$tmp/err" "packs PillNode.app's $f (lrwx"
  says "  ... as a link" "$tmp/err" ") as a symbolic link"
  says_not "  ... before sums" "$log" "pill-release sums"
done
relink MacOS/pill-printenv MacOS/pill-node
exits "a macOS tarball with two names for one program is refused" 1 run --version 0.1.1-redpill.2 --changelog "$feed" --dist "$tmp/macdist" --key "$key" --dry-run
says "  ... as a hard link" "$tmp/err" ") as a hard link"
# node_app_not_programs on listings as each tar writes them: bsdtar's (a
# Mac's, which cuts the releases) and GNU tar's (CI's).
nt=pill-v1.2.3-macos-aarch64 nc=pill-v1.2.3-macos-aarch64/PillNode.app/Contents
programs_in() { # <listing>: what it says of it, in $tmp/said
  printf '%s\n' "$1" | bash -c '. "$1"; node_app_not_programs "$2"' _ "$script" "$nt" >"$tmp/said" 2>&1
}
listed() { # <name> <what it should say> <listing>
  programs_in "$3"
  if [ "$(cat "$tmp/said")" = "$2" ]; then ok "$1"; else bad "$1: '$(cat "$tmp/said")', not '$2'"; fi
}
for how in bsdtar gnu; do
  # One entry: its mode, and its path with what follows.
  if [ "$how" = bsdtar ]; then e() { printf '%s  0 0      0        1234 Dec 31 10:59 %s\n' "$1" "$2"; }
  else e() { printf '%s 0/0            1234 2026-12-31 10:59 %s\n' "$1" "$2"; }; fi
  good="$(e drwxr-xr-x "$nc/MacOS/"; e -rwxr-xr-x "$nc/MacOS/pill-node"; e -rwxr-xr-x "$nc/Helpers/cua-driver"; e -rwxr-xr-x "$nc/Frameworks/libkrun.1.dylib")"
  rest="$(e -rw-r--r-- "$nc/Info.plist"; e drwxr-xr-x "$nc/Helpers/Nested.app/"; e -rw-r--r-- "$nc/Helpers/Nested.app/Contents/Info.plist"; e -rw-r--r-- "$nc/Frameworks/README"; e lrwxr-xr-x "$nc/Frameworks/Extra.framework/Versions/Current -> A"; e -rw-r--r-- "$nt/LICENSE")"
  listed "$how's listing: every program 0755" "" "$good
$rest"
  listed "$how's: a program 0644" "MacOS/pill-shim (-rw-r--r--) without +x" "$good
$(e -rw-r--r-- "$nc/MacOS/pill-shim")"
  listed "$how's: one without x for all" "MacOS/pill-shim (-rwxr--r--) without +x" "$good
$(e -rwxr--r-- "$nc/MacOS/pill-shim")"
  listed "$how's: a dylib 0644 and a program 0600, each named" "Frameworks/libextra.dylib (-rw-r--r--) without +x, Helpers/tool (-rw-------) without +x" "$good
$(e -rw-r--r-- "$nc/Frameworks/libextra.dylib"; e -rw------- "$nc/Helpers/tool")"
  listed "$how's: a name with spaces, whole" "MacOS/pill new  helper (-rw-r--r--) without +x" "$good
$(e -rw-r--r-- "$nc/MacOS/pill new  helper")"
  listed "$how's: a name with spaces, 0755" "" "$good
$(e -rwxr-xr-x "$nc/MacOS/pill new  helper")"
  listed "$how's: paths that begin with ./" "MacOS/pill-shim (-rw-r--r--) without +x" "$(e -rwxr-xr-x "./$nc/MacOS/pill-node"; e -rw-r--r-- "./$nc/MacOS/pill-shim")"
  listed "$how's: a symbolic link, by its own name" "MacOS/alias (lrwxr-xr-x) as a symbolic link, Frameworks/libkrun.dylib (lrwxr-xr-x) as a symbolic link" "$good
$(e lrwxr-xr-x "$nc/MacOS/alias -> pill-node"; e lrwxr-xr-x "$nc/Frameworks/libkrun.dylib -> ../Frameworks/libkrun.1.dylib")"
  listed "$how's: Frameworks itself a link" "Frameworks (lrwxr-xr-x) as a symbolic link" "$good
$(e lrwxr-xr-x "$nc/Frameworks -> Resources/fw")"
  listed "$how's: a hard link, by its own name" "MacOS/pill-shim (hrwxr-xr-x) as a hard link" "$good
$(e hrwxr-xr-x "$nc/MacOS/pill-shim link to $nc/MacOS/pill-node")"
  # bsdtar 3.7.2's of a pax hard link whose header gives a size: no h.
  listed "$how's: a hard link listed as a file, 0644" "MacOS/pill-shim (-rw-r--r--) as a hard link" "$good
$(e -rw-r--r-- "$nc/MacOS/pill-shim link to $nc/MacOS/pill-node")"
  listed "$how's: ... and 0755, a dylib too" "MacOS/pill-shim (-rwxr-xr-x) as a hard link, Frameworks/libkrun.dylib (-rwxr-xr-x) as a hard link" "$good
$(e -rwxr-xr-x "$nc/MacOS/pill-shim link to $nc/MacOS/pill-node"; e -rwxr-xr-x "$nc/Frameworks/libkrun.dylib link to $nc/Frameworks/libkrun.1.dylib")"
  listed "$how's: a symbolic link with link to in its name" "MacOS/a link to b (lrwxr-xr-x) as a symbolic link" "$good
$(e lrwxr-xr-x "$nc/MacOS/a link to b -> pill-node")"
  listed "$how's: links to a program from outside the app are not the app's" "" "$good
$(e lrwxr-xr-x "$nt/node -> $nc/MacOS/pill-node"; e hrwxr-xr-x "$nt/node2 link to $nc/MacOS/pill-node"; e -rwxr-xr-x "$nt/node3 link to $nc/MacOS/pill-node")"
  listed "$how's: another release's app is not this one's" "programs (tar -tv lists none in Contents/MacOS) unreadably" "$(e -rwxr-xr-x "pill-v9.9.9-macos-aarch64/PillNode.app/Contents/MacOS/pill-node")"
done
listed "a listing that cannot be read is no pass" "programs (tar -tv lists none in Contents/MacOS) unreadably" "$nc/MacOS/pill-node"
# The tars that are here, on one tree: bsdtar is macOS's own tar, and may be
# on Linux too.
mkdir -p "$tmp/tars/$nc/MacOS" "$tmp/tars/$nc/Helpers"
printf 'x' >"$tmp/tars/$nc/MacOS/pill-node"; printf 'x' >"$tmp/tars/$nc/MacOS/pill shim"; printf 'x' >"$tmp/tars/$nc/Helpers/cua-driver"
chmod 0755 "$tmp/tars/$nc/MacOS/pill-node" "$tmp/tars/$nc/Helpers/cua-driver"; chmod 0644 "$tmp/tars/$nc/MacOS/pill shim"
ln -s pill-node "$tmp/tars/$nc/MacOS/alias"; ln "$tmp/tars/$nc/Helpers/cua-driver" "$tmp/tars/$nc/Helpers/hard"
tar -czf "$tmp/tars.tar.gz" -C "$tmp/tars" "$nt"
for t in tar gtar bsdtar; do
  command -v "$t" >/dev/null 2>&1 || continue
  programs_in "$("$t" -tvzf "$tmp/tars.tar.gz")"
  says "$t's own listing: a program 0644, spaces and all" "$tmp/said" "MacOS/pill shim (-rw-r--r--) without +x"
  says "  ... a symbolic link" "$tmp/said" "MacOS/alias (lrwx"
  says "  ... a hard link" "$tmp/said" ") as a hard link"
  says_not "  ... and not the program that is right" "$tmp/said" "MacOS/pill-node"
done
# What is no program stays 0644 and is taken so: its Info.plist, a licence,
# a non-dylib file in Frameworks (all 0644 in every tarball above).
rm -rf "$tmp/macdist"; mkdist "$tmp/macdist" 0.1.1-redpill.2 macos-aarch64 0.1.1-redpill.2
exits "a macOS tarball with Info.plist, Resources and Frameworks/README 0644 is taken" 0 run --version 0.1.1-redpill.2 --changelog "$feed" --dist "$tmp/macdist" --key "$key" --dry-run
rm -rf "$tmp/appdist"; mkdist "$tmp/appdist" 0.1.1-redpill.2 linux-x86_64 0.1.1-redpill.1
exits "a web app built as another version is refused" 1 run --version 0.1.1-redpill.2 --changelog "$feed" --dist "$tmp/appdist" --key "$key" --dry-run
says "  ... saying so" "$tmp/err" "web app is built as 0.1.1-redpill.1"
rm -rf "$tmp/mixdist"
mkdist "$tmp/mixdist" 0.1.1-redpill.2 linux-x86_64 0.1.1-redpill.2+aaaaaaaaaaaa
mkdist "$tmp/mixdist" 0.1.1-redpill.2 macos-aarch64 0.1.1-redpill.2+bbbbbbbbbbbb
exits "tarballs whose web apps name two commits are refused" 1 run --version 0.1.1-redpill.2 --changelog "$feed" --dist "$tmp/mixdist" --key "$key" --dry-run
says "  ... one release, one version" "$tmp/err" "one release, one version"
rm -rf "$tmp/shadist"; mkdist "$tmp/shadist" 0.1.1-redpill.2 linux-x86_64 0.1.1-redpill.2+0123456789ab
exits "a web app built as <version>+<sha12> is taken" 0 run --version 0.1.1-redpill.2 --changelog "$feed" --dist "$tmp/shadist" --key "$key" --dry-run
says "  ... and said" "$tmp/out" "a web app built as 0.1.1-redpill.2+0123456789ab"
rm -rf "$tmp/nostamp"; mkdist "$tmp/nostamp" 0.1.1-redpill.2 linux-x86_64 ""
exits "a web app that says no version is refused" 1 run --version 0.1.1-redpill.2 --changelog "$feed" --dist "$tmp/nostamp" --key "$key" --dry-run
# Cua Driver (cua/cua-driver) and the Isolated VM's
# helpers, which a build may leave out under PILL_PACKAGE_ALLOW_MISSING=1:
# required of every tarball but an --allow-missing dry run's (never a ship),
# so a cloud build that tolerated a failed Cua or VM stage is not signed.
for missing in cua/cua-driver pill-vm-krun pill-vm-net lib/libkrun.so.1 lib/LICENSE-libkrun lib/NOTICE-libkrun LICENSES-pill-vm-net.txt; do
  rm -rf "$tmp/nodist"; mkdist "$tmp/nodist" 0.1.1-redpill.2 linux-x86_64 0.1.1-redpill.2 "$missing"
  : >"$log"
  exits "a Linux tarball with no $missing is refused" 1 run --version 0.1.1-redpill.2 --changelog "$feed" --dist "$tmp/nodist" --key "$key" --dry-run
  says "  ... naming it" "$tmp/err" "has no $missing: a release carries Cua Driver (cua/) and the Isolated VM's helpers"
  says_not "  ... before sums" "$log" "pill-release sums"
  : >"$log"
  exits "  ... taken by an --allow-missing dry run" 0 run --version 0.1.1-redpill.2 --changelog "$feed" --dist "$tmp/nodist" --key "$key" --allow-missing --dry-run
  says "  ... saying they were not required" "$tmp/out" "Cua Driver and the VM's helpers not required (--allow-missing dry run)"
done
# cua/ alone is no Cua Driver: package.sh always makes it, for the licence.
rm -rf "$tmp/nodist"; mkdist "$tmp/nodist" 0.1.1-redpill.2 linux-x86_64 0.1.1-redpill.2 cua/cua-driver
holds "a Linux tarball whose cua/ holds the licence alone" sh -c "tar -tzf '$tmp/nodist/pill-v0.1.1-redpill.2-linux-x86_64.tar.gz' | grep -qx 'pill-v0.1.1-redpill.2-linux-x86_64/cua/LICENSE-cua-driver'"
exits "  ... is refused" 1 run --version 0.1.1-redpill.2 --changelog "$feed" --dist "$tmp/nodist" --key "$key" --dry-run
says "  ... naming cua/cua-driver" "$tmp/err" "has no cua/cua-driver"
exits "a full Linux tarball is taken" 0 run --version 0.1.1-redpill.2 --changelog "$feed" --dist "$dist" --key "$key" --dry-run
says "  ... saying what was checked" "$tmp/out" "Cua Driver (cua/) and the Isolated VM's helpers, and a web app built as"
# The mobile apps' web UI (pill/scripts/pack-web-ui.py): packed from a checked
# tarball's own web app, summed and signed with the rest, never brought in.
webui=pill-web-ui-v0.1.1-redpill.2.zip
ui_files="files=assets/i.js,index.html,licenses/OFL.txt,pill-build.json"
says "  ... and what its web UI was packed from" "$tmp/out" "web ui:    $webui, the web app in pill-v0.1.1-redpill.2-linux-x86_64.tar.gz"
rm -rf "$tmp/uidist"
mkdist "$tmp/uidist" 0.1.1-redpill.2 linux-aarch64 0.1.1-redpill.2
mkdist "$tmp/uidist" 0.1.1-redpill.2 linux-x86_64 0.1.1-redpill.2
mkdist "$tmp/uidist" 0.1.1-redpill.2 macos-aarch64 0.1.1-redpill.2
printf 'not what the tarballs hold' >"$tmp/uidist/$webui"
printf 'an earlier cut' >"$tmp/uidist/pill-web-ui-v0.1.1-redpill.1.zip"
: >"$log"
exits "a --dist that brings a web UI of its own" 0 run --version 0.1.1-redpill.2 --changelog "$feed" --dist "$tmp/uidist" --key "$key" --dry-run
says "  ... ships the Linux x86_64 tarball's, and no other" "$log" "web-ui-in-release $webui $ui_files of=linux-x86_64"
holds "  ... one web UI alone" test "$(grep -c '^web-ui-in-release' "$log")" = 1
holds "  ... packed before the sums" first_before "$log" "pill-release sums --dist $(sed -n 's/^pill-release sums --dist //p' "$log")" "web-ui-in-release $webui $ui_files of=linux-x86_64"
holds "  ... --dist left as it was" test "$(cat "$tmp/uidist/$webui")" = "not what the tarballs hold"
# The oldest app it is offered to: pill/mobile/ota-compat.json's, said by hand
# or not, and never an older one.
oldest="$(jq -r .min_native_version "$here/../mobile/ota-compat.json")"
says "  ... signed for the apps it runs in, with nothing said" "$log" " --min-native-version $oldest"
says "  ... and said" "$tmp/out" "mobile:    its web UI is offered to apps from v$oldest"
holds "  ... its bridge checked before anything is packed, and handed no secret" sh -c 'grep -q "^mobile-gate .*/check-mobile-ota-compat.mjs --root .* secrets=$" "$1" && [ "$(grep -n "^mobile-gate" "$1" | head -n 1 | cut -d: -f1)" -lt "$(grep -n "^pill-release sums" "$1" | cut -d: -f1)" ]' _ "$log"
rm "$tmp/uidist"/*linux-x86_64*
: >"$log"
exits "with no Linux x86_64 tarball" 0 run --version 0.1.1-redpill.2 --changelog "$feed" --dist "$tmp/uidist" --key "$key" --min-native-version v99.0.10 --dry-run
says "  ... the first there gives the web UI" "$log" "web-ui-in-release $webui $ui_files of=linux-aarch64"
says "  ... and a later --min-native-version is signed" "$log" " --min-native-version 99.0.10"
exits "the same --min-native-version as ota-compat.json's" 0 run --version 0.1.1-redpill.2 --changelog "$feed" --dist "$tmp/uidist" --key "$key" --min-native-version "$oldest" --dry-run
: >"$log"
exits "a lower one is refused" 2 run --version 0.1.1-redpill.2 --changelog "$feed" --dist "$tmp/uidist" --key "$key" --min-native-version 0.99.99 --dry-run
says "  ... naming both" "$tmp/err" "--min-native-version 0.99.99 is below $oldest (pill/mobile/ota-compat.json of this checkout)"
holds "  ... before anything ran" test ! -s "$log"
exits "a web UI the apps' bridge does not hold stops the release" 1 env FAKE_MOBILE_RC=1 HOME="$tmp/home" PATH="$bin:$PATH" CALLS="$log" PILL_HOME_RUST="$bin/home-rust" PILL_REDPILL_CARGO_TOML="$cargo" \
  bash "$script" --pill-release "$bin/pill-release" --version 0.1.1-redpill.2 --changelog "$feed" --key "$key" --build --dry-run
says "  ... saying so" "$tmp/err" "mobile web UI: this checkout does not pass pill/scripts/check-mobile-ota-compat.mjs (above)"
says_not "  ... before any build" "$log" "home-rust"
says_not "  ... nothing signed" "$log" "pill-release sign"
# A --dist of another commit is that commit's: its oldest app, its bridge, and
# what changed up to it.
mb="$tmp/mobilerepo"
mkdir -p "$mb/pill/mobile/ios" "$mb/pill/client/app"
git init -q "$mb"
mb_commit() { git -C "$mb" add -A && git -C "$mb" -c user.email=t@example.com -c user.name=t -c commit.gpgsign=false commit -q -m x && git -C "$mb" rev-parse HEAD; }
printf 'a' >"$mb/pill/client/app/a"; mb_old="$(mb_commit)"
printf '{"schema_version":1,"min_native_version":"98.0.9","current_native_version":"98.0.9"}' >"$mb/pill/mobile/ota-compat.json"; mb_base="$(mb_commit)"
printf 'b' >"$mb/pill/client/app/a"; mb_web="$(mb_commit)"
printf 'b' >"$mb/pill/mobile/ios/a.swift"; mb_ios="$(mb_commit)"
printf '{"min_native_version":"98"}' >"$mb/pill/mobile/ota-compat.json"; mb_bad="$(mb_commit)"
mb_live="$tmp/mb-live.json"
mb_run() { # live-commit commit args...
  printf '{"channel":"redpill","version":"0.1.1-redpill.1","manifest_seq":7,"commit":"%s"}\n' "$1" >"$mb_live"
  local c="$2"; shift 2
  env FAKE_LIVE="$mb_live" FAKE_MOBILE_COMMIT_RC="${MB_RC:-0}" PILL_HARNESS_SMOKE_GIT="$mb" HOME="$tmp/home" PATH="$bin:$PATH" CALLS="$log" PILL_REDPILL_CARGO_TOML="$cargo" \
    bash "$script" --pill-release "$bin/pill-release" --version 0.1.1-redpill.2 --changelog "$feed" --dist "$dist" --key "$key" --dry-run --interrupts-threads --commit "$c" "$@"
}
: >"$log"
exits "--dist of a commit with an oldest app of its own" 0 mb_run "$mb_base" "$mb_web"
says "  ... signed for it" "$log" " --min-native-version 98.0.9"
holds "  ... its bridge checked as it has it" grep -q "^mobile-gate .* --root .*/icons secrets=$" "$log"
says "  ... the web UI alone changed since the live release" "$tmp/out" "mobile:    mobile_native_changed=false: the web UI update is enough"
exits "  ... a lower --min-native-version refused" 2 mb_run "$mb_base" "$mb_web" --min-native-version 98.0.8
says "  ... naming the commit" "$tmp/err" "is below 98.0.9 (pill/mobile/ota-compat.json of $mb_web)"
exits "--dist of a commit whose app changed" 0 mb_run "$mb_base" "$mb_ios"
says "  ... said to need a new app" "$tmp/out" "mobile:    mobile_native_changed=true: a new native app is needed"
says "  ... and why" "$tmp/out" "  - pill/mobile/ios/a.swift: the iOS app"
exits "--dist since a commit that is not here" 0 mb_run 0000000000000000000000000000000000000001 "$mb_ios"
says "  ... not known, never said to need none" "$tmp/out" "mobile:    mobile_native_changed=unknown: 0000000000000000000000000000000000000001 is no commit of $mb"
exits "--dist since a release that names no commit" 0 mb_run "" "$mb_ios"
says "  ... not known either" "$tmp/out" "mobile:    mobile_native_changed=unknown: the live release names no commit to compare with"
MB_RC=1 exits "--dist of a commit whose web UI its apps cannot run is refused" 1 mb_run "$mb_base" "$mb_web"
says "  ... naming it" "$tmp/err" "mobile web UI: $mb_web does not pass"
exits "--dist of a commit whose ota-compat.json says no version is refused" 1 mb_run "$mb_base" "$mb_bad"
says "  ... naming it" "$tmp/err" "$mb_bad's pill/mobile/ota-compat.json says no min_native_version (X.Y.Z)"
: >"$log"
exits "--dist of a commit from before ota-compat.json" 0 mb_run "$mb_base" "$mb_old"
says "  ... signed for this checkout's oldest app" "$log" " --min-native-version $oldest"
for v in 1.0 1.0.1-redpill.1 latest ""; do
  exits "--min-native-version '$v' is refused" 2 run --version 0.1.1-redpill.2 --changelog "$feed" --dist "$tmp/uidist" --key "$key" --min-native-version "$v" --dry-run
done
for missing in assets licenses; do
  rm -rf "$tmp/uidist"; mkdist "$tmp/uidist" 0.1.1-redpill.2 linux-x86_64 0.1.1-redpill.2 "app/$missing"
  : >"$log"
  exits "a web app with no $missing/ stops the release" 1 run --version 0.1.1-redpill.2 --changelog "$feed" --dist "$tmp/uidist" --key "$key" --dry-run
  says "  ... saying why" "$tmp/err" "pack-web-ui: $missing/ is missing or empty"
  says_not "  ... before sums" "$log" "pill-release sums"
done
# A macOS one's per arch: libkrun where it runs (Apple silicon, universal),
# Virtualization.framework's helper on every Mac.
for missing in lib/libkrun.1.dylib pill-vm-krun pill-vm-darwin pill-vm-net cua/cua-driver lib/LICENSE-libkrun lib/NOTICE-libkrun LICENSES-pill-vm-net.txt; do
  rm -rf "$tmp/macdist"; mkdist "$tmp/macdist" 0.1.1-redpill.2 macos-aarch64 0.1.1-redpill.2 "$missing"
  exits "a macOS aarch64 tarball with no $missing is refused" 1 run --version 0.1.1-redpill.2 --changelog "$feed" --dist "$tmp/macdist" --key "$key" --dry-run
  says "  ... naming it" "$tmp/err" "has no $missing"
done
rm -rf "$tmp/macdist"; mkdist "$tmp/macdist" 0.1.1-redpill.2 macos-universal 0.1.1-redpill.2 lib/libkrun.1.dylib
exits "a macOS universal tarball with no libkrun is refused" 1 run --version 0.1.1-redpill.2 --changelog "$feed" --dist "$tmp/macdist" --key "$key" --dry-run
rm -rf "$tmp/macdist"; mkdist "$tmp/macdist" 0.1.1-redpill.2 macos-x86_64 0.1.1-redpill.2
holds "a macOS x86_64 tarball has no libkrun" sh -c "! tar -tzf '$tmp/macdist/pill-v0.1.1-redpill.2-macos-x86_64.tar.gz' | grep -qE 'libkrun|pill-vm-krun'"
exits "  ... and is taken (libkrun runs on Apple silicon alone)" 0 run --version 0.1.1-redpill.2 --changelog "$feed" --dist "$tmp/macdist" --key "$key" --dry-run
# Its pill-vm-net's licences all the same (package.sh packs them on every Mac).
rm -rf "$tmp/macdist"; mkdist "$tmp/macdist" 0.1.1-redpill.2 macos-x86_64 0.1.1-redpill.2 LICENSES-pill-vm-net.txt
exits "a macOS x86_64 tarball with no LICENSES-pill-vm-net.txt is refused" 1 run --version 0.1.1-redpill.2 --changelog "$feed" --dist "$tmp/macdist" --key "$key" --dry-run
says "  ... naming it" "$tmp/err" "has no LICENSES-pill-vm-net.txt"
# The helpers check is the script's own list, package.sh's per target.
tarball_helpers_of() { bash -c '. "$1"; tarball_helpers "$2"' _ "$script" "$1" | tr '\n' ' '; }
holds "tarball_helpers: Linux carries libkrun's and pill-vm-net's licence and notice files" \
  test "$(tarball_helpers_of pill-v1-linux-x86_64)" = "cua/cua-driver pill-vm-krun pill-vm-net lib/libkrun.so.1 lib/LICENSE-libkrun lib/NOTICE-libkrun LICENSES-pill-vm-net.txt "
holds "  ... macOS aarch64 the same, beside its dylib" \
  test "$(tarball_helpers_of pill-v1-macos-aarch64)" = "cua/cua-driver pill-vm-krun pill-vm-darwin pill-vm-net lib/libkrun.1.dylib lib/LICENSE-libkrun lib/NOTICE-libkrun LICENSES-pill-vm-net.txt "
holds "  ... macOS universal the same" test "$(tarball_helpers_of pill-v1-macos-universal)" = "$(tarball_helpers_of pill-v1-macos-aarch64)"
holds "  ... macOS x86_64 no libkrun's, pill-vm-net's alone" \
  test "$(tarball_helpers_of pill-v1-macos-x86_64)" = "cua/cua-driver pill-vm-darwin pill-vm-net LICENSES-pill-vm-net.txt "
holds "  ... Windows its libkrun's two DLLs beside the helper" \
  test "$(tarball_helpers_of pill-v1-windows-x86_64)" = "cua/cua-driver.exe pill-vm-krun.exe pill-vm-net.exe krun.dll libkrunfw.dll lib/LICENSE-libkrun lib/NOTICE-libkrun LICENSES-pill-vm-net.txt "

# --------------------------------------------- --include-windows, --feed-out
# The two Windows files, in a --dist beside Linux's: programs a PE reader
# takes (fake-pe.py), and the sums their build writes.
# 7z, "unpacking" what $INSIDE names; none of it when that is not set.
mkdir -p "$tmp/7z" "$tmp/inside"
cat >"$tmp/7z/7z" <<'STUB'
#!/usr/bin/env bash
for a in "$@"; do case "$a" in -o*) mkdir -p "${a#-o}" && cp -R "$INSIDE/." "${a#-o}" ;; esac; done
STUB
chmod +x "$tmp/7z/7z"
export INSIDE="$tmp/inside"
# A program of Pill's, which says it is, and of which version: as a sidecar
# does (win_versioninfo.rs), or as Tauri has Pill.exe say it.
winprog() { # file version [dll]...
  local at="$1" v="$2" name numbers
  shift 2
  name="$(basename "$at")" numbers="${v%%-*}.0"
  [ "$name" != Pill.exe ] || numbers="$v"
  python3 -I "$here/tests/fake-pe.py" "$at" --says "CompanyName=Pill Technologies OÜ" --says ProductName=Pill --says "FileDescription=Pill" \
    --says "OriginalFilename=$name" --says "FileVersion=$numbers" --says "ProductVersion=$v" KERNEL32.dll "$@"
}
for f in Pill pill-node; do winprog "$tmp/inside/$f.exe" 0.1.1-redpill.2; done
# PATH as it was, less any 7-Zip of this machine's: a folder with one is
# stood in for by links to all else in it.
no7z=""
while IFS= read -r d; do
  if [ -e "$d/7z" ] || [ -e "$d/7zz" ]; then
    farm="$(mktemp -d "$tmp/no7z.XXXXXX")"
    ln -s "$d"/* "$farm/"
    rm -f "$farm/7z" "$farm/7zz"
    d="$farm"
  fi
  no7z="${no7z:+$no7z:}$d"
done <<<"$(tr ':' '\n' <<<"$PATH")"
mkdir -p "$tmp/7zz"
cp "$tmp/7z/7z" "$tmp/7zz/7zz"
PATH="$tmp/7z:$PATH"
# The installer says no version, as Tauri's does not; nor does Cua's program.
windist() { # dir [missing] [crt-dll]; $stale: a program of another build's; $blank: one that says nothing
  local d="$1" v=0.1.1-redpill.2 top f
  top="pill-v$v-windows-x86_64"
  rm -rf "$d" "$tmp/winstage"; cp -R "$dist" "$d"
  mkdir -p "$tmp/winstage"
  tar -xzf "$d/pill-v$v-linux-x86_64.tar.gz" -C "$tmp/winstage"
  mv "$tmp/winstage/pill-v$v-linux-x86_64" "$tmp/winstage/$top"
  for f in pill pill-hub pill-node pill-gateway pill-shim pill-zoho-cliq pill-dropbox-sign pill-quickbooks pill-printenv pill-vm-krun pill-vm-net cua/cua-driver; do
    rm -f "$tmp/winstage/$top/$f"
    case "$f" in
      cua/cua-driver | "${blank:-}") python3 -I "$here/tests/fake-pe.py" "$tmp/winstage/$top/$f.exe" KERNEL32.dll ;;
      "${stale:-}") winprog "$tmp/winstage/$top/$f.exe" 0.1.1-redpill.1 ;;
      *) winprog "$tmp/winstage/$top/$f.exe" "$v" ;;
    esac
  done
  rm -f "$tmp/winstage/$top/lib/libkrun.so.1"
  python3 -I "$here/tests/fake-pe.py" "$tmp/winstage/$top/krun.dll" KERNEL32.dll ${3:+"$3"}
  python3 -I "$here/tests/fake-pe.py" "$tmp/winstage/$top/libkrunfw.dll" KERNEL32.dll
  [ -z "${2:-}" ] || rm -f "$tmp/winstage/$top/$2"
  tar -czf "$d/$top.tar.gz" -C "$tmp/winstage" "$top"
  python3 -I "$here/tests/fake-pe.py" "$d/pill-desktop-v$v-windows-x86_64.exe" KERNEL32.dll USER32.dll
  winsums "$d" https://releases.pill.dev
}
sums_of() { if command -v sha256sum >/dev/null 2>&1; then sha256sum "$@"; else shasum -a 256 "$@"; fi; } # <file>...: their lines
winsums() { # dir updates-from
  (cd "$1" && echo "# updates from $2" && sums_of pill-v0.1.1-redpill.2-windows-x86_64.tar.gz pill-desktop-v0.1.1-redpill.2-windows-x86_64.exe) >"$1/pill-v0.1.1-redpill.2-windows-x86_64.sums"
}
winargs=(--version 0.1.1-redpill.2 --changelog "$feed" --key "$key")
windist "$tmp/windist"
: >"$log"
exits "--include-windows on stable is refused" 2 run "${winargs[@]}" --channel stable --dist "$tmp/windist" --include-windows
says "  ... saying redpill alone" "$tmp/err" "redpill channel alone"
check "  ... no call at all" test ! -s "$log"
# With no --dry-run it is a publish as any other (the publish tests below).
for how in "--dist $tmp/windist" "--allow-dirty --build"; do
  : >"$log"
  # shellcheck disable=SC2086 # the flags split on purpose
  exits "--include-windows with no --dry-run (${how%% /*}) needs R2 keys" 1 run "${winargs[@]}" $how --include-windows
  says "  ... as any publish" "$tmp/err" "R2_ACCESS_KEY_ID is needed"
  check "  ... nothing built or signed" sh -c "! grep -Eq '^(home-rust new|pill-release sign)' '$log'"
done
exits "--dist with Windows files and no --include-windows" 0 run "${winargs[@]}" --dist "$tmp/windist" --dry-run
says "  ... leaves the installer out" "$tmp/err" "pill-desktop-v0.1.1-redpill.2-windows-x86_64.exe in --dist is left out (no --include-windows)"
says_not "  ... and the tarball" "$tmp/out" "windows-x86_64"
exits "--include-windows --dist --dry-run takes both" 0 run "${winargs[@]}" --dist "$tmp/windist" --dry-run --include-windows --feed-out "$tmp/winfeed"
says "  ... held to their sums and imports" "$tmp/out" "as their build summed them, no C runtime DLL needed, each program of this version"
says "  ... the tarball's programs to their version" "$tmp/err" "11 programs say Pill made them, what they are and their version, 0.1.1-redpill.2"
says "  ... and the installer's, not the installer itself" "$tmp/err" "2 programs say Pill made them, what they are and their version, 0.1.1-redpill.2"
says_not "  ... nothing published" "$log" "PUBLISHED"
for f in v0.1.1-redpill.2/pill-v0.1.1-redpill.2-windows-x86_64.tar.gz v0.1.1-redpill.2/pill-desktop-v0.1.1-redpill.2-windows-x86_64.exe v0.1.1-redpill.2/manifest.json.sig \
  channels/redpill.json channels/redpill.json.sig channels/redpill-whats-new.json channels/redpill-whats-new.json.sig; do
  check "  ... --feed-out keeps $f" test -f "$tmp/winfeed/$f"
done
check "  ... the channel names Windows' app" jq -e 'any(.artifacts[]; .os == "windows" and .arch == "x86_64" and .kind == "desktop")' "$tmp/winfeed/channels/redpill.json"
check "  ... and its programs" jq -e 'any(.artifacts[]; .os == "windows" and .arch == "x86_64" and .kind == "cli")' "$tmp/winfeed/channels/redpill.json"
check "  ... the sums are no release file" test ! -e "$tmp/winfeed/v0.1.1-redpill.2/pill-v0.1.1-redpill.2-windows-x86_64.sums"
# Signed with one of them left out, as an older pill-release does: refused,
# as any release file is.
for f in pill-v0.1.1-redpill.2-windows-x86_64.tar.gz pill-desktop-v0.1.1-redpill.2-windows-x86_64.exe; do
  : >"$log"
  FAKE_SIGN_DROP_ARTIFACT="$f" exits "a manifest with no $f is refused" 1 run "${winargs[@]}" --dist "$tmp/windist" --dry-run --include-windows
  says "  ... saying so" "$tmp/err" "the signed manifest leaves out $f"
  says_not "  ... publish not even as a dry run" "$log" "pill-release publish"
done
exits "--feed-out never writes into a folder with files in it" 2 run "${winargs[@]}" --dist "$tmp/windist" --dry-run --include-windows --feed-out "$tmp/winfeed"
exits "--feed-out needs --dry-run" 2 run "${winargs[@]}" --dist "$dist" --feed-out "$tmp/winfeed2"
winprog "$tmp/inside/pill-node.exe" 0.1.1-redpill.2 VCRUNTIME140.dll
exits "a program in the installer that needs the C runtime's is refused" 1 run "${winargs[@]}" --dist "$tmp/windist" --dry-run --include-windows
says "  ... naming it" "$tmp/err" "pill-node.exe: needs the C runtime's DLLs (VCRUNTIME140.dll)"
winprog "$tmp/inside/pill-node.exe" 0.1.1-redpill.1
: >"$log"
exits "a program in the installer left from another build is refused" 1 run "${winargs[@]}" --dist "$tmp/windist" --dry-run --include-windows
says "  ... naming it and its version" "$tmp/err" "pill-node.exe: says its ProductVersion is '0.1.1-redpill.1', not '0.1.1-redpill.2'"
says "  ... and where it is" "$tmp/err" "a program in it cannot ship"
says_not "  ... nothing signed" "$log" "pill-release sign"
winprog "$tmp/inside/pill-node.exe" 0.1.1-redpill.2
winprog "$tmp/inside/Pill.exe" 0.1.1
exits "  ... the app of the release it is before, too" 1 run "${winargs[@]}" --dist "$tmp/windist" --dry-run --include-windows
says "  ... naming it" "$tmp/err" "Pill.exe: says its ProductVersion is '0.1.1', not '0.1.1-redpill.2'"
rm "$tmp/inside/Pill.exe" "$tmp/inside/pill-node.exe"
exits "an installer 7z finds no app in is refused" 1 run "${winargs[@]}" --dist "$tmp/windist" --dry-run --include-windows
for f in Pill pill-node; do winprog "$tmp/inside/$f.exe" 0.1.1-redpill.2; done
# Renamed, not copied: on a case-insensitive file system (macOS's default) the
# two spellings are one file, so no folder there can hold both. By way of
# another folder, as GNU mv will not rename a file to itself.
mv "$tmp/windist/pill-v0.1.1-redpill.2-windows-x86_64.tar.gz" "$tmp/odd-case.tar.gz"
mv "$tmp/odd-case.tar.gz" "$tmp/windist/pill-v0.1.1-redpill.2-Windows-x86_64.tar.gz"
exits "a Windows file by another case is no way in" 0 run "${winargs[@]}" --dist "$tmp/windist" --dry-run
says "  ... left out as the others" "$tmp/err" "pill-v0.1.1-redpill.2-Windows-x86_64.tar.gz in --dist is left out (no --include-windows)"
exits "  ... and refused in the tarball's place" 1 run "${winargs[@]}" --dist "$tmp/windist" --dry-run --include-windows
says "  ... by its name" "$tmp/err" "pill-v0.1.1-redpill.2-Windows-x86_64.tar.gz is not one of"
windist "$tmp/windist"
printf 'x' >>"$tmp/windist/pill-desktop-v0.1.1-redpill.2-windows-x86_64.exe"
exits "an installer that is not the one summed is refused" 1 run "${winargs[@]}" --dist "$tmp/windist" --dry-run --include-windows
says "  ... naming it" "$tmp/err" "pill-desktop-v0.1.1-redpill.2-windows-x86_64.exe is not the one its build summed"
windist "$tmp/windist"; rm "$tmp/windist/pill-v0.1.1-redpill.2-windows-x86_64.sums"
exits "Windows files with no sums are refused" 1 run "${winargs[@]}" --dist "$tmp/windist" --dry-run --include-windows
windist "$tmp/windist"; rm "$tmp/windist/pill-desktop-v0.1.1-redpill.2-windows-x86_64.exe"
exits "a tarball with no installer is refused" 1 run "${winargs[@]}" --dist "$tmp/windist" --dry-run --include-windows
says "  ... saying what is missing" "$tmp/err" "no pill-desktop-v0.1.1-redpill.2-windows-x86_64.exe"
windist "$tmp/windist" "" VCRUNTIME140.dll
exits "a DLL that needs the C runtime's is refused" 1 run "${winargs[@]}" --dist "$tmp/windist" --dry-run --include-windows
says "  ... naming both" "$tmp/err" "krun.dll: needs the C runtime's DLLs (VCRUNTIME140.dll)"
stale=pill-hub windist "$tmp/windist"
: >"$log"
exits "a program in the tarball left from another build is refused" 1 run "${winargs[@]}" --dist "$tmp/windist" --dry-run --include-windows
says "  ... naming it and its version" "$tmp/err" "pill-hub.exe: says its ProductVersion is '0.1.1-redpill.1', not '0.1.1-redpill.2'"
says "  ... and where it is" "$tmp/err" "a program in v0.1.1-redpill.2's Windows tarball cannot ship"
says_not "  ... nothing signed" "$log" "pill-release sign"
blank=pill-shim windist "$tmp/windist"
exits "  ... and one that does not say whose it is" 1 run "${winargs[@]}" --dist "$tmp/windist" --dry-run --include-windows
says "  ... naming it" "$tmp/err" "pill-shim.exe: has no version resource"
windist "$tmp/windist"
python3 -I "$here/tests/fake-pe.py" "$tmp/windist/pill-desktop-v0.1.1-redpill.2-windows-x86_64.exe" KERNEL32.dll VCRUNTIME140.dll
winsums "$tmp/windist" https://releases.pill.dev
exits "an installer that itself needs the C runtime's is refused" 1 run "${winargs[@]}" --dist "$tmp/windist" --dry-run --include-windows
says "  ... naming it" "$tmp/err" "pill-desktop-v0.1.1-redpill.2-windows-x86_64.exe: needs the C runtime's DLLs (VCRUNTIME140.dll)"
for missing in krun.dll libkrunfw.dll pill-vm-net.exe cua/cua-driver.exe; do
  windist "$tmp/windist" "$missing"
  exits "a Windows tarball with no $missing is refused" 1 run "${winargs[@]}" --dist "$tmp/windist" --dry-run --include-windows
  says "  ... naming it" "$tmp/err" "has no $missing"
done
windist "$tmp/windist"; winsums "$tmp/windist" http://127.0.0.1:8899
exits "an app built to look elsewhere for updates is taken for a test" 0 run "${winargs[@]}" --dist "$tmp/windist" --dry-run --include-windows
says "  ... and said" "$tmp/err" "looks for its updates at http://127.0.0.1:8899"
# The check alone, as a publish and as a dry run make it. The sums are out of
# the folder by then, as a run moves them.
check_dist_of() { # dry
  mv "$tmp/winonly/pill-v0.1.1-redpill.2-windows-x86_64.sums" "$tmp/winonly.sums" 2>/dev/null
  (cd "$tmp" && bash -c '. "$1"; check_windows_dist "$2" 0.1.1-redpill.2 "$2.sums" "$3"' _ "$script" "$tmp/winonly" "$1")
}
rm -rf "$tmp/winonly"; mkdir "$tmp/winonly"
cp "$tmp/windist/"*-windows-x86_64.tar.gz "$tmp/windist/"*-windows-x86_64.exe "$tmp/winonly/"
winsums "$tmp/winonly" http://127.0.0.1:8899
exits "  ... never when it is no dry run" 1 check_dist_of 0
says "  ... said" "$tmp/err" "looks for its updates at http://127.0.0.1:8899: for a test, never a release"
exits "  ... as it is in one" 0 check_dist_of 1
winsums "$tmp/winonly" https://releases.pill.dev
exits "  ... one that looks at the live site passes both" 0 check_dist_of 0
# Its two names written one at a time: a reader that ended at the first would
# leave the second's writer a closed pipe, and the tarball called not Windows'.
slow_names_dist() {
  (cd "$tmp" && bash -c '. "$1"
    windows_files() { printf "%s\n" "pill-v$1-windows-x86_64.tar.gz"; sleep 0.2; printf "%s\n" "pill-desktop-v$1-windows-x86_64.exe"; }
    check_windows_dist "$2" 0.1.1-redpill.2 "$2.sums" 0' _ "$script" "$tmp/winonly")
}
exits "  ... however slowly its files' names are read" 0 slow_names_dist
PATH="$no7z" exits "with no 7-Zip the installer is not passed for a publish" 1 check_dist_of 0
says "  ... saying what is needed" "$tmp/err" "no 7-Zip (7z or 7zz) here to check v0.1.1-redpill.2's Windows installer with"
PATH="$no7z" exits "  ... a dry run goes on" 0 check_dist_of 1
says "  ... and says so" "$tmp/err" "notice: no 7-Zip (7z or 7zz) here"
PATH="$tmp/7zz:$no7z" exits "7-Zip by its other name, 7zz, will do" 0 check_dist_of 0
says_not "  ... with no notice" "$tmp/err" "no 7-Zip"
mv "$tmp/inside/Pill.exe" "$tmp/Pill.exe"
PATH="$tmp/7zz:$no7z" exits "  ... and is what looks in the installer" 1 check_dist_of 0
mv "$tmp/Pill.exe" "$tmp/inside/Pill.exe"
exits "--print-job --include-windows" 0 run "${winargs[@]}" --allow-dirty --print-job --include-windows
cp "$tmp/out" "$tmp/pjw.out"
says "  ... a job of its own for Windows" "$tmp/out" "build_script windows-all"
says "  ... shipped with them" "$tmp/out" "--include-windows"
ship_line="$(grep -F 'pill/scripts/pill-redpill-release --version 0.1.1-redpill.2 --dist' "$tmp/out")"
holds "  ... on the ship line" grep -qF -- " --include-windows" <<<"$ship_line"
holds "  ... which publishes: no --dry-run, no --feed-out" sh -c '[ -n "$1" ] && ! printf "%s" "$1" | grep -Eq -- "--(dry-run|feed-out)"' _ "$ship_line"
# One pull holds 384 MiB (SANDBOX_ARCHIVE_MOST), less than the tarball and the
# installer together: one build, its sandbox kept, and a pull for each.
win_jobs_ok() { # file: its Windows jobs, held to what job_start takes
  python3 -I - "$1" <<'PY'
import re, sys
text = open(sys.argv[1], encoding="utf-8").read()
at, v = ".pill-redpill-out/ship/dist/", "0.1.1-redpill.2"
jobs = re.findall(r'^  job_start\(command: "(.*)",\n    sandbox: \{(.*)\}(?:\)|,\n    secrets: (\{.*\})\))$', text, re.M)
jobs = [j for j in jobs if "windows" in j[0] + j[1]]
assert len(jobs) == 2, jobs
(build, kept, secrets), (again, inside, none) = jobs
pulls = [re.findall(r'"([^"]*)"', re.search(r'pull: \{paths: \[(.*?)\], to: "<dir>"\}', box).group(1)) for box in (kept, inside)]
assert pulls == [[f"{at}pill-v{v}-windows-x86_64.tar.gz", f"{at}pill-v{v}-windows-x86_64.sums"], [f"{at}pill-desktop-v{v}-windows-x86_64.exe"]], pulls
assert "build_script windows-all" in build and "build_script" not in again
# The build alone is given secrets: the release's own job's.
assert not none and text.count(f"    secrets: {secrets})\n") == 2, secrets
num = lambda box, name: int(re.search(rf"\b{name}: (\d+)", box).group(1))
# A new sandbox outlives its job and its pull (900 s), with room after the
# slowest build for the second job and its own.
assert "keep: true" in kept and num(kept, "ttl_s") <= 28800
assert num(kept, "ttl_s") >= num(kept, "timeout_s") + 900 + num(inside, "timeout_s") + 900
# One already running is sent nothing, and takes none of what makes one.
assert inside.startswith('sandbox: "<sandbox>", upload: false, ')
assert not re.search(r"\b(folder|size|keep|ttl_s|image|from|snapshots):", inside), inside
PY
}
holds "  ... one build, kept, and a pull each for its two big files" win_jobs_ok "$tmp/pjw.out"
says "  ... its sandbox ended after" "$tmp/pjw.out" 'sandbox_destroy(sandbox: "<sandbox>")'
# The second's command, run as printed in the work folder the build left, and
# what both pulls name brought back: a --dist the ship run takes.
sed -n 's/^  job_start(command: "\(cd .*sha256sum -c .*\)",$/\1/p' "$tmp/pjw.out" >"$tmp/pjw.second"
mkdir -p "$tmp/sums-bin"
if ! command -v sha256sum >/dev/null 2>&1; then # macOS: the sandbox's own tool, stood in for
  printf '#!/bin/sh\nexec shasum -a 256 "$@"\n' >"$tmp/sums-bin/sha256sum"
  chmod +x "$tmp/sums-bin/sha256sum"
fi
win_second() { (cd "$tmp/winbox" && PATH="$PATH:$tmp/sums-bin" sh -e "$tmp/pjw.second"); }
windist "$tmp/windist"
rm -rf "$tmp/winbox" "$tmp/winlanded"
mkdir -p "$tmp/winbox/.pill-redpill-out/ship/dist" "$tmp/winlanded"
cp "$tmp/windist/"*-windows-x86_64.* "$tmp/winbox/.pill-redpill-out/ship/dist/"
exits "the second Windows job, run as printed" 0 win_second
says "  ... checks the tarball" "$tmp/out" "pill-v0.1.1-redpill.2-windows-x86_64.tar.gz: OK"
says "  ... and the installer" "$tmp/out" "pill-desktop-v0.1.1-redpill.2-windows-x86_64.exe: OK"
grep -oE '"\.pill-redpill-out/ship/dist/[^"]*-windows-x86_64\.[^"]*"' "$tmp/pjw.out" | tr -d '"' | while IFS= read -r f; do
  tar -C "$tmp/winbox" -cf - "$f" | tar -C "$tmp/winlanded" -xf -
done
holds "  ... both pulls bring back all the build made, byte for byte" diff -r "$tmp/winbox" "$tmp/winlanded"
cp "$dist"/pill-v*.tar.gz "$tmp/winlanded/.pill-redpill-out/ship/dist/"
exits "  ... which ships as one --dist" 0 run "${winargs[@]}" --dist "$tmp/winlanded/.pill-redpill-out/ship/dist" --dry-run --include-windows
says "  ... held to their sums" "$tmp/out" "as their build summed them, no C runtime DLL needed"
printf 'x' >>"$tmp/winbox/.pill-redpill-out/ship/dist/pill-desktop-v0.1.1-redpill.2-windows-x86_64.exe"
exits "  ... a file changed since the build fails it" 1 win_second
exits "--print-job without it" 0 run "${winargs[@]}" --allow-dirty --print-job
says_not "  ... says nothing of Windows" "$tmp/out" "windows"

# ------------------------------------- --allow-missing: a dry run's alone
# A real release ships every program it builds (Cua Driver in cua/ and the
# VM's helpers too, which check_tarballs requires of all but an
# --allow-missing dry run): --allow-missing without --dry-run is refused
# before anything runs, a build or a ship of --dist.
: >"$log"
exits "--allow-missing without --dry-run is refused (a build)" 2 run --version 0.1.1-redpill.2 --changelog "$feed" --key "$key" --allow-dirty --allow-missing
says "  ... saying it needs --dry-run" "$tmp/err" "--allow-missing needs --dry-run"
says "  ... and that nothing was built" "$tmp/err" "nothing was built"
check "  ... no call at all" test ! -s "$log"
: >"$log"
exits "--allow-missing --build without --dry-run is refused" 2 run --version 0.1.1-redpill.2 --changelog "$feed" --key "$key" --allow-dirty --build --allow-missing
says "  ... saying it needs --dry-run" "$tmp/err" "--allow-missing needs --dry-run"
check "  ... no call at all" test ! -s "$log"
: >"$log"
exits "--allow-missing without --dry-run is refused (a ship of --dist)" 2 run --version 0.1.1-redpill.2 --changelog "$feed" --dist "$dist" --key "$key" --allow-missing
says "  ... saying it needs --dry-run" "$tmp/err" "--allow-missing needs --dry-run"
check "  ... no call at all" test ! -s "$log"
: >"$log"
exits "--allow-missing --dry-run with --dist is taken" 0 run --version 0.1.1-redpill.2 --changelog "$feed" --dist "$dist" --key "$key" --allow-missing --dry-run
says "  ... a dry run's publish" "$log" "--dry-run"
says_not "  ... nothing published" "$log" "PUBLISHED"
: >"$log"; rm -f "$tmp/box/allow-missing"
exits "--allow-missing --dry-run --build is taken" 0 run --version 0.1.1-redpill.2 --changelog "$feed" --key "$key" --allow-dirty --build --allow-missing --dry-run
holds "  ... the builder told it may leave programs out" grep -qxF 1 "$tmp/box/allow-missing"
: >"$log"; rm -f "$tmp/box/allow-missing"
exits "a dry-run build without --allow-missing" 0 run --version 0.1.1-redpill.2 --changelog "$feed" --key "$key" --allow-dirty --build --dry-run
holds "  ... the builder told to leave none out" grep -qxF 0 "$tmp/box/allow-missing"
# What the builder left out (as a build under PILL_PACKAGE_ALLOW_MISSING=1
# does): an --allow-missing dry run takes it, anything else refuses it.
run_missing() { # missing args...: run, the builder leaving out <missing>
  local m="$1"; shift
  (export FAKE_LINUX_MISSING="$m"; run "$@")
}
: >"$log"
exits "an --allow-missing dry-run build that left out Cua Driver and the VM's helpers is taken" 0 run_missing "cua/cua-driver pill-vm-krun pill-vm-net lib/libkrun.so.1" \
  --version 0.1.1-redpill.2 --changelog "$feed" --key "$key" --allow-dirty --build --allow-missing --dry-run
says "  ... saying they were not required" "$tmp/out" "Cua Driver and the VM's helpers not required (--allow-missing dry run)"
for missing in cua/cua-driver pill-vm-krun lib/libkrun.so.1; do
  : >"$log"
  exits "a dry-run build (no --allow-missing) that gave no $missing is refused" 1 run_missing "$missing" \
    --version 0.1.1-redpill.2 --changelog "$feed" --key "$key" --allow-dirty --build --dry-run
  says "  ... naming it" "$tmp/err" "has no $missing"
  says_not "  ... before sums" "$log" "pill-release sums"
done
check "--help: --allow-missing needs --dry-run" sh -c "bash '$script' --help | grep -qF -- '--allow-missing       needs --dry-run'"


# A checkout whose commit carries the harness pins: a publish of --dist
# names it (--commit) for the harness smoke gate.
smokegit="$tmp/smokegit"
mkdir -p "$smokegit/pill/packaging"
cp "$here/../packaging/harness-pins.json" "$smokegit/pill/packaging/harness-pins.json"
git -C "$smokegit" init -q
git -C "$smokegit" add pill/packaging/harness-pins.json
git -C "$smokegit" -c user.email=t@example.com -c user.name=t -c commit.gpgsign=false commit -q -m pins
smoke_sha="$(git -C "$smokegit" rev-parse HEAD)"
smoke_sha12="$(printf '%s' "$smoke_sha" | cut -c1-12)"
# A --dist built from that commit: its web app says v<version>+<sha12>, as
# the harness smoke gate requires of a published --dist.
pubdist="$tmp/pubdist"
rm -rf "$pubdist"; cp -R "$dist" "$pubdist"
mkdist "$pubdist" 0.1.1-redpill.2 linux-x86_64 "0.1.1-redpill.2+$smoke_sha12"
# --------------------------------------------- which pill-release it runs
# A checkout with a pill-release built in it, and another on PATH: each logs
# itself, and says the version its own variable holds.
rc_repo="$tmp/built"
mkdir -p "$rc_repo/pill/scripts" "$rc_repo/pill/target/release" "$tmp/pathbin"
cp "$script" "$rc_repo/pill/scripts/"
for w in checkout path given env; do
  case "$w" in checkout) at="$rc_repo/pill/target/release/pill-release" ;; path) at="$tmp/pathbin/pill-release" ;; *) at="$tmp/pill-release-$w" ;; esac
  cat >"$at" <<STUB
#!/usr/bin/env bash
echo "ran $w" >>"\$CALLS"
FAKE_PILL_RELEASE_VERSION="\${FAKE_VERSION_$w:-0.1.0}" exec '$bin/pill-release' "\$@"
STUB
  chmod +x "$at"
done
rc_run() { # [VAR=value...] [-- args...]: the version it would cut
  local -a vars=()
  while [ $# -gt 0 ] && [ "$1" != -- ]; do vars+=("$1"); shift; done
  [ $# = 0 ] || shift
  env -u PILL_RELEASE_BIN -u PILL_RELEASES_BASE HOME="$tmp/home" PATH="$tmp/pathbin:$bin:$PATH" CALLS="$log" ${vars[@]+"${vars[@]}"} \
    bash "$rc_repo/pill/scripts/pill-redpill-release" "$@" --print-next --changelog "$feed"
}
only_ran() { # who: every call was to it, and there was one
  [ "$(grep '^ran ' "$log" | sort -u)" = "ran $1" ]
}
: >"$log"
exits "pill-release: the checkout's own and one on PATH" 0 rc_run
holds "  ... the checkout's runs" only_ran checkout
: >"$log"
exits "  ... an old one on PATH does not matter" 0 rc_run FAKE_VERSION_path=0.0.9
holds "  ... never run" only_ran checkout
: >"$log"
exits "  ... PILL_RELEASE_BIN before both" 0 rc_run PILL_RELEASE_BIN="$tmp/pill-release-env"
holds "  ... it runs" only_ran env
: >"$log"
exits "  ... --pill-release before all" 0 rc_run PILL_RELEASE_BIN="$tmp/pill-release-env" -- --pill-release "$tmp/pill-release-given"
holds "  ... it runs" only_ran given
# Whichever it is, an old one is refused by name, before it is used.
for w in checkout env given; do
  case "$w" in
    checkout) at="$rc_repo/pill/target/release/pill-release"; set -- ;;
    env) at="$tmp/pill-release-env"; set -- PILL_RELEASE_BIN="$at" ;;
    given) at="$tmp/pill-release-given"; set -- -- --pill-release "$at" ;;
  esac
  : >"$log"
  exits "  ... an old one is refused ($w)" 1 rc_run "FAKE_VERSION_$w=0.0.9" "$@"
  says "  ... by name" "$tmp/err" "$at is pill-release 0.0.9, older than 0.1.0 (pill/Cargo.toml)"
  holds "  ... nothing else run" test "$(grep -v '^ran ' "$log")" = "pill-release --version"
done
set --
mv "$rc_repo/pill/target/release/pill-release" "$tmp/pill-release-checkout"
: >"$log"
exits "  ... PATH's when the checkout has none" 0 rc_run
holds "  ... it runs" only_ran path
: >"$log"
exits "  ... an old one is refused (path)" 1 rc_run FAKE_VERSION_path=0.0.9
says "  ... by name" "$tmp/err" "$tmp/pathbin/pill-release is pill-release 0.0.9, older than 0.1.0 (pill/Cargo.toml)"
# Said or not, before a build, the live channel or a signature.
old_pr() { # name says VAR=value
  local how
  for how in "--build --allow-dirty" "--dist $dist --dry-run"; do
    : >"$log"
    # shellcheck disable=SC2086 # the flags split on purpose
    exits "pill-release --version $1 (${how%% *}): refused" 1 env "$3" R2_ACCESS_KEY_ID=a R2_SECRET_ACCESS_KEY=b R2_ENDPOINT=https://r2.test \
      HOME="$tmp/home" PATH="$bin:$PATH" CALLS="$log" PILL_HOME_RUST="$bin/home-rust" FAKE_BOX="$tmp/box" \
      bash "$script" --pill-release "$bin/pill-release" --version 0.1.1-redpill.2 --changelog "$feed" --key "$key" $how
    says "  ... naming it" "$tmp/err" "$bin/pill-release $2"
    says "  ... and the fix" "$tmp/err" "cd pill && cargo build --release --locked -p pill-release"
    holds "  ... with nothing done" test "$(cat "$log")" = "pill-release --version"
  done
}
old_pr "0.0.9" "is pill-release 0.0.9, older than 0.1.0" FAKE_PILL_RELEASE_VERSION=0.0.9
old_pr "0.0.9-redpill.7" "is pill-release 0.0.9, older than 0.1.0" FAKE_PILL_RELEASE_VERSION=0.0.9-redpill.7
old_pr "of no version" "--version says no version (pill-release X.Y.Z) but 'pill-release unknown'" FAKE_PILL_RELEASE_VERSION=unknown
old_pr "of two numbers" "--version says no version (pill-release X.Y.Z) but 'pill-release 1.0'" FAKE_PILL_RELEASE_VERSION=1.0
old_pr "failing" "--version failed" FAKE_PILL_RELEASE_VERSION_RC=1
version_ok() { env "FAKE_PILL_RELEASE_VERSION=$1" CALLS="$log" bash -c '. "$1"; check_pill_release_version "$2"' _ "$script" "$bin/pill-release"; }
for v in 0.1.0 0.1.1 0.10.0 1.0.0 0.1.0-redpill.3 0.1.0+abc; do check "pill-release $v is new enough for 0.1.0" version_ok "$v"; done
# The renderers source the script for that check, in whatever environment
# they are run: one with no HOME and no XDG_CACHE_HOME too.
check "sourced under set -u with no HOME" env -i PATH="$PATH" CALLS="$log" PILL_REDPILL_CARGO_TOML="$cargo" bash -c 'set -u; . "$1"; check_pill_release_version "$2"' _ "$script" "$bin/pill-release"
holds "  ... nothing said of it" test ! -s "$tmp/err"
exits "a run with no HOME is refused" 2 env -i PATH="$bin:$PATH" CALLS="$log" bash "$script" --version 0.1.1-redpill.2 --changelog "$feed" --dry-run
says "  ... by name" "$tmp/err" "pill-redpill-release: HOME is not set"

# ---------------------------------------- the signed manifest, whole
# sign exits 0 having left a file out, as a pill-release of this version but
# an older commit does: no dry run passes and nothing is published.
vmi=pill-vm-image-v0.1.1-redpill.2-linux-x86_64.tar.gz
half_signed() { # name says VAR=value
  : >"$log"
  exits "$1: a dry run fails" 1 env "$3" HOME="$tmp/home" PATH="$bin:$PATH" CALLS="$log" \
    bash "$script" --pill-release "$bin/pill-release" --version 0.1.1-redpill.2 --changelog "$feed" --dist "$dist" --key "$key" --dry-run
  says "  ... saying so" "$tmp/err" "$2"
  says "  ... and to rebuild pill-release" "$tmp/err" "cd pill && cargo build --release --locked -p pill-release"
  says "  ... it was signed" "$log" "pill-release sign v0.1.1-redpill.2"
  says_not "  ... --dist's files, where they were, not kept again" "$tmp/err" "files are kept"
  says_not "  ... publish not even as a dry run" "$log" "pill-release publish"
  : >"$log"
  exits "$1: a publish fails" 1 env "$3" R2_ACCESS_KEY_ID=a R2_SECRET_ACCESS_KEY=b R2_ENDPOINT=https://r2.test \
    HOME="$tmp/home" PATH="$bin:$PATH" CALLS="$log" PILL_HARNESS_SMOKE_GIT="$smokegit" \
    bash "$script" --pill-release "$bin/pill-release" --version 0.1.1-redpill.2 --changelog "$feed" --dist "$pubdist" --key "$key" --commit "$smoke_sha"
  says "  ... saying so" "$tmp/err" "$2"
  says "  ... it was signed" "$log" "pill-release sign v0.1.1-redpill.2"
  says_not "  ... nothing published" "$log" "pill-release publish"
}
run_with() { # VAR=value args...: run, with it set
  ( export "${1?}"; shift; run "$@" )
}
half_signed "a manifest with no web UI" "leaves out pill-web-ui-v0.1.1-redpill.2.zip" FAKE_SIGN_DROP_WEB_UI=1
says "  ... pill-release's own line is there to read" "$tmp/err" "pill-release: pill-web-ui-v0.1.1-redpill.2.zip is not a release artifact of v0.1.1-redpill.2; left out of the manifest"
half_signed "a manifest with no Linux tarball" "leaves out pill-v0.1.1-redpill.2-linux-x86_64.tar.gz" FAKE_SIGN_DROP_ARTIFACT=pill-v0.1.1-redpill.2-linux-x86_64.tar.gz
half_signed "a manifest with no x86_64 guest image" "leaves out $vmi" "FAKE_SIGN_DROP_ARTIFACT=$vmi"
half_signed "a manifest with another web UI's SHA-256" "gives pill-web-ui-v0.1.1-redpill.2.zip the SHA-256 $(printf '%064d' 0)" FAKE_SIGN_BAD_WEB_UI_SHA=1
half_signed "a manifest naming the web UI twice" "names pill-web-ui-v0.1.1-redpill.2.zip more than once" FAKE_SIGN_DUP_WEB_UI=1
# A sign or a verify that fails says so, and --dist's own files stay put.
for how in "FAKE_SIGN_RC=1 pill-release sign failed" "FAKE_VERIFY_RC=1 the signed manifest does not verify"; do
  : >"$log"
  exits "--dist, ${how%% *}: nothing ships" 1 run_with "${how%% *}" --version 0.1.1-redpill.2 --changelog "$feed" --dist "$dist" --key "$key" --dry-run
  holds "  ... said, and no more" grep -qx "pill-redpill-release: ${how#* }" "$tmp/err"
  says_not "  ... --dist's files not kept again" "$tmp/err" "files are kept"
  says_not "  ... publish not even as a dry run" "$log" "pill-release publish"
done
half_signed "a manifest with no min_native_version" "min_native_version is none, not $(jq -r .min_native_version "$here/../mobile/ota-compat.json")" FAKE_SIGN_DROP_MIN_NATIVE=1

# check_signed_manifest itself, sourced: a folder with a file of each kind.
sm="$tmp/signed"
mkdir -p "$sm"
for f in pill-v1.2.3-redpill.4-linux-x86_64.tar.gz pill-v1.2.3-redpill.4-macos-aarch64.tar.gz pill-web-ui-v1.2.3-redpill.4.zip \
  pill-vm-image-v1.2.3-redpill.4-linux-aarch64.tar.gz pill-vm-source-v1.2.3-redpill.4-linux-aarch64.json pill-vm-gpl-sources-v1.2.3-redpill.4-linux-aarch64.tar \
  pill-v1.2.3-redpill.4-windows-x86_64.zip pill-desktop-v1.2.3-redpill.4-macos-universal.tar.gz pill-desktop-v1.2.3-redpill.4-windows-x86_64.exe \
  Pill-v1.2.3-redpill.4-macos-universal.dmg Pill-v1.2.3-redpill.4-windows-x86_64.msi Pill-v1.2.3-redpill.4-linux-x86_64.AppImage \
  Pill-v1.2.3-redpill.4-linux-x86_64.deb Pill-v1.2.3-redpill.4-linux-x86_64.rpm; do
  printf '%s' "$f" >"$sm/$f"
done
CALLS=/dev/null "$bin/pill-release" sign v1.2.3-redpill.4 --channel redpill --dist "$sm" --seq 3 --key "$key" --whats-new "$tmp/signed-feed" --min-native-version 1.0.2 >/dev/null 2>&1 || bad "the stand-in signs $sm"
cp "$sm/manifest.json" "$tmp/signed.json"
signed_ok() { bash -c '. "$1"; check_signed_manifest "$2" 1.2.3-redpill.4 "$3"' _ "$script" "$sm" "${1-1.0.2}"; }
check "check_signed_manifest: every file named" signed_ok
check "  ... no min_native_version asked for" signed_ok ""
exits "  ... another one asked for" 1 signed_ok 1.0.3
says "  ... naming both" "$tmp/err" "min_native_version is 1.0.2, not 1.0.3"
for f in "$sm"/[Pp]ill-*; do
  jq --arg n "$(basename "$f")" 'del(.artifacts[] | select(.name == $n))' "$tmp/signed.json" >"$sm/manifest.json"
  exits "  ... $(basename "$f") left out" 1 signed_ok
  says "  ... named" "$tmp/err" "leaves out $(basename "$f")"
done
# What pill-release signs by no name, it leaves out rightly.
cp "$tmp/signed.json" "$sm/manifest.json"
for f in pill-v1.2.3-redpill.4-windows-x86_64.sums pill-desktop-v1.2.3-redpill.4-linux-x86_64.exe notes.txt; do echo x >"$sm/$f"; done
check "  ... a file of no release's name beside them" signed_ok
rm "$sm/pill-v1.2.3-redpill.4-windows-x86_64.sums" "$sm/pill-desktop-v1.2.3-redpill.4-linux-x86_64.exe" "$sm/notes.txt"
edited() { # name jq-filter says
  jq "$2" "$tmp/signed.json" >"$sm/manifest.json"
  exits "  ... $1" 1 signed_ok
  says "  ... said" "$tmp/err" "$3"
}
edited "a tarball named twice" '.artifacts += [.artifacts[] | select(.name | startswith("pill-v1.2.3-redpill.4-linux"))]' "names pill-v1.2.3-redpill.4-linux-x86_64.tar.gz more than once"
edited "a second web-ui of another name" '.artifacts += [{name: "pill-web-ui-v1.2.3-redpill.3.zip", kind: "web-ui", os: "any", arch: "any"}]' "has 2 web-ui artifacts"
edited "the web UI of another kind" '(.artifacts[] | select(.kind == "web-ui") | .kind) = "cli"' "has 0 web-ui artifacts"
edited "the web UI for one os" '(.artifacts[] | select(.kind == "web-ui") | .os) = "linux"' "web-ui artifact is pill-web-ui-v1.2.3-redpill.4.zip for linux/any"
edited "the web UI for one arch" '(.artifacts[] | select(.kind == "web-ui") | .arch) = "x86_64"' "web-ui artifact is pill-web-ui-v1.2.3-redpill.4.zip for any/x86_64"
edited "the web UI with no SHA-256" 'del(.artifacts[] | select(.kind == "web-ui") | .sha256)' "the SHA-256 null"
edited "no artifacts at all" 'del(.artifacts)' "lists no artifacts by name"
printf 'not json' >"$sm/manifest.json"
exits "  ... no JSON" 1 signed_ok
rm "$sm/manifest.json"
exits "  ... no manifest" 1 signed_ok
says "  ... said" "$tmp/err" "is not there or lists no artifacts by name"
cp "$tmp/signed.json" "$sm/manifest.json"
rm "$sm/pill-web-ui-v1.2.3-redpill.4.zip"
exits "  ... no web UI among the files" 1 signed_ok
says "  ... said" "$tmp/err" "pill-web-ui-v1.2.3-redpill.4.zip is not among the release's files"

# ------------------------------------------------------------- publish
: >"$log"
exits "publish needs R2 keys" 1 run --version 0.1.1-redpill.2 --changelog "$feed" --dist "$dist" --key "$key"
says "  ... says so" "$tmp/err" "R2_ACCESS_KEY_ID is needed"
says_not "  ... nothing signed" "$log" "pill-release sign"
: >"$log"
exits "publish with R2 keys from the keychain" 0 env FAKE_R2_R2_ACCESS_KEY_ID=AKIDTEST FAKE_R2_R2_SECRET_ACCESS_KEY=SECRETR2VALUE FAKE_R2_R2_ENDPOINT=https://r2.test \
  HOME="$tmp/home" PATH="$bin:$PATH" CALLS="$log" PILL_HOME_RUST="$bin/home-rust" FAKE_BOX="$tmp/box" PILL_HARNESS_SMOKE_GIT="$smokegit" \
  bash "$script" --pill-release "$bin/pill-release" --version 0.1.1-redpill.2 --changelog "$feed" --dist "$pubdist" --key "$key" --r2-keychain pill-r2-test --commit "$smoke_sha"
says "  ... published" "$log" "PUBLISHED publish v0.1.1-redpill.2 --dist"
says "  ... with the What's New" "$log" "--whats-new"
says_not "  ... not to GitHub" "$log" "--github-release"
says_not "  ... the R2 secret never printed" "$tmp/out" "SECRETR2VALUE"
says_not "  ... nor on stderr" "$tmp/err" "SECRETR2VALUE"
says "  ... AWS_* are the R2 keys" "$log" "publish-env AWS_ACCESS_KEY_ID=AKIDTEST AWS_SESSION_TOKEN=unset AWS_PROFILE=unset AWS_DEFAULT_REGION=auto"
says "  ... the commit it was built from past the brand icon gate" "$tmp/out" "icons:     $smoke_sha passes the brand icon gate"
holds "  ... as that commit has it, before it is signed" sh -c 'grep -q "^brand-icons-tree pill " "$1" && [ "$(grep -n "^brand-icons-tree" "$1" | cut -d: -f1)" -lt "$(grep -n "^pill-release sign" "$1" | cut -d: -f1)" ]' _ "$log"
holds "  ... handed no secret" sh -c '! grep "^brand-icons " "$1" | grep -vq " secrets=$"' _ "$log"
# Windows' files, published only when asked for, each named in the manifest
# and there to upload.
dist="$pubdist" windist "$tmp/winpub"
winpub=(env R2_ACCESS_KEY_ID=a R2_SECRET_ACCESS_KEY=b R2_ENDPOINT=https://r2.test HOME="$tmp/home" PATH="$bin:$PATH" CALLS="$log" PILL_HARNESS_SMOKE_GIT="$smokegit"
  bash "$script" --pill-release "$bin/pill-release" "${winargs[@]}" --dist "$tmp/winpub" --commit "$smoke_sha")
: >"$log"
exits "publish --include-windows" 0 "${winpub[@]}" --include-windows
says "  ... published" "$log" "PUBLISHED publish v0.1.1-redpill.2 --dist"
says "  ... held to their sums and imports" "$tmp/out" "as their build summed them, no C runtime DLL needed"
signed_files="$(sed -n 's/^dist-files=//p' "$log")"
for f in pill-v0.1.1-redpill.2-windows-x86_64.tar.gz pill-desktop-v0.1.1-redpill.2-windows-x86_64.exe; do
  holds "  ... with $f" grep -qF -- " $f " <<<" $signed_files"
done
holds "  ... never the sums" sh -c '[ -n "$1" ] && case "$1" in *windows-x86_64.sums*) exit 1 ;; esac' _ "$signed_files"
: >"$log"
exits "  ... without the flag, published" 0 "${winpub[@]}"
says "  ... published" "$log" "PUBLISHED publish v0.1.1-redpill.2 --dist"
signed_files="$(sed -n 's/^dist-files=//p' "$log")"
holds "  ... with nothing of Windows" sh -c '[ -n "$1" ] && case "$1" in *windows*) exit 1 ;; esac' _ "$signed_files"
: >"$log"
FAKE_SIGN_DROP_ARTIFACT=pill-desktop-v0.1.1-redpill.2-windows-x86_64.exe exits "  ... a manifest with no installer is refused" 1 "${winpub[@]}" --include-windows
says_not "  ... nothing published" "$log" "PUBLISHED"
: >"$log"
exits "  ... with no 7-Zip here is refused" 1 "${winpub[@]/#PATH=*/PATH=$bin:$no7z}" --include-windows
says "  ... before anything is built" "$tmp/err" "7-Zip (7z or 7zz) is needed to publish with --include-windows"
check "  ... no call to sign or publish" sh -c "! grep -Eq '^(home-rust new|pill-release sign)|PUBLISHED' '$log'"
: >"$log"
exits "  ... which a publish without Windows does not need" 0 "${winpub[@]/#PATH=*/PATH=$bin:$no7z}"
says "  ... published" "$log" "PUBLISHED publish v0.1.1-redpill.2 --dist"
winsums "$tmp/winpub" https://test.invalid
: >"$log"
exits "  ... an app that looks elsewhere for its updates is refused" 1 "${winpub[@]}" --include-windows
says "  ... saying where" "$tmp/err" "looks for its updates at https://test.invalid: for a test, never a release"
says_not "  ... nothing signed" "$log" "pill-release sign"
says_not "  ... nothing published" "$log" "PUBLISHED"
for off in FAKE_ICONS_RC FAKE_ICONS_COMMIT_RC; do
  : >"$log"
  exits "brand icons: a publish that does not pass is refused ($off)" 1 env $off=1 R2_ACCESS_KEY_ID=a R2_SECRET_ACCESS_KEY=b R2_ENDPOINT=https://r2.test \
    HOME="$tmp/home" PATH="$bin:$PATH" CALLS="$log" PILL_HARNESS_SMOKE_GIT="$smokegit" \
    bash "$script" --pill-release "$bin/pill-release" --version 0.1.1-redpill.2 --changelog "$feed" --dist "$pubdist" --key "$key" --commit "$smoke_sha"
  says "  ... saying so" "$tmp/err" "check-brand-icons.mjs (above): repair and commit it; nothing was built, signed or uploaded"
  says_not "  ... nothing signed" "$log" "pill-release sign"
done
icons_unseen="the brand icons --dist was built with are not checked"
says_not "  ... its commit checked, so no notice" "$tmp/err" "$icons_unseen"
exits "brand icons: a dry run of a --dist whose commit is not in the checkout goes on" 0 run --version 0.1.1-redpill.2 --changelog "$feed" --key "$key" --dist "$dist" --dry-run --commit 0000000000000000000000000000000000000001
says "  ... saying that commit's were not checked" "$tmp/err" "$icons_unseen: 0000000000000000000000000000000000000001 is not in "
exits "brand icons: ... as does one with no --commit" 0 run --version 0.1.1-redpill.2 --changelog "$feed" --key "$key" --dist "$dist" --dry-run
says "  ... saying so" "$tmp/err" "$icons_unseen: no --commit says what it was built from"
for how in --dry-run "--dry-run --build --allow-dirty" "--dry-run --dist $dist" "--print-job --allow-dirty" "--build --allow-dirty"; do
  : >"$log"
  # shellcheck disable=SC2086 # the flags split on purpose
  exits "brand icons: ... and every other run (${how%% /*})" 1 env FAKE_ICONS_RC=1 R2_ACCESS_KEY_ID=a R2_SECRET_ACCESS_KEY=b R2_ENDPOINT=https://r2.test \
    HOME="$tmp/home" PATH="$bin:$PATH" CALLS="$log" PILL_HOME_RUST="$bin/home-rust" FAKE_BOX="$tmp/box" \
    PILL_TELEGRAM_API_ID=12345 PILL_TELEGRAM_API_HASH=0123456789abcdef0123456789abcdef \
    bash "$script" --pill-release "$bin/pill-release" --version 0.1.1-redpill.2 --changelog "$feed" --key "$key" $how
  says "  ... at the gate" "$tmp/err" "brand icons: this checkout does not pass"
  check "  ... nothing built or signed" sh -c "! grep -Eq '^(home-rust|pill-release sign)' '$log'"
done
: >"$log"
exits "publish with a shell's AWS session set" 0 env R2_ACCESS_KEY_ID=R2KEY R2_SECRET_ACCESS_KEY=b R2_ENDPOINT=https://r2.test \
  AWS_ACCESS_KEY_ID=SHELLKEY AWS_SECRET_ACCESS_KEY=shellsecret AWS_SESSION_TOKEN=shelltoken AWS_PROFILE=orbix AWS_DEFAULT_REGION=me-central-1 \
  HOME="$tmp/home" PATH="$bin:$PATH" CALLS="$log" PILL_HARNESS_SMOKE_GIT="$smokegit" \
  bash "$script" --pill-release "$bin/pill-release" --version 0.1.1-redpill.2 --changelog "$feed" --dist "$pubdist" --key "$key" --commit "$smoke_sha"
says "  ... publishes with the R2 keys alone" "$log" "publish-env AWS_ACCESS_KEY_ID=R2KEY AWS_SESSION_TOKEN=unset AWS_PROFILE=unset AWS_DEFAULT_REGION=auto"
says_not "  ... no GitHub" "$log" "--github-release"
: >"$log"
exits "R2 keys neither set nor in the keychain: refused before any build" 1 env HOME="$tmp/home" PATH="$bin:$PATH" CALLS="$log" PILL_HOME_RUST="$bin/home-rust" FAKE_BOX="$tmp/box" \
  bash "$script" --pill-release "$bin/pill-release" --version 0.1.1-redpill.2 --changelog "$feed" --key "$key" --r2-keychain pill-r2-test --allow-dirty
says "  ... naming the keychain" "$tmp/err" "nor in the keychain's pill-r2-test"
says_not "  ... no build" "$log" "home-rust new"
# The R2 keys under the lower-case accounts pill-r2-releases-mirror keeps
# (access_key_id, secret_access_key, endpoint): each looked up by exact
# service and account, the upper-case name first, never printed.
r2pub=(HOME="$tmp/home" PATH="$bin:$PATH" CALLS="$log" PILL_HOME_RUST="$bin/home-rust" FAKE_BOX="$tmp/box" PILL_HARNESS_SMOKE_GIT="$smokegit"
  bash "$script" --pill-release "$bin/pill-release" --version 0.1.1-redpill.2 --changelog "$feed" --dist "$pubdist" --key "$key" --r2-keychain pill-r2-test --commit "$smoke_sha")
: >"$log"
exits "publish with R2 keys under the lower-case accounts" 0 env -u R2_ACCESS_KEY_ID -u R2_SECRET_ACCESS_KEY -u R2_ENDPOINT \
  FAKE_R2_access_key_id=AKIDLOWER FAKE_R2_secret_access_key=SECRETLOWERVALUE FAKE_R2_endpoint=https://r2.test "${r2pub[@]}"
says "  ... published" "$log" "PUBLISHED publish v0.1.1-redpill.2 --dist"
says "  ... AWS_* are the lower-case accounts' keys" "$log" "publish-env AWS_ACCESS_KEY_ID=AKIDLOWER AWS_SESSION_TOKEN=unset AWS_PROFILE=unset AWS_DEFAULT_REGION=auto"
says "  ... the upper-case name looked up first" "$log" "security find-generic-password -s pill-r2-test -a R2_SECRET_ACCESS_KEY"
for pair in R2_ACCESS_KEY_ID:access_key_id R2_SECRET_ACCESS_KEY:secret_access_key R2_ENDPOINT:endpoint; do
  holds "  ... ${pair%%:*} asked for before ${pair#*:}" first_before "$log" \
    "security find-generic-password -s pill-r2-test -a ${pair%%:*}" "security find-generic-password -s pill-r2-test -a ${pair#*:}"
done
says "  ... the secret read by its exact account" "$log" "security find-generic-password -s pill-r2-test -a secret_access_key -w"
says_not "  ... never under the upper-case name it lacks" "$log" "-a R2_SECRET_ACCESS_KEY -w"
says_not "  ... the R2 secret never printed" "$tmp/out" "SECRETLOWERVALUE"
says_not "  ... nor on stderr" "$tmp/err" "SECRETLOWERVALUE"
says_not "  ... nor in the keychain calls" "$log" "SECRETLOWERVALUE"
check "  ... no keychain dump or listing" sh -c "! grep -E '^security (dump-keychain|list-keychains|find-generic-password -s pill-r2-test( -w)?\$)' '$log'"
: >"$log"
exits "publish with R2 keys under both names: the upper-case one wins" 0 env -u R2_ACCESS_KEY_ID -u R2_SECRET_ACCESS_KEY -u R2_ENDPOINT \
  FAKE_R2_R2_ACCESS_KEY_ID=AKIDUPPER FAKE_R2_access_key_id=AKIDLOWER FAKE_R2_R2_SECRET_ACCESS_KEY=s1 FAKE_R2_secret_access_key=s2 \
  FAKE_R2_R2_ENDPOINT=https://r2.test FAKE_R2_endpoint=https://other.test "${r2pub[@]}"
says "  ... AWS_ACCESS_KEY_ID is the upper-case account's" "$log" "publish-env AWS_ACCESS_KEY_ID=AKIDUPPER "
says_not "  ... the alias never read" "$log" "-a access_key_id -w"
: >"$log"
exits "publish with R2 keys under mixed names" 0 env -u R2_ACCESS_KEY_ID -u R2_SECRET_ACCESS_KEY -u R2_ENDPOINT \
  FAKE_R2_R2_ACCESS_KEY_ID=AKIDMIXED FAKE_R2_secret_access_key=SECRETMIXEDVALUE FAKE_R2_endpoint=https://r2.test "${r2pub[@]}"
says "  ... AWS_* are the mixed accounts' keys" "$log" "publish-env AWS_ACCESS_KEY_ID=AKIDMIXED AWS_SESSION_TOKEN=unset"
says "  ... the key id under its own name" "$log" "-a R2_ACCESS_KEY_ID -w"
says "  ... the endpoint under its alias" "$log" "-a endpoint -w"
says_not "  ... the R2 secret never printed" "$tmp/err" "SECRETMIXEDVALUE"
: >"$log"
exits "R2 endpoint under neither name: refused before any build" 1 env -u R2_ACCESS_KEY_ID -u R2_SECRET_ACCESS_KEY -u R2_ENDPOINT \
  FAKE_R2_access_key_id=AKIDLOWER FAKE_R2_secret_access_key=SECRETMISSINGVALUE \
  HOME="$tmp/home" PATH="$bin:$PATH" CALLS="$log" PILL_HOME_RUST="$bin/home-rust" FAKE_BOX="$tmp/box" \
  bash "$script" --pill-release "$bin/pill-release" --version 0.1.1-redpill.2 --changelog "$feed" --key "$key" --r2-keychain pill-r2-test --allow-dirty
says "  ... naming both accounts" "$tmp/err" "R2_ENDPOINT is needed to publish: not set, nor in the keychain's pill-r2-test (account R2_ENDPOINT or endpoint)"
says_not "  ... no build" "$log" "home-rust new"
says_not "  ... nothing signed" "$log" "pill-release sign"
holds "  ... no secret read before refusing" sh -c "! grep -E '^security .* -w( |\$)' '$log'"
says_not "  ... the R2 secret never printed" "$tmp/out" "SECRETMISSINGVALUE"
says_not "  ... nor on stderr" "$tmp/err" "SECRETMISSINGVALUE"

# ------------------------------------------------- a build that fails
: >"$log"
exits "a failed sandbox build" 1 env R2_ACCESS_KEY_ID=a R2_SECRET_ACCESS_KEY=b R2_ENDPOINT=https://r2.test \
  HOME="$tmp/home" PATH="$bin:$PATH" CALLS="$log" PILL_HOME_RUST="$bin/home-rust" FAKE_BOX="$tmp/box" FAKE_BUILD_RC=1 TELEGRAM_APP_CREDS_IN="$TG_JSON" \
  bash "$script" --pill-release "$bin/pill-release" --version 0.1.1-redpill.2 --changelog "$feed" --key "$key" --allow-dirty
says "  ... built with the version, commit and app version stamped" "$log" 'export PILL_BUILD_VERSION="$ver" PILL_GIT_SHA="$sha" PILL_APP_VERSION="$app"'
head12="$(git -C "$here/../.." rev-parse --short=12 HEAD 2>/dev/null || true)"
if [ -n "$head12" ]; then
  says "  ... the commit read here, once" "$log" "sha=$head12;"
  says "  ... the web app as the hub says it" "$log" "app=0.1.1-redpill.2+$head12;"
fi
says "  ... the sandbox deleted" "$log" "home-rust delete hsb-test1"
says_not "  ... nothing signed" "$log" "pill-release sign"
: >"$log"
exits "a failed build with keys in the keychain" 1 env FAKE_KEY="$secret" FAKE_R2_R2_ACCESS_KEY_ID=a FAKE_R2_R2_SECRET_ACCESS_KEY=b FAKE_R2_R2_ENDPOINT=https://r2.test \
  HOME="$tmp/home" PATH="$bin:$PATH" CALLS="$log" PILL_HOME_RUST="$bin/home-rust" FAKE_BOX="$tmp/box" FAKE_BUILD_RC=1 TELEGRAM_APP_CREDS_IN="$TG_JSON" \
  bash "$script" --pill-release "$bin/pill-release" --version 0.1.1-redpill.2 --changelog "$feed" --r2-keychain pill-r2-test --allow-dirty
says "  ... checked for the key and R2 keys first" "$log" "security find-generic-password -s pill-r2-test -a R2_ENDPOINT"
check "  ... read none of them before the build" sh -c "! grep -E '^security .* -w( |\$)' '$log'"
: >"$log"
exits "--commit that is not HEAD, when it builds" 2 run --version 0.1.1-redpill.2 --changelog "$feed" --key "$key" --build --commit 0000000000000000000000000000000000000000 --allow-dirty --dry-run
says_not "  ... no build" "$log" "home-rust new"

# ---------------------------------- the boat CLI builder is retired
: >"$log"
exits "--builder boat is refused" 1 run --version 0.1.1-redpill.2 --changelog "$feed" --key "$key" --allow-dirty --build --dry-run --builder boat
says "  ... as retired" "$tmp/err" "--builder boat is retired"
says "  ... naming the home builder" "$tmp/err" "--builder home"
says "  ... and a prebuilt --dist" "$tmp/err" "--dist <dir>"
holds "  ... before anything ran" test ! -s "$log"
: >"$log"
exits "PILL_REDPILL_BUILDER=boat is refused too" 1 env PILL_REDPILL_BUILDER=boat HOME="$tmp/home" PATH="$bin:$PATH" CALLS="$log" \
  PILL_HOME_RUST="$bin/home-rust" FAKE_BOX="$tmp/box" PILL_REDPILL_CARGO_TOML="$cargo" \
  bash "$script" --pill-release "$bin/pill-release" --version 0.1.1-redpill.2 --changelog "$feed" --key "$key" --allow-dirty --build --dry-run
says "  ... naming the variable" "$tmp/err" "PILL_REDPILL_BUILDER=boat is retired"
says "  ... and that --builder home overrides it" "$tmp/err" "--builder home, which also overrides PILL_REDPILL_BUILDER"
holds "  ... before anything ran" test ! -s "$log"
boatenv() { # args: the release with PILL_REDPILL_BUILDER=boat in the environment
  env PILL_REDPILL_BUILDER=boat HOME="$tmp/home" PATH="$bin:$PATH" CALLS="$log" \
    PILL_HOME_RUST="$bin/home-rust" FAKE_BOX="$tmp/box" PILL_REDPILL_CARGO_TOML="$cargo" \
    bash "$script" --pill-release "$bin/pill-release" "$@"
}
exits "PILL_REDPILL_BUILDER=boat does not stop --print-next, which builds nothing" 0 boatenv --print-next --changelog "$feed"
says "  ... the version" "$tmp/out" "0.1.1-redpill.2"
exits "PILL_REDPILL_BUILDER=boat does not stop a --dist dry run, which builds nothing" 0 boatenv --version 0.1.1-redpill.2 --changelog "$feed" --dist "$dist" --key "$key" --dry-run
: >"$log"
exits "--builder home overrides PILL_REDPILL_BUILDER=boat" 0 boatenv --version 0.1.1-redpill.2 --changelog "$feed" --key "$key" --allow-dirty --build --dry-run --builder home
says "  ... built at home" "$log" "home-rust new"
exits "PILL_HOME_BUILDER_AUTO_WAIT_S that is no number" 2 env PILL_HOME_BUILDER_AUTO_WAIT_S=soon HOME="$tmp/home" PATH="$bin:$PATH" CALLS="$log" \
  PILL_HOME_RUST="$bin/home-rust" FAKE_BOX="$tmp/box" PILL_REDPILL_CARGO_TOML="$cargo" \
  bash "$script" --pill-release "$bin/pill-release" --version 0.1.1-redpill.2 --changelog "$feed" --key "$key" --allow-dirty --build --dry-run
says "  ... said" "$tmp/err" "PILL_HOME_BUILDER_AUTO_WAIT_S: a whole number of seconds"
exits "PILL_HOME_BUILDER_WAIT_S that is no number" 2 env PILL_HOME_BUILDER_WAIT_S=-1 HOME="$tmp/home" PATH="$bin:$PATH" CALLS="$log" \
  PILL_HOME_RUST="$bin/home-rust" FAKE_BOX="$tmp/box" PILL_REDPILL_CARGO_TOML="$cargo" \
  bash "$script" --pill-release "$bin/pill-release" --version 0.1.1-redpill.2 --changelog "$feed" --key "$key" --allow-dirty --build --dry-run

# ------------------------------------------- --include-macos: fast or full
# A Mac on any host: uname -s says Darwin, uname -m $FAKE_UNAME_M, and
# $SYSCTL hw.optional.arm64 $FAKE_ARM64 (not there when unset, as on Intel).
# PATH's sysctl is a decoy that says 0: read, it would make Rosetta Intel.
macbin="$tmp/macbin"
fake_sysctl="$tmp/fake-sysctl"
mkdir -p "$macbin"
cat >"$macbin/uname" <<'EOF'
#!/usr/bin/env bash
case "${1:-}" in -s) echo Darwin ;; -m) echo "${FAKE_UNAME_M:-arm64}" ;; *) exec /usr/bin/env -i PATH=/usr/bin:/bin uname "$@" ;; esac
EOF
cat >"$fake_sysctl" <<'EOF'
#!/usr/bin/env bash
[ -n "${FAKE_ARM64:-}" ] || { echo "sysctl: unknown oid 'hw.optional.arm64'" >&2; exit 1; }
echo "$FAKE_ARM64"
EOF
cat >"$macbin/sysctl" <<'EOF'
#!/usr/bin/env bash
echo 0
EOF
# Stand-in build-release.sh: logs what it was asked, and packs the macOS
# tarballs PILL_MACOS_ARCHES means (or $FAKE_MAC_OUT's), each with the web
# app it was given.
cat >"$bin/build-release" <<'EOF'
#!/usr/bin/env bash
set -euo pipefail
echo "build-release $* mode=${PILL_RELEASE_MODE-unset} arches=${PILL_MACOS_ARCHES-unset} build_version=${PILL_BUILD_VERSION-unset} libkrun_cache=${PILL_LIBKRUN_CACHE_DIR-unset} sign_identity=${PILL_MACOS_SIGN_IDENTITY-unset} sign_timestamp=${PILL_MACOS_SIGN_TIMESTAMP-unset} vm_sign=${PILL_VM_SIGN_IDENTITY-unset}|${PILL_VM_SIGN_TIMESTAMP-unset} package_allow_missing=${PILL_PACKAGE_ALLOW_MISSING-unset}" >>"$CALLS"
echo "build-release telegram=${PILL_TELEGRAM_API_ID-unset}|${PILL_TELEGRAM_API_HASH-unset}|${TELEGRAM_APP_CREDS_IN-unset} optout=${PILL_ALLOW_MISSING_PROVIDER_SECRETS-unset}" >>"$CALLS"
app=""
[ "$1" != --app-dist ] || { app="$2"; shift 2; }
if [ $# -eq 3 ]; then v="$1" out="$3"; else v="$1" app="$3" out="$4"; fi
echo "leg-start macos $(date +%s) pid=$$" >>"$CALLS"
echo "$$" >"$CALLS.macpid"
echo "compiling macos" >&2
sleep "${FAKE_MAC_SLEEP:-0}"
[ "${FAKE_MAC_RC:-0}" = 0 ] || { echo "ld: the macos link broke" >&2; exit "$FAKE_MAC_RC"; }
case "${PILL_MACOS_ARCHES:-all}" in all) want="aarch64 x86_64 universal" ;; *) want="$PILL_MACOS_ARCHES" ;; esac
mkdir -p "$out/dist" "$out/stage"
for a in ${FAKE_MAC_OUT-$want}; do
  top="pill-v$v-macos-$a"
  mkdir -p "$out/stage/$top/app"
  # Cua Driver and the VM's helpers as package.sh packs them for the arch,
  # unless PILL_PACKAGE_ALLOW_MISSING=1 lets a build leave them out (as a
  # dry run's does when FAKE_MAC_DROP_HELPERS=1).
  helpers="cua/cua-driver pill-vm-darwin pill-vm-net LICENSES-pill-vm-net.txt"
  [ "$a" = x86_64 ] || helpers="$helpers pill-vm-krun lib/libkrun.1.dylib lib/LICENSE-libkrun lib/NOTICE-libkrun"
  if [ "${PILL_PACKAGE_ALLOW_MISSING:-0}" = 1 ] && [ "${FAKE_MAC_DROP_HELPERS:-0}" = 1 ]; then helpers=""; fi
  mkdir -p "$out/stage/$top/cua"; printf 'MIT' >"$out/stage/$top/cua/LICENSE-cua-driver"
  for b in pill pill-hub pill-node $helpers; do mkdir -p "$(dirname "$out/stage/$top/$b")"; printf 'bin' >"$out/stage/$top/$b"; done
  for f in Info.plist MacOS/pill-node MacOS/pill-zoho-cliq MacOS/pill-dropbox-sign MacOS/pill-quickbooks MacOS/pill-printenv Helpers/cua-driver; do
    mkdir -p "$(dirname "$out/stage/$top/PillNode.app/Contents/$f")"
    printf 'x' >"$out/stage/$top/PillNode.app/Contents/$f"
    case "$f" in MacOS/* | Helpers/*) chmod 0755 "$out/stage/$top/PillNode.app/Contents/$f" ;; esac
  done
  cp "$app/index.html" "$app/pill-build.json" "$out/stage/$top/app/"
  mkdir -p "$out/stage/$top/app/assets"; printf 'x' >"$out/stage/$top/app/assets/i.js"
  mkdir -p "$out/stage/$top/app/licenses"; printf 'OFL' >"$out/stage/$top/app/licenses/OFL.txt"
  tar -czf "$out/dist/$top.tar.gz" -C "$out/stage" "$top"
done
echo "leg-end macos $(date +%s)" >>"$CALLS"
EOF
chmod +x "$macbin"/* "$fake_sysctl" "$bin/build-release"
appv="0.1.1-redpill.2${head12:++$head12}"
appd="$tmp/app-dist"
mkdir -p "$appd/assets"
printf '%s' "$APP_PAGE" >"$appd/index.html"
printf '{"app_version":"%s"}\n' "$appv" >"$appd/pill-build.json"
rm -rf "$tmp/macdist"; mkdist "$tmp/macdist" 0.1.1-redpill.2 linux-x86_64 "$appv"
runmac() { # [VAR=value...] -- args...: run, on a stand-in Mac
  (
    unset PILL_MACOS_SIGN_IDENTITY
    while [ "$1" != -- ]; do export "${1?}"; shift; done
    shift
    export PATH="$macbin:$PATH" PILL_BUILD_RELEASE="$bin/build-release" SYSCTL="$fake_sysctl"
    run "$@"
  )
}
macargs=(--version 0.1.1-redpill.2 --changelog "$feed" --dist "$tmp/macdist" --app-dist "$appd" --key "$key" --allow-dirty --dry-run)

: >"$log"
exits "--include-macos on Apple silicon" 0 runmac FAKE_UNAME_M=arm64 FAKE_ARM64=1 -- "${macargs[@]}" --include-macos
says "  ... fast, aarch64 alone" "$log" "mode=fast arches=aarch64 build_version=0.1.1-redpill.2"
says "  ... builds macos from the web app given" "$log" "build-release --app-dist $appd 0.1.1-redpill.2 macos"
says "  ... reusing libkrun (fast)" "$log" "libkrun_cache=$tmp/home/.cache/pill-libkrun"
says "  ... and says so" "$tmp/err" "aarch64 alone, codegen in parallel"
says "  ... ships the aarch64 tarball" "$tmp/out" "pill-v0.1.1-redpill.2-macos-aarch64.tar.gz"
says_not "  ... and no x86_64" "$tmp/out" "macos-x86_64"
says_not "  ... nor universal" "$tmp/out" "macos-universal"
says "  ... beside linux" "$tmp/out" "pill-v0.1.1-redpill.2-linux-x86_64.tar.gz"
says "  ... signed" "$log" "pill-release sign v0.1.1-redpill.2"
: >"$log"
exits "--include-macos under Rosetta (uname -m x86_64, arm64 hardware)" 0 runmac FAKE_UNAME_M=x86_64 FAKE_ARM64=1 -- "${macargs[@]}" --include-macos
says "  ... still aarch64" "$log" "mode=fast arches=aarch64"
says_not "  ... not PATH's sysctl (which says 0)" "$log" "arches=x86_64"
: >"$log"
exits "--include-macos on an Intel Mac" 0 runmac FAKE_UNAME_M=x86_64 -- "${macargs[@]}" --include-macos
says "  ... x86_64 alone" "$log" "mode=fast arches=x86_64"
says "  ... ships it" "$tmp/out" "pill-v0.1.1-redpill.2-macos-x86_64.tar.gz"
says_not "  ... and no aarch64" "$tmp/out" "macos-aarch64"
for flag in --all-arches --reproducible; do
  : >"$log"
  exits "--include-macos $flag" 0 runmac FAKE_UNAME_M=arm64 FAKE_ARM64=1 -- "${macargs[@]}" --include-macos "$flag"
  says "  ... reproducible, every arch" "$log" "mode=reproducible arches=all"
  says "  ... libkrun built clean" "$log" "libkrun_cache=unset"
  says "  ... and says so" "$tmp/err" "aarch64 x86_64 universal, one codegen unit"
  for a in aarch64 x86_64 universal; do says "  ... ships macos-$a" "$tmp/out" "pill-v0.1.1-redpill.2-macos-$a.tar.gz"; done
done
: >"$log"
exits "--all-arches without --include-macos is refused" 2 runmac FAKE_UNAME_M=arm64 FAKE_ARM64=1 -- "${macargs[@]}" --all-arches
says "  ... saying so" "$tmp/err" "--all-arches shapes the macOS build"
check "  ... nothing ran" test ! -s "$log"
: >"$log"
exits "--reproducible without --include-macos is taken (it shapes Linux too)" 0 runmac FAKE_UNAME_M=arm64 FAKE_ARM64=1 -- "${macargs[@]}" --reproducible
says_not "  ... no macOS build" "$log" "build-release"
: >"$log"
exits "--include-macos on an unknown arch is refused" 2 runmac FAKE_UNAME_M=ppc64 -- "${macargs[@]}" --include-macos
says "  ... before anything ran" "$tmp/err" "is not aarch64 or x86_64"
check "  ... nothing ran" test ! -s "$log"
if [ "$(uname -s)" != Darwin ]; then
  exits "--include-macos off macOS is refused" 2 run "${macargs[@]}" --include-macos
  says "  ... saying so" "$tmp/err" "builds here, on macOS"
fi
: >"$log"
exits "a fast build that gives another arch too fails closed" 1 runmac FAKE_UNAME_M=arm64 FAKE_ARM64=1 FAKE_MAC_OUT="aarch64 x86_64" -- "${macargs[@]}" --include-macos
says "  ... naming it" "$tmp/err" "gave pill-v0.1.1-redpill.2-macos-x86_64.tar.gz, which this build is not of"
says_not "  ... nothing signed" "$log" "pill-release sums"
: >"$log"
exits "a full build with no universal fails closed" 1 runmac FAKE_UNAME_M=arm64 FAKE_ARM64=1 FAKE_MAC_OUT="aarch64 x86_64" -- "${macargs[@]}" --include-macos --all-arches
says "  ... naming it" "$tmp/err" "gave no pill-v0.1.1-redpill.2-macos-universal.tar.gz"
says_not "  ... nothing signed" "$log" "pill-release sums"
: >"$log"
exits "a fast build that gives nothing fails closed" 1 runmac FAKE_UNAME_M=arm64 FAKE_ARM64=1 FAKE_MAC_OUT="" -- "${macargs[@]}" --include-macos
says "  ... naming it" "$tmp/err" "gave no pill-v0.1.1-redpill.2-macos-aarch64.tar.gz"
# A universal tarball of this very commit left in --dist by an earlier
# --all-arches run: the fast build is aarch64 alone, so it is not shipped.
rm -rf "$tmp/staledist"; mkdist "$tmp/staledist" 0.1.1-redpill.2 linux-x86_64 "$appv"
mkdist "$tmp/staledist" 0.1.1-redpill.2 macos-universal "$appv"
staleargs=(--version 0.1.1-redpill.2 --changelog "$feed" --dist "$tmp/staledist" --app-dist "$appd" --key "$key" --allow-dirty --dry-run)
: >"$log"
exits "a stale macos-universal in --dist beside a fast build fails closed" 1 runmac FAKE_UNAME_M=arm64 FAKE_ARM64=1 -- "${staleargs[@]}" --include-macos
says "  ... naming it" "$tmp/err" "gave pill-v0.1.1-redpill.2-macos-universal.tar.gz, which this build is not of (macOS: aarch64)"
says "  ... and --dist" "$tmp/err" "--dist $tmp/staledist with the macOS build"
says_not "  ... nothing summed" "$log" "pill-release sums"
says_not "  ... nothing signed" "$log" "pill-release sign"
says_not "  ... nothing published" "$log" "pill-release publish"
: >"$log"
exits "the same --dist with --all-arches ships it" 0 runmac FAKE_UNAME_M=arm64 FAKE_ARM64=1 -- "${staleargs[@]}" --include-macos --all-arches
for a in aarch64 x86_64 universal; do says "  ... ships macos-$a" "$tmp/out" "pill-v0.1.1-redpill.2-macos-$a.tar.gz"; done
rm -rf "$tmp/x86dist"; mkdist "$tmp/x86dist" 0.1.1-redpill.2 linux-x86_64 "$appv"
mkdist "$tmp/x86dist" 0.1.1-redpill.2 macos-x86_64 "$appv"
: >"$log"
exits "a stale macos-x86_64 in --dist beside a fast aarch64 build fails closed" 1 runmac FAKE_UNAME_M=arm64 FAKE_ARM64=1 -- \
  --version 0.1.1-redpill.2 --changelog "$feed" --dist "$tmp/x86dist" --app-dist "$appd" --key "$key" --allow-dirty --dry-run --include-macos
says "  ... naming it" "$tmp/err" "gave pill-v0.1.1-redpill.2-macos-x86_64.tar.gz, which this build is not of (macOS: aarch64)"
says_not "  ... nothing signed" "$log" "pill-release sign"

# A macOS build beside --dist's files, signed by an older pill-release: all of
# it is kept, Windows' sums too, for a run that builds nothing. --dist's web
# app is this commit's, as the macOS build's is.
rm -rf "$tmp/headdist"; cp -R "$dist" "$tmp/headdist"; mkdist "$tmp/headdist" 0.1.1-redpill.2 linux-x86_64 "$appv"
dist="$tmp/headdist" windist "$tmp/windist"
keepargs=(--version 0.1.1-redpill.2 --changelog "$feed" --key "$key" --allow-dirty --dry-run --include-windows)
exits "--dist with a macOS build whose manifest leaves a file out" 1 runmac FAKE_UNAME_M=arm64 FAKE_ARM64=1 FAKE_SIGN_DROP_WEB_UI=1 TMPDIR="$tmp" -- \
  "${keepargs[@]}" --dist "$tmp/windist" --app-dist "$appd" --include-macos
says "  ... for that reason" "$tmp/err" "leaves out pill-web-ui-v0.1.1-redpill.2.zip"
kept="$(sed -n "s/.*the release's files are kept in \([^:]*\)\/dist: .*/\1/p" "$tmp/err")"
says "  ... in place of the --dist it was given, and every flag that shapes a build" "$tmp/err" "in place of --dist $tmp/windist and what shapes a build (--include-macos, --all-arches, --sign-macos, --rebuild-vm-image)"
says "  ... once pill-release is built again" "$tmp/err" "with pill-release built again, run this again with --dist $kept/dist"
says_not "  ... never of a --build it was not" "$tmp/err" "in place of --build"
for f in linux-x86_64.tar.gz macos-aarch64.tar.gz windows-x86_64.tar.gz windows-x86_64.sums; do holds "  ... keeps the $f" test -f "$kept/dist/pill-v0.1.1-redpill.2-$f"; done
exits "  ... which a run that builds nothing takes" 0 run "${keepargs[@]}" --dist "$kept/dist"
says "  ... macOS' with them" "$tmp/out" "pill-v0.1.1-redpill.2-macos-aarch64.tar.gz"
# The flags named are those a run with --dist alone refuses, each of them.
for f in --all-arches --sign-macos --rebuild-vm-image; do
  exits "  ... $f with it is refused" 2 run "${keepargs[@]}" --dist "$kept/dist" "$f"
done
for how in "FAKE_SIGN_RC=1 pill-release sign failed" "FAKE_VERIFY_RC=1 the signed manifest does not verify"; do
  exits "--dist with a macOS build, ${how%% *}: nothing ships" 1 runmac FAKE_UNAME_M=arm64 FAKE_ARM64=1 "${how%% *}" TMPDIR="$tmp" -- \
    "${keepargs[@]}" --dist "$tmp/windist" --app-dist "$appd" --include-macos
  kept="$(sed -n "s/.*the release's files are kept in \([^:]*\)\/dist: .*/\1/p" "$tmp/err")"
  says "  ... why, and how to go on" "$tmp/err" "${how#* }; the release's files are kept in $kept/dist: once that is fixed, run this again with --dist $kept/dist"
  says "  ... in place of the --dist it was given" "$tmp/err" "in place of --dist $tmp/windist and what shapes a build"
  exits "  ... a run that builds nothing takes what was kept" 0 run "${keepargs[@]}" --dist "$kept/dist"
  says "  ... macOS' with it" "$tmp/out" "pill-v0.1.1-redpill.2-macos-aarch64.tar.gz"
done

# ---------------- --include-macos: PILL_PACKAGE_ALLOW_MISSING, never inherited
# The operator's shell may carry PILL_PACKAGE_ALLOW_MISSING=1: the macOS
# build is handed it from --allow-missing (a dry run's) alone, so a build
# that would leave out the VM's helpers or libkrun fails there instead.
: >"$log"
exits "--include-macos with PILL_PACKAGE_ALLOW_MISSING=1 inherited" 0 runmac FAKE_UNAME_M=arm64 FAKE_ARM64=1 PILL_PACKAGE_ALLOW_MISSING=1 FAKE_MAC_DROP_HELPERS=1 -- "${macargs[@]}" --include-macos
says "  ... never handed to build-release.sh" "$log" "package_allow_missing=unset"
says "  ... every helper checked" "$tmp/out" "Cua Driver (cua/) and the Isolated VM's helpers, and a web app built as"
: >"$log"
exits "--include-macos --allow-missing (a dry run's)" 0 runmac FAKE_UNAME_M=arm64 FAKE_ARM64=1 FAKE_MAC_DROP_HELPERS=1 -- "${macargs[@]}" --include-macos --allow-missing
says "  ... handed to build-release.sh" "$log" "package_allow_missing=1"
says "  ... what it left out not required" "$tmp/out" "Cua Driver and the VM's helpers not required (--allow-missing dry run)"
: >"$log"
exits "--include-macos with PILL_PACKAGE_ALLOW_MISSING=0 inherited" 0 runmac FAKE_UNAME_M=arm64 FAKE_ARM64=1 PILL_PACKAGE_ALLOW_MISSING=0 -- "${macargs[@]}" --include-macos
says "  ... not handed on either" "$log" "package_allow_missing=unset"

# ------------------------- --include-macos: Pill's Telegram app, or it stops
# The Mac's pill-node is built here, apart from Linux's: a release run without
# the app stops before anything is built, as one without it on the builder does.
macrel=(--version 0.1.1-redpill.2 --changelog "$feed" --dist "$tmp/macdist" --app-dist "$appd" --key "$key" --allow-dirty --include-macos)
R2S=(R2_ACCESS_KEY_ID=AKIDTEST R2_SECRET_ACCESS_KEY=SECRETR2VALUE R2_ENDPOINT=https://r2.test)
runrel() { # [VAR=value...] -- args...: runmac with R2's keys, which run drops
  ( while [ "$1" != -- ]; do export "${1?}"; shift; done; shift
    export "${R2S[@]}" PATH="$macbin:$bin:$PATH" PILL_BUILD_RELEASE="$bin/build-release" SYSCTL="$fake_sysctl" FAKE_UNAME_M=arm64 FAKE_ARM64=1
    env HOME="$tmp/home" CALLS="$log" PILL_HOME_RUST="$bin/home-rust" FAKE_BOX="$tmp/box" PILL_REDPILL_CARGO_TOML="$cargo" PILL_HARNESS_SMOKE_GIT="$smokegit" \
      bash "$script" --pill-release "$bin/pill-release" "$@" )
}
: >"$log"
exits "a release's --include-macos with no Telegram app fails" 1 runrel -- "${macrel[@]}"
says "  ... saying so" "$tmp/err" "Pill's Telegram app is needed to build pill-node"
says_not "  ... nothing built" "$log" "build-release"
exits "  ... half of one fails too" 1 runrel PILL_TELEGRAM_API_ID="$TG_ID" -- "${macrel[@]}"
says_not "  ... nothing built" "$log" "build-release"
runrel TELEGRAM_APP_CREDS_IN="$TG_JSON" -- "${macrel[@]}" >"$tmp/out" 2>"$tmp/err" || true
says_not "with TELEGRAM_APP_CREDS_IN it is not stopped for it" "$tmp/err" "Pill's Telegram app is needed"
says "  ... and says it has one" "$tmp/out" "telegram:  Pill's own app, from the environment"
runrel PILL_ALLOW_MISSING_PROVIDER_SECRETS=1 -- "${macrel[@]}" >"$tmp/out" 2>"$tmp/err" || true
says_not "with PILL_ALLOW_MISSING_PROVIDER_SECRETS=1 neither" "$tmp/err" "Pill's Telegram app is needed"
says "  ... saying what its pill-node cannot do" "$tmp/err" "this pill-node cannot sign in to Telegram by QR code or phone"
: >"$log"
exits "--include-macos hands the Mac's build Pill's Telegram app" 0 runmac FAKE_UNAME_M=arm64 FAKE_ARM64=1 TELEGRAM_APP_CREDS_IN="$TG_JSON" -- "${macargs[@]}" --include-macos
says "  ... both halves, and never the vault's JSON" "$log" "build-release telegram=$TG_ID|$TG_HASH|unset optout=unset"
says_not "  ... never in the run's output" "$tmp/out" "$TG_HASH"
says_not "  ... nor its errors" "$tmp/err" "$TG_HASH"
: >"$log"
exits "a dry run's --include-macos with none goes on" 0 runmac FAKE_UNAME_M=arm64 FAKE_ARM64=1 -- "${macargs[@]}" --include-macos
says "  ... telling build-release.sh to build without it" "$log" "build-release telegram=unset|unset|unset optout=1"

# ------------------------------------ --include-macos: who signs it
# A fast build is ad hoc unless asked; with --sign-macos or
# PILL_MACOS_SIGN_IDENTITY it is the Developer ID, with a secure timestamp.
# A reproducible one stays ad hoc, timestamp none, always.
devid_a='0123456789ABCDEF0123456789ABCDEF01234567 "Developer ID Application: Pill Test (TEAMAAAAAA)"'
devid_b='89ABCDEF0123456789ABCDEF0123456789ABCDEF "Developer ID Application: Other (TEAMBBBBBB)"'
: >"$log"
exits "--include-macos, fast: ad hoc by default" 0 runmac FAKE_UNAME_M=arm64 FAKE_ARM64=1 -- "${macargs[@]}" --include-macos
says "  ... no identity given to build-release.sh" "$log" "sign_identity=unset sign_timestamp=unset"
says "  ... and says how to sign" "$tmp/err" "ad hoc (--sign-macos, or PILL_MACOS_SIGN_IDENTITY, for a Developer ID)"
: >"$log"
exits "--include-macos, fast, PILL_MACOS_SIGN_IDENTITY set: Developer ID, timestamped" 0 runmac FAKE_UNAME_M=arm64 FAKE_ARM64=1 "PILL_MACOS_SIGN_IDENTITY=Developer ID Application: Pill Test (TEAMAAAAAA)" -- "${macargs[@]}" --include-macos
says "  ... forwarded" "$log" "sign_identity=Developer ID Application: Pill Test (TEAMAAAAAA) sign_timestamp=1"
says "  ... and says so" "$tmp/err" "with a Developer ID (PILL_MACOS_SIGN_IDENTITY), with a secure timestamp"
: >"$log"
exits "--include-macos, fast, PILL_MACOS_SIGN_IDENTITY=-: ad hoc" 0 runmac FAKE_UNAME_M=arm64 FAKE_ARM64=1 PILL_MACOS_SIGN_IDENTITY=- -- "${macargs[@]}" --include-macos
says "  ... no identity, no timestamp" "$log" "sign_identity=unset sign_timestamp=unset"
: >"$log"
# The helpers' own variables, left in the operator's shell, reach no build.
for how in "ad hoc|-|unset sign_timestamp=unset" "a Developer ID|Developer ID Application: Pill Test (TEAMAAAAAA)|Developer ID Application: Pill Test (TEAMAAAAAA) sign_timestamp=1"; do
  IFS='|' read -r name identity want <<<"$how"
  : >"$log"
  exits "PILL_VM_SIGN_IDENTITY and PILL_VM_SIGN_TIMESTAMP inherited: $name" 0 runmac FAKE_UNAME_M=arm64 FAKE_ARM64=1 "PILL_MACOS_SIGN_IDENTITY=$identity" \
    "PILL_VM_SIGN_IDENTITY=Developer ID Application: Other (TEAMBBBBBB)" PILL_VM_SIGN_TIMESTAMP=none -- "${macargs[@]}" --include-macos
  says "  ... neither given to build-release.sh" "$log" "sign_identity=$want vm_sign=unset|unset"
done
: >"$log"
exits "--reproducible, both inherited" 0 runmac FAKE_UNAME_M=arm64 FAKE_ARM64=1 "PILL_VM_SIGN_IDENTITY=Developer ID Application: Other (TEAMBBBBBB)" PILL_VM_SIGN_TIMESTAMP=none -- "${macargs[@]}" --include-macos --reproducible
says "  ... ad hoc throughout" "$log" "sign_identity=unset sign_timestamp=unset vm_sign=unset|unset"
: >"$log"
exits "--sign-macos takes the keychain's one Developer ID" 0 runmac FAKE_UNAME_M=arm64 FAKE_ARM64=1 "FAKE_IDENTITIES=$devid_a" -- "${macargs[@]}" --include-macos --sign-macos
says "  ... by its SHA-1, timestamped" "$log" "sign_identity=0123456789ABCDEF0123456789ABCDEF01234567 sign_timestamp=1"
says "  ... naming it" "$tmp/err" "the keychain's one Developer ID Application identity, Developer ID Application: Pill Test (TEAMAAAAAA)"
: >"$log"
exits "--sign-macos with none in the keychain is refused" 2 runmac FAKE_UNAME_M=arm64 FAKE_ARM64=1 FAKE_IDENTITIES= -- "${macargs[@]}" --include-macos --sign-macos
says "  ... saying so" "$tmp/err" "no valid Developer ID Application identity"
says_not "  ... before anything was built" "$log" "build-release"
exits "--sign-macos with two in the keychain is refused" 2 runmac FAKE_UNAME_M=arm64 FAKE_ARM64=1 "FAKE_IDENTITIES=$devid_a
$devid_b" -- "${macargs[@]}" --include-macos --sign-macos
says "  ... asking which" "$tmp/err" "2 Developer ID Application identities in the keychain; name one with PILL_MACOS_SIGN_IDENTITY"
says_not "  ... before anything was built" "$log" "build-release"
exits "--sign-macos with PILL_MACOS_SIGN_IDENTITY takes that one" 0 runmac FAKE_UNAME_M=arm64 FAKE_ARM64=1 "FAKE_IDENTITIES=$devid_a
$devid_b" PILL_MACOS_SIGN_IDENTITY=89ABCDEF0123456789ABCDEF0123456789ABCDEF -- "${macargs[@]}" --include-macos --sign-macos
says "  ... forwarded" "$log" "sign_identity=89ABCDEF0123456789ABCDEF0123456789ABCDEF sign_timestamp=1"
exits "--sign-macos without --include-macos is refused" 2 runmac FAKE_UNAME_M=arm64 FAKE_ARM64=1 "FAKE_IDENTITIES=$devid_a" -- "${macargs[@]}" --sign-macos
for flag in --all-arches --reproducible; do
  : >"$log"
  exits "--sign-macos with $flag is refused" 2 runmac FAKE_UNAME_M=arm64 FAKE_ARM64=1 "FAKE_IDENTITIES=$devid_a" -- "${macargs[@]}" --include-macos "$flag" --sign-macos
  says "  ... never the same bytes twice" "$tmp/err" "a Developer ID signature carries a time"
  check "  ... before anything ran" test ! -s "$log"
  exits "PILL_MACOS_SIGN_IDENTITY with $flag is refused" 2 runmac FAKE_UNAME_M=arm64 FAKE_ARM64=1 "PILL_MACOS_SIGN_IDENTITY=Developer ID Application: Pill Test (TEAMAAAAAA)" -- "${macargs[@]}" --include-macos "$flag"
  says "  ... saying so" "$tmp/err" "is built to the same bytes every time"
  check "  ... before anything ran" test ! -s "$log"
  exits "$flag with PILL_MACOS_SIGN_IDENTITY=- builds" 0 runmac FAKE_UNAME_M=arm64 FAKE_ARM64=1 PILL_MACOS_SIGN_IDENTITY=- -- "${macargs[@]}" --include-macos "$flag"
  says "  ... reproducible, every arch" "$log" "mode=reproducible arches=all build_version=0.1.1-redpill.2"
  says "  ... ad hoc, no timestamp" "$log" "sign_identity=unset sign_timestamp=unset"
done
ids_three="$devid_a
$devid_a
$devid_b"
ids_got="$(PATH="$bin:$PATH" CALLS=/dev/null FAKE_IDENTITIES="$ids_three" bash -c '. "$1"; macos_developer_ids' _ "$script")"
[ "$(printf '%s\n' "$ids_got" | grep -c .)" = 2 ] && [ "$(printf '%s\n' "$ids_got" | head -n 1)" = '0123456789ABCDEF0123456789ABCDEF01234567 Developer ID Application: Pill Test (TEAMAAAAAA)' ] \
  && ok "macos_developer_ids reads each identity once, by SHA-1 and name" || bad "macos_developer_ids said: $ids_got"

# --------------------------------------------------- the bundled Cua Driver
cua_dry=(--version 0.1.1-redpill.2 --changelog "$feed" --key "$key" --dry-run)
: >"$log"
exits "cua-driver current: the run goes on" 0 run "${cua_dry[@]}"
says "  ... it was checked" "$log" "sync-cua-driver --check"
export FAKE_CUA_CHECK=2
exits "cua-driver behind upstream: a notice, the run goes on" 0 run "${cua_dry[@]}"
says "  ... the notice" "$tmp/err" "notice: a newer cua-driver is upstream"
export FAKE_CUA_CHECK=1
exits "cua-driver check unreachable: a warning, the run goes on" 0 run "${cua_dry[@]}"
says "  ... the warning" "$tmp/err" "could not check whether the bundled cua-driver is current"
unset FAKE_CUA_CHECK
: >"$log"
exits "--skip-cua-check asks nothing" 0 run "${cua_dry[@]}" --skip-cua-check
says_not "  ... no check" "$log" "sync-cua-driver"
exits "--skip-cua-check with --sync-cua is refused" 2 run "${cua_dry[@]}" --skip-cua-check --sync-cua
: >"$log"
exits "--sync-cua in a dry run checks alone" 0 run "${cua_dry[@]}" --sync-cua
says_not "  ... never --update" "$log" "sync-cua-driver --update"
cua_pub=(--version 0.1.1-redpill.2 --changelog "$feed" --key "$key" --dist "$dist")
export FAKE_CUA_BUMP=cua-driver-rs-v0.2.0
: >"$log"
exits "--sync-cua that moves the pin stops the run" 1 run "${cua_pub[@]}" --sync-cua
says "  ... to commit it" "$tmp/err" "the pin moved to cua-driver-rs-v0.2.0: review and commit"
says_not "  ... nothing signed" "$log" "pill-release sums"
says "  ... the bump insisted on Sigstore provenance" "$log" "sync-cua-driver --update --require-sigstore"
export FAKE_CUA_BUMP=cua-driver-rs-v0.3.0
: >"$log"
exits "--sync-cua --allow-dirty ships the moved pin" 0 env R2_ACCESS_KEY_ID=AKIDTEST R2_SECRET_ACCESS_KEY=SECRETR2VALUE R2_ENDPOINT=https://r2.test \
  HOME="$tmp/home" PATH="$bin:$PATH" CALLS="$log" PILL_HOME_RUST="$bin/home-rust" FAKE_BOX="$tmp/box" PILL_HARNESS_SMOKE_GIT="$smokegit" \
  bash "$script" --pill-release "$bin/pill-release" --version 0.1.1-redpill.2 --changelog "$feed" --dist "$pubdist" --key "$key" --sync-cua --allow-dirty --commit "$smoke_sha"
says "  ... saying it is built uncommitted" "$tmp/err" "the pin moved to cua-driver-rs-v0.3.0; built uncommitted (--allow-dirty)"
says "  ... the bump insisted on Sigstore provenance" "$log" "sync-cua-driver --update --require-sigstore"
says "  ... and published" "$log" "PUBLISHED publish v0.1.1-redpill.2 --dist"
unset FAKE_CUA_BUMP
export FAKE_CUA_UPDATE=1
exits "--sync-cua that cannot reach upstream fails" 1 run "${cua_pub[@]}" --sync-cua
unset FAKE_CUA_UPDATE

# ------------------------------------- Linux built fast; --reproducible
bargs=(--version 0.1.1-redpill.2 --changelog "$feed" --key "$key" --allow-dirty --build --dry-run)
: >"$log"
exits "a build, by default" 0 run "${bargs[@]}"
says "  ... Linux fast" "$log" "leg-start linux-all mode=fast"
says "  ... sccache as the Home Sandbox has it" "$log" "leg-sccache linux-all unset"
says "  ... build-release.sh with the mode, the web app built and the libkrun cache" "$log" 'PILL_RELEASE_MODE="$mode" bash scripts/build-release.sh --app-dist client/app/dist ${cache[@]+"${cache[@]}"} "$ver" linux "$out/build"'
says "  ... the cache a fast build's alone" "$log" '[ "$mode" != fast ] || cache=(--libkrun-cache "$HOME/.cache/pill-libkrun")'
says "  ... this arch's static musl target, added where it is missing" "$log" '    rustup target add "$musl"'
says "  ... the pinned musl C and C++ compiler (Zig) put in place" "$log" '  bash scripts/ci/setup-musl.sh >/dev/null'
says "  ... an arch with no musl target fails, never x86_64's" "$log" '    *) echo "pill-redpill-release: no musl target for a $(uname -m) builder (x86_64 or aarch64)" >&2; exit 1 ;;'
says "  ... on the Home Sandbox" "$tmp/err" "building v0.1.1-redpill.2 on the Home Sandbox"
says "  ... ships linux" "$tmp/out" "pill-v0.1.1-redpill.2-linux-x86_64.tar.gz"
says "  ... signed" "$log" "pill-release sign v0.1.1-redpill.2"
says "  ... the sandbox deleted" "$log" "home-rust delete hsb-test1"
says "  ... saved warm" "$log" "home-rust save hsb-test1"
: >"$log"
exits "--reproducible: Linux one codegen unit" 0 run "${bargs[@]}" --reproducible
says "  ... reproducible" "$log" "leg-start linux-all mode=reproducible"
says_not "  ... never fast" "$log" "mode=fast"
says "  ... with no sccache" "$log" "leg-sccache linux-all 0"

# ----------------------------------------------------------- --builder
autorun() { # [VAR=value...] -- args: run with the home stand-in's settings
  (
    while [ "$1" != -- ]; do export "${1?}"; shift; done
    shift
    run "$@"
  )
}
: >"$log"
exits "--builder bogus is refused" 2 run "${bargs[@]}" --builder cloud
says "  ... naming the builders" "$tmp/err" "--builder: auto or home"
holds "  ... nothing ran" test ! -s "$log"
: >"$log"
exits "--builder home with no home host fails" 1 autorun FAKE_HOME_PROBE=1 -- "${bargs[@]}" --builder home
says "  ... saying so" "$tmp/err" "--builder home: the Home Sandbox is not configured or does not answer"
says "  ... pointing to a prebuilt --dist" "$tmp/err" "ship that folder with --dist <dir>"
says_not "  ... no VM" "$log" "home-rust new"
says_not "  ... nothing signed" "$log" "pill-release sign"
: >"$log"
exits "--builder home" 0 autorun FAKE_HOME_PROBE=0 -- "${bargs[@]}" --builder home
says "  ... asks the home host" "$log" "home-rust probe"
says "  ... a builder that waits for room" "$log" "home-rust new"
says "  ... for up to 600 seconds" "$log" "--name pill-redpill --wait 600"
says "  ... fast" "$log" "leg-start linux-all mode=fast"
says "  ... output kept on the VM's /workspace" "$log" "out=/workspace/.pill-redpill"
says "  ... saved warm after the build, its output dropped" "$log" "home-rust save hsb-test1 --drop /workspace/.pill-redpill"
says "  ... then deleted" "$log" "home-rust delete hsb-test1"
says "  ... signed" "$log" "pill-release sign v0.1.1-redpill.2"
holds "  ... saved before it was deleted" sh -c "[ \$(grep -n 'home-rust save' '$log' | cut -d: -f1) -lt \$(grep -n 'home-rust delete' '$log' | cut -d: -f1) ]"
: >"$log"
exits "auto, home there: home" 0 autorun FAKE_HOME_PROBE=0 -- "${bargs[@]}"
says "  ... home" "$log" "home-rust new"
says "  ... a short wait for room" "$log" "--wait 30"
: >"$log"
exits "auto, PILL_HOME_BUILDER_AUTO_WAIT_S" 0 autorun FAKE_HOME_PROBE=0 PILL_HOME_BUILDER_AUTO_WAIT_S=5 -- "${bargs[@]}"
says "  ... its wait" "$log" "--wait 5"
: >"$log"
exits "auto, no home host: fails before any build" 1 autorun FAKE_HOME_PROBE=1 -- "${bargs[@]}"
says "  ... saying why" "$tmp/err" "--builder auto: the Home Sandbox is not configured or does not answer (pill/scripts/home-rust probe: no home host is configured)"
says "  ... pointing to Pill's job_start and --dist" "$tmp/err" "build on a cloud sandbox with Pill's job_start (sandbox.pull bringing the release files back) and ship that folder with --dist <dir>"
says "  ... printing the job_start call" "$tmp/err" "job_start(command: \"cd pill && bash scripts/boat-rust-tools.sh >&2 && . scripts/boat-rust-env.sh && bash -c '. scripts/pill-redpill-release && version=0.1.1-redpill.2 sha="
says "  ... that builds the release as here" "$tmp/err" "linux_mode=fast vm_need= vm_keys= rebuild_vm=0 ag_optout=0 ag_secret= tg_id= tg_hash= box_out=\$(cd .. && pwd)/.pill-redpill-out && build_script all' > ../.pill-redpill-job.sh && bash ../.pill-redpill-job.sh\""
says "  ... pulling the tarballs back" "$tmp/err" "pull: {paths: [\".pill-redpill-out/ship/dist\"], to: \"<dir>\"}"
says "  ... naming the hub it needs" "$tmp/err" "0.1.1-redpill.25 or later"
says "  ... and the run that ships it, bound to the commit" "$tmp/err" "pill/scripts/pill-redpill-release --version 0.1.1-redpill.2 --dist <dir>/.pill-redpill-out/ship/dist --commit "
says_not "  ... no VM" "$log" "home-rust new"
says_not "  ... nothing run" "$log" "home-rust run"
says_not "  ... nothing signed" "$log" "pill-release sign"
# The recipe's job sources this file for build_script: what it prints is the
# build the Home Sandbox runs, with the values the recipe gives.
recipe_cmd="$(sed -n 's/^  job_start(command: "\(.*\)",$/\1/p' "$tmp/err" | head -n 1)"
holds "the recipe's command is printed whole" test -n "$recipe_cmd"
mkdir -p "$tmp/recipe/pill/scripts"
cp "$script" "$tmp/recipe/pill/scripts/pill-redpill-release"
recipe_vars="$(sed -n "s/.*bash -c '\. scripts\/pill-redpill-release \&\& \(.*\) box_out=.*/\1/p" <<<"$recipe_cmd")"
holds "  ... its values" test -n "$recipe_vars"
(cd "$tmp/recipe/pill" && bash -c ". scripts/pill-redpill-release && $recipe_vars box_out=\$(cd .. && pwd)/.pill-redpill-out && build_script all") >"$tmp/recipe.sh" 2>"$tmp/recipe.err"
holds "  ... sourcing the script gives build_script" grep -q '^step=all; ver=0.1.1-redpill.2; ' "$tmp/recipe.sh"
holds "  ... its output in the work folder, for the pull" grep -qF "out=$tmp/recipe/.pill-redpill-out;" "$tmp/recipe.sh"
holds "  ... building build-release.sh linux" grep -qE 'bash scripts/build-release\.sh --app-dist client/app/dist .*"\$ver" linux "\$out/build"$' "$tmp/recipe.sh"
holds "  ... the brand icon gate before the web app's build" sh -c "i=\$(grep -n 'node scripts/check-brand-icons.mjs' '$tmp/recipe.sh' | cut -d: -f1); b=\$(grep -n 'npm --prefix client/app run build' '$tmp/recipe.sh' | cut -d: -f1); [ -n \"\$i\" ] && [ -n \"\$b\" ] && [ \"\$i\" -lt \"\$b\" ]"
# Two lines run build-release.sh, Linux's and (its own step) Windows's: the
# first of them, so before either.
holds "  ... setup-musl.sh before build-release.sh" sh -c "m=\$(grep -n 'bash scripts/ci/setup-musl.sh' '$tmp/recipe.sh' | cut -d: -f1); b=\$(grep -n 'bash scripts/build-release.sh' '$tmp/recipe.sh' | head -n 1 | cut -d: -f1); [ -n \"\$m\" ] && [ -n \"\$b\" ] && [ \"\$m\" -lt \"\$b\" ]"
holds "  ... a script bash reads" bash -n "$tmp/recipe.sh"
holds "  ... Windows' installer in Chinese too, and nothing else of the build" sh -c "[ \"\$(grep -c PILL_I18N_CHINESE= '$tmp/recipe.sh')\" = 1 ] && grep -qE '^  PILL_I18N_CHINESE=1 PILL_RELEASE_MODE=.* bash scripts/build-release\.sh .* windows ' '$tmp/recipe.sh'"
holds "  ... as a stable release's apps are" sh -c "[ \"\$(grep -cE '^ *PILL_I18N_CHINESE:' '$here/../../.github/workflows/release.yml')\" = 1 ] && grep -qxF '  PILL_I18N_CHINESE: \"1\"' '$here/../../.github/workflows/release.yml'"
holds "  ... AG_CLIENT_SECRET_IN re-exported for pill-hub's build" grep -qF 'export PILL_HUB_GOOGLE_ANTIGRAVITY_CLIENT_SECRET="$AG_CLIENT_SECRET_IN"' "$tmp/recipe.sh"
holds "  ... and unset" grep -qxF 'unset AG_CLIENT_SECRET_IN' "$tmp/recipe.sh"
line_of() { grep -nF -- "$2" "$1" | head -n 1 | cut -d: -f1; } # file text: its first line number
holds "  ... the web app's boot gate between its build and its packing" sh -c '[ -n "$1" ] && [ -n "$2" ] && [ -n "$3" ] && [ "$1" -lt "$2" ] && [ "$2" -lt "$3" ]' _ \
  "$(line_of "$tmp/recipe.sh" 'npm --prefix client/app run build')" "$(line_of "$tmp/recipe.sh" 'node scripts/app-boot-gate.mjs --dist client/app/dist')" "$(line_of "$tmp/recipe.sh" 'tar -czf "$out/app-dist.tar.gz"')"
says "  ... the largest job, on the provider's own image" "$tmp/err" 'size: "xlarge", timeout_s: 14400, pull:'
holds "  ... naming no image" sh -c "! grep -F 'job_start(command:' -A 2 '$tmp/err' | grep -q 'image:'"
says "  ... Antigravity's secret and Pill's Telegram app under neutral env names" "$tmp/err" 'secrets: {AG_CLIENT_SECRET_IN: "PILL_HUB_GOOGLE_ANTIGRAVITY_CLIENT_SECRET", TG_API_ID_IN: "PILL_TELEGRAM_API_ID", TG_API_HASH_IN: "PILL_TELEGRAM_API_HASH"})'
holds "  ... never an env name job_start refuses (PILL_...)" sh -c "! grep -Eq 'secrets: [{] *PILL_' '$tmp/err'"
says "  ... saying the build re-exports it" "$tmp/err" "re-exports it as"
says "  ... its macOS build told to bring Pill's Telegram app" "$tmp/err" 'secrets: {TG_API_ID_IN: "PILL_TELEGRAM_API_ID", TG_API_HASH_IN: "PILL_TELEGRAM_API_HASH"}'
# job_start hands a job plain vault secrets alone, under names that do not
# start with PILL_: a custom one (namespace:name) is refused before the job
# starts, as v1.0.0's first Linux job was.
recipe_secrets_ok() { # file: every secrets: {...} of a recipe is one job_start takes
  python3 -I - "$1" <<'PY'
import re, sys
found = re.findall(r"secrets: \{(.*?)\}", open(sys.argv[1], encoding="utf-8").read())
assert found, "no secrets in the recipe"
for one in found:
    pairs = re.findall(r'(\w+): "([^"]*)"', one)
    assert ", ".join(f'{env}: "{name}"' for env, name in pairs) == one, one
    for env, name in pairs:
        assert re.fullmatch(r"[A-Z][A-Z0-9_]*", env) and not env.startswith("PILL_"), env
        assert re.fullmatch(r"[A-Z][A-Z0-9_]*", name), f"{name} is no plain vault secret"
PY
}
holds "  ... plain vault secrets alone, none of kind custom" recipe_secrets_ok "$tmp/err"
says "  ... the ship run takes this run's other flags" "$tmp/err" "plus this run's other"
recipe_of() { # repo: job_recipe's ship line for a checkout
  bash -c '. "$1"; repo="$2"; commit=abc1234; version=0.1.1-redpill.2 sha=abc1234 app_version=x epoch=1 allow_missing=0 linux_mode=fast; job_recipe' _ "$script" "$1" | grep -- '--dist <dir>'
}
git init -q "$tmp/recipe-clean"
git init -q "$tmp/recipe-dirty"; : >"$tmp/recipe-dirty/changed"
holds "  ... a clean tree's ship run binds the commit alone" test "$(recipe_of "$tmp/recipe-clean" | sed 's/^ *//')" = "pill/scripts/pill-redpill-release --version 0.1.1-redpill.2 --dist <dir>/.pill-redpill-out/ship/dist --commit abc1234"
holds "  ... a dirty tree's (--allow-dirty) interrupts, failing safe" test "$(recipe_of "$tmp/recipe-dirty" | sed 's/^ *//')" = "pill/scripts/pill-redpill-release --version 0.1.1-redpill.2 --dist <dir>/.pill-redpill-out/ship/dist --commit abc1234 --interrupts-threads"
# What the recipe builds is shipped (its ship run has no --dry-run): it
# leaves nothing out, from an --allow-missing dry run too.
recipe_vars_of() { # allow_missing: the vars job_recipe hands build_script
  bash -c '. "$1"; repo="$2"; commit=abc1234; version=0.1.1-redpill.2 sha=abc1234 app_version=x epoch=1 allow_missing="$3" linux_mode=fast; job_recipe' _ "$script" "$tmp/recipe-clean" "$1" | grep -F 'job_start(command:'
}
holds "  ... allow_missing=0 from an --allow-missing run" sh -c 'printf "%s" "$1" | grep -qF " allow_missing=0 linux_mode=" && ! printf "%s" "$1" | grep -qF "allow_missing=1"' _ "$(recipe_vars_of 1)"
holds "  ... and from any other" sh -c 'printf "%s" "$1" | grep -qF " allow_missing=0 linux_mode="' _ "$(recipe_vars_of 0)"
holds "  ... its build_script never takes the builder's own PILL_PACKAGE_ALLOW_MISSING" grep -qF 'else unset PILL_PACKAGE_ALLOW_MISSING; fi' "$tmp/recipe.sh"
# Its pill-hub needs Antigravity's secret: ag_optout=0 even when this run had
# none (ag_optout=1 here), unless the operator passed
# PILL_ALLOW_MISSING_PROVIDER_SECRETS=1.
recipe_optout_of() { # local ag_optout, [PILL_ALLOW_MISSING_PROVIDER_SECRETS]: the recipe's ag_optout=
  env -u PILL_ALLOW_MISSING_PROVIDER_SECRETS ${2:+PILL_ALLOW_MISSING_PROVIDER_SECRETS="$2"} \
    bash -c '. "$1"; repo="$2"; commit=abc1234; version=0.1.1-redpill.2 sha=abc1234 app_version=x epoch=1 allow_missing=0 linux_mode=fast ag_optout="$3"; job_recipe' _ "$script" "$tmp/recipe-clean" "$1" \
    | grep -F 'job_start(command:' | grep -oE ' ag_optout=[^ ]*' | tr -d ' '
}
holds "  ... ag_optout=0 though this run opted out (no secret here)" test "$(recipe_optout_of 1)" = ag_optout=0
holds "  ... ag_optout=0 from a run with the secret" test "$(recipe_optout_of 0)" = ag_optout=0
holds "  ... ag_optout=0 under PILL_ALLOW_MISSING_PROVIDER_SECRETS=0" test "$(recipe_optout_of 1 0)" = ag_optout=0
holds "  ... ag_optout=1 when the operator passed PILL_ALLOW_MISSING_PROVIDER_SECRETS=1" test "$(recipe_optout_of 1 1)" = ag_optout=1
holds "  ... and so, though this run had the secret" test "$(recipe_optout_of 0 1)" = ag_optout=1
: >"$log"
noag_autorun() { # as autorun, with no Antigravity secret nor opt-out in the environment
  (unset PILL_HUB_GOOGLE_ANTIGRAVITY_CLIENT_SECRET PILL_ALLOW_MISSING_PROVIDER_SECRETS FAKE_AG_SECRET; autorun "$@")
}
exits "a --dry-run --build with no Antigravity secret and no home host" 1 noag_autorun FAKE_HOME_PROBE=1 -- "${bargs[@]}"
says "  ... opts out here" "$tmp/err" "provider:  no PILL_HUB_GOOGLE_ANTIGRAVITY_CLIENT_SECRET"
says "  ... prints a recipe whose build needs the secret" "$tmp/err" " rebuild_vm=0 ag_optout=0 ag_secret= "
says_not "  ... never ag_optout=1" "$tmp/err" "ag_optout=1"
: >"$log"
exits "  ... with PILL_ALLOW_MISSING_PROVIDER_SECRETS=1" 1 noag_autorun FAKE_HOME_PROBE=1 PILL_ALLOW_MISSING_PROVIDER_SECRETS=1 -- "${bargs[@]}"
says "  ... the recipe opts out as asked" "$tmp/err" " rebuild_vm=0 ag_optout=1 ag_secret= "
: >"$log"
exits "an --allow-missing dry-run build with no home host" 1 autorun FAKE_HOME_PROBE=1 -- "${bargs[@]}" --allow-missing
says "  ... prints a recipe that leaves nothing out" "$tmp/err" " allow_missing=0 linux_mode=fast "
says_not "  ... never allow_missing=1" "$tmp/err" "allow_missing=1"
says "  ... saying the ship run refuses a tarball without them" "$tmp/err" "refuses a tarball without Cua Driver (cua/) or the Isolated VM's helpers"
says "  ... and a ship run with no --dry-run" "$tmp/err" "pill/scripts/pill-redpill-release --version 0.1.1-redpill.2 --dist <dir>/.pill-redpill-out/ship/dist --commit "
says_not "  ... no VM" "$log" "home-rust new"
says_not "  ... nothing run" "$log" "home-rust run"
says_not "  ... nothing signed" "$log" "pill-release sign"
: >"$log"
exits "auto, home there but full: fails, nothing built" 1 autorun FAKE_HOME_PROBE=0 FAKE_HOME_NEW_RC=1 -- "${bargs[@]}"
says "  ... saying so" "$tmp/err" "home-rust new failed: the Home Sandbox would not make the builder (its reason is above); nothing was built"
says "  ... printing the job_start call" "$tmp/err" "pull: {paths: [\".pill-redpill-out/ship/dist\"]"
says "  ... pointing to --dist" "$tmp/err" "ship that folder with --dist <dir>"
says_not "  ... nothing run" "$log" "home-rust run"
says_not "  ... nothing signed" "$log" "pill-release sign"
: >"$log"
exits "--builder home that will not make the VM fails" 1 autorun FAKE_HOME_PROBE=0 FAKE_HOME_NEW_RC=1 -- "${bargs[@]}" --builder home
says "  ... saying so" "$tmp/err" "home-rust new failed"
says_not "  ... nothing run" "$log" "home-rust run"
: >"$log"
exits "a warm save that fails is a warning" 0 autorun FAKE_HOME_PROBE=0 FAKE_SAVE_RC=1 -- "${bargs[@]}" --builder home
says "  ... said" "$tmp/err" "warning: the warm builder was not saved"
says "  ... the VM deleted all the same" "$log" "home-rust delete hsb-test1"
: >"$log"
exits "a failed build at home: no fallback, no save" 1 autorun FAKE_HOME_PROBE=0 FAKE_BUILD_RC=1 -- "${bargs[@]}"
says "  ... the VM deleted" "$log" "home-rust delete hsb-test1"
says_not "  ... not saved" "$log" "home-rust save"
holds "  ... run once" sh -c "[ \"\$(grep -c '^home-rust run' '$log')\" = 1 ]"
: >"$log"
exits "the warm save is from the main shell, after the build" 0 autorun FAKE_HOME_PROBE=0 -- "${bargs[@]}" --builder home
holds "  ... after the Linux build ended" sh -c "[ \$(grep -n 'leg-end linux-all' '$log' | cut -d: -f1) -lt \$(grep -n 'save-start' '$log' | cut -d: -f1) ]"
holds "  ... and before the VM is deleted" sh -c "[ \$(grep -n 'save-end' '$log' | cut -d: -f1) -lt \$(grep -n 'home-rust delete' '$log' | cut -d: -f1) ]"

# ------------------- --build --include-macos: one web app, two builds at once
pargs=(--version 0.1.1-redpill.2 --changelog "$feed" --key "$key" --allow-dirty --build --dry-run --include-macos)
order() { grep -n -- "$2" "$1" | head -n 1 | cut -d: -f1; } # file text: its first line number
: >"$log"
exits "--build --include-macos" 0 runmac FAKE_UNAME_M=arm64 FAKE_ARM64=1 FAKE_LINUX_SLEEP=2 FAKE_MAC_SLEEP=2 -- "${pargs[@]}"
holds "  ... the web app built once, first" sh -c "[ \"\$(grep -c 'leg-start linux-app' '$log')\" = 1 ] && [ \"\$(grep -c 'leg-start linux-all' '$log')\" = 0 ]"
says "  ... then Linux from it" "$log" "leg-start linux-linux mode=fast"
says "  ... fetched here" "$log" "home-rust get hsb-test1 /workspace/.pill-redpill/app-dist.tar.gz"
says "  ... macOS from the same web app" "$log" "/app-dist 0.1.1-redpill.2 macos"
says "  ... the web app checked first" "$tmp/err" "building the web app on hsb-test1 once, for both builds"
ls_start="$(order "$log" 'leg-start linux-linux')"; ms_start="$(order "$log" 'leg-start macos')"
le_end="$(order "$log" 'leg-end linux-linux')"; me_end="$(order "$log" 'leg-end macos')"
holds "  ... both started before either ended (at once)" sh -c "[ -n '$ls_start' ] && [ -n '$ms_start' ] && [ '$ls_start' -lt '$me_end' ] && [ '$ms_start' -lt '$le_end' ]"
says "  ... Linux's lines marked" "$tmp/err" "[linux] building linux"
says "  ... macOS's lines marked" "$tmp/err" "[macos] compiling macos"
says "  ... logs kept" "$tmp/err" "logs in "
logdir="$(sed -n 's/.* at once; logs in //p' "$tmp/err" | head -n 1)"
holds "  ... the logs are there after the run" sh -c "[ -n '$logdir' ] && grep -q 'compiling macos' '$logdir/macos.log' && grep -q 'building linux' '$logdir/linux.log'"
[ -z "$logdir" ] || rm -rf "$logdir"
says "  ... ships linux" "$tmp/out" "pill-v0.1.1-redpill.2-linux-x86_64.tar.gz"
says "  ... and macos" "$tmp/out" "pill-v0.1.1-redpill.2-macos-aarch64.tar.gz"
says "  ... signed" "$log" "pill-release sign v0.1.1-redpill.2"
says "  ... the sandbox deleted" "$log" "home-rust delete hsb-test1"
: >"$log"
exits "--build --include-macos --app-dist: no web app built first" 0 runmac FAKE_UNAME_M=arm64 FAKE_ARM64=1 -- "${pargs[@]}" --app-dist "$appd"
says "  ... Linux builds its own" "$log" "leg-start linux-all"
says_not "  ... no separate web app build" "$log" "leg-start linux-app"
says "  ... macOS from the one given" "$log" "build-release --app-dist $appd 0.1.1-redpill.2 macos"
: >"$log"
exits "a web app the builder built as another version fails before either build" 1 runmac FAKE_UNAME_M=arm64 FAKE_ARM64=1 FAKE_APP_VERSION=0.0.9 -- "${pargs[@]}"
says "  ... saying so" "$tmp/err" "is not built as 0.1.1-redpill.2"
says_not "  ... no Linux build" "$log" "leg-start linux-linux"
says_not "  ... no macOS build" "$log" "leg-start macos"
says "  ... the sandbox deleted" "$log" "home-rust delete hsb-test1"
: >"$log"
exits "the web app build failing stops the run" 1 runmac FAKE_UNAME_M=arm64 FAKE_ARM64=1 FAKE_APP_RC=1 -- "${pargs[@]}"
says "  ... saying so" "$tmp/err" "the web app build on hsb-test1 failed"
says_not "  ... no macOS build" "$log" "leg-start macos"
: >"$log"
t0="$(date +%s)"
exits "Linux failing stops the macOS build" 1 runmac FAKE_UNAME_M=arm64 FAKE_ARM64=1 FAKE_BUILD_RC=1 FAKE_MAC_SLEEP=30 -- "${pargs[@]}"
t1="$(date +%s)"
holds "  ... at once, not after macOS (30 s)" test $((t1 - t0)) -lt 20
says "  ... naming it" "$tmp/err" "the linux build failed"
says "  ... its output shown" "$tmp/err" "[linux] cargo: error: the build broke"
says_not "  ... macOS never finished" "$log" "leg-end macos"
macpid="$(cat "$log.macpid" 2>/dev/null || true)"
holds "  ... and is stopped" sh -c "[ -n '$macpid' ] && ! kill -0 '$macpid' 2>/dev/null"
says "  ... the sandbox deleted" "$log" "home-rust delete hsb-test1"
says_not "  ... nothing signed" "$log" "pill-release sums"
: >"$log"; rm -f "$log.macpid"
t0="$(date +%s)"
exits "macOS failing stops the Linux build" 1 runmac FAKE_UNAME_M=arm64 FAKE_ARM64=1 FAKE_MAC_RC=1 FAKE_LINUX_SLEEP=30 -- "${pargs[@]}"
t1="$(date +%s)"
holds "  ... at once, not after Linux (30 s)" test $((t1 - t0)) -lt 20
says "  ... naming it" "$tmp/err" "the macos build failed"
says "  ... its output shown" "$tmp/err" "[macos] ld: the macos link broke"
says_not "  ... Linux never finished" "$log" "leg-end linux-linux"
says "  ... the sandbox deleted" "$log" "home-rust delete hsb-test1"
says_not "  ... nothing signed" "$log" "pill-release sums"
# A TERM in the middle: both builds stopped, the sandbox deleted.
: >"$log"; rm -f "$log.macpid"
env -u PILL_REDPILL_KEY -u R2_ACCESS_KEY_ID -u R2_SECRET_ACCESS_KEY -u R2_ENDPOINT -u PILL_REDPILL_BUILDER \
  HOME="$tmp/home" PATH="$macbin:$bin:$PATH" CALLS="$log" PILL_HOME_RUST="$bin/home-rust" \
  FAKE_BOX="$tmp/box" PILL_REDPILL_CARGO_TOML="$cargo" PILL_BUILD_RELEASE="$bin/build-release" SYSCTL="$fake_sysctl" \
  FAKE_UNAME_M=arm64 FAKE_ARM64=1 FAKE_LINUX_SLEEP=30 FAKE_MAC_SLEEP=30 \
  bash "$script" --pill-release "$bin/pill-release" "${pargs[@]}" >"$tmp/out" 2>"$tmp/err" &
rpid=$!
for _ in $(seq 1 100); do grep -q 'leg-start macos' "$log" 2>/dev/null && grep -q 'leg-start linux-linux' "$log" 2>/dev/null && break; sleep 0.1; done
kill -TERM "$rpid"
rc=0; wait "$rpid" || rc=$?
holds "a TERM mid-build exits 143" test "$rc" = 143
macpid="$(cat "$log.macpid" 2>/dev/null || true)"
holds "  ... the macOS build stopped" sh -c "[ -n '$macpid' ] && ! kill -0 '$macpid' 2>/dev/null"
says_not "  ... Linux never finished" "$log" "leg-end linux-linux"
says "  ... the sandbox deleted" "$log" "home-rust delete hsb-test1"
sleep 0.5
# [b] so the pattern never matches this check's own command line.
holds "  ... no stand-in build left running" sh -c "! pgrep -f '$bin/[b]' >/dev/null"

# The same run, started in the background with a signal to come.
bgrun() { # [VAR=value...] -- args: the release with the stand-ins, in the background ($rpid)
  local -a vars=()
  while [ "$1" != -- ]; do vars+=("$1"); shift; done
  shift
  env -u PILL_REDPILL_KEY -u R2_ACCESS_KEY_ID -u R2_SECRET_ACCESS_KEY -u R2_ENDPOINT -u PILL_REDPILL_BUILDER \
    HOME="$tmp/home" PATH="$macbin:$bin:$PATH" CALLS="$log" PILL_HOME_RUST="$bin/home-rust" \
    FAKE_BOX="$tmp/box" PILL_REDPILL_CARGO_TOML="$cargo" PILL_BUILD_RELEASE="$bin/build-release" SYSCTL="$fake_sysctl" \
    FAKE_UNAME_M=arm64 FAKE_ARM64=1 ${vars[@]+"${vars[@]}"} \
    bash "$script" --pill-release "$bin/pill-release" "$@" >"$tmp/out" 2>"$tmp/err" &
  rpid=$!
}
waitfor() { # text: until the calls log holds it (at most 10 s)
  for _ in $(seq 1 100); do grep -q -- "$1" "$log" 2>/dev/null && return 0; sleep 0.1; done
  return 1
}
# A HUP (a closed terminal) in the middle: the same as TERM.
: >"$log"; rm -f "$log.macpid"
bgrun FAKE_LINUX_SLEEP=30 FAKE_MAC_SLEEP=30 -- "${pargs[@]}"
waitfor 'leg-start linux-linux'; waitfor 'leg-start macos'
kill -HUP "$rpid"
rc=0; wait "$rpid" || rc=$?
holds "a HUP mid-build exits 129" test "$rc" = 129
macpid="$(cat "$log.macpid" 2>/dev/null || true)"
holds "  ... the macOS build stopped" sh -c "[ -n '$macpid' ] && ! kill -0 '$macpid' 2>/dev/null"
says "  ... the sandbox deleted" "$log" "home-rust delete hsb-test1"
sleep 0.5
holds "  ... no stand-in build left running" sh -c "! pgrep -f '$bin/[b]' >/dev/null"

# On the Home Sandbox: the warm save never runs when a build failed, and
# never under a leg a signal can stop (P2-2).
hpargs=(--version 0.1.1-redpill.2 --changelog "$feed" --key "$key" --allow-dirty --build --dry-run --include-macos --builder home)
: >"$log"
exits "home, both builds good: saved once, after both" 0 runmac FAKE_UNAME_M=arm64 FAKE_ARM64=1 FAKE_HOME_PROBE=0 FAKE_MAC_SLEEP=1 -- "${hpargs[@]}"
holds "  ... after the macOS build ended" sh -c "[ \$(grep -n 'leg-end macos' '$log' | cut -d: -f1) -lt \$(grep -n 'save-start' '$log' | cut -d: -f1) ]"
holds "  ... before the VM is deleted" sh -c "[ \$(grep -n 'save-end' '$log' | cut -d: -f1) -lt \$(grep -n 'home-rust delete hsb-test1' '$log' | cut -d: -f1) ]"
: >"$log"
exits "home, macOS failing: no save" 1 runmac FAKE_UNAME_M=arm64 FAKE_ARM64=1 FAKE_HOME_PROBE=0 FAKE_MAC_RC=1 -- "${hpargs[@]}"
says "  ... the macOS build named" "$tmp/err" "the macos build failed"
says_not "  ... never saved" "$log" "home-rust save"
says "  ... the VM deleted" "$log" "home-rust delete hsb-test1"
: >"$log"
exits "home, Linux failing: no save" 1 runmac FAKE_UNAME_M=arm64 FAKE_ARM64=1 FAKE_HOME_PROBE=0 FAKE_BUILD_RC=1 FAKE_MAC_SLEEP=30 -- "${hpargs[@]}"
says_not "  ... never saved" "$log" "home-rust save"
says "  ... the VM deleted" "$log" "home-rust delete hsb-test1"
# A TERM during the save: the save ends first, then the VM goes, then 143.
: >"$log"
bgrun FAKE_HOME_PROBE=0 FAKE_SAVE_SLEEP=3 -- "${hpargs[@]}"
waitfor 'save-start'
kill -TERM "$rpid"
rc=0; wait "$rpid" || rc=$?
holds "a TERM during the warm save exits 143" test "$rc" = 143
says "  ... once the save ended" "$log" "save-end"
holds "  ... and only then deletes the VM" sh -c "[ \$(grep -n 'save-end' '$log' | cut -d: -f1) -lt \$(grep -n 'home-rust delete hsb-test1' '$log' | cut -d: -f1) ]"
says "  ... saying why" "$tmp/err" "stopped by a signal once the save ended"
says_not "  ... nothing signed" "$log" "pill-release sign"
# INT: only where this test itself did not start with INT ignored (a job
# runner that starts it in the background, as a sandbox's does): bash can
# never trap a signal ignored when it started, and the release run, started
# at a terminal, does not start so. Job control on, as at a terminal: else
# bash starts the background run below with INT ignored too.
int_rc=0; bash -c 'trap "exit 7" INT; kill -INT $$; sleep 1; exit 0' || int_rc=$?
if [ "$int_rc" = 7 ]; then
  : >"$log"
  set -m
  bgrun FAKE_HOME_PROBE=0 FAKE_SAVE_SLEEP=3 -- "${hpargs[@]}"
  set +m
  waitfor 'save-start'
  kill -INT "$rpid"
  rc=0; wait "$rpid" || rc=$?
  holds "an INT during the warm save exits 130 after it" test "$rc" = 130
  says "  ... the save ended" "$log" "save-end"
  says "  ... the VM deleted" "$log" "home-rust delete hsb-test1"
else
  ok "an INT during the warm save: skipped, INT is ignored where this runs (no trap can take it back)"
fi

# ------------------------------------------------ home-rust, on its own
# A stand-in ssh that is the home host (it runs the command it is given, here)
# and a stand-in pill-sandbox-home there, whose VM lives under $FAKE_VM.
hb="$tmp/hostbin"
mkdir -p "$hb" "$tmp/vm"
cat >"$hb/ssh" <<'EOF'
#!/usr/bin/env bash
for a in "$@"; do [ "$a" != -O ] || exit 0; done
[ "${FAKE_SSH_DOWN:-0}" = 0 ] || { echo "ssh: connect: no route to host" >&2; exit 255; }
n=$#; dest="${!n}"; n=$((n - 1)); dest="${!n}"
echo "ssh $dest" >>"$CALLS"
exec bash -c "${!#}"
EOF
cat >"$hb/plugin" <<'EOF'
#!/usr/bin/env bash
echo "plugin $1 ${2:-} timeout=${PILL_SANDBOX_TIMEOUT_S:-none} token=$([ "${HOME_SANDBOX_TOKEN:-}" = HOSTTOKEN123 ] && echo host || echo wrong)" >>"$CALLS"
has() { local w="$1"; shift; for a in "$@"; do [ "$a" = "$w" ] && return 0; done; return 1; }
case "$1" in
  count) echo '{"active":3}' ;;
  create)
    [ "${FAKE_FULL:-0}" = 0 ] || { echo '{"error":{"code":"capacity_exhausted"}}'; exit 1; }
    if has --from "$@" && [ "${FAKE_NO_BASE:-0}" = 1 ]; then echo '{"error":{"code":"not_found"}}'; exit 1; fi
    if has --from "$@" && [ "${FAKE_BAD_BASE:-0}" = 1 ]; then echo '{"error":{"code":"resume_failed","message":"base is saving"}}'; exit 1; fi
    echo "create-args $*" >>"$CALLS"
    echo '{"id":"vm-1","state":"starting"}' ;;
  status) echo '{"id":"vm-1","state":"running"}' ;;
  exec)
    script="${!#}"
    printf '%s\n---\n' "$script" >>"$FAKE_VM/exec.log"
    case "$script" in
      *"tar -xzf - -C"*) cat >"$FAKE_VM/pack.tgz"; exit "${FAKE_PUT_RC:-0}" ;;
      *boat-rust-tools.sh*) echo "tools" >>"$CALLS"; exit "${FAKE_TOOLS_RC:-0}" ;;
      *setsid*) echo "run-started" >>"$CALLS" ;;
      *"tail -c +1 "*) printf 'compiling pill\n' ;;
      *"tail -c +"*) ;;
      *".rc 2>/dev/null"*)
        if [ "${FAKE_RC_RACE:-0}" = 1 ]; then
          # The run writes its code and exits right after the first look:
          # the real check runs, on files here, with that first cat failing.
          d="$FAKE_VM/race"; rm -rf "$d"; mkdir -p "$d"
          s2="${script//\/workspace\/.home-rust-runs/$d}"
          bash -c 'first=1; cat() { if [ -n "$first" ] && [[ "$1" == *.rc ]]; then first=""; printf "%s\n" "$FAKE_RUN_RC" >"$1"; return 1; fi; command cat "$@"; }; '"$s2"
        else
          echo "${FAKE_RUN_RC:-0}"
        fi ;;
      "cat "*) printf 'artifact-bytes' ;;
    esac ;;
  warm)
    echo "warm-args $*" >>"$CALLS"
    if [ "$2" = delete ]; then
      [ "${FAKE_NO_BASE:-0}" = 0 ] || { echo '{"error":{"code":"not_found"}}'; exit 1; }
      [ "${FAKE_DELETE_RC:-0}" = 0 ] || { echo '{"error":{"code":"conflict"}}'; exit 1; }
      echo '{"name":"x","deleted":true}'
    else
      echo '{"name":"pill-redpill-builder"}'
    fi ;;
  destroy) echo '{"state":"destroyed"}' ;;
esac
EOF
chmod +x "$hb"/*
printf 'HOSTTOKEN123\n' >"$tmp/host-token"
src="$tmp/src"
mkdir -p "$src/pill/target"
git -C "$src" init -q 2>/dev/null
printf 'target/\n' >"$src/.gitignore"
printf 'fn main() {}\n' >"$src/pill/main.rs"
printf 'built' >"$src/pill/target/junk"
git -C "$src" add .gitignore pill/main.rs >/dev/null 2>&1
hr() { # [VAR=value...] -- args: home-rust with the stand-in host
  (
    unset HOME_SANDBOX_URL PILL_HOME_BUILDER_HOST OFFBOX_STATE_DIR
    while [ "$1" != -- ]; do export "${1?}"; shift; done
    shift
    env HOME="$tmp/home" CALLS="$log" FAKE_VM="$tmp/vm" PILL_HOME_BUILDER_SSH="$hb/ssh" \
      PILL_HOME_BUILDER_PLUGIN="$hb/plugin" PILL_HOME_BUILDER_TOKEN_FILE="$tmp/host-token" PILL_HOME_BUILDER_POLL_S=0 \
      bash "$here/home-rust" "$@"
  )
}
check "bash -n home-rust" bash -n "$here/home-rust"
check "home-rust is executable" test -x "$here/home-rust"
: >"$log"
exits "home-rust probe with no host configured" 1 hr -- probe
says "  ... says so" "$tmp/err" "no home host is configured"
check "  ... no SSH" test ! -s "$log"
mkdir -p "$tmp/offbox"
printf '{"url":"http://100.64.0.7:8443/api/v1","disabled":false}\n' >"$tmp/offbox/server.json"
: >"$log"
exits "home-rust probe finds the host in offbox's server.json" 0 hr OFFBOX_STATE_DIR="$tmp/offbox" -- probe
says "  ... as root over SSH" "$log" "ssh root@100.64.0.7"
says "  ... asks pill-sandbox-home there" "$log" "plugin count"
says "  ... with the host's own token, read there" "$log" "token=host"
says "  ... and says it answers" "$tmp/err" "home host root@100.64.0.7 answers (3 sandboxes active)"
printf '{"url":"http://100.64.0.7:8443/api/v1","disabled":true}\n' >"$tmp/offbox/server.json"
exits "home-rust probe with offbox's server.json disabled" 1 hr OFFBOX_STATE_DIR="$tmp/offbox" -- probe
: >"$log"
exits "home-rust probe from HOME_SANDBOX_URL" 0 hr HOME_SANDBOX_URL=http://100.64.0.9:7420 -- probe
says "  ... its host" "$log" "ssh root@100.64.0.9"
: >"$log"
exits "PILL_HOME_BUILDER_HOST wins, with its user" 0 hr HOME_SANDBOX_URL=http://100.64.0.9:7420 PILL_HOME_BUILDER_HOST=builder@home.example -- probe
says "  ... that host" "$log" "ssh builder@home.example"
exits "a host that does not answer over SSH" 1 hr PILL_HOME_BUILDER_HOST=10.0.0.1 FAKE_SSH_DOWN=1 -- probe
says "  ... says so" "$tmp/err" "does not answer over SSH"
exits "a host name with shell in it is refused" 1 hr 'PILL_HOME_BUILDER_HOST=h;rm -rf x' -- probe
hargs=(PILL_HOME_BUILDER_HOST=10.0.0.1 --)
: >"$log"
exits "home-rust new from the warm base" 0 hr "${hargs[@]}" new "$src"
says "  ... prints the VM id" "$tmp/out" "vm-1"
says "  ... 16 vCPU, 32 GiB" "$log" "create-args create --image pill-rust:xlarge"
says "  ... from the warm base, isolated" "$log" "--isolated --from pill-redpill-builder"
says_not "  ... a warm VM needs no tools" "$log" "tools"
says_not "  ... the token never here (stdout)" "$tmp/out" "HOSTTOKEN123"
says_not "  ... nor stderr" "$tmp/err" "HOSTTOKEN123"
holds "  ... the source packed as Git keeps it" sh -c "tar -tzf '$tmp/vm/pack.tgz' | grep -qx 'pill/main.rs'"
holds "  ... no ignored build output" sh -c "! tar -tzf '$tmp/vm/pack.tgz' | grep -q 'target/junk'"
if command -v xattr >/dev/null 2>&1 && xattr -w com.example.test x "$src/pill/main.rs" 2>/dev/null; then
  exits "a source file with extended attributes" 0 hr "${hargs[@]}" sync vm-1 "$src"
  holds "  ... packed with no xattr headers (the VM's GNU tar would warn per file)" sh -c "! gzip -dc '$tmp/vm/pack.tgz' | grep -aq 'LIBARCHIVE.xattr'"
  holds "  ... nor ._ files" sh -c "! tar -tzf '$tmp/vm/pack.tgz' | grep -q '\._'"
fi
: >"$log"
exits "home-rust new with no warm base yet: cold, with the tools" 0 hr FAKE_NO_BASE=1 "${hargs[@]}" new "$src"
says "  ... says so" "$tmp/err" "no warm base pill-redpill-builder yet"
says "  ... the tools put in" "$log" "tools"
says "  ... cold, no --from" "$log" "create-args create --image pill-rust:xlarge --thread pill-redpill-release --ttl 14400 --isolated"
: >"$log"
exits "home-rust new on a full host, asked once" 1 hr FAKE_FULL=1 "${hargs[@]}" new "$src"
says "  ... says why" "$tmp/err" "would not make a VM: capacity_exhausted"
check "  ... prints no id" test ! -s "$tmp/out"
: >"$log"
exits "home-rust run follows to the exit code" 0 hr "${hargs[@]}" run vm-1 cargo build --release
says "  ... started detached" "$log" "run-started"
says "  ... its output" "$tmp/out" "compiling pill"
exits "home-rust run passes a failure's code on" 7 hr FAKE_RUN_RC=7 "${hargs[@]}" run vm-1 false
: >"$log"
exits "home-rust get" 0 hr "${hargs[@]}" get vm-1 /workspace/.pill-redpill/out.tar.gz "$tmp/got"
holds "  ... the file's bytes" sh -c "[ \"\$(cat '$tmp/got')\" = artifact-bytes ]"
: >"$log"
exits "home-rust save" 0 hr "${hargs[@]}" save vm-1 --drop /workspace/.pill-redpill
says "  ... the warm base, given time" "$log" "plugin warm save timeout=900"
says "  ... by name" "$log" "warm-args warm save --name pill-redpill-builder -- vm-1"
exits "home-rust save --drop of a relative path is refused" 2 hr "${hargs[@]}" save vm-1 --drop ../etc
: >"$log"
# pill-deploy's own warm base and size (pill-deploy-warm, --type), through the same commands.
exits "home-rust new --base <another base> --size large" 0 hr "${hargs[@]}" new "$src" --base pill-deploy-warm --size large --name pill-deploy
says "  ... boots from that base" "$log" "--isolated --from pill-deploy-warm"
says "  ... at that size" "$log" "create-args create --image pill-rust:large --thread pill-deploy"
says_not "  ... never the release builder's" "$log" "--from pill-redpill-builder"
: >"$log"
exits "home-rust save --base <another base>" 0 hr "${hargs[@]}" save vm-1 --base pill-deploy-warm --drop /workspace/.pill-deploy
says "  ... saved under that name" "$log" "warm-args warm save --name pill-deploy-warm -- vm-1"
says_not "  ... never over the release builder's" "$log" "--name pill-redpill-builder"
exits "home-rust delete" 0 hr "${hargs[@]}" delete vm-1
exits "home-rust: an unknown command" 2 hr "${hargs[@]}" fly
says "  ... naming reset among them" "$tmp/err" "| delete | reset"

# Step 4: reset, --cold, a broken base named with its reset.
: >"$log"
exits "home-rust reset" 0 hr "${hargs[@]}" reset
says "  ... deletes the warm base" "$log" "warm-args warm delete --name pill-redpill-builder"
says "  ... and says so" "$tmp/err" "warm base pill-redpill-builder deleted; the next build starts cold"
: >"$log"
exits "home-rust reset --base of another" 0 hr "${hargs[@]}" reset --base pill-redpill-smoke-test
says "  ... that one" "$log" "warm-args warm delete --name pill-redpill-smoke-test"
exits "home-rust reset with no base there is no error" 0 hr FAKE_NO_BASE=1 "${hargs[@]}" reset
says "  ... says so" "$tmp/err" "no warm base pill-redpill-builder; nothing to reset"
exits "home-rust reset the host refuses fails" 1 hr FAKE_DELETE_RC=1 "${hargs[@]}" reset
says "  ... naming why" "$tmp/err" "could not delete the warm base pill-redpill-builder (conflict)"
exits "home-rust reset --base that is no base name" 2 hr "${hargs[@]}" reset --base 'Bad Base'
: >"$log"; rm -f "$tmp/vm/exec.log"
exits "home-rust new --cold" 0 hr "${hargs[@]}" new "$src" --cold
says "  ... says so" "$tmp/err" "starting cold (--cold)"
says "  ... no --from" "$log" "create-args create --image pill-rust:xlarge --thread pill-redpill-release --ttl 14400 --isolated"
says_not "  ... not the base" "$log" "--from"
says "  ... the tools put in" "$log" "tools"
: >"$log"
exits "home-rust new from a base the host will not boot" 1 hr FAKE_BAD_BASE=1 "${hargs[@]}" new "$src"
says "  ... names the code" "$tmp/err" "would not make a VM from the warm base pill-redpill-builder: resume_failed"
says "  ... and the reset" "$tmp/err" "pill/scripts/home-rust reset --base pill-redpill-builder"
says_not "  ... no VM made" "$log" "create-args"
exits "a full host gives no reset hint" 1 hr FAKE_FULL=1 "${hargs[@]}" new "$src"
says_not "  ... none" "$tmp/err" "home-rust reset"
exits "home-rust new --size that is no size" 2 hr "${hargs[@]}" new "$src" --size huge
exits "home-rust new --ttl that is no number" 2 hr "${hargs[@]}" new "$src" --ttl soon
# A VM made and then not made ready is destroyed (M8).
: >"$log"
exits "home-rust new whose source cannot be put on the VM" 1 hr FAKE_PUT_RC=1 "${hargs[@]}" new "$src"
says "  ... says so" "$tmp/err" "putting $src on vm-1 failed"
says "  ... destroys the VM it made" "$log" "plugin destroy --"
check "  ... prints no id" test ! -s "$tmp/out"
: >"$log"
exits "home-rust new whose tools do not install" 1 hr FAKE_NO_BASE=1 FAKE_TOOLS_RC=1 "${hargs[@]}" new "$src"
says "  ... says so" "$tmp/err" "putting the tools on vm-1 failed"
says "  ... destroys the VM it made" "$log" "plugin destroy --"
check "  ... prints no id" test ! -s "$tmp/out"
# target/ of all three workspaces kept on the VM (M6).
holds "home-rust's sync keeps pill-vm-krun's target/" grep -qF -- "--exclude=/pill/crates/node/vm/krun/target/" "$tmp/vm/exec.log"
# A run that writes its code between the two looks is not gone (M3).
exits "a run that ends between the looks: its code, not gone" 0 hr FAKE_RC_RACE=1 FAKE_RUN_RC=0 "${hargs[@]}" run vm-1 true
says_not "  ... not gone" "$tmp/err" "gone without an exit code"
exits "  ... and a failure's code the same way" 3 hr FAKE_RC_RACE=1 FAKE_RUN_RC=3 "${hargs[@]}" run vm-1 false
# sccache settings are checked before they go into a root script (M7).
rm -f "$tmp/vm/exec.log"
exits "PILL_HOME_BUILDER_SCCACHE=0" 0 hr PILL_HOME_BUILDER_SCCACHE=0 SCCACHE_CACHE_SIZE=20G "${hargs[@]}" run vm-1 true
holds "  ... in the run" sh -c "grep -qF 'PILL_SCCACHE=0' '$tmp/vm/exec.log' && grep -qF 'SCCACHE_CACHE_SIZE=20G' '$tmp/vm/exec.log'"
for v in yes 2 '1; rm -rf /' ''; do
  [ -n "$v" ] || continue
  : >"$log"
  exits "PILL_HOME_BUILDER_SCCACHE='$v' is refused" 2 hr PILL_HOME_BUILDER_SCCACHE="$v" "${hargs[@]}" run vm-1 true
  says_not "  ... nothing ran" "$log" "run-started"
done
for v in 12GB '1G; id' -1 G; do
  : >"$log"
  exits "SCCACHE_CACHE_SIZE='$v' is refused" 2 hr SCCACHE_CACHE_SIZE="$v" "${hargs[@]}" run vm-1 true
  says_not "  ... nothing ran" "$log" "run-started"
done

# ------------------------------------- whether a release interrupts threads
g="$tmp/gitrepo"
mkdir -p "$g"
git -C "$g" init -q
gc() { git -C "$g" -c user.email=t@example.com -c user.name=t -c commit.gpgsign=false commit -q -m "$1"; git -C "$g" rev-parse HEAD; }
touchf() { mkdir -p "$g/$(dirname "$1")"; echo "$RANDOM" >>"$g/$1"; git -C "$g" add "$1"; }
touchf README.md; c_base="$(gc base)"
touchf pill/crates/hub/src/fleet.rs; touchf pill/client/app/src/x.tsx; touchf pill/changelog/redpill.json; touchf pill/docs/a.md; c_hub="$(gc hub)"
touchf pill/crates/node/src/lib.rs; c_node="$(gc node)"
touchf pill/crates/plugin/src/main.rs; c_cli="$(gc cli)"
touchf crates/engine/src/lib.rs; c_up="$(gc upstream)"
touchf pill/crates/record/src/a.rs; touchf pill/crates/sync/src/a.rs; touchf pill/crates/sandbox-boat/src/a.rs; touchf pill/crates/sandbox-modal/src/a.rs; touchf pill/crates/sandbox-sdk/src/a.rs; c_rec="$(gc record)"
touchf pill/crates/proto/src/wire.rs; c_wire="$(gc wire)"
touchf pill/plugins/telegram/a.json; touchf pill/providers/claude.json; touchf pill/forges/github.json; touchf pill/e2e/a.ts; c_served="$(gc served)"
touchf pill/crates/proto/src/transcript.rs; c_proto="$(gc proto)"
touchf CONTRIBUTING.md; touchf pill/README.md; touchf assets/brand/a.svg; c_docs="$(gc docs)"
touchf pill/crates/files/src/a.rs; c_files="$(gc files)"
touchf pill/crates/hub/src/b.rs; c_hub2="$(gc hub2)"
touchf pill/crates/release/src/trust.rs; c_release="$(gc release)"
touchf pill/crates/gateway/src/a.rs; c_gw="$(gc gateway)"
touchf pill/crates/node/vm/guest/src/a.rs; c_vm="$(gc vm)"
touchf pill/crates/shim/src/a.rs; c_shim="$(gc shim)"
touchf pill/crates/watchdog/src/a.rs; c_wd="$(gc watchdog)"
touchf pill/harnesses/codex.json; c_harn="$(gc harnesses)"
touchf pill/Cargo.lock; c_lock="$(gc lock)"
touchf pill/crates/build_version.rs; c_bv="$(gc build_version)"
touchf pill/somewhere-new/a.txt; c_new="$(gc new)"
# A node file moved, unchanged, into the hub's code: git would see a rename
# and name only the new (hub) path unless renames are off.
git -C "$g" mv pill/crates/node/src/lib.rs pill/crates/hub/src/moved.rs; c_mv="$(gc moved)"
# A sandbox crate no list names (a provider added later) is not the hub's
# until the list says so.
touchf pill/crates/sandbox-future/src/a.rs; c_sfut="$(gc sandbox-future)"
scope() { bash -c ". '$script'; change_scope '$g' \"\$1\" \"\$2\"" _ "$1" "$2"; }
check "change_scope: hub, web app, changelog and docs are the hub's" test "$(scope "$c_base" "$c_hub")" = hub
check "change_scope: the node's code is the nodes'" test "$(scope "$c_hub" "$c_node")" = node
check "change_scope: a node change anywhere in the range counts" test "$(scope "$c_base" "$c_cli")" = node
check "change_scope: the CLI (pill-plugin) alone is the hub's" test "$(scope "$c_node" "$c_cli")" = hub
check "change_scope: upstream crates/ is the nodes'" test "$(scope "$c_cli" "$c_up")" = node
check "change_scope: the record, sync and the sandbox providers alone are the hub's" test "$(scope "$c_up" "$c_rec")" = hub
check "change_scope: wire.rs is the nodes'" test "$(scope "$c_rec" "$c_wire")" = node
check "change_scope: plugins, providers, forges and e2e are the hub's" test "$(scope "$c_wire" "$c_served")" = hub
check "change_scope: the rest of pill-proto is the nodes' too" test "$(scope "$c_served" "$c_proto")" = node
check "change_scope: top-level docs and assets are the hub's" test "$(scope "$c_proto" "$c_docs")" = hub
check "change_scope: pill-files is the nodes'" test "$(scope "$c_docs" "$c_files")" = node
check "change_scope: the hub's own code is the hub's" test "$(scope "$c_files" "$c_hub2")" = hub
check "change_scope: pill-release is the nodes'" test "$(scope "$c_hub2" "$c_release")" = node
check "change_scope: the gateway is the nodes'" test "$(scope "$c_release" "$c_gw")" = node
check "change_scope: the VM guest is the nodes'" test "$(scope "$c_gw" "$c_vm")" = node
check "change_scope: the shim is the nodes'" test "$(scope "$c_vm" "$c_shim")" = node
check "change_scope: the watchdog is the nodes'" test "$(scope "$c_shim" "$c_wd")" = node
check "change_scope: the harnesses are the nodes'" test "$(scope "$c_wd" "$c_harn")" = node
check "change_scope: Cargo.lock is the nodes'" test "$(scope "$c_harn" "$c_lock")" = node
check "change_scope: build_version.rs is the nodes'" test "$(scope "$c_lock" "$c_bv")" = node
check "change_scope: a path on no list is the nodes' (fail safe)" test "$(scope "$c_bv" "$c_new")" = node
check "change_scope: a node file moved into the hub is the nodes'" \
  test "$(GIT_CONFIG_COUNT=1 GIT_CONFIG_KEY_0=diff.renames GIT_CONFIG_VALUE_0=true scope "$c_new" "$c_mv")" = node
check "change_scope: a sandbox crate on no list is the nodes' (fail safe)" test "$(scope "$c_mv" "$c_sfut")" = node
check "change_scope: no live commit is unknown" test "$(scope "" "$c_hub")" = unknown
check "change_scope: a commit not in this history is unknown" test "$(scope 0123456789abcdef0123456789abcdef01234567 "$c_hub")" = unknown

impact() { # live-json to flag node
  printf '%s\n' "$1" >"$tmp/impact-live.json"
  bash -c ". '$script'; release_impact '$g' '$tmp/impact-live.json' \"\$1\" 0.1.1-redpill.5 \"\$2\" \"\$3\"" _ "$2" "$3" "$4"
}
check "release_impact: hub-only keeps threads, carrying node_version forward" \
  test "$(impact '{"commit":"'"$c_base"'","node_version":"0.1.1-redpill.3"}' "$c_hub" "" "")" = "keeps 0.1.1-redpill.3"
check "release_impact: hub-only after a legacy live manifest carries its version forward" \
  test "$(impact '{"commit":"'"$c_base"'","version":"0.1.1-redpill.4"}' "$c_hub" "" "")" = "keeps 0.1.1-redpill.4"
check "release_impact: ... as after one that said it interrupts" \
  test "$(impact '{"commit":"'"$c_base"'","version":"0.1.1-redpill.4","interrupts_threads":true}' "$c_hub" "" "")" = "keeps 0.1.1-redpill.4"
check "release_impact: a hub-only live manifest with no node_version carries none" \
  test "$(impact '{"commit":"'"$c_base"'","version":"0.1.1-redpill.4","interrupts_threads":false}' "$c_hub" "" "")" = "keeps -"
check "release_impact: a pill-proto change interrupts" \
  test "$(impact '{"commit":"'"$c_served"'","node_version":"0.1.1-redpill.3"}' "$c_proto" "" "")" = "interrupts 0.1.1-redpill.5"
check "release_impact: a node change interrupts, at this version" \
  test "$(impact '{"commit":"'"$c_hub"'","node_version":"0.1.1-redpill.3"}' "$c_node" "" "")" = "interrupts 0.1.1-redpill.5"
check "release_impact: a live manifest with no commit fails safe" \
  test "$(impact '{"node_version":"0.1.1-redpill.3"}' "$c_hub" "" "")" = "interrupts 0.1.1-redpill.5"
check "release_impact: a commit this checkout lacks fails safe" \
  test "$(impact '{"commit":"0123456789abcdef0123456789abcdef01234567"}' "$c_hub" "" "")" = "interrupts 0.1.1-redpill.5"
check "release_impact: no live manifest fails safe" \
  test "$(bash -c ". '$script'; release_impact '$g' '' '$c_hub' 0.1.1-redpill.5 '' ''")" = "interrupts 0.1.1-redpill.5"
check "release_impact: --no-interrupts-threads wins over a node diff" \
  test "$(impact '{"commit":"'"$c_hub"'","node_version":"0.1.1-redpill.3"}' "$c_node" off "")" = "keeps 0.1.1-redpill.3"
check "release_impact: --interrupts-threads wins over a hub diff" \
  test "$(impact '{"commit":"'"$c_base"'"}' "$c_hub" on "")" = "interrupts 0.1.1-redpill.5"
check "release_impact: --node-version is taken as given" \
  test "$(impact '{"commit":"'"$c_base"'"}' "$c_hub" "" 0.1.1-redpill.4)" = "keeps 0.1.1-redpill.4"

# And as sign is asked: a live manifest with no commit fails safe.
livenode="$tmp/live-node.json"
printf '{"channel":"redpill","version":"0.1.1-redpill.1","manifest_seq":7,"node_version":"0.1.1-redpill.1"}\n' >"$livenode"
# The node build it names, published: its manifest and signature.
releases="$tmp/releases"
mkdir -p "$releases/v0.1.1-redpill.1"
printf '{"channel":"redpill","version":"0.1.1-redpill.1","manifest_seq":6}\n' >"$releases/v0.1.1-redpill.1/manifest.json"
echo 'a signature' >"$releases/v0.1.1-redpill.1/manifest.json.sig"
live_env=(env FAKE_LIVE="$livenode" FAKE_RELEASES="$releases" HOME="$tmp/home" PATH="$bin:$PATH" CALLS="$log" PILL_REDPILL_CARGO_TOML="$cargo"
  bash "$script" --pill-release "$bin/pill-release" --version 0.1.1-redpill.2 --changelog "$feed" --dist "$dist" --key "$key" --dry-run)
: >"$log"
exits "a live manifest with no commit: signed as interrupting" 0 "${live_env[@]}"
says "  ... at this version" "$log" "--interrupts-threads --node-version 0.1.1-redpill.2"
says "  ... and said" "$tmp/out" "impact:    interrupts running threads"
: >"$log"
exits "--no-interrupts-threads carries the live node_version" 0 "${live_env[@]}" --no-interrupts-threads
says "  ... signed so" "$log" "--no-interrupts-threads --node-version 0.1.1-redpill.1"
says "  ... and said" "$tmp/out" "impact:    the hub alone; threads keep running"
says "  ... the build's manifest fetched" "$log" "/v0.1.1-redpill.1/manifest.json.sig"
says "  ... and carried, re-signed" "$log" "--node-version 0.1.1-redpill.1 --node-manifest "
says "  ... the copy at the live seq + 1, the release at + 2" "$log" "--node-seq 8 --seq 9"
says "  ... and said" "$tmp/out" "seqs:      the release 9, the node build carried 8"
: >"$log"
exits "--seq one above the live seq leaves no seq for the copy carried" 2 "${live_env[@]}" --no-interrupts-threads --seq 8
says "  ... and says to space them" "$tmp/err" "give --seq at least two above the live seq"
says_not "  ... before anything is signed" "$log" "pill-release sign "
: >"$log"
exits "--seq given: the copy just below it" 0 "${live_env[@]}" --no-interrupts-threads --seq 10
says "  ... so" "$log" "--node-seq 9 --seq 10"
: >"$log"
exits "--node-seq given with --seq" 0 "${live_env[@]}" --no-interrupts-threads --seq 10 --node-seq 8
says "  ... as given" "$log" "--node-seq 8 --seq 10"
: >"$log"
exits "--node-seq given alone: the release just above it" 0 "${live_env[@]}" --no-interrupts-threads --node-seq 9
says "  ... so" "$log" "--node-seq 9 --seq 10"
exits "--node-seq at the live seq is refused" 2 "${live_env[@]}" --no-interrupts-threads --seq 10 --node-seq 7
exits "--node-seq at the release's seq is refused" 2 "${live_env[@]}" --no-interrupts-threads --seq 10 --node-seq 10
says "  ... saying so" "$tmp/err" "is not below the release's seq 10"
exits "--node-seq that is no number is refused" 2 "${live_env[@]}" --no-interrupts-threads --node-seq x
: >"$log"
exits "--node-seq with nothing carried: not used" 0 "${live_env[@]}" --interrupts-threads --node-seq 9
says "  ... and said" "$tmp/err" "--node-seq is for a release that keeps threads running"
says_not "  ... nor passed" "$log" "--node-seq"
: >"$log"
mv "$releases" "$releases.away"
exits "--no-interrupts-threads naming a build with no published manifest stops" 1 "${live_env[@]}" --no-interrupts-threads
says "  ... and says to interrupt instead" "$tmp/err" "release with --interrupts-threads"
says_not "  ... before anything is signed" "$log" "pill-release sign "
mkdir -p "$releases/v0.1.1-redpill.1"
printf '{"channel":"redpill","version":"0.1.1-redpill.0"}\n' >"$releases/v0.1.1-redpill.1/manifest.json"
echo 'a signature' >"$releases/v0.1.1-redpill.1/manifest.json.sig"
exits "--no-interrupts-threads naming a build whose manifest is another's stops" 1 "${live_env[@]}" --no-interrupts-threads
says "  ... and says so" "$tmp/err" "is not v0.1.1-redpill.1's manifest"
rm -rf "$releases"; mv "$releases.away" "$releases"
: >"$log"
exits "--interrupts-threads carries no older build" 0 "${live_env[@]}" --interrupts-threads
says_not "  ... none fetched" "$log" "/v0.1.1-redpill.1/manifest.json"
says_not "  ... none carried" "$log" "--node-manifest"
: >"$log"
exits "--node-version is passed on as given" 0 "${live_env[@]}" --interrupts-threads --node-version v0.1.1-redpill.2
says "  ... without its v" "$log" "--interrupts-threads --node-version 0.1.1-redpill.2"
exits "both interruption flags are refused" 2 "${live_env[@]}" --interrupts-threads --no-interrupts-threads

# A chain of hub-only releases: the live one names the same older build and
# carries it; its copy (signed by the key the root holds now) is the one
# carried on, else the build's own.
livechain="$tmp/live-chain.json"
printf '{"channel":"redpill","version":"0.1.1-redpill.1","manifest_seq":7,"interrupts_threads":false,"node_version":"0.1.0-redpill.4"}\n' >"$livechain"
mkdir -p "$releases/v0.1.0-redpill.4"
printf '{"channel":"redpill","version":"0.1.0-redpill.4","manifest_seq":3}\n' >"$releases/v0.1.0-redpill.4/manifest.json"
echo 'a signature' >"$releases/v0.1.0-redpill.4/manifest.json.sig"
printf '{"channel":"redpill","version":"0.1.0-redpill.4","manifest_seq":6}\n' >"$releases/v0.1.1-redpill.1/node-manifest.json"
echo 'a signature' >"$releases/v0.1.1-redpill.1/node-manifest.json.sig"
chain_env=(env FAKE_LIVE="$livechain" FAKE_RELEASES="$releases" HOME="$tmp/home" PATH="$bin:$PATH" CALLS="$log" PILL_REDPILL_CARGO_TOML="$cargo"
  bash "$script" --pill-release "$bin/pill-release" --version 0.1.1-redpill.2 --changelog "$feed" --dist "$dist" --key "$key" --dry-run)
: >"$log"
exits "a chained hub-only release carries the live release's copy" 0 "${chain_env[@]}" --no-interrupts-threads
says "  ... fetched from the live release" "$log" "/v0.1.1-redpill.1/node-manifest.json.sig"
holds "  ... as pill-ci/1, each read" sh -c "grep '^curl ' '$log' >'$tmp/curls' && ! grep -v ' -A pill-ci/1 ' '$tmp/curls'"
says_not "  ... not the build's own" "$log" "/v0.1.0-redpill.4/manifest.json"
says "  ... and said" "$tmp/out" "carried:   v0.1.0-redpill.4 as v0.1.1-redpill.1 carries it"
says "  ... signed so" "$log" "--node-version 0.1.0-redpill.4 --node-manifest "
rm "$releases/v0.1.1-redpill.1/node-manifest.json" "$releases/v0.1.1-redpill.1/node-manifest.json.sig"
: >"$log"
exits "a live release that carries none: the build's own" 0 "${chain_env[@]}" --no-interrupts-threads
says "  ... looked for there first" "$log" "/v0.1.1-redpill.1/node-manifest.json"
says "  ... then the build's own" "$log" "/v0.1.0-redpill.4/manifest.json.sig"
says "  ... and said" "$tmp/out" "carried:   v0.1.0-redpill.4's own manifest"
printf '{"channel":"redpill","version":"0.1.0-redpill.3"}\n' >"$releases/v0.1.1-redpill.1/node-manifest.json"
echo 'a signature' >"$releases/v0.1.1-redpill.1/node-manifest.json.sig"
exits "a live release's copy of another build stops" 1 "${chain_env[@]}" --no-interrupts-threads
says "  ... saying so" "$tmp/err" "is not v0.1.0-redpill.4's manifest"
rm "$releases/v0.1.1-redpill.1/node-manifest.json" "$releases/v0.1.1-redpill.1/node-manifest.json.sig"
check "carry_seqs: --seq given, none for the copy" bash -c ". '$script'; [ \"\$(carry_seqs 7 10 1 '')\" = '10 9' ]"
check "carry_seqs: no live release" bash -c ". '$script'; [ \"\$(carry_seqs '' 1 0 '')\" = '2 1' ]"

# What was built is no named, clean commit: the diff is not trusted.
check "diff_is_built: a clean build" bash -c ". '$script'; diff_is_built 0 0 '' 0"
check "diff_is_built: --allow-dirty on a clean tree" bash -c ". '$script'; diff_is_built 1 0 '' 0"
check "diff_is_built: a dirty tree with no --allow-dirty is refused before, so trusted here" bash -c ". '$script'; diff_is_built 0 1 '' 0"
check "diff_is_built: --dist with --commit" bash -c ". '$script'; diff_is_built 0 0 /d 1"
check "diff_is_built: not a dirty tree built (--allow-dirty)" bash -c ". '$script'; ! diff_is_built 1 1 '' 0"
check "diff_is_built: not --dist with no --commit" bash -c ". '$script'; ! diff_is_built 0 0 /d 0"
livecommit="$tmp/live-commit.json"
printf '{"channel":"redpill","version":"0.1.1-redpill.1","manifest_seq":7,"node_version":"0.1.1-redpill.1","commit":"%s"}\n' "$(git -C "$here/../.." rev-parse HEAD 2>/dev/null || echo 0123456789abcdef0123456789abcdef01234567)" >"$livecommit"
: >"$log"
exits "--dist with no --commit: signed as interrupting" 0 env FAKE_LIVE="$livecommit" HOME="$tmp/home" PATH="$bin:$PATH" CALLS="$log" PILL_REDPILL_CARGO_TOML="$cargo" \
  bash "$script" --pill-release "$bin/pill-release" --version 0.1.1-redpill.2 --changelog "$feed" --dist "$dist" --key "$key" --dry-run
says "  ... at this version" "$log" "--interrupts-threads --node-version 0.1.1-redpill.2"
says "  ... and said why" "$tmp/out" "what was built is no named, clean commit"
: >"$log"
exits "--dist with no --commit and --no-interrupts-threads: as said" 0 env FAKE_LIVE="$livecommit" FAKE_RELEASES="$releases" HOME="$tmp/home" PATH="$bin:$PATH" CALLS="$log" PILL_REDPILL_CARGO_TOML="$cargo" \
  bash "$script" --pill-release "$bin/pill-release" --version 0.1.1-redpill.2 --changelog "$feed" --dist "$dist" --key "$key" --dry-run --no-interrupts-threads
says "  ... signed so" "$log" "--no-interrupts-threads --node-version 0.1.1-redpill.1"
says_not "  ... with no word of the diff" "$tmp/out" "what was built is no named, clean commit"
exits "a --node-version that is no version is refused" 2 "${live_env[@]}" --node-version soon

# Helpers, sourced.
check "host_mac_arch arm64" bash -c ". '$script'; [ \"\$(host_mac_arch arm64 '')\" = aarch64 ]"
check "host_mac_arch under Rosetta is aarch64" bash -c ". '$script'; [ \"\$(host_mac_arch x86_64 1)\" = aarch64 ]"
check "host_mac_arch on Intel is x86_64" bash -c ". '$script'; [ \"\$(host_mac_arch x86_64 0)\" = x86_64 ]"
check "host_mac_arch refuses anything else" bash -c ". '$script'; ! host_mac_arch ppc64 ''"
check "host_arm64 reads \$SYSCTL" bash -c "SYSCTL='$fake_sysctl' FAKE_ARM64=1; export FAKE_ARM64; . '$script'; [ \"\$(host_arm64)\" = 1 ]"
check "host_arm64 never asks PATH's sysctl" bash -c "PATH='$macbin':\"\$PATH\" SYSCTL='$tmp/no-such-sysctl'; . '$script'; [ -z \"\$(host_arm64)\" ]"
check "host_arm64 is empty where hw.optional.arm64 is not" bash -c "SYSCTL='$fake_sysctl'; unset FAKE_ARM64; . '$script'; [ -z \"\$(host_arm64)\" ]"
check "SYSCTL is /usr/sbin/sysctl by default" bash -c "unset SYSCTL; . '$script'; [ \"\$sysctl_bin\" = /usr/sbin/sysctl ]"
check "macos_arches_for fast is the host's alone" bash -c ". '$script'; [ \"\$(macos_arches_for 0 aarch64)\" = aarch64 ]"
check "macos_arches_for reproducible is every arch" bash -c ". '$script'; [ \"\$(macos_arches_for 1 aarch64)\" = 'aarch64 x86_64 universal' ]"

# ------------------------------------------------------ the guest images
check "vm-image-release.sh: bash -n" bash -n "$vm_tool"
check "vm key: 16 hex digits" sh -c "bash '$vm_tool' key '$repo_root' x86_64 | grep -Eqx '[0-9a-f]{16}'"
check "vm key: the same twice" sh -c "[ \"\$(bash '$vm_tool' key '$repo_root' x86_64)\" = '$kx' ]"
check "vm key: each arch its own" test "$kx" != "$ka"
exits "vm key: no other arch" 2 bash "$vm_tool" key "$repo_root" riscv64
# A checkout of its own: the key follows what the image is made of, alone.
kr="$tmp/keyrepo"
mkdir -p "$kr/pill/crates/node/vm/image/out" "$kr/pill/crates/node/vm/image/kernel" "$kr/pill/crates/node/vm/guest/src" "$kr/pill/crates/node/vm/wire/src" "$kr/pill/crates/proto/src" "$kr/pill/crates/hub/src"
printf 'build' >"$kr/pill/crates/node/vm/image/build.sh"
printf 'KERNEL_VERSION=6.12' >"$kr/pill/crates/node/vm/image/kernel/kernel.lock"
printf 'CONFIG_X=y' >"$kr/pill/crates/node/vm/image/kernel/config-x86_64"
printf '[workspace]' >"$kr/pill/Cargo.toml"
printf 'out/\n' >"$kr/pill/crates/node/vm/image/.gitignore"
printf 'fn main() {}' >"$kr/pill/crates/node/vm/guest/src/main.rs"
printf 'pub const SIGNAL: u8 = 7;' >"$kr/pill/crates/node/vm/wire/src/lib.rs"
printf 'pub mod vm;' >"$kr/pill/crates/proto/src/lib.rs"
printf 'lock' >"$kr/pill/crates/node/Cargo.lock"
printf 'hub' >"$kr/pill/crates/hub/src/lib.rs"
git -C "$kr" init -q
k0="$(bash "$vm_tool" key "$kr" x86_64)"
printf ' changed' >>"$kr/pill/crates/hub/src/lib.rs"
check "vm key: the hub's code is not in it" test "$(bash "$vm_tool" key "$kr" x86_64)" = "$k0"
printf 'built' >"$kr/pill/crates/node/vm/image/out/rootfs.img"
check "vm key: what Git ignores is not in it" test "$(bash "$vm_tool" key "$kr" x86_64)" = "$k0"
printf ' // changed' >>"$kr/pill/crates/node/vm/guest/src/main.rs"
k1="$(bash "$vm_tool" key "$kr" x86_64)"
check "vm key: the guest agent is" test "$k1" != "$k0"
printf '\npub const RESIZE: u8 = 8;' >>"$kr/pill/crates/node/vm/wire/src/lib.rs"
k1w="$(bash "$vm_tool" key "$kr" x86_64)"
check "vm key: the wire it shares with the node is" test "$k1w" != "$k1"
k1="$k1w"
printf 'pub mod exec;' >"$kr/pill/crates/proto/src/exec.rs"
k1p="$(bash "$vm_tool" key "$kr" x86_64)"
check "vm key: the protocol it speaks is (a new file too)" test "$k1p" != "$k1"
mkdir -p "$kr/pill/crates/proto/tests" "$kr/pill/crates/proto/fixtures"
printf '#[test] fn t() {}' >"$kr/pill/crates/proto/tests/t.rs"
printf '{}' >"$kr/pill/crates/proto/fixtures/f.json"
check "vm key: the protocol's tests are not" test "$(bash "$vm_tool" key "$kr" x86_64)" = "$k1p"
cp -R "$kr" "$tmp/keycopy"
rm -rf "$tmp/keycopy/.git" "$tmp/keycopy/pill/crates/node/vm/image/out"
check "vm key: a copy with no Git has the checkout's key" test "$(bash "$vm_tool" key "$tmp/keycopy" x86_64)" = "$(bash "$vm_tool" key "$kr" x86_64)"
check "vm kernel-key: a copy with no Git has the checkout's too" test "$(bash "$vm_tool" kernel-key "$tmp/keycopy" x86_64)" = "$(bash "$vm_tool" kernel-key "$kr" x86_64)"
# No git program at all (a sandbox's): the same keys, every file by its
# SHA-256 either way.
nogit="$tmp/nogit-bin"
mkdir -p "$nogit"
for t in bash sh env sort find tr xargs sha256sum shasum perl sed cut wc awk cat dirname mktemp grep head; do
  w="$(command -v "$t" 2>/dev/null || true)"
  [ -z "$w" ] || ln -sf "$w" "$nogit/$t"
done
check "vm key: no git on PATH, the checkout's key" test "$(env PATH="$nogit" bash "$vm_tool" key "$kr" x86_64)" = "$(bash "$vm_tool" key "$kr" x86_64)"
check "vm kernel-key: no git on PATH, the checkout's key" test "$(env PATH="$nogit" bash "$vm_tool" kernel-key "$kr" x86_64)" = "$(bash "$vm_tool" kernel-key "$kr" x86_64)"
check "vm kernel-key: 16 hex digits, not the image's" sh -c "k=\$(bash '$vm_tool' kernel-key '$kr' x86_64); echo \"\$k\" | grep -Eqx '[0-9a-f]{16}' && [ \"\$k\" != \"\$(bash '$vm_tool' key '$kr' x86_64)\" ]"
check "vm kernel-key: each arch its own" test "$(bash "$vm_tool" kernel-key "$kr" x86_64)" != "$(bash "$vm_tool" kernel-key "$kr" aarch64)"
# The protocol alone changed: a new image key, the same kernel key.
kk0="$(bash "$vm_tool" kernel-key "$kr" x86_64)"
ki0="$(bash "$vm_tool" key "$kr" x86_64)"
printf '\npub mod more;' >>"$kr/pill/crates/proto/src/lib.rs"
ki1="$(bash "$vm_tool" key "$kr" x86_64)"
check "vm key: a protocol change is a new image key" test "$ki1" != "$ki0"
check "vm kernel-key: and the same kernel key" test "$(bash "$vm_tool" kernel-key "$kr" x86_64)" = "$kk0"
printf '[workspace]\nresolver = "3"' >"$kr/pill/Cargo.toml"
ki2="$(bash "$vm_tool" key "$kr" x86_64)"
check "vm key: the workspace's Cargo.toml is in it" test "$ki2" != "$ki1"
check "vm kernel-key: and not in the kernel's" test "$(bash "$vm_tool" kernel-key "$kr" x86_64)" = "$kk0"
printf '\nCONFIG_Y=y' >>"$kr/pill/crates/node/vm/image/kernel/config-x86_64"
check "vm kernel-key: the kernel's config is in it" test "$(bash "$vm_tool" kernel-key "$kr" x86_64)" != "$kk0"
check "vm key: and in the image's" test "$(bash "$vm_tool" key "$kr" x86_64)" != "$ki2"

"$bin/mkparts" "$tmp/parts-x" x86_64
exits "repack x86_64" 0 bash "$vm_tool" repack --parts "$tmp/parts-x" --version v0.1.1-redpill.2 --arch x86_64 --out "$tmp/rp"
rpi="$tmp/rp/pill-vm-image-v0.1.1-redpill.2-linux-x86_64.tar.gz"
check "  ... its manifest names the release" sh -c "tar -xzOf '$rpi' manifest.json | jq -e '.version == \"0.1.1-redpill.2\" and .arch == \"x86_64\"' >/dev/null"
check "  ... every other field as built" sh -c "[ \"\$(tar -xzOf '$rpi' manifest.json | jq -c 'del(.version)')\" = \"\$(jq -c 'del(.version)' '$tmp/parts-x/manifest.json')\" ]"
check "  ... an image's files alone" sh -c "[ \"\$(tar -tzf '$rpi' | sed 's#^\./##' | sort | tr '\n' ' ')\" = 'bzImage kernel-source.json manifest.json rootfs-source.json rootfs.img vmlinux ' ]"
check "  ... the parts' manifest left as it was" sh -c "jq -e '.version == \"2026.12.1\"' '$tmp/parts-x/manifest.json' >/dev/null"
check "  ... its sources beside it, naming it and its sum" jq -e --arg s "$(sha_of "$rpi")" \
  '.image == "pill-vm-image-v0.1.1-redpill.2-linux-x86_64.tar.gz" and .image_sha256 == $s and .kernel.name == "linux" and .rootfs.name == "alpine-rootfs"' \
  "$tmp/rp/pill-vm-source-v0.1.1-redpill.2-linux-x86_64.json"
"$bin/mkparts" "$tmp/parts-a" aarch64
exits "repack aarch64: no bzImage" 0 bash "$vm_tool" repack --parts "$tmp/parts-a" --version 0.1.1-redpill.2 --arch aarch64 --out "$tmp/rp"
check "  ... an aarch64 image's files" sh -c "[ \"\$(tar -tzf '$tmp/rp/pill-vm-image-v0.1.1-redpill.2-linux-aarch64.tar.gz' | sed 's#^\./##' | sort | tr '\n' ' ')\" = 'kernel-source.json manifest.json rootfs-source.json rootfs.img vmlinux ' ]"
# GNU tar by the first line of a --version longer than a pipe holds: taken for
# another tar, it would be given bsdtar's options.
gnu=tar
grep -q 'GNU tar' <<<"$(tar --version 2>/dev/null)" || gnu=gtar
if command -v "$gnu" >/dev/null 2>&1; then
  mkdir -p "$tmp/talk"
  awk 'BEGIN { for (i = 0; i < 20000; i++) print "a line of no matter, one of many to fill a pipe" }' >"$tmp/talk/more"
  cat >"$tmp/talk/$gnu" <<STUB
#!/usr/bin/env bash
if [ "\$*" = --version ]; then echo "tar (GNU tar) 1.35"; cat "$tmp/talk/more"; exit; fi
echo "\$*" >>"$tmp/talk/calls"
exec "$(command -v "$gnu")" "\$@"
STUB
  chmod +x "$tmp/talk/$gnu"
  exits "repack with a GNU tar of many words" 0 env PATH="$tmp/talk:$PATH" bash "$vm_tool" repack --parts "$tmp/parts-a" --version 0.1.1-redpill.2 --arch aarch64 --out "$tmp/rp-talk"
  says "  ... known as GNU tar" "$tmp/talk/calls" "--sort=name --format=gnu"
fi
exits "repack: aarch64 parts as x86_64 are refused" 1 bash "$vm_tool" repack --parts "$tmp/parts-a" --version 0.1.1-redpill.2 --arch x86_64 --out "$tmp/rp2"
cp -R "$tmp/parts-x" "$tmp/parts-bad"
printf 'tampered' >"$tmp/parts-bad/rootfs.img"
exits "repack: a part that is not its manifest's sum is refused" 1 bash "$vm_tool" repack --parts "$tmp/parts-bad" --version 0.1.1-redpill.2 --arch x86_64 --out "$tmp/rp2"
check "  ... nothing written" test ! -e "$tmp/rp2/pill-vm-image-v0.1.1-redpill.2-linux-x86_64.tar.gz"
exits "repack: a version that is no plain name is refused" 2 bash "$vm_tool" repack --parts "$tmp/parts-x" --version '../x' --arch x86_64 --out "$tmp/rp2"
exits "build: off Linux, or a bad key, is refused before anything" 2 bash "$vm_tool" build --arch x86_64 --version 1.0.0 --key nothex --kernel-key 0123456789abcdef --out "$tmp/x.tar.gz"
exits "build: a bad kernel key is refused" 2 bash "$vm_tool" build --arch x86_64 --version 1.0.0 --key 0123456789abcdef --kernel-key nothex --out "$tmp/x.tar.gz"
exits "build: no kernel key is refused" 2 bash "$vm_tool" build --arch x86_64 --version 1.0.0 --key 0123456789abcdef --out "$tmp/x.tar.gz"

# build-kernel.sh and build.sh stood in for: each logs its call, and lays
# out what the real one does (build.sh's kernel taken from --kernel).
cat >"$bin/fake-build-kernel" <<'KERNEL'
#!/usr/bin/env bash
set -euo pipefail
a="" o=""
while [ $# -gt 0 ]; do case "$1" in --arch) a="$2"; shift 2 ;; --out) o="$2"; shift 2 ;; *) exit 2 ;; esac; done
echo "build-kernel $a" >>"$CALLS"
[ "${FAKE_KERNEL_RC:-0}" = 0 ] || exit "$FAKE_KERNEL_RC"
mkdir -p "$o"
printf 'kernel %s %s' "$a" "${FAKE_KERNEL_TAG:-k1}" >"$o/vmlinux"
[ "$a" != x86_64 ] || head -c 1024 /dev/zero >"$o/bzImage"
printf 'CONFIG_PILL=y' >"$o/kernel.config"
printf '{"name":"linux","arch":"%s"}\n' "$a" >"$o/kernel-source.json"
KERNEL
cat >"$bin/fake-build-image" <<'IMAGE'
#!/usr/bin/env bash
set -euo pipefail
a="" o="" k="" v=""
while [ $# -gt 0 ]; do case "$1" in --arch) a="$2"; shift 2 ;; --out) o="$2"; shift 2 ;; --kernel) k="$2"; shift 2 ;; --version) v="$2"; shift 2 ;; *) exit 2 ;; esac; done
echo "build-image $a kernel=$k" >>"$CALLS"
echo "build-image-secrets [${PILL_HUB_GOOGLE_ANTIGRAVITY_CLIENT_SECRET-}${PILL_TELEGRAM_API_ID-}${PILL_TELEGRAM_API_HASH-}]" >>"$CALLS"
sha() { if command -v sha256sum >/dev/null 2>&1; then sha256sum "$1" | awk '{print $1}'; else shasum -a 256 "$1" | awk '{print $1}'; fi; }
mkdir -p "$o"
cp "$k/vmlinux" "$k/kernel-source.json" "$o/"
bz=""
if [ "$a" = x86_64 ]; then cp "$k/bzImage" "$o/"; bz="\"bzimage_sha256\": \"$(sha "$o/bzImage")\", "; fi
printf 'rootfs %s %s' "$a" "${FAKE_ROOT_TAG:-r1}" >"$o/rootfs.img"
head -c 65536 /dev/zero >>"$o/rootfs.img"
printf '{"name":"alpine-rootfs"}\n' >"$o/rootfs-source.json"
printf '{"version": "%s", "kernel_sha256": "%s", %s"rootfs_sha256": "%s", "arch": "%s", "kernel_format": "raw", "cmdline": "console=hvc0"}\n' \
  "$v" "$(sha "$o/vmlinux")" "$bz" "$(sha "$o/rootfs.img")" "$a" >"$o/manifest.json"
IMAGE
chmod +x "$bin/fake-build-kernel" "$bin/fake-build-image"
vb() { # vm-image-release.sh build, with the stand-ins and a cache of its own (VB_KERNEL_RC and VB_ROOT_TAG passed on)
  env CALLS="$log" FAKE_KERNEL_RC="${VB_KERNEL_RC:-0}" FAKE_ROOT_TAG="${VB_ROOT_TAG:-r1}" PILL_VM_BUILD_KERNEL="$bin/fake-build-kernel" PILL_VM_BUILD_IMAGE="$bin/fake-build-image" PILL_VM_IMAGE_CACHE="$tmp/bcache" \
    bash "$vm_tool" build --version 1.0.0 "$@"
}
bk1=1111111111111111 bk2=2222222222222222 bkk=aaaaaaaaaaaaaaaa bkk2=bbbbbbbbbbbbbbbb
: >"$log"
exits "build: an empty cache builds the kernel, then the image with it" 0 vb --arch x86_64 --key $bk1 --kernel-key $bkk --out "$tmp/vb/one.tar.gz"
says "  ... the kernel built" "$log" "build-kernel x86_64"
says "  ... the image built with the cached kernel" "$log" "build-image x86_64 kernel=$tmp/bcache/kernel-x86_64-$bkk"
check "  ... the image kept" bash "$vm_tool" parts-ok "$tmp/bcache/x86_64-$bk1" x86_64
check "  ... the kernel kept with its sums" sh -c "[ -f '$tmp/bcache/kernel-x86_64-$bkk/kernel.sha256' ] && grep -q ' bzImage\$' '$tmp/bcache/kernel-x86_64-$bkk/kernel.sha256'"
check "  ... packed with its sum" test "$(awk '{print $1}' "$tmp/vb/one.tar.gz.sha256")" = "$(sha_of "$tmp/vb/one.tar.gz")"
check "  ... holding the image's parts" sh -c "[ \"\$(tar -tzf '$tmp/vb/one.tar.gz' | sed 's#^\./##' | sort | tr '\n' ' ')\" = 'bzImage kernel-source.json manifest.json rootfs-source.json rootfs.img vmlinux ' ]"
check "  ... no .part left" sh -c "! ls -1d '$tmp/bcache'/*.part 2>/dev/null | grep -q ."
# The cache hit: nothing built, the same parts packed again.
: >"$log"
VB_KERNEL_RC=9
exits "build: the same key again comes from the cache" 0 vb --arch x86_64 --key $bk1 --kernel-key $bkk --out "$tmp/vb/two.tar.gz"
says_not "  ... no kernel built" "$log" "build-kernel"
says_not "  ... no image built" "$log" "build-image"
check "  ... the same image" sh -c "[ \"\$(tar -xzOf '$tmp/vb/one.tar.gz' manifest.json)\" = \"\$(tar -xzOf '$tmp/vb/two.tar.gz' manifest.json)\" ]"
# A new image key (the protocol changed), the same kernel key: the root
# alone, on the kernel built before.
: >"$log"
VB_ROOT_TAG=r2
exits "build: a protocol-only change rebuilds the root alone" 0 vb --arch x86_64 --key $bk2 --kernel-key $bkk --out "$tmp/vb/three.tar.gz"
VB_KERNEL_RC=0 VB_ROOT_TAG=r1
says_not "  ... build-kernel.sh not run" "$log" "build-kernel"
says "  ... build.sh run on the cached kernel" "$log" "build-image x86_64 kernel=$tmp/bcache/kernel-x86_64-$bkk"
check "  ... the kernel's bytes as before" sh -c "[ \"\$(tar -xzOf '$tmp/vb/one.tar.gz' vmlinux)\" = \"\$(tar -xzOf '$tmp/vb/three.tar.gz' vmlinux)\" ]"
check "  ... a root of its own" sh -c "tar -xzOf '$tmp/vb/three.tar.gz' rootfs.img | head -c 20 | grep -q r2"
# A damaged kernel in the cache is built again.
printf 'x' >>"$tmp/bcache/kernel-x86_64-$bkk/vmlinux"
: >"$log"
exits "build: a cached kernel whose sum is wrong is built again" 0 vb --arch x86_64 --key 3333333333333333 --kernel-key $bkk --out "$tmp/vb/four.tar.gz"
says "  ... rebuilt" "$log" "build-kernel x86_64"
# --rebuild: both, though cached.
: >"$log"
exits "build --rebuild: kernel and image though cached" 0 vb --arch x86_64 --key $bk2 --kernel-key $bkk --out "$tmp/vb/five.tar.gz" --rebuild
says "  ... the kernel" "$log" "build-kernel x86_64"
says "  ... the image" "$log" "build-image x86_64"
# A kernel build that fails caches nothing.
VB_KERNEL_RC=1
exits "build: a failed kernel build stops it" 1 vb --arch aarch64 --key $bk1 --kernel-key $bkk2 --out "$tmp/vb/six.tar.gz"
VB_KERNEL_RC=0
check "  ... no kernel cached" test ! -e "$tmp/bcache/kernel-aarch64-$bkk2"
check "  ... no image cached" test ! -e "$tmp/bcache/aarch64-$bk1"
# The builder's cache keeps each arch's newest two images and newest two
# kernels, the ones used now among them; a .part and the other arch's stay.
pc="$tmp/pcache"
mkdir -p "$pc"
"$bin/mkparts" "$pc/x86_64-0000000000000001" x86_64 old
for n in 2 3 4; do mkdir -p "$pc/x86_64-000000000000000$n" "$pc/kernel-x86_64-000000000000000$n"; done
mkdir -p "$pc/kernel-x86_64-0000000000000001" "$pc/x86_64-0000000000000009.part" "$pc/aarch64-0000000000000002" "$pc/aarch64-0000000000000003" "$pc/aarch64-0000000000000004" "$pc/kernel-aarch64-0000000000000002"
touch -t 202601010000 "$pc/x86_64-0000000000000001" "$pc/kernel-x86_64-0000000000000001"
touch -t 202601020000 "$pc/x86_64-0000000000000002" "$pc/kernel-x86_64-0000000000000002"
touch -t 202601030000 "$pc/x86_64-0000000000000003" "$pc/kernel-x86_64-0000000000000003"
touch -t 202601040000 "$pc/x86_64-0000000000000004" "$pc/kernel-x86_64-0000000000000004"
touch -t 202501010000 "$pc/x86_64-0000000000000009.part"
exits "build: the cache pruned to each arch's newest two" 0 env CALLS="$log" PILL_VM_IMAGE_CACHE="$pc" \
  bash "$vm_tool" build --version 1.0.0 --arch x86_64 --key 0000000000000001 --kernel-key 0000000000000001 --out "$tmp/vb/p.tar.gz"
check "  ... the oldest image (used now) and the newest kept, the kernels too" sh -c \
  "[ \"\$(cd '$pc' && ls -1 | tr '\n' ' ')\" = 'aarch64-0000000000000002 aarch64-0000000000000003 aarch64-0000000000000004 kernel-aarch64-0000000000000002 kernel-x86_64-0000000000000001 kernel-x86_64-0000000000000004 x86_64-0000000000000001 x86_64-0000000000000004 x86_64-0000000000000009.part ' ]"

# With the release: re-packed from the cache as the release's version.
: >"$log"
exits "--dist: the guest images re-packed from the cache" 0 run --version 0.1.1-redpill.2 --changelog "$feed" --dist "$dist" --key "$key" --dry-run
says "  ... x86_64 said" "$tmp/out" "vm image:  x86_64 $kx from the cache, re-packed as v0.1.1-redpill.2"
says "  ... aarch64 said" "$tmp/out" "vm image:  aarch64 $ka from the cache, re-packed as v0.1.1-redpill.2"
says "  ... x86_64 signed as this version" "$log" "vm-in-release pill-vm-image-v0.1.1-redpill.2-linux-x86_64.tar.gz version=0.1.1-redpill.2 files=bzImage,kernel-source.json,manifest.json,rootfs-source.json,rootfs.img,vmlinux,"
says "  ... aarch64 signed as this version" "$log" "vm-in-release pill-vm-image-v0.1.1-redpill.2-linux-aarch64.tar.gz version=0.1.1-redpill.2 files=kernel-source.json,manifest.json,rootfs-source.json,rootfs.img,vmlinux,"
says "  ... their sources signed beside them" "$log" "pill-vm-source-v0.1.1-redpill.2-linux-aarch64.json pill-vm-source-v0.1.1-redpill.2-linux-x86_64.json"
says_not "  ... no builder asked" "$log" "home-rust"
check "  ... the cache kept" bash "$vm_tool" parts-ok "$PILL_VM_IMAGE_CACHE/x86_64-$kx" x86_64
: >"$log"
exits "--skip-vm-image: none" 0 run --version 0.1.1-redpill.2 --changelog "$feed" --dist "$dist" --key "$key" --dry-run --skip-vm-image
says "  ... said" "$tmp/out" "vm image:  none (--skip-vm-image)"
says "  ... signed" "$log" "pill-release sign v0.1.1-redpill.2"
says_not "  ... without one" "$log" "pill-vm-image"
exits "--skip-vm-image and --rebuild-vm-image" 2 run --version 0.1.1-redpill.2 --changelog "$feed" --dist "$dist" --key "$key" --dry-run --skip-vm-image --rebuild-vm-image
exits "--rebuild-vm-image with --dist" 2 run --version 0.1.1-redpill.2 --changelog "$feed" --dist "$dist" --key "$key" --dry-run --rebuild-vm-image
says "  ... it builds" "$tmp/err" "--rebuild-vm-image builds on the builder: not with --dist"
exits "PILL_VM_IMAGE_ARCHES naming no arch" 2 env PILL_VM_IMAGE_ARCHES=riscv64 HOME="$tmp/home" PATH="$bin:$PATH" CALLS="$log" PILL_REDPILL_CARGO_TOML="$cargo" \
  bash "$script" --pill-release "$bin/pill-release" --version 0.1.1-redpill.2 --changelog "$feed" --dist "$dist" --key "$key" --dry-run

# None in the cache: --dist stops; --dist that brings them ships them.
PILL_VM_IMAGE_CACHE="$tmp/vm-cache-empty"
: >"$log"
exits "--dist, none cached and none in it: stops" 1 run --version 0.1.1-redpill.2 --changelog "$feed" --dist "$dist" --key "$key" --dry-run
says "  ... saying what to do" "$tmp/err" "build it (--build), or with the job_start calls --print-job prints, and ship what they bring back (--dist)"
says_not "  ... never to ship none" "$tmp/err" "--skip-vm-image"
says_not "  ... nothing signed" "$log" "pill-release sign"
mkdir -p "$tmp/vmdist"
cp "$dist"/pill-v*.tar.gz "$tmp/vmdist/"
"$bin/mkparts" "$tmp/parts-d-x" x86_64 from-dist
"$bin/mkparts" "$tmp/parts-d-a" aarch64 from-dist
bash "$vm_tool" repack --parts "$tmp/parts-d-x" --version 0.1.1-redpill.2 --arch x86_64 --out "$tmp/vmdist" >/dev/null
bash "$vm_tool" repack --parts "$tmp/parts-d-a" --version 0.1.1-redpill.2 --arch aarch64 --out "$tmp/vmdist" >/dev/null
: >"$log"
exits "--dist that brings its guest images" 0 run --version 0.1.1-redpill.2 --changelog "$feed" --dist "$tmp/vmdist" --key "$key" --dry-run
says "  ... taken from it" "$tmp/out" "vm image:  x86_64 from --dist"
says "  ... signed" "$log" "vm-in-release pill-vm-image-v0.1.1-redpill.2-linux-aarch64.tar.gz version=0.1.1-redpill.2"
says "  ... not cached: they do not name the inputs they are of" "$tmp/err" "--dist's aarch64 guest image is not kept in the cache: it was built from inputs it does not name, this checkout's are $ka"
check "  ... nothing in the cache" sh -c "! ls -1 '$PILL_VM_IMAGE_CACHE' 2>/dev/null | grep -q ."

# --print-job: a job_start call for the release, and one for each image the
# cache lacks (one pull holds 384 MiB: SANDBOX_ARCHIVE_MOST); the ship run
# keeps what they bring back in the cache.
job_cmds_of() { sed -n 's/^  job_start(command: "\(.*\)",$/\1/p' "$1"; }
image_cmd_of() { job_cmds_of "$1" | grep -F " vm_need=$2 "; } # file arch
pj=(--version 0.1.1-redpill.2 --changelog "$feed" --allow-dirty --print-job)
PILL_VM_IMAGE_CACHE="$tmp/vm-cache-job"
: >"$log"
exits "--print-job, none cached: prints the jobs, with no key, secret or R2 key" 0 env -u PILL_HUB_GOOGLE_ANTIGRAVITY_CLIENT_SECRET \
  HOME="$tmp/home" PATH="$bin:$PATH" CALLS="$log" PILL_HOME_RUST="$bin/home-rust" PILL_REDPILL_BUILDER=boat bash "$script" --pill-release "$bin/pill-release" "${pj[@]}"
cp "$tmp/out" "$tmp/pj.out"
job_cmds_of "$tmp/pj.out" >"$tmp/pj.cmds"
holds "  ... three jobs" test "$(grep -c . "$tmp/pj.cmds")" = 3
holds "  ... the release alone in the first" sh -c "head -n 1 '$tmp/pj.cmds' | grep -F ' vm_need= vm_keys= rebuild_vm=0 ' | grep -qF '&& build_script all'"
holds "  ... aarch64 alone, by its key" sh -c "sed -n 2p '$tmp/pj.cmds' | grep -F ' vm_need=aarch64 vm_keys=aarch64:$ka:$kka rebuild_vm=0 ' | grep -F ' vm_ship=1 ' | grep -qF '&& build_script vm'"
holds "  ... x86_64 alone, by its key" sh -c "sed -n 3p '$tmp/pj.cmds' | grep -F ' vm_need=x86_64 vm_keys=x86_64:$kx:$kkx rebuild_vm=0 ' | grep -F ' vm_ship=1 ' | grep -qF '&& build_script vm'"
for a in aarch64 x86_64; do
  says "  ... $a's two files pulled, into the release's folder" "$tmp/pj.out" "pull: {paths: [\".pill-redpill-out/ship/dist/pill-vm-image-v0.1.1-redpill.2-linux-$a.tar.gz\", \".pill-redpill-out/ship/dist/pill-vm-source-v0.1.1-redpill.2-linux-$a.json\"], to: \"<dir>\"}})"
done
says "  ... the release's own" "$tmp/pj.out" 'pull: {paths: [".pill-redpill-out/ship/dist"], to: "<dir>"}}'
holds "  ... the secrets the release's job's alone" test "$(grep -c 'secrets: {AG_CLIENT_SECRET_IN' "$tmp/pj.out")" = 1
holds "  ... plain vault secrets, which job_start takes" recipe_secrets_ok "$tmp/pj.out"
says_not "  ... no custom one, which it refuses" "$tmp/pj.out" "release:telegram_app_credentials"
says_not "  ... never to skip them" "$tmp/pj.out" "--skip-vm-image"
says_not "  ... no builder asked" "$log" "home-rust"
says_not "  ... nothing signed" "$log" "pill-release sign"
# A reproducible release compiles everything itself; a fast one may take what
# sccache has.
says_not "  ... a fast build may use sccache" "$tmp/pj.out" "PILL_RELEASE_CLEAN"
exits "--print-job --reproducible" 0 run "${pj[@]}" --reproducible
job_cmds_of "$tmp/out" >"$tmp/pjr.cmds"
holds "  ... three jobs" test "$(grep -c . "$tmp/pjr.cmds")" = 3
holds "  ... each one clean, said before boat-rust-env.sh is sourced" test "$(grep -cF 'cd pill && bash scripts/boat-rust-tools.sh >&2 && export PILL_RELEASE_CLEAN=1 && . scripts/boat-rust-env.sh && bash -c ' "$tmp/pjr.cmds")" = 3
exits "--print-job --dry-run: the same jobs" 0 run "${pj[@]}" --dry-run
holds "  ... as before" test "$(job_cmds_of "$tmp/out")" = "$(cat "$tmp/pj.cmds")"
exits "--print-job with --dist" 2 run --version 0.1.1-redpill.2 --changelog "$feed" --print-job --dist "$dist"
exits "--print-job with --print-next" 2 run --changelog "$feed" --print-job --print-next
exits "with no Home Sandbox, a build prints the same jobs" 1 autorun FAKE_HOME_PROBE=1 -- "${bargs[@]}"
holds "  ... an image's as --print-job does" test "$(image_cmd_of "$tmp/err" x86_64)" = "$(sed -n 3p "$tmp/pj.cmds")"

# Each image's job, its command run as printed in a stand-in checkout holding
# what the images are made from (the sandbox's tools stood in for), and the
# files its pull names brought back.
jr="$tmp/jobrun" landed="$tmp/landed"
mkdir -p "$jr/pill/scripts/ci" "$landed" "$tmp/rustbin" "$tmp/sysroot/lib/rustlib/x86_64-unknown-linux-gnu/bin"
mkdir -p "$tmp/sysroot/lib/rustlib/x86_64-unknown-linux-musl" "$tmp/sysroot/lib/rustlib/aarch64-unknown-linux-musl"
copy_inputs() { # to: what the image keys cover, as this checkout has it
  # shellcheck disable=SC2046 # one path a word
  (cd "$repo_root" && tar --exclude=target --exclude='vm/image/out' -cf - $(bash "$vm_tool" key-paths)) | tar -xf - -C "$1"
}
copy_inputs "$jr"
cp "$script" "$vm_tool" "$jr/pill/scripts/"
printf 'exit 0\n' >"$jr/pill/scripts/ci/apt-install.sh"
printf 'exit 0\n' >"$jr/pill/scripts/boat-rust-tools.sh"
printf ':\n' >"$jr/pill/scripts/boat-rust-env.sh"
printf '#!/bin/sh\nif [ "$1" = -vV ]; then echo "host: x86_64-unknown-linux-gnu"; else echo "%s"; fi\n' "$tmp/sysroot" >"$tmp/rustbin/rustc"
printf '#!/bin/sh\nexit 0\n' >"$tmp/sysroot/lib/rustlib/x86_64-unknown-linux-gnu/bin/rust-lld"
chmod +x "$tmp/rustbin/rustc" "$tmp/sysroot/lib/rustlib/x86_64-unknown-linux-gnu/bin/rust-lld"
job_run() { # arch: its printed command, as a job runs it, in a sandbox of its own
  rm -rf "$jr/.pill-redpill-out"
  (cd "$jr" && env CALLS="$log" PILL_TELEGRAM_API_ID="$TG_ID" PILL_TELEGRAM_API_HASH="$TG_HASH" PATH="$tmp/rustbin:$PATH" PILL_VM_IMAGE_CACHE="$tmp/job-cache-$1" \
    PILL_VM_BUILD_KERNEL="$bin/fake-build-kernel" PILL_VM_BUILD_IMAGE="$bin/fake-build-image" sh -c "$(image_cmd_of "$tmp/pj.out" "$1")")
}
for a in aarch64 x86_64; do
  : >"$log"
  exits "$a's job, run as printed" 0 job_run "$a"
  says "  ... builds it" "$log" "build-image $a"
  holds "  ... and it alone" test "$(grep -c '^build-image ' "$log")" = 1
  says "  ... handed none of the release's secrets" "$log" "build-image-secrets []"
  check "  ... its two files, nothing else" sh -c "[ \"\$(ls -1 '$jr/.pill-redpill-out/ship/dist' | tr '\n' ' ')\" = 'pill-vm-image-v0.1.1-redpill.2-linux-$a.tar.gz pill-vm-source-v0.1.1-redpill.2-linux-$a.json ' ]"
  pulled="$(grep -oE "\"\.pill-redpill-out/ship/dist/[^\"]*-linux-$a\.(tar\.gz|json)\"" "$tmp/pj.out" | tr -d '"')"
  check "  ... which its pull names" sh -c "cd '$jr' && tar -cf - $(tr '\n' ' ' <<<"$pulled") | tar -xf - -C '$landed'"
done
jd="$landed/.pill-redpill-out/ship/dist"
cp "$dist"/pill-v*.tar.gz "$jd/"
check "  ... naming the inputs they are of" jq -e --arg k "$ka" '.image_key == $k' "$jd/pill-vm-source-v0.1.1-redpill.2-linux-aarch64.json"
# The checkout moved on between --print-job and the job's start.
printf '\n// later\n' >>"$jr/pill/crates/proto/src/vm.rs"
: >"$log"
exits "a job whose tree is not the key's is refused" 1 job_run aarch64
says "  ... saying so" "$tmp/err" "$(bash "$vm_tool" key "$jr" aarch64), not the $ka asked for: the checkout changed since"
says_not "  ... nothing built" "$log" "build-"
check "  ... nothing to pull" test ! -e "$jr/.pill-redpill-out/ship/dist"

# Shipped: signed as they came, and the cache seeded for the next release.
: >"$log"
exits "--dist with the jobs' guest images" 0 run --version 0.1.1-redpill.2 --changelog "$feed" --dist "$jd" --key "$key" --dry-run
says "  ... from it" "$tmp/out" "vm image:  aarch64 from --dist"
says "  ... signed" "$log" "vm-in-release pill-vm-image-v0.1.1-redpill.2-linux-x86_64.tar.gz version=0.1.1-redpill.2"
says "  ... kept in the cache, said" "$tmp/out" "vm image:  x86_64 $kx from --dist kept in the cache"
check "  ... x86_64 whole there" bash "$vm_tool" parts-ok "$PILL_VM_IMAGE_CACHE/x86_64-$kx" x86_64
check "  ... aarch64 whole there" bash "$vm_tool" parts-ok "$PILL_VM_IMAGE_CACHE/aarch64-$ka" aarch64
check "  ... no .part left" sh -c "! ls -1d '$PILL_VM_IMAGE_CACHE'/*.part 2>/dev/null | grep -q ."
: >"$log"
exits "the next release: re-packed from the cache" 0 run --version 0.1.1-redpill.2 --changelog "$feed" --dist "$dist" --key "$key" --dry-run
says "  ... said" "$tmp/out" "vm image:  aarch64 $ka from the cache, re-packed as v0.1.1-redpill.2"
exits "--print-job, both cached: the release's job alone" 0 run "${pj[@]}"
holds "  ... one job" test "$(job_cmds_of "$tmp/out" | grep -c .)" = 1
says_not "  ... no guest image step" "$tmp/out" "build_script vm"
says "  ... said" "$tmp/out" "this machine's cache has them all"
rm -rf "$PILL_VM_IMAGE_CACHE/x86_64-$kx"
exits "--print-job, one cached: a job for the other" 0 run "${pj[@]}"
holds "  ... x86_64's alone" test "$(job_cmds_of "$tmp/out" | grep -o ' vm_need=[^ ]*' | tr -d '\n')" = " vm_need= vm_need=x86_64"
exits "--print-job --rebuild-vm-image: both, though cached" 0 run "${pj[@]}" --rebuild-vm-image
holds "  ... rebuilt" test "$(job_cmds_of "$tmp/out" | grep -c ' rebuild_vm=1 ')" = 2

# --dist's images are checked before they are signed, and kept only as the
# inputs they name.
PILL_VM_IMAGE_CACHE="$tmp/vm-cache-other"
od="$tmp/otherdist"
fresh_od() { rm -rf "$od"; cp -R "$jd" "$od"; }
fresh_od
bash "$vm_tool" repack --parts "$tmp/parts-d-a" --version 0.1.1-redpill.2 --arch aarch64 --key 0123456789abcdef --out "$od" >/dev/null
: >"$log"
exits "--dist with an image of other inputs than this checkout's is refused" 1 run --version 0.1.1-redpill.2 --changelog "$feed" --dist "$od" --key "$key" --dry-run
says "  ... said" "$tmp/err" "--dist's pill-vm-image-v0.1.1-redpill.2-linux-aarch64.tar.gz was built from 0123456789abcdef, not this checkout's inputs ($ka): run its --print-job job again, or take its two files out of --dist"
says_not "  ... nothing signed" "$log" "pill-release sign"
check "  ... never cached as this checkout's" sh -c "! ls -1d '$PILL_VM_IMAGE_CACHE'/aarch64-* 2>/dev/null | grep -q ."
PILL_VM_IMAGE_CACHE="$tmp/vm-cache-refused"
odi="$od/pill-vm-image-v0.1.1-redpill.2-linux-aarch64.tar.gz" ods="$od/pill-vm-source-v0.1.1-redpill.2-linux-aarch64.json"
resum() { jq --arg s "$(sha_of "$odi")" '.image_sha256 = $s' "$ods" >"$ods.new" && mv "$ods.new" "$ods"; }
fresh_od; printf x >>"$odi"
: >"$log"
exits "--dist with an image its source file does not name is refused" 1 run --version 0.1.1-redpill.2 --changelog "$feed" --dist "$od" --key "$key" --dry-run
says "  ... said" "$tmp/err" "is not the one its pill-vm-source-v0.1.1-redpill.2-linux-aarch64.json names (image_sha256)"
says_not "  ... nothing signed" "$log" "pill-release sign"
fresh_od; printf 'not a tarball' >"$odi"; resum
exits "  ... one that does not unpack" 1 run --version 0.1.1-redpill.2 --changelog "$feed" --dist "$od" --key "$key" --dry-run
says "  ... said" "$tmp/err" "does not unpack"
fresh_od; rm -rf "$tmp/parts-bad"; cp -R "$tmp/parts-d-a" "$tmp/parts-bad"; printf tampered >"$tmp/parts-bad/rootfs.img"; tar -czf "$odi" -C "$tmp/parts-bad" .; resum
exits "  ... one that is not its manifest's sums" 1 run --version 0.1.1-redpill.2 --changelog "$feed" --dist "$od" --key "$key" --dry-run
says "  ... said" "$tmp/err" "does not hold what its manifest names"
fresh_od; tar -czf "$odi" -C "$tmp/parts-d-a" .; resum
exits "  ... one of another version" 1 run --version 0.1.1-redpill.2 --changelog "$feed" --dist "$od" --key "$key" --dry-run
says "  ... said" "$tmp/err" "is not built as v0.1.1-redpill.2"
check "  ... none of them cached" sh -c "! ls -1d '$PILL_VM_IMAGE_CACHE'/aarch64-* 2>/dev/null | grep -q ."
# --skip-vm-image ships none, whatever --dist holds: a broken one here.
: >"$log"
exits "--skip-vm-image with guest images in --dist" 0 run --version 0.1.1-redpill.2 --changelog "$feed" --dist "$od" --key "$key" --dry-run --skip-vm-image
says "  ... said" "$tmp/err" "notice: pill-vm-image-v0.1.1-redpill.2-linux-aarch64.tar.gz in --dist is left out (--skip-vm-image)"
says "  ... signed" "$log" "pill-release sign v0.1.1-redpill.2"
says_not "  ... with no image" "$log" "pill-vm-image"
says_not "  ... nor its sources" "$log" "pill-vm-source"

# --dist of a commit whose image inputs are not this checkout's: the cache,
# keyed by the checkout, is never shipped as that commit's.
mr="$tmp/movedrepo"
mkdir -p "$mr/pill/scripts" "$mr/pill/client/app"
cp "$here/../client/app/index.html" "$mr/pill/client/app/"
copy_inputs "$mr"
cp "$script" "$vm_tool" "$here/pack-web-ui.py" "$mr/pill/scripts/"
printf 'out/\ntarget/\n' >"$mr/.gitignore"
git init -q "$mr"
mr_commit() { git -C "$mr" add -A && git -C "$mr" -c user.email=t@example.com -c user.name=t -c commit.gpgsign=false commit -q -m "$1" && git -C "$mr" rev-parse HEAD; }
mr_run() { # commit args...
  local c="$1"; shift
  env HOME="$tmp/home" PATH="$bin:$PATH" CALLS="$log" PILL_HOME_RUST="$bin/home-rust" PILL_VM_IMAGE_CACHE="${MR_CACHE:-$tmp/vm-cache-moved}" \
    bash "$mr/pill/scripts/pill-redpill-release" --pill-release "$bin/pill-release" --version 0.1.1-redpill.2 --changelog "$feed" --key "$key" --dry-run --commit "$c" "$@"
}
mr_a="$(mr_commit a)"
mkdir -p "$mr/pill/crates/hub"; printf 'hub\n' >"$mr/pill/crates/hub/lib.rs"
mr_hub="$(mr_commit hub)"
for a in aarch64 x86_64; do "$bin/mkparts" "$tmp/vm-cache-moved/$a-$(bash "$vm_tool" key "$mr" "$a")" "$a" moved; done
exits "--dist of an earlier commit, its image inputs unchanged: the cache's" 0 mr_run "$mr_a" --dist "$dist"
printf '\n// later\n' >>"$mr/pill/crates/node/vm/guest/src/lib.rs"
printf 'new\n' >"$mr/pill/crates/node/vm/guest/src/new.rs"
for a in aarch64 x86_64; do "$bin/mkparts" "$tmp/vm-cache-moved/$a-$(bash "$vm_tool" key "$mr" "$a")" "$a" moved; done
: >"$log"
exits "  ... changed in the checkout, uncommitted: refused" 1 mr_run "$mr_hub" --dist "$dist"
says "  ... naming them" "$tmp/err" "(pill/crates/node/vm/guest/src/lib.rs,pill/crates/node/vm/guest/src/new.rs)"
mr_later="$(mr_commit later)"
exits "  ... and committed since: refused" 1 mr_run "$mr_hub" --dist "$dist"
says "  ... saying whose the cache's is" "$tmp/err" "guest image in the cache is this checkout's, not $mr_hub's"
says_not "  ... nothing signed" "$log" "pill-release sign"
exits "  ... the checkout's own commit ships" 0 mr_run "$mr_later" --dist "$dist"
exits "  ... the earlier one with its images in --dist too" 0 mr_run "$mr_hub" --dist "$jd"
says "  ... those" "$log" "vm-in-release pill-vm-image-v0.1.1-redpill.2-linux-aarch64.tar.gz version=0.1.1-redpill.2"

# One version cut again at a commit that changed the wire: the earlier cut's
# images, left in the folder under the same names, never ship as its own.
printf '\n// recut\n' >>"$mr/pill/crates/node/vm/wire/src/lib.rs"
mr_b="$(mr_commit wire)"
kba="$(bash "$vm_tool" key "$mr" aarch64)" kbx="$(bash "$vm_tool" key "$mr" x86_64)"
stale="--dist's pill-vm-image-v0.1.1-redpill.2-linux-aarch64.tar.gz was built from $ka, not $mr_b's inputs ($kba)"
: >"$log"
MR_CACHE="$tmp/vm-cache-recut" exits "a version cut again, its image jobs not run, the earlier images in --dist: refused" 1 mr_run "$mr_b" --dist "$jd"
says "  ... naming both" "$tmp/err" "$stale"
says_not "  ... nothing signed" "$log" "pill-release sign"
check "  ... nothing cached" sh -c "! ls -1 '$tmp/vm-cache-recut' 2>/dev/null | grep -q ."
"$bin/mkparts" "$tmp/vm-cache-recut/aarch64-$kba" aarch64 recut
"$bin/mkparts" "$tmp/vm-cache-recut/x86_64-$kbx" x86_64 recut
: >"$log"
MR_CACHE="$tmp/vm-cache-recut" exits "  ... its own in the cache: refused all the same" 1 mr_run "$mr_b" --dist "$jd"
says "  ... naming both" "$tmp/err" "$stale"
says_not "  ... nothing signed" "$log" "pill-release sign"
check "  ... the cache's own left whole" bash "$vm_tool" parts-ok "$tmp/vm-cache-recut/aarch64-$kba" aarch64
MR_CACHE="$tmp/vm-cache-recut" exits "  ... the earlier files taken out: the cache's ship" 0 mr_run "$mr_b" --dist "$dist"
bd="$tmp/recutdist"
mkdir -p "$bd"; cp "$dist"/pill-v*.tar.gz "$bd/"
bash "$vm_tool" repack --parts "$tmp/vm-cache-recut/aarch64-$kba" --version 0.1.1-redpill.2 --arch aarch64 --key "$kba" --out "$bd" >/dev/null
bash "$vm_tool" repack --parts "$tmp/vm-cache-recut/x86_64-$kbx" --version 0.1.1-redpill.2 --arch x86_64 --key "$kbx" --out "$bd" >/dev/null
MR_CACHE="$tmp/vm-cache-recut2" exits "  ... its own in --dist ship" 0 mr_run "$mr_b" --dist "$bd"
says "  ... and are kept" "$tmp/out" "vm image:  aarch64 $kba from --dist kept in the cache"
: >"$log"
MR_CACHE="$tmp/vm-cache-recut3" exits "  ... and the earlier commit's own with it, though the checkout moved on" 0 mr_run "$mr_a" --dist "$jd"
says "  ... signed" "$log" "vm-in-release pill-vm-image-v0.1.1-redpill.2-linux-aarch64.tar.gz version=0.1.1-redpill.2"
says "  ... said, and not cached as the checkout's" "$tmp/err" "--dist's aarch64 guest image is not kept in the cache: it was built from $ka, this checkout's are $kba"
check "  ... nothing cached" sh -c "! ls -1 '$tmp/vm-cache-recut3' 2>/dev/null | grep -q ."
exits "a release (no --dry-run) for one arch's guest image alone is refused" 2 env PILL_VM_IMAGE_ARCHES=x86_64 HOME="$tmp/home" PATH="$bin:$PATH" CALLS="$log" \
  bash "$script" --pill-release "$bin/pill-release" --version 0.1.1-redpill.2 --changelog "$feed" --dist "$dist" --key "$key"
says "  ... naming the other" "$tmp/err" "PILL_VM_IMAGE_ARCHES leaves out aarch64"
exits "repack: a key that is not one is refused" 2 bash "$vm_tool" repack --parts "$tmp/parts-d-a" --version 1.0.0 --arch aarch64 --key nothex --out "$tmp/rp3"
PILL_VM_IMAGE_CACHE="$tmp/vm-cache-empty"

# None in the cache, --build: the builder builds them, the cache keeps them.
: >"$log"
exits "--build, none cached: built on the builder" 0 run "${bargs[@]}" --builder home
says "  ... asked of the builder, both" "$log" "vm-build need=[aarch64 x86_64] keys=[aarch64:$ka:$kka x86_64:$kx:$kkx] rebuild=0"
says "  ... said" "$tmp/out" "vm image:  x86_64 $kx built on the builder"
says "  ... signed as this version" "$log" "vm-in-release pill-vm-image-v0.1.1-redpill.2-linux-x86_64.tar.gz version=0.1.1-redpill.2"
check "  ... kept in the cache" bash "$vm_tool" parts-ok "$tmp/vm-cache-empty/x86_64-$kx" x86_64
check "  ... as the builder built it" grep -q on-the-builder "$tmp/vm-cache-empty/aarch64-$ka/vmlinux"
: >"$log"
exits "--build again: the cache's, nothing built" 0 run "${bargs[@]}" --builder home
says_not "  ... the builder asked for none" "$log" "vm-build"
says "  ... re-packed" "$tmp/out" "vm image:  aarch64 $ka from the cache, re-packed as v0.1.1-redpill.2"
: >"$log"
exits "--rebuild-vm-image: built though cached" 0 run "${bargs[@]}" --builder home --rebuild-vm-image
says "  ... both, rebuilt" "$log" "vm-build need=[aarch64 x86_64] keys=[aarch64:$ka:$kka x86_64:$kx:$kkx] rebuild=1"
PILL_VM_IMAGE_CACHE="$tmp/vm-cache-bad"
: >"$log"
exits "a built image that is not its manifest's sum stops the run" 1 env FAKE_VM_BAD=aarch64 HOME="$tmp/home" PATH="$bin:$PATH" CALLS="$log" \
  PILL_HOME_RUST="$bin/home-rust" FAKE_BOX="$tmp/box" PILL_REDPILL_CARGO_TOML="$cargo" \
  bash "$script" --pill-release "$bin/pill-release" "${bargs[@]}" --builder home
says "  ... saying so" "$tmp/err" "the aarch64 guest image from hsb-test1 does not hold what its manifest names"
says_not "  ... nothing signed" "$log" "pill-release sign"
check "  ... nothing cached" test ! -e "$tmp/vm-cache-bad/aarch64-$ka"
says "  ... the sandbox deleted" "$log" "home-rust delete hsb-test1"
# The guest image build failing (its own step, after the release's build):
# the Linux build is kept, and the run says how to ship it with images built
# apart.
PILL_VM_IMAGE_CACHE="$tmp/vm-cache-fail"
mkdir -p "$tmp/kept"
: >"$log"
exits "a guest image build that fails stops the run" 1 env FAKE_VM_RC=3 TMPDIR="$tmp/kept" HOME="$tmp/home" PATH="$bin:$PATH" CALLS="$log" \
  PILL_HOME_RUST="$bin/home-rust" FAKE_BOX="$tmp/box" PILL_REDPILL_CARGO_TOML="$cargo" \
  bash "$script" --pill-release "$bin/pill-release" "${bargs[@]}" --builder home
says "  ... asked apart from the release's build" "$log" "vm-build need=[aarch64 x86_64]"
says "  ... which ran first" "$log" "leg-end linux-all"
says "  ... saying how to build them apart" "$tmp/err" "build the guest images with the job_start calls --print-job prints for them"
says_not "  ... never to skip them" "$tmp/err" "--skip-vm-image"
says "  ... and where the Linux build is" "$tmp/err" "the release's Linux build is kept in $tmp/kept/pill-redpill-linux."
check "  ... which is there" sh -c "ls '$tmp/kept'/pill-redpill-linux.*/dist/pill-v0.1.1-redpill.2-linux-x86_64.tar.gz >/dev/null"
says_not "  ... nothing signed" "$log" "pill-release sign"
check "  ... nothing cached" test ! -e "$tmp/vm-cache-fail/aarch64-$ka"
says "  ... the sandbox deleted" "$log" "home-rust delete hsb-test1"
kept_dist="$(ls -1d "$tmp/kept"/pill-redpill-linux.*/dist | head -n 1)"
: >"$log"
exits "  ... and shipped from there with --skip-vm-image" 0 run --version 0.1.1-redpill.2 --changelog "$feed" --dist "$kept_dist" --key "$key" --dry-run --skip-vm-image
says "  ... signed" "$log" "pill-release sign v0.1.1-redpill.2"
PILL_VM_IMAGE_CACHE="$tmp/vm-cache"
check "the cache keeps an arch's newest two" bash -c "
  vm_cache='$tmp/prune'; mkdir -p \"\$vm_cache\"/x86_64-{a,b,c,d} \"\$vm_cache\"/aarch64-a
  touch -t 202601010000 \"\$vm_cache\"/x86_64-a; touch -t 202601020000 \"\$vm_cache\"/x86_64-b; touch -t 202601030000 \"\$vm_cache\"/x86_64-c; touch -t 202601040000 \"\$vm_cache\"/x86_64-d
  . '$script'; vm_cache='$tmp/prune'; vm_cache_prune x86_64 b
  [ \"\$(cd \"\$vm_cache\" && ls -1 | tr '\n' ' ')\" = 'aarch64-a x86_64-b x86_64-d ' ]"

# ------------------------------------------ --skip-vm-image's guard
# A checkout with what a node and its guest image agree on, a live release
# at its first commit, and a commit for each kind of change since.
# Each path it watches is in this checkout: one that moved would be watched
# no more.
agreed="$(bash -c '. "$1"; printf "%s" "$vm_agreed_paths"' _ "$script")"
holds "skip_vm_problem watches the image, guest, wire, protocol and image.rs" test "$(wc -w <<<"$agreed" | tr -d ' ')" = 5
for f in $agreed; do holds "  ... $f is there" test -e "$repo_root/$f"; done
gg="$tmp/guardgit"
gg_commit() { git -C "$gg" add -A && git -C "$gg" -c user.email=t@example.com -c user.name=t -c commit.gpgsign=false commit -q -m "$1" && git -C "$gg" rev-parse HEAD; }
mkdir -p "$gg/pill/packaging" "$gg/pill/crates/hub/src" "$gg/pill/crates/proto/src" "$gg/pill/crates/node/vm/image" "$gg/pill/crates/node/vm/guest/src" "$gg/pill/crates/node/vm/wire/src" "$gg/pill/crates/node/src/vm"
cp "$here/../packaging/harness-pins.json" "$gg/pill/packaging/"
git init -q "$gg"
for f in hub/src/lib.rs proto/src/lib.rs proto/src/vm.rs node/vm/image/build.sh node/vm/guest/src/lib.rs node/vm/wire/src/lib.rs node/src/vm/image.rs node/src/vm/exec.rs; do printf 'one\n' >"$gg/pill/crates/$f"; done
gg_live="$(gg_commit live)"
vm_live() { # file commit arch...: a live manifest carrying these arches' guest images
  local f="$1" c="$2"; shift 2
  jq -n --arg c "$c" '{channel: "redpill", version: "0.1.1-redpill.1", manifest_seq: 7, commit: $c, artifacts: ([{kind: "cli", os: "linux", arch: "x86_64"}] + [$ARGS.positional[] | {kind: "vm-image", os: "linux", arch: .}])}' --args "$@" >"$f"
}
vm_live "$tmp/live-vm.json" "$gg_live" aarch64 x86_64
vm_live "$tmp/live-novm.json" "$gg_live"
vm_live "$tmp/live-x86.json" "$gg_live" x86_64
vm_live "$tmp/live-arm.json" "$gg_live" aarch64
vm_live "$tmp/live-gone.json" 1234567890abcdef1234567890abcdef12345678 aarch64 x86_64
jq 'del(.commit)' "$tmp/live-vm.json" >"$tmp/live-nocommit.json"
problem_of() { bash -c '. "$1"; shift; skip_vm_problem "$@"' _ "$script" "$gg" "$@"; } # state live to dirty
problem_says() { # name text state live to dirty
  local name="$1" text="$2"; shift 2
  problem_of "$@" >"$tmp/problem" 2>&1
  says "$name" "$tmp/problem" "$text"
}
printf 'two\n' >"$gg/pill/crates/hub/src/lib.rs"; printf 'two\n' >"$gg/pill/crates/proto/src/lib.rs"; printf 'two\n' >"$gg/pill/crates/node/src/vm/exec.rs"
gg_hub="$(gg_commit hub)"
holds "skip_vm_problem: none when the live release has both images and only other code changed" test -z "$(problem_of found "$tmp/live-vm.json" "$gg_hub" 0)"
problem_says "  ... no live release" "there is no live redpill release" none "$tmp/live-vm.json" "$gg_hub" 0
problem_says "  ... a live release with no image" "carries no aarch64 guest image" found "$tmp/live-novm.json" "$gg_hub" 0
problem_says "  ... with x86_64's alone" "carries no aarch64 guest image" found "$tmp/live-x86.json" "$gg_hub" 0
problem_says "  ... with aarch64's alone" "carries no x86_64 guest image" found "$tmp/live-arm.json" "$gg_hub" 0
problem_says "  ... a manifest that names no artifacts" "carries no aarch64 guest image" found "$live1" "$gg_hub" 0
problem_says "  ... a live commit not here" "cannot be told: the live release's commit (1234567890abcdef1234567890abcdef12345678)" found "$tmp/live-gone.json" "$gg_hub" 0
problem_says "  ... no live commit" "cannot be told: the live release's commit (none named)" found "$tmp/live-nocommit.json" "$gg_hub" 0
problem_says "  ... a release commit not here" "cannot be told: git diff" found "$tmp/live-vm.json" 1234567890abcdef1234567890abcdef12345678 0
for f in proto/src/vm.rs node/vm/image/build.sh node/vm/guest/src/lib.rs node/vm/wire/src/lib.rs node/src/vm/image.rs; do
  git -C "$gg" checkout -q "$gg_hub"
  printf 'changed\n' >"$gg/pill/crates/$f"
  holds "  ... an uncommitted change to $f is not seen in a clean build" test -z "$(problem_of found "$tmp/live-vm.json" "$gg_hub" 0)"
  problem_says "  ... and is in a dirty one" "changed since the live release (${gg_live:0:12}): pill/crates/$f" found "$tmp/live-vm.json" "$gg_hub" 1
  c="$(gg_commit "$f")"
  problem_says "  ... $f changed" "changed since the live release (${gg_live:0:12}): pill/crates/$f" found "$tmp/live-vm.json" "$c" 0
done
git -C "$gg" checkout -q "$gg_hub"
git -C "$gg" mv pill/crates/node/vm/guest/src/lib.rs pill/crates/hub/src/moved.rs
problem_says "  ... a file moved out of the guest" "pill/crates/node/vm/guest/src/lib.rs" found "$tmp/live-vm.json" "$(gg_commit moved)" 0
git -C "$gg" checkout -q "$gg_hub"
printf 'two\n' >"$gg/pill/crates/node/vm/wire/src/lib.rs"
gg_wire="$(gg_commit wire)"

# Whole runs: a publish of --dist from each commit.
skip_pub() { # live commit args...
  local live="$1" c="$2" d; shift 2
  d="$tmp/guarddist-${c:0:12}"
  [ -d "$d" ] || mkdist "$d" 0.1.1-redpill.2 linux-x86_64 "0.1.1-redpill.2+${c:0:12}"
  env ${live:+FAKE_LIVE="$live"} R2_ACCESS_KEY_ID=R2KEY R2_SECRET_ACCESS_KEY=b R2_ENDPOINT=https://r2.test HOME="$tmp/home" PATH="$bin:$PATH" CALLS="$log" \
    PILL_HARNESS_SMOKE_GIT="$gg" GIT_DIR="$gg/.git" GIT_WORK_TREE="$gg" \
    bash "$script" --pill-release "$bin/pill-release" --version 0.1.1-redpill.2 --changelog "$feed" --key "$key" --dist "$d" --commit "$c" --skip-vm-image "$@"
}
refused() { # name text: the last run's refusal, before anything was signed
  says "  ... $1" "$tmp/err" "$2"
  says "  ... pointing to the images' build" "$tmp/err" "--print-job prints the job_start calls that build them"
  says_not "  ... never to the break-glass flag" "$tmp/err" "--allow-stale-vm-image"
  says_not "  ... GitHub not asked" "$log" "gh run"
  says_not "  ... nothing signed" "$log" "pill-release sign"
  says_not "  ... nothing published" "$log" "PUBLISHED"
}
: >"$log"
exits "--skip-vm-image with no live release is refused" 1 skip_pub "" "$gg_hub"
refused "saying so" "--skip-vm-image: there is no live redpill release"
: >"$log"
exits "--skip-vm-image over a live release with no guest image is refused" 1 skip_pub "$tmp/live-novm.json" "$gg_hub"
refused "saying so" "--skip-vm-image: the live redpill release carries no aarch64 guest image (vm-image) either"
: >"$log"
exits "--skip-vm-image with the wire changed since is refused" 1 skip_pub "$tmp/live-vm.json" "$gg_wire"
refused "naming it" "pill/crates/node/vm/wire/src/lib.rs"
: >"$log"
exits "  ... a dry run is not" 0 skip_pub "$tmp/live-vm.json" "$gg_wire" --dry-run
says "  ... signed, a copy" "$log" "pill-release sign v0.1.1-redpill.2"
says_not "  ... nothing published" "$log" "PUBLISHED"
: >"$log"
exits "  ... nor with --allow-stale-vm-image" 0 skip_pub "$tmp/live-vm.json" "$gg_wire" --allow-stale-vm-image
says "  ... warned" "$tmp/err" "warning: shipping without guest images unchecked (--allow-stale-vm-image)"
says "  ... published" "$log" "PUBLISHED publish v0.1.1-redpill.2"
: >"$log"
exits "--skip-vm-image with both live and nothing of theirs changed ships" 0 skip_pub "$tmp/live-vm.json" "$gg_hub"
says "  ... published" "$log" "PUBLISHED publish v0.1.1-redpill.2"
says_not "  ... with none" "$log" "pill-vm-image"
exits "--allow-stale-vm-image without --skip-vm-image" 2 run --version 0.1.1-redpill.2 --changelog "$feed" --dist "$dist" --key "$key" --dry-run --allow-stale-vm-image
exits "--print-job --skip-vm-image that the ship run would refuse is refused now" 1 run "${pj[@]}" --skip-vm-image
says "  ... saying why" "$tmp/err" "--skip-vm-image: there is no live redpill release"
exits "--print-job --skip-vm-image --allow-stale-vm-image" 0 run "${pj[@]}" --skip-vm-image --allow-stale-vm-image
says "  ... a job that builds none" "$tmp/out" " vm_need= vm_keys= rebuild_vm=0 "
says "  ... and a ship run given the same" "$tmp/out" " --skip-vm-image --allow-stale-vm-image"

# ------------------------------------------------- the harness smoke gate
# harness_smoke_gate, sourced, against the gh stand-in: a release commit
# ships only with a passing pinned harness-smoke.yml run on that exact
# commit whose report carries that commit's harness pins digest.
sg() { # [VAR=value...] -- sha: the gate, sourced
  local envs=()
  while [ "$1" != -- ]; do envs+=("$1"); shift; done
  shift
  env ${envs[@]+"${envs[@]}"} HOME="$tmp/home" PATH="$bin:$PATH" CALLS="$log" PILL_HARNESS_SMOKE_GIT="$smokegit" \
    bash -c ". '$script'; rm -rf '$tmp/sgw'; mkdir -p '$tmp/sgw'; harness_smoke_gate \"\$1\" 0.1.1-redpill.2 '$tmp/sgw'" _ "$@"
}
runs_file() { # name status conclusion [sha]: a run list of one run
  printf '[{"databaseId":7,"headSha":"%s","status":"%s","conclusion":"%s","event":"push","url":"https://example.com/runs/7"}]\n' "${4:-$smoke_sha}" "$2" "$3" >"$tmp/$1.json"
  echo "$tmp/$1.json"
}
report_dir() { # name jq-filter: a harness-smoke-report whose report.json is the passing one, filtered
  local d="$tmp/report-$1"
  rm -rf "$d"; mkdir -p "$d"
  jq --arg c "$smoke_sha" --arg s "$(sha_of "$smokegit/pill/packaging/harness-pins.json")" \
    '{schema: 1, commit: $c, mode: "pinned", pins_sha256: $s, contracts: "pass", overall_status: "pass", harnesses: (.harnesses | map_values({status: "pass"}))} | '"$2" \
    "$smokegit/pill/packaging/harness-pins.json" >"$d/report.json"
  printf '| harness | status |\n| --- | --- |\n| antigravity | pass |\n' >"$d/pass-table.md"
  echo "$d"
}
table="$tmp/smoke-tables/v0.1.1-redpill.2-$(printf '%s' "$smoke_sha" | cut -c1-12).md"
: >"$log"; rm -rf "$tmp/smoke-tables"
exits "harness smoke: a passing pinned run on the exact commit, its pins' digest" 0 sg -- "$smoke_sha"
says "  ... asked for that commit's runs" "$log" "gh run list --repo pill-tech/pill --workflow harness-smoke.yml --commit $smoke_sha"
says "  ... downloaded its report" "$log" "gh api repos/pill-tech/pill/actions/artifacts/9101/zip"
says "  ... says where the pass table is kept" "$tmp/out" "pass table kept at $table"
says "  ... printed for ops/releases" "$tmp/out" "----- ops/releases: v0.1.1-redpill.2 harness smoke -----"
says "  ... the table in it" "$tmp/out" "| fake | pass |"
check "  ... and kept it there" grep -qF "| fake | pass |" "$table"
exits "harness smoke: a passing run beside a newer failed one" 0 sg FAKE_GH_RUNS="$(printf '[{"databaseId":9,"headSha":"%s","status":"completed","conclusion":"failure"},{"databaseId":8,"headSha":"%s","status":"completed","conclusion":"success"}]\n' "$smoke_sha" "$smoke_sha" >"$tmp/two.json"; echo "$tmp/two.json")" -- "$smoke_sha"
says "  ... the passing one's report" "$log" "gh api repos/pill-tech/pill/actions/artifacts/9008/zip"
says "  ... warning of the newer failed run" "$tmp/err" "warning: a newer harness-smoke.yml run on $smoke_sha12 did not pass: run 9 (failure)"
: >"$log"
exits "harness smoke: no setting points the gate at another repository or workflow" 0 sg PILL_HARNESS_SMOKE_REPO=someone/else PILL_HARNESS_SMOKE_WORKFLOW=other.yml -- "$smoke_sha"
says "  ... still pill-tech/pill's harness-smoke.yml" "$log" "gh run list --repo pill-tech/pill --workflow harness-smoke.yml --commit $smoke_sha"
says_not "  ... never the other" "$log" "someone/else"
: >"$log"
exits "harness smoke: no run on the commit fails closed" 1 sg FAKE_GH_RUNS="$(printf '[]\n' >"$tmp/none.json"; echo "$tmp/none.json")" -- "$smoke_sha"
says "  ... saying how to get one" "$tmp/err" "no harness-smoke.yml run on $smoke_sha: run .github/workflows/harness-smoke.yml"
says_not "  ... nothing downloaded" "$log" "gh api"
exits "harness smoke: a failed run fails closed" 1 sg FAKE_GH_RUNS="$(runs_file failed completed failure)" -- "$smoke_sha"
says "  ... saying it failed" "$tmp/err" "run on $smoke_sha failed (failure)"
exits "harness smoke: an unfinished run fails closed" 1 sg FAKE_GH_RUNS="$(runs_file pending in_progress "")" -- "$smoke_sha"
says "  ... saying to wait" "$tmp/err" "has not finished"
exits "harness smoke: a run on another commit fails closed" 1 sg FAKE_GH_RUNS="$(runs_file other completed success 0123456789abcdef0123456789abcdef01234567)" -- "$smoke_sha"
says "  ... none on this one" "$tmp/err" "no harness-smoke.yml run on $smoke_sha"
exits "harness smoke: a report naming another commit fails closed" 1 sg FAKE_GH_REPORT_DIR="$(report_dir wrongsha '.commit = "0123456789abcdef0123456789abcdef01234567"')" -- "$smoke_sha"
says "  ... saying so" "$tmp/err" "names commit 0123456789abcdef0123456789abcdef01234567, not $smoke_sha"
exits "harness smoke: a report of other pins fails closed" 1 sg FAKE_GH_REPORT_DIR="$(report_dir wrongpins '.pins_sha256 = "deadbeef"')" -- "$smoke_sha"
says "  ... saying so" "$tmp/err" "its pins_sha256 deadbeef is not pill/packaging/harness-pins.json's at $smoke_sha"
exits "harness smoke: a latest (nightly) run does not ship a release" 1 sg FAKE_GH_REPORT_DIR="$(report_dir latest '.mode = "latest"')" -- "$smoke_sha"
says "  ... saying so" "$tmp/err" "it ran the latest harnesses, not the pinned ones"
notreport="harness smoke report (JSON with string commit"
exits "harness smoke: failed offline contracts fail closed" 1 sg FAKE_GH_REPORT_DIR="$(report_dir contractsfail '.contracts = "fail"')" -- "$smoke_sha"
says "  ... saying so" "$tmp/err" "its offline contracts (harness_contracts) are fail, not pass"
exits "harness smoke: contracts not run fails closed" 1 sg FAKE_GH_REPORT_DIR="$(report_dir contractsnotrun '.contracts = "not run"')" -- "$smoke_sha"
says "  ... saying so" "$tmp/err" "its offline contracts (harness_contracts) are not run, not pass"
exits "harness smoke: a report with no contracts fails closed" 1 sg FAKE_GH_REPORT_DIR="$(report_dir nocontracts 'del(.contracts)')" -- "$smoke_sha"
says "  ... saying so" "$tmp/err" "$notreport"
exits "harness smoke: an overall fail fails closed" 1 sg FAKE_GH_REPORT_DIR="$(report_dir overall '.overall_status = "fail"')" -- "$smoke_sha"
says "  ... saying so" "$tmp/err" "its overall_status is fail"
exits "harness smoke: one harness failing fails closed" 1 sg FAKE_GH_REPORT_DIR="$(report_dir onefail '.harnesses.antigravity.status = "fail"')" -- "$smoke_sha"
says "  ... naming it" "$tmp/err" "not every harness passed (antigravity: fail)"
exits "harness smoke: a harness missing from the report fails closed" 1 sg FAKE_GH_REPORT_DIR="$(report_dir missing 'del(.harnesses.fx)')" -- "$smoke_sha"
says "  ... naming it" "$tmp/err" "fx: missing"
exits "harness smoke: a report that is not JSON fails closed" 1 sg FAKE_GH_REPORT_DIR="$(d="$(report_dir notjson '.')"; printf 'not json {' >"$d/report.json"; echo "$d")" -- "$smoke_sha"
says "  ... saying so" "$tmp/err" "$notreport"
exits "harness smoke: harnesses as an array fails closed" 1 sg FAKE_GH_REPORT_DIR="$(report_dir harr '.harnesses = []')" -- "$smoke_sha"
says "  ... saying so" "$tmp/err" "$notreport"
exits "harness smoke: harnesses as passing strings fails closed" 1 sg FAKE_GH_REPORT_DIR="$(report_dir hpassstr '.harnesses |= map_values("pass")')" -- "$smoke_sha"
says "  ... saying so" "$tmp/err" "$notreport"
exits "harness smoke: harnesses as failing strings fails closed" 1 sg FAKE_GH_REPORT_DIR="$(report_dir hfailstr '.harnesses |= map_values("fail")')" -- "$smoke_sha"
says "  ... saying so" "$tmp/err" "$notreport"
exits "harness smoke: a harness whose status is no string fails closed" 1 sg FAKE_GH_REPORT_DIR="$(report_dir hstatusbool '.harnesses.antigravity.status = true')" -- "$smoke_sha"
says "  ... saying so" "$tmp/err" "$notreport"
exits "harness smoke: no harnesses at all fails closed" 1 sg FAKE_GH_REPORT_DIR="$(report_dir nohs 'del(.harnesses)')" -- "$smoke_sha"
says "  ... saying so" "$tmp/err" "$notreport"
exits "harness smoke: an empty harnesses object fails closed" 1 sg FAKE_GH_REPORT_DIR="$(report_dir emptyhs '.harnesses = {}')" -- "$smoke_sha"
says "  ... naming the missing" "$tmp/err" "antigravity: missing"
exits "harness smoke: a report that is an array fails closed" 1 sg FAKE_GH_REPORT_DIR="$(report_dir arr '[.]')" -- "$smoke_sha"
says "  ... saying so" "$tmp/err" "$notreport"
exits "harness smoke: an overall_status that is no string fails closed" 1 sg FAKE_GH_REPORT_DIR="$(report_dir overallbool '.overall_status = true')" -- "$smoke_sha"
says "  ... saying so" "$tmp/err" "$notreport"
exits "harness smoke: a harness the pins do not list fails closed" 1 sg FAKE_GH_REPORT_DIR="$(report_dir extra '.harnesses.bogus = {status: "pass"}')" -- "$smoke_sha"
says "  ... naming it" "$tmp/err" "it reports harnesses the pins do not list (bogus)"
exits "harness smoke: a report with no pass table fails closed" 1 sg FAKE_GH_REPORT_DIR="$(d="$(report_dir notable '.')"; rm -f "$d/pass-table.md"; echo "$d")" -- "$smoke_sha"
says "  ... saying so" "$tmp/err" "holds no report.json and pass-table.md"
artifacts() { # name [id created_at expired]...: a run's artifact list, each its own page
  local f="$tmp/artifacts-$1.json"; shift
  while [ $# -gt 0 ]; do
    jq -n --argjson id "$1" --arg at "$2" --argjson expired "$3" \
      '{total_count: 1, artifacts: [{id: $id, name: "harness-smoke-report", expired: $expired, created_at: $at, updated_at: $at}]}'
    shift 3
  done | jq -s . >"$f"
  echo "$f"
}
zip_dir() { # report-dir zip: that folder, zipped
  python3 -I -c 'import shutil, sys; shutil.make_archive(sys.argv[2][:-4], "zip", sys.argv[1])' "$1" "$2"
}
exits "harness smoke: a run with no report artifact fails closed" 1 sg FAKE_GH_ARTIFACTS="$(artifacts none)" -- "$smoke_sha"
says "  ... an answer with no page is no list" "$tmp/err" "run 101's artifact list cannot be read"
printf '[{"total_count":1,"artifacts":[{"id":5,"name":"another-report","expired":false,"created_at":"2027-01-02T10:00:00Z"}]}]\n' >"$tmp/artifacts-other.json"
exits "  ... nor does one of another name pass" 1 sg FAKE_GH_ARTIFACTS="$tmp/artifacts-other.json" -- "$smoke_sha"
says "  ... saying so" "$tmp/err" "run 101 has no harness-smoke-report artifact"
exits "harness smoke: an artifact list GitHub does not give fails closed" 1 sg FAKE_GH_ARTIFACTS_RC=1 -- "$smoke_sha"
says "  ... saying why" "$tmp/err" "run 101's artifacts could not be listed (gh: HTTP 502: Bad Gateway)"
exits "harness smoke: an artifact that does not download fails closed" 1 sg FAKE_GH_DOWNLOAD_RC=1 -- "$smoke_sha"
says "  ... saying why" "$tmp/err" "run 101's harness-smoke-report artifact 9101 could not be downloaded (gh: HTTP 410: Artifact has expired)"
# A run rerun in place keeps each attempt's artifact under the one name, ids
# in no order: the newest by created_at is read, and no other ever is.
zips="$tmp/smoke-zips"; rm -rf "$zips"; mkdir -p "$zips"
zip_dir "$(report_dir attemptpass '.')" "$zips/18460109984.zip"
zip_dir "$(report_dir attemptfail '.overall_status = "fail"')" "$zips/18461077335.zip"
t1=2027-01-02T10:48:09Z t2=2027-01-02T10:56:48Z
for order in "18461077335 $t1 false 18460109984 $t2 false" "18460109984 $t2 false 18461077335 $t1 false"; do
  : >"$log"
  # shellcheck disable=SC2086 # the list's words
  exits "harness smoke: a rerun that passed, its failed first attempt's artifact of a higher id" 0 sg FAKE_GH_ZIPS="$zips" FAKE_GH_ARTIFACTS="$(artifacts rerun $order)" -- "$smoke_sha"
  says "  ... the newest's report read" "$log" "actions/artifacts/18460109984/zip"
  says_not "  ... never the first's" "$log" "actions/artifacts/18461077335/zip"
done
jq '{total_count: 2, artifacts: map(.artifacts[])}' "$tmp/artifacts-rerun.json" >"$tmp/artifacts-onepage.json"
exits "  ... the same from one page, not an array of them" 0 sg FAKE_GH_ZIPS="$zips" FAKE_GH_ARTIFACTS="$tmp/artifacts-onepage.json" -- "$smoke_sha"
: >"$log"
exits "harness smoke: a rerun whose newest attempt failed fails closed" 1 sg FAKE_GH_ZIPS="$zips" FAKE_GH_ARTIFACTS="$(artifacts newfail 18460109984 $t1 false 18461077335 $t2 false)" -- "$smoke_sha"
says "  ... saying so" "$tmp/err" "run 101: its overall_status is fail"
says_not "  ... the older passing one never read" "$log" "actions/artifacts/18460109984/zip"
exits "  ... of one created_at, the higher id is the newest" 1 sg FAKE_GH_ZIPS="$zips" FAKE_GH_ARTIFACTS="$(artifacts tie 18461077335 $t1 false 18460109984 $t1 false)" -- "$smoke_sha"
says "  ... the failed one" "$tmp/err" "run 101: its overall_status is fail"
exits "harness smoke: an older expired artifact beside a live newest one" 0 sg FAKE_GH_ZIPS="$zips" FAKE_GH_ARTIFACTS="$(artifacts oldexp 18461077335 $t1 true 18460109984 $t2 false)" -- "$smoke_sha"
: >"$log"
exits "harness smoke: an expired newest artifact beside an older live one fails closed" 1 sg FAKE_GH_ZIPS="$zips" FAKE_GH_ARTIFACTS="$(artifacts newexp 18460109984 $t1 false 18461077335 $t2 true)" -- "$smoke_sha"
says "  ... saying so" "$tmp/err" "run 101's newest harness-smoke-report artifact (18461077335) has expired"
says_not "  ... nothing downloaded" "$log" "/zip"
exits "harness smoke: artifacts all expired fail closed" 1 sg FAKE_GH_ZIPS="$zips" FAKE_GH_ARTIFACTS="$(artifacts allexp 18461077335 $t1 true 18460109984 $t2 true)" -- "$smoke_sha"
says "  ... saying so" "$tmp/err" "(18460109984) has expired"
for bad in 'not json {' '[]' '{"message":"Not Found"}' '[{"artifacts":[{"id":5,"name":"harness-smoke-report","expired":false}]}]' '[{"artifacts":[{"id":"../5","name":"harness-smoke-report","expired":false,"created_at":"2027-01-02T10:00:00Z"}]}]'; do
  printf '%s\n' "$bad" >"$tmp/artifacts-bad.json"
  : >"$log"
  exits "harness smoke: an artifact list of another shape fails closed" 1 sg FAKE_GH_ARTIFACTS="$tmp/artifacts-bad.json" -- "$smoke_sha"
  says "  ... saying so" "$tmp/err" "run 101's artifact list cannot be read"
  says_not "  ... nothing downloaded" "$log" "/zip"
done
printf '[{"artifacts":[{"id":5.5,"name":"harness-smoke-report","expired":false,"created_at":"2027-01-02T10:00:00Z"}]}]\n' >"$tmp/artifacts-bad.json"
exits "harness smoke: an artifact id that is not digits alone fails closed" 1 sg FAKE_GH_ARTIFACTS="$tmp/artifacts-bad.json" -- "$smoke_sha"
says "  ... saying so" "$tmp/err" "has no numeric id"
# An artifact's zip is not trusted: each of these has the passing report in
# it too, and one entry that stops it.
cat >"$tmp/badzip.py" <<'PY'
import stat, sys, warnings, zipfile

kind, report, out = sys.argv[1:]
warnings.simplefilter("ignore")
with zipfile.ZipFile(out, "w", zipfile.ZIP_DEFLATED) as z:
    for name in ("report.json", "pass-table.md"):
        if not (kind == "symlink" and name == "pass-table.md"):
            z.write(report + "/" + name, name)
    if kind in ("symlink", "fifo"):
        e = zipfile.ZipInfo("pass-table.md" if kind == "symlink" else "pipe")
        e.create_system = 3
        e.external_attr = ((stat.S_IFLNK if kind == "symlink" else stat.S_IFIFO) | 0o644) << 16
        z.writestr(e, "/etc/passwd")
    elif kind == "bomb":
        z.writestr("contracts.log", b"\0" * (16 * 1024 * 1024))
    elif kind == "twice":
        z.writestr("report.json", "{}")
    elif kind == "plain":
        z.writestr("logs/", "")
        z.writestr("logs/contracts.log", "ok")
    else:
        z.writestr({"traversal": "../escaped", "nested": "logs/../../escaped", "absolute": "/escaped", "drive": "C:escaped", "backslash": "..\\escaped"}[kind], "x")
PY
passing="$(report_dir zipped '.')"
one="$(artifacts one 5 $t1 false)"
unpacks() { # words kind rc: the gate on badzip.py's zip of that kind
  rm -f "$zips/5.zip"
  python3 -I "$tmp/badzip.py" "$2" "$passing" "$zips/5.zip"
  exits "$1" "$3" sg FAKE_GH_ZIPS="$zips" FAKE_GH_ARTIFACTS="$one" -- "$smoke_sha"
}
unpacks "harness smoke: an artifact with other plain files and a folder" plain 0
holds "  ... only the report and the table taken out" test "$(cd "$tmp/sgw/smoke/run-101" && echo *)" = "artifact.zip artifacts.json pass-table.md report.json"
while read -r kind why; do
  unpacks "harness smoke: an artifact zip with a bad entry ($kind) fails closed" "$kind" 1
  says "  ... saying why" "$tmp/err" "run 101's harness-smoke-report artifact 5 cannot be unpacked ($why"
  holds "  ... nothing taken out of it" test ! -e "$tmp/sgw/smoke/run-101/report.json"
  holds "  ... nor put beside it" test -z "$(find "$tmp/sgw" -name '*escaped*')"
done <<'EOF'
traversal unsafe path '../escaped'
nested unsafe path 'logs/../../escaped'
absolute unsafe path '/escaped'
drive unsafe path 'C:escaped'
backslash unsafe path
symlink 'pass-table.md' is not a plain file
fifo 'pipe' is not a plain file
twice 'report.json' is in it twice
bomb it unpacks to over 16 MiB
EOF
head -c 200 "$zips/18460109984.zip" >"$zips/5.zip"
exits "harness smoke: an artifact cut short fails closed" 1 sg FAKE_GH_ZIPS="$zips" FAKE_GH_ARTIFACTS="$one" -- "$smoke_sha"
says "  ... saying so" "$tmp/err" "cannot be unpacked (not a readable zip archive"
# The exit trap deletes the sandbox the global id names, and sees a
# function's own locals when it stops inside one: none may be called id.
# The script's own cleanup and traps, with no sandbox made, then with one.
trapped() { # sandbox-id command [VAR=value...]: command, sourced, under them
  local box="$1" cmd="$2"; shift 2
  env "$@" HOME="$tmp/home" PATH="$bin:$PATH" CALLS="$log" FAKE_BOX="$tmp/box" PILL_HARNESS_SMOKE_GIT="$smokegit" \
    bash -c ". '$script'; work='$tmp/trapw'; mkdir -p \"\$work\"; id='$box' cli='$bin/home-rust'; stop_legs() { :; }; $(sed -n "/^cleanup() {/,/^)' HUP/p" "$script")
$cmd"
}
holds "the script's own cleanup and traps are found" sh -c "sed -n \"/^cleanup() {/,/^)' HUP/p\" '$script' | grep -q '^trap cleanup EXIT'"
tg_stopped="jq() { kill -TERM \$\$; cat; }; telegram_app_env"
for box in "" box-1; do
  : >"$log"
  exits "a smoke gate that fails${box:+, a sandbox made}" 1 trapped "$box" "harness_smoke_gate $smoke_sha 0.1.1-redpill.2 \"\$work\"" FAKE_GH_REPORT_DIR="$(report_dir trapfail '.overall_status = "fail"')"
  says "  ... by the gate" "$tmp/err" "run 101: its overall_status is fail"
  says_not "  ... deletes no sandbox named after the run" "$log" "delete 101"
  says_not "  ... nor says it did" "$tmp/err" "sandbox 101"
  holds "  ... only the run's own, if any" test "$(grep ' delete ' "$log")" = "${box:+home-rust delete $box}"
  : >"$log"
  exits "a run stopped while it reads Pill's Telegram app${box:+, a sandbox made}" 143 trapped "$box" "$tg_stopped" TELEGRAM_APP_CREDS_IN="$TG_JSON" PILL_TELEGRAM_API_ID="$TG_ID" PILL_TELEGRAM_API_HASH="$TG_HASH"
  says_not "  ... deletes no sandbox named after its api_id" "$log" "$TG_ID"
  says_not "  ... nor says it did" "$tmp/err" "$TG_ID"
  : >"$log"
  exits "Pill's Telegram app given by half${box:+, a sandbox made}" 1 trapped "$box" 'telegram_app_env || fail "not read"' PILL_TELEGRAM_API_ID="$TG_ID"
  says_not "  ... deletes no sandbox named after its api_id" "$log" "$TG_ID"
done
holds "no function's local is called id" sh -c '! grep -nE "^[[:space:]]*local ([^#]*[[:space:]])?id(=|[[:space:]]|\$)" "$1"' _ "$script"
exits "harness smoke: GitHub not answering fails closed" 1 sg FAKE_GH_LIST_RC=4 -- "$smoke_sha"
says "  ... saying so" "$tmp/err" "could not ask GitHub"
exits "harness smoke: a short commit is refused" 1 sg -- "$(printf '%s' "$smoke_sha" | cut -c1-12)"
git -C "$smokegit" rm -q pill/packaging/harness-pins.json
git -C "$smokegit" -c user.email=t@example.com -c user.name=t -c commit.gpgsign=false commit -q -m "no pins"
nopins_sha="$(git -C "$smokegit" rev-parse HEAD)"
git -C "$smokegit" checkout -q "$smoke_sha"
exits "harness smoke: a commit with no harness pins fails closed" 1 sg -- "$nopins_sha"
says "  ... saying so" "$tmp/err" "has no pill/packaging/harness-pins.json"
for call in "api repos/pill-tech/pill" "api repos/someone/else/actions/artifacts/5/zip" "api --paginate repos/pill-tech/pill/actions/runs/5/artifacts" "run download 5"; do
  # shellcheck disable=SC2086 # the call's words
  exits "the gh stand-in fails loudly on any other call ($call)" 99 env CALLS="$log" "$bin/gh" $call
done

# The gate in a release: before anything is signed or published.
pub_env=(env R2_ACCESS_KEY_ID=R2KEY R2_SECRET_ACCESS_KEY=b R2_ENDPOINT=https://r2.test HOME="$tmp/home" PATH="$bin:$PATH" CALLS="$log" PILL_HARNESS_SMOKE_GIT="$smokegit"
  bash "$script" --pill-release "$bin/pill-release" --version 0.1.1-redpill.2 --changelog "$feed" --dist "$pubdist" --key "$key")
: >"$log"
exits "a publish of --dist with no --commit is refused" 1 "${pub_env[@]}"
says "  ... by the harness smoke gate" "$tmp/err" "harness smoke gate: no commit to check"
says_not "  ... nothing signed" "$log" "pill-release sign"
: >"$log"
exits "a publish whose commit has no passing smoke run is refused" 1 env FAKE_GH_RUNS="$(runs_file pubfail completed failure)" "${pub_env[@]:1}" --commit "$smoke_sha"
says_not "  ... nothing signed" "$log" "pill-release sign"
says_not "  ... nothing published" "$log" "PUBLISHED"
: >"$log"
exits "a publish whose report names other pins is refused" 1 env FAKE_GH_REPORT_DIR="$(report_dir pubpins '.pins_sha256 = "deadbeef"')" "${pub_env[@]:1}" --commit "$smoke_sha"
says_not "  ... nothing published" "$log" "PUBLISHED"
: >"$log"
exits "a publish with a passing smoke run on its commit" 0 "${pub_env[@]}" --commit "$smoke_sha"
says "  ... the gate before signing" "$log" "gh run list --repo pill-tech/pill --workflow harness-smoke.yml --commit $smoke_sha"
check "  ... gate first, then sign" sh -c "[ \"\$(grep -n 'gh run list' '$log' | head -n1 | cut -d: -f1)\" -lt \"\$(grep -n 'pill-release sign' '$log' | head -n1 | cut -d: -f1)\" ]"
says "  ... published" "$log" "PUBLISHED publish v0.1.1-redpill.2 --dist"
# pill-release sign takes a full commit alone: a short one is made whole
# first, or refused before anything runs.
: >"$log"
exits "a publish with a short --commit" 0 "${pub_env[@]}" --commit "$smoke_sha12"
says "  ... the gate asked for the full one" "$log" "gh run list --repo pill-tech/pill --workflow harness-smoke.yml --commit $smoke_sha"
holds "  ... signed with the full one" sh -c "grep '^pill-release sign ' '$log' | grep -qE -- '--commit $smoke_sha( |\$)'"
unknown=0000000; [ "${smoke_sha#"$unknown"}" = "$smoke_sha" ] || unknown=1111111
named=deadbee; [ "${smoke_sha#"$named"}" = "$smoke_sha" ] || named=beefdad
git -C "$smokegit" branch "$named" "$smoke_sha"
for c in "$unknown" "$named"; do
  : >"$log"
  exits "a short --commit that is no commit's ($c) is refused" 2 "${pub_env[@]}" --commit "$c"
  says "  ... asking for the full one" "$tmp/err" "--commit $c: not the short hash of one commit in $smokegit; give the full commit (40 lowercase hex digits)"
  holds "  ... before anything ran" test ! -s "$log"
done
git -C "$smokegit" branch -q -D "$named"
# Nor one that two commits share, nor any where there is no checkout to look
# it up in. The two are fixed (of the empty tree, one author and date),
# their messages searched for once so that their first 7 digits are the same.
twogit="$tmp/twogit"; notgit="$tmp/notgit"
mkdir "$twogit" "$notgit"
git -C "$twogit" init -q
git -C "$twogit" hash-object -t tree -w /dev/null >/dev/null
for m in 17061 40930; do
  printf 'tree 4b825dc642cb6eb9a060e54bf8d69288fbee4904\nauthor t <t@example.com> 0 +0000\ncommitter t <t@example.com> 0 +0000\n\n%s\n' "$m" \
    | git -C "$twogit" hash-object -t commit -w --stdin
done >"$tmp/two"
shared=a590a2b
holds "two commits share the short hash $shared" test "$(sort -u "$tmp/two" | grep -c "^$shared")" = 2
refused_in() { # <what> <checkout> <short commit>: refused before anything ran
  : >"$log"
  exits "a short --commit $1 is refused" 2 "${pub_env[@]/#PILL_HARNESS_SMOKE_GIT=*/PILL_HARNESS_SMOKE_GIT=$2}" --commit "$3"
  says "  ... asking for the full one" "$tmp/err" "--commit $3: not the short hash of one commit in $2; give the full commit (40 lowercase hex digits)"
  holds "  ... before anything ran" test ! -s "$log"
}
refused_in "that two commits share" "$twogit" "$shared"
refused_in "with no git checkout to look it up in" "$notgit" "$smoke_sha12"
: >"$log"
exits "a publish of a --dist built from no commit (no +sha12) is refused" 1 "${pub_env[@]::${#pub_env[@]}-4}" --dist "$dist" --key "$key" --commit "$smoke_sha"
says "  ... by the harness smoke gate" "$tmp/err" "--dist's tarballs are built as 0.1.1-redpill.2, not 0.1.1-redpill.2+$smoke_sha12"
says_not "  ... nothing signed" "$log" "pill-release sign"
says_not "  ... nothing published" "$log" "PUBLISHED"
rm -rf "$tmp/otherdist"; cp -R "$dist" "$tmp/otherdist"
mkdist "$tmp/otherdist" 0.1.1-redpill.2 linux-x86_64 0.1.1-redpill.2+aaaaaaaaaaaa
: >"$log"
exits "a publish of a --dist built from another commit is refused" 1 "${pub_env[@]::${#pub_env[@]}-4}" --dist "$tmp/otherdist" --key "$key" --commit "$smoke_sha"
says "  ... by the harness smoke gate" "$tmp/err" "--dist's tarballs are built as 0.1.1-redpill.2+aaaaaaaaaaaa, not 0.1.1-redpill.2+$smoke_sha12"
says_not "  ... nothing signed" "$log" "pill-release sign"
says_not "  ... nothing published" "$log" "PUBLISHED"

# A --build release of a commit: the gate stops it before the builder is
# asked for anything. The checkout built is the pins checkout (GIT_DIR), so
# its HEAD and its changes are the test's own.
build_env=(env R2_ACCESS_KEY_ID=R2KEY R2_SECRET_ACCESS_KEY=b R2_ENDPOINT=https://r2.test HOME="$tmp/home" PATH="$bin:$PATH" CALLS="$log"
  PILL_HOME_RUST="$bin/home-rust" FAKE_BOX="$tmp/box" PILL_REDPILL_CARGO_TOML="$cargo"
  PILL_HARNESS_SMOKE_GIT="$smokegit" GIT_DIR="$smokegit/.git" GIT_WORK_TREE="$smokegit"
  TELEGRAM_APP_CREDS_IN="$TG_JSON")
build_args=(bash "$script" --pill-release "$bin/pill-release" --version 0.1.1-redpill.2 --changelog "$feed" --key "$key" --build --builder home --skip-vm-image --allow-stale-vm-image)
: >"$log"
exits "a --build publish whose commit failed the smoke gate is refused" 1 "${build_env[@]}" FAKE_GH_RUNS="$(runs_file buildfail completed failure)" "${build_args[@]}"
says "  ... by the gate, on the commit it would build" "$tmp/err" "harness smoke gate: the harness-smoke.yml run on $smoke_sha failed"
says "  ... asked GitHub" "$log" "gh run list --repo pill-tech/pill --workflow harness-smoke.yml --commit $smoke_sha"
says_not "  ... before the builder was asked" "$log" "leg-start"
says_not "  ... no builder at all" "$log" "home-rust"
says_not "  ... nothing signed" "$log" "pill-release sign"
says_not "  ... nothing published" "$log" "PUBLISHED"
: >"$log"
exits "a --build dry run with --harness-smoke-check: gate first, then the builder" 0 "${build_env[@]}" "${build_args[@]}" --dry-run --harness-smoke-check
check "  ... gate first, then build" sh -c "[ \"\$(grep -n 'gh run list' '$log' | head -n1 | cut -d: -f1)\" -lt \"\$(grep -n 'leg-start' '$log' | head -n1 | cut -d: -f1)\" ]"
mkdir -p "$smokegit/crates/harness/src"
printf 'fn changed() {}\n' >"$smokegit/crates/harness/src/dirty.rs"
: >"$log"
exits "a --build --allow-dirty publish with uncommitted smoke-covered changes is refused" 1 "${build_env[@]}" "${build_args[@]}" --allow-dirty
says "  ... naming them" "$tmp/err" "uncommitted changes the live harness smoke covers, which no run on $smoke_sha12 tested: crates/harness/src/dirty.rs"
says_not "  ... before GitHub is asked" "$log" "gh run list"
says_not "  ... before the builder was asked" "$log" "leg-start"
says_not "  ... nothing signed" "$log" "pill-release sign"
printf 'pinned\n' >>"$smokegit/pill/packaging/harness-pins.json"
: >"$log"
exits "a --build --allow-dirty dry run with --harness-smoke-check and changed pins is refused" 1 "${build_env[@]}" "${build_args[@]}" --allow-dirty --dry-run --harness-smoke-check
says "  ... naming both" "$tmp/err" "crates/harness/src/dirty.rs,pill/packaging/harness-pins.json"
says_not "  ... before the builder was asked" "$log" "leg-start"
git -C "$smokegit" checkout -q -- pill/packaging/harness-pins.json
rm -rf "$smokegit/crates"
mkdir -p "$smokegit/crates/voice-media/src"
printf 'fn changed() {}\n' >"$smokegit/crates/voice-media/src/dirty.rs"
: >"$log"
exits "a --build --allow-dirty publish with uncommitted crates/voice-media changes is refused" 1 "${build_env[@]}" "${build_args[@]}" --allow-dirty
says "  ... naming them" "$tmp/err" "crates/voice-media/src/dirty.rs"
says_not "  ... before the builder was asked" "$log" "leg-start"
rm -rf "$smokegit/crates"
printf 'notes\n' >"$smokegit/NOTES.txt"
: >"$log"
exits "a --build --allow-dirty dry run with a change the smoke does not cover passes the gate" 0 "${build_env[@]}" "${build_args[@]}" --allow-dirty --dry-run --harness-smoke-check
says "  ... the gate passed" "$tmp/out" "harness smoke: passed on $smoke_sha12"
rm -f "$smokegit/NOTES.txt"
: >"$log"
exits "a dry run asks GitHub nothing" 0 run --version 0.1.1-redpill.2 --changelog "$feed" --dist "$dist" --key "$key" --dry-run
says_not "  ... no gh" "$log" "gh run"
says "  ... and says when it is checked" "$tmp/out" "harness smoke: checked before a publish"
: >"$log"
exits "a dry run with --harness-smoke-check checks it" 0 env PILL_HARNESS_SMOKE_GIT="$smokegit" HOME="$tmp/home" PATH="$bin:$PATH" CALLS="$log" \
  bash "$script" --pill-release "$bin/pill-release" --version 0.1.1-redpill.2 --changelog "$feed" --dist "$pubdist" --key "$key" --dry-run --harness-smoke-check --commit "$smoke_sha"
says "  ... asked GitHub" "$log" "gh run list"

# With the real pill-release (PILL_RELEASE_REAL, built): a redpill manifest
# names both guest images and their sources and the web UI, signed and verified.
real="${PILL_RELEASE_REAL:-}"
if [ -n "$real" ] && [ -x "$real" ] && command -v ssh-keygen >/dev/null 2>&1; then
  rd="$tmp/real"
  mkdir -p "$rd/dist"
  cp "$dist"/pill-v0.1.1-redpill.2-linux-x86_64.tar.gz "$rd/dist/"
  cp "$tmp/rp"/pill-vm-*-v0.1.1-redpill.2-linux-*.* "$rd/dist/"
  ssh-keygen -q -t ed25519 -N '' -C redpill-test -f "$rd/key" >/dev/null
  check "real: a root of the test key" sh -c "'$real' root new --key '$rd/key.pub' >'$rd/root.json'"
  check "real: the web UI" bash -c '. "$1"; pack_web_ui "$2" 0.1.1-redpill.2 "$3"' _ "$script" "$rd/dist" "$rd"
  check "real: sums" "$real" sums --dist "$rd/dist"
  check "real: signed for redpill" "$real" sign v0.1.1-redpill.2 --channel redpill --dist "$rd/dist" --seq 1 --key "$rd/key" --root "$rd/root.json" \
    --no-attestation --notes "test" --no-interrupts-threads
  for a in x86_64 aarch64; do
    check "real: the manifest names the $a vm-image" jq -e --arg a "$a" \
      '[.artifacts[] | select(.kind == "vm-image" and .os == "linux" and .arch == $a and .name == "pill-vm-image-v0.1.1-redpill.2-linux-\($a).tar.gz")] | length == 1' "$rd/dist/manifest.json"
    check "real: and its vm-source" jq -e --arg a "$a" \
      '[.artifacts[] | select(.kind == "vm-source" and .arch == $a)] | length == 1' "$rd/dist/manifest.json"
    check "real: verified, the $a image against it" "$real" verify --manifest "$rd/dist/manifest.json" --channel redpill --root "$rd/root.json" \
      --artifact "$rd/dist/pill-vm-image-v0.1.1-redpill.2-linux-$a.tar.gz"
  done
  check "real: the manifest names the web UI, for every system" jq -e \
    '[.artifacts[] | select(.kind == "web-ui")] | length == 1 and (.[0] | .os == "any" and .arch == "any" and .name == "pill-web-ui-v0.1.1-redpill.2.zip")' "$rd/dist/manifest.json"
  check "real: verified, the web UI against it" "$real" verify --manifest "$rd/dist/manifest.json" --channel redpill --root "$rd/root.json" \
    --artifact "$rd/dist/pill-web-ui-v0.1.1-redpill.2.zip"
  printf 'x' >>"$rd/dist/pill-vm-image-v0.1.1-redpill.2-linux-x86_64.tar.gz"
  exits "real: an image changed after signing is refused" 1 "$real" verify --manifest "$rd/dist/manifest.json" --channel redpill --root "$rd/root.json" \
    --artifact "$rd/dist/pill-vm-image-v0.1.1-redpill.2-linux-x86_64.tar.gz"
  exits "real: a redpill manifest is not stable's" 1 "$real" verify --manifest "$rd/dist/manifest.json" --channel stable --root "$rd/root.json"
  # The whole script with it, the test key's root handed to each call that
  # checks one. FAKE_OLD=1: a build that does not know the web UI, whose
  # manifest is otherwise as good (signed, and verified).
  check "real: its version is this checkout's or later" env -u PILL_REDPILL_CARGO_TOML bash -c '. "$1"; check_pill_release_version "$2"' _ "$script" "$real"
  cat >"$rd/pill-release" <<STUB
#!/usr/bin/env bash
set -euo pipefail
echo "pill-release \$*" >>"\$CALLS"
case "\$1" in
  sums)
    '$real' "\$@"
    [ "\${FAKE_OLD:-0}" = 0 ] || { grep -v 'pill-web-ui-v' "\$3/SHA256SUMS" >"\$3/sums.new"; mv "\$3/sums.new" "\$3/SHA256SUMS"; } ;;
  sign | verify | publish) exec '$real' "\$@" --root '$rd/root.json' ;;
  *) exec '$real' "\$@" ;;
esac
STUB
  chmod +x "$rd/pill-release"
  printf '%s\n' '{"schema":1,"channel":"redpill","releases":[{"version":"0.1.1-redpill.2","title":"Two","summary":"Something better.","released_at":"2026-12-09","highlights":[{"id":"better","title":"Better","description":"It is better."}],"sections":[]}]}' >"$rd/redpill.json"
  "$bin/mkparts" "$rd/vm-cache/x86_64-$kx" x86_64 cached
  "$bin/mkparts" "$rd/vm-cache/aarch64-$ka" aarch64 cached
  real_run() { # [VAR=value...]
    env "$@" HOME="$tmp/home" PATH="$bin:$PATH" CALLS="$log" PILL_VM_IMAGE_CACHE="$rd/vm-cache" \
      bash "$script" --pill-release "$rd/pill-release" --version 0.1.1-redpill.2 --changelog "$rd/redpill.json" --dist "$dist" --key "$rd/key" --dry-run
  }
  : >"$log"
  exits "real: a dry run of the whole script" 0 real_run FAKE_OLD=0
  says "  ... signed, verified and its publish shown" "$tmp/out" "channels/redpill.json"
  : >"$log"
  exits "real: a signed, verified manifest with no web UI: the dry run fails" 1 real_run FAKE_OLD=1
  says "  ... verified" "$log" "pill-release verify --manifest"
  says "  ... saying what it leaves out" "$tmp/err" "leaves out pill-web-ui-v0.1.1-redpill.2.zip"
  says_not "  ... publish never run" "$log" "pill-release publish"
else
  echo "skip real pill-release sign/verify (PILL_RELEASE_REAL names no built pill-release)"
fi

# ------------------------------------------- Antigravity's client secret
: >"$log"; rm -f "$tmp/box/ag-seen"
exits "a build hands the builder Antigravity's client secret" 0 run --version 0.1.1-redpill.2 --changelog "$feed" --key "$key" --allow-dirty --build --dry-run
holds "  ... the builder had it" grep -qxF "$AG" "$tmp/box/ag-seen"
says "  ... from the environment" "$tmp/out" "PILL_HUB_GOOGLE_ANTIGRAVITY_CLIENT_SECRET from the environment"
says_not "  ... never in the run's output" "$tmp/out" "$AG"
says_not "  ... nor its errors" "$tmp/err" "$AG"
says "  ... exported for build-release.sh alone, from what it was handed" "$log" 'export PILL_HUB_GOOGLE_ANTIGRAVITY_CLIENT_SECRET="$agsecret"'
: >"$log"; rm -f "$tmp/box/ag-seen"
exits "the keychain's, when the environment has none" 0 env -u PILL_HUB_GOOGLE_ANTIGRAVITY_CLIENT_SECRET FAKE_AG_SECRET=ag-from-keychain-canary \
  HOME="$tmp/home" PATH="$bin:$PATH" CALLS="$log" PILL_HOME_RUST="$bin/home-rust" FAKE_BOX="$tmp/box" PILL_REDPILL_CARGO_TOML="$cargo" \
  bash "$script" --pill-release "$bin/pill-release" --version 0.1.1-redpill.2 --changelog "$feed" --key "$key" --allow-dirty --build --dry-run
holds "  ... the builder had the keychain's" grep -qxF ag-from-keychain-canary "$tmp/box/ag-seen"
says "  ... read just before building" "$tmp/out" "the keychain's pill-hub-google-antigravity-client-secret (read just before building)"
says_not "  ... never printed" "$tmp/out" "ag-from-keychain-canary"
says_not "  ... nor in its errors" "$tmp/err" "ag-from-keychain-canary"
: >"$log"; rm -f "$tmp/box/ag-seen"
exits "a dry-run build with none goes on" 0 env -u PILL_HUB_GOOGLE_ANTIGRAVITY_CLIENT_SECRET HOME="$tmp/home" PATH="$bin:$PATH" CALLS="$log" PILL_HOME_RUST="$bin/home-rust" FAKE_BOX="$tmp/box" PILL_REDPILL_CARGO_TOML="$cargo" \
  bash "$script" --pill-release "$bin/pill-release" --version 0.1.1-redpill.2 --changelog "$feed" --key "$key" --allow-dirty --build --dry-run
says "  ... saying the hub cannot sign new Antigravity accounts in" "$tmp/err" "this pill-hub cannot sign new Antigravity accounts in"
holds "  ... the builder told to build without it" grep -qxF 1 "$tmp/box/ag-optout"
holds "  ... and handed none" test ! -s "$tmp/box/ag-seen"
: >"$log"
exits "a release build with none fails" 1 env -u PILL_HUB_GOOGLE_ANTIGRAVITY_CLIENT_SECRET R2_ACCESS_KEY_ID=AKIDTEST R2_SECRET_ACCESS_KEY=SECRETR2VALUE R2_ENDPOINT=https://r2.test \
  HOME="$tmp/home" PATH="$bin:$PATH" CALLS="$log" PILL_HOME_RUST="$bin/home-rust" FAKE_BOX="$tmp/box" PILL_REDPILL_CARGO_TOML="$cargo" PILL_HARNESS_SMOKE_GIT="$smokegit" \
  bash "$script" --pill-release "$bin/pill-release" --version 0.1.1-redpill.2 --changelog "$feed" --key "$key" --allow-dirty --build --commit "$smoke_sha"
says "  ... before anything was built" "$tmp/err" "PILL_HUB_GOOGLE_ANTIGRAVITY_CLIENT_SECRET is needed to build pill-hub"
says_not "  ... no builder made" "$log" "home-rust new"
: >"$log"
exits "--build-script for a job: the job's own secret, never one in the script" 0 bash -c ". '$script'; ag_secret=''; ag_optout=0; version=0.1.1-redpill.2 sha=x app_version=x epoch=1 allow_missing=0 box_out=/o linux_mode=fast vm_need= vm_keys= rebuild_vm=0; build_script all" 
says "  ... handed none" "$tmp/out" "agsecret=''"


# AG_CLIENT_SECRET_IN (the recipe's job_start secret, a name job_start takes):
# re-exported under the name pill-hub's build reads, then unset; the builder's
# own (agsecret, the Home Sandbox's) first; never printed; nothing exported
# empty when there is none.
ag_env() { # [VAR=value...]: the build script's settings (step vm, nothing to build), and what it left exported
  # (the file named apart from the script's own variables: its first line sets out, step, ver, ...)
  # AM: the allow_missing it is handed (0 unless given); PILL_PACKAGE_ALLOW_MISSING
  # as it left it goes to ag-env-pam.
  rm -f "$tmp/ag-env" "$tmp/ag-env-pam"
  local s
  s="$(AGS="${AGS:-}" AM="${AM:-0}" bash -c ". '$script'; ag_secret=\"\$AGS\"; ag_optout=0; version=0.1.1-redpill.2 sha=x app_version=x epoch=1 allow_missing=\"\$AM\" box_out=/o linux_mode=fast vm_need= vm_keys= rebuild_vm=0; build_script vm")"
  env -u PILL_HUB_GOOGLE_ANTIGRAVITY_CLIENT_SECRET -u AG_CLIENT_SECRET_IN -u PILL_PACKAGE_ALLOW_MISSING "$@" bash -c '
    ag_env_file="$2" ag_pam_file="$3"
    trap "printf \"%s|%s\" \"\${PILL_HUB_GOOGLE_ANTIGRAVITY_CLIENT_SECRET-<unset>}\" \"\${AG_CLIENT_SECRET_IN-<unset>}\" >\"\$ag_env_file\"; printf \"%s\" \"\${PILL_PACKAGE_ALLOW_MISSING-<unset>}\" >\"\$ag_pam_file\"" EXIT
    eval "$1"' _ "$s" "$tmp/ag-env" "$tmp/ag-env-pam" >"$tmp/out" 2>"$tmp/err"
}
ag_env AG_CLIENT_SECRET_IN=ag-in-canary
holds "AG_CLIENT_SECRET_IN: re-exported as PILL_HUB_GOOGLE_ANTIGRAVITY_CLIENT_SECRET, then unset" test "$(cat "$tmp/ag-env")" = "ag-in-canary|<unset>"
says_not "  ... never printed" "$tmp/out" "ag-in-canary"
says_not "  ... nor in its errors" "$tmp/err" "ag-in-canary"
AGS=ag-handed-canary ag_env AG_CLIENT_SECRET_IN=ag-in-canary
holds "  ... the secret the builder was handed wins, AG_CLIENT_SECRET_IN still unset" test "$(cat "$tmp/ag-env")" = "ag-handed-canary|<unset>"
ag_env PILL_HUB_GOOGLE_ANTIGRAVITY_CLIENT_SECRET=ag-legacy-canary
holds "  ... a job's own PILL_HUB_GOOGLE_ANTIGRAVITY_CLIENT_SECRET kept as it was" test "$(cat "$tmp/ag-env")" = "ag-legacy-canary|<unset>"
ag_env
holds "  ... none: nothing exported (never set empty)" test "$(cat "$tmp/ag-env")" = "<unset>|<unset>"
ag_env AG_CLIENT_SECRET_IN=
holds "  ... an empty AG_CLIENT_SECRET_IN exports nothing" test "$(cat "$tmp/ag-env")" = "<unset>|<unset>"
# The builder's own PILL_PACKAGE_ALLOW_MISSING=1 never reaches its build: only
# allow_missing=1 (a dry run's --allow-missing) exports it.
ag_env PILL_PACKAGE_ALLOW_MISSING=1
holds "build_script: the builder's own PILL_PACKAGE_ALLOW_MISSING=1 unset (allow_missing=0)" test "$(cat "$tmp/ag-env-pam")" = "<unset>"
AM=1 ag_env
holds "  ... allow_missing=1 exports PILL_PACKAGE_ALLOW_MISSING=1" test "$(cat "$tmp/ag-env-pam")" = 1
AM=1 ag_env PILL_PACKAGE_ALLOW_MISSING=0
holds "  ... over the builder's own PILL_PACKAGE_ALLOW_MISSING=0" test "$(cat "$tmp/ag-env-pam")" = 1

# ------------------------------------------- Pill's own Telegram app
# TELEGRAM_APP_CREDS_IN (a custom secret's JSON), TG_API_ID_IN and
# TG_API_HASH_IN (the recipe's, under names job_start takes), or the two
# variables pill-node's build reads: both exported, or neither. What is
# given and not whole stops the build before anything is built. Never printed.
tg_env() { # [VAR=value...]: the build script's settings (step vm, nothing to build), and what it left exported
  rm -f "$tmp/tg-env"
  local s
  s="$(TGI="${TGI:-}" TGH="${TGH:-}" bash -c ". '$script'; ag_secret=''; ag_optout=0; tg_id=\"\$TGI\" tg_hash=\"\$TGH\"; version=0.1.1-redpill.2 sha=x app_version=x epoch=1 allow_missing=0 box_out=/o linux_mode=fast vm_need= vm_keys= rebuild_vm=0; build_script vm")"
  env -u TELEGRAM_APP_CREDS_IN -u TG_API_ID_IN -u TG_API_HASH_IN -u PILL_TELEGRAM_API_ID -u PILL_TELEGRAM_API_HASH "$@" bash -c '
    tg_env_file="$2"
    trap "env | grep -E \"^(TELEGRAM_APP_CREDS_IN|TG_API_ID_IN|TG_API_HASH_IN|PILL_TELEGRAM_API_ID|PILL_TELEGRAM_API_HASH)=\" | sort >\"\$tg_env_file\" || true" EXIT
    eval "$1"' _ "$s" "$tmp/tg-env" >"$tmp/out" 2>"$tmp/err"
}
tg_left() { cat "$tmp/tg-env"; }
tg_both="$(printf 'PILL_TELEGRAM_API_HASH=%s\nPILL_TELEGRAM_API_ID=%s' "$TG_HASH" "$TG_ID")"
exits_tg() { # words rc args...: tg_env's exit, and that it printed neither value
  local words="$1" want="$2" got=0; shift 2
  tg_env "$@" || got=$?
  holds "$words" test "$got" = "$want"
  holds "  ... never printed" sh -c '! grep -qF -e "$1" -e telegram-canary "$2" "$3"' _ "$TG_HASH" "$tmp/out" "$tmp/err"
}
exits_tg "TELEGRAM_APP_CREDS_IN: the vault's JSON is read" 0 TELEGRAM_APP_CREDS_IN="$TG_JSON"
holds "  ... both exported for pill-node's build, and it unset" test "$(tg_left)" = "$tg_both"
exits_tg "  ... over the two already named" 0 TELEGRAM_APP_CREDS_IN="$TG_JSON" PILL_TELEGRAM_API_ID=99999 PILL_TELEGRAM_API_HASH=00000000000000000000000000000000
holds "  ... the vault's" test "$(tg_left)" = "$tg_both"
exits_tg "PILL_TELEGRAM_API_ID and PILL_TELEGRAM_API_HASH: kept as they were" 0 PILL_TELEGRAM_API_ID="$TG_ID" PILL_TELEGRAM_API_HASH="$TG_HASH"
holds "  ... both" test "$(tg_left)" = "$tg_both"
exits_tg "TG_API_ID_IN and TG_API_HASH_IN: the recipe's job's" 0 TG_API_ID_IN="$TG_ID" TG_API_HASH_IN="$TG_HASH"
holds "  ... both re-exported for pill-node's build, and they unset" test "$(tg_left)" = "$tg_both"
exits_tg "  ... over the two already named" 0 TG_API_ID_IN="$TG_ID" TG_API_HASH_IN="$TG_HASH" PILL_TELEGRAM_API_ID=99999 PILL_TELEGRAM_API_HASH=00000000000000000000000000000000
holds "  ... the job's" test "$(tg_left)" = "$tg_both"
for half in "TG_API_ID_IN=$TG_ID" "TG_API_HASH_IN=$TG_HASH"; do
  # Never made whole by one of the builder's own.
  exits_tg "${half%%=*} alone stops the build" 1 "$half" PILL_TELEGRAM_API_ID="$TG_ID" PILL_TELEGRAM_API_HASH="$TG_HASH"
  says "  ... saying so" "$tmp/err" "Pill's Telegram app is not whole in TG_API_ID_IN and TG_API_HASH_IN"
  holds "  ... nothing left exported" test -z "$(tg_left)"
done
TGI="$TG_ID" TGH="$TG_HASH" exits_tg "the builder's own hand-over wins" 0 TELEGRAM_APP_CREDS_IN=telegram-canary TG_API_ID_IN=telegram-canary TG_API_HASH_IN=telegram-canary
holds "  ... and the neutral names are unset" test "$(tg_left)" = "$tg_both"
exits_tg "none: the build goes on" 0
holds "  ... nothing exported (never set empty)" test -z "$(tg_left)"
exits_tg "empty ones are none" 0 TELEGRAM_APP_CREDS_IN= TG_API_ID_IN= TG_API_HASH_IN= PILL_TELEGRAM_API_ID= PILL_TELEGRAM_API_HASH=
holds "  ... nothing exported" test -z "$(tg_left)"
for bad in 'telegram-canary' '[]' '{}' '{"fields":{"api_id":"7654321"}}' '{"fields":{"api_id":"telegram-canary","api_hash":"'"$TG_HASH"'"}}' '{"fields":{"api_id":"7654321","api_hash":"telegram-canary"}}' '{"fields":{"api_id":"7654321","api_hash":"'"$TG_HASH"' x"}}'; do
  exits_tg "TELEGRAM_APP_CREDS_IN that is not whole stops the build" 1 TELEGRAM_APP_CREDS_IN="$bad"
  says "  ... saying so" "$tmp/err" "Pill's Telegram app is not whole in TELEGRAM_APP_CREDS_IN"
  holds "  ... nothing left exported" test -z "$(tg_left)"
done
exits_tg "half of one stops it too" 1 PILL_TELEGRAM_API_ID="$TG_ID"
says "  ... saying so" "$tmp/err" "not whole in PILL_TELEGRAM_API_ID and PILL_TELEGRAM_API_HASH"
# A builder with no jq reads the same JSON with python3.
nojq="$tmp/no-jq"; rm -rf "$nojq"; mkdir -p "$nojq"
for tool in bash env grep sort cat python3; do ln -s "$(command -v "$tool")" "$nojq/$tool"; done
exits_tg "with no jq, python3 reads it" 0 TELEGRAM_APP_CREDS_IN="$TG_JSON" PATH="$nojq"
holds "  ... both" test "$(tg_left)" = "$tg_both"
exits_tg "  ... and refuses what is not whole" 1 TELEGRAM_APP_CREDS_IN='{"fields":{}}' PATH="$nojq"
# A run here: read once, handed to the builder alone.
: >"$log"; rm -f "$tmp/box/tg-seen"
tg_run() { # [VAR=value...]: a dry-run build of this checkout
  env -u PILL_TELEGRAM_API_ID -u PILL_TELEGRAM_API_HASH -u TELEGRAM_APP_CREDS_IN HOME="$tmp/home" PATH="$bin:$PATH" CALLS="$log" PILL_HOME_RUST="$bin/home-rust" FAKE_BOX="$tmp/box" PILL_REDPILL_CARGO_TOML="$cargo" "$@" \
    bash "$script" --pill-release "$bin/pill-release" --version 0.1.1-redpill.2 --changelog "$feed" --key "$key" --allow-dirty --build --dry-run
}
exits "a build hands the builder Pill's Telegram app" 0 tg_run TELEGRAM_APP_CREDS_IN="$TG_JSON"
holds "  ... the builder had both" test "$(cat "$tmp/box/tg-seen")" = "$TG_ID|$TG_HASH"
says "  ... saying it has one" "$tmp/out" "telegram:  Pill's own app, from the environment"
says_not "  ... never in the run's output" "$tmp/out" "$TG_HASH"
says_not "  ... nor its errors" "$tmp/err" "$TG_HASH"
exits "a dry-run build with none goes on" 0 tg_run
says "  ... saying what its pill-node cannot do" "$tmp/err" "this pill-node cannot sign in to Telegram by QR code or phone"
holds "  ... the builder handed none" test "$(cat "$tmp/box/tg-seen")" = "|"
holds "  ... and told to build without it" grep -qxF 1 "$tmp/box/ag-optout"
: >"$log"
exits "a release build with none fails" 1 env R2_ACCESS_KEY_ID=AKIDTEST R2_SECRET_ACCESS_KEY=SECRETR2VALUE R2_ENDPOINT=https://r2.test \
  HOME="$tmp/home" PATH="$bin:$PATH" CALLS="$log" PILL_HOME_RUST="$bin/home-rust" FAKE_BOX="$tmp/box" PILL_REDPILL_CARGO_TOML="$cargo" PILL_HARNESS_SMOKE_GIT="$smokegit" \
  bash "$script" --pill-release "$bin/pill-release" --version 0.1.1-redpill.2 --changelog "$feed" --key "$key" --allow-dirty --build --commit "$smoke_sha"
says "  ... before anything was built" "$tmp/err" "Pill's Telegram app is needed to build pill-node"
says_not "  ... no builder made" "$log" "home-rust new"
: >"$log"
exits "a build given half of one fails" 1 tg_run PILL_TELEGRAM_API_HASH="$TG_HASH"
says "  ... saying so" "$tmp/err" "Pill's Telegram app could not be read"
says_not "  ... no builder made" "$log" "home-rust new"
says_not "  ... never printing it" "$tmp/err" "$TG_HASH"

# ------------------------------------------------- the web app's boot gate
# build_script app with stand-ins (npm does nothing; node is the gate, passing
# or failing as GATE_RC says and writing its receipt as GATE_JSON says, and
# `node -e` the real node; chrome.sh as CHROME_SH_RC says): the gate runs on
# the web app just built, and a gate that fails, an exit 0 with no receipt
# saying ok, or no Chrome to run it on, stops the build before anything is
# packed. Neither the gate nor chrome.sh is handed Antigravity's secret or
# Pill's Telegram app.
gw="$tmp/gate-work"; gb="$tmp/gate-bin"
rm -rf "$gw" "$gb"; mkdir -p "$gw/pill/client/app/dist" "$gw/pill/client/sync/bench" "$gb"
printf '<!doctype html>' >"$gw/pill/client/app/dist/index.html"
printf '%s\n' 'echo "chrome.sh secret=${PILL_HUB_GOOGLE_ANTIGRAVITY_CLIENT_SECRET-<unset>}" >>"$GATE_CALLS"' \
  'echo "chrome.sh telegram=${PILL_TELEGRAM_API_ID-<unset>}${PILL_TELEGRAM_API_HASH-<unset>}${TELEGRAM_APP_CREDS_IN-<unset>}${TG_API_ID_IN-<unset>}${TG_API_HASH_IN-<unset>}" >>"$GATE_CALLS"' \
  '[ "${CHROME_SH_RC:-0}" = 0 ] || { echo "chrome.sh: no Chrome for Testing" >&2; exit "$CHROME_SH_RC"; }' \
  'echo /fake/chrome-headless-shell' >"$gw/pill/client/sync/bench/chrome.sh"
printf '%s\n' '#!/usr/bin/env bash' 'echo "npm $*" >>"$GATE_CALLS"' \
  'case "$*" in *" run build") echo "web build secrets=${PILL_HUB_GOOGLE_ANTIGRAVITY_CLIENT_SECRET-<unset>}|${PILL_TELEGRAM_API_ID-<unset>}|${PILL_TELEGRAM_API_HASH-<unset>}" >>"$GATE_CALLS" ;; esac' >"$gb/npm"
printf '%s\n' '#!/usr/bin/env bash' "[ \"\$1\" != -e ] || exec '$real_node' \"\$@\"" \
  'if [ "$1" = scripts/check-brand-icons.mjs ]; then echo "icons $* secrets=${PILL_HUB_GOOGLE_ANTIGRAVITY_CLIENT_SECRET-<unset>}|${PILL_TELEGRAM_API_ID-<unset>}|${PILL_TELEGRAM_API_HASH-<unset>}" >>"$GATE_CALLS"; exit "${ICONS_RC:-0}"; fi' \
  'echo "node CHROME=$CHROME $*" >>"$GATE_CALLS"' \
  'echo "node secret=${PILL_HUB_GOOGLE_ANTIGRAVITY_CLIENT_SECRET-<unset>}" >>"$GATE_CALLS"' \
  'echo "node telegram=${PILL_TELEGRAM_API_ID-<unset>}${PILL_TELEGRAM_API_HASH-<unset>}${TELEGRAM_APP_CREDS_IN-<unset>}${TG_API_ID_IN-<unset>}${TG_API_HASH_IN-<unset>}" >>"$GATE_CALLS"' \
  'json=""; while [ $# -gt 0 ]; do [ "$1" != --json ] || json="$2"; shift; done' \
  'case "${GATE_JSON:-ok}" in ok) echo "{\"ok\":true}" >"$json" ;; false) echo "{\"ok\":false}" >"$json" ;; junk) echo "not json" >"$json" ;; none) ;; esac' \
  '[ "${GATE_RC:-0}" = 0 ] || { echo "app-boot-gate: FAIL: client/app/dist does not boot; it must not ship"; exit "$GATE_RC"; }' \
  'echo "app-boot-gate: PASS"' >"$gb/node"
if ! command -v sha256sum >/dev/null 2>&1; then
  printf '%s\n' '#!/usr/bin/env bash' 'shasum -a 256 "$@"' >"$gb/sha256sum"
fi
chmod +x "$gb"/*
gate_build() { # [VAR=value...]: build_script app in $gw/pill with the stand-ins
  local s
  rm -rf "$gw/out"; : >"$tmp/gate-calls"
  s="$(bash -c ". '$script'; ag_secret=''; ag_optout=0; version=0.1.1-redpill.2 sha=x app_version=x epoch=1 allow_missing=0 box_out='$gw/out' linux_mode=fast vm_need= vm_keys= rebuild_vm=0; build_script app")"
  (cd "$gw/pill" && env -u CHROME PATH="$gb:$PATH" GATE_CALLS="$tmp/gate-calls" "$@" bash -c "$s") >"$tmp/out" 2>"$tmp/err"
}
exits "brand icons: a tree that does not pass the gate is not built" 1 gate_build CHROME=/given/chrome ICONS_RC=1
says "  ... saying so" "$tmp/err" "the brand icon gate failed (above); nothing was built"
says_not "  ... the web app never built" "$tmp/gate-calls" "run build"
holds "  ... nothing packed" test ! -e "$gw/out/app-dist.tar.gz"
exits "boot gate: a web app that boots is packed" 0 gate_build CHROME=/given/chrome
holds "  ... the brand icon gate, whole and handed no secret, just before the build" sh -c 'grep -B1 "run build$" "$1" | grep -qxF "icons scripts/check-brand-icons.mjs secrets=<unset>|<unset>|<unset>"' _ "$tmp/gate-calls"
says "  ... the gate ran on the web app just built, on CHROME" "$tmp/gate-calls" "node CHROME=/given/chrome scripts/app-boot-gate.mjs --dist client/app/dist --json $gw/out/app-boot-gate.json"
holds "  ... after the build" sh -c '[ "$(grep -n "npm --prefix client/app run build" "$1" | cut -d: -f1)" -lt "$(grep -n "app-boot-gate.mjs" "$1" | cut -d: -f1)" ]' _ "$tmp/gate-calls"
says_not "  ... no Chrome fetched with CHROME set" "$tmp/gate-calls" "chrome.sh"
holds "  ... packed" test -s "$gw/out/app-dist.tar.gz"
exits "boot gate: no CHROME: Chrome for Testing's headless shell" 0 gate_build
says "  ... fetched" "$tmp/gate-calls" "chrome.sh"
says "  ... and the gate run on it" "$tmp/gate-calls" "node CHROME=/fake/chrome-headless-shell scripts/app-boot-gate.mjs"
exits "boot gate: a web app that does not boot stops the build" 1 gate_build CHROME=/given/chrome GATE_RC=1
says "  ... saying so" "$tmp/err" "the web app's boot gate failed (above): this build of the web app does not boot; nothing was packed"
holds "  ... nothing packed" test ! -e "$gw/out/app-dist.tar.gz"
exits "boot gate: the gate unable to check (exit 2) stops it too" 1 gate_build CHROME=/given/chrome GATE_RC=2
holds "  ... nothing packed" test ! -e "$gw/out/app-dist.tar.gz"
exits "boot gate: no Chrome to boot it in stops the build" 1 gate_build CHROME_SH_RC=1
says "  ... saying so" "$tmp/err" "no headless Chrome for the web app's boot gate"
says_not "  ... the gate never ran" "$tmp/gate-calls" "app-boot-gate.mjs"
holds "  ... nothing packed" test ! -e "$gw/out/app-dist.tar.gz"
for receipt in none false junk; do
  exits "boot gate: exit 0 with a receipt that does not say ok ($receipt) stops the build" 1 gate_build CHROME=/given/chrome GATE_JSON=$receipt
  says "  ... saying so" "$tmp/err" "the web app's boot gate exited 0 but its receipt ($gw/out/app-boot-gate.json) does not say ok: nothing was packed"
  holds "  ... nothing packed" test ! -e "$gw/out/app-dist.tar.gz"
done
exits "boot gate: Antigravity's secret set for pill-hub's build" 0 gate_build AG_CLIENT_SECRET_IN=ag-gate-canary
holds "  ... handed to neither chrome.sh nor the gate" test "$(grep -c 'secret=<unset>' "$tmp/gate-calls")" = 2
says "  ... nor the web app's build" "$tmp/gate-calls" "web build secrets=<unset>|<unset>|<unset>"
says_not "  ... never seen by either" "$tmp/gate-calls" "ag-gate-canary"
for given in "TELEGRAM_APP_CREDS_IN=$TG_JSON" "TG_API_ID_IN=$TG_ID TG_API_HASH_IN=$TG_HASH"; do
  # shellcheck disable=SC2086 # one variable a word: neither value holds a space
  exits "boot gate: Pill's Telegram app set for pill-node's build (${given%%=*})" 0 gate_build $given
  holds "  ... handed to neither chrome.sh nor the gate" test "$(grep -c 'telegram=<unset><unset><unset><unset><unset>' "$tmp/gate-calls")" = 2
  says "  ... nor the web app's build" "$tmp/gate-calls" "web build secrets=<unset>|<unset>|<unset>"
  says_not "  ... never seen by any" "$tmp/gate-calls" "$TG_HASH"
  holds "  ... packed" test -s "$gw/out/app-dist.tar.gz"
done

# ------------------------------------------ the Connect-Matrix gate (5a)
# What the gate's own tool answers is stood in for here (it is tested in
# pill/e2e/test/release-connect-matrix-gate.test.mjs).
PILL_VM_IMAGE_CACHE="$tmp/vm-cache-gate"
mkdir -p "$PILL_VM_IMAGE_CACHE"
"$bin/mkparts" "$PILL_VM_IMAGE_CACHE/x86_64-$(bash "$vm_tool" key "$here/../.." x86_64)" x86_64
"$bin/mkparts" "$PILL_VM_IMAGE_CACHE/aarch64-$(bash "$vm_tool" key "$here/../.." aarch64)" aarch64
cg_env=(env R2_ACCESS_KEY_ID=AKIDTEST R2_SECRET_ACCESS_KEY=SECRETR2VALUE R2_ENDPOINT=https://r2.test
  HOME="$tmp/home" PATH="$bin:$PATH" CALLS="$log" PILL_HOME_RUST="$bin/home-rust" FAKE_BOX="$tmp/box"
  PILL_TELEGRAM_API_ID="$TG_ID" PILL_TELEGRAM_API_HASH="$TG_HASH")
cg() { # [VAR=value...] -- args: a run that may publish
  local -a vars
  vars=()
  while [ "$1" != -- ]; do vars+=("$1"); shift; done
  shift
  "${cg_env[@]}" ${vars[@]+"${vars[@]}"} bash "$script" --pill-release "$bin/pill-release" --version 0.1.1-redpill.2 --changelog "$feed" --key "$key" "$@"
}
cg_dist=(--dist "$pubdist" --commit "$smoke_sha")
cg_tar="$pubdist/pill-v0.1.1-redpill.2-linux-x86_64.tar.gz"
printf 'pass %s\n' "$(cksum <"$cg_tar")" >"$tmp/gate.json"
printf 'pass 1 2\n' >"$tmp/gate-other.json"
: >"$log"
exits "connect gate, not due: --dist publishes as ever" 0 cg PILL_HARNESS_SMOKE_GIT="$smokegit" -- "${cg_dist[@]}"
says "  ... said" "$tmp/out" "connect gate: not due"
says "  ... asked of this release's commit" "$log" " --to $smoke_sha "
says_not "  ... no gate.json looked for" "$log" "connect-gate check"
: >"$log"
exits "connect gate, due: a --dist publish with no gate.json is refused" 1 cg PILL_HARNESS_SMOKE_GIT="$smokegit" FAKE_GATE_SCOPE=exa,github -- "${cg_dist[@]}"
says "  ... said" "$tmp/err" "nothing says --dist's programs passed the Connect-Matrix gate"
says "  ... how to stage it" "$tmp/err" "pill/scripts/release-connect-gate.sh stage --tarball $cg_tar --commit $smoke_sha --into <dir>/gate"
says "  ... and the job that runs it" "$tmp/err" "bash scripts/release-connect-gate.sh run --tarball ../connect-gate/pill-v0.1.1-redpill.2-linux-x86_64.tar.gz --commit $smoke_sha --scope exa,github --track redpill --out ../connect-gate/out\","
says_not "  ... nothing signed" "$log" "pill-release sign"
says_not "  ... nor any smoke run asked for" "$log" "gh run"
: >"$log"
exits "  ... with a gate.json of other bytes: refused" 1 cg PILL_HARNESS_SMOKE_GIT="$smokegit" FAKE_GATE_SCOPE=all -- "${cg_dist[@]}" --connect-gate "$tmp/gate-other.json"
says "  ... said" "$tmp/err" "does not say this release's programs passed"
says_not "  ... nothing signed" "$log" "pill-release sign"
: >"$log"
exits "  ... with its own: published" 0 cg PILL_HARNESS_SMOKE_GIT="$smokegit" FAKE_GATE_SCOPE=all -- "${cg_dist[@]}" --connect-gate "$tmp/gate.json"
says "  ... held to the commit, all that is due and this track" "$log" "--commit $smoke_sha --scope all --track redpill"
says "  ... published" "$log" "PUBLISHED publish v0.1.1-redpill.2 --dist"
nth() { grep -nF -- "$1" "$log" | head -n 1 | cut -d: -f1; }
before_in_log() { [ -n "$(nth "$1")" ] && [ -n "$(nth "$2")" ] && [ "$(nth "$1")" -lt "$(nth "$2")" ]; }
holds "  ... checked before it is signed" before_in_log "connect-gate check" "pill-release sign"
says_not "  ... no builder" "$log" "home-rust"
: >"$log"
exits "connect gate: a scope that cannot be worked out stops the run" 1 cg PILL_HARNESS_SMOKE_GIT="$smokegit" FAKE_GATE_SCOPE=broken -- "${cg_dist[@]}"
says_not "  ... nothing signed" "$log" "pill-release sign"
exits "--connect-gate with --build" 2 cg -- --build --connect-gate "$tmp/gate.json"
exits "--connect-gate that is not there" 2 cg -- "${cg_dist[@]}" --connect-gate "$tmp/no-such-gate.json"
# Refused before a macOS build is spent on it, and taken with one.
cg_mac() { cg PATH="$macbin:$bin:$PATH" PILL_BUILD_RELEASE="$bin/build-release" SYSCTL="$fake_sysctl" FAKE_UNAME_M=arm64 FAKE_ARM64=1 FAKE_GATE_SCOPE=all -- --dist "$dist" --dry-run --allow-dirty --include-macos --app-dist "$cg_app" --connect-gate "$1"; }
cg_app="$tmp/cg-app"
mkdir -p "$cg_app"; printf '%s' "$APP_PAGE" >"$cg_app/index.html"
printf '{"app_version":"0.1.1-redpill.2+%s"}\n' "$(git -C "$here/../.." rev-parse --short=12 HEAD)" >"$cg_app/pill-build.json"
: >"$log"
exits "--dist --include-macos with a gate.json of other bytes" 1 cg_mac "$tmp/gate-other.json"
says "  ... said" "$tmp/err" "nothing was built or signed"
says_not "  ... no macOS build" "$log" "leg-start macos"
: >"$log"
printf 'pass %s\n' "$(cksum <"$dist/pill-v0.1.1-redpill.2-linux-x86_64.tar.gz")" >"$tmp/gate-dist.json"
cg_mac "$tmp/gate-dist.json" >"$tmp/out" 2>"$tmp/err" || true
says "  ... with its own: on to the macOS build" "$log" "leg-start macos"
exits "a dry run of --dist needs none" 0 cg FAKE_GATE_SCOPE=all -- --dist "$dist" --dry-run
says "  ... said" "$tmp/out" "connect gate: run before a publish"
exits "  ... and checks one it is given" 1 cg PILL_HARNESS_SMOKE_GIT="$smokegit" FAKE_GATE_SCOPE=all -- "${cg_dist[@]}" --dry-run --connect-gate "$tmp/gate-other.json"

# --print-job: the gate's job after the release's, its gate.json in the ship run.
cg_pj=(--allow-dirty --print-job)
exits "--print-job, the gate not due" 0 cg -- "${cg_pj[@]}"
says_not "  ... no word of it in the jobs" "$tmp/out" "release-connect-gate.sh"
says_not "  ... nor in the ship run" "$tmp/out" "--connect-gate"
exits "--print-job, the gate due" 0 cg FAKE_GATE_SCOPE=exa -- "${cg_pj[@]}"
cg_job="$(sed -n 's/^  job_start(command: "\(.*\)",$/\1/p' "$tmp/out" | grep -F release-connect-gate.sh)"
holds "  ... one job for it" test "$(grep -c . <<<"$cg_job")" = 1
says "  ... sent the staged folder, its gate.json brought back" "$tmp/out" 'sandbox: {folder: "<dir>/gate", size: "xlarge", timeout_s: 14400, pull: {paths: ["connect-gate/out/gate.json"], to: "<dir>"}})'
holds "  ... given no secret" sh -c "! grep -F 'release-connect-gate.sh run' -A 2 '$tmp/out' | grep -q secrets"
says "  ... staged from what the release's own job built" "$tmp/out" "stage --tarball <dir>/.pill-redpill-out/ship/dist/pill-v0.1.1-redpill.2-linux-x86_64.tar.gz"
holds "  ... the ship run takes it" sh -c "grep -F -- 'pill-redpill-release --version' '$tmp/out' | grep -qF -- '--connect-gate <dir>/connect-gate/out/gate.json'"
holds "  ... the release's own build knows nothing of it" sh -c "! grep -F 'build_script all' '$tmp/out' | grep -q connect"
# Beside the Windows jobs, whose first is their build: the gate waits on the
# release's own job, by name.
exits "--print-job --include-windows, the gate due" 0 cg FAKE_GATE_SCOPE=exa -- "${cg_pj[@]}" --include-windows
tr '\n' ' ' <"$tmp/out" >"$tmp/cg-pjw.flat"
says "  ... the Windows build's sandbox, ended by ttl_s only where the provider does that" "$tmp/cg-pjw.flat" "The first builds both, keeps its sandbox (ttl_s ends it 6 hours after it is made, where the provider does that)"
says "  ... the gate run once the release's own job is done" "$tmp/cg-pjw.flat" "Once the release's own job is done, run it on the programs that job built"
says_not "  ... never \"the first job\", which might be either" "$tmp/cg-pjw.flat" "the first job"

# A --build publish: a clean checkout of its own, so the commit is what is built.
cg_repo="$tmp/cg-repo"
mkdir -p "$cg_repo/pill/scripts" "$cg_repo/pill/packaging" "$cg_repo/pill/changelog" "$cg_repo/pill/client/app"
cp "$here/../client/app/index.html" "$cg_repo/pill/client/app/"
# shellcheck disable=SC2046 # one path a word
(cd "$here/../.." && tar --exclude=target --exclude='vm/image/out' -cf - $(bash "$vm_tool" key-paths)) | tar -xf - -C "$cg_repo"
cp "$script" "$vm_tool" "$here/pack-web-ui.py" "$cg_repo/pill/scripts/"
cp "$here/../packaging/harness-pins.json" "$cg_repo/pill/packaging/"
cp "$feed" "$cg_repo/pill/changelog/redpill.json"
git init -q "$cg_repo"
git -C "$cg_repo" add -A
git -C "$cg_repo" -c user.email=t@example.com -c user.name=t -c commit.gpgsign=false commit -q -m built
cg_sha="$(git -C "$cg_repo" rev-parse HEAD)"
cg_build() { # [VAR=value...]: a publish that builds
  "${cg_env[@]}" PILL_HARNESS_SMOKE_GIT="$cg_repo" "$@" bash "$cg_repo/pill/scripts/pill-redpill-release" --pill-release "$bin/pill-release" --version 0.1.1-redpill.2 --changelog "$feed" --key "$key" --build
}
: >"$log"
exits "connect gate, due: a --build publish runs it" 0 cg_build FAKE_GATE_SCOPE=all
says "  ... on a VM of its own" "$log" "--name pill-redpill-gate --wait 600"
says "  ... at the commit built" "$log" "home-rust run hsb-gate bash scripts/release-connect-gate.sh run --tarball ../connect-gate/pill-v0.1.1-redpill.2-linux-x86_64.tar.gz --commit $cg_sha --scope all --track redpill"
holds "  ... uv put on it first" before_in_log "home-rust run hsb-gate bash scripts/ci/setup-uv.sh" "home-rust run hsb-gate bash scripts/release-connect-gate.sh run"
holds "  ... once the build is saved warm" before_in_log save-end "home-rust run hsb-gate"
holds "  ... and its VM gone" before_in_log "home-rust delete hsb-test1" "home-rust run hsb-gate"
says_not "  ... its own VM never saved" "$log" "home-rust save hsb-gate"
says "  ... but deleted" "$log" "home-rust delete hsb-gate"
holds "  ... its gate.json checked, then signed" before_in_log "connect-gate check" "pill-release sign"
says "  ... published" "$log" "PUBLISHED publish v0.1.1-redpill.2 --dist"
for how in FAKE_GATE_RC=1 FAKE_GATE_RC=3 FAKE_GATE_NEW_RC=1 FAKE_UV_RC=1 FAKE_GATE_OTHER=1; do
  : >"$log"
  exits "connect gate, $how: nothing ships" 1 cg_build FAKE_GATE_SCOPE=all "$how" TMPDIR="$tmp"
  says_not "  ... nothing signed" "$log" "pill-release sign"
  kept="$(sed -n "s/.*The release's files are kept in \([^:]*\): .*/\1/p" "$tmp/err")"
  holds "  ... the release's files kept" test -f "$kept/pill-v0.1.1-redpill.2-linux-x86_64.tar.gz"
  says "  ... and how to go on from them" "$tmp/err" "ship with --dist $kept --commit $cg_sha --connect-gate <dir>/connect-gate/out/gate.json"
  [ "$how" = FAKE_GATE_NEW_RC=1 ] || says "  ... its VM deleted" "$log" "home-rust delete hsb-gate"
  [ "$how" = FAKE_UV_RC=1 ] || continue
  says "  ... uv said" "$tmp/err" "uv could not be put on hsb-gate"
  says_not "  ... the gate never run without it" "$log" "release-connect-gate.sh run"
done
says "  ... a gate.json refused by check, said" "$tmp/err" "its gate.json does not say this release's programs passed"
says "  ... after check read it" "$log" "connect-gate check"
: >"$log"
exits "connect gate, not due: a --build publish makes no VM for it" 0 cg_build
says_not "  ... none" "$log" "pill-redpill-gate"

# ------------------- a build signed by an older pill-release: kept, not lost
# Its files and its gate.json are kept, and the run printed ships them.
: >"$log"
exits "a --build publish whose manifest leaves a file out" 1 cg_build FAKE_GATE_SCOPE=all FAKE_SIGN_DROP_WEB_UI=1 TMPDIR="$tmp"
says "  ... the file named" "$tmp/err" "the signed manifest leaves out pill-web-ui-v0.1.1-redpill.2.zip"
says_not "  ... nothing published" "$log" "pill-release publish"
kept="$(sed -n "s/.*the release's files are kept in \([^:]*\)\/dist: .*/\1/p" "$tmp/err")"
says "  ... and how to go on from them" "$tmp/err" "with pill-release built again, run this again with --dist $kept/dist --commit $cg_sha --connect-gate $kept/gate.json in place of --build and what shapes a build (--include-macos, --all-arches, --sign-macos, --rebuild-vm-image)"
holds "  ... the tarball kept" test -f "$kept/dist/pill-v0.1.1-redpill.2-linux-x86_64.tar.gz"
holds "  ... and the guest images" test -f "$kept/dist/$vmi"
holds "  ... nothing that was signed" sh -c '[ -d "$1" ] && [ -z "$(ls "$1" | grep -E "^(SHA256SUMS|manifest\.json|node-manifest\.json)")" ]' _ "$kept/dist"
holds "  ... the run's own folder gone" sh -c '! ls -d "$1"/pill-redpill-release.* 2>/dev/null' _ "$tmp"
: >"$log"
exits "  ... that run, with pill-release built again, ships them" 0 cg FAKE_GATE_SCOPE=all PILL_HARNESS_SMOKE_GIT="$cg_repo" -- --dist "$kept/dist" --commit "$cg_sha" --connect-gate "$kept/gate.json"
says "  ... published" "$log" "PUBLISHED publish v0.1.1-redpill.2 --dist"
says_not "  ... nothing built, nor the gate run, again" "$log" "home-rust new"
: >"$log"
exits "a --build publish, no gate due, whose manifest leaves a file out" 1 cg_build FAKE_SIGN_DROP_WEB_UI=1 TMPDIR="$tmp"
kept="$(sed -n "s/.*the release's files are kept in \([^:]*\)\/dist: .*/\1/p" "$tmp/err")"
says "  ... kept, with no gate.json to give" "$tmp/err" "run this again with --dist $kept/dist --commit $cg_sha in place of --build"
holds "  ... none beside them" test ! -e "$kept/gate.json"
: >"$log"
exits "a --build dry run whose manifest leaves a file out" 1 "${cg_env[@]}" FAKE_SIGN_DROP_WEB_UI=1 TMPDIR="$tmp" \
  bash "$cg_repo/pill/scripts/pill-redpill-release" --pill-release "$bin/pill-release" --version 0.1.1-redpill.2 --changelog "$feed" --key "$key" --build --dry-run
says "  ... keeps its build too" "$tmp/err" "the release's files are kept in "
: >"$log"
mkdir "$tmp/nomv"
printf '#!/bin/sh\ncase "$*" in *pill-redpill-dist*) exit 1 ;; esac\nexec %s "$@"\n' "$(command -v mv)" >"$tmp/nomv/mv"
chmod 755 "$tmp/nomv/mv"
exits "a build that cannot be kept" 1 cg_build FAKE_SIGN_DROP_WEB_UI=1 TMPDIR="$tmp" PATH="$tmp/nomv:$bin:$PATH"
says "  ... says so" "$tmp/err" "the release's files could not be kept; build again"
says_not "  ... and never that it was" "$tmp/err" "files are kept in"
exits "  ... nor one whose sign fails" 1 cg_build FAKE_SIGN_RC=1 TMPDIR="$tmp" PATH="$tmp/nomv:$bin:$PATH"
says "  ... says both" "$tmp/err" "pill-release sign failed; the release's files could not be kept; build again"
# A sign that fails, and a manifest that does not verify: the build is kept
# the same way, with nothing sign had written.
for how in "FAKE_SIGN_RC=1 pill-release sign failed" "FAKE_VERIFY_RC=1 the signed manifest does not verify"; do
  : >"$log"
  exits "a --build publish, ${how%% *}: nothing ships" 1 cg_build FAKE_GATE_SCOPE=all "${how%% *}" TMPDIR="$tmp"
  says_not "  ... nothing published" "$log" "pill-release publish"
  kept="$(sed -n "s/.*the release's files are kept in \([^:]*\)\/dist: .*/\1/p" "$tmp/err")"
  says "  ... why, and how to go on" "$tmp/err" "${how#* }; the release's files are kept in $kept/dist: once that is fixed, run this again with --dist $kept/dist --commit $cg_sha --connect-gate $kept/gate.json in place of --build and"
  holds "  ... the tarball kept" test -f "$kept/dist/pill-v0.1.1-redpill.2-linux-x86_64.tar.gz"
  holds "  ... nothing that was signed" sh -c '[ -d "$1" ] && [ -z "$(ls "$1" | grep -E "^(SHA256SUMS|manifest\.json|node-manifest\.json)")" ]' _ "$kept/dist"
  : >"$log"
  exits "  ... that run ships them" 0 cg FAKE_GATE_SCOPE=all PILL_HARNESS_SMOKE_GIT="$cg_repo" -- --dist "$kept/dist" --commit "$cg_sha" --connect-gate "$kept/gate.json"
  says "  ... published" "$log" "PUBLISHED publish v0.1.1-redpill.2 --dist"
  says_not "  ... nothing built again" "$log" "home-rust new"
done

echo "$passed passed, $failed failed"
[ "$failed" = 0 ]
