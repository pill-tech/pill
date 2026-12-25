#!/usr/bin/env bash
# Tests of scripts/ci/setup-rust.sh against a stand-in rustup (and stand-in
# rustc and cargo): the arguments it hands `rustup toolchain install`
# (--no-self-update, --profile minimal, each --component and --target); a
# rustup that lives outside the job's CARGO_HOME, as on a boat.dev job_start
# sandbox, where a self-update fails with "rustup is not installed at
# '$CARGO_HOME'"; the fallback to $HOME/.rustup and $HOME/.cargo when the
# given homes cannot be written; what it hands later steps (GITHUB_ENV,
# GITHUB_PATH); a second run; and its refusals (no RUSTUP_TOOLCHAIN, bad
# arguments, no rustup and no curl). Then, with no rustup, the pinned
# rustup-init it fetches (a stand-in): the one for the machine, run only if
# its SHA-256 is the pinned one; and --own-rustup, which fetches it whatever
# rustup is on PATH. Offline; runs under macOS's /bin/bash 3.2
# too.
#
#   bash pill/scripts/tests/setup-rust.sh
set -uo pipefail
# A host's BASH_ENV would be sourced by every bash run here; a CI step's
# GITHUB_ENV/GITHUB_PATH must never get this test's homes (each case that
# wants them names its own).
unset BASH_ENV GITHUB_ENV GITHUB_PATH
bash_bin="$(command -v "${BASH:-bash}")"
here="$(cd "$(dirname "$0")/.." && pwd)"
script="$here/ci/setup-rust.sh"
# Each step fails closed before the trap is set: bash 3.2's `cd ""` succeeds
# where it is, so a failed mktemp would make tmp this folder, and the trap
# remove it.
tmp="$(mktemp -d "${TMPDIR:-/tmp}/pill-setup-rust-test.XXXXXX")" || exit 1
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

# The stand-ins: a rustup outside any CARGO_HOME the script picks (like the
# sandbox image's), which logs its arguments and, as the real one does when it
# looks for itself in $CARGO_HOME/bin to self-update, fails unless told
# --no-self-update; rustc and cargo answer their version.
mock="$tmp/mock-bin"
mkdir -p "$mock"
cat >"$mock/rustup" <<'EOF'
#!/bin/sh
printf '%s\n' "$*" >>"$RUSTUP_LOG"
printf 'RUSTUP_HOME=%s CARGO_HOME=%s\n' "$RUSTUP_HOME" "$CARGO_HOME" >>"$RUSTUP_LOG.env"
case " $* " in
  *" toolchain install "*)
    case " $* " in
      *" --no-self-update "*) ;;
      *) if [ ! -x "$CARGO_HOME/bin/rustup" ]; then
           echo "error: rustup is not installed at '$CARGO_HOME'" >&2; exit 1
         fi ;;
    esac ;;
esac
exit 0
EOF
printf '#!/bin/sh\necho "rustc 1.100.1 (stand-in)"\n' >"$mock/rustc"
printf '#!/bin/sh\necho "cargo 1.100.1 (stand-in)"\n' >"$mock/cargo"
chmod +x "$mock/rustup" "$mock/rustc" "$mock/cargo"

run() { # <case> <args...>: runs setup-rust.sh in a fresh-ish home; RUSTUP_HOME/CARGO_HOME from the caller
  local c="$1"; shift
  mkdir -p "$tmp/$c/home"
  : >>"$tmp/$c/env"; : >>"$tmp/$c/path"
  HOME="$tmp/$c/home" RUSTUP_LOG="$tmp/$c/rustup.log" \
    GITHUB_ENV="$tmp/$c/env" GITHUB_PATH="$tmp/$c/path" \
    PATH="$mock:$PATH" "$bash_bin" "$script" "$@" >"$tmp/$c/out" 2>"$tmp/$c/err"
}

# 1. Arguments, with the sandbox's shape: rustup outside the job's CARGO_HOME.
c=args
mkdir -p "$tmp/$c"
if RUSTUP_TOOLCHAIN=1.100.1 RUSTUP_HOME="$tmp/$c/rh" CARGO_HOME="$tmp/$c/ch" \
  run "$c" --component rustfmt --component clippy --target x86_64-unknown-linux-musl; then
  ok "runs with a rustup outside CARGO_HOME (boat.dev job_start sandbox)"
