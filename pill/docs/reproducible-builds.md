# Verifying and reproducing Pill releases

Every official Pill release is built in public CI from a signed tag, is attested by GitHub, and is
published with a signed manifest that holds the size and SHA-256 of every file. This page shows how to
check a release you downloaded, and how to rebuild its binaries from source and compare them: byte for byte
on Linux, and up to Apple's signatures on macOS.

## What a release holds

| File | What it is |
|---|---|
| `pill-v<ver>-<os>-<arch>.tar.gz` | The CLI and server binaries (`pill`, `pill-hub`, `pill-node`, `pill-gateway` and the rest), the web app the hub serves, the built-in plugins, and on Linux and macOS the Isolated VM's helpers. `<os>-<arch>` is `linux-x86_64`, `linux-aarch64`, `macos-aarch64`, `macos-x86_64` or `macos-universal`. The programs in the macOS ones are Developer ID signed and notarized. |
| `pill-v<ver>-macos-unsigned.sha256` | The SHA-256 of each macOS tarball above as it was built and rebuilt, before Apple's signatures were added: what your own macOS rebuild is compared with. On GitHub alone, and in `SHA256SUMS` but not in the signed manifest, as nothing installs it. |
| `Pill-v<ver>-macos-universal.dmg`, `Pill-v<ver>-linux-<arch>.{deb,rpm,AppImage}` | The desktop app. The `.dmg` is Developer ID signed and notarized. |
| `pill-desktop-v<ver>-macos-universal.tar.gz`, `pill-desktop-v<ver>-linux-<arch>.tar.gz` | The desktop app's shell alone (`Pill.app`, `Pill.AppImage`), which the desktop app updates itself from. |
| `pill-vm-image-v<ver>-linux-<arch>.tar.gz` | The Isolated VM's guest image. |
| `pill-vm-source-v<ver>-linux-<arch>.json` | Where the guest image's sources come from. |
| `pill-vm-gpl-sources-v<ver>-linux-<arch>.tar` | The source of the GPL software in the guest image. |
| `pill-web-ui-v<ver>.zip` | The web app alone, without its source maps and the brotli copies a hub sends: what the iOS and Android apps update their screens to. |
| `install.sh`, `install.ps1` | The release's own installers, as they are in `pill/scripts/` at its commit. In `SHA256SUMS`, and by SHA-256 in the signed manifest's `installers`. Releases before these were added have none, and older manifests do not name them. |
| `SHA256SUMS` | The SHA-256 of every file above. |
| `slsa-provenance.sigstore.json` | The build provenance of `SHA256SUMS` and every file above, as one signed Sigstore bundle: what step 3 below checks, without asking GitHub's API. Made after `SHA256SUMS`, so not listed in it. Releases before this file was added have none; their provenance is on GitHub all the same. |
| `sigstore-trusted-root.json`, `sigstore-trusted-root.json.sig` | Only once Sigstore has changed its keys: the keys the bundle above is checked against, signed on two different release YubiKeys, for installs from before the change ([the Sigstore root](sigstore-root.md)). Not listed in `SHA256SUMS`. |
| `node-manifest.json`, `node-manifest.json.sig` | Only on a release that updates the hub alone: the signed manifest of the node build it names, so machines on that older build can still be checked. Not listed in `SHA256SUMS`. |
| `manifest.json`, `manifest.json.sig` | The signed manifest: channel, version, a sequence number, an expiry date, and each file's URL, size and SHA-256; for the installers, the SHA-256 alone. |

Releases are on [GitHub](https://github.com/pill-tech/pill/releases) and at
`https://releases.pill.dev/v<ver>/`. The `stable` channel's current manifest is
`https://releases.pill.dev/channels/stable.json` (with `.sig`).

## The installer checks it for you

`https://pill.dev/install.sh` is [`pill/scripts/install.sh`](../scripts/install.sh) from this repository,
unchanged. Before it writes anything, it:

1. verifies the manifest's signature against the release keys written into the script itself (no variable
   or flag can swap them), and requires the signature to show the hardware key was touched and its PIN
   given. The signature is in one of two formats, told apart by its first line; anything else is refused:
   - `-----BEGIN SSH SIGNATURE-----`, made with OpenSSH: checked with `ssh-keygen -Y verify` against the
     keys between `# BEGIN PILL RELEASE KEYS` and `# END PILL RELEASE KEYS`;
   - `-----BEGIN PILL WEBAUTHN SIGNATURE-----`, made with a hardware key through a browser (WebAuthn,
     ES256): checked with `openssl` against the keys between `# BEGIN PILL WEBAUTHN KEYS` and
     `# END PILL WEBAUTHN KEYS`. It is bound to the manifest's SHA-256 and the `pill-release` namespace,
     so a signature made for anything else is refused;
