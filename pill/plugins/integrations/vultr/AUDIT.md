# Vultr: audit

`dev.pill.vultr` · package `0.1.0` · audited 2026-12-16.

| | |
|---|---|
| Upstream | https://github.com/vultr/vultr-cli (official, Vultr) |
| License | `Apache-2.0` |
| Program | `vultr-cli` (Go, cobra + viper, `govultr` v3) |
| Pinned | `3.12.0` via `github_release` (tag `v3.12.0`, published 2026-12-01) |
| Catalog | `software_cloud` / `cloud_servers` · tier `open_source_cli` |
| Sign-in | `api_key_guided`: `VULTR_API_KEY`, tested with `account info -o json` |
| Runs | `any_node` on macos, linux · level `standard` only |

## Provenance

GitHub Releases `vultr/vultr-cli` tag `v3.12.0` (`vultr-cli_v3.12.0_<os>_<arch>.tar.gz`, macOS spelled `macOs`); each archive holds `vultr-cli` at its root.

Every SHA-256 below was computed from the downloaded file and matches both upstream `vultr-cli_v3.12.0_checksums.txt` and GitHub's release-asset digest.

| Platform | File | SHA-256 | Upstream sums | GitHub digest |
|---|---|---|---|---|
| `darwin_arm64` | `vultr-cli_v3.12.0_macOs_arm64.tar.gz` | `8ffe0bf3cfc825c9fa9f768ebd470d0959c4e563cafc4066ee7ed9e6a60ceaed` | match | match |
| `darwin_x86_64` | `vultr-cli_v3.12.0_macOs_amd64.tar.gz` | `912338988ad9e5bb1e2f38726c96aa0f1a89214a348dda88463a501417a55aa3` | match | match |
| `linux_x86_64` | `vultr-cli_v3.12.0_linux_amd64.tar.gz` | `18f33787c77caea7df3509237c52b991ea900295abc1f091483452f52bda7968` | match | match |
| `linux_arm64` | `vultr-cli_v3.12.0_linux_arm64.tar.gz` | `9cac36ad8ff8e8ef3dc7aad959b520bcbe537f76f0461b608ced68285fe643b9` | match | match |

## Telemetry and updates

None. The source at `v3.12.0` makes no request but to the Vultr API through `govultr` (base URL fixed to `https://api.vultr.com`, no flag or variable moves it), and `version` prints a constant. `no_auto_update` is `true`; pill's baseline also sets `DO_NOT_TRACK=1`, `NO_UPDATE_NOTIFIER=1`, `OTEL_SDK_DISABLED=1` and `DISABLE_TELEMETRY=1`.

## Config file and profiles

`cmd/root.go` binds `VULTR_API_KEY` (viper env prefix `vultr`) and reads a YAML config from `--config`, defaulting to `os.UserConfigDir()/vultr-cli.yaml` or `~/.vultr-cli.yaml`. On macOS `UserConfigDir` is `~/Library/Application Support`, outside the profile's XDG folders, and `~/.vultr-cli.yaml` is the node user's. So `runtime.args` pins `--config=` (empty): `initConfig` returns before reading any file, and the profile's `VULTR_API_KEY` is the only credential in play. A caller's own `--config` is blocked (`runtime.blocked_flags`).

## Blocked flags (`runtime.blocked_flags`)

- `--config` (global): would read another config file, and with it another `api-key`.

No other flag reaches another host or loads code. `instance create --userdata-file` and `script create --script-file` read a local file the caller names: that is their job (cloud-init, startup scripts).

## Webhooks and listeners

None. The manifest declares no triggers, and no subcommand opens an inbound listener or tunnel.

## Triggers

None yet. `instances.status_changed`, a poll of `vultr-cli instance list -o json`, is held back.

- Vultr's API schema gives each listed instance a `default_password`, readable for ten minutes after it is made, and a `kvm` link to its console. `govultr`'s `Instance` has both, and `vultr-cli` prints the whole of it (`cmd/instance/printer.go`, v3.12.0), with no flag that leaves a field out.
- A trigger hands the whole item on in `snapshot`, so the event for a new instance could carry its root password into a routine. It waits until a trigger can name the fields it passes on.