else
  bad "fails with a rustup outside CARGO_HOME: $(cat "$tmp/$c/err")"
fi
has "toolchain install of the pinned toolchain" "$tmp/$c/rustup.log" "toolchain install 1.100.1 "
has "--no-self-update" "$tmp/$c/rustup.log" "--no-self-update"
has "--profile minimal" "$tmp/$c/rustup.log" "--profile minimal"
has "--component rustfmt" "$tmp/$c/rustup.log" "--component rustfmt"
has "--component clippy" "$tmp/$c/rustup.log" "--component clippy"
has "--target x86_64-unknown-linux-musl" "$tmp/$c/rustup.log" "--target x86_64-unknown-linux-musl"
has "rustup runs with the given RUSTUP_HOME and CARGO_HOME" "$tmp/$c/rustup.log.env" "RUSTUP_HOME=$tmp/$c/rh CARGO_HOME=$tmp/$c/ch"
has "GITHUB_ENV gets RUSTUP_HOME" "$tmp/$c/env" "RUSTUP_HOME=$tmp/$c/rh"
has "GITHUB_ENV gets CARGO_HOME" "$tmp/$c/env" "CARGO_HOME=$tmp/$c/ch"
has "GITHUB_PATH gets CARGO_HOME/bin" "$tmp/$c/path" "$tmp/$c/ch/bin"
has "prints rustc's version" "$tmp/$c/out" "rustc 1.100.1"
has "prints cargo's version" "$tmp/$c/out" "cargo 1.100.1"
if [ -d "$tmp/$c/rh" ] && [ -d "$tmp/$c/ch/bin" ]; then ok "makes the homes"; else bad "the homes were not made"; fi

# The stand-in itself reproduces the bug: without --no-self-update it fails.
if HOME="$tmp/$c/home" RUSTUP_LOG="$tmp/$c/bare.log" CARGO_HOME="$tmp/$c/ch" \
  "$mock/rustup" toolchain install 1.100.1 --profile minimal 2>"$tmp/$c/bare.err"; then
  bad "the stand-in rustup should fail a self-updating install outside CARGO_HOME"
else
  has "the stand-in reproduces the sandbox's error" "$tmp/$c/bare.err" "rustup is not installed at '$tmp/$c/ch'"
fi

# 2. A second run: the same install, still fine.
if RUSTUP_TOOLCHAIN=1.100.1 RUSTUP_HOME="$tmp/$c/rh" CARGO_HOME="$tmp/$c/ch" \
  run "$c" --component rustfmt --component clippy --target x86_64-unknown-linux-musl; then
  ok "a second run succeeds"
else
  bad "a second run fails: $(cat "$tmp/$c/err")"
fi
n="$(grep -c "toolchain install 1.100.1 " "$tmp/$c/rustup.log")"
if [ "$n" = 2 ]; then ok "each run installs (rustup makes it a no-op)"; else bad "$n installs over two runs"; fi
first="$(sed -n 1p "$tmp/$c/rustup.log")"; second="$(sed -n 2p "$tmp/$c/rustup.log")"
if [ "$first" = "$second" ]; then ok "both runs hand rustup the same arguments"; else bad "runs differ: '$first' vs '$second'"; fi

# 3. Homes the job cannot write fall back to its own. (root writes anything.)
if [ "$(id -u)" = 0 ]; then
  echo "skip unwritable homes (running as root)"
else
  c=unwritable
  mkdir -p "$tmp/$c/sys/rustup" "$tmp/$c/sys/cargo/bin"
  chmod 555 "$tmp/$c/sys/rustup" "$tmp/$c/sys/cargo"
  if RUSTUP_TOOLCHAIN=1.100.1 RUSTUP_HOME="$tmp/$c/sys/rustup" CARGO_HOME="$tmp/$c/sys/cargo" \
    run "$c" --component clippy; then
    ok "runs with homes it cannot write"
  else
    bad "fails with homes it cannot write: $(cat "$tmp/$c/err")"
  fi
  h="$tmp/$c/home"
  has "says it falls back from RUSTUP_HOME" "$tmp/$c/out" "using $h/.rustup"
  has "says it falls back from CARGO_HOME" "$tmp/$c/out" "using $h/.cargo"
  has "rustup runs with the job's own homes" "$tmp/$c/rustup.log.env" "RUSTUP_HOME=$h/.rustup CARGO_HOME=$h/.cargo"
  has "GITHUB_ENV gets \$HOME/.rustup" "$tmp/$c/env" "RUSTUP_HOME=$h/.rustup"
  has "GITHUB_ENV gets \$HOME/.cargo" "$tmp/$c/env" "CARGO_HOME=$h/.cargo"
  has "GITHUB_PATH gets \$HOME/.cargo/bin" "$tmp/$c/path" "$h/.cargo/bin"
  if [ -d "$h/.rustup" ] && [ -d "$h/.cargo/bin" ]; then ok "makes the job's own homes"; else bad "the job's own homes were not made"; fi
