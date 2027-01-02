# Cloudflare — integration audit

Pinned to `cf@1.4.0`. What changed from 1.3.0 is under "1.4.0 and parallel calls" below, and from 1.1.0 under "Native sign-in and 1.3.0"; what those sections and the ones between say of 1.3.0 holds for 1.4.0 unless the first says otherwise. Line citations written `SRC` were read at the `cf@1.1.0` commit (https://github.com/cloudflare/cf/blob/fc9d819f5bc4abb1f086e50eb39c833dbf7d45b3); the behaviour each names was checked again in 1.3.0's published bundle (`dist/`) where it bears on a block, an override or a sign-in.

## Upstream

- Repository: https://github.com/cloudflare/cf (the CLI is the workspace package `packages/cli`).
- License: `MIT OR Apache-2.0`, at the user's option. `SRC/packages/cli/package.json` line 28 declares `"license": "MIT OR Apache-2.0"`; both texts ship: `SRC/LICENSE-MIT` ("Copyright (c) 2020 Cloudflare, Inc.") and `SRC/LICENSE-APACHE` (Apache License 2.0), also copied into `packages/cli/`. The README says "Licensed under either the Apache License 2.0 or the MIT License, at your option" (`SRC/packages/cli/README.md#L36-L39`). GitHub's detector shows only `Apache-2.0` because it picks one file; the dual license is what the package declares.
- Binary: `cf` (`SRC/packages/cli/package.json#L35-L38`; the same file is also exposed as `cloudflare`).
- Maintainer: Cloudflare, Inc. The npm package is published by GitHub Actions through npm trusted publishing, with an SLSA provenance attestation naming `https://github.com/cloudflare/cf`, workflow `.github/workflows/changesets.yml`, commit `5daa0116490ebd7fa6b929a4d2b8ed26b94bfafd` (https://registry.npmjs.org/-/npm/v1/attestations/cf@1.4.0).

## Pinned release

- Version: 1.4.0, the `latest` dist-tag of https://registry.npmjs.org/cf on 2026-12-24, published 2026-12-23T16:22:04Z.
- The npm `cf` package is the one from this repository: its `repository` field is `{"type": "git", "url": "https://github.com/cloudflare/cf.git", "directory": "packages/cli"}`, matching the provenance above. License unchanged: `MIT OR Apache-2.0`.
- Registry integrity: `sha512-GTnhtXyZ8DxHu0Gm7Y1sR+Aqu40M8v1ywq1S6VYVAwMq4lx2+Sjqa7r/y89W63IOspZ25RwDqnE0j2/rv0Shxg==`, tarball https://registry.npmjs.org/cf/-/cf-1.4.0.tgz (shasum `2d724fde5c34ca98a6c6879dea1703619917208f`). The SHA-512 was computed again from the downloaded tarball and is the same. npm checks this on install; Pill keeps no SHA-256 of its own for npm packages.

## Install strategy

`npm`, `package_spec` `cf`, `version` `1.4.0`, `allow_scripts` `false`. npm is the upstream's only distribution (`npm install -g cf`, `SRC/packages/cli/README.md#L9-L12`).

- Install scripts: the 1.4.0 manifest has no `preinstall`/`install`/`postinstall` script; its `scripts` are only development tasks (`dev`, `test`, `build`, `generate`, ...), and the registry does not flag `hasInstallScript` (https://registry.npmjs.org/cf/1.4.0). So scripts stay off.
- Runtime dependencies are `miniflare`, `@cloudflare/config`, `@cloudflare/runtime-types`, `@cloudflare/build-output-utils` (caret ranges). The rest of cf's code is bundled into `dist/`. `miniflare` depends on `workerd`, whose own `postinstall` (`node install.js`) does not run with scripts off; `workerd` finds its binary through its per-platform optional dependency packages. Only `--local` uses Miniflare.
- Node.js: `engines.node` is `>=22.19.0` (1.1.0 asked for `^22.23.0 || ^24.22.0 || ^26.12.0`). `bin/cf` checks it before it loads anything: on Node 22.18.0 every call, `cf --version` included, prints `cf requires Node.js v22.19.0 or newer. You are using v22.18.0. Please update your version of Node.js.` on stderr and exits 1; on 22.19.0 it runs (both run on a clean cloud sandbox). An old Node therefore fails the check after install in cf's own plain words, so Pill adds no Node check of its own.

## Telemetry & self-update

Environment overrides:

| Variable | Value | Why / citation |
|---|---|---|
| `DO_NOT_TRACK` | `1` | Pill baseline. Also cf's strongest switch: "`DO_NOT_TRACK=1` (or `true`) always disables `cf` telemetry, even when another setting enables it" (`SRC/packages/cli/telemetry.md#L120-L122`); checked first in `resolveTelemetry()` (`SRC/packages/cli/src/lib/telemetry/config.ts#L70-L73`). |
| `CF_SEND_TELEMETRY` | `false` | The documented per-invocation opt-out: "set `CF_SEND_TELEMETRY=false` to disable telemetry" (`SRC/packages/cli/telemetry.md#L113-L118`); `SRC/packages/cli/src/lib/telemetry/config.ts#L6` and #L38-L50. Telemetry is on by default and is sent to `https://sparrow.cloudflare.com` (`SRC/packages/cli/src/lib/telemetry/dispatcher.ts#L27`). |
| `WRANGLER_SEND_METRICS` | `false` | cf honours Wrangler's variable as a fallback (`config.ts` line 7 and lines 44-47), and Wrangler, when cf hands a build or dev command to it, reads it as its own opt-out. |
| `CF_DELEGATION` | `1` | Turns off local-install delegation. A global `cf` run inside a folder that can resolve `node_modules/cf` re-executes that project-local copy instead of itself (`SRC/packages/cli/src/lib/delegate.ts#L1-L35`, `SRC/packages/cli/bin/cf#L35-L44`), so the pinned, audited release would hand the profile's token to whatever version a working folder contains. `CF_DELEGATION` is the sentinel the delegated child is started with, and `resolveDelegateTarget` returns no target when it is set (`delegate.ts` lines 61 and 130-137, set at line 283). Side effects: the banner tags itself "local version" (`SRC/packages/cli/src/lib/ui/banner.ts#L34-L38`) and telemetry would record delegation (`SRC/packages/cli/src/lib/telemetry/environment.ts#L73`, telemetry is off). |
| `CLOUDFLARE_AUTH_USE_KEYRING` | `false` | Keeps any OAuth credentials made by `cf auth login` in the profile's own XDG folder rather than the OS keychain. The keychain item is named only by service `cloudflare` and cf's own profile name (https://github.com/cloudflare/workers-sdk/blob/main/packages/workers-auth/src/cf/constants.ts, `CF_KEYRING_SERVICE_NAME`; https://github.com/cloudflare/workers-sdk/blob/main/packages/workers-auth/src/credential-store/key-providers/mac-security.ts, `-s serviceName -a getKeyringAccountName(profile)`), so two Pill profiles would share and overwrite one keychain key. Documented: "`CLOUDFLARE_AUTH_USE_KEYRING=true` or `false` overrides the saved preference" (`SRC/packages/cli/README.md#L62-L67`). It is not a telemetry switch; it is set for profile isolation. |
| `CF_NO_OSC_PROGRESS` | `1` | Stops terminal-title/taskbar progress escape sequences (`SRC/packages/cli/README.md#L96-L99`; `SRC/packages/cli/src/lib/osc-progress.ts#L27`). |
| `NO_COLOR` | `1` | "Set `NO_COLOR=1` to disable styling entirely" (`SRC/packages/cli/README.md#L94`; `SRC/packages/cli/src/lib/ui/theme.ts#L44`). |

Update check: cf checks `https://registry.npmjs.org/cf/latest` at most once a day in a detached worker (`SRC/packages/cli/src/lib/update-check.ts#L22-L24` and #L197-L243). There is no variable to turn it off, but it only starts when stderr (or stdout for the bare banner) is a terminal and the run is not in CI (`SRC/packages/cli/src/index.ts#L582-L623`). Pill runs `cf` without a terminal, and `registry.npmjs.org` is not in the network list, so it does not run. `CI` is deliberately not set: in cf it also changes prompts, OAuth and output (`SRC/packages/cli/src/lib/interactive.ts#L1-L42`).

`CLOUDFLARE_DEPENDENCIES_INSTRUMENTATION` is not set: it configures instrumentation of the deployed Worker, not CLI telemetry (`SRC/packages/cli/src/lib/dependencies-instrumentation.ts`).

Blocked subcommands:

| Entry | Why |
|---|---|
| `self-update` | Installs the `latest` release with the package manager that owns the install (`SRC/packages/cli/README.md#L16-L25`; `SRC/packages/cli/src/commands/self-update/index.ts#L35`). |
| `self-upgrade`, `update` | Hidden aliases of `self-update` (`SRC/packages/cli/src/commands/self-upgrade/index.ts`, `SRC/packages/cli/src/commands/update/index.ts`; registered in `SRC/packages/cli/src/commands/hand-written.ts` lines 154-172). `["update"]` matches only the first word, so generated commands such as `cf zones edit` or `cf kv namespaces update` are unaffected. |
| `auth login`, `login`, `auth create` | Start an OAuth sign-in: with `--no-device` they open a callback server on `localhost:8877`, and either way they replace or add credentials the owner did not approve. `login` is a hidden alias of `auth login`. |
| `auth logout`, `auth delete` | Remove the owner's sign-in. |
| `auth activate`, `auth deactivate` | Change which of cf's own named profiles a folder uses, so a later call could run as another account. |
| `accounts tokens create`, `roll`, `update`; `user tokens create`, `roll`, `update` | Make a new API token, or give an old one a new value or wider permissions. cf's default sign-in asks for `account_api_tokens:create`, so a Standard agent could: the token would be printed into its thread and outlive the profile's sign-out. Held at every level; `list`, `get` and `verify` stay. AWS's `sts get-session-token` and GitLab's `token rotate` are blocked for the same reason. |
| `cli telemetry enable` | Telemetry enable command (`SRC/packages/cli/telemetry.md#L102-L111`; `SRC/packages/cli/src/commands/telemetry/enable.ts#L11-L12`, mounted under `cli` in `SRC/packages/cli/src/commands/cli/index.ts`). |
| `complete` | `cf complete <shell> --install` writes a completion script into the shared HOME and prints the line to add to `~/.zshrc` / `~/.bashrc`; it does not edit the rc file itself (per `cf complete --help` in 1.1.0). It still writes outside the profile, and it was audited before `runtime.blocked_flags`, so the whole command stays blocked. |
| `dev` | Starts the project's local development server (`vp dev` or a framework dev server), an inbound HTTP listener (`SRC/packages/cli/README.md#L73-L81`; `SRC/packages/cli/src/commands/dev/`). |
| `tunnels run`, `tunnels quick-start` | Run `cloudflared` to expose a local service through a Cloudflare Tunnel (`SRC/packages/cli/src/commands/tunnels/run/command.ts#L35-L37`, `quick-start/command.ts#L12-L14`): inbound forwarding. |
| `tunnels login`, `tunnels diag`, `tunnels ready`, `tunnels tail` | Every command that runs `cloudflared` (`runCloudflared`, `SRC/packages/cli/src/commands/cloudflared.ts#L35-L52`; users listed in `hand-written.ts` lines 330-390) gets the binary from `@cloudflare/workers-utils`, which asks Cloudflare's update service for the latest `cloudflared` and downloads it into a cache (https://github.com/cloudflare/workers-sdk/blob/main/packages/workers-utils/src/cloudflared.ts, lines 1-10, 191-243 and 440-500; for the GitHub fallback URL there is no checksum, line 238). That is an unpinned binary install at run time. `tunnels login` also downloads an origin certificate for locally run tunnels; `ready` and `diag` talk to a local `cloudflared`. Generated tunnel API commands (`cf tunnels list`, `get`, `delete`, ...) stay available. |
| `access tcp` | Runs `cloudflared access tcp`, which listens on a local address (`--url`) and forwards into an Access-protected service (`SRC/packages/cli/src/commands/access/tcp/command.ts#L55-L80`): inbound listener, plus the `cloudflared` download. |
| `access login`, `access token`, `access curl`, `access ssh-gen`, `access ssh-config` | Also run the runtime-downloaded `cloudflared` (same files under `SRC/packages/cli/src/commands/access/`). |

The sign-in commands are kept from agents only. Setup runs its own `login_args` and `logout_args` for the owner, which `blocked_subcommands` does not hold.

Left available, by judgement: `cf auth whoami`, `auth scopes` and `auth list` (they read), and `cf init`, `cf build` and `cf deploy`, which run project tooling and package installs; they are named in `safety_notes`.

## Webhooks

None. cf has no webhook receiver. The local dev server (`dev`), tunnels (`tunnels run`, `tunnels quick-start`) and the local TCP forwarder (`access tcp`) are blocked. `--local` starts a short-lived Miniflare instance bound to localhost for the duration of one command (`SRC/packages/cli/README.md#L85-L87`); it is refused at read-only only (see Known gaps).

## Network egress

- `api.cloudflare.com`: the API base, `https://api.cloudflare.com/client/v4` (`SRC/packages/cli/src/lib/auth.ts#L37`, `SRC/packages/cli/src/lib/local.ts#L6`); used by every API command and by `test_args`.
- `dash.cloudflare.com`: the OAuth device sign-in, its token refresh and its sign-out (Cloudflare's OAuth endpoints are on the dashboard host), and the API token page.
- `ai-search.developers.cloudflare.com`: `cf docs search` (`SRC/packages/cli/src/commands/docs/search.ts#L8`).

Not listed: `sparrow.cloudflare.com` (telemetry, off), `registry.npmjs.org` (update check), the `cloudflared` update service and GitHub downloads (all for blocked commands).

## Sign-in & secrets

Two ways to connect (`auth.providers`):

1. **`oauth`, Cloudflare account (the default).** `device_code`: setup runs `cf auth login --device --no-browser --no-use-keyring --force`, shows the page and one-time code it prints, and waits. cf caps the wait at five minutes whatever the server allows (`Math.min(expires_in, 300)`). No callback server is opened and no browser is started. The credentials are written to the profile's own `$XDG_CONFIG_HOME/cloudflare/config/default.json` with mode 0600, and cf refreshes them itself. `logout_args` is `auth logout`, which exits 0 also when nobody is signed in.
2. **`api_token`, API token.** `api_key_guided`: `CLOUDFLARE_API_TOKEN`, kept in Pill's node keystore and passed to `cf` only as that variable. For headless servers, for a token narrower than an account sign-in, and where Cloudflare challenges the device sign-in. No `pattern` or `placeholder`: Cloudflare does not document a fixed token format.

`legacy_provider` is `api_token`: a profile connected before there were two ways keeps its token, its variable and its way of signing in.

cf puts `CLOUDFLARE_API_TOKEN` before any OAuth sign-in (`cf` README, "Authentication"). An `oauth` profile has no such variable of Pill's, so its sign-in is what is used.

**The check.** Both ways run `auth whoami --json` and pass only when it says `"authenticated": true` and `"tokenValid": true`. Both fields are needed: `whoami` always exits 0, and says `authenticated: true` of any token that is set at all. Run against cf 1.3.0, the first two rows with Cloudflare's own API, the rest with a stand-in for it:

| Credential | `authenticated` | `tokenValid` | Check |
|---|---|---|---|
| None | `false` | absent | fails |
| Token Cloudflare does not know | `true` | `null` | fails |
| Active user token | `true` | `true` | passes |
| Account-owned token | `true` | `true` | passes |
| Disabled or expired token | `true` | `false` | fails |
| Cloudflare's API down or answering 500 | `true` | `null` | fails |
| Working account sign-in | `true` | `true` | passes |
| Account sign-in revoked at Cloudflare | `true` | `null` | fails |
| Account sign-in run out, its renewal refused | `false` | absent | fails |
| Account sign-in still good, the machine offline | `true` | `null` | fails |
| Account sign-in run out, the machine offline, or Cloudflare's sign-in server down or answering 500 | `false` | absent | fails |

`tokenValid` is `false` only for an API token turned off or run out. For an account sign-in cf says `true` or `null`, never `false`. In a background check an explicit `tokenValid: false` marks the profile signed out. Every other failing answer, `authenticated: false` among them, counts as Cloudflare not reached and never signs it out, since cf gives it with no network too (`crates/hub/src/integrations/health.rs`; see Known gaps). The member's own test reads each of them as signed out.

**Its length.** For an account sign-in `whoami --json` lists every scope granted: 12,906 bytes with cf 1.3.0's 479 default ones against a stand-in, and 13,517 bytes with 478 from a real account (macOS, 2026-12-23; the sign-in file there was `cloudflare/config/default.json`, mode 0600, removed by `auth logout`). The machine reads a test whose JSON is checked up to 128 KiB (`PROBE_JSON_MOST`, `crates/node/src/integrations.rs`); the 8 KiB any other test is read to would have cut it and failed every account sign-in.

An account-owned token cannot use `/user/tokens/verify`, so `whoami` accepts it when its account list answers. 1.1.0's check (`user tokens verify`) refused every account-owned token.

**What the account sign-in may do.** cf asks Cloudflare for its whole default scope list, writes included (`account_api_tokens:create` among them), and `login_args` does not narrow it. A profile's level is therefore held by Pill, not by Cloudflare: read-only by `tier_subcommands.read_only`, below, and making, rolling or changing an API token by `blocked_subcommands` at every level. For a credential Cloudflare itself holds to less, use an API token.

## Profiles

`xdg_env`, multi-profile, `default_profile` `default`, no `config_dir_env`. cf keeps all its state (OAuth credentials, its own named profiles, directory bindings, telemetry state, update cache) in `~/.config/cloudflare`, resolved through XDG: "The `cf` CLI's global config directory: `~/.config/cloudflare` (XDG) ... no legacy `~/.cloudflare` fallback" (https://github.com/cloudflare/workers-sdk/blob/main/packages/workers-auth/src/cf/paths.ts, `getGlobalConfigPath({ appName: "cloudflare", leadingDot: false, useLegacyHomeDir: false })`). cf's own tests isolate it by setting `HOME` and `XDG_CONFIG_HOME` (`SRC/packages/cli/src/__tests__/lib/auth.test.ts#L20-L34`). In 1.3.0 a sign-in with Pill's variables set wrote only under `$XDG_CONFIG_HOME/cloudflare`. Pill's per-profile `XDG_CONFIG_HOME` therefore gives each profile its own cf state.

Why not cf's `--profile` / `CLOUDFLARE_AUTH_PROFILE`: those select OAuth profiles inside one shared config folder and are overridden by `CLOUDFLARE_API_TOKEN` (README lines 45-52), so they would not separate API-token profiles. Keychain storage is turned off (`CLOUDFLARE_AUTH_USE_KEYRING=false`) because its item name is not per folder.

## Triggers

Three polls every 60 s, each a `GET` on the read-only list. None is a webhook. cf prints a list's `result` as JSON with no flag, and `result_info` on stderr (`dist/output-*.mjs`).

| Trigger | Command | Known by | Watches |
|---|---|---|---|
| `tunnels.status_changed` | `cf tunnels list --is-deleted=false --per-page 100` | `id` | `name`, `status` |
| `workers.deployed` | `cf workers deployments list --worker {param:script}` | `id` | new ones, in `deployments`, newest first |
| `workflows.instance_changed` | `cf workflows instances list --workflow-name {param:workflow} --direction desc` | `id` | `status` |

- Fields are those of Cloudflare's published types (`cloudflare-typescript`: `CloudflareTunnel`, `Deployment`, `InstanceListResponse`). `conns_active_at`, `connections` and `modified_on` move without a change of status and are not watched.
- **No account parameter.** cf 1.4.0 has no account flag: it takes `CLOUDFLARE_ACCOUNT_ID`, a project's settings or the sign-in's own account. A sign-in that reaches several accounts and has chosen none cannot run these.
- **One page.** `workers.deployed` and `workflows.instance_changed` read cf's default page (10 and 50). An item is new when it was not among those already read, so on a list of the newest few, one taken away brings the next older one up as new. Deleting a recent deployment can do that.
- `workflows instances get` (`params`, `output`) stays off the read-only list and is not read here.

## Agent safety

`safety_notes` name the destructive commands (`zones delete`, `dns records delete` / `bulk-apply` / `import`, `workers delete`, `r2 buckets delete`, `r2 objects delete` / `bulk-delete`, `d1 delete`, `kv namespaces delete`, `pages delete`, and every delete), production changes (`cf deploy`, `workers deployments create`, `workers triggers deploy`, `pages deploy`, `cache purge`), that `cf build` / `deploy` / `init` run project tooling, that `--local` is the only non-live mode, and that `--temporary-account` must not be used. `capability_tiers` are `read_only`, `standard`, `admin`.

## Known gaps

- Transitive npm dependencies (`miniflare` and the others) use caret ranges and are resolved at install time; only `cf` itself is pinned.
- The package also installs a second executable, `cloudflare`, pointing at the same file. Pill runs only `runtime.command` (`cf`), so blocked-subcommand checks apply to every call Pill makes.
- Some citations for code that cf bundles from `cloudflare/workers-sdk` (`@cloudflare/workers-auth` 0.20.4 and `@cloudflare/workers-utils` 0.67.1 in 1.3.0's `package.json`) point at workers-sdk `main`, not at those exact versions.
- `--local` (a flag on KV, D1, R2 and some other commands) starts a short-lived Miniflare/workerd instance on localhost. It is the only mode that never touches the live account; `runtime.blocked_flags` refuses it at read-only alone. It also depends on `workerd`'s platform binary being present without its `postinstall`, which the sandbox should check.
- No variable turns off the update check; it relies on the no-terminal and no-CI conditions and on `registry.npmjs.org` being outside the network list.
- An account-owned token that may not list its own account fails the check, since nothing else proves it.
- `.env` in the working folder: cf reads `CLOUDFLARE_API_TOKEN` from it, and puts that before the profile's account sign-in (seen on 1.3.0: `whoami` then names the `CLOUDFLARE_API_TOKEN environment variable` as its source). A call run in a project folder that holds one acts as that token, not as the profile. A call from another machine starts in an empty folder, so it has none.
- A sign-in that ended is not noticed in the background: when an account sign-in's access token has run out and cannot be renewed because Cloudflare is not reached (the machine offline, or Cloudflare's sign-in server down), cf answers `authenticated: false`, word for word as when nobody is signed in, though its sign-in file is still there. cf gives nothing to tell the two apart, so a background check reads both as Cloudflare not reached, never as signed out. The cost: an account sign-in that really ended (signed out, revoked, its renewal refused) shows as unreachable in the background, and as signed out once its owner presses Test connection.
- Product credentials: only API tokens are held back from Standard and Admin. Commands that make or print a credential for one product still run there; none is in the read-only list. They are listed, with why they stay, under "1.4.0 and parallel calls".
- `CF_DELEGATION=1` uses an internal loop-guard variable rather than a documented setting. If upstream renames it, delegation to a project-local `cf` comes back; re-check on every version bump.

## Hardening fixes

| Blocked | Why |
|---|---|
| `access` (whole; replaces `access tcp`, `access login`, `access token`, `access curl`, `access ssh-gen`, `access ssh-config`) | In cf 1.1.0 `access tcp` carries the aliases `ssh`, `rdp` and `smb` (`cf access ssh --help` resolves to `access tcp`), so blocking `tcp` alone left each alias able to open the local forwarder. Every `access` subcommand runs a `cloudflared` downloaded at run time at its latest version, so the whole group is blocked. |

- Blocked subcommands table: the `complete` row is corrected.
- Verified in a clean cloud sandbox (commit `3c070a770`, base commit `39ef832b1`): the manifest validates against the Draft 2020-12 schema (python-jsonschema and ajv strict) and every pinned file was re-downloaded (0 SHA-256 mismatches). `from_json` + `check(None, true)` passes and `check(None, false)` refuses; every blocked entry was refused bare, behind flags, with a flag between its words and upper-case, as was every attack command raised in review; one normal call and `test_args` ran unblocked.

## Sign-in sheet (2026-12-14)

The key keeps its keystore name, variable and page. It gains the sign-in sheet's own words where it has them: the vendor's name for the key, the step title and where to look on the page (`create_label`, `create_note`), and the vendor's own permission names per level (`permissions`).

## Blocked flags (`runtime.blocked_flags`)

The runner refuses these flags when a caller passes them, before anything starts: a one-letter flag inside any short-flag cluster (case-sensitive), a longer flag by its exact name before `=` in any ASCII case, and a scoped flag wherever its subcommand runs, also behind leading flags and after `--`. Pinned `runtime.args` and the runner's profile flag are never refused. A CLI's own aliases, abbreviated long flags, camelCase spellings and `@file` response files are matched only where they are listed here by name; yargs dot-notation (`--name.x`, `-n.x`) is refused whole by `runtime.block_dotted_flags` (below). `test_args`, `login_args` and triggers pass (`crates/plugin/tests/builtin_blocked_flags.rs`).

- `--temporary-account` (global)
- `--temporaryAccount` (global)
- `--local` (at read-only)

`runtime.blocked_arg_substrings` is `[":file"]`, at every level: any argument holding it, in any case, is refused. New in 1.3.0, `--<flag>:file <path>` reads a flag's value from a file, and `--dry-run` prints the request it would send. So `cf zones list --name:file <profile>/config/cloudflare/config/default.json --dry-run` printed the profile's `oauth_token` and `refresh_token` in full, and `dns records list --zone:file` did too (both seen, with a made-up credential). Pill does not scrub them, since cf keeps them and Pill never sees them. The cost: a value that itself holds `:file` (a KV key named `user:file1`) is refused too. `crates/plugin/tests/cloudflare_integration.rs` holds it.

On a blocked flag the same form (`dist/file-options-*.mjs`) is refused twice over: `--temporary-account:file t`, with `true` in `t`, turns that flag on; `--temporaryAccount:file` does too (both seen on `cf auth whoami`, which refuses the flag itself and so makes no account). The entries above already refuse both: the runner, the hub and the node read a flag's name up to its first `=`, `:` or line break. `crates/plugin/tests/cloudflare_integration.rs` holds that.

cf bundles yargs with camel-case expansion and `temporary-account` is a global boolean (`dist/global-options-*.mjs`), so `--temporaryAccount` is blocked with it (source only: running it could create an account). Dotted flags: yargs dot-notation is on by default (the bundle in `dist/src-*.mjs` carries yargs-parser's `dot-notation` switch), so `--temporary-account.x=1` and `--temporaryAccount.x=1` set `temporary-account` to an object, which is truthy (yargs 17; source and generic yargs only, not run against cf for the same reason), and the exact-name `blocked_flags` match cannot name an unbounded dotted suffix. Closed by `runtime.block_dotted_flags: true`: the runner, the hub and the node refuse every caller word that is a dotted flag before anything starts, any `--` or `-` word whose name before `=` holds a `.`, also after `--`. The single-dash rule holds under either yargs `short-option-groups` setting: with the default (on), `-s.x=1` nests through yargs-parser's own single-dash branch (verified on yargs-parser 18, 20 and 21 and yargs 17 in a clean cloud sandbox); with it off, `-sandbox.x=1` is a dotted long flag (verified on yargs-parser 21.1.1). A value after `=` (`--env=prod.env`), a plain word (`req.bru`) and a negative number (`-1.5`) still run; a cluster with an attached dotted value (`-ab.c`) is refused, so such a value goes in its own word; pinned `runtime.args` and the host's setup steps are never refused, and the error never repeats the word (`crates/plugin/tests/block_dotted_flags.rs`). cf itself turns `short-option-groups` off for `access curl` (`parserConfiguration({"populate--":!0,"parse-positional-numbers":!1,"short-option-groups":!1})`), where `-temporary-account.x=1` would nest; `access` is a blocked subcommand, and the single-dash rule refuses that form anyway, so unblocking `access` needs no change here. `safety_notes` still tells agents never to pass these flags in any form. Residual: `--local` (a short-lived local Miniflare) still runs above read-only; see Known gaps.

## Calls from elsewhere (re-audit, 2026-12-16)

Verdict: **KEEP** (read at `cf` 1.1.0, npm tarball `dist/` and `dist/_meta/{commands,hand-written-commands}.json` read: 3071 generated commands plus 55 hand-written ones).

KEEP reason: any `cf` call loads `./cloudflare.config.ts` as JS in node. `build`, `deploy`, `init` and `workers check` bundle and run project code locally.

1. **Egress.** `api.cloudflare.com`, `dash.cloudflare.com` and `ai-search.developers.cloudflare.com`: no wildcard. This bar passes.
2. **Token printing.** The token is `CLOUDFLARE_API_TOKEN` (env), and auth profile management refuses while it is set (`dist/login-TXbR2aJl.mjs`, "Cannot manage auth profiles while CLOUDFLARE_API_TOKEN is set"). `access token` (Access JWTs) sits under the already-blocked `["access"]`.
3. **Escapes (open).**
   - `project-settings-*.mjs` walks up from the cwd for `cloudflare.config.ts` and loads it through `@cloudflare/config` `loadAndParseConfig` (executed as JS). Commands that resolve the account, zone or Worker call it (`context-*.mjs`).
   - A caller who can get a file named `cloudflare.config.ts` into the run's folder therefore runs JS holding `CLOUDFLARE_API_TOKEN`. For example, a command that downloads Worker or Durable Object content with an output path.
   - `build`, `deploy` (`--prebuilt` optional), `init` (`--install`, `--package-manager`), `workers check` (runs the Worker locally) and `containers build`/`ssh` are local build or exec tools.
   - `block_dotted_flags` is already `true`.
4. **Smoke argv** (for completeness). `["user","tokens","verify"]` with a dummy token should get HTTP 401 (`Invalid API Token`) from `api.cloudflare.com`.
5. **New blocks.** None.

## Reachable from elsewhere by default (2026-12-20)

The verdicts above were written when an integration was reached from other machines only once the owner turned that on. That is no longer so: every connected integration, Cloudflare included, is reachable from the owner's other machines and sandboxes by default, once a project has an access grant for it, and the owner turns it off for a connection with the "Other machines and sandboxes" switch in Settings. A call from elsewhere still runs on the machine that keeps the connection, in a scratch folder of its own, with network access only to the hosts `permissions.network` names and no programs but its own, its interpreter and its named helpers; its sign-in and saved secrets never leave that machine. The blocks below hold for every caller, the owner's own agents included.

- **Project code.** Every `cf` call loads `./cloudflare.config.ts` as JavaScript, and `build`, `deploy` and `init` run project code. A call starts in a scratch folder that holds only the files its caller gave it (`input_files`, since 2026-12-27) and, from elsewhere or given any, may run only `cf`'s own programs. No caller's `cloudflare.config.*` or top-level `package.json` can be among those files ("Files given to a run" below), so no caller's project config is loaded there, but the CLI is a build tool by design and its everyday commands stay open.
- **Still open (trade-off).** What a call may change is bounded by the API token's own permissions and the grant's level. Give the profile's credential the narrowest scope the granted projects need, or turn the switch off.

## Native sign-in and 1.3.0 (2026-12-23)

- **Commands, 1.1.0 to 1.3.0.** `dist/_meta/commands.json` and `hand-written-commands.json` of both were compared: 85 generated commands added, 14 removed, and the same 54 hand-written ones. The hand-written registry (`dist/src-*.mjs`) is the same too, its hidden names included: `login`, `whoami`, `self-upgrade`, `update` and `tools`. None of the new commands updates cf, opens a listener or tunnel, or signs in. The only command aliases are still `access tcp`'s `ssh`, `rdp` and `smb`.
- **The one-time code.** cf prints, on stderr, `To authorize cf, please visit:`, the page, `and enter the code:`, then the code, each on a line of its own with empty lines between. The codes are 8 letters and digits in mixed case (`JaH6TtUh`). Pill reads the code from the line under the words that ask for it, and `You have 5 minutes to approve this request.` as how long it works (`OwnerStepParser`, `crates/proto/src/integrations_exec.rs`), with that output word for word as its test.
- **From a data centre.** The device sign-in started normally on the cloud sandbox: Cloudflare gave it a page and code and no challenge.
- **`tier_subcommands.read_only`.** 63 entries. Each was checked against 1.3.0's own command list: it names exactly one command, with none under it, and that command is a `GET`; the rest are `auth whoami`, `whoami`, `auth scopes`, `auth list`, `cli search`, `docs search` and `schema`, which only read. The answer of every listed API command was then read in Cloudflare's published schema (https://github.com/cloudflare/api-schemas, `openapi.json`, 2026-12-23), and these reads are left out for what they print:
  - A credential: `tunnels token get`, `turnstile widgets get` (the widget's secret), `dns zone-transfers tsigs`, `stream keys` and `live-inputs`, `images keys`, `logpush` jobs (destination credentials) and `builds deploy-hooks`.
  - Environment variables: `pages list|get` and `pages deployments list|get` (`env_vars`, plain values as they are, and the `web_analytics_token`), `workers list|get` (`previews_base_config.env`, plain-text bindings with their values), `workers versions list|get` (`bindings[].text` and `json`), `builds list|get` (`build_trigger_metadata.environment_variables`). cf prints them as they are.
  - Header values an author set, often a secret shared with an origin: `rulesets get` and `rulesets entrypoint get` (`action_parameters.headers`). `rulesets list` names the rulesets without their rules.
  - Recorded changes and application data: `audit-logs list` (`oldValue`, `newValue`), `workflows instances get` (`params`, `output`), `kv keys get`, `r2 objects get`.
  - Any SQL: `d1 query` and `d1 raw`. `d1 migrations list` too, as how it handles its bookkeeping table was not checked.

  What stays listed can still show text as its author wrote it: DNS record values, a key's or an object's own metadata (`kv keys list`, `kv metadata get`, `r2 objects list`), a custom hostname's metadata, a tunnel's metadata and origin settings, page rule targets, and build logs (`builds logs`, `pages deployments history logs get`), which hold whatever the build printed. `hyperdrive` never returns its password or client secret, and `workers secrets list` gives names alone. `auth whoami` prints the account's email address, and `user get` the person's email address, name, telephone, country and postcode.
- **A sign-in already on the machine.** cf keeps its own in `~/.config/cloudflare/config/default.json`, or, on its default settings with a keychain present, in `default.enc` beside it with the key in the OS keychain (service `cloudflare`). Pill never reads the second. It reads the first for **Use existing sign-in**, and never offers or copies one that holds a refresh token, which `cf auth login`'s does: that token is the person's own, and two programs refreshing one could end each other's session.

## 1.4.0 and parallel calls (2026-12-24)

**1.3.0 to 1.4.0.** Both tarballs were compared, and both versions run against a stand-in for Cloudflare's API.

- **Commands.** The same 3142 generated and 54 hand-written ones, none added or removed. Only the options or help of `migrate`, `queues subscriptions create`, `ssl mtls-certificates create` and `o11y agents traces events` changed.
- **`tier_subcommands.read_only`.** All 63 entries name the same command, send the same requests (`GET` only) and end the same way in both. For the 56 that call the API, the answer's fields in Cloudflare's published schema are the same at the revisions the two releases were made from (`9ae39072`, `194ec6f3`), so what was left out for what it prints still stands.
- **`--dry-run`** now shows the request as it is sent, and fails where the real call would. A file to upload shows as its path and size, never its contents. `--<flag>:file` still prints the file it reads, the profile's refresh token included (seen on 1.4.0 with a made-up credential), and the module that reads it is byte for byte the same: `blocked_arg_substrings` stays `[":file"]`.
- **`CF_DELEGATION=1`** still works: with a `cf` in the project's own `node_modules`, that copy ran without the variable and did not run with it.
- **Sign-in.** The same `@cloudflare/workers-auth` (0.20.4), default scopes, `whoami` answers, `bin/cf`, install scripts (none), dependencies and Node floor.

**Two calls renewing one sign-in.** cf renews a run-out access token with no lock, and rewrites `default.json` in place rather than by a rename. Cloudflare's refresh tokens work once, so calls at the same moment send the same one.

- With a real account (cf 1.4.0, Linux, read-only scopes, the kept expiry set to the past before each round, signed out after): 22 rounds of 2, 5 or 6 calls at once. The sign-in outlived every round, and the file was whole after each. 6 of the 80 calls failed with `Unexpected end of JSON input`: they read the file while another call was writing it. cf reads its sign-in before each request, so a call of one request sent nothing; one of several (`cf deploy`) may have done part of its work. `safety_notes` says to run a read once more, and to check before repeating a change.
- With a stand-in that treats a reused token as Cloudflare was measured to (https://github.com/cloudflare/workers-sdk/pull/15136#issuecomment-6808639834: the same new token within about 20 seconds, `invalid_grant` for both after 60): no sign-in lost in 90 rounds of 2 or 8 calls on each version, some of them up to 4 seconds apart in their answers.
- **No lock in Pill.** It would guard against a loss that was not seen, and to be safe would have to hold a profile's calls one behind another, a long `cf deploy` included. What it would save is the rare failed call above. Look again if Cloudflare stops forgiving a token reused at once: with a stand-in that forgives nothing, every parallel round ended the sign-in, and calls one after another never did.
- **What a lock would not help.** A call killed after Cloudflare gave the new token and before cf kept it leaves the old one behind, and the sign-in ends if it is next used over a minute later (5 of 5 on the stand-in). The owner then signs in again.

**Credentials for one product.** Read from the answers in Cloudflare's schema at `194ec6f3`; these run at Standard and Admin:

- Made: `r2 temporary-credentials create`, `tunnels token get`, `tunnels management-token create`, `mesh nodes token get`, `zero-trust access service-tokens create|rotate`, `iam oauth-clients create|rotate-secret`, `turnstile widgets create|rotate-secret`, `stream keys create`, `stream videos token create`, `images keys create`, `realtime turn keys create`, `realtime sfu apps rotate-secret`, `realtime moq relays tokens create`, `realtime kit meetings participants tokens refresh`, `containers registries credentials generate`, `magic-transit ipsec-tunnels psk generate`, `network-quality tokens create`, `managed-defense vulnerability-discovery repositories create-token`, `dns zone-transfers tsigs create`, `ssl origin-ca-certificates create`.
- Printed by a read: `turnstile widgets get`, `images keys list`, `dns zone-transfers tsigs list|get`, `stream webhooks get`, `alerting destinations webhooks list|get`, `realtime moq relays tokens list`, `ssl origin-tls-client-auth zone-certificates list|get`, `zero-trust casb webhooks list|get`.

They stay. Each opens one product and is the everyday way to set it up (a tunnel's connector needs its token), where an API token can be given any of the account's permissions and is blocked for that. cf's default sign-in does not ask for a scope to make OAuth clients. None can be kept for Admin alone today: `blocked_subcommands` holds at every level, and `tier_subcommands` would need Standard's whole list of allowed commands written out.

## Files given to a run (2026-12-27)

`integration_exec` can put files of the calling thread's in a run's folder (`input_files`). It is off for every integration whose manifest does not say `runtime.allow_input_files`; Cloudflare's says it, because a deploy is files.

**The owner's decision, 2026-12-27: `block_js_configs`.** The empty folder was what kept the escape in item 3 of "Calls from elsewhere" shut: `cf` runs a `cloudflare.config.ts` it finds as JavaScript, with `CLOUDFLARE_API_TOKEN` in its environment, and scrubbing cannot stop code that re-encodes a token. The choices were to accept that, to keep files off, or to take files but none that `cf` runs as code. The last was chosen.

What `cf` 1.4.0 does with a caller's files was read in its published bundle and run on a clean cloud sandbox, with a made-up token:

| Given | What happened | Held by |
|---|---|---|
| `cloudflare.config.ts` | Run as code by an ordinary call, the token in reach | `blocked_input_files`, any depth and case. `cf` looks for this one name; the five other extensions are blocked for a later release |
| Any file, with `workers types --config <file>` (`-c`, `--c=`) | Run as code whatever its name (`notes.ts`, `data.mjs`), the token in reach | `blocked_subcommands`: `workers types`. Its only input is a config it runs, and no list of names can hold it |
| `package.json` at the top | `build` and `deploy` hand over to the project's own Wrangler or Vite, in `node_modules`; Wrangler then runs a `[build] command` in `wrangler.toml` | `blocked_input_files`, `/package.json`. One deeper is allowed, since a Worker's bundle in `.cloudflare/output` holds one; what `cf init` does with one is the next row |
| `sub/package.json` with a `file:` dependency, to `cf init sub`; or a framework's config, a `package-lock.json` and a tarball, to `cf deploy` or `cf build` | Not held in the sandbox: with no terminal `cf` asks nothing, writes its own `package.json` and runs `npm install`, whose install scripts ran the given code, the token in reach. With `npm` not startable: `spawn npm ENOENT`, and nothing ran | Every run given files is held in the OS's sandbox, where `npm` does not start (below) |
| `wrangler.toml` or `wrangler.jsonc` alone | `build` and `deploy` stop: "cf can't run this project until its Wrangler config is migrated". The `[build] command` did not run | Allowed |
| `hugo.toml` with a program in `node_modules/.bin` | `build` started `hugo`, which failed with `EACCES`: files given to a run are never executable | Allowed |
| `hugo.toml`, `pnpm-lock.yaml` and `.pnpmfile.cjs` | The `.pnpmfile.cjs` did not run | Allowed |
| `.cloudflare/output` | `deploy --prebuilt` and `workers versions create --prebuilt` read it; none of the bundle ran | Allowed: the way to deploy |

`migrate --wrangler-config` takes `.toml`, `.json` and `.jsonc` alone (source only).

- **No run is ever given** `.git`, `.npmrc`, `.yarnrc`, `.yarnrc.yml`, `bunfig.toml`, `.env`, `.env.*` or `.envrc`, whatever a manifest says. Names are matched as a disk that ignores case would take them. The hub refuses before it reads a file, and the machine that runs it refuses again.
- **Never at Read-only**, nor beside a secret lease.
- **A static folder names its Worker after the run's folder.** `cf deploy site` reads no Wrangler config, and `cloudflare.config.ts` cannot be given, so the Worker gets a random name. `safety_notes` sends agents to the prebuilt output, which carries its own.
- **`pages deploy` always fails** in this release ("Legacy Pages is not supported in `cf`").
- **Every run given files is held in the OS's sandbox**, a call from a thread on the machine that keeps the connection as much as one from elsewhere. `cf build`, `cf init`, `cf migrate` and a `cf deploy` without `--prebuilt` detect a framework from the files given, then install its packages or start its build tool by name, and no list of names covers all that feeds them (lockfiles, tarballs, `node_modules`, each framework's own config). So the names above are not what stops that code: in the sandbox `cf` starts no `npm`, shell, `hugo` or other tool of the machine's, and reaches only the hosts `permissions.network` names. What needs one then fails, and the prebuilt output is the way to deploy. The hub marks the run, the machine refuses files for one that is not marked, and a machine that cannot hold a run in a sandbox is given no files.
- **What is left.** `cf` runs on Node, so Node itself may start in the sandbox. No command was found that hands it a given file, beside the two blocked above (`cloudflare.config.*`, `workers types --config`). Look again at `cf/config` whenever the pinned `cf` version changes: `cf migrate` writes a `cloudflare.config.ts` that imports it, and it would resolve to a given `node_modules/cf`. In 1.4.0 no command loads that file in the run that writes it; one that did would run given code in the sandbox with the token. A local call given no files is not held: `cf init <dir>` or `cf build` on a project of the machine's own runs that project's code with the token, as running `cf` there by hand does.

## Windows (2027-01-01)

Checked on Windows 11 Pro 26H2 as a standard user, with Node.js 26.15.1 and the pinned version, installed by the node's own npm path (`docs/plugins/integration.md`, `npm` on Windows). `cf --version` and `cf auth whoami --json` ran (the second with a made-up token: it reports the token's source and never says it is valid), on the machine itself and held in an AppContainer. `CLOUDFLARE_AUTH_USE_KEYRING=false` keeps a sign-in out of Windows Credential Manager too. No sign-in was completed there. **Triggers** (`poll`), and a call given `input_files`, run held in an AppContainer on the PC that keeps the integration too, and need the network: on Windows that takes the one-time administrator setup (`pill-node setup-windows-confinement`), without which each is refused. Neither was run there.

## A call from elsewhere gives back only its renewed sign-in (2027-01-02)

A call from another machine or a sandbox gets empty folders of its own in place of the profile's, gone with the run, `HOME` and the `XDG_*` ones among them, a call given files too. Node looks for modules in `$HOME/.node_modules`: left by such a call, one would run at the next `cf` on the machine itself, where nothing confines it.

The call is given a copy of the sign-in alone: `config/cloudflare/config/default.json` (up to 256 KiB).

**What comes back.** Once the call is over, whatever it ended with and after a timeout too, the node reads that copy again: only a plain file of one name, within its size, held open and never through a link. Where it is another than the call was given, it goes in the profile's file with `oauth_token`, `refresh_token`, `expiration_time`, `scopes` and `api_token` alone. The file is written only under the profile's lock, and only while the profile's own is still, byte for byte, what the call was given (a new `0600` file, moved into its place): a sign-in made meanwhile or another call's renewal stays, and a profile removed meanwhile is not made again. Nothing else the call wrote comes back, and no file is made that the profile did not have. One with no `oauth_token` or refresh token, or with another `api_token` (which no call renews) is not taken, nor is any where the profile's own has not both: a profile signed in by an API token alone never changes. Why nothing was put back is in the node's log, never with a token in it, and never fails the call.

**What stays in the profile.** The node's first start that does this writes that file of each profile anew with the same five names. Everything else in the profiles' folder is moved to `integrations/set-aside/cloudflare-<id>` in the node's data, and never deleted from there; folders with nothing in them are deleted. Nobody signs in again, but for a profile whose file is over 256 KiB, is not laid out as cf writes it, holds no token or is no plain file: that is moved with the rest. Where something in the profile can't be moved, a folder in it holds more than 65,536 names or, on Windows, a name in it is one Windows refuses, the whole profile is moved; where the profile's own folder can't be (`chflags uchg` on macOS, which is first taken off the folders it is found on), all of the tool's profiles are. The node's log says each time to sign in again. On Windows a file another program holds open is tried again for about half a second. One still held by then (a sharing or lock violation) moves nothing more: the next start tries again. Access still denied by then does not pass by itself, and moves the whole profile. It is tried again at the next start too while a sign-in copied from this machine's own cf, cut short, may still put a profile back as it was. Removing the profile deletes its part of it too.

**Still open (trade-offs).** A caller that can have the CLI write its own tokens there could leave others for the account the profile already has, where it is signed in with a refresh token: they are checked for their form, not asked about. Calls at the same moment each have a copy: the first renewal put back stays, and the other's is dropped. What was measured of calls renewing at once (1.4.0 and parallel calls, above) was with one file they all read before each request. Now a call from elsewhere that runs long keeps the copy it began with: if another renewed the sign-in meanwhile, and this one renews it over about 20 seconds later, it sends a refresh token already used, which Cloudflare may answer by ending the sign-in for both, and the owner signs in again. A call the node itself does not see the end of (stopped with it, or killed) puts nothing back.
