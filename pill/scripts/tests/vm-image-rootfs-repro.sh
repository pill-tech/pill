#!/usr/bin/env bash
# Tests that the guest image's root (pill/crates/node/vm/image/build.sh) is
# the same bytes on two machines, not only twice on one: the parts of build.sh
# where they differed, taken out of it and run here with what differs between
# machines made to differ. The guest agent's cargo runs through one fixed path
# with no path of the machine's in its flags, whatever the checkout, HOME and
# RUSTFLAGS; the link it goes through is shared by builds of one checkout and
# waited for by another's; and rootfs.img does not follow the order a disk
# lists a folder in. Offline, no root and no cargo needed. The guest's cargo and
# its link are skipped off Linux, where build.sh does not run (its stat -c is
# GNU's, and a Mac may have a flock), and what needs flock or mkfs.ext4 where
# there is none, each by name.
#
#   bash pill/scripts/tests/vm-image-rootfs-repro.sh
set -uo pipefail
here="$(cd "$(dirname "$0")/.." && pwd)"
build="$(cd "$here/../crates/node/vm/image" && pwd)/build.sh"
# Fails closed before the trap is set: a failed mktemp would leave tmp empty.
tmp="$(mktemp -d "${TMPDIR:-/tmp}/pill-vm-image-repro-test.XXXXXX")" || exit 1
[ -n "$tmp" ] || exit 1
tmp="$(cd "$tmp" && pwd -P)"
trap 'rm -rf "$tmp"' EXIT
failed=0 passed=0
ok() { passed=$((passed + 1)); echo "ok   $1"; }
bad() { failed=$((failed + 1)); echo "FAIL $1" >&2; }
skip() { echo "skip $1"; }
is() { if [ "$2" = "$3" ]; then ok "$1"; else bad "$1: '$2', not '$3'"; fi; }
await() { # <file>: up to 10 s
  local i=0
  while [ ! -e "$1" ]; do i=$((i + 1)); [ "$i" -lt 100 ] || return 1; sleep 0.1; done
}

if bash -n "$build"; then ok "bash -n build.sh"; else bad "bash -n build.sh"; fi

# ------------------------------------------------- the blocks of build.sh
sed -n '/^# --- guest_src: begin/,/^# --- guest_src: end/p' "$build" >"$tmp/link.sh"
sed -n '/^# No path of this machine in it/,/^release_guest_src$/p' "$build" >"$tmp/guest.sh"
sed -n '/^# The filesystem, made the same way/,/^if grep -v .*ctime.err/p' "$build" >"$tmp/fs.sh"
for want in link.sh:take_guest_src guest.sh:'cargo build' fs.sh:debugfs; do
  if grep -q "${want#*:}" "$tmp/${want%%:*}"; then ok "build.sh has the ${want%%:*} block"; else bad "build.sh has the ${want%%:*} block"; fi
done

if [ "$(uname -s)" != Linux ]; then
  skip "the guest's cargo and its link: not Linux"
elif command -v flock >/dev/null; then
  # ------------------------------------------------------ the guest's cargo
  # Run from two checkouts, with other homes, by a cargo that writes down
  # what it was given.
  mkdir -p "$tmp/bin"
  cat >"$tmp/bin/cargo" <<'CARGO'
#!/bin/sh
{
  echo "args: $*"
  echo "flags: $CARGO_TARGET_X86_64_UNKNOWN_LINUX_MUSL_RUSTFLAGS"
  echo "RUSTFLAGS: ${RUSTFLAGS-unset} ${CARGO_ENCODED_RUSTFLAGS-unset}"
  echo "incremental: $CARGO_INCREMENTAL debug: $CARGO_PROFILE_RELEASE_DEBUG"
} >"$SEEN"
while [ $# -gt 0 ]; do
  if [ "$1" = --manifest-path ]; then cat "$2" >"$SEEN.manifest"; fi
  shift
done
CARGO
  cat >"$tmp/bin/rustc" <<'RUSTC'
#!/bin/sh
case "$*" in
  "--print sysroot") echo "$STUB_SYSROOT" ;;
  -vV) echo "rustc 1.2.3"; [ -z "$STUB_COMMIT" ] || echo "commit-hash: $STUB_COMMIT"; echo "host: x" ;;
  *) echo "stub rustc: $*" >&2; exit 1 ;;
esac
RUSTC
  chmod +x "$tmp/bin/cargo" "$tmp/bin/rustc"
  cat >"$tmp/run-guest.sh" <<'RUN'
