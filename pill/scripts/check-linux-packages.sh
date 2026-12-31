#!/usr/bin/env bash
# Checks the desktop app's Linux packages as Tauri wrote them: the .deb, the
# .rpm and the .AppImage each hold the app, every sidecar, libkrun and its
# notices, Cua Driver in /usr/lib/pill (cua-driver,
# executable; never in /usr/bin, where a person's own cua-driver may be) with
# its licence and notices in /usr/share/doc/pill, and (the .deb and .rpm) the
# AppArmor profile and the scripts that load and unload it; neither asks for
# libssl. The .AppImage has no xdg-mime or xdg-open of its own, its
# pill-desktop has the rpath to the libraries in there, and its static
# sidecars are the .deb's, byte for byte, and run.
#
#   pill/scripts/check-linux-packages.sh <bundle-dir> [--install]
#
# <bundle-dir> is pill/desktop/target/<target>/release/bundle. --install
# (root, or sudo without a password; a machine of no worth) also installs
# the .deb with dpkg, checks what it put where and that the app starts,
# removes it and checks it is gone; and installs the .rpm into a scratch
# root (rpm --root, its dependencies not asked for). The release workflow
# runs it without --install after each Linux build.
set -euo pipefail
export LC_ALL=C

usage() { echo "usage: check-linux-packages.sh <bundle-dir> [--install]" >&2; exit 2; }
[ "$#" -ge 1 ] || usage
install=0
[ "${2:-}" = --install ] && install=1
[ "$#" -le 2 ] || usage
[ -d "$1" ] || { echo "check-linux-packages: $1 is not a folder" >&2; exit 2; }
# Absolute: the AppImage is run from a scratch folder below, and the
# workflow passes a path relative to the repo.
bundle="$(cd "$1" && pwd)"

one() { # the one file matching a glob
  local found=("$@")
  [ "${#found[@]}" = 1 ] && [ -f "${found[0]}" ] || { echo "check-linux-packages: not one file: $*" >&2; exit 1; }
  printf '%s' "${found[0]}"
}
deb="$(one "$bundle"/deb/*.deb)"
rpm="$(one "$bundle"/rpm/*.rpm)"
appimage="$(one "$bundle"/appimage/*.AppImage)"
sidecars=(pill-hub pill-node pill-gateway pill-watchdog pill-dictation-worker pill-shim pill-sendblue pill-linq pill-zoho-cliq pill-dropbox-sign pill-quickbooks pill-printenv pill-photon pill-whatsapp pill-telegram pill-sandbox-boat pill-sandbox-instabox pill-sandbox-daytona pill-sandbox-e2b pill-sandbox-boxd pill-sandbox-sprites pill-sandbox-modal pill-sandbox-blaxel pill-sandbox-morph pill-vm-krun pill-vm-net)
# Cua Driver: Pill's own copy beside libkrun, and its licence and notices.
cua_progs=(/usr/lib/pill/cua-driver)
cua_docs=(/usr/share/doc/pill/LICENSE-cua-driver /usr/share/doc/pill/THIRD_PARTY_NOTICES-cua-driver.md)
# pill.dev's own licence and notices, and pill-vm-net's (tauri.linux.conf.json).
license_docs=(/usr/share/doc/pill/LICENSE /usr/share/doc/pill/NOTICE /usr/share/doc/pill/THIRD_PARTY_NOTICES.md /usr/share/doc/pill/LICENSES-pill-vm-net.txt)
failed=0
fail() { echo "FAIL $*" >&2; failed=1; }
pass() { echo "ok   $*"; }
want() { # <what> <listing-file> <path>...
  local what="$1" listing="$2"; shift 2
  for p in "$@"; do
    if grep -Eq "(^|[ ./])${p//./\\.}\$" "$listing"; then pass "$what holds $p"; else fail "$what has no $p"; fi
  done
}
work="$(mktemp -d "${TMPDIR:-/tmp}/pill-linux-packages.XXXXXX")"
trap 'rm -rf "$work"' EXIT

