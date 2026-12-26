# Proxmox VE: audit

`dev.pill.proxmox` · package `0.1.0` · audited 2026-12-16.

| | |
|---|---|
| Upstream | https://github.com/ciroiriarte/pve-cli (community; not affiliated with Proxmox Server Solutions GmbH) |
| License | `Apache-2.0` |
| Program | `pc` (Go, cobra; a remote client of the Proxmox VE, PDM and PBS REST APIs, nothing installed on the nodes) |
| Pinned | `0.16.1` via `github_release` (tag `v0.16.1`, published 2026-11-26) |
| Catalog | `software_cloud` / `cloud_servers` · tier `open_source_cli` |
| Sign-in | `api_key_guided`: server address, token ID and optional certificate fingerprint as fields, token secret as a secret; tested with `config test-auth` (a live `GET /version`) |
| Runs | `any_node` on macos, linux, on a machine that reaches the Proxmox server |

## Why this program

The integration spec named `fivetwenty-io/proxmox-cli` (`pmx`, Apache-2.0) and asked for the best audited Apache-2.0 Go or Rust release binary if it fell short. It does:

- `pmx` `v0.8.3` (and every release back to `v0.7.10`) ships no `darwin_amd64` build: Intel Macs would get nothing.
- `pmx` reads its server, realm and token ID from named contexts in `~/.config/pmx/config.yml`; only the secret may come from a variable. A per-profile server address cannot reach it without a config file the contract has no field to render with a secret's reference.
- It is weeks old (created 2026-06, 1 star, no forks) with about ten releases in four weeks.

`ciroiriarte/pve-cli` (`pc`) `v0.16.1` is Apache-2.0 Go, ships all four platforms with a `checksums.txt`, and is configured entirely from variables, which is how pill hands a profile its values (`docs/configuration.md`, `internal/config/resolve.go`):

| Variable | From |
|---|---|
| `PVE_CLI_SERVER` | field `server` (a `url`: a LAN, tailnet or public `https://` address with its port) |
| `PVE_CLI_TOKEN_ID` | field `token_id` (`user@realm!name`) |
| `PVE_CLI_TOKEN_SECRET` | secret `token_secret` |
| `PVE_CLI_TLS_FINGERPRINT` | field `tls_fingerprint`, optional: pins a self-signed certificate's SHA-256 |

Flags outrank variables, so every flag that names another server, token, profile, context or trust is blocked (below). Corsinvest's `cv4pve-cli` (MIT, C#, listed on the Proxmox wiki) was the other candidate; it keeps the token in plain text in `~/.cv4pve/cli/config`, so it was not taken.

## Provenance

GitHub Releases `ciroiriarte/pve-cli` tag `v0.16.1` (`pve-cli_0.16.1_<os>_<arch>.tar.gz`); each archive holds `pc` at its root beside `LICENSE`, `NOTICE`, `README.md` and `completions/`.

Every SHA-256 below was computed from the downloaded file and matches both upstream `checksums.txt` and GitHub's release-asset digest.

| Platform | File | SHA-256 | Upstream sums | GitHub digest |
|---|---|---|---|---|
| `darwin_arm64` | `pve-cli_0.16.1_darwin_arm64.tar.gz` | `e6c123ef5f0a90dd7af097321d69dfe8480d6a697cc80db85bd84e7636eae965` | match | match |
| `darwin_x86_64` | `pve-cli_0.16.1_darwin_amd64.tar.gz` | `61a52c2adac6ac7d1b5f2b67f338126f0e5b4083cd4aae68c7616d5dbd5d0922` | match | match |
| `linux_x86_64` | `pve-cli_0.16.1_linux_amd64.tar.gz` | `23e8887b74949165e0bfdce73c5098832690cc6cda79ff70b8a370760ea8fe45` | match | match |
| `linux_arm64` | `pve-cli_0.16.1_linux_arm64.tar.gz` | `eddacddf4ee3765727f0b5e71224278034891f7de0480949f549a1bf98eacb01` | match | match |

## Telemetry and updates

None: no request but to the configured server, and `version` prints constants. `no_auto_update` is `true`; pill's baseline sets `DO_NOT_TRACK=1`, `NO_UPDATE_NOTIFIER=1`, `OTEL_SDK_DISABLED=1` and `DISABLE_TELEMETRY=1`.

## TLS

`pc` trusts the system CA, then a profile's CA file, then a pinned SHA-256 fingerprint (`PVE_CLI_TLS_FINGERPRINT`), then `--insecure`. A homelab's self-signed certificate is pinned by fingerprint from the profile's field (`openssl x509 -in /etc/pve/local/pve-ssl.pem -noout -fingerprint -sha256` on the node); `--insecure` is blocked, and `PVE_CLI_INSECURE` never reaches the program (no manifest may name it). In non-interactive runs `pc` never pins a certificate on its own.

