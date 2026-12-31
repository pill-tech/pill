# Tailscale: audit

| | |
|---|---|
| Upstream | https://github.com/tailscale/tailscale (`tailscale`, Go) |
| License | `BSD-3-Clause` |
| Install | `system_binary`: the node's own `tailscale`, never installed by pill |
| Upstream release at audit | v1.106.5 (2026-12-11) |
| Runs | `local_host_only`, `requires_socket_gate: true`; reachable from other machines and sandboxes by default, running on this node |
| Sign-in | `none` (see Deviations) |
| Audited | 2026-12-13 |

## Why `system_binary` with no pinned version

The `tailscale` CLI talks to the node's `tailscaled` over its local socket
and must match that daemon's version. On macOS it ships inside the
Tailscale app; on Linux it comes with the daemon's package. A separately
pinned CLI would drift from the daemon. So pill installs nothing and
checksums nothing: it uses the binary the member installed with the
daemon.

Because the manifest names no version, the daily audit cannot compare it
with an advisory: it only reports the newest upstream release
(`upstream_repo`) for reference. Whether a node runs a vulnerable build is
for node health to check at runtime (`tailscale version` against the
latest release); that check belongs to the integration host, not this
manifest. Auditing the Go standard library compiled into any pinned binary
(`go version -m`, `govulncheck -mode=binary`) is a future audit step for
every Go tool in the catalog.

## Read-only posture

The integration is read-only. Allowed, as verified against v1.106.5's
command list: `status`, `ping`, `whois`, `netcheck`, `ip`, `dns status`,
`metrics`, `version` and `exit-node list`.

Blocked (`blocked_subcommands`, one word each, so every subcommand and
flag under them is covered):

| Blocked | Why |
|---|---|
| `up`, `set`, `configure` | `up --login-server/--auth-key/--force-reauth` re-homes the node; `set --webclient` exposes a management UI on port 5252, `set --ssh` enables Tailscale SSH, `set --auto-update` turns on self-update, `--advertise-exit-node/--advertise-routes` route others' traffic. |
| `down` | Cuts the node, and everything reaching it over the tailnet, off. |
| `login`, `logout`, `switch` | Change which account or tailnet the node belongs to (the switch guard). |
| `lock` | Tailnet Lock signing, disabling and key changes. |
| `serve`, `funnel`, `web`, `service` | Inbound listeners; `funnel` is a public tunnel. |
| `cert` | Fetches TLS certificates and keys for the node's names. |
| `ssh`, `nc` | Open connections out from the node to peers. |
| `file`, `drive` | Send and receive files; share folders with the tailnet. |
| `id-token` | Mints OIDC identity tokens for the node. |
| `debug` | Developer subcommands, several of which change daemon state. |
| `update` | Self-update of the client. |

`capability_tiers` is `["read_only"]` only.

## Checks

- **Runs on its node.** `local_host_only`: every call runs on this node,
  against its own daemon. Like every connected integration, threads on other
  nodes and in sandboxes reach it through the hub by default; the owner turns
  that off with the "Other machines and sandboxes" switch in Settings.
  `requires_socket_gate: true` makes each project's access to the daemon
  socket its own grant.
- **No telemetry knobs.** The CLI has no telemetry or update-check
  variables of its own; pill's zero-telemetry baseline applies.
- **Network.** None from the CLI itself: it only talks to the local daemon.
- **Socket paths (`permissions.files`).** Linux `tailscaled`:
  `/var/run/tailscale/tailscaled.sock`. macOS with the open-source
  `tailscaled`: `/var/run/tailscaled.socket`. The macOS Tailscale app (App
  Store and standalone) does not use a file socket: its bundled CLI finds
  the app's local IPC endpoint itself, so there is no extra path to grant.
- **Triggers.** One poll of `status --json` ([Triggers](#triggers)).

## Triggers

One poll of the local daemon. No webhook.

| Trigger | Command | Every | Known by |
|---|---|---|---|
| `peers.online_changed` | `tailscale status --json` | 30 s | `ID`; watches `Online` |

- **It can run.** A trigger runs confined, with no unix socket, unless its manifest says it needs what is the host's own: `local_host_only` or `macos_node_only`, files of the host's (`permissions.files`) or an OS permission (`trigger_confined`, `crates/hub/src/integrations/routine_triggers.rs`). This one is `local_host_only` and names the daemon's sockets. So it runs on the host itself, as every call of this integration does, and only there.
- **Where it was read.** `Status` and `PeerStatus` in `ipn/ipnstate/ipnstate.go` and `cmd/tailscale/cli/status.go`. `Peer` is a map by public key, read with `items_key_field`; `null` for no peers. Run on 1.106.6 (Linux) with a daemon that was not signed in: exit 0, `"Peer": null`. No tailnet was joined, so a list of machines was read from source alone.
- **Signed out is not gone** (`emit_removed: false`). Signing out or switching profile here clears the list (`resetForProfileChangeLocked`, `ipn/ipnlocal/local.go`, 1.106.6). As a removal, every machine would leave and then come back. So one no longer listed is no event, and a machine taken off the tailnet isn't told. `tailscale down` doesn't clear the list: it keeps the states known last, so nothing is told while it is down.
- **Quit is a failure, not a state.** With the app quit or the daemon stopped, `tailscale status --json` fails. Five failed polls in a row stop the trigger, about 8 minutes at this pace, and a stopped routine stays off until someone turns it on again: Tailscale coming back doesn't. The description says so.
- **A list that starts empty.** Signed out at the first poll, nothing is what is noted, so every machine is `added` after sign-in. After a switch to another tailnet, so is each machine of that one not seen before.
- **What Pill reads.** `field_allowlist` names the ID, names, system, `Online` and `LastSeen`. Public and SSH host keys, addresses, endpoints, routes, users and capabilities are left out.
- Tailscale says this format may change between releases, and the member's own version runs. A `Peer` that moved fails the poll. `Online` missing from every machine would read as each going from true to nothing, once.

## Known gaps and design notes

- **`auth.flow` is `none`, not `local_permission`.** `local_permission`
  requires one of the schema's OS permissions (`full_disk_access`,
  `automation`, `accessibility`, `contacts`, `calendars`), and the
  Tailscale CLI needs none of them. Naming one would make setup ask the
  member for a permission the tool does not use. What it does need, access
  to the local daemon's socket, is expressed by `requires_socket_gate`.
  If the schema adds a `daemon_socket` permission, switch to
  `local_permission` then.

## Re-audit

Compare the node's `tailscale version` with the release the daily audit
reports; update the daemon through Tailscale's own channel, never through
pill. The contract blocks commands; it cannot allow only some, so each new
Tailscale release needs its command list read again and any new command
that changes or exposes the node added to `blocked_subcommands`.

## Windows (added 2026-12-27)

The Windows installer puts `tailscale.exe` in `C:\Program Files\Tailscale` and on the system `PATH`, where Pill finds it; it reaches the service over its local named pipe. Read-only there too: the same subcommands are blocked.

Not yet run on a Windows machine with Tailscale: read from its source. On one without it (Windows 11, 2026-12-27) Pill says it is not on this machine and to install it.