2. refuses an expired manifest, a sequence number below the last one it installed, and an older version
   than the one installed (unless you ask for a downgrade);
3. checks your platform's tarball (or, for the desktop app, its `.dmg`, `.deb`, `.rpm` or `.AppImage`) against the manifest's size and SHA-256 (and against `PILL_SHA256`, when
   you set it), unpacks it, and checks that `pill --version` is the manifest's version.

To install one exact release and pin its hash as well:

```sh
curl --proto '=https' --tlsv1.2 -fsSL https://pill.dev/install.sh -o install.sh
PILL_VERSION=1.2.3 PILL_SHA256=<sha256 of the tarball> bash install.sh --cli-only
```

[`install.ps1`](../scripts/install.ps1) checks both formats the same way on Windows, with .NET in place of
`openssl`. The hub, nodes and the desktop app run the same checks in Rust (`pill_release::TrustState`)
before they apply an update. For a `stable` one they also check its build provenance, step 3 below, themselves: against
the Sigstore keys built into them, with no GitHub CLI and no GitHub API. An update whose provenance does not
check is refused; started with `PILL_SLSA_VERIFY=warn`, they note it in the log and go on, through their own updates
and restarts, until started again without it ([the Sigstore root](sigstore-root.md)).

## Checking a download by hand

Clone the repository (it carries the signed tags and the keys to check them), and download your
platform's tarball with `SHA256SUMS` and the signed manifest:

```sh
git clone https://github.com/pill-tech/pill pill-src
gh release download v1.2.3 --repo pill-tech/pill --dir pill-v1.2.3 \
  --pattern 'pill-v1.2.3-linux-x86_64.tar.gz' --pattern SHA256SUMS --pattern 'manifest.json*'
```

**1. The tag.** Release tags are signed with SSH keys listed in
[`pill/scripts/maintainers_allowed_signers`](../scripts/maintainers_allowed_signers), and the release
workflow refuses a tag that none of them signed:

```sh
git -C pill-src -c gpg.ssh.allowedSignersFile="$PWD/pill-src/pill/scripts/maintainers_allowed_signers" \
  verify-tag v1.2.3
```

**2. Checksums.**

```sh
cd pill-v1.2.3
sha256sum --check --ignore-missing SHA256SUMS      # macOS: shasum -a 256 --check --ignore-missing SHA256SUMS
```

**3. Build provenance.** Every file is attested by the release workflow with GitHub's artifact attestations:

```sh
gh attestation verify pill-v1.2.3-linux-x86_64.tar.gz --repo pill-tech/pill \
  --signer-workflow pill-tech/pill/.github/workflows/release.yml
```

A release attested on a GitHub-hosted runner also passes `--deny-self-hosted-runners`. Add
`--source-digest <commit>` to require the very commit the release's tag is on (`git -C pill-src rev-parse
'v1.2.3^{commit}'`). Use GitHub CLI 2.102.0 or later: an older one takes `--signer-workflow` for the start of a
workflow's name, so an attestation by another workflow of the repository can pass
([GHSA-wjmr-j3rp-mh2g](https://github.com/cli/cli/security/advisories/GHSA-wjmr-j3rp-mh2g)).

The same attestation is a file of the release, `slsa-provenance.sigstore.json`, also at
`https://releases.pill.dev/v<ver>/`. With it, `gh` needs no answer from GitHub's API about the file:

```sh
gh release download v1.2.3 --repo pill-tech/pill --pattern slsa-provenance.sigstore.json
gh attestation verify pill-v1.2.3-linux-x86_64.tar.gz --repo pill-tech/pill \
  --signer-workflow pill-tech/pill/.github/workflows/release.yml --bundle slsa-provenance.sigstore.json
```

(`gh` still fetches Sigstore's public trust root; give it a saved one with `--custom-trusted-root`, from
`gh attestation trusted-root`, to check with no network at all.)

`pill-release verify --slsa` (built as in step 4) checks the signed manifest, the file's size and SHA-256
and its provenance in one go. It runs `gh`, and requires the commit the signed manifest names (a
manifest that names none is refused, unless you say which with `--source-digest`):

