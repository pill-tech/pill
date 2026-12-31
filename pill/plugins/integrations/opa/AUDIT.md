# Open Policy Agent: audit

Audited 2026-12-13, pin moved to v1.23.3 on 2026-12-30. Sums computed in a clean cloud sandbox.

| | |
|---|---|
| Upstream | https://github.com/open-policy-agent/opa |
| License | `Apache-2.0` |
| Program | `opa` (open_source_cli, runtime `cli`) |
| Pin | `github_release` at exactly `v1.23.3`, `no_auto_update: true` |
| Auth | `none` |
| Category | `accounting_legal` / `compliance` |

## Provenance

GitHub release `v1.23.3` (published 2026-12-16).

| File | SHA-256 |
|---|---|
| `opa_darwin_arm64` | `25bb390076004088c21f5f8ecf99ff75f3d7510a208217301d8d009bc7d384f1` |
| `opa_darwin_amd64` | `dd9596c39197c7aed6d828c96e44dab7014897f0dc50de1cb2f9c62a7fb8198d` |
| `opa_linux_amd64_static` | `eb9f15fa31dcef64b0becae753dbd3e27ec6fe7641748614d4ea7903af50bd1c` |
| `opa_linux_arm64_static` | `74ebcc877967025eefbf609436ae620470ddb6a504547d577b717c5610fc85c5` |

Each computed in the sandbox and identical to upstream's per-file `.sha256` and GitHub's asset digests. The files are bare binaries, so there is no `asset_pattern`. The Linux pins use the `_static` builds.

## Advisories: why v1.23.3 (2026-12-30)

v1.23.3 fixes seven advisories that cover 1.23.2: four high (`GHSA-vr2q-gvqr-8546`, `GHSA-7f3v-xhx9-r8wj`, `GHSA-9fg8-2894-vcxm`, `GHSA-23v7-jj5x-3vqm`) and three medium (`GHSA-j899-53v3-qr3r`, `GHSA-5g9p-48c5-fv9h`, `GHSA-3vxw-p2w9-mgrj`). Several are wrong answers from `eval` or `build`, so a deny rule could be skipped. A Wasm module built by an older OPA from a policy calling `json.is_valid` has to be built again. None published covers v1.23.3.

The help of every command is the same in both versions, and nothing under `cmd/` changed between the two tags. `version --check`/`-c` and `bench --e2e` are still there and still blocked. Run on the pinned Linux build: `eval`, `test`, `check` and `fmt -d`, each as in the quick examples.

## Telemetry

`opa run` (server mode) reports its version to OPA's telemetry service unless `--skip-version-check` is given; `run` is blocked outright. `opa version --check` (short `-c`) calls the same service only when that flag is passed; `runtime.blocked_flags` refuses both spellings under `version`, and the safety notes forbid it. `eval`, `test`, `check`, `fmt` and `build` make no such call.

`env_overrides`: none needed. pill's baseline (`DO_NOT_TRACK=1`, `NO_UPDATE_NOTIFIER=1`, `OTEL_SDK_DISABLED=1`, `DISABLE_TELEMETRY=1`) applies.

## Updates

No self-update command exists.

## Network

None for the allowed commands (policies and data are local files).

## Credentials

`none`.

## Blocked subcommands

`run`: it starts the OPA server (an inbound HTTP listener) or an interactive REPL.

## Checks

- argv only: `runtime.command` is the bare program name; nothing runs through a shell.
- No webhooks: no listener is reachable through allowed commands, `permissions.public_webhook` is absent, and there are no triggers.
- No TLS downgrades: no `*_VERIFY_SSL`, `NODE_TLS_REJECT_UNAUTHORIZED`, `*_INSECURE` or CA-override variable is set.
- No artificial fences: the safety notes ask for confirmation only where the upstream action is destructive or reaches other people.

## Known gaps and design notes

- `opa bench --e2e` starts a localhost OPA server (`cmd/bench.go`), with its version check off. `runtime.blocked_flags` refuses it under `bench`, and the safety notes forbid it.
- Category `accounting_legal` / `compliance`, as part of the Legal & Compliance pack.

## Blocked flags (`runtime.blocked_flags`)

The runner refuses these flags when a caller passes them, before anything starts: a one-letter flag inside any short-flag cluster (case-sensitive), a longer flag by its exact name before `=` in any ASCII case, and a scoped flag wherever its subcommand runs, also behind leading flags and after `--`. Pinned `runtime.args` and the runner's profile flag are never refused. A CLI's own aliases, abbreviated long flags, camelCase spellings and `@file` response files are matched only where they are listed here by name. `test_args`, `login_args` and triggers pass (`crates/plugin/tests/builtin_blocked_flags.rs`).

- `--check` under `version`
- `-c` under `version`
- `--e2e` under `bench`

Verified against the pinned opa v1.23.3 binary: `opa version --help` lists `-c, --check`, so the short form is blocked under `version` only (`opa check -c` and `opa bench -c` mean other flags and still run).
