#!/usr/bin/env bash
# The scripts outside CI that put Rust on a box with none (repro-check.sh, the
# desktop shell's check.sh, the e2e's offbox-verify.sh and
# integration-matrix-macos.sh) do it through ci/setup-rust.sh: rustup-init
# pinned by version and SHA-256, and the toolchain rust-toolchain.toml pins.
# Each is run whole in a tree of its own, with stand-ins for all it calls: it
# installs Rust and goes on to its own work with it; a rustup-init that is not
# the pinned one stops it before cargo or anything after; and a box that has
# Rust fetches nothing. offbox-verify.sh's later steps find the Rust its build
# step installed, each in a shell of its own. And no script anywhere runs rustup's own unpinned
# installer. Offline.
#
#   bash pill/scripts/tests/rustup-bootstrap.sh
set -uo pipefail
unset BASH_ENV GITHUB_ENV GITHUB_PATH
root="$(cd "$(dirname "$0")/../../.." && pwd)"
# Each step fails closed before the trap is set (setup-rust.sh's test says why).
tmp="$(mktemp -d "${TMPDIR:-/tmp}/pill-rustup-bootstrap-test.XXXXXX")" || exit 1
[ -n "$tmp" ] || exit 1
tmp="$(cd "$tmp" && pwd -P)" || exit 1
[ -n "$tmp" ] || exit 1
trap 'rm -rf "$tmp"' EXIT
failed=0 passed=0
ok() { passed=$((passed + 1)); echo "ok   $1"; }
bad() { failed=$((failed + 1)); echo "FAIL $1" >&2; }
has() { # <name> <file> <fixed string>
  if grep -qF -- "$3" "$2" 2>/dev/null; then ok "$1"; else bad "$1: '$3' not in $(basename "$2"): $(cat "$2" 2>/dev/null)"; fi
}
hasnt() { # <name> <file> <fixed string>
  if grep -qF -- "$3" "$2" 2>/dev/null; then bad "$1: '$3' in $(basename "$2"): $(cat "$2")"; else ok "$1"; fi
}
exe() { cat >"$1"; chmod +x "$1"; } # <path>, its text on stdin
sha256() { if command -v sha256sum >/dev/null 2>&1; then sha256sum "$1"; else shasum -a 256 "$1"; fi | cut -d' ' -f1; }

# No script anywhere fetches it (this one names it to look for it).
found="$(cd "$root" && grep -rIlE '(sh|win)\.rustup\.rs' --include='*.sh' --include='*.mjs' --include='*.ps1' --include='*.yml' --include='*.yaml' \
  --exclude-dir=node_modules --exclude-dir=target --exclude-dir=dist --exclude=rustup-bootstrap.sh . || true)"
if [ -z "$found" ]; then ok "no script runs rustup's unpinned installer"; else bad "rustup's unpinned installer in: $found"; fi

# What rustup-init leaves: a rustup, cargo and rustc that log what they are
# asked, and the env file.
kit="$tmp/kit"
mkdir -p "$kit"
exe "$kit/tool" <<'EOF'
#!/bin/sh
echo "${0##*/} $*" >>"$BOX/log"
echo "${0##*/} stand-in"
EOF
exe "$kit/init" <<'EOF'
#!/bin/sh
echo "rustup-init $*" >>"$BOX/log"
for t in rustup cargo rustc; do cp "$KIT/tool" "$CARGO_HOME/bin/$t"; done
echo "export PATH=\"$CARGO_HOME/bin:\$PATH\"" >"$CARGO_HOME/env"
EOF
{ cat "$kit/init"; echo "# a byte more"; } >"$kit/init-changed"
channel="$(sed -n 's/^channel = "\(.*\)"$/\1/p' "$root/rust-toolchain.toml")"
if [ -n "$channel" ]; then ok "rust-toolchain.toml's channel is read ($channel)"; else bad "no channel read from rust-toolchain.toml"; fi