```sh
pill-release verify --manifest manifest.json --sig manifest.json.sig \
  --artifact pill-v1.2.3-linux-x86_64.tar.gz --slsa --bundle slsa-provenance.sigstore.json
```

With `--slsa-bundle` in place of `--slsa --bundle`, `pill-release` makes the check itself, as the hub, nodes and
desktop app do, with no `gh` and no network:

```sh
pill-release verify --manifest manifest.json --sig manifest.json.sig \
  --artifact pill-v1.2.3-linux-x86_64.tar.gz --slsa-bundle slsa-provenance.sigstore.json
```

**4. The signed manifest.** The release keys are the root pinned in
[`pill/crates/release/keys/root.json`](../crates/release/keys/root.json), the same keys `install.sh`
carries: `sk-ssh-ed25519@openssh.com` ones for OpenSSH signatures, `webauthn-es256` ones for WebAuthn.
The signature's first line says which it is:

```sh
head -n 1 manifest.json.sig
```

*`-----BEGIN SSH SIGNATURE-----`.* Take the keys from the install script at the release's own tag: after a
key rotation, an older script carries older keys. (`https://pill.dev/install.sh` is the current `stable`
release's script, served only while `channels/stable.json.sig` verifies under the release keys and the
manifest it signs names that script's SHA-256. Otherwise, as after a key is rotated or revoked and until the
next `stable` release, `pill.dev` serves the copy it was deployed with.) Then verify:

```sh
git -C ../pill-src show v1.2.3:pill/scripts/install.sh \
  | sed -n '/^# BEGIN PILL RELEASE KEYS$/,/^# END PILL RELEASE KEYS$/p' | grep -v '^#' > release-keys
set -o pipefail
ssh-keygen -vv -Y verify -f release-keys -I pill-release -n pill-release -s manifest.json.sig \
  < manifest.json 2>&1 | grep -E '^(Good|Could not verify)|signature details' \
  && echo "signature verified" || echo "FAILED: do not trust this manifest"
```

Expect `Good "pill-release" signature` and `flags = 0x05`: the hardware key was touched (`0x01`) and its
PIN given (`0x04`). A non-zero exit, a `Could not verify` line, or output without the `Good` line is a
failure. `ssh-keygen -Y verify` accepts a signature without the touch and PIN flags, so check them
yourself: `install.sh` reads the same flags and refuses one that lacks either. This needs OpenSSH 8.2
or later.

*`-----BEGIN PILL WEBAUTHN SIGNATURE-----`.* `ssh-keygen` cannot read this one. Build `pill-release` from the
release's own tag, which has that release's root built in, and verify with it (you need rustup):

```sh
git -C ../pill-src checkout v1.2.3
(cd ../pill-src/pill && cargo build --locked -p pill-release)
../pill-src/pill/target/debug/pill-release verify --manifest manifest.json --sig manifest.json.sig \
  --artifact pill-v1.2.3-linux-x86_64.tar.gz
```

Expect a line with `"ok":true`; a failure says why and exits non-zero. It checks that a `webauthn-es256`
key in the root signed this very manifest, under the `pill-release` namespace, with the key touched and its
PIN given, then the manifest's channel and expiry, and the file's size and SHA-256. A manifest that has
expired since is refused: give `--now <unix seconds>` to check it as of when you fetched it. The same
command takes an OpenSSH signature too.

Whichever it was, then check that `manifest.json` names the version you expect, that its `expires_at` was
in the future when you fetched it, and that its `sha256` for each file matches the file you hold.

## What checks provenance before you do

Nothing is published on the strength of a signature alone. The release workflow's provenance is checked,
with the same `gh attestation verify`, each time a release moves on:

- **Signing.** `pill-release sign` checks every artifact before the YubiKey is asked for; with `--commit`,
  `SHA256SUMS` too, and that all of it was built from that commit.
- **Publishing.** `pill-release publish` checks every artifact of a stable release again, and `SHA256SUMS`
  where it is beside them, against the commit its signed manifest names, before anything is made public or
  uploaded to `releases.pill.dev`. A release that updates the hub alone names an older node build: `publish`
  fetches that build's own `slsa-provenance.sigstore.json` and refuses to go on unless it attests every file
  of it. It holds `install.sh` and `install.ps1` to the same, to the release keys
  they must carry, and to the SHA-256 the signed manifest gives each, and only once the `stable` channel
  names the release does it move them to `https://releases.pill.dev/channels/stable/`.