fi

# 4. No RUSTUP_HOME/CARGO_HOME at all: $HOME's, and no GITHUB_* needed.
c=nohomes
mkdir -p "$tmp/$c/home"
if (unset RUSTUP_HOME CARGO_HOME GITHUB_ENV GITHUB_PATH
  RUSTUP_TOOLCHAIN=1.100.1 HOME="$tmp/$c/home" RUSTUP_LOG="$tmp/$c/rustup.log" \
    PATH="$mock:$PATH" "$bash_bin" "$script" >"$tmp/$c/out" 2>"$tmp/$c/err"); then
  ok "runs with no homes and no GITHUB_ENV/GITHUB_PATH"
else
  bad "fails with no homes set: $(cat "$tmp/$c/err")"
fi
has "defaults to \$HOME's homes" "$tmp/$c/rustup.log.env" "RUSTUP_HOME=$tmp/$c/home/.rustup CARGO_HOME=$tmp/$c/home/.cargo"

# 5. Refusals.
refuses() { # <name> <code> <env/args...>
  local name="$1" want="$2"; shift 2
  local got=0
  (unset RUSTUP_TOOLCHAIN; env "$@" >"$tmp/refuse.out" 2>"$tmp/refuse.err") || got=$?
  if [ "$got" = "$want" ]; then ok "$name"; else bad "$name: exit $got, not $want: $(cat "$tmp/refuse.err")"; fi
}
mkdir -p "$tmp/refuse/home"
# An array, so a space in PATH or TMPDIR stays inside its word.
common=(HOME="$tmp/refuse/home" RUSTUP_HOME="$tmp/refuse/rh" CARGO_HOME="$tmp/refuse/ch"
  RUSTUP_LOG="$tmp/refuse/rustup.log" PATH="$mock:$PATH")
refuses "no RUSTUP_TOOLCHAIN" 1 "${common[@]}" "$bash_bin" "$script"
has "says RUSTUP_TOOLCHAIN is not set" "$tmp/refuse.err" "RUSTUP_TOOLCHAIN"
refuses "--component without a value" 2 "${common[@]}" RUSTUP_TOOLCHAIN=1.100.1 "$bash_bin" "$script" --component
refuses "--target without a value" 2 "${common[@]}" RUSTUP_TOOLCHAIN=1.100.1 "$bash_bin" "$script" --target
refuses "an unknown argument" 2 "${common[@]}" RUSTUP_TOOLCHAIN=1.100.1 "$bash_bin" "$script" --bogus
if [ -e "$tmp/refuse/rustup.log" ]; then bad "a refused run ran rustup"; else ok "a refused run never runs rustup"; fi

# No rustup and no curl: a PATH of just the tools the script needs besides.
c=norustup
nb="$tmp/$c/bin"
mkdir -p "$nb" "$tmp/$c/home"
for t in dirname mkdir; do ln -s "$(command -v "$t")" "$nb/$t"; done
got=0
RUSTUP_TOOLCHAIN=1.100.1 HOME="$tmp/$c/home" RUSTUP_HOME="$tmp/$c/rh" CARGO_HOME="$tmp/$c/ch" \
  GITHUB_ENV='' GITHUB_PATH='' PATH="$nb" "$bash_bin" "$script" >"$tmp/$c/out" 2>"$tmp/$c/err" || got=$?
if [ "$got" = 1 ]; then ok "no rustup and no curl exits 1"; else bad "no rustup and no curl: exit $got: $(cat "$tmp/$c/err")"; fi
has "says curl is not here" "$tmp/$c/err" "curl is not here"

