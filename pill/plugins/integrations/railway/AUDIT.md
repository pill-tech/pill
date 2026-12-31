# Railway — integration audit

## Upstream

- Repository: https://github.com/railwayapp/cli (Rust; crate `railwayapp`, `version = "5.81.1"`, `license = "MIT"` in https://github.com/railwayapp/cli/blob/v5.81.1/Cargo.toml).
- License: MIT — https://github.com/railwayapp/cli/blob/v5.81.1/LICENSE ("MIT License, Copyright (c) 2023 Railway Corp.").
- Binary: `railway`.
- Maintainer: Railway Corp.

## Pinned release

Version `5.81.1`, GitHub release `v5.81.1`, published 2026-12-12T05:07:32Z (https://github.com/railwayapp/cli/releases/tag/v5.81.1; this is `releases/latest`).

| Platform | URL | SHA-256 |
|---|---|---|
| darwin_arm64 | https://github.com/railwayapp/cli/releases/download/v5.81.1/railway-v5.81.1-aarch64-apple-darwin.tar.gz | `07be463dcb94ba3baff9397601f10059a67787327806dea0fa3d5c81b59a7ca4` |
| darwin_x86_64 | https://github.com/railwayapp/cli/releases/download/v5.81.1/railway-v5.81.1-x86_64-apple-darwin.tar.gz | `b1a8f2e7e8598ce0ec2a66f92fd82ea95f8b0774e335dec48db1b6d4fd014a43` |
| linux_x86_64 | https://github.com/railwayapp/cli/releases/download/v5.81.1/railway-v5.81.1-x86_64-unknown-linux-musl.tar.gz | `0112cf0f845829b2dd2ae6d6177f412aefc3b26a83ef5d10ce3952702b944411` |
| linux_arm64 | https://github.com/railwayapp/cli/releases/download/v5.81.1/railway-v5.81.1-aarch64-unknown-linux-musl.tar.gz | `0843bfbd84114883f3dcc0b137d7c7680f259f18467adf3865f0b7b019fd7705` |

Source of the sums: the GitHub Releases API asset `digest` field (`sha256:...`) for each asset, `gh api repos/railwayapp/cli/releases/tags/v5.81.1`. Railway publishes no separate checksums file for this release. Linux uses the static musl builds (`x86_64-unknown-linux-musl`, `aarch64-unknown-linux-musl`) so the binary does not depend on the node's glibc.

Sandbox verification: re-checked on a clean cloud sandbox (2026-12-13). All four files were downloaded again and their SHA-256 recomputed: every sum matches the manifest, and each archive holds `railway` at its root (`asset_pattern`). The manifest also passes the manifest schema (python-jsonschema and ajv, Draft 2020-12) and `IntegrationManifest::from_json` + `check(None, allow_built_in = true)`. This check predates the hardening fixes; their re-verification is under Hardening fixes below.
`asset_pattern` `railway`: for every non-Windows target the release workflow runs `cd target/<target>/release && tar czvf ../../../railway-<version>-<target>.tar.gz railway`, so the binary sits at the archive root (https://github.com/railwayapp/cli/blob/v5.81.1/.github/workflows/release.yml#L160-L166).

## Install strategy

`github_release`: Railway ships prebuilt, plain `.tar.gz` archives per target with GitHub-computed digests. The `.deb` and Windows builds are not offered.

## Telemetry & self-update

| Variable | Value | Why / citation |
|---|---|---|
| `RAILWAY_NO_TELEMETRY` | `1` | `is_telemetry_disabled_by_env() = env_var_is_truthy("DO_NOT_TRACK") \|\| env_var_is_truthy("RAILWAY_NO_TELEMETRY")` — https://github.com/railwayapp/cli/blob/v5.81.1/src/telemetry.rs#L2420-L2422; truthy means `1` or `true` (L212-L216). |
| `RAILWAY_NO_AUTO_UPDATE` | `1` | **The CLI updates itself by default.** `is_auto_update_disabled()` = `RAILWAY_NO_AUTO_UPDATE` truthy, or a saved preference, or `CI` (telemetry.rs L2424-L2432). When it is off, `main` skips the background check (GitHub `releases/latest`) and the download/stage of a new binary, including for non-TTY callers (https://github.com/railwayapp/cli/blob/v5.81.1/src/main.rs#L286 and #L369-L374; `background_stage_update` re-checks it, L219-L224). The hourly agent-skills refresh runs in the same background task and stops with it. |
| `DO_NOT_TRACK` | `1` | Read by the telemetry check above; also Pill baseline. |

Railway has no pager variable.

Blocked subcommands (names from the `commands!` list, https://github.com/railwayapp/cli/blob/v5.81.1/src/main.rs#L46-L110, and the alias table in https://github.com/railwayapp/cli/blob/v5.81.1/src/macros.rs#L55-L64):

| Blocked | Why |
|---|---|
| `upgrade` | Installs a newer CLI (https://github.com/railwayapp/cli/blob/v5.81.1/src/commands/upgrade.rs#L11-L12). |
| `autoupdate` | `enable`/`on` turns self-update back on in preferences (https://github.com/railwayapp/cli/blob/v5.81.1/src/commands/autoupdate.rs#L15-L25). |
| `check_updates`, `check-updates` | Forces the GitHub update check (https://github.com/railwayapp/cli/blob/v5.81.1/src/commands/check_updates.rs; alias in macros.rs L64). |
| `telemetry enable/on`, `telemetry_cmd enable/on` | Turns telemetry back on (https://github.com/railwayapp/cli/blob/v5.81.1/src/commands/telemetry_cmd.rs#L12-L20; command `telemetry_cmd` with alias `telemetry`, main.rs L94). |
| `dev`, `develop` | Runs the project's services locally via docker compose with a local HTTPS reverse proxy (https://github.com/railwayapp/cli/blob/v5.81.1/src/commands/dev.rs#L33-L60; proxy in `src/controllers/develop/https_proxy.rs`). Inbound listener. |
| `connect` | Opens a local SSH port-forward to the database ("Local port to bind for the SSH tunnel", https://github.com/railwayapp/cli/blob/v5.81.1/src/commands/connect.rs#L51-L59, #L270). Local tunnel. |
| `ssh` | Interactive SSH into a service; extra arguments are "forwarded directly to ssh", so `-L`/`-R` tunnels can ride along (https://github.com/railwayapp/cli/blob/v5.81.1/src/commands/ssh/mod.rs#L27, #L59). |
| `sandbox`/`sandboxes`/`sbx` × `forward`/`port-forward`/`fwd`/`ssh`/`connect` | "Forward local ports into a sandbox" and interactive SSH (https://github.com/railwayapp/cli/blob/v5.81.1/src/commands/sandbox.rs#L70-L79; aliases main.rs L86). Other sandbox commands stay available. |
| `ca`, `code` | Cloud-agent launchers that open a loopback WebSocket bridge to a remote VM (`TcpListener::bind((LOCALHOST, 0))`, https://github.com/railwayapp/cli/blob/v5.81.1/src/commands/cloud_agent/codex/bridge.rs#L36, `src/commands/code/railway_client/bridge.rs#L57`). |
| `run`, `local`, `shell` | Run an arbitrary local command or subshell with the environment's secrets injected (https://github.com/railwayapp/cli/blob/v5.81.1/src/commands/run.rs#L20, https://github.com/railwayapp/cli/blob/v5.81.1/src/commands/shell.rs#L27; `run(local)` main.rs L85). Exec wrappers. |
| `setup`, `skills`, `mcp install` | Install skills/MCP config into the host's coding tools (`~/.agents/skills`, `~/.claude/skills`, ...), outside the profile (https://github.com/railwayapp/cli/blob/v5.81.1/src/commands/setup.rs#L18, https://github.com/railwayapp/cli/blob/v5.81.1/src/commands/skills.rs#L22-L24, https://github.com/railwayapp/cli/blob/v5.81.1/src/commands/mcp/mod.rs#L24). |

## Webhooks

None. Every local listener or forward found in the source is blocked (`dev`, `connect`, `ssh`, sandbox forward/ssh, `ca`, `code`). `tcp-proxy` and `domain` configure Railway-side public endpoints for deployed services; they open nothing on the node.

## Network egress

| Host | Why |
|---|---|
| `backboard.railway.com` | GraphQL API `https://backboard.{host}/graphql/v2` (https://github.com/railwayapp/cli/blob/v5.81.1/src/config.rs#L407-L420, host `railway.com` unless `RAILWAY_ENV` picks staging/dev) and the OAuth base `https://backboard.{host}/oauth` (https://github.com/railwayapp/cli/blob/v5.81.1/src/oauth.rs#L29-L34). |
| `railway.com` | Sign-in landing assets and links (`https://{host}/dashboard`, `https://{host}/account/security`: https://github.com/railwayapp/cli/blob/v5.81.1/src/commands/login.rs#L348-L355, https://github.com/railwayapp/cli/blob/v5.81.1/src/client.rs#L330). |

Not listed: `api.github.com` / `github.com` (self-update, turned off), `ssh.railway.com` (SSH, blocked), `mcp.railway.com` (`railway mcp` proxy, not needed for CLI use).

## Sign-in & secrets

> **Superseded by the hardening fixes:** sign-in is now `api_key_guided` with an account token in `RAILWAY_API_TOKEN`. The `oauth_pkce` block described below was removed: the runner passes only declared variables (`resolve_profile_env`), so nothing could hand the CLI a token.

- Flow: `oauth_pkce`, and the CLI really does it. `railway login` binds a loopback callback `http://127.0.0.1:<port>/callback`, builds a PKCE S256 challenge and opens the authorize URL (https://github.com/railwayapp/cli/blob/v5.81.1/src/commands/login.rs#L190-L206), then exchanges the code with `code_verifier` (L248).
- Client id hard-coded in source: `DEFAULT_OAUTH_CLIENT_ID = "rlwy_oaci_onEklvmksh1hRUiCo7E2zX12"` (https://github.com/railwayapp/cli/blob/v5.81.1/src/oauth.rs#L19; `RAILWAY_OAUTH_CLIENT_ID` can override it, L21-L27).
- Authorize URL `https://backboard.railway.com/oauth/auth` with `response_type=code`, `code_challenge_method=S256`, `prompt=consent` (oauth.rs L91-L116). Token URL `https://backboard.railway.com/oauth/token`, form `grant_type=authorization_code` + `code_verifier`, no client secret (oauth.rs L118-L140). Device flow also exists at `/oauth/device/auth` (L182-L195; `railway login --browserless`).
- Scopes: `CLI_SCOPES = "openid email profile offline_access workspace:admin project:admin ssh_keys"` (oauth.rs L16-L17), copied into `auth.oauth.scopes`.
- Token handoff: the CLI sends `RAILWAY_API_TOKEN` as `Authorization: Bearer <token>`, the same header it uses for the OAuth access token stored after `railway login`, and the env var takes precedence (`get_railway_auth_token`, https://github.com/railwayapp/cli/blob/v5.81.1/src/config.rs#L262-L276; https://github.com/railwayapp/cli/blob/v5.81.1/src/client.rs#L36-L46). The hub should pass the access token as `RAILWAY_API_TOKEN`. `RAILWAY_TOKEN` is the project token and goes in a different header (`project-access-token`, client.rs L40; names in https://github.com/railwayapp/cli/blob/v5.81.1/src/consts.rs#L5-L6). No secret is declared because the flow is `oauth_pkce`.
- When the CLI logs in by itself, tokens (including the refresh token) are written to `~/.railway/config.json` (`save_oauth_tokens`, login.rs L157).
- `test_args`: `railway whoami --json` (read-only; `json: bool` in https://github.com/railwayapp/cli/blob/v5.81.1/src/commands/whoami.rs#L11-L12).

## Profiles

`xdg_env`, with a residual gap. Railway keeps all state in `$HOME/.railway/config.json` (`dirs::home_dir().join(".railway/config.json")`, https://github.com/railwayapp/cli/blob/v5.81.1/src/config.rs#L190-L199). It reads no config-dir env var and has no config flag, and Pill may not move `HOME`. What keeps profiles apart is the per-profile `RAILWAY_API_TOKEN`, which overrides any stored token (above). The linked-project map in `~/.railway/config.json` (keyed by directory) and the update/telemetry preference files stay shared across profiles. See Known gaps.

## Triggers

One poll every 60 s: `deploys.status_changed`, `railway deployment list --project {param:project} --environment {param:environment} --service {param:service} --limit 50 --json`. It is a GraphQL query, never a webhook. Deployments are known by `id`, and `status` is watched.

- **Output.** An array of `{id, status, createdAt, meta}` (`src/commands/deployment.rs`, `DeploymentOutput`). This was read in the source: the program has no setting for another API address, so it could not be run against a stand-in. With a made-up token the same words were taken and answered `Unauthorized`.
- **What `meta` holds.** Railway does not document it. The program itself reads `serviceManifest` and `fileServiceManifest` out of it: the service's settings, its start and build commands among them. A secret written into such a command reaches whoever listens. Nothing seen says that a service's variables are in it, and no account was used to check. The command has no option to leave `meta` out.
- **Why it changed.** The `deploys.failed` poll this file once had knew a deployment by `id` alone, so one first seen `BUILDING` never came back as `FAILED`. Watching `status` passes on each step.
- **Project and environment are both needed**: `--project` without `--environment` is refused (`src/controllers/project.rs`, `resolve_service_context`), and a run's folder is never linked to a project. The service may be left out only when the project has one.
- **Older ones drop off.** As new ones come the oldest leave the list, each a `removed` event with only `previous`. Filter on `change` to pass those over. One that changes after it left is not seen.
- **Read-only.** A routine's trigger is not held to the commands a level names (`plan_trigger` in `crates/hub/src/integrations/routine_triggers.rs` checks it against no list), so a Read-only grant on a profile that can write is refused, here as for every integration. A live subscription may go by the manifest's own Read-only commands (`plan_subscription_trigger`), and this manifest names `deployment list`, so it runs with a Read-only grant. A routine's trigger needs a Standard grant, or a profile that is itself Read-only.
- **Run as Pill runs a trigger.** A trigger always runs in the node's own sandbox, which reaches only the hosts named here and starts only the program's own files. Run so on Linux x86_64 with a made-up sign-in (2026-12-26), it started and Railway answered `Unauthorized`. Not run on a Mac.

## Agent safety

Named in `safety_notes`: `up`/`deploy`/`redeploy`/`restart`, `down`, `delete` (project), `service`/`environment`/`volume`/`bucket` `delete`, variable changes, `scale`/`domain`, and raw `railway api` mutations.

## Known gaps

- **Closed (see "Browser sign-in").** `~/.railway/config.json` was once under the real `HOME` on macOS, shared by every profile. Each profile now has a home of its own there too.
- The PKCE redirect is a loopback `http://127.0.0.1:<port>/callback` registered for the CLI's client id. Pill's hub must use a loopback redirect of the same form, and whether other redirect URIs are accepted is not verified.
- An OAuth access token passed as `RAILWAY_API_TOKEN` is not refreshed by the CLI (refresh only runs for tokens saved in the config file, https://github.com/railwayapp/cli/blob/v5.81.1/src/client.rs#L360-L370): the hub must refresh it with the `offline_access` refresh token.
- `CI=true` in a node's environment would also disable updates, but Pill does not pass `CI` through; `RAILWAY_NO_AUTO_UPDATE=1` covers it.

## Hardening fixes

| Blocked | Why |
|---|---|
| `login`, `logout` | Write or erase the profile's own sign-in (`src/commands/logout.rs`, `configs.reset()`): its owner's to run in setup, never an agent's (see "Browser sign-in"). |

- Sign-in: `api_key_guided`, secret `api_token` in `RAILWAY_API_TOKEN`, an account token made at
  https://railway.com/account/tokens with no workspace selected. railwayapp/cli v5.81.1 reads it in
  `src/config.rs#L220` (`RAILWAY_API_TOKEN_ENV`), after the project-scoped `RAILWAY_TOKEN` (`#L216`). `test_args` stays
  `whoami --json`.
- Triggers: `deploys.failed` was removed then; `deploys.status_changed` took its place (see [Triggers](#triggers)).
- No `setup_note`: the token's own hint says whose access it has.
- Verification (commit `3c070a770`, on top of `39ef832b1`): in a clean cloud sandbox, the manifest validated against the Draft 2020-12 schema (python-jsonschema and ajv strict) and every pinned file was downloaded again (0 SHA-256 mismatches). A second sandbox run checked `from_json` + `check(None, true)` (passes) and `check(None, false)` (refused); the runner refused every blocked entry bare, behind flags, with a flag between its words and in upper case, refused every attack command found in review, and ran one normal call and `test_args` unblocked.

## Sign-in sheet (2026-12-14)

The key keeps its keystore name, variable and page. It gains the sheet's own words from Pill's sign-in catalog where it has them: the vendor's name for the key, the step title and where to look on the page (`create_label`, `create_note`), and the vendor's own permission names per level (`permissions`).

## Browser sign-in (2026-12-23)

Two ways in: `browser` (first) and `api_token`, the pasted account token as before (same secret name, variable and page). A profile made before this keeps signing in with its token (`legacy_provider`). This section supersedes what is said above of the shared `~/.railway/config.json`.

- **Sign-in.** `railway login --browserless`, a device code (`/oauth/device/auth`, `src/oauth.rs`). With no terminal it prints `https://railway.com/activate?user_code=XXXX-XXXX` and the code on standard output, and polls until it is approved.
- **Where it is kept.** `$HOME/.railway/config.json` (`src/config.rs`), access and refresh token both; no variable moves it, and Railway uses no keychain. `profiles.isolate_home` makes `HOME` the profile's own folder on macOS as it always is on Linux, so profiles never share a sign-in and the person's own `~/.railway` is never read or written. The CLI refreshes a saved sign-in itself.
- **Sign-out.** `railway logout`, run for the owner. Agents are refused both.

Checked in a clean Linux cloud sandbox with the pinned build; the sign-in was read up to its page, never approved.

## Read-only (2026-12-23)

A browser sign-in is the member's own, with all they may do, so it cannot hold a Read-only profile to reading; nor did a pasted token unless it was made read-only. `runtime.tier_subcommands.read_only` now does: a Read-only call runs one of these 19 commands and nothing else, whichever way the profile signs in. It is matched word for word from the call's first word, so flags go after the subcommand.

`whoami`, `status`, `list`, `project list`, `service list`, `service status`, `service logs`, `environment list`, `deployment list`, `logs`, `metrics`, `domain list`, `domain status`, `tcp-proxy list`, `volume list`, `bucket list`, `bucket info`, `cron list`, `usage projects`.

`list` is `project list`'s own shorthand.

Each is named by the pinned build's own `--help`.

Left to Standard on purpose:

- `variable list`, `environment config`, `bucket credentials`: print values and keys.
- `domain`, `volume`, `usage`, `environment` alone: with no subcommand `domain` makes one, so only their reads are listed.
- `api`, `observability query`: any query, and for `api` any change.
- `docs`, `open`: open a browser on the machine.

## Per-run working folder (2026-12-20)

Every run, local, owner-step or proxied, starts in a fresh, empty working folder of its own (`<data>/integrations/runs/<id>`), removed when the run ends.

Checked on the pinned 5.81.1: `railway status` in an empty folder fails with "No linked project found", and the link `railway link` writes is keyed by folder in `~/.railway/config.json`, so it never carries over to the next run. `status`, `variable list`, `logs`, `deployment list` and `up` take `-p/--project` (with `-e/--environment` and `-s/--service`), so the quick examples name them and a safety note tells agents to.
