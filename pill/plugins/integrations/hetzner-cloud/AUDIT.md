# Hetzner Cloud: audit

`dev.pill.hetzner-cloud` · package `0.1.0` · audited 2026-12-13.

| | |
|---|---|
| Upstream | https://github.com/hetznercloud/cli |
| License | `MIT` |
| Program | `hcloud` |
| Pinned | `1.72.1` via `github_release` |
| Catalog | `development` / `cloud_infra` · tier `open_source_cli` |
| Sign-in | `api_key_guided` |
| Runs | `any_node` on macos, linux |

## Provenance

GitHub Releases `hetznercloud/cli` tag `v1.72.1` (`hcloud-<os>-<arch>.tar.gz`); archive holds `hcloud`.

Every SHA-256 computed from the downloaded file matches upstream `checksums.txt` and GitHub's release-asset digest.

| Platform | File | SHA-256 | Upstream sums | GitHub digest |
|---|---|---|---|---|
| `darwin_arm64` | `hcloud-darwin-arm64.tar.gz` | `d29d66796fb8f85055cac6e9c164bdb0503309127e795f156db9cf24b08c11db` | match | match |
| `darwin_x86_64` | `hcloud-darwin-amd64.tar.gz` | `9a64c6b91d3448d330c9bd0c75483b04af4d0391a3a73423227d880f6edf545d` | match | match |
| `linux_x86_64` | `hcloud-linux-amd64.tar.gz` | `5b2fa697a333166b316444524d0e3763c9f94240d079acdef9519666c6a74a10` | match | match |
| `linux_arm64` | `hcloud-linux-arm64.tar.gz` | `679a7a1bf8b59d4a4c4228e0f9c7ef59c0f2e5e85fd9d12a52fba3687a89ff24` | match | match |

## Telemetry and updates

No telemetry or update check.

`no_auto_update` is `true`; pill's baseline also sets `DO_NOT_TRACK=1`, `NO_UPDATE_NOTIFIER=1`, `OTEL_SDK_DISABLED=1` and `DISABLE_TELEMETRY=1`. No `env_overrides` entry touches TLS, proxies or certificates.

## Blocked subcommands

`context create|use|delete|rename|unset` and `config set|add|remove|unset`. hcloud's config file is shared (see Profiles), so none of these may change it; `context create` would also write the token in plain text.

## Webhooks and listeners

None. No subcommand it allows opens an inbound listener or tunnel.

## Triggers

One poll. No webhook.

| Trigger | Command | Every | Known by |
|---|---|---|---|
| `servers.status_changed` | `hcloud server list -o json` | 60 s | `id`; watches `status` |

- **A list compared with the last one.** The first poll takes note; then each item is `added`, `changed` or `removed`. A removal has only `previous`, so a filter on `current` or `snapshot` never passes one on. Over 1,000 items the poll fails rather than miss any.
- **Every page is read** (`AllWithOpts`), and an empty project prints `[]`. Run on the pinned 1.72.1 against a local stand-in for the API.
- The whole item reaches whoever waits on it in `snapshot`, as it reaches an agent that runs the command. It stays on the routine's run; the machine keeps only the watched fields.

## Profiles

Each profile gets its own `HCLOUD_TOKEN` from pill's keystore, and that variable takes precedence over any saved context. The config file is **not** per profile: hcloud always reads `~/.config/hcloud/cli.toml` under the node user's home (`internal/state/config/config_unix.go`), on macOS and Linux alike. It is shared by every profile and by the node user's own hcloud. Preferences there, such as `endpoint`, still apply to every profile, so the commands that edit it are blocked. A per-profile config (`HCLOUD_CONFIG`) needs a manifest field the contract does not have yet.

## Advisories

OSV query for `Go:github.com/hetznercloud/cli@1.72.1` on 2026-12-13: no known vulnerabilities.

## Notes

