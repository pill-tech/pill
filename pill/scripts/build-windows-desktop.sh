#!/usr/bin/env bash
# Builds the desktop app's Windows installer (NSIS, for one user, no
# administrator) on Linux, around a release's own Windows programs:
# <out-dir>/pill-desktop-v<version>-windows-x86_64.exe, what Tauri names
# Pill_<version>_x64-setup.exe. It installs Pill the first time, and is what an
# installed Pill updates itself with (pill/desktop/src/win_swap.rs).
#
#   pill/scripts/build-windows-desktop.sh <version> <bin-dir> <app-dist> <out-dir>
#
#   <bin-dir>  build-release.sh's bin/x86_64 for windows: every program, the
#              Isolated VM's (pill-vm-krun.exe, krun.dll, libkrunfw.dll,
#              pill-vm-net.exe) with their notices, and cua/cua-driver.exe
#
# Called by build-release.sh, which has put the tools in place (cargo-xwin and
# its CRT and SDK pins, Clang, the Tauri CLI, makensis, 7z) and set the
# target's rustflags (+crt-static) and path maps. PILL_SRC_LINK is its link to
# this checkout, at the same path on every machine: cargo is run through it, so
# Pill.exe is the same bytes whatever folder it is built in. Unset, cargo is
# given the checkout's own path, and Pill.exe differs from one to another.
# Every program in <bin-dir> is required: an installer never holds a
# placeholder. Once built it is unpacked, and what is in it must be those
# files, byte for byte, and nothing else but the installer's own (its
# uninstaller and plugins): so it holds the notices/ its configuration names,
# and no program they say nothing of. Pill.exe and every program of Pill's
# beside it says that Pill made it and that it is of <version>
# (check-windows-crt.py): one left from another build is not packed.
#
# Beside those it packs two files made here: pill-files.json, the list of what
# it installs and how large each file is, which an installed Pill updates itself
# by (windows-files-list.py, pill/desktop/src/shipped.rs), and
# notices/WRITTEN_OFFER.txt, the offer of source for what is under the GPL and
# the LGPL (pill/packaging/WRITTEN_OFFER.txt, with this release named).
#
# PILL_I18N_CHINESE=1 makes an installer that speaks Chinese too, both kinds, in
# the system's language (pill/desktop/chinese/tauri.windows.json). Unset, or
# anything else, it is in English alone.
#
# PILL_DESKTOP_RELEASES_BASE, for a test of the updater alone, builds an app
# that looks for its updates there and not at https://releases.pill.dev: an
# https address, or http on this machine (http://127.0.0.1:<port>). Its
# updates are signed by the same keys all the same. Never set for a release:
# it is refused without PILL_DESKTOP_TEST_BUILD=1, here and by the app's own
# build (pill/desktop/build.rs).
set -euo pipefail
export LC_ALL=C

[ "$#" -eq 4 ] || { echo "usage: build-windows-desktop.sh <version> <bin-dir> <app-dist> <out-dir>" >&2; exit 2; }
version="${1#v}"
bin="$(cd "$2" && pwd)"
app_dist="$(cd "$3" && pwd)"
mkdir -p "$4"
out="$(cd "$4" && pwd)"
here="$(cd "$(dirname "$0")" && pwd)"
pill="$(cd "$here/.." && pwd)"
repo="$(cd "$pill/.." && pwd)"
desktop="$pill/desktop"
target=x86_64-pc-windows-msvc
conf="$desktop/tauri.windows.conf.json"
fail() { echo "build-windows-desktop.sh: $*" >&2; exit 1; }

if [ -z "${PILL_DESKTOP_RELEASES_BASE:-}" ]; then
  unset PILL_DESKTOP_RELEASES_BASE
