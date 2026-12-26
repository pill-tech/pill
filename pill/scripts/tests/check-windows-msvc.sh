#!/usr/bin/env bash
# Tests of scripts/ci/check-windows-msvc.sh's setup, in a repository of
# stand-ins (its own setup-rust.sh and apt-install.sh, but no real curl,
# rustup, cargo, clang or dpkg): on a box with a standalone Rust and no
# rustup (a Home Sandbox Heavy VM) it installs rustup and the pinned
# toolchain, whole (rust-toolchain.toml's components, the Windows target),
# and every cargo and rustc after is that one, never the box's own, from any
# folder and wherever PATH has rustup's; a second run and a box with rustup
# take the short way; the homes used are ones it can write, on every run;
# with no toolchain named it stops (exit 2) before fetching anything;
# --no-setup installs nothing, and finds what an earlier run installed;
# what setup says goes to stderr; and a run that changes a tracked file
# fails. Run it as root and as another user: only the second can have a home
# it cannot write. Offline. Needs bash 4 or newer, as the
# script does.
#
#   bash pill/scripts/tests/check-windows-msvc.sh
set -uo pipefail
unset BASH_ENV
if [ "${BASH_VERSINFO[0]}" -lt 4 ]; then
  echo "skip check-windows-msvc.sh (bash $BASH_VERSION; it needs 4 or newer, and never runs on a Mac)"
  exit 0
fi
here="$(cd "$(dirname "$0")/.." && pwd)"
script="$here/ci/check-windows-msvc.sh"
# Each step fails closed before the trap is set (setup-rust.sh's test says why).
tmp="$(mktemp -d "${TMPDIR:-/tmp}/pill-check-windows-test.XXXXXX")" || exit 1
[ -n "$tmp" ] || exit 1
tmp="$(cd "$tmp" && pwd -P)" || exit 1
[ -n "$tmp" ] || exit 1
trap 'chmod -R u+w "$tmp" 2>/dev/null; rm -rf "$tmp"' EXIT
failed=0 passed=0
ok() { passed=$((passed + 1)); echo "ok   $1"; }
bad() { failed=$((failed + 1)); echo "FAIL $1" >&2; }
has() { # <name> <file> <fixed string>
  if grep -qF -- "$3" "$2" 2>/dev/null; then ok "$1"; else bad "$1: '$3' not in $(basename "$2"): $(cat "$2" 2>/dev/null)"; fi
}
hasnt() { # <name> <file> <fixed string>
  if grep -qF -- "$3" "$2" 2>/dev/null; then bad "$1: '$3' in $(basename "$2"): $(cat "$2")"; else ok "$1"; fi
}
exits() { # <name> <code>: of the last run
  if [ "$got" = "$2" ]; then ok "$1"; else bad "$1: exit $got, not $2: $(cat "$tmp/$c/err")"; fi
}
exe() { cat >"$1"; chmod +x "$1"; } # <path>, its text on stdin

pin() { sed -n "s/^$1=//p" "$script"; }
target="$(pin TARGET)"

# What rustup-init puts in $CARGO_HOME/bin: a rustup that logs its arguments
# and keeps its toolchains as folders of $RUSTUP_HOME, named with the host
# as rustup's are (its target and
# component adds work only from the repository, whose rust-toolchain.toml
# names the toolchain they are for), and a cargo and rustc
# that run only under a toolchain that is installed, named by
# RUSTUP_TOOLCHAIN or the rust-toolchain.toml above the folder they run in.
# rustup's own fall back to its default; these fail, so a call that would
# leave the toolchain to the default is caught.
kit="$tmp/kit"
mkdir -p "$kit"
exe "$kit/rustup" <<'EOS'
#!/bin/sh
: "${RUSTUP_HOME:=$HOME/.rustup}" "${CARGO_HOME:=$HOME/.cargo}"
echo "rustup $*" >>"$BOX/log"
[ "$1 $2" != "show home" ] || { echo "$RUSTUP_HOME"; exit 0; }
echo "RUSTUP_HOME=$RUSTUP_HOME CARGO_HOME=$CARGO_HOME" >>"$BOX/rustup.env"
echo "rustup talks on stdout"
case "$1 $2" in
  "toolchain install") mkdir -p "$RUSTUP_HOME/toolchains/$3-x86_64-unknown-linux-gnu" ;;
  "target add" | "component add")
    [ "$PWD" = "$REPO" ] || { echo "rustup $1 $2 outside the repository, in $PWD" | tee -a "$BOX/log" >&2; exit 1; }
    [ -d "$RUSTUP_HOME/toolchains/1.2.3-x86_64-unknown-linux-gnu" ] || { echo "error: toolchain '1.2.3' is not installed in $RUSTUP_HOME" >&2; exit 1; } ;;
