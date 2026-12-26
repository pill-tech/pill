# pill-link stack scan

`pill-link-crypto` wipes the stack after it makes or uses a key
(`with_stack_wiped` in `pill/vendor/pill-link/crates/crypto/src/channel.rs`).
No test in that crate can show that it works: reading the stack takes
`unsafe`, which the crate forbids. Without the wipe, or with one too short,
every test there still passes. This scan is what shows it.

## When to run it

How deep keys end up is the compiler's choice, so run it before merging:

- a new Rust toolchain (`rust-toolchain.toml`);
- a new `aes`, `aes-gcm`, `polyval`, `ghash`, `chacha20poly1305`,
  `curve25519-dalek`, `x25519-dalek`, `ed25519-dalek`, `hkdf`, `sha2` or
  `zeroize` in `pill/Cargo.lock`;
- a change to `channel.rs` or `handshake.rs` in `pill-link-crypto`, or to the
  release profile.

## How

On a Linux build box (it builds in release, with the versions in
`pill/Cargo.lock`):

```sh
apt-get install -y qemu-user-static
rustup target add x86_64-unknown-linux-musl aarch64-unknown-linux-musl
TARGETS="x86_64-unknown-linux-musl aarch64-unknown-linux-musl" \
  bash pill/scripts/pill-link-stack-scan/run.sh
```

Use an x86_64 machine with AVX-512 (`grep avx512f /proc/cpuinfo`): there
AES-256-GCM leaves its keys deepest, and qemu does not emulate it. The other
x86 backends and aarch64 run under qemu. qemu cannot turn aarch64's AES
instructions off, so its software AES is a second build that never uses them.
Whatever cannot run here is reported as `NOT SCANNED`, and `run.sh` exits 2.
If the aarch64 link does not find `rust-lld`, set
`CARGO_TARGET_AARCH64_UNKNOWN_LINUX_MUSL_LINKER=ld.lld`.

`CARGO_PROFILE_RELEASE_OPT_LEVEL`, `_LTO` and `_CODEGEN_UNITS` try other
settings.

## On a pill-link checkout

[`pill-tech/pill-link`](https://github.com/pill-tech/pill-link) has the same
`channel.rs` and `handshake.rs`, but no scan. To scan a commit of it, lay it
out as this repository is, with its own `Cargo.lock` and Rust toolchain. With
qemu installed as above, from the root of this repository:

```sh
link=../pill-link # a checkout, at the commit to scan
dir="$(mktemp -d)"
mkdir -p "$dir/pill/vendor/pill-link"
git archive HEAD pill/scripts/pill-link-stack-scan | tar -x -C "$dir"
git -C "$link" archive HEAD | tar -x -C "$dir/pill/vendor/pill-link"
cd "$dir/pill"
cp vendor/pill-link/Cargo.lock vendor/pill-link/rust-toolchain.toml .
rustup target add x86_64-unknown-linux-musl aarch64-unknown-linux-musl
export TARGETS="x86_64-unknown-linux-musl aarch64-unknown-linux-musl"
bash scripts/pill-link-stack-scan/run.sh
CARGO_PROFILE_RELEASE_LTO=thin CARGO_PROFILE_RELEASE_CODEGEN_UNITS=1 \
  bash scripts/pill-link-stack-scan/run.sh
```

The second run has pill-link's own release settings, all but
`panic = "abort"`: the panic case needs unwinding.

## Reading it

- Exit 0: every scan ran, and every case was `clean`. Exit 1: some case `LEFT`
  something. Exit 2: a build or a control failed, or a scan was `NOT SCANNED`,
  so the run is no proof; it may have found something `LEFT` too.
- `LEFT key: 16 B, 72 to 1072 B down` is 16 bytes of a key, the nearest 72 B
  and the deepest 1,072 B below the caller.
- Left near `STACK_WIPE` (16 KiB) or deeper: the wipe is too short; raise it.
  Left in the first few hundred bytes: a key was moved or used outside
  `with_stack_wiped`, or is held inline again instead of in a `Box`.
- Unoptimised builds are expected to leave something: with AVX-512, AES-256-GCM
  leaves round keys about 18 KiB down for small frames. Nobody ships those.
- `used` well under 16 KiB for a case that wipes: the wipe was optimised out.

It looks for the session keys, AES round keys and GHASH key, the X25519
secrets and shared secret, HKDF's state and the hub's identity key, in 8-byte
pieces. Random X25519 secrets, which only the crate knows, are looked for
whole.

`AES, spread out` is a software round key with each bit four times over, the
form sealing and opening copy to the stack.

The panic case clears aarch64's `v0` to `v7` before it panics: unwinding spills
them to the stack after the wipe. A real panic there could leave key bytes that
way, which this does not show.

It does not see registers, the heap, or macOS and Windows builds.
