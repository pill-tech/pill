# Cosign: audit

`dev.pill.cosign` · package `0.1.0` · audited 2026-12-18.

| | |
|---|---|
| Upstream | https://github.com/sigstore/cosign |
| License | `Apache-2.0` |
| Program | `cosign` |
| Pinned | `3.1.7` via `github_release` (raw binaries, no archive) |
| Catalog | `security_privacy` / `compliance_audits` · tier `open_source_cli` |
| Sign-in | `none` (keyless signing signs in per run, by one-time code) |
| Runs | `any_node` on macos, linux · levels `read_only`, `standard`, `admin` |

## Provenance

GitHub Releases `sigstore/cosign` tag `v3.1.7`, published 2026-12-17 as an immutable release. Each platform's asset is the bare `cosign` program (`cosign-<os>-<arch>`), so nothing is unpacked.

Every SHA-256 below is the one in upstream's `cosign_checksums.txt` and GitHub's own asset digest, and was computed again from the downloaded file in a clean cloud sandbox. Upstream signs every binary twice: a keyless Sigstore bundle (`cosign-<os>-<arch>.sigstore.json`, signer `keyless@projectsigstore.iam.gserviceaccount.com`, issuer `https://accounts.google.com`) and a bundle made with upstream's release key (`-kms.sigstore.json`, public key `release/release-cosign.pub`). Both were verified against the Linux x86_64 binary with the pinned cosign itself (see Checks).

| Platform | File | SHA-256 | Upstream sums | GitHub digest |
|---|---|---|---|---|
| `darwin_arm64` | `cosign-darwin-arm64` | `b631fe3891235e5359c0564b789b958862b36cb16ef476954caac7e57c150522` | match | match |
| `darwin_x86_64` | `cosign-darwin-amd64` | `95e7b4de8ede9874d7e3550e80ba792341490fa6ad33b8dd704dec9fa86943b6` | match | match |
| `linux_x86_64` | `cosign-linux-amd64` | `51c91de4d1a42872db0067b48518175e8cb08f6c1d53c21bdc8cb1c552f53afe` | match | match |
| `linux_arm64` | `cosign-linux-arm64` | `c84ae4e7cf6e53144927a255cc74f160d737d916332d2e78eec681ec33b90977` | match | match |

The `pivkey-pkcs11key` builds (hardware-key support) are not pinned: they are Linux-only and link system libraries.

## Telemetry and updates

None. The source at `v3.1.7` has no telemetry, usage reporting or version check, and cosign never replaces itself. The network calls it makes are the work asked of it: container registries, and Sigstore's public services (`tuf-repo-cdn.sigstore.dev` for the trust root, `rekor.sigstore.dev`, `fulcio.sigstore.dev`, `timestamp.sigstore.dev`, `oauth2.sigstore.dev`). Refreshing the Sigstore trust root (TUF metadata) is data, not a self-update.

`no_auto_update` is `true`; pill's baseline also sets `DO_NOT_TRACK=1`, `NO_UPDATE_NOTIFIER=1`, `OTEL_SDK_DISABLED=1` and `DISABLE_TELEMETRY=1`. The manifest sets no `env_overrides`. Every cosign flag can also be set as `COSIGN_<FLAG>` (viper `AutomaticEnv` in `cmd/cosign/cli/options/root.go`), so callers never set variables of their own.

## Levels

`runtime.tier_subcommands` allow-lists each level (cobra in cosign defines no aliases and no prefix matching):