esac
EOS
exe "$kit/proxy" <<'EOS'
#!/bin/sh
me="${0##*/}"
: "${CARGO_HOME:=$HOME/.cargo}"
t="${RUSTUP_TOOLCHAIN:-}"
d="$PWD"
while [ -z "$t" ]; do
  if [ -f "$d/rust-toolchain.toml" ]; then t="$(sed -n "s/^channel = [\"']\([^\"']*\).*/\1/p" "$d/rust-toolchain.toml")"; break; fi
  [ -n "$d" ] || break
  d="${d%/*}"
done
if [ -z "$t" ] || [ ! -d "${RUSTUP_HOME:-$HOME/.rustup}/toolchains/$t-x86_64-unknown-linux-gnu" ]; then
  echo "managed $me with no toolchain ('$t') in $PWD: $*" >>"$BOX/log"
  [ "${RUSTUP_AUTO_INSTALL:-1}" = 0 ] || echo "rustup would install '$t' by itself" >>"$BOX/log"
  echo "error: rustup could not choose a version of $me to run" >&2
  exit 1
fi
echo "managed $me $t: $*" >>"$BOX/log"
bin="${0%/*}"
case "$me $*" in
  "rustc --version" | "cargo --version") echo "$me $t (managed)" ;;
  "cargo xwin --version")
    # As cargo looks: along PATH, after $CARGO_HOME/bin if PATH lacks it.
    p="$PATH"
    case ":$p:" in *:"$CARGO_HOME/bin":*) ;; *) p="$CARGO_HOME/bin:$p" ;; esac
    IFS=:
    for d in $p; do [ ! -f "$d/cargo-xwin" ] || { cat "$d/cargo-xwin"; exit; }; done
    exit 101 ;;
  "cargo install cargo-xwin --version ="*) v="${4#=}"; mkdir -p "$CARGO_HOME/bin" && echo "cargo-xwin $v" >"$CARGO_HOME/bin/cargo-xwin" ;;
  "cargo xwin check "* | "cargo xwin clippy "*)
    echo "clang is $(command -v clang), CARGO_HOME $CARGO_HOME, auto-install ${RUSTUP_AUTO_INSTALL:-on}" >>"$BOX/log"
    mkdir -p "$XWIN_CACHE_DIR/xwin"
    printf 'Microsoft.VC.%s.CRT.x64.Desktop\nWin11SDK_%s_headers\n' "$XWIN_CRT_VERSION" "$XWIN_SDK_VERSION" >"$XWIN_CACHE_DIR/xwin/DONE"
    [ -z "${DIRTY:-}" ] || echo changed >>"$DIRTY" ;;
  *) exit 101 ;;
esac
EOS