else
  [ "${PILL_DESKTOP_TEST_BUILD:-}" = 1 ] || fail "PILL_DESKTOP_RELEASES_BASE is set, to $PILL_DESKTOP_RELEASES_BASE: for a test of the updater alone, which PILL_DESKTOP_TEST_BUILD=1 says this is"
  # The host whole, with nobody's name before it: http://127.0.0.1:80@elsewhere is elsewhere.
  [[ "$PILL_DESKTOP_RELEASES_BASE" =~ ^(https://[A-Za-z0-9.-]+(:[0-9]+)?|http://(127\.0\.0\.1|localhost):[0-9]+)(/[A-Za-z0-9._~/-]*)?$ ]] \
    || fail "PILL_DESKTOP_RELEASES_BASE is an https address, or http on 127.0.0.1 with a port, not $PILL_DESKTOP_RELEASES_BASE"
  echo "build-windows-desktop.sh: warning: this app looks for its updates at $PILL_DESKTOP_RELEASES_BASE: for a test, never a release" >&2
fi
[ -f "$desktop/windows/installer-hooks.nsh" ] || fail "no desktop/windows/installer-hooks.nsh"
for tool in jq python3 makensis 7z cargo-tauri cargo-xwin; do
  command -v "$tool" >/dev/null 2>&1 || fail "$tool is needed"
done
[ -f "$app_dist/index.html" ] || fail "$app_dist has no index.html"
src="$repo"
if [ -n "${PILL_SRC_LINK:-}" ]; then
  [ "$(cd "$PILL_SRC_LINK" 2>/dev/null && pwd -P)" = "$(cd "$repo" && pwd -P)" ] || fail "PILL_SRC_LINK, $PILL_SRC_LINK, does not lead to this checkout, $repo"
  src="$PILL_SRC_LINK"
fi

# --- What the bundle's configuration names, put where it looks. ---
# Each one fresh: nothing left from an earlier build or placeholders.sh.
rm -rf "$desktop/resources" "$desktop/binaries" "$desktop/lib"
mkdir -p "$desktop/binaries" "$desktop/lib" "$desktop/resources/plugins"
sidecars=()
while IFS= read -r name; do
  name="${name#binaries/}"
  from="$bin/$name.exe"
  [ "$name" != cua-driver ] || from="$bin/cua/cua-driver.exe"
  [ -f "$from" ] || fail "$name.exe is not built (${from#"$bin"/}): the installer carries every program"
  install -m 0755 "$from" "$desktop/binaries/$name-$target.exe"
  sidecars+=("$name")
done < <(jq -r '.bundle.externalBin[]' "$conf")
for f in krun.dll libkrunfw.dll lib/LICENSE-libkrun lib/NOTICE-libkrun LICENSES-pill-vm-net.txt; do
  [ -s "$bin/$f" ] || fail "$f is not built: the installer carries the Isolated VM's libraries and notices"
  install -m 0644 "$bin/$f" "$desktop/lib/${f##*/}"
done
cp -R "$app_dist" "$desktop/resources/app"
for plugin in sendblue linq photon whatsapp telegram; do
  [ -f "$pill/plugins/$plugin/pill-plugin.json" ] || fail "pill/plugins/$plugin has no pill-plugin.json"
  cp -R "$pill/plugins/$plugin" "$desktop/resources/plugins/$plugin"
  rm -rf "$desktop/resources/plugins/$plugin/tests"
done

offer="$pill/packaging/WRITTEN_OFFER.txt"
grep -qF '<RELEASE_VERSION>' "$offer" || fail "$offer names no release"
sed "s/<RELEASE_VERSION>/$version/g" "$offer" >"$desktop/resources/WRITTEN_OFFER.txt"

# --- The list of what is installed: made before the build, which looks for
# every resource, and again once Pill.exe is there, before it is packed. ---
work="$(mktemp -d "${TMPDIR:-/tmp}/pill-windows-desktop.XXXXXX")"
trap 'rm -rf "$work"' EXIT
shell="$desktop/target/$target/release/Pill.exe"
list="$desktop/resources/pill-files.json"
{
  echo 'set -e'
  printf '%q ' python3 -I "$here/windows-files-list.py" "$work/conf.json" "$desktop" "$version" "$target" "$shell" "$list"
} >"$work/list.sh"
jq -n --arg version "$version" --arg list "bash '$work/list.sh'" --arg hooks "$desktop/windows/installer-hooks.nsh" '{
  version: $version,
  build: {beforeBundleCommand: $list},
  bundle: {
    resources: {"resources/pill-files.json": "pill-files.json", "resources/WRITTEN_OFFER.txt": "notices/WRITTEN_OFFER.txt"},
    windows: {nsis: {installerHooks: $hooks}}
  }
}' >"$work/more.json"
jq -s '.[0] * .[1]' "$conf" "$work/more.json" >"$work/conf.json"
rm -f "$shell"
bash "$work/list.sh" || fail "no list could be made of what the installer holds"

# --- Built. ---
# --no-binary-patching: Tauri would write the bundle's kind into the Pill.exe it
# packs and then put the first one back, so what is installed would not be what
# was built. On Windows only Tauri's own updater reads it, and Pill has its own.
# --manifest-path, for cargo: Tauri runs it in this folder, whose path the system
# gives with every link in it followed, so a cd into the link would not do.
bundle="$desktop/target/$target/release/bundle/nsis"
rm -rf "$bundle"
chinese=()
[ "${PILL_I18N_CHINESE:-}" != 1 ] || chinese=(--config "$desktop/chinese/tauri.windows.json")
(cd "$desktop" && PILL_DESKTOP_VERSION="$version" cargo tauri build --runner cargo-xwin --target "$target" --bundles nsis --no-binary-patching --config "$work/more.json" ${chinese[@]+"${chinese[@]}"} -- --locked --manifest-path "$src/pill/desktop/Cargo.toml")
setup="$bundle/Pill_${version}_x64-setup.exe"
[ -f "$setup" ] || fail "Tauri made no ${setup##*/} in $bundle: $(ls "$bundle" 2>/dev/null | tr '\n' ' ')"
[ -f "$shell" ] || fail "Tauri made no Pill.exe"
# Tauri's uninstaller empties what a link in the app's data leads to, so the
# hooks keep it from its two RMDir /r (installer-hooks.nsh). They know of no other.
script="$desktop/target/$target/release/nsis/x64"
[ -f "$script/installer.nsi" ] || fail "Tauri left no installer.nsi in $script to look at"
removes="$(grep -rhiE '^[[:space:]]*RMDir[[:space:]](.*[[:space:]])?/r([[:space:]]|$)' "$script" --include='*.ns[ih]' | tr -d '\r' | sed 's/^[[:space:]]*//' | LC_ALL=C sort || true)"
[ "$removes" = 'RmDir /r "$APPDATA\${BUNDLEID}"
RmDir /r "$LOCALAPPDATA\${BUNDLEID}"' ] || fail "Tauri's installer.nsi removes other folders whole than installer-hooks.nsh keeps it from: ${removes:-none}"

# --- What is in it. ---
7z x -y -bd -o"$work/in" "$setup" >/dev/null || fail "7z cannot unpack ${setup##*/}"
wrong=() # every one is said, not the first alone: a build takes long
same() { # what-was-put-in  its-place-in-the-app
  echo "$2" >>"$work/known"
  if [ ! -f "$work/in/$2" ]; then wrong+=("no $2")
  elif ! cmp -s "$1" "$work/in/$2"; then wrong+=("another $2 than the one built"); fi
}
same "$shell" Pill.exe
for name in "${sidecars[@]}"; do same "$desktop/binaries/$name-$target.exe" "$name.exe"; done
while IFS=$'\t' read -r from to; do
  case "$from" in
    */)
      n=0
      while IFS= read -r f; do
        same "$desktop/$from$f" "$to$f"
        n=$((n + 1))
      done < <(cd "$desktop/$from" && find . -type f | sed 's|^\./||')
      [ "$n" -gt 0 ] || fail "$from is empty"
      ;;
    *) same "$desktop/$from" "$to" ;;
  esac
done < <(jq -r '.bundle.resources | to_entries[] | "\(.key)\t\(.value)"' "$work/conf.json")
# The list says all of that, the installer's own two and nothing else, each as
# large as it is in there.
while IFS=$'\t' read -r size f; do
  [ "$size" = null ] || [ ! -f "$work/in/$f" ] || [ "$(wc -c <"$work/in/$f")" -eq "$size" ] || wrong+=("a list that says $f is $size bytes")
done < <(jq -r '.files | to_entries[] | "\(.value)\t\(.key)"' "$list")
while IFS= read -r f; do [ -z "$f" ] || wrong+=("a list that is wrong about $f"); done < <(comm -3 <(jq -r '.files | keys[]' "$list" | sort) <({ cat "$work/known"; echo uninstall.exe; } | sort -u) | tr -d '\t')
[ "$(jq -r .version "$list")" = "$version" ] || wrong+=("a list of another version")
[ "$(jq -r '.files["Pill.exe"]' "$list")" != null ] || wrong+=("a list made before Pill.exe was")
# What the installer writes first and takes away (installer-hooks.nsh).
same "$list" pill-files.part.json
(cd "$work/in" && find . -type f | sed 's|^\./||' | grep -vE '^(\$PLUGINSDIR/|uninstall\.exe$|\[NSIS\])' || true) | sort >"$work/held"
sort -u -o "$work/known" "$work/known"
more="$(comm -23 "$work/held" "$work/known")"
while IFS= read -r f; do [ -z "$f" ] || wrong+=("$f, which nothing here put in it"); done <<<"$more"
if [ "${#wrong[@]}" -gt 0 ]; then
  printf '  holds %s\n' "${wrong[@]:0:40}" >&2
  fail "${setup##*/} is not what was built: ${#wrong[@]} wrong in it (above)"
fi
# The installer itself says no maker (Tauri's template gives it none): what is in it does.
python3 -I "$here/check-windows-crt.py" ${PILL_READOBJ:+--readobj "$PILL_READOBJ"} "$setup" || fail "the installer cannot ship (above)"
python3 -I "$here/check-windows-crt.py" ${PILL_READOBJ:+--readobj "$PILL_READOBJ"} --check-versioninfo --expected-version "$version" "$work/in" || fail "a program in the desktop app cannot ship (above)"
echo "build-windows-desktop.sh: notices in it: $(grep '^notices/' "$work/known" | paste -sd' ' -)" >&2

name="pill-desktop-v$version-windows-x86_64.exe"
install -m 0755 "$setup" "$out/$name"
echo "build-windows-desktop.sh: $name (${setup##*/}): Pill.exe, ${#sidecars[@]} programs and every notice in it as built" >&2