set -euo pipefail
. "$T/link.sh"
guest_src="$T/fixed"
node="$1/pill/crates/node" work="$2" target=x86_64-unknown-linux-musl
flags_var=CARGO_TARGET_X86_64_UNKNOWN_LINUX_MUSL_RUSTFLAGS
. "$T/guest.sh"
RUN
  guest() { # <name> <checkout> <cargo home> <rustup home> [<RUSTFLAGS>]
    mkdir -p "$2/pill/crates/node" "$tmp/work-$1"
    echo "manifest of $1" >"$2/pill/crates/node/Cargo.toml"
    env STUB_SYSROOT="${sysroot-$4/toolchains/t/}" STUB_COMMIT="${commit-c0ffee}" \
      T="$tmp" SEEN="$tmp/seen-$1" PATH="$tmp/bin:$PATH" CARGO_HOME="$3" RUSTUP_HOME="$4" RUSTFLAGS="${5:-}" CARGO_ENCODED_RUSTFLAGS="${5:-}" \
      bash "$tmp/run-guest.sh" "$2" "$tmp/work-$1" >"$tmp/guest-$1.log" 2>&1
  }
  if guest a "$tmp/one" "$tmp/home1/.cargo" "$tmp/home1/.rustup"; then ok "the guest block runs"; else bad "the guest block runs: $(cat "$tmp/guest-a.log")"; fi
  if guest b "$tmp/two/deeper" "$tmp/home2/cargo/" "/$tmp/home2/rustup//" "-C link-arg=-fuse-ld=mold"; then ok "it runs from another checkout"; else bad "it runs from another checkout: $(cat "$tmp/guest-b.log")"; fi
  is "each builds its own checkout (a)" "$(cat "$tmp/seen-a.manifest")" "manifest of a"
  is "each builds its own checkout (b)" "$(cat "$tmp/seen-b.manifest")" "manifest of b"
  is "cargo's arguments are the same from both" "$(grep ^args: "$tmp/seen-a")" "$(grep ^args: "$tmp/seen-b")"
  if grep ^args: "$tmp/seen-a" | grep -qF -- "--manifest-path $tmp/fixed/repo/pill/crates/node/Cargo.toml"; then ok "cargo runs through the fixed link"; else bad "cargo runs through the fixed link: $(cat "$tmp/seen-a")"; fi
  is "RUSTFLAGS of the machine are left out" "$(grep ^RUSTFLAGS: "$tmp/seen-b")" "RUSTFLAGS: unset unset"
  is "not incremental, no debug info" "$(grep ^incremental: "$tmp/seen-b")" "incremental: 0 debug: 0"
  maps() { grep ^flags: "$tmp/seen-$1" | tr ' ' '\n' | grep -F "=$2="; }
  is "the checkout is remapped" "$(maps a "$tmp/one")" "--remap-path-prefix=$tmp/one=/build"
  is "the link is remapped to the same" "$(maps a "$tmp/fixed/repo")" "--remap-path-prefix=$tmp/fixed/repo=/build"
  is "Cargo's home is remapped, a trailing / taken off" "$(maps b "$tmp/home2/cargo")" "--remap-path-prefix=$tmp/home2/cargo=/cargo"
  is "rustup's home is remapped, a trailing / taken off" "$(maps b "/$tmp/home2/rustup")" "--remap-path-prefix=/$tmp/home2/rustup=/rustup"
  # rust-src's files, under rustup's home, are named as they are without it.
  is "rust-src is remapped to rustc's own name for it" "$(maps a "$tmp/home1/.rustup/toolchains/t/lib/rustlib/src/rust")" "--remap-path-prefix=$tmp/home1/.rustup/toolchains/t/lib/rustlib/src/rust=/rustc/c0ffee"
  is "its map is the last, after rustup's" "$(grep ^flags: "$tmp/seen-a" | tr ' ' '\n' | sed -n 's/^--remap-path-prefix=.*=//p' | tail -2 | tr '\n' ' ')" "/rustup /rustc/c0ffee "
  refused() { # <name> <what>: the guest block stopped, said why, and built nothing
    if [ ! -e "$tmp/seen-$1" ] && grep -q "rustc does not say its sysroot" "$tmp/guest-$1.log"; then ok "$2 stops the build"; else bad "$2 stops the build: $(cat "$tmp/guest-$1.log")"; fi
  }
  if sysroot="" guest c "$tmp/three" "$tmp/h/.cargo" "$tmp/h/.rustup"; then bad "no sysroot exits non-zero"; else refused c "no sysroot"; fi
  if commit="" guest d "$tmp/three" "$tmp/h/.cargo" "$tmp/h/.rustup"; then bad "no commit-hash exits non-zero"; else refused d "no commit-hash"; fi
  # With each side's own paths taken out, nothing of the machine is left.
  right() { grep ^flags: "$tmp/seen-$1" | tr ' ' '\n' | sed 's/^--remap-path-prefix=.*=/map=/'; }
  is "what the paths are named is the same from both" "$(right a)" "$(right b)"
  if [ ! -e "$tmp/fixed" ]; then ok "the link is taken away"; else bad "the link is taken away"; fi

  # ----------------------------------------------------- the link's sharing
  . "$tmp/link.sh"
  guest_src="$tmp/shared"
  hold() { # <name> <repo>: takes the link, holds it until <name>.go is there
    (
      take_guest_src "$2" 2>"$tmp/$1.err" || { : >"$tmp/$1.refused"; exit 1; }
      readlink "$guest_src/repo" >"$tmp/$1.tmp"; mv "$tmp/$1.tmp" "$tmp/$1.has"
      await "$tmp/$1.go"
      readlink "$guest_src/repo" >"$tmp/$1.still"
      release_guest_src
    ) &
  }
  mkdir -p "$tmp/r1" "$tmp/r2"
  hold p "$tmp/r1"; await "$tmp/p.has"
  hold q "$tmp/r1"
  # p holds the link until p.go: q took it beside p, not after it.
  if await "$tmp/q.has" && [ ! -e "$tmp/p.still" ]; then ok "two builds of one checkout run at once"; else bad "two builds of one checkout run at once"; fi
  hold s "$tmp/r2"; sleep 0.5
  if [ ! -e "$tmp/s.has" ]; then ok "another checkout's build waits"; else bad "another checkout's build waits"; fi
  is "and says so, once" "$(cat "$tmp/s.err")" "build.sh: waiting for the guest agent's build from $tmp/r1 to end"
  is "a build that need not wait says nothing" "$(cat "$tmp/p.err" "$tmp/q.err")" ""
  : >"$tmp/p.go"; await "$tmp/p.still"; sleep 0.5
  is "one build's end leaves the link to the other" "$(readlink "$guest_src/repo")" "$tmp/r1"
  if [ ! -e "$tmp/s.has" ]; then ok "it waits for the last of them"; else bad "it waits for the last of them"; fi
  : >"$tmp/q.go"
  if await "$tmp/s.has"; then is "then it has the link to its own" "$(cat "$tmp/s.has")" "$tmp/r2"; else bad "then it has the link to its own"; fi
  is "the link did not move under a build" "$(cat "$tmp/p.still" "$tmp/q.still")" "$tmp/r1