# 6. No rustup, but curl: the pinned rustup-init, on a PATH of stand-ins (curl
# gives $INIT whatever it is asked for, uname says $MACHINE) and the tools the
# script needs besides.
sha256() { if command -v sha256sum >/dev/null 2>&1; then sha256sum "$1"; else shasum -a 256 "$1"; fi | cut -d' ' -f1; }
ib="$tmp/init-bin"
mkdir -p "$ib"
for t in sh dirname mkdir mktemp rm chmod cp cat; do ln -s "$(command -v "$t")" "$ib/$t"; done
for t in sha256sum shasum; do if command -v "$t" >/dev/null 2>&1; then ln -s "$(command -v "$t")" "$ib/$t"; fi; done
cat >"$ib/uname" <<'EOF'
#!/bin/sh
case "$1" in -s) echo "${MACHINE% *}" ;; -m) echo "${MACHINE#* }" ;; *) echo "$MACHINE" ;; esac
EOF
cat >"$ib/curl" <<'EOF'
#!/bin/sh
echo "$*" >>"$BOX/curl.log"
while [ "$#" -gt 0 ]; do [ "$1" != -o ] || { cp "$INIT" "$2"; exit; }; shift; done
exit 2
EOF
# As rustup's own, it goes by its name; it leaves a rustup in CARGO_HOME.
cat >"$tmp/init" <<'EOF'
#!/bin/sh
[ "${0##*/}" = rustup-init ] || { echo "run as ${0##*/}" >&2; exit 1; }
echo "$*" >>"$BOX/init.log"
cp "$MOCK/rustup" "$MOCK/rustc" "$MOCK/cargo" "$CARGO_HOME/bin/"
EOF
{ cat "$tmp/init"; echo "# a byte more"; } >"$tmp/init-tampered"
chmod +x "$ib/uname" "$ib/curl"
# The script with the stand-in's sum for the real ones; all else is its own.
pinned="$tmp/setup-rust-pinned.sh"
sed "s/sum=[0-9a-f]\{64\}/sum=$(sha256 "$tmp/init")/" "$script" >"$pinned"
init_run() { # <case> <machine> <script> <rustup-init> [args]...: its exit code in $got
  local c="$1" machine="$2" run="$3" served="$4"; shift 4
  mkdir -p "$tmp/$c/home" "$tmp/$c/tmp"
  got=0
  env -u RUSTUP_HOME -u CARGO_HOME PATH="${init_path:-$ib}" HOME="$tmp/$c/home" TMPDIR="$tmp/$c/tmp" BOX="$tmp/$c" MOCK="$mock" RUSTUP_LOG="$tmp/$c/rustup.log" \
    MACHINE="$machine" INIT="$served" RUSTUP_TOOLCHAIN=1.100.1 "$bash_bin" "$run" "$@" >"$tmp/$c/out" 2>"$tmp/$c/err" || got=$?
}
nothing_installed() { # <name> <case>
  if [ -e "$tmp/$2/init.log" ] || [ -e "$tmp/$2/rustup.log" ] || [ -n "$(ls -A "$tmp/$2/home/.cargo/bin")" ]; then bad "$1: something ran or was installed"; else ok "$1: nothing runs, nothing is installed"; fi
  if [ -z "$(ls -A "$tmp/$2/tmp")" ]; then ok "$1: leaves no download behind"; else bad "$1: left $(ls -A "$tmp/$2/tmp")"; fi
}
version="$(sed -n 's/^ *rustup_version=\([0-9]*\.[0-9]*\.[0-9]*\)$/\1/p' "$script")"
if [ -n "$version" ]; then ok "rustup-init is pinned by version ($version)"; else bad "no rustup version pinned"; fi
for m in "Linux x86_64=x86_64-unknown-linux-gnu" "Linux aarch64=aarch64-unknown-linux-gnu" "Linux arm64=aarch64-unknown-linux-gnu" \
  "Darwin x86_64=x86_64-apple-darwin" "Darwin arm64=aarch64-apple-darwin"; do
  machine="${m%%=*}" triple="${m#*=}"
  c="init-$triple-${machine#* }"
  init_run "$c" "$machine" "$pinned" "$tmp/init"
  if [ "$got" = 0 ]; then ok "$machine: installs rustup"; else bad "$machine: exit $got: $(cat "$tmp/$c/err")"; fi
  has "$machine: fetches its own pinned rustup-init" "$tmp/$c/curl.log" " https://static.rust-lang.org/rustup/archive/$version/$triple/rustup-init"
  has "$machine: rustup-init's arguments" "$tmp/$c/init.log" "-y --profile minimal --default-toolchain none --no-modify-path"
  has "$machine: then the toolchain" "$tmp/$c/rustup.log" "toolchain install 1.100.1 "
  if [ -z "$(ls -A "$tmp/$c/tmp")" ]; then ok "$machine: leaves no download behind"; else bad "$machine: left $(ls -A "$tmp/$c/tmp")"; fi
  # Another file than the pinned one: the script as it is refuses the
  # stand-in, and with the stand-in's sum, the stand-in changed.
  c="$c-real-sum"
  init_run "$c" "$machine" "$script" "$tmp/init"
  if [ "$got" = 1 ]; then ok "$machine: refuses what is not rustup's own"; else bad "$machine: exit $got, not 1, for what is not rustup's own"; fi
  has "$machine: says the SHA-256 does not match" "$tmp/$c/err" "SHA-256 mismatch for rustup-init $version ($triple)"
  nothing_installed "$machine" "$c"