box() { # <case> <uname -s> <uname -m> <script>: a tree with the script, and a PATH with no Rust
  c="$1" tree="$tmp/$1/repo" script="$4"
  local b="$tmp/$c/bin" t
  mkdir -p "$b" "$tmp/$c/home" "$tmp/$c/tmp" "$tree/pill/scripts/ci" "$tree/$(dirname "$script")"
  for t in bash sh env cat sed grep head tail cut tr awk mktemp mkdir rm cp mv ln ls dirname basename chmod date tee tar diff find sort sleep id touch; do
    ln -s "$(command -v "$t")" "$b/$t" || bad "$c: no $t here"
  done
  for t in sha256sum shasum; do if command -v "$t" >/dev/null 2>&1; then ln -s "$(command -v "$t")" "$b/$t"; fi; done
  for t in node npm uv brew python3 sudo xcode-select sw_vers pkg-config; do cp "$kit/tool" "$b/$t"; done
  printf '#!/bin/sh\ncase "$1" in -s) echo %s ;; -m) echo %s ;; *) echo "%s %s" ;; esac\n' "$2" "$3" "$2" "$3" | exe "$b/uname"
  exe "$b/curl" <<'EOF'
#!/bin/sh
echo "curl $*" >>"$BOX/log"
while [ "$#" -gt 0 ]; do [ "$1" != -o ] || { cp "$INIT" "$2"; exit; }; shift; done
exit 22
EOF
  cp "$root/rust-toolchain.toml" "$tree/"
  cp "$root/$script" "$tree/$script"
  # The stand-in's sum for the real ones; all else is the script's own.
  sed "s/sum=[0-9a-f]\{64\}/sum=$(sha256 "$kit/init")/" "$root/pill/scripts/ci/setup-rust.sh" >"$tree/pill/scripts/ci/setup-rust.sh"
}
run() { # <rustup-init> [NAME=value]... -- [args]...
  local init="$1" vars=(); shift
  while [ "$1" != -- ]; do vars+=("$1"); shift; done
  shift
  : >"$tmp/$c/log"
  got=0
  (cd "$tree" && env -i PATH="$tmp/$c/bin" HOME="$tmp/$c/home" TMPDIR="$tmp/$c/tmp" BOX="$tmp/$c" KIT="$kit" INIT="$init" \
    ${vars[@]+"${vars[@]}"} bash "$tree/$script" "$@") >"$tmp/$c/out" 2>"$tmp/$c/err" || got=$?
}
exits() { if [ "$got" = "$2" ]; then ok "$1"; else bad "$1: exit $got, not $2: $(tail -n 5 "$tmp/$c/err")"; fi; }
installed() { # <name> <triple>
  has "$1: fetches the pinned rustup-init" "$tmp/$c/log" "https://static.rust-lang.org/rustup/archive/"
  has "$1: this machine's" "$tmp/$c/log" "/$2/rustup-init"
  has "$1: installs rust-toolchain.toml's toolchain" "$tmp/$c/log" "rustup toolchain install $channel --profile minimal --no-self-update"
}
stopped() { # <name>: nothing of what rustup-init would leave, or anything after it, ran
  has "$1: a changed rustup-init is refused" "$2" "SHA-256 mismatch"
  hasnt "$1: and never run" "$tmp/$c/log" "rustup-init -y"
  hasnt "$1: nor cargo after it" "$tmp/$c/log" "cargo "
}
again() { # <name>: the same box, now with Rust
  hasnt "$1: a second run fetches nothing" "$tmp/$c/log" "curl"
  hasnt "$1: nor installs anything" "$tmp/$c/log" "toolchain install"
}

# repro-check.sh: both builds, by a build-release.sh that writes one tarball.
repro_box() {
  box "$1" Linux x86_64 pill/scripts/repro-check.sh
  printf 'version = "1.2.3"\n' >"$tree/pill/Cargo.toml"
  exe "$tree/pill/scripts/build-release.sh" <<'EOF'
#!/bin/sh
cargo build --release >&2 || exit 1
mkdir -p "$4/dist"
echo same >"$4/dist/pill.tar.gz"
EOF
}
n=repro-check.sh
repro_box repro
run "$kit/init" SOURCE_DATE_EPOCH=1 --
exits "$n, no Rust: passes" 0
installed "$n" x86_64-unknown-linux-gnu
has "$n: compares the two builds" "$tmp/$c/out" "repro-check: the same bytes"
if [ "$(grep -c '^cargo build' "$tmp/$c/log")" = 2 ]; then ok "$n: both builds run its cargo"; else bad "$n: $(cat "$tmp/$c/log")"; fi
hasnt "$n: setup is not on stdout" "$tmp/$c/out" "stand-in"
run "$kit/init" SOURCE_DATE_EPOCH=1 --
exits "$n, a second run: passes" 0
again "$n"
repro_box repro-changed
run "$kit/init-changed" SOURCE_DATE_EPOCH=1 --
exits "$n, a changed rustup-init: fails" 1
stopped "$n" "$tmp/$c/err"

# The desktop shell's check.sh.
desktop_box() {
  box "$1" Linux aarch64 pill/desktop/scripts/check.sh
  printf '#!/bin/sh\necho placeholders >>"$BOX/log"\n' | exe "$tree/pill/desktop/scripts/placeholders.sh"
}
n=desktop/scripts/check.sh
desktop_box desktop
run "$kit/init" --
exits "$n, no Rust: passes" 0
installed "$n" aarch64-unknown-linux-gnu
has "$n: checks" "$tmp/$c/log" "cargo check --locked --all-targets"
has "$n: tests" "$tmp/$c/log" "cargo test --locked"
run "$kit/init" --
exits "$n, a second run: passes" 0
again "$n"
desktop_box desktop-changed
run "$kit/init-changed" --
exits "$n, a changed rustup-init: fails" 1
stopped "$n" "$tmp/$c/err"