- **Read-only**: `verify`, `verify-attestation`, `verify-blob`, `verify-blob-attestation`, `triangulate`, `tree`, `download signature|sbom|attestation`, `dockerfile verify`, `manifest verify`, `bundle inspect`, `public-key`, `generate` (prints a payload), `env`, `version`. They read registries and Sigstore's logs and write nothing outside the trust-root cache.
- **Standard** adds what makes or publishes signatures and keys: `sign`, `sign-blob`, `attest`, `attest-blob`, `attach signature|sbom|attestation`, `upload blob|wasm`, `bundle create|create-from-container|upgrade`, `generate-key-pair`, `import-key-pair`, `save`, `trusted-root create`, `signing-config create`, and `login` (writes only this profile's own registry config, below).
- **Admin** runs the rest: `clean` (deletes signatures from a registry), `copy` and `load` (push images), `initialize` (replaces the profile's trusted Sigstore root), and `pkcs11-tool` / `piv-tool` (absent from these builds).

## Blocked flags

On every call:

- `--fulcio-auth-flow` and `--oidc-redirect-url`: keyless signing picks its sign-in itself (`internal/auth/auth.go` `GetOAuthFlow`): a token when one is given, else, with no terminal on stdin (as every agent run is), the device flow, which shows a one-time code and URL and opens nothing. Only `--fulcio-auth-flow=normal` would open a browser and a loopback redirect listener, so the flag is refused.
- `--allow-insecure-registry` and `--allow-http-registry`: they turn off TLS checks or TLS itself towards a registry.
- `--insecure-skip-verify`: deprecated; skipped certificate-timestamp checks when signing.
- `--show-sensitive-values` (`cosign env`): would print variable values it otherwise masks.

`--insecure-ignore-tlog` and `--insecure-ignore-sct` stay allowed, for checking offline or self-made material; agents are told never to use them on anything the member relies on.

## Webhooks and listeners

None. No subcommand opens a server; the one loopback listener cosign can open (browser sign-in redirect) is unreachable with `--fulcio-auth-flow` blocked. The manifest declares no triggers.

## Profiles

Single profile. Two folders are pointed into the profile on every run (`profiles.extra_dir_envs`):

- `TUF_ROOT` → `cache/sigstore`: the cached Sigstore trust root, otherwise `~/.sigstore` (shared with the machine user's own cosign on macOS).
- `DOCKER_CONFIG` → `config/docker`: registry sign-ins (`cosign login`), otherwise `~/.docker/config.json`. Public images need no sign-in; a private registry needs `cosign login` once in this profile, and never sees the machine user's own Docker credentials.

Since 2027-01-01 a call from another machine or a sandbox gets empty folders of its own in place of the profile's, gone with the run, both of these among them. It is given a copy of `config/docker/config.json` alone, so a private registry signed in to on the machine itself still works from elsewhere; what it does with the copy is lost, so run `cosign login` on the machine itself. The trust root is never brought: a call from elsewhere that changed it would change what later runs take for a good signature, so each such call fetches its own, checked from the root built into cosign. The node's first start that does this moves the profiles' folder, where any file is in it, to `integrations/set-aside/cosign-<id>` in its data, and never deletes that; one with nothing in it but empty folders is deleted: sign in again to the registries you need, and run `cosign initialize` again if you had set a trust root of your own. Removing the profile deletes its part of it too.

## Advisories

OSV query for `Go:github.com/sigstore/cosign/v3@3.1.7` on 2026-12-18: no known vulnerabilities. GHSA-wfqv-66vq-46rm (CVE-2026-24122, expired intermediate certificates accepted when the transparency log is skipped) is fixed from 3.0.5.

## Checks

In a clean cloud sandbox (Ubuntu 24.04, x86_64), with the pinned Linux binary and the profile's folders set as above:

- all four downloads matched their SHA-256;
- `cosign version` reported `v3.1.7`;
- `generate-key-pair`, then `sign-blob --key ... --tlog-upload=false --bundle` of a small file, and `verify-blob --key` printed `Verified OK`; the same check on the file with one byte appended failed;
- upstream's keyless bundle and release-key bundle for `cosign-linux-amd64` both verified against the downloaded binary (`Verified OK`); the keyless bundle with a different `--certificate-identity` was refused;
- keyless `sign-blob` with stdin not a terminal chose the device flow (`oauth2.sigstore.dev` one-time code), opening no browser and no listener;
- the trust-root cache landed under `TUF_ROOT`, and nothing was written to `~/.sigstore`.

## Notes

- 3.1.7 was a day old when audited. The 2.x line is still maintained (2.6.6, 2026-12-03); 3.x changed defaults to Sigstore protobuf bundles and signing configs fetched from the trust root, so `--bundle` is the way to keep a signature with a file.
- Keyless signing records the signer's email or workload identity in the public Rekor log for good; agents are told to sign keyless only with the member's consent, and to prefer a key pair for private work.