# A box: PATH is its bin/ alone, so no rustup or cargo of the host's is found.
box() { # <case>
  c="$1"
  root="$tmp/$c/repo"
  local b="$tmp/$c/bin" t
  mkdir -p "$b" "$tmp/$c/home" "$tmp/$c/llvm" "$root/pill/scripts/ci" "$root/pill/crates/node" "$root/pill/desktop/scripts"
  for t in bash sh env dirname mkdir sed head awk cut grep cat cp ln chmod mktemp rm diff git tee uname sha256sum; do ln -s "$(command -v "$t")" "$b/$t"; done
  cp "$here/ci/check-windows-msvc.sh" "$here/ci/apt-install.sh" "$root/pill/scripts/ci/"
  # setup-rust.sh pins the real rustup-init: here, the stand-in's own sum.
  sed "s/sum=[0-9a-f]\{64\}/sum=$(sha256sum "$kit/init" | cut -d' ' -f1)/" "$here/ci/setup-rust.sh" >"$root/pill/scripts/ci/setup-rust.sh"
  : >"$root/Cargo.toml"; : >"$root/pill/Cargo.toml"; : >"$root/pill/desktop/Cargo.toml"
  printf '[toolchain]\n# The pin.\nchannel = "1.2.3"\ncomponents = ["rustfmt", "clippy"]\n' >"$root/rust-toolchain.toml"
  printf '#!/bin/sh\nexit 0\n' | exe "$root/pill/desktop/scripts/placeholders.sh"
  printf '#!/bin/sh\n[ "$1" = -dumpversion ] && echo 19.1.1 || echo "clang 19.1.1"\n' | exe "$tmp/$c/llvm/clang"
  # Every package is there: apt-install.sh asks, and installs nothing.
  printf '#!/bin/sh\necho "dpkg-query $*" >>"$BOX/log"\necho "install ok installed"\n' | exe "$b/dpkg-query"
  # The box's own Rust, with no cargo-xwin.
  for t in cargo rustc; do
    printf '#!/bin/sh\necho "standalone %s: $*" >>"$BOX/log"\nexit 101\n' "$t" | exe "$b/$t"
  done
  # Gives rustup's pinned rustup-init, and nothing else.
  exe "$b/curl" <<'EOS'
#!/bin/sh
echo "curl $*" >>"$BOX/log"
case " $* " in *" https://static.rust-lang.org/rustup/archive/"*"/rustup-init "*) ;; *) exit 22 ;; esac
while [ "$#" -gt 0 ]; do [ "$1" != -o ] || { cp "$KIT/init" "$2"; exit; }; shift; done
exit 2
EOS
  (cd "$root" && git init -q . && git add -A) || bad "$c: no repository"
}
exe "$kit/init" <<'EOS'
#!/bin/sh
echo "rustup-init $*" >>"$BOX/log"
echo "rustup-init talks on stdout"
mkdir -p "$CARGO_HOME/bin"
cp "$KIT/rustup" "$CARGO_HOME/bin/rustup"
cp "$KIT/proxy" "$CARGO_HOME/bin/cargo"
cp "$KIT/proxy" "$CARGO_HOME/bin/rustc"
# As rustup's own: nothing when PATH has the folder already, last or first.
printf 'case ":${PATH}:" in *:"%s":*) ;; *) export PATH="%s:$PATH" ;; esac\n' "$CARGO_HOME/bin" "$CARGO_HOME/bin" >"$CARGO_HOME/env"
EOS
cd_to=
run() { # [NAME=value]... -- [args]...: from $cd_to, else the repository
  local vars=()
  while [ "$1" != -- ]; do vars+=("$1"); shift; done
  shift
  : >"$tmp/$c/log"; : >"$tmp/$c/rustup.env"
  got=0
  (cd "${cd_to:-$root}" && env -i PATH="$tmp/$c/bin" HOME="$tmp/$c/home" BOX="$tmp/$c" REPO="$root" KIT="$kit" PILL_LLVM_BIN="$tmp/$c/llvm" \
    ${vars[@]+"${vars[@]}"} bash "$root/pill/scripts/ci/check-windows-msvc.sh" "$@") >"$tmp/$c/out" 2>"$tmp/$c/err" || got=$?
}
rustup_dir() { # [cargo home's bin] [rustup home]: a rustup there, else on PATH, its toolchain in place
  local b="${1:-$tmp/$c/bin}" h="${2:-$tmp/$c/home/.rustup}"
  mkdir -p "$b" "$h/toolchains/1.2.3-x86_64-unknown-linux-gnu"
  cp "$kit/rustup" "$b/rustup"
  cp "$kit/proxy" "$b/cargo"
  cp "$kit/proxy" "$b/rustc"
}
quiet() { # <name>: setup's own words, and its tools', are on stderr alone
  has "$1: setup is heard on stderr" "$tmp/$c/err" "talks on stdout"
  hasnt "$1: and not on stdout" "$tmp/$c/out" "talks on stdout"
  case "$(head -n 1 "$tmp/$c/out")" in
    "== rustc "*) ok "$1: stdout starts with the check itself" ;;
    *) bad "$1: stdout starts with: $(head -n 1 "$tmp/$c/out")" ;;
  esac
}
installs_nothing() { # <name>
  local w
  for w in curl "toolchain install" "target add" "component add" dpkg-query "cargo-xwin --version =" "by itself"; do
    hasnt "$1: no $w" "$tmp/$c/log" "$w"
  done
}