$tmp/r1"
  : >"$tmp/s.go"; wait
  if [ ! -e "$guest_src" ]; then ok "the last one takes it away"; else bad "the last one takes it away"; fi
  # A build killed with the link made: no lock is left, only the link.
  mkdir "$guest_src"; ln -s "$tmp/gone" "$guest_src/repo"
  hold k "$tmp/r1"
  if await "$tmp/k.has"; then is "a dead build's link is taken over" "$(cat "$tmp/k.has")" "$tmp/r1"; else bad "a dead build's link is taken over"; fi
  : >"$tmp/k.go"; wait
  # The folder taken away by another build's end, just as this one made it.
  (
    mkdir() { command mkdir "$@" && { [ -e "$tmp/raced" ] || { : >"$tmp/raced"; rmdir "$guest_src"; }; }; }
    take_guest_src "$tmp/r1" && release_guest_src
  ) >"$tmp/race.log" 2>&1
  is "a folder gone as it is taken is made again" "$? $(cat "$tmp/race.log")" "0 "
  mkdir "$tmp/theirs"; ln -s "$tmp/theirs" "$guest_src"
  hold l "$tmp/r1"
  if await "$tmp/l.refused" && grep -q "remove it" "$tmp/l.err"; then ok "a link in the folder's place is refused"; else bad "a link in the folder's place is refused"; fi
  wait; rm "$guest_src"
else
  skip "the guest's cargo and its link: no flock"
fi

# ---------------------------------------------------------- the filesystem
if command -v mkfs.ext4 >/dev/null && command -v debugfs >/dev/null; then
  root="$tmp/root"; i=0
  while [ "$i" -lt 400 ]; do
    mkdir -p "$root/d$((i % 40))"; echo "$i" >"$root/d$((i % 40))/f$i"; i=$((i + 1))
  done
  # A disk's order: what find lists, in another order for each machine.
  image() { # <name> <order command...>
    local name="$1"; shift
    mkdir -p "$tmp/fs-$name"
    (
      set -euo pipefail
      # shellcheck disable=SC2034 # fs.sh, sourced below, uses them
      SOURCE_DATE_EPOCH=1700000000 sudo="" out="$tmp/fs-$name" work="$tmp/fs-$name" size_mb=64
      find() { command find "$@" | "${order[@]}"; }
      order=("$@")
      command find "$root" -exec touch -h -d "@$SOURCE_DATE_EPOCH" {} +
      . "$tmp/fs.sh"
    ) >"$tmp/fs-$name.log" 2>&1 || { bad "the filesystem block runs ($name): $(cat "$tmp/fs-$name.log")"; return; }
    cksum <"$tmp/fs-$name/rootfs.img"
  }
  forward="$(image forward sort)"
  is "rootfs.img is the same, listed backwards" "$(image backward sort -r)" "$forward"
  is "rootfs.img is the same, listed by another key" "$(image other sort -k1.4)" "$forward"
  is "every ctime is the commit's" "$(debugfs -R 'stat /d7/f7' "$tmp/fs-forward/rootfs.img" 2>/dev/null | sed -n 's/^ *ctime: \(0x[0-9a-f]*\).*/\1/p')" "0x6553f100"
else
  skip "the filesystem's bytes: no mkfs.ext4 and debugfs"
fi

echo "$passed passed, $failed failed"
[ "$failed" = 0 ]