## Levels

Vultr API keys are not scoped: a key reaches all its (sub-)user may. `capability_tiers` is `["standard"]`; the sign-in hint points the member at a sub-user with only the permissions agents need, and an IP-restricted key.

## Agent-managed nodes

`agent_hints.agent_managed_node` tells agents how to make an instance with an ephemeral SSH key and cloud-init (`--userdata-file`), firewall SSH to the hub, attach it with `agent_node_attach` (`ssh_tunnel` or `outbound_join`), hand it to a dedicated session and tear it down (`instance delete`). Every command named there was checked against the `v3.12.0` source: `ssh-key create --name --key`, `instance create --region --plan --os --label --host --ssh-keys --userdata-file --tags --firewall-group`, `instance get`, `firewall group create --description`, `firewall rule create <group> --protocol --port --ip-type --subnet --size`, `plans list`, `os list`, `regions list`.

## Advisories

No GitHub security advisories on `vultr/vultr-cli`; OSV has no record for `github.com/vultr/vultr-cli/v3` at `v3.12.0` (2026-12-16).

## Re-audit

Bump `install.version` and all four sums by hand; re-read `cmd/root.go` (config and env binding) and `pkg/cli` (client and base URL) for a new endpoint override or update check.

## Agent-managed nodes (2026-12-18)

Package `0.1.1`. Since `5c3f39dad4` the hub keeps one SSH key per project on the hub and shows only its public half (`hub_ssh_public_key`) to that project's threads through `agent_node_list`; `agent_node_attach` takes no key and no key path, dials public addresses only (never loopback, RFC 1918, CGNAT/Tailscale or link-local), and matches `integration_id` against the connection row, which keeps the catalog id (`vultr`), not the manifest id (`dev.pill.vultr`). The hint said otherwise, so this update aligns it. Guidance only: the install, sums, blocked subcommands and flags above are unchanged.

- **Key.** The agent reads `hub_ssh_public_key`, reuses the account key with the same public key (`ssh-key list`), else registers it once (`ssh-key create --name pill-<project> --key`, `cmd/sshkeys/sshKeys.go` lines 182-184 at `v3.12.0`).
- **Teardown** drops `ssh-key delete`; `instance delete` and `firewall group delete` stay.
- **Attach** names `integration_id vultr`, `ssh.host <main_ip>`, `ssh.user root`, no key.
- Commands added: `ssh-key list`. Removed: `ssh-key delete`.

## Agent-managed nodes: cloud-init as text (2026-12-18)

Package `0.1.2`. `integration_exec` passes argument words alone: no file the agent writes is where a run reads, and no stdin reaches the program. The create step named `--userdata-file <cloud-init.yaml>`, a path no run could read, so it now passes the cloud-init text itself: `instance create ... --userdata '<cloud-init text>'`, and `cloud_init_flag` is `--userdata`. `--userdata-file` stays allowed (see Blocked flags above) for a caller with a file of its own.

- **Checked against `v3.12.0`.** `instance create` takes `--userdata` / `-u` ("plain text userdata") and `--userdata-file` as mutually exclusive flags (`cmd/instance/instance.go` lines 426-437); vultr-cli base64-encodes the plain text itself before the API call (lines 353-356, `userdata.NewUserDataFromString(...).Base64Encode()`), so the agent passes the cloud-init as written, never pre-encoded. The pinned binary's `instance create --help` lists `--userdata`, and a parse of the hint's create command with a dummy key reaches the API call (no unknown flag).
- **Blocks held.** No word of the create command names a file or a path, the plain cloud-init text included: each clears the path guard a proxied run applies (`crates/plugin/tests/agent_managed_nodes.rs`, `the_amn_1_hints_pass_their_cloud_init_as_text`). The blocked subcommands and flags above are unchanged.
- Commands changed: `instance create --userdata-file` is now `--userdata`.