## Profiles

`xdg_env`: the config (`$XDG_CONFIG_HOME/pve-cli/config.yaml`) and the plugin folder are the profile's own. Token auth needs no keyring; with `PVE_CLI_TOKEN_SECRET` set, the keyring is never read. The keyring is only for `auth login` and ticket (password) sign-ins, neither of which agents may run.

## Blocked subcommands

- `auth login`: writes a profile and stores a secret in the node user's OS keyring.
- `config set`, `config init`, `context use`: edit the profile's config file. Variables outrank it, so they cannot redirect a call, but a profile is set up only by its owner.
- `plugin`: lists `pc-<name>` executables. Blocking it stops discovery only (`plugin list`), not dispatch. Any first word that is not a built-in command runs `pc-<name>` from the profile's plugin folder or `PATH` if one exists (`internal/cli/plugin.go:91-147`), and:
  - `execPlugin` (`:144-147`) hands that program the whole `os.Environ()`, `PVE_CLI_TOKEN_SECRET` included;
  - `firstNonFlagArg` (`:123`) skips only words starting with `-`, so a flag's value can be taken for the plugin's name (`pc -o json ...` looks up `pc-json`).
  The profile's plugin folder holds nothing, and pill runs the program with the node's own `PATH`, so it reaches only a `pc-*` program the node user installed. Residual, kept as is. Proxmox is reachable from other machines and sandboxes by default, like every connected integration; a call from elsewhere may run only the integration's own program and its install folder, so a `pc-*` plugin from the node's `PATH` is refused there.

## Blocked flags (`runtime.blocked_flags`)