# ------------------------------------------------------------------- .deb
echo "== $(basename "$deb")"
dpkg-deb -I "$deb" | tee "$work/deb.info"
# dpkg-deb -c names entries `./usr/...` or `usr/...`, by the tool that made it.
dpkg-deb -c "$deb" >"$work/deb.list"
awk '{print $6}' "$work/deb.list" | sed -E 's|^\.?/?|/|' >"$work/deb.files"
depends="$(sed -n 's/^ Depends: //p' "$work/deb.info")"
grep -q 'libwebkit2gtk-4.1-0' <<<"$depends" && pass ".deb depends on libwebkit2gtk-4.1-0" || fail ".deb does not depend on WebKitGTK 4.1: $depends"
grep -q 'libssl' <<<"$depends" && fail ".deb depends on libssl: $depends" || pass ".deb does not depend on libssl"
want ".deb" "$work/deb.files" /usr/bin/pill-desktop /usr/lib/pill/libkrun.so.1 /usr/share/doc/pill/LICENSE-libkrun /usr/share/doc/pill/NOTICE-libkrun /etc/apparmor.d/pill-vm-krun
for b in "${sidecars[@]}"; do want ".deb" "$work/deb.files" "/usr/bin/$b"; done
want ".deb" "$work/deb.files" "${cua_progs[@]}" "${cua_docs[@]}" "${license_docs[@]}"
for p in "${cua_progs[@]}"; do
  # dpkg-deb -c: the mode is the first column, the path the sixth.
  mode="$(awk -v p="$p" '{ q = $6; sub(/^\.?\/?/, "/", q) } q == p { print $1; exit }' "$work/deb.list")"
  case "$mode" in -rwx*) pass ".deb's $p is executable ($mode)" ;; *) fail ".deb's $p is not executable (${mode:-absent})" ;; esac
  grep -qx "/usr/bin/$(basename "$p")" "$work/deb.files" && fail ".deb puts $(basename "$p") in /usr/bin" || pass ".deb keeps $(basename "$p") out of /usr/bin"
done
want ".deb" "$work/deb.files" /usr/lib/Pill/app/index.html
mkdir -p "$work/deb-control"
dpkg-deb -e "$deb" "$work/deb-control"
for s in postinst postrm; do
  if [ -x "$work/deb-control/$s" ] && sh -n "$work/deb-control/$s"; then pass ".deb's $s is there and parses"; else fail ".deb has no runnable $s"; fi
done
grep -q apparmor_parser "$work/deb-control/postinst" && pass ".deb's postinst loads the AppArmor profile" || fail ".deb's postinst is not pill's"

# ------------------------------------------------------------------- .rpm
echo "== $(basename "$rpm")"
rpm -qp --info "$rpm"
rpm -qp --requires "$rpm" | tee "$work/rpm.requires"
rpm -qp -l "$rpm" | tee "$work/rpm.files" >/dev/null
rpm -qp --scripts "$rpm" | tee "$work/rpm.scripts"
grep -q 'libwebkit2gtk-4.1' "$work/rpm.requires" && pass ".rpm requires WebKitGTK 4.1" || fail ".rpm does not require WebKitGTK 4.1"
grep -q 'libssl' "$work/rpm.requires" && fail ".rpm requires libssl" || pass ".rpm does not require libssl"
want ".rpm" "$work/rpm.files" /usr/bin/pill-desktop /usr/lib/pill/libkrun.so.1 /usr/share/doc/pill/LICENSE-libkrun /usr/share/doc/pill/NOTICE-libkrun /etc/apparmor.d/pill-vm-krun
for b in "${sidecars[@]}"; do want ".rpm" "$work/rpm.files" "/usr/bin/$b"; done
want ".rpm" "$work/rpm.files" "${cua_progs[@]}" "${cua_docs[@]}" "${license_docs[@]}"
for p in "${cua_progs[@]}"; do
  grep -qx "/usr/bin/$(basename "$p")" "$work/rpm.files" && fail ".rpm puts $(basename "$p") in /usr/bin" || pass ".rpm keeps $(basename "$p") out of /usr/bin"
done
want ".rpm" "$work/rpm.files" /usr/lib/Pill/app/index.html
grep -q '^postinstall scriptlet' "$work/rpm.scripts" && grep -q apparmor_parser "$work/rpm.scripts" && pass ".rpm has pill's postinstall" || fail ".rpm has no postinstall"
grep -q '^postuninstall scriptlet' "$work/rpm.scripts" && pass ".rpm has a postuninstall" || fail ".rpm has no postuninstall"
# Each scriptlet parses as the shell it runs in.
awk '/^postinstall scriptlet/{f="post"; next} /^postuninstall scriptlet/{f="postun"; next} /scriptlet \(using/{f=""; next} f{print > ("'"$work"'/rpm-" f ".sh")}' "$work/rpm.scripts"
for s in post postun; do
  if [ -s "$work/rpm-$s.sh" ] && sh -n "$work/rpm-$s.sh"; then pass ".rpm's %$s parses"; else fail ".rpm's %$s does not parse"; fi
