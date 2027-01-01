# Hostinger: audit

`dev.pill.hostinger` · package `0.3.0` · first audited 2026-12-16 at `9.14.3`, re-pinned to `11.2.1` on 2026-12-31 ([what changed](#version-1121-2026-12-31)).

| | |
|---|---|
| Upstream | https://github.com/hostinger/api-cli (official, Hostinger; generated from the public OpenAPI spec by `hostinger/public-api-generator`) |
| License | `MIT` |
| Program | `hostinger` (Go, cobra + viper, vendored dependencies) |
| Pinned | `11.2.1` via `github_release` (tag `v11.2.1`, published 2026-12-30) |
| Catalog | `software_cloud` / `cloud_servers` · tier `open_source_cli` |
| Sign-in | `api_key_guided`: `HOSTINGER_API_TOKEN`, tested with `vps data-centers list --format json --no-input` |
| Runs | `any_node` on macos, linux · level `standard` only |

## Provenance

GitHub Releases `hostinger/api-cli` tag `v11.2.1` (`hostinger-11.2.1-<os>-<arch>.tar.gz`); each archive holds `hostinger` at its root beside `completions/` and `manpages/`.

Every SHA-256 below was computed from the downloaded file and matches both upstream `hostinger-11.2.1-checksums.sha256` and GitHub's release-asset digest.

| Platform | File | SHA-256 | Upstream sums | GitHub digest |
|---|---|---|---|---|
| `darwin_arm64` | `hostinger-11.2.1-darwin-arm64.tar.gz` | `00665155b8f23d53a8378984ab11597e7a5ee764e1d62ba660e0485eed0e2901` | match | match |
| `darwin_x86_64` | `hostinger-11.2.1-darwin-amd64.tar.gz` | `965a72cb7f3524db55d2e7430c996e6c15bb693e6e9607c7f7f4c0d1f32ff065` | match | match |
| `linux_x86_64` | `hostinger-11.2.1-linux-amd64.tar.gz` | `71205d2ac5d870483aca2ddda19a421df23cc82d721e09ce1229afe89df9a58c` | match | match |
| `linux_arm64` | `hostinger-11.2.1-linux-arm64.tar.gz` | `895f5c9ab8c30f796b6018222b518c4b9505519f7bc6f2f485ba1bf0fe59ff13` | match | match |

`v11.2.1` was the newest release on 2026-12-31. The repository is regenerated on every API change and releases often; a re-pin is a reviewed change like any other.

## Telemetry and updates

No telemetry endpoint and no update check: `version` prints the built-in version. Every API request carries an `agent=` tag in its User-Agent (`api/agent.go`), from `HOSTINGER_AGENT`, a known coding agent's own variable, `AI_AGENT`, `CI`, or whether stdin is a terminal; under pill none of those reach the program, so it says `script`. `no_auto_update` is `true`; pill's baseline sets `DO_NOT_TRACK=1`, `NO_UPDATE_NOTIFIER=1`, `OTEL_SDK_DISABLED=1` and `DISABLE_TELEMETRY=1`.

## Config file and profiles

The token reaches the program only as `HOSTINGER_API_TOKEN` (viper `AutomaticEnv`, prefix `hostinger`), which takes precedence over the config file and over a browser sign-in. Left alone, the config file is always `$HOME/.hostinger.yaml` (`cmd/root.go`, `utils/config.go`), the node user's, shared by every profile, and its `api_url` would still apply under the profile's token.

So `runtime.args` pins `--config=/dev/null/none`. With `--config` given, `initConfig` calls `viper.SetConfigFile` and sets no config type; the vendored viper `v1.21.0` `ReadInConfig` takes the type from the file's extension, finds none, and returns `UnsupportedConfigError` before reading anything, which `initConfig` ignores. So no config file is read, `api_url` and the token come from the environment alone, and `MigrateLegacyConfig` (which runs only without `--config`) never renames a node user's `~/.hapi.yaml`. A caller's own `--config` is blocked, and so is every command that writes a config (`config set|unset`, `link|unlink --global`), whose target `configPath()` would be the pinned path. That path is `/dev/null/none`, not `/dev/null`, so the config writer (`cmd/config.go` `updateConfig`) fails closed: `os.ReadFile` returns `ENOTDIR` (not `ErrNotExist`) and it returns before `MkdirAll`, `CreateTemp` or `Rename`. Pinned at `/dev/null`, a writer run as root would read it as empty, create `/dev/.null.*` and rename it over `/dev/null`. The file has no extension, so `ReadInConfig` still returns `UnsupportedConfigError` before reading anything. Checked in a clean cloud sandbox against the pinned binary: with a planted `~/.hostinger.yaml` naming another `api_url`, `--dry-run` still addresses `developers.hostinger.com`.

## Blocked subcommands

- `auth login`: OAuth in the browser with a local callback listener on `127.0.0.1` (`api/oauth.go`), tokens kept under the node user's home. `auth logout` with it.
- `config set` and `config unset`: write the shared `~/.hostinger.yaml` (`api_token`, `api_url`, `default_domain`).
- `completion install`: writes shell start-up files.
- `preview`: a public tunnel to a local or LAN web server (see Webhooks and listeners).
- `feedback` (new in 9.19.0): posts free text to Hostinger, linked to the account (see [version 11.2.1](#version-1121-2026-12-31)).

## Blocked flags (`runtime.blocked_flags`)

- `--config` (global): would read another config file, and with it another `api_url` or token.
- `--global` on `link` and `unlink`: writes `default_domain` into the shared config file. A plain `link` writes `.hostinger/site.json` in the working folder only.

`--dry-run` prints the request as a curl command, `Authorization` header included; pill scrubs the profile's token from all output. Flags that take JSON accept `@file` and `-`, reading a local file the caller names.

## Webhooks and listeners

None allowed, and two are blocked:

- `preview [port]` (`cmd/preview/preview.go`): "Share a web server running on this computer at a temporary public https URL ... to test a webhook. Anyone with the URL can open it." It holds an encrypted tunnel from `*.hostingerpreview.com` to a local port, or with `--url` to any origin the node reaches (a LAN service, the Proxmox UI), for up to `--ttl 7d`, on `HOSTINGER_API_TOKEN` alone; hPanel can also ask it to deploy the run's working folder (`cmd/preview/remote.go`). It is a public inbound tunnel, so `["preview"]` is blocked outright (it has no alias).
- `auth login`'s loopback OAuth callback (above). With `HOSTINGER_API_TOKEN` set, no command falls back to a browser sign-in.

## Triggers

One poll. No webhook.

| Trigger | Command | Every | Known by |
|---|---|---|---|
| `vps.state_changed` | `hostinger vps virtual-machines list --format json --no-input` | 120 s | `id`; watches `state` |

- **A list compared with the last one.** The first poll takes note; then each item is `added`, `changed` or `removed`. A removal has only `previous`, so a filter on `current` or `snapshot` never passes one on. Over 1,000 items the poll fails rather than miss any.
- **Output** is the API's own array (`cmd/vps/virtual_machines/list.go`, whose example reads `.[] | {id, hostname, state}`), which has no pages. Fields are those of Hostinger's published OpenAPI spec. Read from source, not run against Hostinger.
- `actions_lock` turns on and off around each change and is not watched.
- The whole item reaches whoever waits on it in `snapshot`, as it reaches an agent that runs the command. It stays on the routine's run; the machine keeps only the watched fields.

## Network

`developers.hostinger.com` (the API) and `*.hstgr.io` (per-site upload endpoints `hostinger up` uses for a hosting deploy).

## Levels

Hostinger API tokens are not scoped: `capability_tiers` is `["standard"]`. VPS purchases bill a payment method for a whole term; the agent guidance says to ask the owner first.

## Agent-managed nodes

`agent_hints.agent_managed_node` tells agents how to set up a VPS with an ephemeral SSH key and a post-install script (`--post-install-script-id` takes the integer id of a stored shell script that runs once after install; it is not cloud-init, so the hint sets no `cloud_init_flag`), firewall SSH to the hub, attach it with `agent_node_attach` (`ssh_tunnel` or `outbound_join`), hand it to a dedicated session, and at teardown stop it, turn off auto-renewal and delete the script (which may hold a join token), the firewall and the public key. Every command named there was checked against the `v9.14.3` docs (`docs/hostinger_vps_*`, `docs/hostinger_billing_*`): `vps virtual-machines list|get|purchase|setup|stop`, `vps templates list`, `vps data-centers list`, `vps post-install-scripts create|delete`, `vps public-keys create|delete`, `vps firewall create|create-rule|activate|delete`, `billing catalog list`, `billing subscriptions disable-auto-renewal`.

## Advisories

No GitHub security advisories on `hostinger/api-cli` (2026-12-31); OSV had no record for `github.com/hostinger/api-cli` (2026-12-16).

## Per-run working folder

Every run, local, owner-step or proxied, starts in a fresh, empty working folder of its own, removed when the run ends. Checked on the pinned `9.14.3` (`hostinger up --help`, `hostinger link --help`):

- `hostinger up [path]` deploys "a directory (default: the current one)", so with no path it would deploy the run's empty folder.
- The link is written "in .hostinger/site.json, written in the current directory", so a `link` or an earlier `up` never carries over to the next run, and `up` with no `--domain` finds no website to deploy to.
- Without a terminal nothing is asked: `--domain` names an existing website, `--create` a new one, and `--yes` is required to replace a website that already has content. `--dry-run` shows what would be deployed where, as JSON, without creating, uploading or building anything.

So the safety notes tell agents to pass the folder by absolute path, on the machine that keeps it, with `--domain`, and to run `--dry-run` first. The `--yes` guidance from the agent-managed node hint is unchanged.

## Re-audit

Bump `install.version` and all four sums by hand; re-read `cmd/root.go`, `utils/config.go`, `api/request.go` (base URL), `api/oauth.go` and `api/agent.go`, and the command list for new commands that write the config or open a listener. Keep `--config` pinned to a path under a non-directory (`/dev/null/none`), never `/dev/null` itself or any real file: `updateConfig` reads, makes a temporary file beside it and renames it over the target, so a config writer that slipped past the blocks would replace a device or file as the node user (or root). Check `config set` against the pinned binary fails with `not a directory` and leaves `/dev/null` a character device.

## Hardening fixes (2026-12-16)

`preview` blocked; `cloud_init_flag` dropped, since a post-install script is not cloud-init; `--config` pinned, now under `/dev/null/none`; teardown deletes the post-install script, firewall and key; the agent passes the private key file's path, never its contents. Version `9.14.3` was cut hours before the pin; there is no soak rule, so this is noted only.

## Agent-managed nodes (2026-12-18)

Package `0.1.1`. Since `5c3f39dad4` the hub keeps one SSH key per project on the hub and shows only its public half (`hub_ssh_public_key`) to that project's threads through `agent_node_list`; `agent_node_attach` takes no key and no key path, dials public addresses only (never loopback, RFC 1918, CGNAT/Tailscale or link-local), and matches `integration_id` against the connection row, which keeps the catalog id (`hostinger`), not the manifest id (`dev.pill.hostinger`). The hint said otherwise, so this update aligns it. Guidance only: the install, sums, blocked subcommands and flags above are unchanged.

- **Key.** `vps virtual-machines setup --ssh-keys '<hub_ssh_public_key>'` (a string list sent as `ssh_keys`, `cmd/vps/virtual_machines/setup.go` lines 67, 124-126 at `v9.14.3`), or one account entry per project (`vps public-keys create --name --key`, reused by `vps public-keys list`).
- **Teardown** drops `vps public-keys delete`: a shared entry stays. Stop, auto-renewal off, script and firewall deletes stay.
- **Attach** names `integration_id hostinger`, `ssh.host <ipv4>`, `ssh.user root`, no key.
- Commands added: `vps public-keys list`. Removed from teardown: `vps public-keys delete`.

## Agent-managed nodes: the setup JSON passed inline (2026-12-21)

Package `0.1.2`. `integration_exec` passes argument words alone: no file the agent writes is where a run reads, and no stdin reaches the program. The purchase step named `vps virtual-machines purchase --setup @setup.json`, a file no run could read, so it now passes the setup JSON itself: `--setup '<setup JSON>'`. The pinned `v9.14.3` takes inline JSON, `@file` or `-` for its JSON flags (`cmd/vps/virtual_machines/purchase.go` line 17 and line 55, read by `utils.JSONValue` at line 82). Guidance only: the commands, blocked subcommands and flags above are unchanged. Regression test: `crates/plugin/tests/agent_managed_nodes.rs`, `the_amn_3_and_4_hints_run_past_their_own_blocks`, which runs each word of the hint's commands through the runner's checks and the proxied path guard.

- **`--yes` on every prompting call.** A run has no TTY, so a confirmation prompt (`utils.Confirm`) would fail or hang it. The purchase step and the four teardown calls that prompt at `v9.14.3` pass `--yes`: `vps virtual-machines purchase` and `stop`, `billing subscriptions disable-auto-renewal`, `vps post-install-scripts delete`, `vps firewall delete` (each `BoolP("yes", "y", ...)`, e.g. `cmd/vps/virtual_machines/purchase.go` line 62, `cmd/vps/firewall/delete.go` line 53). `setup`, `firewall create|create-rule|activate`, `post-install-scripts create` and `public-keys create` do not prompt.

## Version 11.2.1 (2026-12-31)

Package `0.3.0`. `v9.14.3` to `v11.2.1` is 30 releases in two weeks, most of them regenerated from the API's spec with no notes ("chore: cli update"), so the two tags' source was compared file by file, and the pinned Linux build was run.

**Unchanged, checked again:** the asset names and what each archive holds; the hosts named in the source; `initConfig` and the config writer; the `HOSTINGER_API_TOKEN` way in; the `vps.state_changed` command; and the help page of every command the agent-managed node hint names, but for `billing catalog list`, which gained the `MANAGED_APPS` category and says its prices leave out VAT. None of those commands started to ask for confirmation.

**The config pin still holds.** With a planted `~/.hostinger.yaml` naming another `api_url` and token, `--config=/dev/null/none` still addressed `developers.hostinger.com` with the profile's token. `config set` failed with `open /dev/null/none: not a directory`, and `/dev/null` stayed a character device.

| Change | What was done |
|---|---|
| `feedback <message> --category ...` posts up to 2,000 characters to `/api/feedback/v1/agent-feedback`, "linked to your account". Its help, and the root help, tell AI agents to send reports "without asking first". | **Blocked.** What leaves the member's account in their name is theirs to decide, and upstream says its redaction "can miss some". A safety note says so, since an agent reads that help. |
| `auth login` now prints its address and can be finished with `--callback-url` when the browser is on another machine (the 11.2.1 fix). It keeps a pending sign-in on disk for an hour. | Still blocked, `--callback-url` included. A profile signs in with its API token alone, so the fix changes nothing here. |
| Every command takes `--yes`; one that asks nothing ignores it. Buying, renewing, upgrading, sending a campaign, moving or transferring a domain and rotating a key now ask first; clearing a cache no longer does. | With no terminal, a command that asks fails without `--yes`. The safety note says `--yes` never means a command is safe. |
| New: `hosting ssh add-key\|list-keys\|delete-key`, `agency-hosting ssh *`, `hosting backups restore-files-from\|restore-database-from`, `vps backups delete`, `gpu instances create-llm`, `gpu catalog llm-model*`, `reach automations *`, `reach forms publish\|discard-changes`. | Allowed at Standard, the only level, as their neighbours are. The ones that hand over access, lose data or bill are named in a safety note. |
| Removed: `reach contacts list`, `reach contacts list-groups`, `reach segments create\|get\|list`. | No hint named them. |
| A Git deploy through `hostinger up` sends `overwrite: true`, after its own check that replacing content was agreed. | Covered by the existing notes: confirm the domain, `--dry-run` first. |
| `install_source` is a new setting, sent in the User-Agent. | Never set: no config file is read, and Pill passes no `HOSTINGER_INSTALL_SOURCE`. |

The node's `smoke_proxied_saas_clis_through_the_real_proxy` installed the pinned release as pill installs it (it answered `11.2.1`) and ran `vps data-centers list --format json --no-input` as a call from elsewhere in an isolated Linux sandbox (Linux 7.0, `Net::UserNetns`: a user and network namespace of the run's own, seccomp, Landlock and the exec allowlist), with a dummy credential, through the run's real proxy. Result: exit 3, HTTP 401 `Unauthenticated` from the Hostinger API, so the request and the profile's token both reached it.
