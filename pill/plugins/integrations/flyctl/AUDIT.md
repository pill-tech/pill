# Fly.io: audit

`dev.pill.flyctl` · package `0.1.0` · audited 2026-12-13.

| | |
|---|---|
| Upstream | https://github.com/superfly/flyctl |
| License | `Apache-2.0` |
| Program | `flyctl` |
| Pinned | `0.5.33` via `github_release` |
| Catalog | `development` / `deployment` · tier `open_source_cli` |
| Sign-in | `device_code` in the browser (default), or `api_key_guided` |
| Runs | `any_node` on macos, linux |

## Provenance

GitHub Releases `superfly/flyctl` tag `v0.5.33` (`flyctl_0.5.33_<OS>_<arch>.tar.gz`); archive holds `flyctl`.

Every SHA-256 computed from the downloaded file matches `flyctl_0.5.33_checksums.txt` and GitHub's release-asset digest.

| Platform | File | SHA-256 | Upstream sums | GitHub digest |
|---|---|---|---|---|
| `darwin_arm64` | `flyctl_0.5.33_macOS_arm64.tar.gz` | `84b779ff94950c996f39d5978eed7418eab8d127e917168903e54cd5d5e23305` | match | match |
| `darwin_x86_64` | `flyctl_0.5.33_macOS_x86_64.tar.gz` | `cc07c2f30c2fc7043438f6491be59d850c601a074f4fc3551f438351bae2721e` | match | match |
| `linux_x86_64` | `flyctl_0.5.33_Linux_x86_64.tar.gz` | `56468699d01cdc278ad5b6269e7f5f74bc0ab63863f96c4c1b8f0873881d6a57` | match | match |
| `linux_arm64` | `flyctl_0.5.33_Linux_arm64.tar.gz` | `bdc103ea44b3db4f09321fec49991616a65ad16d2ac22d8e3270eca6463ad036` | match | match |

## Telemetry and updates

flyctl auto-updates itself (`auto_update` defaults to true) and checks for updates; `FLY_NO_UPDATE_CHECK=1` disables both paths (`internal/update/update.go` `Check()`, `internal/command/command.go`). Three more reporting paths, each switched off in `env_overrides`:

- **Usage metrics** go to `flyctl-metrics.fly.dev`. `FLY_SEND_METRICS=0` disables them (`internal/config/config.go`; the variable is applied after the config file). The hidden `metrics send` subcommand is blocked.
- **Synthetics agent.** The background Fly agent runs HTTP checks for Fly.io and reports to `flynthetics.fly.dev`, on by default (`internal/command/settings/synthetics.go`, `internal/metrics/synthetics/synthetics.go`, started from `agent/server/server.go`). `FLY_SYNTHETICS_AGENT=0` overrides the saved setting (`config.go`), and the agent inherits it because it is started with the caller's environment (`agent/start.go`). `synthetics` (foreground agent) and `settings synthetics` are blocked.
- **OTLP deploy traces.** `deploy` and `launch` always call `tracing.InitTraceProvider`, which by default exports spans with the user's token to `https://fly-otel-collector-prod.fly.dev/v1/traces` (`internal/tracing/tracing.go`). Neither `FLY_SEND_METRICS` nor Pill's `OTEL_SDK_DISABLED=1` gates it: the exporter is built directly, and Go `otel/sdk` does not read `OTEL_SDK_DISABLED`. The only switch is `FLY_TRACE_COLLECTOR_URL`. Any other value sends to `<value>:4318` over plain HTTP **without** the authorization header. `FLY_TRACE_COLLECTOR_URL=0` points the exporter at `0:4318`, which is this machine, so spans never reach Fly and carry no token. With nothing listening there, export fails locally and the command carries on.

`no_auto_update` is `true`; pill's baseline also sets `DO_NOT_TRACK=1`, `NO_UPDATE_NOTIFIER=1`, `OTEL_SDK_DISABLED=1` and `DISABLE_TELEMETRY=1`. No `env_overrides` entry touches TLS, proxies or certificates.