# 1. No rustup, a standalone Rust first on PATH.
box bootstrap
run -- --clippy
log="$tmp/$c/log"
exits "no rustup: green" 0
has "no rustup: says it is green" "$tmp/$c/out" "green for $target"
has "no rustup: rustup is fetched" "$log" "https://static.rust-lang.org/rustup/archive/"
has "no rustup: the pin, whole, with the Windows target" "$log" \
  "rustup toolchain install 1.2.3 --profile minimal --no-self-update --component rustfmt --component clippy --target $target"
has "no rustup: into \$HOME's homes" "$tmp/$c/rustup.env" "RUSTUP_HOME=$tmp/$c/home/.rustup CARGO_HOME=$tmp/$c/home/.cargo"
hasnt "no rustup: the box's own cargo and rustc are never run" "$log" "standalone"
hasnt "no rustup: no cargo or rustc runs without a toolchain" "$log" "no toolchain"
has "no rustup: the rustc it reports is rustup's" "$tmp/$c/out" "== rustc 1.2.3 (managed)"
has "no rustup: cargo-xwin is installed by rustup's cargo" "$log" "managed cargo 1.2.3: install cargo-xwin --version =$(pin CARGO_XWIN_VERSION) --locked --force"
has "no rustup: it checks" "$log" "managed cargo 1.2.3: xwin check --locked --target $target"
has "no rustup: --clippy lints" "$log" "managed cargo 1.2.3: xwin clippy --locked --target $target"
has "no rustup: apt-install.sh is asked for Clang 19" "$log" "clang-19"
quiet "no rustup"
has "no rustup: rustup-init is heard on stderr" "$tmp/$c/err" "rustup-init talks on stdout"

# 2. The same box again: rustup is there now, by ~/.cargo/env.
run -- --clippy
exits "a second run: green" 0
hasnt "a second run: fetches nothing" "$log" "curl"
has "a second run: the short way" "$log" "rustup target add $target"
hasnt "a second run: cargo-xwin is kept" "$log" "install cargo-xwin"
hasnt "a second run: the box's own cargo and rustc are never run" "$log" "standalone"
quiet "a second run"

# 2a. --no-setup there, ~/.cargo/env not sourced by the caller.
run -- --no-setup --clippy
exits "--no-setup after a setup: green" 0
has "--no-setup after a setup: rustup's cargo checks" "$log" "managed cargo 1.2.3: xwin check --locked --target $target"
hasnt "--no-setup after a setup: the box's own cargo and rustc are never run" "$log" "standalone"
installs_nothing "--no-setup after a setup"
# CARGO_HOME now another folder: ~/.cargo/env still leads to rustup.
run CARGO_HOME="$tmp/$c/other" -- --no-setup
exits "--no-setup, rustup known by ~/.cargo/env alone: green" 0
hasnt "--no-setup, rustup known by ~/.cargo/env alone: the box's own cargo is never run" "$log" "standalone"

# 2b. ~/.cargo/bin on PATH already, but after the box's own cargo, where
# rustup's env file leaves it.
for how in "" --no-setup; do
  run PATH="$tmp/$c/bin:$tmp/$c/home/.cargo/bin" -- $how
  exits "~/.cargo/bin last on PATH${how:+, $how}: green" 0
  has "~/.cargo/bin last on PATH${how:+, $how}: rustup's cargo checks" "$log" "managed cargo 1.2.3: xwin check"
  hasnt "~/.cargo/bin last on PATH${how:+, $how}: the box's own cargo and rustc are never run" "$log" "standalone"
done