- **The signing console.** `pill-release-sign`, which signs and publishes in a browser, runs both of those
  with `--deny-self-hosted-runners`, so provenance from a self-hosted runner is refused each time. By hand,
  they refuse it when given that option.
- **Mirroring again.** [`mirror.yml`](../../.github/workflows/mirror.yml) is a backup, run by hand alone, that
  copies a published release to `releases.pill.dev` again. It checks every artifact and `SHA256SUMS` against
  the tag's commit first, and refuses provenance from a self-hosted runner too. The installers it copies are
  that commit's own, and the ones the signed manifest names where it names any.
- **The bundled Cua Driver.** Pill does not build it: it is fetched and checked by its pinned SHA-256, and
  every release build also requires its Sigstore bundle to verify as made by Cua's own release workflow
  (`PILL_CUA_SIGSTORE=require`, with the cosign pinned in
  [`setup-cosign.sh`](../scripts/ci/setup-cosign.sh)). A build of your own checks the SHA-256 alone unless
  you set the same; the bytes do not differ.

Where the release carries `slsa-provenance.sigstore.json`, that file is checked against the same files too.

### The Homebrew cask

Homebrew checks the disk image it downloads against the SHA-256 written in the cask, and nothing else, so
the check is made before the cask is written. The cask in `pill-tech/homebrew-tap` is rendered from a
published release with [`render-homebrew-cask.sh`](../scripts/render-homebrew-cask.sh), which writes nothing
unless the manifest's signature, the disk image's size and SHA-256, its version and its provenance, from the
commit the signed manifest names, all verify:

```sh
v=1.2.3
gh release download "v$v" --repo pill-tech/pill --dir cask --pattern "Pill-v$v-macos-universal.dmg" \
  --pattern 'manifest.json*' --pattern slsa-provenance.sigstore.json
bash pill/scripts/render-homebrew-cask.sh --dmg "cask/Pill-v$v-macos-universal.dmg" \
  --manifest cask/manifest.json --sig cask/manifest.json.sig --version "$v" \
  --commit "$(git rev-parse "v$v^{commit}")" --bundle cask/slsa-provenance.sigstore.json \
  --deny-self-hosted-runners --out homebrew-tap/Casks/pill.rb
```

`--commit` also requires that commit to be the tag's. It needs `gh` on `PATH`, and a `pill-release` no older than the
checkout's version: `--pill-release <bin>`, else the checkout's own (`pill/target/release/pill-release`), else
the one on `PATH`. Its other form, `--sha256` or `--sums`, takes a checksum on trust and is for tests alone.

## Reproducing a release from source

The CLI tarballs build byte for byte the same from source. The release workflow proves it on every release:
its `rebuild` (Linux x86_64 and aarch64) and `rebuild-macos` (each Mac architecture) jobs build them again
on fresh runners, from a checkout at another path with another Cargo home. Its `reproduce` job then compares
the two sets, and nothing is signed, attested or published unless every tarball is byte for byte the first
build's. The web app's own bundle, `pill-web-ui-v<ver>.zip`, is packed and compared in the same way.

- **Linux.** The tarballs published are those very files, so your rebuild has the published SHA-256.
- **macOS.** The tarballs are built and compared before they are signed. Only then does the
  `sign-macos-tarballs` job ([`pill/scripts/sign-macos-tarballs.sh`](../scripts/sign-macos-tarballs.sh))
  sign every program and library in them with Pill Technologies OÜ's Developer ID, have Apple notarize them,
  staple the ticket to `PillNode.app`, and pack them again as they were packed. The published macOS tarballs
  therefore differ from your unsigned rebuild, and in nothing but Apple's part: the code signatures with
  their timestamps, and `PillNode.app`'s stapled ticket. What they hashed to before signing is released
  beside them, attested like every other file, as `pill-v<ver>-macos-unsigned.sha256`.

What makes that hold:

- **One toolchain.** Rust is the version `rust-toolchain.toml` pins; Node and the Tauri CLI are pinned in
  [`.github/workflows/release.yml`](../../.github/workflows/release.yml); on Linux, the Zig toolchain that
  compiles and links the static musl `pill-node`, `pill-shim` and `pill-printenv` binaries is pinned by `ZIG_VERSION` and a
  per-host SHA-256 in [`pill/scripts/ci/setup-musl.sh`](../scripts/ci/setup-musl.sh). Cargo runs with
  `--locked` and npm with `npm ci --ignore-scripts`.