- `permissions.network` lists `api.hetzner.cloud` (Cloud API) and `api.hetzner.com` (hcloud's `hetzner-endpoint` for the newer Hetzner API).

## Sign-in sheet (2026-12-14)

The key keeps its keystore name, variable and page. It gains the sign-in sheet's own words where it has them: the vendor's name for the key, the step title and where to look on the page (`create_label`, `create_note`), and the vendor's own permission names per level (`permissions`).

## Blocked flags (`runtime.blocked_flags`)

The runner refuses these flags when a caller passes them, before anything starts: a one-letter flag inside any short-flag cluster (case-sensitive), a longer flag by its exact name before `=` in any ASCII case, and a scoped flag wherever its subcommand runs, also behind leading flags and after `--`. Pinned `runtime.args` and the runner's profile flag are never refused. A CLI's own aliases, abbreviated long flags, camelCase spellings and `@file` response files are matched only where they are listed here by name. `test_args`, `login_args` and triggers pass (`crates/plugin/tests/builtin_blocked_flags.rs`).

- `--config` (global)
- `--context` (global)
- `--endpoint` (global)
- `--hetzner-endpoint` (global)

Verified against hcloud 1.72.1 (`hcloud --help`, `internal/state/config/options.go`): `--config`, `--context`, `--endpoint` and `--hetzner-endpoint` are global flags with no short forms. `--config` would read another config file and `--context` select another saved context; `--endpoint` / `--hetzner-endpoint` would send the profile's `HCLOUD_TOKEN` to another host, so they are blocked with them. `context` and `config` the subcommands are words, not flags (their writes stay in `blocked_subcommands`). Residual: `--debug-file` writes a file where the caller says.

## Calls from elsewhere (re-audit, 2026-12-16)

Verdict: **KEPT to the owner's switch after review and the macOS smoke (below)**; the first pass had it **PROMOTED** (`proxy_allowed` left unset until the live smoke). Read against `hetznercloud/cli` tag `v1.72.1` (refs are `internal/...`) and its `hcloud-go/v2 v2.54.0`.

**Bar 1, egress.** `api.hetzner.cloud` and `api.hetzner.com` are hcloud-go's `Endpoint` / `HetznerEndpoint` defaults (`state/config/options.go` lines 118-131, applied in `state/state.go` lines 78-85). Exact hosts, no wildcard; `--endpoint` / `--hetzner-endpoint` stay blocked. No change.

**Bar 2, credential printing.** `HCLOUD_TOKEN` is the `token` option, marked sensitive (`state/config/options.go` lines 93-99). `hcloud config get token --allow-sensitive` and `config list --allow-sensitive` print it (`cmd/config/get.go` lines 27, 52-55; `cmd/config/list.go` lines 29, 59), and `context list -o json --allow-sensitive` prints every saved context's token (`cmd/context/list.go` lines 42, 80-82), which is not a Pill secret and so not scrubbed. New block: the flag `--allow-sensitive` (global; cobra takes no abbreviations), which closes all three. `--debug` stays allowed: hcloud-go replaces `Authorization` with `REDACTED` before dumping (`hcloud/client_handler_debug.go` line 28). `inference token create` prints a newly minted inference key (`cmd/inference/token/create.go` lines 66-86): blocked (`token` and its alias `tokens`, `token/token.go` line 13-14). Residual by design: `server request-console`, `server reset-password` and `server enable-rescue` print a server's console or root password, data the token's own project scope covers.

**Bar 3, local escapes.** `server ssh` execs `ssh` with caller options (`cmd/server/ssh.go` lines 25, 63): refused at exec now, and blocked (with the `servers` alias, `cmd/server/server.go` line 13) so nothing runs before the spawn. `server vnc-port-forward` listens on a local port, `--address` choosable (`cmd/server/vnc_port_forward.go` lines 25, 34, 59-60): blocked, both spellings. No plugin, update, login, browser or build path exists in the source (`exec.Command` only in `ssh.go`; `net.Listen` only in `vnc_port_forward.go`). `block_dotted_flags: true` (no hcloud flag name holds a `.`).

**Bar 4, smoke.** `hcloud location list -o json` with a dummy 64-character token: expect `unauthorized` (HTTP 401) from `api.hetzner.cloud`.

**Bar 5, new blocks for regression tests.**
- `blocked_subcommands`: `server ssh`, `servers ssh`, `server vnc-port-forward`, `servers vnc-port-forward`, `inference token create`, `inference tokens create`.
- `blocked_flags`: `--allow-sensitive` (global).
- `block_dotted_flags`: `true`.
- Must still pass: `test_args`, `server list -o json`, `context list`, `config get endpoint`.
- Must be refused: `config get token --allow-sensitive`, `context list -o json --allow-sensitive=true`, `server ssh web1`, `servers vnc-port-forward web1`, `inference tokens create --name x --type t`.

### Live Linux proxy smoke

The node's `smoke_proxied_saas_clis_through_the_real_proxy` installed the pinned release as pill installs it and ran `location list -o json` as a call from elsewhere in an isolated Linux sandbox (Linux 7.0, `Net::UserNetns`: a user and network namespace of the run's own, seccomp, Landlock and the exec allowlist), with a dummy credential, through the run's real proxy. Result: exit 1, `the token you have provided is invalid (unauthorized)` from the Hetzner API. Verdict: promoted at first; returned to the owner's switch after the macOS smoke (below).