done
c=init-changed
init_run "$c" "Linux x86_64" "$pinned" "$tmp/init-tampered"
if [ "$got" = 1 ]; then ok "a changed rustup-init exits 1"; else bad "a changed rustup-init: exit $got: $(cat "$tmp/$c/err")"; fi
has "a changed rustup-init: says so" "$tmp/$c/err" "SHA-256 mismatch"
nothing_installed "a changed rustup-init" "$c"
for machine in "Linux riscv64" "Linux armv7l" "FreeBSD x86_64"; do
  c="init-${machine% *}-${machine#* }"
  init_run "$c" "$machine" "$pinned" "$tmp/init"
  if [ "$got" = 1 ]; then ok "$machine: exits 1"; else bad "$machine: exit $got, not 1"; fi
  has "$machine: says there is no pin for it" "$tmp/$c/err" "no pinned rustup-init for $machine"
  if [ -e "$tmp/$c/curl.log" ]; then bad "$machine: fetched something"; else ok "$machine: fetches nothing"; fi
done
# --own-rustup, with another rustup first on PATH: one of its own all the
# same, used for the install, and fetched once.
other="$tmp/other-bin"
mkdir -p "$other"
printf '#!/bin/sh\necho "$*" >>"$BOX/other.log"\n' >"$other/rustup"
cp "$mock/rustc" "$mock/cargo" "$other/"
chmod +x "$other/rustup"
init_path="$other:$ib"
c=own
init_run "$c" "Linux x86_64" "$pinned" "$tmp/init"
if [ "$got" = 0 ] && [ -e "$tmp/$c/other.log" ] && [ ! -e "$tmp/$c/curl.log" ]; then ok "a rustup on PATH is used, and nothing fetched"; else bad "a rustup on PATH: exit $got: $(cat "$tmp/$c/err")"; fi
rm "$tmp/$c/other.log"
for n in 1 2; do
  init_run "$c" "Linux x86_64" "$pinned" "$tmp/init" --own-rustup --target x86_64-unknown-linux-musl
  if [ "$got" = 0 ]; then ok "--own-rustup, run $n"; else bad "--own-rustup, run $n: exit $got: $(cat "$tmp/$c/err")"; fi
done
if [ -x "$tmp/$c/home/.cargo/bin/rustup" ] && [ ! -e "$tmp/$c/other.log" ]; then ok "--own-rustup: the rustup in CARGO_HOME, never PATH's"; else bad "--own-rustup used PATH's rustup"; fi
has "--own-rustup: installs the toolchain" "$tmp/$c/rustup.log" "toolchain install 1.100.1 --profile minimal --no-self-update --target x86_64-unknown-linux-musl"
if [ "$(grep -c . "$tmp/$c/curl.log")" = 1 ]; then ok "--own-rustup: fetched once over two runs"; else bad "--own-rustup: $(cat "$tmp/$c/curl.log")"; fi
c=own-changed
init_run "$c" "Linux x86_64" "$pinned" "$tmp/init-tampered" --own-rustup
if [ "$got" = 1 ] && [ ! -e "$tmp/$c/other.log" ]; then ok "--own-rustup: a changed rustup-init exits 1, and PATH's rustup is not used instead"; else bad "--own-rustup: a changed rustup-init: exit $got: $(cat "$tmp/$c/err")"; fi
nothing_installed "--own-rustup, a changed rustup-init" "$c"
if [ "$(id -u)" = 0 ]; then
  echo "skip --own-rustup with homes it cannot write (running as root)"