- **Fixed time and paths.** `SOURCE_DATE_EPOCH` is the commit's time. Cargo builds through a link at one path,
  `/tmp/pill-release-src`, whatever folder the checkout is in. The checkout, `CARGO_HOME` and
  `RUSTUP_HOME` are remapped out of the binaries (to `/build`, `/cargo` and `/rustup`), for Rust and for the
  C and C++ that build scripts compile; the standard library's files keep rustc's own name for them
  (`/rustc/<commit>`) whether or not the toolchain has the `rust-src` component; on Linux, the Zig musl toolchain's folder is remapped to `/musl` as
  well (`rebuild` installs Zig into a separate folder to prove the map). One codegen unit, no incremental
  state.
- **Deterministic packing.** [`pill/scripts/package.sh`](../scripts/package.sh) sorts entries by name, sets
  every mtime to `SOURCE_DATE_EPOCH`, owner and group to 0, and fixed modes, and compresses with `gzip -n`.
  `sign-macos-tarballs.sh` packs the signed macOS files the same way.
  [`pill/scripts/pack-web-ui.py`](../scripts/pack-web-ui.py) packs the web app's bundle sorted, under one
  fixed time and mode. Its compression is Python's zlib, so pack it in the build image to get the same bytes.
- **One version.** The hub and its web app both say `<ver>+<the commit's first 12 hex digits>`
  (`PILL_BUILD_VERSION` with `PILL_GIT_SHA`, and `PILL_APP_VERSION`). Releases up to 1.0.1 were built with
  none of the three set.
- **A pinned build image on Linux.** Linux x86_64 is built inside the `ubuntu:22.04` image pinned by digest
  in `release.yml` (glibc 2.35 for the hub workspace; `pill-node`, `pill-shim` and `pill-printenv` are static musl), and
  Linux aarch64 on Ubuntu 22.04. Build in the same image to get the same bytes.

**Antigravity's client secret.** Official builds bake Antigravity's installed-app OAuth client secret into
`pill-hub` from `PILL_HUB_GOOGLE_ANTIGRAVITY_CLIENT_SECRET` (Google's installed-app clients are not
confidential, but the value is kept out of the repository's files so secret scanners never stop a push).
To get the published bytes, set that variable to the same value: it is the client secret Antigravity
itself ships, and it can be read out of any published `pill-hub`. A release build without it fails;
`PILL_ALLOW_MISSING_PROVIDER_SECRETS=1` builds without it (a `pill-hub` that runs, but cannot sign a new
Antigravity account in unless the variable is set where it runs), and its tarballs differ from the
published ones by that value alone. [`pill/scripts/repro-check.sh`](../scripts/repro-check.sh) builds
both copies without it when it is unset.

**Pill's own Telegram app.** Official builds bake Pill's Telegram `api_id` and `api_hash` into `pill-node`
from `PILL_TELEGRAM_API_ID` and `PILL_TELEGRAM_API_HASH` (they name an app to Telegram and open no account;
see [`AUDIT.md`](../plugins/integrations/telegram/AUDIT.md)). To get the published bytes, set both to the
same values, which can be read out of any published `pill-node`. A release build without them fails, as one
without Antigravity's secret does; `PILL_ALLOW_MISSING_PROVIDER_SECRETS=1` builds without them (a `pill-node`
that runs, but refuses Telegram's sign-in by QR code or phone unless both are set where it runs; a pasted
session string still connects). A `pill-node` built with them never reads them from its environment.

To rebuild a release and, on Linux, compare it with the published tarball for your platform (you need
rustup, Node.js, Go for the VM's network helper, and GNU tar on macOS; on Linux, `build-release.sh` fetches the pinned Zig
from `ziglang.org` on first use — or reuses a warm `PILL_MUSL_CACHE_DIR` — and adds the host's musl
`rustup` target; [`pill/scripts/ci/`](../scripts/ci) shows how the release runners install them):