### Kept to the owner's switch (macOS smoke and `hcloud api`)

- `proxy_allowed` is off again: on macOS `hcloud` opens `$HOME/.config/hcloud/cli.toml` whatever `XDG_CONFIG_HOME` says, which the Seatbelt profile denies (`EPERM`); pointing an `extra_dir_envs` folder there makes it a folder (`is a directory`). A profile variable naming the file (`HCLOUD_CONFIG`) is a follow-up.
- `hcloud api [-X METHOD] <path>` (`internal/cmd/api/api.go` lines 21-62, `cli/root.go` line 81) is a raw passthrough to the fixed Cloud API host: any Cloud action the token may take, past any Cloud-side block. Bounded by the token's own project and permissions; inference tokens are served from `api.hetzner.com`, which `inference token(s) create` blocks by name.
- The hardening blocks stay for the owner's own agents.

## Agent-managed nodes (2026-12-16)

Package `0.3.0` adds `agent_hints.agent_managed_node`: how an agent makes a server with an ephemeral SSH key and cloud-init (`--user-data-from-file`), puts it behind a firewall that allows SSH from the hub, attaches it with `agent_node_attach` (`ssh_tunnel` or `outbound_join`), hands it to a dedicated session, and deletes it with its key and firewall at teardown. It is guidance told to agents and grants nothing: the install, sums, blocked subcommands and flags above are unchanged. Commands named there, against hcloud 1.72.1: `server-type list`, `image list --type system`, `location list`, `ssh-key create --name --public-key-from-file`, `firewall create --name`, `firewall add-rule --direction --protocol --port --source-ips`, `server create --name --type --image --location --ssh-key --firewall --user-data-from-file --label`, `server describe`, `server delete`, `ssh-key delete`, `firewall delete`.

## Unblocked: a config file of each profile's own (2026-12-16)

Verdict: **PROMOTED** (`proxy_allowed: true`), confirmed by the macOS Seatbelt smoke below. Read at `hetznercloud/cli` tag `v1.72.1`.