- `--server`: would send the profile's token to another host.
- `--token-id`, `--token-secret`, `--token-secret-ref`: another credential, a secret on argv, or one read from `env:NAME` or `keyring://service/key` (any entry of the node user's keyring).
- `--profile`, `--context`: another saved profile.
- `--insecure`, `--tls-fingerprint`: switch certificate checking off, or trust another certificate than the profile's.
- `--client-key-ref` (`access realm create|update`), `--password-ref` (`vm agent set-password`, `auth login`), `--token-ref` (`remote add|update`) and `--otp-ref` (`auth login`): each resolves its value through the same `config.ResolveSecretRef` as `--token-secret-ref` (`internal/cli/secret.go`, `access_realm.go:174`, `guest_extras.go:346`, `remote.go:140,191`, `config.go:443-447`), so `env:PVE_CLI_TOKEN_SECRET` or `keyring://<service>/<key>` would read the profile's own secret or any entry of the node user's keyring and send it to a guest, a realm or another server. Blocked everywhere. The plain flags they pair with (`--client-key`, `--password`, `--token`) take a value the caller already has and stay open.

`--provider pve|pdm|pbs` stays: it changes the API dialect against the same server. `pc vm agent exec` runs a command inside a guest through its QEMU agent; the safety notes say so.

## Network

The server is the member's own and has no fixed host, so `permissions.network` is left out, as for Nextcloud Files. The profile must run on a machine that reaches it (its LAN or tailnet).

## Triggers

None yet. `guests.status_changed`, a poll of `pc guest list -o json` (VMs and containers in one call), is held back.

- **It cannot run as a trigger does.** Pill runs a trigger confined, behind a proxy that dials public addresses on ports 80 and 443 alone. A Proxmox server is on a LAN or tailnet address, on port 8006.
- What it prints is safe to pass on: id, name, kind, node, status, sizes and tags. Run on the pinned v0.16.1 against a local stand-in for the API.

## Levels

Proxmox roles: Read-only is a token with `PVEAuditor`; Standard `PVEVMAdmin` and `PVEDatastoreUser` on the paths agents manage; Admin `Administrator`. With Privilege Separation, the token's own ACLs bound it below its user.

## Agent-managed nodes

`agent_hints.agent_managed_node` tells agents how to clone a cloud-init template, set its ephemeral key (`sshkeys`, URL-encoded), network and tag with `vm config --set`, start it, read its address from the guest agent, attach it with `agent_node_attach`, and stop and purge it at teardown. On a homelab, `outbound_join` fits best: the guest runs the join command `agent_node_attach` returns (a single-use token) and dials the hub, and nothing inbound opens; `ssh_tunnel` works where the hub reaches the LAN. Commands checked against `v0.16.1` (`README.md`, `docs/cookbook.md`, `internal/cli`): `vm list|clone|config --set|start|stop|delete --purge|snapshot create`, `vm agent network`, `ct`, `firewall rule add --vmid --set`, `api GET /cluster/nextid`, `config test-auth`.

## Advisories

OSV query for `Go:github.com/ciroiriarte/pve-cli@0.16.1` and the GitHub security advisories of `ciroiriarte/pve-cli` on 2026-12-16: none.

## Re-audit

Bump `install.version` and all four sums by hand; re-read `internal/cli/root.go` (global flags), `internal/config/resolve.go` (variables and their order), `internal/cli/plugin.go` and `internal/cli/config.go` for a new flag that names a server, credential or trust, or a new command that writes outside the profile.

## Hardening fixes (2026-12-16)

The four `*-ref` secret flags are blocked; the plugin dispatch's environment and name lookup are spelled out; the join step names the command `agent_node_attach` returns, not a hand-written flag; the agent passes the private key file's path, never its contents.

## Agent-managed nodes (2026-12-18)

Package `0.1.1`. Since `5c3f39dad4` the hub keeps one SSH key per project on the hub and shows only its public half (`hub_ssh_public_key`) to that project's threads through `agent_node_list`; `agent_node_attach` takes no key and no key path, dials public addresses only (never loopback, RFC 1918, CGNAT/Tailscale or link-local), and matches `integration_id` against the connection row, which keeps the catalog id (`proxmox`), not the manifest id (`dev.pill.proxmox`). The hint said otherwise, so this update aligns it. Guidance only: the install, sums, blocked subcommands and flags above are unchanged.

- **Transports: `outbound_join` only.** A Proxmox guest sits on a LAN or tailnet, which the hub's `ssh_tunnel` refuses to dial (it supersedes "`ssh_tunnel` works where the hub reaches the LAN" above). `ssh_key_setup` says a guest with a public address of its own would let in `hub_ssh_public_key` with no key passed, but the hint does not list `ssh_tunnel`.
- **Steps.** Clone, set `ciuser`, `ipconfig0`, `agent=1` and `tags` (the template needs `qemu-guest-agent`), `vm start --wait`, wait until `vm agent network` answers, then `agent_node_attach` (`integration_id proxmox`, `outbound_join`, `external_id <vmid>`). Its answer's `install` is a cloud-init whose `runcmd` has two lines, the install of `pill-node` then the join (`hub/src/agent_managed_nodes.rs` `cloud_init`); its `join` alone would exit 127 on a fresh guest. The agent runs the two lines in order, as returned, with `vm agent exec <vmid> -- sh -c '<line>'` (`internal/cli/guest_extras.go` line 296 at `v0.16.1`; the guest agent runs them as root). No `cicustom`: the PVE storage upload API takes `iso`, `vztmpl` and `import` only, never a snippet, so nothing the agent writes reaches `snippets/`. No container path: an LXC container has no guest agent, and the API has no exec for it. No `sshkeys`: nothing dials in.
- **Firewall** opens the workload's own ports only; nothing inbound for the join.
- Commands added: `vm agent exec`, `vm config --set agent=1`. Removed: `vm config --set sshkeys=`, `cicustom`, the `pc ct` line; `vm agent network` stays as the readiness check for `agent exec`.

## Agent-managed nodes: each `runcmd` command as one word (2026-12-18)

Package `0.1.2`. Each `runcmd` entry of the attach answer is a YAML list, `[sh, -c, "<command>"]`, with the command double-quoted, each `\` in it written `\\` and each `"` written `\"` (`hub/src/agent_managed_nodes.rs` `cloud_init`). The `vm agent exec` step now says to pass that `<command>` alone, unquoted and unescaped from YAML, as the one word after `sh -c`, rather than the whole entry or its quoted form, which `sh` would read as a list literal or a quoted string. Guidance only: the commands, blocked subcommands and flags above are unchanged.

## Agent-managed nodes: `api GET cluster/nextid` (2026-12-21)

Package `0.1.3`. The first step read the next free id with `pc api GET /cluster/nextid`. A proxied run (a sandbox thread's call) refuses a word that starts with `/` as a host path, so that step failed from anywhere but the machine that keeps the profile. It now names `cluster/nextid` with no leading `/`: the pinned `v0.16.1` adds it (`normalizePath`, `internal/provider/pve/pve.go` lines 287-292, called by `Raw` at line 242) and sends the same `GET /api2/json/cluster/nextid`. Guidance only: the commands, blocked subcommands and flags above are unchanged. Regression test: `crates/plugin/tests/agent_managed_nodes.rs`, `the_amn_3_and_4_hints_run_past_their_own_blocks`, which runs each word of the hint's commands through the runner's checks and the proxied path guard.