# 3. From another folder, with no --clippy: still whole, still found.
box elsewhere
cd_to="$tmp/$c/home"; run --; cd_to=
log="$tmp/$c/log"
exits "from another folder: green" 0
hasnt "from another folder: no cargo or rustc runs without a toolchain" "$log" "no toolchain"
has "with no --clippy: rust-toolchain.toml's components all the same" "$log" "--component rustfmt --component clippy"
hasnt "with no --clippy: no lint" "$log" "xwin clippy"

# 4. RUSTUP_TOOLCHAIN and homes given: those, not the file's or $HOME's.
box given
run RUSTUP_TOOLCHAIN=1.9.9 RUSTUP_HOME="$tmp/$c/sys/rustup" CARGO_HOME="$tmp/$c/sys/cargo" --
log="$tmp/$c/log"
exits "RUSTUP_TOOLCHAIN and homes given: green" 0
has "RUSTUP_TOOLCHAIN is the toolchain installed" "$log" "rustup toolchain install 1.9.9 "
has "the given homes are used" "$tmp/$c/rustup.env" "RUSTUP_HOME=$tmp/$c/sys/rustup CARGO_HOME=$tmp/$c/sys/cargo"
hasnt "the given homes: the box's own cargo is never run" "$log" "standalone"
if [ -e "$tmp/$c/home/.cargo" ] || [ -e "$tmp/$c/home/.rustup" ]; then bad "homes were made in \$HOME too"; else ok "no homes are made in \$HOME"; fi
hasnt "RUSTUP_TOOLCHAIN overrides the whole file, its components too" "$log" "--component"
run RUSTUP_TOOLCHAIN=1.9.9 RUSTUP_HOME="$tmp/$c/sys/rustup" CARGO_HOME="$tmp/$c/sys/cargo" -- --no-setup
exits "given homes, again with --no-setup: green" 0
hasnt "given homes, again with --no-setup: the box's own cargo is never run" "$log" "standalone"
installs_nothing "given homes, again with --no-setup"

# 5. Homes it cannot write: $HOME's instead. (root writes anything.)
if [ "$(id -u)" = 0 ]; then
  echo "skip unwritable homes (running as root)"
else
  box unwritable
  mkdir -p "$tmp/$c/sys/rustup" "$tmp/$c/sys/cargo"
  chmod 555 "$tmp/$c/sys/rustup" "$tmp/$c/sys/cargo"
  run RUSTUP_HOME="$tmp/$c/sys/rustup" CARGO_HOME="$tmp/$c/sys/cargo" --
  exits "homes it cannot write: green" 0
  has "homes it cannot write: \$HOME's instead" "$tmp/$c/rustup.env" "RUSTUP_HOME=$tmp/$c/home/.rustup CARGO_HOME=$tmp/$c/home/.cargo"
  hasnt "homes it cannot write: the box's own cargo is never run" "$tmp/$c/log" "standalone"
  # The same user again, its environment still naming those homes.
  log="$tmp/$c/log"
  run RUSTUP_HOME="$tmp/$c/sys/rustup" CARGO_HOME="$tmp/$c/sys/cargo" -- --clippy
  exits "homes it cannot write, again: green" 0
  hasnt "homes it cannot write, again: fetches nothing" "$log" "curl"
  has "homes it cannot write, again: the short way" "$log" "rustup target add $target"
  has "homes it cannot write, again: \$HOME's still" "$tmp/$c/rustup.env" "RUSTUP_HOME=$tmp/$c/home/.rustup CARGO_HOME=$tmp/$c/home/.cargo"
  hasnt "homes it cannot write, again: never the unwritable ones" "$tmp/$c/rustup.env" "$tmp/$c/sys/"
  hasnt "homes it cannot write, again: the box's own cargo is never run" "$log" "standalone"
  run RUSTUP_HOME="$tmp/$c/sys/rustup" CARGO_HOME="$tmp/$c/sys/cargo" -- --no-setup
  exits "homes it cannot write, then --no-setup: green" 0
  hasnt "homes it cannot write, then --no-setup: the box's own cargo is never run" "$log" "standalone"
  has "homes it cannot write, then --no-setup: \$HOME's still" "$log" "CARGO_HOME $tmp/$c/home/.cargo"
  installs_nothing "homes it cannot write, then --no-setup"

  # A system rustup, whole, in homes this user can only read.
  box system
  log="$tmp/$c/log"
  rustup_dir "$tmp/$c/sys/cargo/bin" "$tmp/$c/sys/rustup"
  echo "cargo-xwin $(pin CARGO_XWIN_VERSION)" >"$tmp/$c/sys/cargo/bin/cargo-xwin"
  chmod -R a-w "$tmp/$c/sys"
  sys=(PATH="$tmp/$c/bin:$tmp/$c/sys/cargo/bin" RUSTUP_HOME="$tmp/$c/sys/rustup" CARGO_HOME="$tmp/$c/sys/cargo")
  run "${sys[@]}" -- --no-setup
  exits "a system rustup it can only read, --no-setup: green, as it is" 0
  has "a system rustup it can only read, --no-setup: its cargo home, with none in \$HOME" "$log" "CARGO_HOME $tmp/$c/sys/cargo"
  installs_nothing "a system rustup it can only read, --no-setup"
  if [ -e "$tmp/$c/home/.cargo" ] || [ -e "$tmp/$c/home/.rustup" ]; then bad "a system rustup, --no-setup: made a home"; else ok "a system rustup, --no-setup: makes no home"; fi
  run "${sys[@]}" --
  exits "a system rustup it can only read: green" 0
  hasnt "a system rustup it can only read: rustup itself is not fetched" "$log" "curl"
  has "a system rustup it can only read: the pin goes into \$HOME's" "$log" "rustup toolchain install 1.2.3 "
  hasnt "a system rustup it can only read: nothing is written there" "$tmp/$c/rustup.env" "$tmp/$c/sys/"
  hasnt "a system rustup it can only read: the box's own cargo is never run" "$log" "standalone"