- **Root cause of the macOS `EPERM`.** hcloud's default config path is `filepath.Join(usr.HomeDir, ".config", "hcloud", "cli.toml")` from `user.Current()` (`internal/state/config/config_unix.go` lines 10-19), the passwd entry's home, not `$HOME` or `XDG_CONFIG_HOME`. That is so on Linux too (the file is `//go:build !windows`): every profile, and the node's own user, shared one file there.
- **The fix: `profiles.file_envs: { "HCLOUD_CONFIG": "hcloud/cli.toml" }`.** The `config` option is a flag and an environment variable (`OptionFlagPFlag|OptionFlagEnv`, `internal/state/config/options.go` lines 84-91), named `HCLOUD_` + its name upper-cased (`options.go` line 472) and bound to viper (`config.go` line 93). `Read` takes it first (`config.go` line 109) and falls back to the default path only when it is empty (lines 120-125), on macOS and Linux alike. Pill makes `<profile>/hcloud/` (`0700`) before every run and never makes the file; hcloud writes it on `context create` (blocked) with `os.MkdirAll(dir, 0750)` (`config.go` line 205), so in practice it stays absent and the token comes from `HCLOUD_TOKEN`.
- **Hardening kept.** `--config` stays blocked, so a caller cannot point it elsewhere; `--context`, `--endpoint`, `--hetzner-endpoint`, `--allow-sensitive`, `block_dotted_flags`, `server ssh`, `vnc-port-forward`, `inference token(s) create`, `config set|add|remove|unset` and every `context` write stay as they were. `safety_notes` no longer says the config file is shared.
- **Residual (unchanged).** `hcloud api [-X METHOD] <path>` is a raw passthrough to the fixed Cloud API host, bounded by the token's own project and permissions.
- **Regression test.** `crates/plugin/tests/integration_manifest.rs`, `hetzner_and_azure_each_keep_their_config_in_a_profile_path_of_their_own`: `HCLOUD_CONFIG` is `<profile>/hcloud/cli.toml`, its folder made and the file not, and `--config` / `--context` still refused.
- **Live Linux smoke** (isolated Linux sandbox, `Net::UserNetns`, the run's real proxy, commit `359986c`): `location list -o json` with a dummy 64-character token, exit 1, `the token you have provided is invalid (unauthorized)` from the Hetzner API; the profile's `hcloud/` folder made and no `cli.toml` written.
- **macOS Seatbelt smoke** (`hcloud` 1.72.1 `darwin_arm64`, the Seatbelt profile with `com.apple.SecurityServer`, Keychain and DNS Mach lookups denied and `$HOME` unreadable): `CONNECT api.hetzner.cloud:443`, `invalid (unauthorized)`, `<profile>/hcloud/` made, no `cli.toml`, no `EPERM`.

## Agent-managed nodes (2026-12-18)

Package `0.3.1`. Since `5c3f39dad4` the hub keeps one SSH key per project on the hub and shows only its public half (`hub_ssh_public_key`) to that project's threads through `agent_node_list`; `agent_node_attach` takes no key and no key path, dials public addresses only (never loopback, RFC 1918, CGNAT/Tailscale or link-local), and matches `integration_id` against the connection row, which keeps the catalog id (`hetzner-cloud`), not the manifest id (`dev.pill.hetzner-cloud`). The hint said otherwise, so this update aligns it. Guidance only: the install, sums, blocked subcommands and flags above are unchanged.

- **Key.** The agent reads `hub_ssh_public_key`, reuses the account entry whose public key or fingerprint matches (`ssh-key list`), else registers it once as `pill-<project>` (`ssh-key create --name --public-key --label`; `--public-key` and `--public-key-from-file` are mutually exclusive, `internal/cmd/sshkey/create.go` lines 19-29 at `v1.72.1`). Hetzner refuses the same public key twice in a project, so a per-server entry could not work.
- **Teardown** drops `ssh-key delete`: the shared entry stays for the project's other servers. `server delete` and `firewall delete` stay.
- **Attach** names `integration_id hetzner-cloud`, `ssh.host`, `ssh.user root`, no key.
- Commands added: `ssh-key list`, `ssh-key create --public-key --label`. Removed: `ssh-key create --public-key-from-file`, `ssh-key delete`.

## Agent-managed nodes: `ssh_tunnel` only (2026-12-18)

Package `0.3.2`. `integration_exec` passes argument words alone: no file the agent writes is where a run reads, no stdin reaches the program, and a proxied run (this package is proxy-allowed) refuses a `file:/` word or a path. hcloud reads server user data only from a file or stdin, so no cloud-init can reach a server made through a run. The create step named `--user-data-from-file <cloud-init.yaml>`, which could not work.

- **Checked against `v1.72.1`.** `server create` offers `--user-data-from-file` alone ("Read user data from specified file (use - to read from stdin)", `internal/cmd/server/create.go` line 68; read in `buildUserData`, lines 201-230); there is no inline user-data flag. The pinned binary's `server create --help` lists `--user-data-from-file` and no other user-data flag.
- **Transports: `ssh_tunnel` only.** `outbound_join` needs the attach answer's install cloud-init (or its two lines run in the guest), and nothing reaches a fresh server through a run but its SSH key, so the hint drops `outbound_join` from `transports` and drops `cloud_init_flag`. `ssh_tunnel` needs no cloud-init: the server is made with the project's key (`--ssh-key`), and the hub dials it, installs `pill-node` and joins it over SSH. A caller who has hcloud in a shell of their own may still pass a file; the hint does not tell agents to.
- **Steps.** `server create` without user data; the wait step no longer waits for cloud-init; the firewall needs only 22 inbound from the hub. Every command left in the hint clears the path guard (`crates/plugin/tests/agent_managed_nodes.rs`, `the_amn_1_hints_pass_their_cloud_init_as_text`). The blocked subcommands and flags above are unchanged.
- Commands changed: `server create --user-data-from-file` removed.
