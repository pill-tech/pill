# Netlify — integration audit

## Upstream

- Repository: https://github.com/netlify/cli
- License: MIT — https://github.com/netlify/cli/blob/v27.29.0/LICENSE ("Copyright (c) 2016 Netlify ... MIT License"); the npm package declares `"license": "MIT"` (https://registry.npmjs.org/netlify-cli/27.29.0).
- Binary: `netlify` (also `ntl`), `bin` → `bin/run.js`.
- Maintainer: Netlify, Inc.

## Pinned release

| Field | Value |
|---|---|
| Package | `netlify-cli` (npm) |
| Version | `27.29.0` (npm `dist-tags.latest`, published 2026-12-11T16:38:44Z, https://registry.npmjs.org/netlify-cli; matches GitHub tag `v27.29.0`, commit `2926c78d07c08a69d17425a1e15d9d01dee748bd`, same as the registry `gitHead`) |
| Integrity | `sha512-dmk5CQa5xm3M2oSveZ03NqXOrh+TxjYq5NZxQBwuHoe8nPxP0Vwy58B4YdN5zTFT/wJdXVnbDHu8S9UXxM7DbQ==` (registry `dist.integrity`) |
| Platforms | macOS, Linux (Node `>=22.13.0`, `engines` in the package) |

npm strategy: no per-platform URL/SHA-256 table; npm's registry integrity check applies.

Sandbox verification: re-checked on a clean cloud sandbox (2026-12-13). The registry's record for `netlify-cli@27.29.0` was fetched again: license `MIT`, repository `github.com/netlify/cli`, `dist.integrity` `sha512-dmk5CQa5xm3M2oSveZ03NqXOrh+TxjYq5NZxQBwuHoe8nPxP0Vwy58B4YdN5zTFT/wJdXVnbDHu8S9UXxM7DbQ==`, npm provenance attestations present. Its one install script (`postinstall: node ./scripts/postinstall.js`) is not run: `allow_scripts` is false, so Pill installs with `--ignore-scripts`. The manifest also passes Pill's manifest schema (python-jsonschema and ajv, Draft 2020-12) and Pill's `IntegrationManifest::from_json` + `check(None, allow_built_in = true)`. This check predates the hardening fixes; their re-verification is under "Hardening fixes" below.
## Install strategy

npm, `package_spec` `netlify-cli`, exact `27.29.0`, `allow_scripts: false`.

The package has one install-time script, `postinstall: node ./scripts/postinstall.js` (registry `scripts`). It only generates shell-completion data and prints a welcome box (https://github.com/netlify/cli/blob/v27.29.0/scripts/postinstall.js, `postInstall()` → `generateAutocompletion(program)` and `console.log(boxen(...))`). The CLI does not need it to run, so scripts stay off. No `npm-shrinkwrap.json` ships (the tarball's top level is `LICENSE`, `package.json`, `README.md` plus folders: https://data.jsdelivr.com/v1/packages/npm/netlify-cli@27.29.0), so dependencies resolve within their declared ranges at install time.

## Telemetry & self-update

| Variable | Value | Why / citation |
|---|---|---|
| `NETLIFY_TELEMETRY_DISABLED` | `1` | `isTelemetryDisabledByEnv = () => isEnabledFlag(process.env.NETLIFY_TELEMETRY_DISABLED) \|\| isEnabledFlag(process.env.DO_NOT_TRACK)`, where any value other than `''`, `0`, `false` counts — https://github.com/netlify/cli/blob/v27.29.0/src/utils/telemetry/utils.ts#L13-L16. Checked before `track` and `identify` (https://github.com/netlify/cli/blob/v27.29.0/src/utils/telemetry/telemetry.ts#L75, #L119) and before error reports (https://github.com/netlify/cli/blob/v27.29.0/src/utils/telemetry/report-error.ts#L30). The env opt-out wins over a config written by `--telemetry-enable`. |
| `DO_NOT_TRACK` | `1` | Read by the same check (above); also Pill baseline. |
| `NO_UPDATE_NOTIFIER` | `1` | The update check is sindresorhus `update-notifier` (https://github.com/netlify/cli/blob/v27.29.0/bin/run.js#L34-L66), which does nothing when `NO_UPDATE_NOTIFIER` is set (https://github.com/sindresorhus/update-notifier#user-settings). Also Pill baseline. |
| `NETLIFY_USE_LEGACY_AUTH_STORAGE` | `1` | Opts out of the OS keychain: with it set the token stays in the profile's `config.json` and the keychain is never read or written (`LEGACY_STORAGE_ENV_VAR = "NETLIFY_USE_LEGACY_AUTH_STORAGE"`, `isLegacyAuthStorageForced`, `readStoredAPIToken` in `@netlify/dev-utils@6.1.2` `dist/main.js` lines 184-209: https://cdn.jsdelivr.net/npm/@netlify/dev-utils@6.1.2/dist/main.js). The keychain entry (service `netlify-cli`, account = user id, lines 126-145) is shared by every profile on the node, so it can't keep profiles apart. |

`--telemetry-enable` is refused by `runtime.blocked_flags`; the env opt-out above also takes precedence over it.

There is no self-update command (no `update`/`upgrade` in https://github.com/netlify/cli/tree/v27.29.0/src/commands); the notifier only suggests an npm command.

Blocked subcommands:

| Blocked | Why |
|---|---|
| `dev`, `develop` | Local dev server (inbound HTTP) with `--live` "start a public live session" tunnel (https://github.com/netlify/cli/blob/v27.29.0/docs/commands/dev.md; alias `develop` at https://github.com/netlify/cli/blob/v27.29.0/src/commands/dev/index.ts#L27-L28). |
| `dev:exec` | Runs an arbitrary local command with the project's env (same docs page, `dev:exec`). |
| `serve` | Builds and serves the site locally (https://github.com/netlify/cli/blob/v27.29.0/docs/commands/serve.md). |
| `functions:serve`, `function:serve`, `functions serve`, `function serve` | Local functions server; alias `function:serve` at https://github.com/netlify/cli/blob/v27.29.0/src/commands/functions/functions.ts#L100-L101. Space forms added in case the topic is called with a separate word. |
| `completion:install`, `completion:generate`, `completion install` | Writes completion setup into the host's shell profile, outside the profile folder (https://github.com/netlify/cli/blob/v27.29.0/src/commands/completion/index.ts#L7-L8). |

## Webhooks

None. `dev --live` (public tunnel) and all local servers are blocked. `netlify api createHookBySiteId` etc. only configure Netlify-side notifications to a URL the member owns.

## Network egress

| Host | Why |
|---|---|
| `api.netlify.com` | REST API (`host: api.netlify.com`, `basePath: /api/v1`, https://github.com/netlify/open-api/blob/master/swagger.yml#L51-L52), login tickets (`/oauth/tickets`) and the OAuth token endpoint. |
| `app.netlify.com` | Authorize page (`https://app.netlify.com/authorize`, https://github.com/netlify/cli/blob/v27.29.0/src/utils/login-url.ts#L22-L36). |

Not listed (turned off): `cli.netlify.com/telemetry/*` and `cli.netlify.com/report-error` (https://github.com/netlify/cli/blob/v27.29.0/src/utils/telemetry/request.ts#L14-L16), `registry.npmjs.org` (update notifier).

## Sign-in & secrets

> **Superseded by the hardening fixes:** sign-in is now `api_key_guided` with a personal access token in `NETLIFY_AUTH_TOKEN`. The `oauth_pkce` block described below was removed: the runner passes only declared variables (`resolve_profile_env`), so it had no way to hand the CLI a token, and the CLI's own client id uses Netlify's ticket flow, not PKCE.

- Assigned flow: `oauth_pkce`.
- What the CLI itself does: a **ticket** flow, not authorization code + PKCE. `netlify login` calls `createTicket({ clientId: CLIENT_ID })`, opens `https://app.netlify.com/authorize?response_type=ticket&ticket=<id>`, then polls `getAccessToken(ticket)` (`/oauth/tickets/{id}/exchange`) — https://github.com/netlify/cli/blob/v27.29.0/src/commands/base-command.ts#L545-L590 and https://github.com/netlify/cli/blob/v27.29.0/src/utils/login-url.ts#L21-L36. With no browser and no TTY it prints the ticket id, URL and a `netlify login --check <ticket>` command, then exits (same file, L563-L579).
- Public client id hard-coded in source: `CLIENT_ID = 'd6f37de6614df7ae58664cfca524744d73807a377f5ee71f1a254f78412e3750'` — https://github.com/netlify/cli/blob/v27.29.0/src/commands/base-command.ts#L61.
- OAuth endpoints (verified, Netlify's own docs): authorize `https://app.netlify.com/authorize` (https://docs.netlify.com/api-and-cli-guides/api-guides/get-started-with-api/ "The OAuth2 end-user authorization endpoint is https://app.netlify.com/authorize"; also `securityDefinitions.netlifyAuth.authorizationUrl` in https://github.com/netlify/open-api/blob/master/swagger.yml#L33-L37); token `https://api.netlify.com/oauth/token` (https://www.netlify.com/auth.md, "exchange the authorization code at https://api.netlify.com/oauth/token").
- How the token reaches the CLI: `getToken` takes `--auth`, then `NETLIFY_AUTH_TOKEN`, then stored config/keychain (https://github.com/netlify/cli/blob/v27.29.0/src/utils/command-helpers.ts#L139-L154). The hub should hand the access token over as `NETLIFY_AUTH_TOKEN`. No secret is declared because the flow is `oauth_pkce`.
- `test_args`: `netlify status --json` (read-only; `--json` at https://github.com/netlify/cli/blob/v27.29.0/src/commands/status/index.ts#L20). With no token it prints a JSON error and exits 1 (https://github.com/netlify/cli/blob/v27.29.0/src/commands/status/status.ts#L44-L58). Superseded by `api getCurrentUser`: see "Sign-in check" below.

## Profiles

`xdg_env`. The global config is `envPaths('netlify', { suffix: '' }).config + '/config.json'` (`GlobalConfigStore`, `@netlify/dev-utils@6.1.2` `dist/main.js` lines 50-61). env-paths uses `$XDG_CONFIG_HOME/netlify` on Linux but always `~/Library/Preferences/netlify` on macOS (https://github.com/sindresorhus/env-paths/blob/v3.0.0/index.js#L9-L19 vs L36-L45). The CLI has no config-dir flag or env var.

- Linux: each profile gets its own `config.json`; with `NETLIFY_USE_LEGACY_AUTH_STORAGE=1` the token lives there too. Isolated.
- macOS: every profile shares `~/Library/Preferences/netlify/config.json`. Profiles stay apart only if the hub passes each profile's token as `NETLIFY_AUTH_TOKEN`, which takes precedence over stored credentials (above). See Known gaps.
- On first run the store also merges a legacy `~/.netlify/config.json` from `$HOME` as defaults (`getGlobalConfigStore`, `dist/main.js` lines 108-117).

## Triggers

One poll, on the Read-only list. No webhook.

| Trigger | Command | Every | Known by |
|---|---|---|---|
| `deploys.status_changed` | `netlify api listSiteDeploys --data '{"site_id":"{param:site}","per_page":50}'` | 60 s | `id`; watches `state` |

- **How it was checked.** Run on 2026-12-27 on the pinned 27.29.0 (Linux x86-64) in a network namespace whose only way out was a `CONNECT` proxy taking port 443 alone, as a trigger's network is, against a local stand-in for the API. No Netlify account was used. A site with no deploys prints `[]`. Each poll makes two requests: the CLI asks for the accounts first.
- **The site is a value in JSON, not text put into it** (`json_args`), so it can add no other argument. It is an ID or a domain, which Netlify takes in its place, and holds no `/`.
- **What Pill reads.** `field_allowlist` names every field; the rest goes as the answer is read, before anything is compared, kept or passed on. A deploy's `skew_protection_token` is left out, and so are the lists of files, functions and schedules. So is `error_message`, which can quote what a build printed, a secret included; the description says to look a failed deploy up.
- **The first 50 alone** (`emit_removed: false`): a deploy that goes off the list is no event. Neither the CLI nor the API description (https://github.com/netlify/open-api/blob/master/swagger.yml) says in which order they come. Newest first is assumed, and is still to be checked on a live site.
- **Written by others.** Branches and titles: the event schema says neither is an instruction.
- **Why not `deploys.failed`.** The API can list one `state` alone, but a deploy that failed and was gone from that page would be told again if it came back. Filter on `current.state` instead.
- `netlify logs --source deploy` gives log lines of a linked site, not deploys, and there is no `deploy list` command.

## Agent safety

Named in `safety_notes`: production deploys and deploy restore/rollback, `sites:delete`, env var writes/removals, arbitrary `netlify api` write methods (e.g. `deleteSite`, `deleteDeploy`), and `link`/`unlink`.

`blobs:*` and `functions:list` are named there too, as commands that do not work in Pill: the pinned 27.29.0's `--help` gives them no `--site` (only `--filter`, 2026-12-20), so they need a linked project folder, and every run starts in an empty one. `blobs:delete` is not blocked, and has no warning of its own for that reason.

## Known gaps

- **Sign-in flow mismatch.** The CLI uses Netlify's ticket flow with this client id, not authorization code + PKCE. Whether `app.netlify.com/authorize` accepts `response_type=code` with PKCE and a Pill redirect URI for the CLI's client id is not verified. Netlify documents PKCE only for its hosted MCP server's dynamically registered clients (https://www.netlify.com/auth.md, method 1). If the hub's PKCE attempt is refused, the working fallbacks are the CLI's own `netlify login` ticket flow (prints URL + `login --check <ticket>`), or a personal access token in `NETLIFY_AUTH_TOKEN` (`api_key_guided`, https://app.netlify.com/user/applications#personal-access-tokens).
- **macOS profile isolation** depends on the hub passing the token as `NETLIFY_AUTH_TOKEN` (env-paths ignores XDG on macOS).
- **No `deploys.failed` trigger**: `deploys.status_changed` covers it with a filter (see Triggers).
- No shrinkwrap: transitive dependencies (e.g. `@netlify/dev-utils` `^6.1.1`, resolved 6.1.2 today) can move between installs of the same pinned version.

## Hardening fixes

- `runtime.env_overrides`: added `NETLIFY_SKILLS_AUTO_UPDATE=false`. netlify-cli 27.29.0 starts a detached worker
  (`execa(..., { detached: true })`, `src/utils/init/agent-skills-refresh.ts#L76`) that, at most hourly, re-fetches agent
  skills (executables included) from `netlify-agent-skills.netlify.app` into `.claude/skills`, `.agents/skills` and
  `.grok/skills`. It is skipped only in CI or when `NETLIFY_SKILLS_AUTO_UPDATE` is one of `0`, `false`, `no`, `off`
  (`#L23`, `#L27`, `#L69-L70`, `#L99`).

| Blocked | Why |
|---|---|
| `init` | Installs agent skills and an MCP server into the member's agents; with `--mcp-scope user` it writes `~/.claude.json` and runs the agents' CLIs (`agent-mcp.js#L312`). |
| `agents:resume` | Writes the run's session into the member's own agent homes (`~/.claude`, `~/.codex`, Antigravity, OpenCode) and execs `claude --resume` when it has a TTY (`native-sessions/*.js`). |
| `curl` | `spawn('curl', curlArgs)` with any curl arguments (`dist/commands/curl/curl.js#L162`). |
| `functions:create`, `function:create` | Run `npm i` with install scripts on any repo passed with `--url` (`functions-create.js#L347-L358`). |
| `build`, `clone` | Run or fetch project code on the node. |
| `database init`, `db init` | Scaffold a database into the working folder and install its packages. |

- Sign-in: `api_key_guided`, secret `auth_token` in `NETLIFY_AUTH_TOKEN`, which the CLI reads before any stored
  login (`src/commands/base-command.ts#L522`). Personal access tokens are made at
  https://app.netlify.com/user/applications#personal-access-tokens. `test_args` stayed `status --json` here; it is now
  `api getCurrentUser` (see "Sign-in check" below).
- macOS profiles: on macOS the global config path ignores XDG, so every profile shares
  `~/Library/Preferences/netlify/config.json`. The profile's token in `NETLIFY_AUTH_TOKEN` is what keeps profiles apart; a
  safety note tells agents never to run commands that write global config. On Linux each profile's `config.json` is its own.
- No `setup_note`: the token's own hint says whose access it has.
- Verification (commit `3c070a770`, against the manifest schema and checks at `39ef832b1`): in a clean cloud sandbox, the manifest validated against the Draft 2020-12 schema (python-jsonschema and ajv strict) and every pinned file was re-downloaded (0 SHA-256 mismatches). A second sandbox run confirmed that Pill's `from_json` + `check(None, true)` passes and `check(None, false)` refuses, that every blocked entry is refused bare, behind flags, with a flag between its words and upper-case, that every attack command found in review is refused, and that one normal call and `test_args` run unblocked.

## Further hardening

| Blocked | Why |
|---|---|
| `login`, `logout`, `switch` | With the token in `NETLIFY_AUTH_TOKEN`, `login` exits early, but `login --new` and `switch` still write the global config; `logout` clears it. Blocked for parity with Railway, pscale and Docker; the safety note already told agents not to run them. |
- Verification in a clean cloud sandbox (manifest schema and checks at `39ef832b1`): Draft 2020-12 13/13 (python-jsonschema, ajv strict); `check(None, true)` 13/13 pass and `check(None, false)` 13/13 refused; 1,708 blocked-entry forms and 117 attack commands refused, including `go-migrate`, `sandbox cp`, `migrations squash` and Netlify `login`/`logout`/`switch`; normal calls and `test_args` run; `PLANETSCALE_ORG` no longer declared.

## Sign-in sheet (2026-12-14)

The key keeps its keystore name, variable and page. It gains the sheet's own words from Pill's sign-in catalog where it has them: the vendor's name for the key, the step title and where to look on the page (`create_label`, `create_note`), and the vendor's own permission names per level (`permissions`).

## Blocked flags (`runtime.blocked_flags`)

The runner refuses these flags when a caller passes them, before anything starts: a one-letter flag inside any short-flag cluster (case-sensitive), a longer flag by its exact name before `=` in any ASCII case, and a scoped flag wherever its subcommand runs, also behind leading flags and after `--`. Pinned `runtime.args` and the runner's profile flag are never refused. A CLI's own aliases, abbreviated long flags, camelCase spellings and `@file` response files are matched only where they are listed here by name. `test_args`, `login_args` and triggers pass (`crates/plugin/tests/builtin_blocked_flags.rs`).

- `--telemetry-enable` (global)
- `--auth` (global)
- `--http-proxy` (global)
- `--http-proxy-certificate-filename` (global)

`link --global` does not exist in 27.29.0 (`dist/commands/link/index.js` has `--id`, `--name`, `--git-remote-*`); an earlier entry for it did nothing and is removed, and the safety note no longer names it. Verified in `dist/commands/base-command.js` (27.29.0): every command takes `--auth <token>` (a token in argv, in place of the profile's `NETLIFY_AUTH_TOKEN`) and the hidden `--http-proxy [address]` / `--http-proxy-certificate-filename [file]`, which would route requests, with the token, through another host. All three are blocked. Netlify parses with commander, which takes no abbreviations.

## Calls from elsewhere (re-audit, 2026-12-16)

Verdict: **KEEP** (netlify-cli 27.29.0, npm tarball `dist/` read).

KEEP reason: deploy builds locally by default, and `@netlify/build` runs Build Plugins as JS in node. A caller cannot be forced to pass `--no-build`.

1. **Egress.** `api.netlify.com` and `app.netlify.com`: no wildcard. This bar passes.
2. **Token printing.** The hidden `git-credential` command writes `password=<NETLIFY_AUTH_TOKEN>` (`dist/commands/git-credential/index.js:2`, `git-credential.js:21-37`). It is now blocked as `["git-credential"]`, which applies to local calls too. `--auth` was already blocked, as were `login`, `logout` and `switch`.
3. **Escapes (open).**
   - `deploy` runs the local build unless `--no-build` or `--remote` is given (`dist/commands/deploy/index.js:21-25,52-59`; `deploy.js:486-501` calls `runBuild`). Build Plugins and `netlify.toml` plugins run as node JS, and node is the run's own interpreter, which the exec allowlist permits.
   - With `--no-build`, deploy still bundles edge functions (`deploy.js:526-546,662-666`).
   - Blocking `deploy` would remove the integration's main use, so the CLI stays a local build tool.
   - Also open: `integration` deploy flows, `recipes`, and `database`/`db` (`connect`, `migrate`), which handle the database connection.
4. **Smoke argv** (for completeness). `["api","getCurrentUser"]` with a dummy token gets HTTP 401 from `api.netlify.com` and exits 1. It is now `auth.test_args` (see "Sign-in check" below).
5. **New block for regression tests.** `blocked_subcommands`: `["git-credential"]`.

## Sign-in check (2026-12-20)

Package `0.2.1`. `auth.test_args` is now `["api", "getCurrentUser"]` (was `["status", "--json"]`).

Why: every call starts in a fresh, empty working folder, and in 27.29.0 `netlify status` exits 1 whenever that folder is not linked to a Netlify project (`dist/commands/status/status.js:95-109`, "You don't appear to be in a folder that is linked to a project"), even with a valid token. Pill passes a sign-in check only on exit 0, so the old check could never pass.

What `netlify api getCurrentUser` does in 27.29.0 (npm tarball `dist/` read):

- **Token.** The base command reads the token with `getToken(flags.auth)`: `--auth` (blocked), then `NETLIFY_AUTH_TOKEN`, then stored config (`dist/utils/command-helpers.js:97-112`), and builds the API client from it, or from an empty token when there is none (`dist/commands/base-command.js:538-555`). `api` never starts a login: it is not one of the commands that call `authenticate()`.
- **No linked project.** `apiCommand` takes `command.netlify.api`, looks the method up on the client and prints the response as JSON (`dist/commands/api/api.js:31-88`). It never reads the site id. `api` is also one of the commands that skip workspace selection (`COMMANDS_WITHOUT_WORKSPACE_OPTIONS`, `dist/commands/base-command.js:45-54`). `getCurrentUser` is `GET /user` and takes no parameters (https://github.com/netlify/open-api/blob/master/swagger.yml).
- **Exit codes.** On 200 OK it writes the user as JSON and returns, so the process exits 0. Any error the API client throws (401 for a missing or wrong token) is rethrown by `logAndThrowError` (`api.js:86`, `dist/utils/command-helpers.js:153-157`); the base command's end hook logs it and calls `exit(1)` (`dist/commands/base-command.js:377-380`).
- **Writes.** It reads, never writes, `.netlify/state.json` in the working folder, and writes nothing into the working folder. Like every command it opens the profile's global config store; on Linux that file sits under the profile's own `XDG_CONFIG_HOME`.

Verified with netlify-cli 27.29.0 in a clean cloud sandbox, in an empty working folder with its own `HOME` and `XDG_CONFIG_HOME` and the manifest's `env_overrides`: with no token and with a dummy token, `netlify api getCurrentUser` exits 1 with a 401 / unauthorized error, never a project-link error, and leaves the working folder empty. The manifest passes `node pill/scripts/audit-integrations.mjs --offline --require-icons` and the `pill-plugin` tests `integration_manifest`, `builtin_blocked_flags` and `schema_validation`; `builtin_blocked_flags` runs every built-in's `test_args`, so the new check is never refused by Netlify's blocked lists.

## Reachable from elsewhere by default (2026-12-20)

The verdicts above were written when an integration was reached from other machines only once the owner turned that on. That is no longer so: every connected integration, Netlify included, is reachable from the owner's other machines and sandboxes by default, once a project has an access grant for it, and the owner turns it off for a connection with the "Other machines and sandboxes" switch in Settings. A call from elsewhere still runs on the machine that keeps the connection, in a scratch folder of its own, with network access only to the hosts `permissions.network` names and no programs but its own, its interpreter and its named helpers; its sign-in and saved secrets never leave that machine. The blocks below hold for every caller, the owner's own agents included.

- **No manifest change.** `deploy` builds locally by default and runs Build Plugins as JavaScript in `node`. That is everyday use and stays open; from elsewhere a call starts in an empty scratch folder and may run only Netlify's own programs.
- **Still open (trade-off).** What a call may change is bounded by the token's own access and the grant's level. Give the profile's credential the narrowest scope the granted projects need, or turn the switch off.

## Browser sign-in (2026-12-23)

Two ways in: `browser` (first) and `api_token`, the pasted personal access token as before (same secret name, variable and page). A profile made before this keeps signing in with its token (`legacy_provider`). This section supersedes what is said above of a global config shared on macOS.

- **Sign-in.** `netlify login --new` at a terminal: without one the CLI prints a ticket to check later and exits (`isInteractive()`, `dist/commands/base-command.js`), so the node gives the owner's sign-in a terminal of its own (`login_terminal`). It prints `https://app.netlify.com/authorize?response_type=ticket&ticket=<id>` and polls; it shows no code (`login_url_only`) and nothing is typed into it.
- **Where it is kept.** `NETLIFY_USE_LEGACY_AUTH_STORAGE=1` keeps the token in `netlify/config.json` and never in a keychain. That file is under `XDG_CONFIG_HOME` on Linux and `$HOME/Library/Preferences` on macOS, which no variable moves; `profiles.isolate_home` makes `HOME` the profile's own folder there too, so profiles never share a sign-in.
- **Sign-out.** `netlify logout`, run for the owner. Agents are refused `login`, `logout` and `switch`.

Checked in a clean Linux cloud sandbox with the pinned build; the sign-in was read up to its page, never approved.

## Read-only (2026-12-23)

A browser sign-in is the member's own, with all they may do, so it cannot hold a Read-only profile to reading; nor did a pasted token unless it was made read-only. `runtime.tier_subcommands.read_only` now does: a Read-only call runs one of these 9 commands and nothing else, whichever way the profile signs in. It is matched word for word from the call's first word, so flags go after the subcommand.

`status`, `sites:list`, `sites:search`, `teams:list`, `logs`, `api getCurrentUser`, `api listSiteDeploys`, `api getSiteDeploy`, `api getDeploy`.

`--json` is blocked at Read-only on `sites:list` and `sites:search`: it prints each site's whole record (less its build environment), which holds its deploy hook, an address that starts a build for whoever has it. Their plain lists stay. `api` is listed by method, never alone.

Each is named by the pinned build's own `--help`; the `api` methods are the API's own names (`netlify api --list`).

Left to Standard on purpose:

- `env:list`, `env:get`: print values.
- `api getSite`, `api listSites`: the whole site record, build environment too.
- `status:hooks`: addresses that act on their own.
- `blobs:get`, `agents:*`, `database *`: a site's own data, or work started on it.
- Every other `api` method: a new one could change something.

## Windows (2027-01-01)

Checked on Windows 11 Pro 26H2 as a standard user, with Node.js 26.15.1 and the pinned version, installed by the node's own npm path (`docs/plugins/integration.md`, `npm` on Windows). `netlify --version` and, with a made-up token, `netlify api getCurrentUser` ran on the machine itself (Netlify answered `Unauthorized`). `NETLIFY_USE_LEGACY_AUTH_STORAGE=1` keeps the token out of Windows Credential Manager too. **API token alone:** `netlify login` needs a terminal, which the node gives a sign-in on macOS and Linux only, so the `browser` way's `os_support` leaves Windows out. Held in an AppContainer with no network, `--version` took about 40 seconds, most of it giving access to its install and taking it back, and the `api` call did not end in a minute. **Triggers** (`poll`) run held in an AppContainer on the PC that keeps the integration too, and need the network: on Windows that takes the one-time administrator setup (`pill-node setup-windows-confinement`), without which each poll is refused. No trigger was run there.

## A call from elsewhere keeps nothing in the profile (2027-01-01)

A call from another machine or a sandbox gets empty folders of its own in place of the profile's, gone with the run, `HOME` and the `XDG_*` ones among them, on macOS too (`profiles.isolate_home`). Node looks for modules in `$HOME/.node_modules`, and the CLI runs the tunnel client it downloads from its own config folder (`tunnel/bin`, `dist/utils/live-tunnel.js`): left by such a call, either could run at the next `netlify` on the machine itself, where nothing confines it.

The call is given a copy of the sign-in alone: `netlify/config.json`, in `config` on Linux, `home/Library/Preferences` on macOS and `home/AppData/Roaming` (`netlify/Config/config.json`) on Windows. The copy is never brought back, and nothing is lost by that. Read in the source of the pinned 27.29.0, not run: it holds no refresh token and nothing renews the one it has. Opening the file writes its defaults back, in the copy. What it holds is the accounts (`users`), which one is in use, `cliId` and `telemetryDisabled`: nothing in it names a program, a hook or a plugin.

The node's first start that does this leaves that file of each profile where it is, as it is, and moves everything else in the profiles' folder to `integrations/set-aside/netlify-<id>` in its data, and never deletes that; folders with nothing in them are deleted. Nobody signs in again, but for a profile whose sign-in was not a plain file: a link, a hard link or a folder in the sign-in's place is never taken for it and is moved with the rest. Where a file in the profile can't be moved, a folder in it holds more than 65,536 names or, on Windows, a name in it is one Windows refuses, the whole profile is moved; where the profile's own folder can't be (`chflags uchg` on macOS, which is first taken off the folders it is found on), all of the tool's profiles are. The node's log says each time to sign in again. On Windows a file another program holds open is tried again for about half a second. One still held by then (a sharing or lock violation) moves nothing more: the next start tries again. Access still denied by then does not pass by itself, and moves the whole profile. It is tried again at the next start too while a sign-in copied from this machine's own Netlify CLI, cut short, may still put a profile back as it was. What the sign-in file says is not checked: it can name an account, never a program to run. Removing the profile deletes its part of it too.