fi

# 6. rustup on PATH: the target and clippy added, no bootstrap.
box fast; rustup_dir
run -- --clippy
log="$tmp/$c/log"
exits "rustup there: green" 0
has "rustup there: adds the target" "$log" "rustup target add $target"
has "rustup there: adds clippy" "$log" "rustup component add clippy"
hasnt "rustup there: installs no toolchain" "$log" "toolchain install"
hasnt "rustup there: fetches nothing" "$log" "curl"
quiet "rustup there"
cd_to="$tmp/$c/home"; run -- --clippy; cd_to=
exits "rustup there, from another folder: green" 0
hasnt "rustup there, from another folder: adds to the repository's toolchain" "$log" "outside the repository"
box fast-plain; rustup_dir
run --
exits "rustup there, no --clippy: green" 0
hasnt "rustup there, no --clippy: adds no clippy" "$tmp/$c/log" "component add"
# Without the pin: installed with that rustup, whole.
box fast-nopin; rustup_dir
rmdir "$tmp/$c/home/.rustup/toolchains/1.2.3-x86_64-unknown-linux-gnu"
run -- --no-setup
exits "rustup without the pin, --no-setup: exit 2" 2
has "rustup without the pin, --no-setup: says which toolchain" "$tmp/$c/err" "rustup has no Rust toolchain 1.2.3 in $tmp/$c/home/.rustup (run without --no-setup)"
hasnt "rustup without the pin, --no-setup: no cargo or rustc runs" "$tmp/$c/log" "managed"
installs_nothing "rustup without the pin, --no-setup"
run --
exits "rustup without the pin: green" 0
hasnt "rustup without the pin: rustup is not fetched" "$tmp/$c/log" "curl"
has "rustup without the pin: installs it, whole" "$tmp/$c/log" "--component rustfmt --component clippy --target $target"
# In a folder with a clang of its own (a distribution's /usr/bin), after the
# box's own cargo: rustup's cargo and Clang 19, both.
box distro; rustup_dir "$tmp/distro/usr"
printf '#!/bin/sh\necho 14.0.0\n' | exe "$tmp/$c/usr/clang"
run PATH="$tmp/$c/bin:$tmp/$c/usr" --
exits "rustup beside another clang: green" 0
hasnt "rustup beside another clang: the box's own cargo is never run" "$tmp/$c/log" "standalone"
has "rustup beside another clang: Clang 19 is still first" "$tmp/$c/log" "clang is $tmp/$c/llvm/clang"