## Blocked subcommands

- `version upgrade` (alias `update`), `settings autoupdate` and `settings analytics`: self-update and telemetry switches.
- `proxy` and `machine api-proxy`, with the `machine` aliases `machines` and `m` (`internal/command/machine/machine.go`): local proxies. `api-proxy` can bind `0.0.0.0` (`machine/proxy.go`).
- The whole `mcp` group: `server`, `proxy` and `wrap` listen. `add`, `remove` and `migrate` edit MCP client configs. `inspect` runs `npx @modelcontextprotocol/inspector@latest`, which is unpinned code (`mcp/proxy.go`).
- `setup`: `setup agent` writes `~/.claude.json`, `~/.cursor/mcp.json`, `~/.codex/config.toml` and other agents' configs (`internal/command/setup/agent.go`).
- `skills`: installs, updates and removes agent skills.
- `auth login`, `auth logout`: the profile's own sign-in, its owner's to run in setup, never an agent's (see "Browser sign-in").
- `mpg proxy`, `redis proxy` and `sprites proxy` (group alias `sprite`): local port forwards to Managed Postgres, Redis and sprites (`internal/command/mpg/proxy.go`, `redis/proxy.go`, `sprites/sprites.go`), the same class as `proxy`.
- `synthetics`, `settings synthetics` and `metrics`: the synthetics agent and the hidden metrics sender (see Telemetry).

## Webhooks and listeners

Every known listener and tunnel subcommand is blocked (`proxy`, `machine`/`machines`/`m api-proxy`, `mpg`/`redis`/`sprites`/`sprite proxy`, `mcp`). One known escape: `ssh console`, `console` and similar commands start Fly's WireGuard agent (`flyctl agent run`) with `Setpgid: true` (`agent/start.go`, `internal/cmdutil/cmd_unix.go`). It leaves the runner's process group and keeps running after the call. It is an outbound WireGuard client, not a listener. Handling process-group escapes is tracked as follow-up runtime work. `safety_notes` says so.

## Triggers

One poll of one app. No webhook.

| Trigger | Command | Every | Known by |
|---|---|---|---|
| `releases.new` | `flyctl releases -a {param:app} --json` | 60 s | `ID`, newest first |

- **Output** is an array of the newest 25 releases, `[]` when there are none, whose names start with a capital (`internal/command/apps/releases.go`). It is one request to `api.fly.io`, for the version, status, description, user and image of each. Run on the pinned 0.5.33 against a local stand-in for the API.
- **A release's `Status` is the one it had when first seen**: its later success or failure is no new event.
- **Needs Standard.** `--json` is blocked on `releases` at Read-only (see "Read-only"), so neither a routine nor a live subscription polls it there.
- **Never `status --json`.** It prints each Machine's `config`, its `env` and its files' contents included, in clear.
- **Never `apps list --json`.** When the times of the latest deploys cannot be read, it prints a warning on stdout before the JSON, so the poll would fail. Its source says that can happen in a very large organization.

## Profiles

`FLY_CONFIG_DIR` per profile keeps each profile's `config.yml` and agent state apart; the token comes from `FLY_API_TOKEN`.

## Advisories

OSV query for `Go:github.com/superfly/flyctl@0.5.33` on 2026-12-13: no known vulnerabilities.

## Notes

- `oauth_pkce` was considered; Fly publishes no OAuth client for third parties, so setup uses a guided access token.

## Sign-in sheet (2026-12-14)

The key keeps its keystore name, variable and page. It gains the sheet's own words from the integration catalog where it has them: the vendor's name for the key, the step title and where to look on the page (`create_label`, `create_note`), and the vendor's own permission names per level (`permissions`).

## Calls from elsewhere (re-audit, 2026-12-16)

Verdict: **KEEP**. Reason: `agent self-execs detached (Setpgid) past the call; deploy/launch build locally; tokens create/wireguard create mint creds`. Read against `superfly/flyctl` tag `v0.5.33`.

