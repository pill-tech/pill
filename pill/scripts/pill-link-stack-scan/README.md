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
CARGO_PROFILE_RELEASE_OPT_LEVEL=s \
  TARGETS="x86_64-unknown-linux-musl aarch64-unknown-linux-musl" \
  bash pill/scripts/pill-link-stack-scan/run.sh
```

`s` is the `opt-level` Pill ships, from `[profile.release]` in
`pill/Cargo.toml`: check it there. The scan is a workspace of its own and does
not inherit it: without the variable it builds at 3. The first line of each scan
says which it was.

Use an x86_64 machine with AVX-512 and VAES (`avx512f` and `vaes` in
`/proc/cpuinfo`): there AES-256-GCM leaves its keys deepest, and qemu does not
emulate it. The other x86 backends and aarch64 run under qemu. qemu cannot turn
aarch64's AES instructions off, so its software AES is a second build that never
uses them. That build leaves out whatever `CARGO_ENCODED_RUSTFLAGS` holds, which
would override the flags that select software AES; `RUSTFLAGS` is kept.
`run.sh` tells each scan which AES backend it is there for; one that finds
itself on another says `WRONG BACKEND` and exits 2.
Whatever cannot run here is reported as `NOT SCANNED`, and `run.sh` exits 2.
If the aarch64 link does not find `rust-lld`, set
`CARGO_TARGET_AARCH64_UNKNOWN_LINUX_MUSL_LINKER=ld.lld`.

`CARGO_PROFILE_RELEASE_OPT_LEVEL`, `_LTO` and `_CODEGEN_UNITS` try other
settings.

With `CARGO_PROFILE_RELEASE_LTO` set, making an X25519 public key may leave
nothing to find on the stack. The control for it then says so and does not fail,
and `device: make` shows only that the wipe ran. Without LTO it must be found.
Set LTO only with that variable: the scan does not notice it in a Cargo config
file or `--config`. Its first line then says `LTO false`, which is wrong, and
the run exits 2 if that control finds nothing.

With Pill's `Cargo.lock` and Rust toolchain, two settings still exit 2 on
aarch64 with AES instructions: `CARGO_PROFILE_RELEASE_LTO=true`, and `thin` with
`CARGO_PROFILE_RELEASE_CODEGEN_UNITS=1`. Both were seen at `opt-level` 3, and
have not been tried at `s`. Sealing and opening then leave nothing for their
controls to find. `true` also reports 8 B of the hub's identity key `LEFT`, 40 B
down, in `hub: respond, seal, drop`. That is a false alarm: they are in register
`x23` before the case starts, from the scan's own earlier work with the key. A
function must save `x23` before it uses it, which is most likely how they reach
the stack, above what the wipe clears.

Pill's releases build the hub, which uses this crate, without LTO.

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

To scan that commit as Pill would build it, use Pill's `Cargo.lock`, Rust
toolchain and optimisation level instead. Before `cd "$dir/pill"`, run

```sh
cp pill/Cargo.lock rust-toolchain.toml "$dir/pill"
export CARGO_PROFILE_RELEASE_OPT_LEVEL=s # [profile.release] in pill/Cargo.toml
```

and leave out the `cp` after it, and the second run: Pill's releases build the
hub without LTO, and with Pill's toolchain that run exits 2 at `opt-level` 3
(see "How").

## Reading it

- Exit 0: every scan ran, and every case was `clean` and wiped. Exit 1: some
  case `LEFT` something or was `NOT WIPED`. Exit 2: a build or a control
  failed, or a scan was `NOT SCANNED` or on the `WRONG BACKEND`, so the run is
  no proof; it may have found something `LEFT` too.
- `LEFT key: 16 B, 72 to 1072 B down` is 16 bytes of a key, the nearest 72 B
  and the deepest 1,072 B below the caller.
- Left near `STACK_WIPE` (16 KiB) or deeper: the wipe is too short; raise it.
  Left in the first few hundred bytes: a key was moved or used outside
  `with_stack_wiped`, or is held inline again instead of in a `Box`.
- Unoptimised builds are expected to leave something: with AVX-512, AES-256-GCM
  leaves round keys about 18 KiB down for small frames. Nobody ships those.
- `NOT WIPED`: the case should have wiped the stack, but the run of zeros a
  wipe leaves is not there. It was optimised out, or no longer runs. Such a
  case may still be `clean`, by luck. `split and move` and `drop` wipe nothing,
  so they are not checked for it.
- `device: finish` and `hub: respond` make ciphers, which wipe too, so they look
  wiped even without the handshake's own wipe. The cases that refuse a forged
  reply or a weak key stop before a cipher is made: they are what shows it.

It looks for the session keys, AES round keys and GHASH key, the X25519
secrets and shared secret, HKDF's state, the padded keys HMAC makes of it and
the hub's identity key, in 8-byte pieces. Random X25519 secrets, which only the
crate knows, are looked for whole.

`device: make` is given its secret, so the caller holds a copy: that case looks
for the secret's scalar instead (clamped, and as digits), which only making the
public key writes.

`AES, spread out` is a software round key with each bit four times over, the
form sealing and opening copy to the stack.

The panic case clears aarch64's `v0` to `v7` before it panics: unwinding spills
them to the stack after the wipe. A real panic there could leave key bytes that
way, which this does not show.

It does not see registers, the heap, or macOS and Windows builds.