# A path toolchain is in no home, and no reason to stop.
box path-toolchain; rustup_dir
mkdir "$tmp/$c/own"
run RUSTUP_TOOLCHAIN="$tmp/$c/own" -- --no-setup
hasnt "a path toolchain, --no-setup: not called missing" "$tmp/$c/err" "rustup has no Rust toolchain"
run RUSTUP_TOOLCHAIN="$tmp/$c/gone" -- --no-setup
has "a path toolchain that is not there, --no-setup: says so" "$tmp/$c/err" "rustup has no Rust toolchain $tmp/$c/gone"

# 6a. Heavy's own rustup: a wrapper, cargo and rustc links to it, that names
# the image's rustup home when RUSTUP_HOME is unset; cargo-xwin beside it.
wrapped() { # <case> <cargo-xwin beside it>
  local t
  box "$1"
  log="$tmp/$c/log"
  rustup_dir "$tmp/$c/image/cargo/bin" "$tmp/$c/image/rustup"
  rm "$tmp/$c/bin/cargo" "$tmp/$c/bin/rustc"
  printf '#!/bin/sh\nexport RUSTUP_HOME="${RUSTUP_HOME:-%s}"\nexec "%s/${0##*/}" "$@"\n' "$tmp/$c/image/rustup" "$tmp/$c/image/cargo/bin" | exe "$tmp/$c/bin/rustup"
  for t in cargo rustc; do ln -s rustup "$tmp/$c/bin/$t"; done
  echo "cargo-xwin $2" >"$tmp/$c/bin/cargo-xwin"
}
wrapped wrapper "$(pin CARGO_XWIN_VERSION)"
run -- --no-setup
exits "a wrapper with its own home, --no-setup: green" 0
installs_nothing "a wrapper with its own home, --no-setup"
has "a wrapper with its own home, --no-setup: rustup is told to install nothing" "$log" "auto-install 0"
run -- --clippy
exits "a wrapper with its own home: green" 0
has "a wrapper with its own home: adds the target there" "$tmp/$c/rustup.env" "RUSTUP_HOME=$tmp/$c/image/rustup "
hasnt "a wrapper with its own home: installs no second toolchain" "$log" "toolchain install"
if [ -e "$tmp/$c/home/.rustup" ]; then bad "a wrapper with its own home: a rustup home was made in \$HOME"; else ok "a wrapper with its own home: no rustup home is made in \$HOME"; fi
if [ "$(id -u)" != 0 ]; then
  chmod -R a-w "$tmp/$c/image"
  run -- --no-setup
  exits "a wrapper with a home it can only read, --no-setup: green" 0
  installs_nothing "a wrapper with a home it can only read, --no-setup"
fi
# An older cargo-xwin beside it: the one installed in ~/.cargo/bin is found,
# with that folder ahead on PATH, and with the pin itself to install.
wrapped older 0.0.1
run PATH="$tmp/$c/home/.cargo/bin:$tmp/$c/bin" --
exits "an older cargo-xwin beside rustup: green" 0
has "an older cargo-xwin beside rustup: the pinned one is installed" "$log" "install cargo-xwin"
run PATH="$tmp/$c/home/.cargo/bin:$tmp/$c/bin" -- --no-setup
exits "an older cargo-xwin beside rustup, then --no-setup: green" 0
wrapped older-nopin 0.0.1
rmdir "$tmp/$c/image/rustup/toolchains/1.2.3-x86_64-unknown-linux-gnu"
run --
exits "an older cargo-xwin beside rustup, and no pin: green" 0