```sh
git clone https://github.com/pill-tech/pill && cd pill
git checkout v1.2.3
export SOURCE_DATE_EPOCH="$(git log -1 --pretty=%ct)"
export PILL_BUILD_VERSION=1.2.3 PILL_GIT_SHA="$(git rev-parse --short=12 HEAD)"
export PILL_APP_VERSION="$PILL_BUILD_VERSION+$PILL_GIT_SHA"                # none of the three for 1.0.1 or before
export PILL_HUB_GOOGLE_ANTIGRAVITY_CLIENT_SECRET=...                       # Antigravity's client secret, above
(cd pill/client/sync && npm ci --ignore-scripts)
(cd pill/client/app && npm ci --ignore-scripts && npm run build)
bash pill/scripts/build-release.sh 1.2.3 linux pill/client/app/dist out    # or: macos
python3 -I pill/scripts/pack-web-ui.py --dist pill/client/app/dist --version 1.2.3 --out-dir out/dist
sha256sum out/dist/pill-v1.2.3-linux-*.tar.gz out/dist/pill-web-ui-v1.2.3.zip
grep -E 'pill-v1.2.3-linux-|pill-web-ui-' SHA256SUMS                        # from the release
```

On macOS, compare your rebuild with `pill-v<ver>-macos-unsigned.sha256` instead, the published tarballs'
SHA-256 from before they were signed (the unsigned tarballs themselves are not published):

```sh
gh release download v1.2.3 --repo pill-tech/pill --pattern pill-v1.2.3-macos-unsigned.sha256
gh attestation verify pill-v1.2.3-macos-unsigned.sha256 --repo pill-tech/pill \
  --signer-workflow pill-tech/pill/.github/workflows/release.yml
(cd out/dist && shasum -a 256 --check ../../pill-v1.2.3-macos-unsigned.sha256)
```

To check that your own machine builds reproducibly, without a published release to compare against,
[`pill/scripts/repro-check.sh`](../scripts/repro-check.sh) builds your platform's tarballs twice, in this
checkout and in a copy at another path with another Cargo home, and compares them. Start from a clean
`pill/target` and `pill/crates/node/target`: build scripts and proc macros left there by a plain
`cargo build --release` were built without the path remapping.

The Isolated VM's guest images are built twice per architecture by
[`.github/workflows/vm-image.yml`](../../.github/workflows/vm-image.yml) and refused unless both builds are
byte for byte the same. Both run on one runner, so to match a published image on another machine, build the
release's commit with:

- the same build of `gcc` as the runner, distribution package and all: another build of the same version
  makes another `vmlinux`;
- the same `SOURCE_DATE_EPOCH`, the commit's time: it is in the kernel's build time and in every timestamp
  of `rootfs.img`;
- the same version of `e2fsprogs`, with the `mke2fs.conf` its distribution gives it: together they choose
  the features `rootfs.img`'s filesystem has;
- the release's version, as `--version` to
  [`build.sh`](../crates/node/vm/image/build.sh): it is in `manifest.json`.

## What is not byte for byte reproducible

The published macOS CLI tarballs, by Apple's signatures, their timestamps and the stapled ticket alone: what
was signed is the build `reproduce` matched byte for byte, and `pill-v<ver>-macos-unsigned.sha256` holds its
SHA-256 (above).

The desktop installers (`.dmg`, `.AppImage`, `.deb`, `.rpm`) and the desktop app's own update archives
(`pill-desktop-*.tar.gz`, which wrap the signed and notarized `Pill.app` and the `AppImage`) carry
timestamps their bundlers stamp, and the macOS ones carry Apple's signature and notarization ticket. They
are not in the byte-for-byte check, but they are listed in `SHA256SUMS` and the signed manifest, and their
provenance is attested like every other file.

The Windows desktop installer (`pill-desktop-v<ver>-windows-x86_64.exe`, Tauri's `Pill_<ver>_x64-setup.exe`),
built for Redpill releases alone, never the public stable. Every program Pill builds that it installs, `Pill.exe` among them, is byte for
byte the same from any checkout path and any Cargo home, and so is the CLI tarball beside it
(`pill-v<ver>-windows-x86_64.tar.gz`). The installer around them is not, not even twice on one machine: Tauri's
NSIS bundler writes the folders to create in the order of an unsorted `HashSet`, and each file with the time it was
last written. To compare two, unpack both (`7z x`) and compare the files, leaving out the two that
NSIS and 7-Zip make: `uninstall.exe` and the installer's script, `[NSIS].nsi`. They follow that order and those
times, so they can differ where every installed program is the same.

## Reporting a problem

If a release fails any of these checks, or a rebuild from its tag does not match, please report it
privately as [`SECURITY.md`](../../SECURITY.md) describes rather than in a public issue.