else
  c=own-unwritable
  mkdir -p "$tmp/$c/home/.rustup"; chmod 555 "$tmp/$c/home/.rustup"
  init_run "$c" "Linux x86_64" "$pinned" "$tmp/init" --own-rustup
  if [ "$got" = 1 ] && [ ! -e "$tmp/$c/curl.log" ]; then ok "--own-rustup: a home it cannot write exits 1, never another"; else bad "--own-rustup: a home it cannot write: exit $got"; fi
fi
init_path=
# A Mac that says x86_64: an Apple Silicon one under Rosetta, or an Intel one,
# whose sysctl says 0, knows no such name, or is not on PATH.
rosetta="$tmp/rosetta-bin"
mkdir -p "$rosetta"
cat >"$rosetta/sysctl" <<EOF
#!/bin/sh
echo "\$*" >>"\$BOX/sysctl.log"
says="\$(cat "$tmp/arm64")"
[ "\$says" != unknown ] || { echo "sysctl: unknown oid 'hw.optional.arm64'" >&2; exit 1; }
echo "\$says"
EOF
chmod +x "$rosetta/sysctl"
for given in "1=aarch64-apple-darwin" "0=x86_64-apple-darwin" "unknown=x86_64-apple-darwin" "missing=x86_64-apple-darwin"; do
  says="${given%%=*}" triple="${given#*=}"
  printf '%s\n' "$says" >"$tmp/arm64"
  if [ "$says" = missing ]; then init_path=; else init_path="$rosetta:$ib"; fi
  c="rosetta-$says"
  init_run "$c" "Darwin x86_64" "$pinned" "$tmp/init"
  if [ "$got" = 0 ]; then ok "Darwin x86_64, hw.optional.arm64 $says: installs rustup"; else bad "Darwin x86_64, hw.optional.arm64 $says: exit $got: $(cat "$tmp/$c/err")"; fi
  has "Darwin x86_64, hw.optional.arm64 $says: $triple" "$tmp/$c/curl.log" "/$triple/rustup-init"
  if [ ! -s "$tmp/$c/err" ]; then ok "Darwin x86_64, hw.optional.arm64 $says: says nothing of it"; else bad "Darwin x86_64, hw.optional.arm64 $says: $(cat "$tmp/$c/err")"; fi
done
printf '1\n' >"$tmp/arm64"; init_path="$rosetta:$ib"
has "sysctl is asked for that alone" "$tmp/rosetta-1/sysctl.log" "-n hw.optional.arm64"
# The rustup-init for the Mac it is, held to that one's own sum.
c=under-rosetta
init_run "$c" "Darwin x86_64" "$script" "$tmp/init"
if [ "$got" = 1 ]; then ok "under Rosetta: refuses what is not rustup's own"; else bad "under Rosetta: exit $got, not 1"; fi
has "under Rosetta: names Apple Silicon's" "$tmp/$c/err" "SHA-256 mismatch for rustup-init $version (aarch64-apple-darwin)"
for machine in "Linux x86_64" "Darwin arm64"; do
  c="no-sysctl-${machine% *}"
  init_run "$c" "$machine" "$pinned" "$tmp/init"
  if [ "$got" = 0 ] && [ ! -e "$tmp/$c/sysctl.log" ]; then ok "$machine: sysctl is not asked"; else bad "$machine: exit $got, or sysctl was asked"; fi
done
init_path=
# Each platform's sum is its own.
n="$(sed -n 's/.*sum=\([0-9a-f]\{64\}\) ;;$/\1/p' "$script" | sort -u | grep -c .)"
if [ "$n" = 4 ]; then ok "four platforms, four sums"; else bad "$n different sums, not 4"; fi

# The script's syntax, under this bash.
if "$bash_bin" -n "$script"; then ok "setup-rust.sh parses"; else bad "setup-rust.sh does not parse"; fi

echo "$passed passed, $failed failed"
[ "$failed" = 0 ]
