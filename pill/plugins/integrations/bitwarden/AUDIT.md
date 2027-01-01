# Bitwarden: audit

| | |
|---|---|
| Upstream | https://github.com/bitwarden/clients (`bw`, the CLI in Bitwarden's clients monorepo; release tag `cli-v2026.11.2`) |
| License | `GPL-3.0-only` (the `bw-oss-*` build: open-source code only) |
| Install | `github_release` 2026.11.2 (latest `cli-v*` at audit, 2026-12-10), **`bw-oss-*` assets only** |
| Sign-in | `session_vault`: API-key login (`BW_CLIENTID`/`BW_CLIENTSECRET`, `bw login --apikey`), then unlock to a `BW_SESSION` lasting 3600 s |
| Audited | 2026-12-13, linux_x86_64 `bw-oss` build run in a sandbox (`--help`, `--version` = 2026.11.2, `update`, `unlock`; its `BW_*`/`BITWARDENCLI_*` variables read from the binary) |

## Pinned artifacts

Each file was downloaded and hashed in a clean cloud sandbox; every sum also matches the `digest` GitHub publishes for the asset.

| Platform | File | SHA-256 | Program |
|---|---|---|---|
| darwin_arm64 | `bw-oss-macos-arm64-2026.11.2.zip` | `477495a420fe11d8b04dae4738410488d32e4722d7b65eb5040a98e8dcd5f8e0` | `bw` (archive root) |
| darwin_x86_64 | `bw-oss-macos-2026.11.2.zip` | `2297778036ae89b4f4c2e6e227a501c15a9683523e65f7299c6c60013e06a081` | `bw` (archive root) |
| linux_x86_64 | `bw-oss-linux-2026.11.2.zip` | `c03ed7f6612a39e9850b53db9154358e301679a162b06f31acd428be3fa6bd88` | `bw` (archive root) |
| linux_arm64 | `bw-oss-linux-arm64-2026.11.2.zip` | `77edb199cba34305152e1d145704d44d64e175870c67872a054ab4e041e48ebb` | `bw` (archive root) |

## Strict rules held

- **GitHub Releases, `bw-oss-*` only.** Never npm `@bitwarden/cli`
  (CVE-2026-42994), never the `bw-bit-*` builds (they
  include Bitwarden's proprietary, source-available `bitwarden_license`
  code). `pill/scripts/audit-integrations.mjs` fails if any download is not
  `bw-oss-*`.

## Checks

- **Blocked:** `serve` (starts a local REST API web server), `update`
  (looks up and prints a newer download), and `config server` and `logout`: after a `logout`,
  `config server https://x` would change where the host's next `login --apikey` sends `BW_CLIENTID` and
  `BW_CLIENTSECRET`.
- **Server address is setup input.** bitwarden.eu and self-hosted members
  give the address at setup (`setup_steps`); the host runs
  `bw config server <address>` itself before `login --apikey`, outside the
  agent-facing runner, and adds that host to the profile's network
  permissions. The CLI has no variable for the server, so this is a host
  step, not an `env_overrides` entry.
- **No prompts that hang.** `BW_NOINTERACTION=true`.
- **Profiles.** `BITWARDENCLI_APPDATA_DIR` per profile (the CLI's data
  folder, with the encrypted vault cache).
- **Unlock.** `bw unlock --passwordenv BW_PASSWORD --raw`: the host passes
  the master password the member types as `BW_PASSWORD` for that one call
  only (never stored), and keeps the printed session key as `BW_SESSION`
  for `unlock_ttl_secs`. The master password is never an argument.
- **Telemetry.** None in the CLI.
- **Network.** `*.bitwarden.com`, `*.bitwarden.eu`. Self-hosted servers
  (`bw config server`) need their host added by the member.

## For the integration host

- `BW_PASSWORD` is not a declared secret: the `session_vault` flow must
  hand the typed password to `unlock_args` through that variable for one
  call.
- The server address from setup is applied with `bw config server` by the
  host before `login --apikey` (agents cannot run it).

## Sign-in sheet (2026-12-14)

`client_id` moved to `auth.fields` (`BW_CLIENTID`), and a `server` field (optional `url`, no variable) replaces the old setup step for bitwarden.eu and self-hosted servers: setup points the profile at it before signing in, and `config server` stays blocked for agents. `client_secret` stays a secret.

## Read-only (2026-12-24)

Before this, a profile kept at Read-only ran anything not blocked: with no `runtime.tier_subcommands.read_only`, Pill relied on the sign-in itself being read-only, and an API key signs in as the member, with the whole vault. A Read-only grant on a Standard or Admin profile ran nothing at all. Both now run the list, and only the list. It is matched word for word from the call's first word, so flags go after the subcommand.

20 commands: `status`, `sync`, `sdk-version`, `list folders`, `list my-folders`, `list collections`, `list shared-folders`, `list org-collections`, `list org-shared-folders`, `list org-members`, `list organizations`, `get folder`, `get my-folder`, `get collection`, `get shared-folder`, `get org-collection`, `get org-shared-folder`, `get organization`, `get template`, `get fingerprint`.

Read from the source at tag `cli-v2026.11.2` (`apps/cli/src/program.ts`, `vault.program.ts`, `tools/send/send.program.ts`, `dirt/report.program.ts`). `my-folder` and `shared-folder` are the same objects under the names a server flag switches to. `sync` writes only the profile's own encrypted cache.

Left out:

- **What prints a secret.** `list items` and `get item` print every field, passwords and TOTP seeds among them (`CipherResponse`); `get password`, `get totp`, `get notes`, `get attachment` and `export` print or save one. `send list` and `send get` print each Send's key and its access link (`SendResponse`), and `receive` and `send receive` open one. One approved item reaches a run through a secret lease instead, which does not go by this list.
- **What reads an item without printing its secret.** `get username`, `get uri`, `get exposed` and `report password-health`: an item is read by its lease alone. The last two also send part of each password's hash to Have I Been Pwned.
- **What writes.** `create`, `edit`, `delete`, `restore`, `move`, `share`, `confirm`, `import`, `archive`, and `send` itself, which makes a Send from its first word.
- **Sign-in and the session.** `login`, `lock` and `unlock` (`--raw` prints the session key). Setup's own `login --check` is the host's step and is not held to the list.
- `generate` prints a new password, and `encode` reads standard input, which Read-only refuses.

**The vault stays locked in an ordinary run.** Every `list`, `get` (`get template` too), `create`, `edit`, `delete`, `export` and Send command but `receive` and `send template` starts with `exitIfLocked` (`base-program.ts`, `vault.program.ts`, `send.program.ts`), and Pill gives no ordinary run a `BW_SESSION`: they answer "Vault is locked." at every level, the folder and collection names above among them. An item is used by its lease alone (`crates/node/src/integrations/vault_lease.rs`), and the agent hints say so.

Not run against a live vault.