done
# The postun unloads on erase ($1 = 0) and keeps the profile on upgrade ($1 = 1).
grep -q '0)' "$work/rpm-postun.sh" && pass ".rpm's %postun knows an erase" || fail ".rpm's %postun does not know an erase"
# The header's and the payload's digests: a cut or corrupt .rpm fails here,
# whatever cpio would make of it. (Tauri's .rpm is not GPG-signed.)
if rpm -K --nosignature "$rpm"; then pass ".rpm's digests check (rpm -K --nosignature)"; else fail ".rpm's digests do not check"; fi
if command -v rpm2cpio >/dev/null 2>&1 && command -v cpio >/dev/null 2>&1; then
  mkdir -p "$work/rpm-root"
  # Through a file, and rpm2cpio's own status not taken: Ubuntu's (rpm
  # 4.17/4.18) exits 1 on the packages Tauri's rpm writer makes though the
  # payload it writes is whole. cpio reading it, and the files below, are
  # the check.
  rpm2cpio "$rpm" >"$work/rpm.cpio" || true
  if [ -s "$work/rpm.cpio" ] && (cd "$work/rpm-root" && cpio -idm --quiet <"$work/rpm.cpio"); then
    pass ".rpm's payload extracts"
  else
    fail ".rpm's payload does not extract"
  fi
  for p in usr/bin/pill-desktop usr/lib/pill/libkrun.so.1 etc/apparmor.d/pill-vm-krun; do
    [ -e "$work/rpm-root/$p" ] && pass ".rpm extracts /$p" || fail ".rpm does not extract /$p"
  done
  [ -x "$work/rpm-root/usr/bin/pill-desktop" ] && pass ".rpm's pill-desktop is executable" || fail ".rpm's pill-desktop is not executable"
  for p in "${cua_progs[@]}"; do
    [ -f "$work/rpm-root$p" ] && [ -x "$work/rpm-root$p" ] && pass ".rpm's $p is executable" || fail ".rpm's $p is missing or not executable"
  done
fi