- **Bar 3, agent and builds.** Exec confinement allows the run's own program, and the WireGuard agent *is* flyctl: `agent/start.go` lines 41-45 run `os.Executable() agent run <log>` with the token passed in its environment (lines 49-52) and, unless `FLY_AGENT_ISOLATED` is set (`agent/agent.go` lines 32, 59-61), detach it from the process group (`cmdutil.SetSysProcAttributes`, line 73). So `ssh console`, `console`, `deploy` with a remote builder, and every other agent-backed command can leave a token-holding flyctl running after the call. `deploy`, `launch` and `machine run` build from local source (Docker, a remote builder over WireGuard, or Depot), and `launch` runs framework scanners on the working folder. Those are refused at exec or by egress when called from elsewhere, but the tool is a local build/deploy CLI, which this audit keeps.
- **Bar 2, credentials.** `auth token` prints the profile's token (`internal/command/auth/token.go` lines 47-64): blocked now. Still open: `tokens create` mints new org/deploy tokens, `wireguard create` prints a peer's private key, `ssh issue` writes an SSH key and certificate. A `tokens` / `wireguard` / `ssh issue` block would remove features owners use on purpose.
- **Bar 1, egress.** `api.fly.io` and `api.machines.dev` are exact. Agent and WireGuard traffic goes to other hosts (gateways on UDP or WebSocket), so it is denied when called from elsewhere.
- Hardening if this is revisited: `env_overrides` `FLY_AGENT_ISOLATED=1` (the agent then dies with the call, `agent/start.go` lines 63-72), plus blocks on `tokens create`, `wireguard create`, `ssh issue`, `deploy`, `launch`.
- **Bar 4, smoke (once promotable).** `flyctl auth whoami --json` with a dummy `FlyV1` token: expect HTTP 401 from `api.fly.io`.
- **Bar 5, new block.** `blocked_subcommands`: `auth token`. `test_args` (`auth whoami --json`) still passes.

## Reachable from elsewhere by default (2026-12-20)

The verdicts above were written when an integration was reached from other machines only once the owner turned that on. That is no longer so: every connected integration, Fly.io included, is reachable from the owner's other machines and sandboxes by default, once a project has an access grant for it, and the owner turns it off for a connection with the "Other machines and sandboxes" switch in Settings. A call from elsewhere still runs on the machine that keeps the connection, in a scratch folder of its own, with network access only to the hosts `permissions.network` names and no programs but its own, its interpreter and its named helpers; its sign-in and saved secrets never leave that machine. The blocks below hold for every caller, the owner's own agents included.

- **Closed now: the detached agent.** `FLY_AGENT_ISOLATED=1` is set on every run, so flyctl's WireGuard agent runs inside the call and stops when it ends instead of re-running flyctl detached past it. `agent` is blocked outright.
- **Closed now: credential minting.** `tokens create`, `token create`, the hidden `tokens deploy` and `tokens org` (`internal/command/tokens/tokens.go` lines 22-37, which mint and print long-lived app and organization tokens), `token deploy`, `token org`, `wireguard create`, `wg create`, `wireguard token create`, `wg token create` and `ssh issue` are blocked, so no call mints and prints a new token, WireGuard peer config or SSH certificate.
- **Closed now: token rewriting.** `tokens attenuate` (`internal/command/tokens/attenuate.go`) reads caveats from `--file` or standard input, adds them to the profile's own `FLY_API_TOKEN` locally with no API call, and prints the result; `tokens 3p add` (alias `tokens third-party add`, `3p.go` line 39) prints the profile's token with a third-party caveat whose shared secret the caller chose, so the caller could then mint the discharge offline and hold a token as strong as the profile's. Both print a new string the output scrubber cannot recognise. `tokens attenuate`, `tokens 3p` and `tokens third-party` are blocked, and so are the same words under `token`.
- **Still open (trade-off).** `deploy` and `launch` build locally and run the project's own build tooling; from elsewhere they run in the call's empty scratch folder and may run only flyctl's own programs, so they mostly fail there, but they are everyday use and stay open. Agent and WireGuard traffic goes to hosts outside `permissions.network` and is denied from elsewhere. Give the profile's credential the narrowest scope the granted projects need, or turn the switch off.

