# Typst — integration audit

Audit record for the built-in `dev.pill.typst` manifest ([pill-plugin.json](pill-plugin.json)), 2026-12-13.

## Upstream

|  |  |
|---|---|
| Repository | https://github.com/typst/typst |
| License (SPDX) | `Apache-2.0` |
| Program | `typst` |
| Pinned version | `0.15.1` (upstream release 2026-07-17) |
| Why this version | Latest Typst release (`v0.15.1`). The manifest pins `0.15.1`, as `typst --version` reports it; the download URLs use the `v0.15.1` tag. |

## Provenance and checksums

Strategy `github_release`: Pill downloads the platform's file over HTTPS and refuses it unless its SHA-256 matches.

| Platform | Artifact | SHA-256 |
|---|---|---|
| darwin_arm64 | [typst-aarch64-apple-darwin.tar.xz](https://github.com/typst/typst/releases/download/v0.15.1/typst-aarch64-apple-darwin.tar.xz) | `48f62ed034aa3a7978309579ac6ca00045e2ef0da73114e8af27cfd8e74dc05a` |
| darwin_x86_64 | [typst-x86_64-apple-darwin.tar.xz](https://github.com/typst/typst/releases/download/v0.15.1/typst-x86_64-apple-darwin.tar.xz) | `7f9fdd9584866245de9a79e0add8f9236fae6f40a8a45e2c4771ccc14db4e0fa` |
| linux_x86_64 | [typst-x86_64-unknown-linux-musl.tar.xz](https://github.com/typst/typst/releases/download/v0.15.1/typst-x86_64-unknown-linux-musl.tar.xz) | `a6d077d0a95eed5a2eba715b2dae06be954f624ccbf85758a03f389ded33118c` |
| linux_arm64 | [typst-aarch64-unknown-linux-musl.tar.xz](https://github.com/typst/typst/releases/download/v0.15.1/typst-aarch64-unknown-linux-musl.tar.xz) | `5aa8d74a3d906e60ea12a66ac2f37f8eef1b14cbad7182a745e393a10c23dcee` |
| windows_x86_64 | [typst-x86_64-pc-windows-msvc.zip](https://github.com/typst/typst/releases/download/v0.15.1/typst-x86_64-pc-windows-msvc.zip) | `19ce3551153c2fe7ee9fa2f95208310c8f4d3209fedb699e0333faf8913f6736` |

- **Where each sum came from:** the release's own asset digest as GitHub publishes it (`digest: sha256:…` on each release asset of the upstream repository).
- **Recomputed, not copied:** every artifact above was downloaded again in a clean cloud sandbox and its SHA-256 recomputed with `sha256sum`; all matched.
- **Program inside the archive** (listed in the same sandbox):
  - `darwin_arm64`: `typst-aarch64-apple-darwin/typst`
  - `darwin_x86_64`: `typst-x86_64-apple-darwin/typst`
  - `linux_x86_64`: `typst-x86_64-unknown-linux-musl/typst`
  - `linux_arm64`: `typst-aarch64-unknown-linux-musl/typst`
  - `windows_x86_64`: `typst-x86_64-pc-windows-msvc/typst.exe`
- **`asset_pattern`:** left out. The program sits at a different path on each platform (see above); with no pattern pinned, the node takes the shallowest file named `typst` (`typst.exe` on Windows) in the unpacked archive, and refuses the release if two are equally shallow. Per-platform `asset_patterns` could pin each path instead.

## Runtime

- argv: `typst <caller arguments>` — no shell, `execution_locality: any_node`, `os_support`: macos, linux, windows.
- `env_overrides`: none needed (see Telemetry); Pill's baseline still applies.
- `blocked_subcommands`:
  - `update`: Typst's self-update command (`typst update`), present in the official release builds.
  - `watch`: runs until it is killed (it watches the input and recompiles), so a one-shot call never returns.
  - `w`: the short alias of `watch`.

## Telemetry, self-updates and listeners

- Typst has no telemetry and no background update check. `typst update` ("Self update the Typst CLI", confirmed in `typst --help` of the pinned build) only runs when called, and it is blocked.
- Scope: the pinned build was checksum-verified and its `--help`/`--version` run in the sandbox. Its source was not re-audited line by line, so the telemetry findings rest on the upstream source and documentation for this release.
- No TLS-weakening variable (`NODE_TLS_REJECT_UNAUTHORIZED`, `PYTHONHTTPSVERIFY`, `*_INSECURE`, `*_CA_BUNDLE`, proxies) is set anywhere in the manifest.
- No webhook or tunnel is declared: the manifest has no `triggers`, and `permissions.public_webhook` is absent. Listener subcommands are blocked where the tool has them (see Runtime).

## Network, sign-in and profiles

- `permissions.network`: `packages.typst.org`. Only to download `@preview/…` packages a document imports, each named with an exact version in the document.
- `auth.flow: none`. Nothing to sign in to.
- Profiles: `xdg_env`, `multi_profile: false`. One profile. The package cache is in the profile's own cache folder on every system: Typst follows `XDG_CACHE_HOME` on Linux alone, so the manifest names the folder with `TYPST_PACKAGE_CACHE_PATH` (`profiles.extra_dir_envs`, `cache/typst/packages`, where it is on Linux by default). It only holds downloaded `@preview` packages. On macOS it was `~/Library/Caches/typst`, shared with the member's own Typst: what was downloaded there is downloaded once more.
- Since 2027-01-02 a call from another machine or a sandbox keeps its package cache alone from one call to the next, in the profile's `cache` folder, and no run on this machine reads it. Every other folder it is given is the run's own, empty and gone with it: Typst takes local packages from its data folder and never checks a cached one again, and a package put in either was used by the next run (tested on Linux). The node's first start that does this moves what it finds in the profile, all but that `cache` folder, to `integrations/set-aside/typst-<id>` in its data, and never deletes it; a folder with no file in it is deleted instead.

## Validation

Run in a clean cloud sandbox on a `git archive` of the commit that carries this file:
- JSON Schema (python-jsonschema 4.23.0, Draft 2020-12): 0 errors against the branch schema and against the revised schema at `288b34b56`.
- `IntegrationManifest::from_json` + `check(None, allow_built_in = true)` (`pill-plugin` crate): pass.
- Runner `check_blocked_subcommands`: each of the 3 blocked entries refuses a matching call (also after a flag), and a normal call runs.

## Working folder (`runtime.run_folder`: `thread`)

A call on the thread's own machine starts in the thread's folder, so relative names in the examples work and what the tool writes is kept. It is not confined there, as before: it could always be given any full path. What is new is what it finds where it starts. Traced on 2026-12-26 (`strace -f -e trace=%file`, Linux x86_64, in a folder of its own): `typst compile p.typ q.pdf` opened `p.typ` and `q.pdf`, nothing else there.