# --------------------------------------------------------------- .AppImage
echo "== $(basename "$appimage")"
[ -x "$appimage" ] && pass ".AppImage is executable" || fail ".AppImage is not executable"
file "$appimage" | tee "$work/appimage.file"
grep -q ELF "$work/appimage.file" && pass ".AppImage is an ELF program" || fail ".AppImage is not an ELF program"
(cd "$work" && APPIMAGE_EXTRACT_AND_RUN=0 "$appimage" --appimage-extract >/dev/null)
root="$work/squashfs-root"
(cd "$root" && find . | sed 's|^\./|/|') >"$work/appimage.files"
ls "$root"/*.desktop >/dev/null 2>&1 && pass ".AppImage has a desktop entry" || fail ".AppImage has no desktop entry"
grep -q '^Exec=' "$root"/*.desktop && pass ".AppImage's desktop entry runs something" || fail ".AppImage's desktop entry has no Exec"
if [ -e "$root/.DirIcon" ] || ls "$root"/*.png >/dev/null 2>&1; then pass ".AppImage has its icon"; else fail ".AppImage has no icon"; fi
want ".AppImage" "$work/appimage.files" /AppRun /usr/bin/pill-desktop /usr/lib/pill/libkrun.so.1 /usr/share/doc/pill/LICENSE-libkrun /usr/share/doc/pill/NOTICE-libkrun /usr/lib/Pill/app/index.html
for b in "${sidecars[@]}"; do want ".AppImage" "$work/appimage.files" "/usr/bin/$b"; done
want ".AppImage" "$work/appimage.files" "${cua_progs[@]}" "${cua_docs[@]}" "${license_docs[@]}"
for p in "${cua_progs[@]}"; do
  [ -f "$root$p" ] && [ -x "$root$p" ] && pass ".AppImage's $p is executable" || fail ".AppImage's $p is missing or not executable"
  [ -e "$root/usr/bin/$(basename "$p")" ] && fail ".AppImage puts $(basename "$p") in /usr/bin" || pass ".AppImage keeps $(basename "$p") out of /usr/bin"
done
# The desktop's own programs, which say what type a file is and open it, are the
# system's to bring. The app passes over the AppImage's own folders on PATH when
# it looks for them (desktop/src/files_native.rs), so it would run no copy in
# there. The node does not: its "show in file manager" (crates/files/src/reveal.rs)
# takes the first on the PATH it is given, and that is free of those folders only
# as the app starts the hub, and so the node, without them (own_program in
# desktop/src/hub.rs). For the node this check is the second guard, not a spare.
for p in xdg-mime xdg-open; do
  if [ -e "$root/usr/bin/$p" ] || [ -L "$root/usr/bin/$p" ]; then fail ".AppImage puts $p in /usr/bin"; else pass ".AppImage keeps $p out of /usr/bin"; fi
done
# The app starts the hub, and so the node and its VM helper, without the
# AppImage's LD_LIBRARY_PATH: the helper has to find the libkrun in here by its
# own run path, with nothing in the environment to help it.
libs="$(env -i PATH="$PATH" ldd "$root/usr/bin/pill-vm-krun" 2>/dev/null || true)"
case "$libs" in
  *"libkrun.so.1 => $root/"*) pass ".AppImage's pill-vm-krun finds its own libkrun" ;;
  *) fail ".AppImage's pill-vm-krun does not find its own libkrun without LD_LIBRARY_PATH" ;;
esac
# The machine this check runs on (the build host), not the AppImage: whether its
# own xdg-mime knows a plain text file, the question the app asks before it opens
# one (with no answer, every file is only shown). Nothing of the AppImage is run
# or on this PATH, so a pass says nothing of how the app asks it from in there.
# The system's folders alone, since xdg-mime asks other programs (file) in turn.
host_path=/usr/local/bin:/usr/bin:/bin
if [ -f /usr/share/mime/magic ] && [ -x /usr/bin/file ] && (PATH="$host_path"; command -v xdg-mime) >/dev/null 2>&1; then
  printf 'hello\n' >"$work/probe.txt"
  kind="$(PATH="$host_path" xdg-mime query filetype "$work/probe.txt" 2>/dev/null || true)"
  case "$kind" in "text/plain" | "text/plain;"*) pass "xdg-mime knows a text file here" ;; *) fail "xdg-mime says a text file is '$kind', not text/plain" ;; esac
else
  echo "skip xdg-mime's answer: no xdg-utils, file or shared-mime-info"
fi
# ldd and dpkg are read whole, then matched, here and below: a pipe grep -q
# closes early reads as no match under pipefail.
if grep -Eq 'lib(ssl|crypto)\.so' <<<"$(ldd "$root/usr/bin/pill-desktop" 2>/dev/null)"; then fail "pill-desktop links OpenSSL"; else pass "pill-desktop links no OpenSSL"; fi

is_elf() { [ -f "$1" ] && [ "$(head -c 4 "$1" | od -An -tx1 | tr -d ' \n')" = 7f454c46 ]; }

# The bundler sets the rpath by which pill-desktop finds the AppImage's own
# libraries, and one it fails to set is only a line in its log: it exits 0
# (pill/scripts/appimage-patchelf.sh). pill-vm-krun, above, says nothing of
# that, being linked with its own. One that is not ELF (a dry run's stand-in) is
# passed over, unless the .deb's is.
mkdir -p "$work/deb-root"
dpkg-deb -x "$deb" "$work/deb-root"
if is_elf "$work/deb-root/usr/bin/pill-desktop" || is_elf "$root/usr/bin/pill-desktop"; then
  dynamic="$(readelf -dW "$root/usr/bin/pill-desktop" 2>&1)" || fail "readelf cannot read .AppImage's pill-desktop"
  if grep -Eq '\((RPATH|RUNPATH)\).*[:[]\$ORIGIN/\.\./lib[]:]' <<<"$dynamic"; then
    pass ".AppImage's pill-desktop has the rpath \$ORIGIN/../lib"
  else
    fail ".AppImage's pill-desktop has no rpath \$ORIGIN/../lib: $(grep -E '\((RPATH|RUNPATH)\)' <<<"$dynamic" || echo none)"
  fi
fi

# The static sidecars (ELF programs with no program interpreter) are the .deb's
# byte for byte, which holds them as they were built. The AppImage's bundler
# sets an rpath on what it packs, and one set on a static-pie program breaks it:
# it dies of SIGSEGV as it starts (pill/scripts/appimage-patchelf.sh). So each
# is also run from the AppImage, with nothing of this environment, to say its
# version or its usage. One that is not ELF (a dry run's stand-in) is passed over.
static_elf() { # <file>
  is_elf "$1" || return 1
  local segments
  segments="$(readelf -lW "$1")" || { fail "readelf cannot read $1"; return 1; }
  ! grep -Eq '^ *INTERP ' <<<"$segments"
}
mkdir -p "$work/smoke"
for b in "${sidecars[@]}"; do
  built="$work/deb-root/usr/bin/$b" packed="$root/usr/bin/$b"
  static_elf "$built" || static_elf "$packed" || continue
  if cmp -s "$built" "$packed"; then pass ".AppImage's static $b is the .deb's, byte for byte"; else fail ".AppImage's static $b is not the .deb's"; fi
  dynamic="$(readelf -dW "$packed" 2>&1)" || fail "readelf cannot read .AppImage's $b"
  if grep -Eq '\((RPATH|RUNPATH)\)' <<<"$dynamic"; then fail ".AppImage's static $b has an rpath: $(grep -E '\((RPATH|RUNPATH)\)' <<<"$dynamic")"; else pass ".AppImage's static $b has no rpath"; fi
  case "$b" in
    pill-node | pill-shim) ask=--version ;;
    pill-printenv) ask=PILL_SMOKE ;; # it prints the variable it is given the name of
    *) ask=--help ;;
  esac
  rc=0
  (cd "$work/smoke" && exec timeout -k 5 20 env -i PILL_SMOKE=ok "$packed" "$ask") >"$work/smoke.log" 2>&1 </dev/null || rc=$?
  if [ "$rc" = 0 ]; then
    pass ".AppImage's static $b runs ($ask)"
  elif [ "$rc" = 124 ]; then
    fail ".AppImage's static $b $ask did not end in 20 seconds"
  elif [ "$rc" -ge 128 ]; then
    fail ".AppImage's static $b $ask was killed by signal $((rc - 128))"
  else
    fail ".AppImage's static $b $ask exited $rc: $(tail -5 "$work/smoke.log")"
  fi
done

# A launch: under a virtual display for a few seconds, in a home of its own;
# still running then (or ended cleanly), and its data folder made, which it
# does before it starts its hub.
launch() { # <what> <program>
  local what="$1" program="$2" home rc=0
  home="$(mktemp -d "$work/home.XXXX")"
  HOME="$home" XDG_DATA_HOME="$home/.local/share" timeout 10 xvfb-run -a "$program" >"$home.log" 2>&1 || rc=$?
  if [ "$rc" = 124 ] || [ "$rc" = 0 ]; then pass "$what starts (ran ${rc/124/until stopped})"; else fail "$what exited $rc: $(tail -5 "$home.log")"; fi
  if [ -d "$home/.local/share/dev.pill.app" ]; then pass "$what made its data folder"; else fail "$what made no data folder: $(tail -5 "$home.log")"; fi
  stop_home "$home"
  if [ -z "$(of_home "$home")" ]; then pass "$what left nothing running"; else fail "$what left running: $(of_home "$home" | tr '\n' ' ')"; fi
}

# The processes whose environment has this HOME: what a launch started,
# however far it went (the hub's node outlives a hub stopped by the timeout,
# in a process group of its own).
of_home() {
  local p
  for p in /proc/[0-9]*; do
    # -z reads the NUL-separated environment itself: no pipe to break
    # under pipefail when an environment is larger than the pipe's buffer.
    grep -qzxF "HOME=$1" "$p/environ" 2>/dev/null && echo "${p#/proc/}"
  done
  return 0
}
stop_home() {
  local pids
  pids="$(of_home "$1")"
  [ -n "$pids" ] || return 0
  kill $pids 2>/dev/null || true
  sleep 2
  pids="$(of_home "$1")"
  [ -z "$pids" ] || kill -9 $pids 2>/dev/null || true
  sleep 1
}

# --------------------------------------------------------- installed, then gone
if [ "$install" = 1 ]; then
  as_root=(); [ "$(id -u)" = 0 ] || as_root=(sudo -n)
  echo "== dpkg -i"
  "${as_root[@]}" env DEBIAN_FRONTEND=noninteractive apt-get install -y -qq "$deb" >/dev/null 2>"$work/apt.err" \
    || { cat "$work/apt.err" >&2; fail ".deb does not install"; }
  pkg="$(dpkg-deb -f "$deb" Package)"
  grep -q '^Status: install ok installed' <<<"$(dpkg -s "$pkg")" && pass ".deb is installed as $pkg" || fail ".deb is not installed"
  for p in /usr/bin/pill-desktop /usr/lib/pill/libkrun.so.1 /etc/apparmor.d/pill-vm-krun /usr/share/doc/pill/LICENSE-libkrun; do
    [ -e "$p" ] && pass "installed: $p" || fail "not installed: $p"
  done
  for b in "${sidecars[@]}"; do [ -x "/usr/bin/$b" ] && pass "installed: /usr/bin/$b" || fail "not installed: /usr/bin/$b"; done
  for p in "${cua_progs[@]}"; do [ -x "$p" ] && pass "installed: $p" || fail "not installed: $p"; done
  for p in "${cua_docs[@]}"; do [ -s "$p" ] && pass "installed: $p" || fail "not installed: $p"; done
  libs="$(ldd /usr/bin/pill-desktop 2>&1)" || true
  if grep -q 'not found' <<<"$libs"; then fail "pill-desktop misses a library: $(grep 'not found' <<<"$libs" | tr '\n' ' ')"; else pass "pill-desktop finds every library it links"; fi
  # It starts: a window needs a display, so it runs under a virtual one for
  # a few seconds, and has to be still running then (or end cleanly).
  if command -v xvfb-run >/dev/null 2>&1; then
    launch "the installed pill-desktop" /usr/bin/pill-desktop
    # The AppImage alone, as a person downloads it (no FUSE needed).
    APPIMAGE_EXTRACT_AND_RUN=1 launch "the AppImage" "$appimage"
  else
    echo "skip launch: no xvfb-run"
  fi
  "${as_root[@]}" dpkg -r "$pkg" >/dev/null
  grep -q '^Status: install ok installed' <<<"$(dpkg -s "$pkg" 2>/dev/null)" && fail ".deb is still installed" || pass ".deb removes cleanly"
  [ ! -e /usr/bin/pill-desktop ] && [ ! -e /usr/lib/pill/libkrun.so.1 ] && pass "its files are gone" || fail "files are left after dpkg -r"
  "${as_root[@]}" dpkg -P "$pkg" >/dev/null 2>&1 || true

  echo "== rpm -ivh --root"
  rroot="$work/rpmdb-root"
  mkdir -p "$rroot"
  "${as_root[@]}" rpm --root "$rroot" --initdb
  # --noscripts: the scratch root has no shell to run them; they were
  # checked above.
  if "${as_root[@]}" rpm --root "$rroot" -ivh --nodeps --noscripts "$rpm" >"$work/rpm-install.log" 2>&1; then
    pass ".rpm installs into a scratch root"
    "${as_root[@]}" rpm --root "$rroot" -q "$(rpm -qp --qf '%{NAME}' "$rpm")" && pass ".rpm is in the scratch root's database" || fail ".rpm is not in the database"
    for p in usr/bin/pill-desktop usr/lib/pill/libkrun.so.1 etc/apparmor.d/pill-vm-krun; do
      [ -e "$rroot/$p" ] && pass "rpm installed /$p" || fail "rpm did not install /$p"
    done
    "${as_root[@]}" rpm --root "$rroot" -e --nodeps --noscripts "$(rpm -qp --qf '%{NAME}' "$rpm")" && pass ".rpm erases cleanly" || fail ".rpm does not erase"
    [ ! -e "$rroot/usr/bin/pill-desktop" ] && pass "rpm erased its files" || fail "rpm left its files"
  else
    cat "$work/rpm-install.log" >&2
    fail ".rpm does not install into a scratch root"
  fi
  "${as_root[@]}" rm -rf "$rroot"
fi

if [ "$failed" = 0 ]; then echo "check-linux-packages: ok"; else echo "check-linux-packages: FAILED" >&2; exit 1; fi