# offbox-verify.sh build.
offbox_box() {
  box "$1" Darwin arm64 pill/e2e/scripts/offbox-verify.sh
  local f
  for f in target/release/pill-hub target/release/pill-sendblue target/release/examples/stand_in_node client/app/dist/index.html client/sync/dist/bench/scale.js; do
    mkdir -p "$tree/pill/$(dirname "$f")"; : >"$tree/pill/$f"
  done
  # The tests' node, which says what cargo it would build the real pill with.
  exe "$tmp/$c/bin/node" <<'EOF'
#!/bin/sh
echo "node $*" >>"$BOX/log"
case " $* " in *" --test "*) echo "tests with cargo at: $(command -v cargo || echo none)" >>"$BOX/log" ;; esac
EOF
  exe "$tree/pill/target/release/pill-release" </dev/null
  exe "$tree/pill/scripts/check-install-keys.sh" </dev/null
}
n="offbox-verify.sh build"
offbox_box offbox
run "$kit/init" -- build
exits "$n, no Rust: passes" 0
installed "$n" aarch64-apple-darwin
has "$n: builds" "$tmp/$c/log" "cargo build --release -p pill-hub -p pill-gateway -p pill-release"
run "$kit/init" -- build
exits "$n, a second run: passes" 0
again "$n"
# Each later step is a shell of its own, with no ~/.cargo/bin on its PATH.
for step in unit install; do
  run "$kit/init" PILL_CHROME_BIN=/none -- "$step"
  exits "offbox-verify.sh $step, after build: passes" 0
  has "offbox-verify.sh $step: its tests find the cargo build installed" "$tmp/$c/log" "tests with cargo at: $tmp/$c/home/.cargo/bin/cargo"
  again "offbox-verify.sh $step"
done
# With no Rust, neither puts it there: the tests run, and say what they skip.
offbox_box offbox-none
for step in unit install; do
  run "$kit/init" PILL_CHROME_BIN=/none -- "$step"
  exits "offbox-verify.sh $step, no Rust: passes" 0
  has "offbox-verify.sh $step, no Rust: its tests run without cargo" "$tmp/$c/log" "tests with cargo at: none"
  hasnt "offbox-verify.sh $step, no Rust: fetches nothing" "$tmp/$c/log" "curl"
done
offbox_box offbox-changed
run "$kit/init-changed" -- build
exits "$n, a changed rustup-init: fails" 1
stopped "$n" "$tmp/$c/err"

# integration-matrix-macos.sh, which exits 0 whatever happens and says how it
# went in out/matrix-exit-code.
mac_box() {
  box "$1" Darwin arm64 pill/e2e/scripts/integration-matrix-macos.sh
  cp "$root/pill/e2e/scripts/seatbelt-smoke.sh" "$tree/pill/e2e/scripts/"
  # It puts these two folders on its PATH itself: without them, no tool of
  # this machine's is found in place of a stand-in.
  sed 's#:/opt/homebrew/bin:/usr/local/bin:#:#' "$root/$script" >"$tree/$script"
  if grep -q '^export PATH=.*/usr/local/bin' "$tree/$script"; then bad "$1: this machine's own tools are on the script's PATH"; fi
}
result() { # <name> <want>
  local is; is="$(cat "$tree/out/matrix-exit-code" 2>/dev/null)"
  if [ "$got" = 0 ] && [ "$is" = "$2" ]; then ok "$1"; else bad "$1: exit $got, result '$is', not '$2': $(tail -n 5 "$tree/out/macos-run.log")"; fi
}
n=integration-matrix-macos.sh
mac_box mac
run "$kit/init" PILL_MATRIX_SKIP_SEATBELT_SMOKE=1 -- --tier 1
result "$n, no Rust: the matrix runs" 0
installed "$n" aarch64-apple-darwin
has "$n: builds" "$tmp/$c/log" "cargo build --release --locked -p pill-hub --bin pill-hub"
run "$kit/init" PILL_MATRIX_SKIP_SEATBELT_SMOKE=1 -- --tier 1
result "$n, a second run: the matrix runs" 0
again "$n"
mac_box mac-changed
run "$kit/init-changed" PILL_MATRIX_SKIP_SEATBELT_SMOKE=1 -- --tier 1
result "$n, a changed rustup-init: setup_failed" setup_failed
stopped "$n" "$tree/out/macos-run.log"

echo "$passed passed, $failed failed"
[ "$failed" = 0 ]