# 6b. The components are the file's, however it is written, and clippy once.
components() { # <name> <components in the install, in order> <file, for printf> [args]...
  box "components-$1"
  printf "$3" >"$root/rust-toolchain.toml"
  local want="rustup toolchain install 1.2.3 --profile minimal --no-self-update" w
  for w in $2; do want="$want --component $w"; done
  w="$1"; shift 3
  run -- "$@"
  exits "components, $w: green" 0
  if grep -qxF -- "$want --target $target" "$tmp/$c/log"; then ok "components, $w"; else bad "components, $w: no '$want --target $target' in: $(cat "$tmp/$c/log")"; fi
}
components extra "rustfmt clippy rust-src llvm-tools" '[toolchain]\nchannel = "1.2.3"\ncomponents = ["rustfmt", "clippy", "rust-src", "llvm-tools"]\n'
components once "clippy rustfmt" '[toolchain]\nchannel = "1.2.3"\ncomponents = ["clippy", "rustfmt", "clippy"]\n' --clippy
components omitted "rustfmt clippy" '[toolchain]\nchannel = "1.2.3"\ncomponents = ["rustfmt"]\n' --clippy
components no-clippy "rustfmt" '[toolchain]\nchannel = "1.2.3"\ncomponents = ["rustfmt"]\n'
components none "" '[toolchain]\nchannel = "1.2.3"\n'
components none-clippy "clippy" '[toolchain]\nchannel = "1.2.3"\ncomponents = []\n' --clippy
components crlf "rustfmt rust-src" "[toolchain]\\r\\nchannel = '1.2.3' # pin\\r\\ncomponents = ['rustfmt','rust-src'] # not ['clippy']\\r\\n"
components lines "rustfmt rust-src" '[toolchain]\nchannel = "1.2.3"\n# components = ["miri"]\ncomponents = [\n  "rustfmt", # ] kept\n  # "clippy",\n  "rust-src",\n]\ntargets = ["wasm32-unknown-unknown"]\n'
components lines-crlf "rustfmt rust-src" '[toolchain]\r\nchannel = "1.2.3"\r\ncomponents = [\r\n  "rustfmt",\r\n  "rust-src"\r\n]\r\n'
box components-bad
printf '[toolchain]\nchannel = "1.2.3"\ncomponents = ["rust;fmt"]\n' >"$root/rust-toolchain.toml"
run --
exits "a component that is no name: exit 2" 2
has "a component that is no name: says so" "$tmp/$c/err" "refusing component name 'rust;fmt'"
hasnt "a component that is no name: fetches nothing" "$tmp/$c/log" "curl"

# 7. No rustup and no toolchain named: stops before it fetches anything.
for how in missing unpinned; do
  box "nopin-$how"
  if [ "$how" = missing ]; then rm "$root/rust-toolchain.toml"; else printf '[toolchain]\n' >"$root/rust-toolchain.toml"; fi
  run --
  exits "toolchain $how: exit 2" 2
  has "toolchain $how: says so" "$tmp/$c/err" "no RUSTUP_TOOLCHAIN or channel in $root/rust-toolchain.toml"
  hasnt "toolchain $how: fetches nothing" "$tmp/$c/log" "curl"
done

# 8. rustup does not install: the run ends there.
box nonet
printf '#!/bin/sh\nexit 6\n' | exe "$tmp/$c/bin/curl"
run --
if [ "$got" != 0 ]; then ok "rustup cannot be fetched: fails"; else bad "rustup cannot be fetched: exit 0"; fi
hasnt "rustup cannot be fetched: checks nothing" "$tmp/$c/log" "xwin"

# 9. --no-setup: what is there, or exit 2.
box nosetup
run -- --no-setup
exits "--no-setup with no cargo-xwin: exit 2" 2
has "--no-setup: says which cargo-xwin it wants" "$tmp/$c/err" "not the pinned $(pin CARGO_XWIN_VERSION)"
for w in curl rustup dpkg-query install; do hasnt "--no-setup: no $w" "$tmp/$c/log" "$w"; done
if [ -e "$tmp/$c/home/.cargo" ] || [ -e "$tmp/$c/home/.rustup" ]; then bad "--no-setup made a home"; else ok "--no-setup makes no home"; fi

# 10. A run that changes a tracked file fails.
box dirty
run DIRTY="$root/Cargo.toml" --
exits "a changed tracked file: exit 1" 1
has "a changed tracked file: says so" "$tmp/$c/err" "the run changed tracked files"

echo "$passed passed, $failed failed"
[ "$failed" = 0 ]