## Browser sign-in (2026-12-23)

Two ways in: `browser` (first) and `api_token`, the pasted token as before (same secret name, variable and page). A profile made before this keeps signing in with its token (`legacy_provider`).

- **Sign-in.** `flyctl auth login` with no terminal prints one page, `https://fly.io/app/auth/cli/<id>`, on standard error and waits for up to 15 minutes; it never reads its input (`internal/command/auth/login.go`, `internal/command/auth/webauth`). It ends one of two ways:
  - **Approved on the profile's own machine.** The page calls back to flyctl on `127.0.0.1`, and flyctl finishes by itself.
  - **Approved anywhere else** (or where the browser may not call back). The page shows a one-time code, which `flyctl auth login --code <code>` redeems (`login_complete_args`). The sheet shows a field for it beside the link (`login_url_only`). The sign-in waiting to be redeemed is `pending-login.json` in `FLY_CONFIG_DIR` (`0600`), kept when the waiting flyctl is stopped, as Pill stops it before it hands the code over.
  - A code Fly turns down leaves that sign-in pending, so it can be pasted again.
- **Where it is kept.** `config.yml` under `FLY_CONFIG_DIR`, the profile's own folder, on macOS and Linux alike. flyctl uses no keychain.
- **The token wins.** With `FLY_API_TOKEN` set flyctl keeps using it over a saved sign-in (`loginTokenOverrideWarning`), so a profile keeps the one way in it was made with: the hub refuses to move it to the other. `--access-token` and `-t`, which bring a token to one call, are blocked.
- **Sign-out.** `flyctl auth logout`, run for the owner. Agents are refused `auth login`, `auth logout` and `auth token`.
- **Network.** `fly.io` serves the page and is added to `permissions.network`.

Checked in clean Linux cloud sandboxes with the pinned build: the sign-in was read up to its page and never approved; stopped with `SIGTERM` or `SIGKILL`, it left `pending-login.json` in place, and `--code` with a made-up code then answered that the login was not approved yet (with none pending it says no login is waiting), twice over. No real code was redeemed.

## Read-only (2026-12-23)

A browser sign-in is the member's own, with all they may do, so it cannot hold a Read-only profile to reading; nor did a pasted token unless it was made read-only. `runtime.tier_subcommands.read_only` now does: a Read-only call runs one of these 23 commands and nothing else, whichever way the profile signs in. It is matched word for word from the call's first word, so flags go after the subcommand.

`auth whoami`, `apps list`, `status`, `releases`, `logs`, `machine list`, `volumes list`, `volumes show`, `volumes snapshots list`, `certs list`, `certs check`, `certs show`, `ips list`, `services list`, `checks list`, `scale show`, `image show`, `orgs list`, `orgs show`, `platform regions`, `platform vm-sizes`, `postgres list`, `storage list`.

`--json` and `-j` are blocked at Read-only on `status` and `machine list`, where they print whole machine records, whose config holds the app's environment, and on `releases`, whose whole records were not read closely enough to say they hold none. Their tables stay.

Each is named by the pinned build's own `--help`.

Left to Standard on purpose:

- `machine status` (`--display-config` prints a machine's whole config), `config show|env`, `secrets list`: environment values, or digests of secrets.
- `platform status`: opens a browser on the machine unless `--json` is given.
- `redis *`, `mpg *`, `tokens list`: may print connection strings, or say what a sign-in can do.
- `history`: deprecated by upstream.

## Per-run working folder (2026-12-20)

Every run, local, owner-step or proxied, starts in a fresh, empty working folder of its own (`<data>/integrations/runs/<id>`), removed when the run ends.

Checked on the pinned 0.5.33: `fly deploy [WORKING_DIRECTORY]` builds from the working folder and reads `fly.toml` there unless given `-c`, and takes the app from `--app`, `FLY_APP` or `fly.toml`. A safety note tells agents to pass `-a` and the app's folder by absolute path.
