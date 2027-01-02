# Heroku: audit

`dev.pill.heroku` · package `0.1.0` · audited 2026-12-15.

| | |
|---|---|
| Upstream | https://github.com/heroku/cli |
| License | `ISC` |
| Program | `heroku` |
| Pinned | `11.15.0` via `npm` (`heroku`) |
| Catalog | `software_cloud` · `app_hosting` · tier `open_source_cli` |
| Sign-in | `device_code` in the browser (default), or `api_key_guided` (`HEROKU_API_KEY`) |
| Runs | `any_node` on macos, linux; proxied through the hub |

Paths below are inside the installed npm tree: `H/` is `node_modules/heroku/`, `C/` is `node_modules/@heroku-cli/command/lib/`, and `O/` is `node_modules/@oclif/`. Every check ran in clean cloud sandboxes, with `npm install --ignore-scripts heroku@11.15.0` and strace.

## Provenance

npm `heroku@11.15.0` is `dist-tags.latest` (2026-12-15). Its record says `license: ISC`, `repository: git+https://github.com/heroku/cli.git`, `gitHead: 90f1456c679e520dc3fbe7ef7c36e43cec18dca1`, and `dist.integrity: sha512-6VMTpTzWNzO3KzIQsfZiZ4mal36VkN1BqggoAWIDIO9p2OE1qw07/zTWOodEGV6/JhAbMuoHz/zIKAfwTTi64A==`. The npm strategy relies on the registry's integrity check, so no SHA-256 is pinned. `heroku --version` → `heroku/11.15.0 linux-x64 node-v24.22.1`.

## Install

`npm` only, as the catalog requires (`audit-integrations.mjs` policy `dev.pill.heroku`). The standalone tarballs and installers bundle their own Node and update themselves (`oclif.update.s3`, `https://cli-assets.heroku.com`). `allow_scripts: false`: the published package's only lifecycle scripts are `prepare` (husky, skipped outside a git checkout), `prepack`, `prepublishOnly` and `postpublish`, none of which runs on install. The tarball ships no `npm-shrinkwrap.json`, so npm resolves dependencies within their declared ranges at install time.

## Telemetry

The CLI sends Herokulytics, OpenTelemetry spans and Sentry errors from oclif hooks (`H/package.json` `oclif.hooks`: `prerun/collect-and-send-herokulytics`, `postrun/send-otel-telemetry`, `finally/send-otel-and-sentry-errors`, `init/setup-otel-telemetry`, `command_not_found/setup-otel-telemetry`). Each hook returns early unless `isTelemetryEnabled()` (`H/dist/lib/analytics-telemetry/telemetry-utils.js`):

```js
if (process.env.DISABLE_TELEMETRY === 'true') { return false; }
```

Only the string `true` counts, so pill's baseline `DISABLE_TELEMETRY=1` would leave telemetry **on**. The manifest sets `env_overrides.DISABLE_TELEMETRY: "true"`, the baseline's equal, which the runner keeps as written. The credential manager's own Sentry reporter has the same check (`C/credential-manager-core/lib/cli-command-telemetry.js` `shouldReportCredentialErrorsToSentry()`).

## Updates

| Override | Why |
|---|---|
| `HEROKU_DISABLE_AUTOUPDATE=1` | `@oclif/plugin-update`'s init hook returns early when `config.scopedEnvVarTrue('DISABLE_AUTOUPDATE')` (`O/plugin-update/dist/hooks/init.js:18`). Otherwise it writes `autoupdate` to the cache folder and spawns `heroku update --autoupdate` in the background. In the sandbox that showed up as `Error: spawn heroku ENOENT`. |
| `HEROKU_SKIP_NEW_VERSION_CHECK=true` | `@oclif/plugin-warn-if-update-available` skips its registry lookup when `config.scopedEnvVarTrue('SKIP_NEW_VERSION_CHECK')` (`O/plugin-warn-if-update-available/lib/hooks/init/check-update.js`). Otherwise it spawns a child that fetches `https://registry.npmjs.org`. |
| `NO_UPDATE_NOTIFIER=1`, `DO_NOT_TRACK=1` | pill's baseline. |

strace of `heroku auth:whoami`:
- **Without** the two overrides it connected to the npm registry's Cloudflare addresses (`104.16.x.34`), spawned `node …/get-version heroku … https://registry.npmjs.org`, and wrote `autoupdate`, `autoupdate.log` and `version` to the cache folder.
- **With** them it connected only to api.heroku.com's CloudFront addresses, spawned no update child and wrote no update files.

`update` is also blocked, along with every plugin command.

## Sign-in, and nothing of the host's

- `HEROKU_API_KEY` wins before any stored credential is looked up (`C/api-client.js` `getAuthEntry()`):

  ```js
  if (process.env.HEROKU_API_KEY) { this._account = undefined; this._auth = process.env.HEROKU_API_KEY; return {…}; }
  ```

  The netrc, Keychain and Secret Service handlers are reached only after that (`getStoredAuth`). With a sentinel `~/.netrc` in `HOME`, `auth:whoami`, `apps`, `ps:wait` and `pg psql` never opened it (strace `openat`), and the file stayed byte-identical. No `security` or `secret-tool` process ran with the key set.
- **Only while `HEROKU_API_KEY` is set.** The node sets only the secrets a profile actually keeps. With the key absent, `getAuthEntry()` falls through to `getStoredAuth()`, which reads `~/.netrc` at `os.homedir()` (or the Keychain or Secret Service); there is no variable that moves it. pill keeps the real `HOME` on macOS, so a local run of a profile whose key was never saved would act as the owner's own `heroku login`. On Linux the node gives a profile a `HOME` of its own, so the fallback finds nothing. The manifest cannot close this: refusing a run when a declared `auth.secrets` entry is not kept is a platform follow-up. Until then, setup asks for the key and proves it with `test_args` (`auth:whoami`) before it finishes.
- `security dump-keychain` appears only in `MacOSHandler.listAccounts()` (`C/credential-manager-core/credential-handlers/macos-handler.js:62`), which the `accounts*` commands use. They are blocked, as are `login`, `logout` (which removes Keychain and netrc entries) and `auth:token`.
- Git: the init hook `configure-git-credential-manager` runs `git config --global credential.https://git.heroku.com.helper "!heroku git:credentials"` (`H/dist/lib/git/git.js:24-27`). pill points `GIT_CONFIG_GLOBAL` at a file of the run's own (until 2027-01-01 the profile's `config/gitconfig`, where the line landed in the sandbox). The hook runs at every command, so each run sets the line again and none needs one kept. The person's `~/.gitconfig` is untouched. `git:credentials`, the helper itself, prints the token to git, so callers may not run it.
- `test_args` is `auth:whoami`: read-only, and it fails with "Invalid credentials provided" on a bad key.

## Folders

oclif sets `cacheDir = scopedEnvVar('CACHE_DIR') || macosCacheDir() || dir('cache')`, and `macosCacheDir()` is `~/Library/Caches/heroku` on macOS (`O/core/lib/config/config.js:276`, `:343`). The cache holds `terms-of-service`, `lastrun` and `version`. So `profiles.extra_dir_envs` points `HEROKU_CACHE_DIR` at the profile's own `cache/heroku`. The config and data folders already follow pill's `XDG_*` on every OS (`dir()`, `:165`). A proxied run never writes to the member's `~/Library`.

## Blocked subcommands

Commands are colon-joined (`oclif.topicSeparator` unset, so `:`). A space form does not dispatch: `heroku auth whoami` prints the `auth` topic's help, and `heroku apps destroy --app x --confirm x` fails with "Nonexistent flags", running `apps` (list). Space forms are blocked too, wherever a topic word could otherwise reach the command. Aliases come from `oclif.manifest.json` of the core and its bundled plugins (373 commands).

| Blocked | Why |
|---|---|
| `login`, `auth:login`, `logout`, `auth:logout` (and `auth login`, `auth logout`) | Write or clear the host's Keychain, Secret Service or `~/.netrc`; `logout` also invalidates the API session. `login` refuses to run with `HEROKU_API_KEY` set anyway. |
| `auth:token` (`auth token`), `git:credentials` (`git credentials`), `authorizations:create`, `authorizations:info`, `authorizations:rotate`, `authorizations:update` (`authorizations update`), `clients:create`, `clients:info`, `clients:rotate` | Print a token or a client secret: `authorizations:update` passes the PATCH response to the same `display()` that prints `Token:` (`H/dist/lib/authorizations/authorizations.js`). Only `HEROKU_API_KEY` is scrubbed from output, so any other token would reach a transcript. |
| `accounts`, `accounts:add`, `accounts:current`, `accounts:remove`, `accounts:set` | The host's stored logins. On macOS, listing them runs `security dump-keychain`. |
| `update`, `autoupgrade` (defensive: no 11.15.0 command has that name), `plugins`, `plugins:install` (`plugins:add`), `plugins:link`, `plugins:update`, `plugins:uninstall` (`plugins:unlink`, `plugins:remove`), `plugins:reset`, `plugins:inspect` | Self-update and unpinned plugin code. |
| `autocomplete`, `autocomplete:create`, `autocomplete:doctor`, `autocomplete:options`, `autocomplete:script` | Write shell completion caches and print rc snippets. |
| `pg:psql` (`psql`), `data:pg:psql`, `pg:push`, `pg:pull`, `redis:cli` (and `pg psql`, `data pg psql`, `pg push`, `pg pull`, `redis cli`) | Interactive database shells, or a local `pg_dump`/`pg_restore` against the host's databases. |
| `ps:exec`, `ps:forward`, `ps:socks`, `ps:copy` (and `ps exec`, `ps forward`, `ps socks`, `ps copy`), `run`, `run:inside`, `console`, `rake`, `ci:debug` (`ci debug`), `repl` | SSH into a dyno, a **local port forward or SOCKS listener**, an scp of a dyno's files (`ps:copy` turns on Heroku Exec for the app, then copies over SSH), or an interactive one-off dyno or REPL. The hidden `console` and `rake` commands are `run console` and `run rake …` (`new Dyno({attach: true, …})`). `run:detached` stays allowed and is named in `safety_notes`. |
| `config:edit` (`config edit`) | Opens `$EDITOR` on the config vars. |
| `local`, `local:run`, `local:start`, `local:version` | Run the app locally: a web server on the host. |
| `mcp`, `mcp:start` | A long-running stdio MCP server. `mcp` is a topic word, blocked defensively. |
| `container` (a topic word, blocked defensively), `container:login`, `container:logout`, `container:push`, `container:pull`, `container:release`, `container:rm`, `container:run` | Drive the host's Docker, with credentials in the host's `~/.docker`. |
| `dashboard`, `open`, `apps:open`, `addons:open`, `ci:open`, `orgs:open`, `pipelines:open`, `addons:docs` (`addons docs`), `data:pg:docs` (`data pg docs`), `pipelines:setup` (`pipelines setup`) | Open a browser on the host: `addons:docs` calls `open(url)` unless `--show-url`, `data:pg:docs` opens a host app named by `--browser`, and `pipelines:setup` ends by opening the dashboard. |
| `search` | `@oclif/plugin-search`'s interactive picker: it needs a raw-mode TTY and crashes on pill's null stdin. Blocked for tidiness. |
| `keys:add` | Runs `ssh-keygen` into the host's `~/.ssh` when no key exists (`H/dist/commands/keys/add.js:11`). |

| Blocked flag | Why |
|---|---|
| `--json`, `-j` on `authorizations` and `clients` | The plain lists show only description, id, scope and expiry (`authorizations`) or name, id and redirect URI (`clients`), so they stay runnable. `--json` prints the raw API objects (`hux.styledJSON`), which carry `access_token.token` and the client `secret`. |

In all: 97 `blocked_subcommands` entries and 4 `blocked_flags` entries.

A mistyped command never runs a near match. `@oclif/plugin-not-found` asks before running its suggestion only on a TTY; pill runs without one. In the sandbox, `heroku psq`, `heroku plugins:instal x` and `heroku logn` each printed "… is not a heroku command" and exited.

Named in `safety_notes`, not blocked: `apps:destroy`, `addons:destroy`, `pg:reset`, `pg:backups:restore`, `config:set` and `config:unset` (each restarts dynos), `releases:rollback`, `ps:scale`, `ps:restart`, `maintenance:on`, `pipelines:promote`, `auth:2fa:disable`, `run:detached`, and the commands that print secrets: `config`, `config:get`, `releases:info` (every config var of that release), `pg:credentials:url`, `data:pg:credentials:url`, `redis:credentials` (`--reset` rotates them), `pg:backups:url` (a signed link to the whole dump) and `drains` (drain URLs, which often carry an API key). `webhooks:add` and `drains:add` make Heroku send to an address; they open nothing on the member's machine.

## Read-only

`tier_subcommands.read_only` lists 41 commands that only read and print no secret, each a whole command id, aliases included: `apps`, `apps:info`, `apps:errors`, `apps:stacks`, `addons`, `addons:info`, `addons:plans`, `addons:services`, `releases`, `releases:output`, `ps`, `logs`, `domains`, `domains:info`, `pipelines`, `pipelines:info`, `auth:whoami` (`whoami`), `regions`, `buildpacks`, `buildpacks:info`, `features`, `features:info`, `labs`, `labs:info`, `access`, `certs`, `certs:info`, `spaces`, `spaces:info`, `teams`, `members`, `orgs`, `pg:info` (`pg`), `pg:backups:info`, `redis:info` (`redis`), `maintenance`, `status` and `version`.

Each was checked in the manifest for its flags (no action flags) and in its source for what it prints. Left out on purpose:
- `config`, `config:get`, `pg:credentials*`, `data:pg:credentials*`, `redis:credentials` and `pg:backups:url`: they print secrets.
- `releases:info`: unless `--json` is given it always fetches `/apps/:app/releases/:version/config-vars` and prints every value (`H/dist/commands/releases/info.js`), the same output as `config`.
- `drains`: prints each drain's URL, and `--json` the whole objects. Common drains carry credentials in the URL (Datadog's `…?dd-api-key=<KEY>`, Sumo Logic's tokenized paths).
- `notifications`: it marks what it shows as read (`PATCH /user/notifications/:id`, `H/dist/commands/notifications/index.js:26`).
- `pg:backups`: `static strict = false`, so it accepts extra words.
- `ps:type`: resizes dynos when given arguments.

Each listed id is one word, so `apps` never admits `apps:destroy`.

## Webhooks and listeners

None of its own. The commands that open a local listener (`ps:forward`, `ps:socks`, `local*`) are blocked.

## Triggers

Two polls of one app, both on the read-only list. No webhook.

| Trigger | Command | Every | Known by |
|---|---|---|---|
| `releases.new` | `heroku releases --app {param:app} --num 100 --json` | 60 s | `id`, newest first |
| `dynos.state_changed` | `heroku ps --app {param:app} --json` | 30 s | `id`; watches `state` |

- **Never `releases:info`**, which prints every config var. `releases` prints a change's description, which names the vars and not their values.
- `releases` asks for 15 by default, newest first (`src/commands/releases/index.ts`, 11.15.0). `--num 100` covers a burst. Read from source, not run against Heroku.
- **A release's `status` is the one it had when first seen**, often `pending`: its later success or failure is no new event. A release phase's `output_stream_url` is in the event.
- **`dynos.state_changed` is a list compared with the last one.** The first poll takes note; then each item is `added`, `changed` or `removed`. A removal has only `previous`, so a filter on `current` or `snapshot` never passes one on. Over 1,000 items the poll fails rather than miss any.
- **A restarted dyno is a new one**, with a new `id`: `removed` and `added`. Heroku restarts each about once a day.
- A dyno's `command` reaches whoever waits on it.

## Network

`*.heroku.com`: `api.heroku.com`, `postgres-api.heroku.com`, `api.data.heroku.com`, `api.metrics.heroku.com`, `particleboard.heroku.com`, `kolkrabbi.heroku.com`, `telex.heroku.com`, `git.heroku.com` and the log-session and rendezvous hosts the API hands out. Also `api.status.salesforce.com`, which `heroku status` reads (`H/dist/commands/status.js:17`; it falls back to `status.heroku.com`, `:125`). The `create_url` (`https://dashboard.heroku.com/account/applications`) answered 200 on 2026-12-15. Telemetry hosts (Herokulytics and OTel on `backboard.heroku.com`, Sentry `*.ingest.us.sentry.io`) and `registry.npmjs.org` are reached only with telemetry or update checks on, which the overrides turn off.

## Advisories

OSV `npm/heroku@11.15.0`: `{}` (2026-12-15). `npm audit --omit=dev` on the resolved tree reports advisories in transitive dependencies only: 9 high (`@oclif/plugin-update` via `proxy-agent`; `basic-ftp`, `get-uri`, `pac-proxy-agent` and `proxy-agent` in the proxy chain; `@opentelemetry/*` DoS on malformed headers; `npm`; `tar`) and 44 moderate. The paths they sit on are self-update (off and blocked), plugin install (blocked), telemetry (off) and proxy auto-config (no proxy variable reaches the program). None is in the package itself.

## Hardening fixes

- Read-only drops `releases:info` (prints every config var) and `drains` (credentialed URLs). Both stay in Standard and are named in `safety_notes`.
- Blocked: `authorizations:update`, `ps:copy`, `console`, `rake`, `addons:docs`, `data:pg:docs`, `pipelines:setup` and `search`, with space forms where a topic word could reach them. Blocked flags: `--json`/`-j` on `authorizations` and `clients`. Plain-text output of both lists was read in 11.15.0's source and prints no token or secret.
- `~/.netrc` fallback with no saved key is documented above as a platform follow-up.
- Counts corrected: an earlier draft of this audit said 92 blocked and 45 Read-only; the manifest had 84 and 43. It now has 97 blocked entries, 4 blocked flags and 41 Read-only ids.

## Calls from elsewhere (re-audit, 2026-12-16)

Verdict: **KEEP** to the owner's switch, manifest unchanged. Checked against heroku 11.15.0 (npm tarball `dist/` and `oclif.manifest.json`, 360 commands). The old reason is closed (below), and the key's own printers (`auth:token`, `authorizations:*`, `clients:*`, `git:credentials`, `accounts`) were already blocked. But the re-audit criteria count a printed database connection string as a credential (they name Neon's `connection-string` as one to block), and Heroku prints them in many places: `config`, `config:get`, `releases:info`, `apps:diff`, `pg:credentials:url`, `redis:credentials` (listed under item 2 below). Blocking those would take config reads from the owner's own local agents too (a blocklist binds every call), and still would not close `run:detached env` followed by `logs`, which prints every config var through ordinary account powers. A narrow block cannot close it, so Heroku stays off; the list below is the map for a future pass (a per-tier block, or redaction of config values in what a run gives back).

The old KEPT reason was that `git:clone` runs `git clone` with `HEROKU_API_KEY` in its environment and `-- --config=credential.helper=!<cmd>`. It is now closed by the exec allowlist: `git` is never execve'd, so `git:clone`, `git:remote` and `apps:create`'s remote setup fail at the spawn. The `init` hook `configure-git-credential-manager` (`dist/hooks/init/configure-git-credential-manager.js`) also only spawns git, and is refused the same way.

1. **Egress.** `*.heroku.com` and `api.status.salesforce.com`, unchanged.
   - `*.heroku.com` is Heroku-owned. User apps live on `*.herokuapp.com`, which is not listed. It covers `api.`, `postgres-api.`, `particleboard.`, `kolkrabbi.`, `backboard.`, `git.` and the log-session hosts.
   - The API host comes from `HEROKU_HOST`/`HEROKU_API_URL` env only, not a caller flag.
   - `pg:diagnose` posts the database URL to `pgdiagnose.herokai.com` (`dist/commands/pg/diagnose.js:9,100-103`). Egress denies that host, so the call fails closed.
2. **Credential and connection-string printing.** The key itself: `auth:token`, `authorizations:*`, `clients:*`, `git:credentials` and `accounts` were already blocked. The core CLI has no generic `api` command, so blocking these commands really closes them. Now blocked (from a grep of every `config-vars`/`credentials`/`resource_url` reader in `dist/`):
   - `config` and `config:get`, which print `DATABASE_URL`/`REDIS_URL` with passwords (`commands/config/index.js`, `get.js`).
   - `releases:info`, which always prints that release's config vars (`commands/releases/info.js:31,61-69`).
   - `apps:diff`, which prints differing config values (`commands/apps/diff.js:36-44`).
   - `ci:config` and `ci:config:get`.
   - `pg:credentials:url` and `data:pg:credentials:url`.
   - `redis:credentials`, which prints `resource_url` (`commands/redis/credentials.js:26`).
   - `pg:fdwsql`, whose SQL carries the password (`commands/pg/fdwsql.js`).
   - `pg:backups:url`, a signed bearer URL to the dump (`commands/pg/backups/url.js:35`).
   - `spaces:vpn:config`/`info`/`wait`/`connections`, which print IPsec pre-shared keys (`lib/spaces/vpn-connections.js:15`, `--json` on `info`).
   - `telemetry:info`, which prints exporter headers such as API keys (`lib/telemetry/util.js:28-29`).

   **Applied since, in part:** the explicit credential, pre-shared-key and outside-post printers are blocked now (see "Reachable from elsewhere by default" at the end). `config`, `config:get`, `releases:info`, `apps:diff` and `ci:config` stay open: the blocks would bind every call, local ones too, and `run:detached env` plus `logs` (below) reads the same values anyway.
3. **Escapes.**
   - Already blocked: `login` and `logout` (incl. the `auth:*` forms), `plugins*`, `update`/`autoupgrade`, `autocomplete*`, `pg:psql`/`psql`, `pg:push`/`pull`, `redis:cli`, `ps:exec`/`forward`/`socks`/`copy`, `run`, `run:inside`, `console`, `rake`, `ci:debug`, `repl`, `config:edit`, `local*`, `mcp*`, `container*`, browser openers and `search`.
   - oclif `command_not_found` (`@oclif/plugin-not-found`) asks only on a TTY (`lib/index.js`: `process.stdin.isTTY ? … : false`), so a typo never runs a blocked command.
   - The command aliases (`login`, `logout`, `psql`, `local:start`, `open`) are already covered.
   - Other spawns (openssl in `certs:generate`, psql in the pg-extras commands) fail at the exec allowlist. Database ports (5432 and others) are outside 80/443.
   - oclif has no dotted flags.
4. **Smoke argv.** `["auth:whoami"]` with a dummy `HEROKU_API_KEY` should get HTTP 401 `Invalid credentials provided.` from `api.heroku.com`.
5. **Blocks it would take (the credential, key and outside-post printers among them applied since; config readers not).** `["config"]`, `["config:get"]`, `["releases:info"]`, `["releases","info"]`, `["apps:diff"]`, `["apps","diff"]`, `["ci:config"]`, `["ci:config:get"]`, `["ci","config"]`, `["pg:credentials:url"]`, `["pg","credentials:url"]`, `["pg","credentials","url"]`, `["data:pg:credentials:url"]`, `["data","pg","credentials","url"]`, `["redis:credentials"]`, `["redis","credentials"]`, `["pg:fdwsql"]`, `["pg","fdwsql"]`, `["pg:backups:url"]`, `["pg","backups","url"]`, `["pg:diagnose"]`, `["pg","diagnose"]`, `["spaces:vpn:config"]`, `["spaces:vpn:info"]`, `["spaces:vpn:wait"]`, `["spaces:vpn:connections"]`, `["spaces","vpn"]`, `["telemetry:info"]`, `["telemetry","info"]`. No flag or network change.

Residual: a standard or admin grant can still use account-level API powers that expose config indirectly. Examples: `run:detached env` followed by `logs`, `access:add` of another user, or `drains:add` to an outside URL. These are capabilities of the token's account, bounded by the grant's tier, not printing by the CLI.

### Live Linux proxy smoke

The node's `smoke_proxied_saas_clis_through_the_real_proxy` installed the pinned release as pill installs it and ran `auth:whoami` as a call from elsewhere in a clean cloud sandbox (Linux 7.0, `Net::UserNetns`: a user and network namespace of the run's own, seccomp, Landlock and the exec allowlist), with a dummy credential, through the run's real proxy. Result: exit 2, `Invalid credentials provided` from `api.heroku.com`. Verdict: kept (see the verdict above): the smoke passes, the reason is not the proxy.

### Why its printers stay open

Other kept manifests keep the hardening blocks their audit added (Azure's `rest`, Linear's `auth token`): each refuses a credential printer or an endpoint escape that no agent needs. Heroku's config printers (`config`, `config:get`, `releases:info`) are different, and stay open: reading config is everyday local use of the CLI, and `run:detached env` with `logs` reads the same values anyway, so blocking them would cost the owner's own agents without holding anything.

## Reachable from elsewhere by default (2026-12-20)

The verdicts above were written when an integration was reached from other machines only once the owner turned that on. That is no longer so: every connected integration, Heroku included, is reachable from the owner's other machines and sandboxes by default, once a project has an access grant for it, and the owner turns it off for a connection with the "Other machines and sandboxes" switch in Settings. A call from elsewhere still runs on the machine that keeps the connection, in a scratch folder of its own, with network access only to the hosts `permissions.network` names and no programs but its own, its interpreter and its named helpers; its sign-in and saved secrets never leave that machine. The blocks below hold for every caller, the owner's own agents included.

- **Closed now: explicit credential, key and outside-post printers.** Blocked in every colon, space and mixed form oclif accepts: `pg:credentials:url`, `data:pg:credentials:url`, `redis:credentials`, `pg:fdwsql`, `pg:backups:url`, `pg:diagnose` (it posts the database URL to an outside host), `spaces:vpn:config`, `spaces:vpn:info`, `spaces:vpn:wait`, `spaces:vpn:connections` and `telemetry:info`. None is an everyday agent call.
- **Still open (trade-off).** `config`, `config:get` and `releases:info` print `DATABASE_URL` and other config values with their passwords, and `run:detached env` followed by `logs` reads the same values through ordinary account powers. They stay open because reading config is everyday use, local and from elsewhere alike. A granted project on another machine can read an app's config through them. Give the profile's credential the narrowest scope the granted projects need, or turn the switch off.

## Browser sign-in (2026-12-23)

Two ways in: `browser` (first) and `api_token`, the pasted authorization as before (same secret name, variable and page). A profile made before this keeps signing in with its token (`legacy_provider`). This section supersedes what is said above of the host's `~/.netrc`, Keychain and Secret Service.

- **Sign-in.** `heroku login` refuses to run without a terminal (`HEROKU_NONINTERACTIVE_LOGIN`), so the node gives the owner's sign-in one of its own (`login_terminal`). It prints `Press any key to open up the browser to login or q to exit` on standard error and waits; the node types one line end, once (`login_terminal_enter_on`), and nothing else. It then prints `Opening browser to https://cli-auth.heroku.com/auth/cli/browser/<id>?requestor=...` and polls for up to 10 minutes; it shows no code (`login_url_only`). The terms-of-service address it may print first is never taken for the sign-in page.
- **The same network.** Heroku takes the approval only from the IP address `heroku login` ran from: the page's `requestor` carries it, and a browser anywhere else is told "IP address mismatch" ([Heroku Help](https://help.heroku.com/CBF0T4AJ/can-t-login-to-heroku-using-cli-getting-ip-address-mismatch), [changelog 1873](https://devcenter.heroku.com/changelog-items/1873)). So a member who is not at the profile's machine is told to approve from its network (`login_same_network`). A profile kept on a cloud machine is better given a token.
- **Where it is kept.** `HEROKU_NETRC_WRITE=true` selects the netrc alone: `getStorageConfig()` then names no native store, so neither macOS's Keychain nor Linux's Secret Service is read or written. The netrc is `$HOME/.netrc` and the account's name `$XDG_DATA_HOME/heroku/login.json`. `profiles.isolate_home` makes `HOME` the profile's own folder on macOS as it always is on Linux, so the person's own `~/.netrc` is never read or written, with a token or without.
- **The token wins.** `heroku login` refuses to run with `HEROKU_API_KEY` set, so a profile keeps the one way in it was made with: the hub refuses to move it to the other.
- **No sign-out command.** The way has no `logout_args`. `heroku auth:logout` also looks up the account in the native store and clears it, whatever `HEROKU_NETRC_WRITE` says, so on a Mac it could end the person's own Heroku sign-in. Removing the profile deletes its netrc and `login.json`; the session itself is ended at Heroku, under Account settings, Applications. Agents are refused every login and logout.

Checked in a clean Linux cloud sandbox with the pinned build; the sign-in was read up to its page, never approved.

## Windows (2027-01-01)

Checked on Windows 11 Pro 26H2 as a standard user, with Node.js 26.15.1 and the pinned version, installed by the node's own npm path (`docs/plugins/integration.md`, `npm` on Windows). `heroku --version` and, with a made-up key, `heroku auth:whoami` ran on the machine itself (Heroku answered `Invalid credentials provided`). `HEROKU_NETRC_WRITE=true` names no native store there either, so Windows Credential Manager is not used for the profile's sign-in; there is no sign-out command, for the reason above. **API token alone:** `heroku login` needs a terminal, which the node gives a sign-in on macOS and Linux only, so the `browser` way's `os_support` leaves Windows out. Held in an AppContainer with no network, `auth:whoami` did not end in a minute. **Triggers** (`poll`) run held in an AppContainer on the PC that keeps the integration too, and need the network: on Windows that takes the one-time administrator setup (`pill-node setup-windows-confinement`), without which each poll is refused. No trigger was run there.

## A call from elsewhere keeps nothing in the profile (2027-01-01)

A call from another machine or a sandbox gets empty folders of its own in place of the profile's, gone with the run, `HOME`, `XDG_DATA_HOME`, `XDG_CONFIG_HOME` and `HEROKU_CACHE_DIR` among them. The CLI loads user plugins, and updates of itself, from `$XDG_DATA_HOME/heroku`, and Node looks for modules in `$HOME/.node_modules`: left by such a call, any would run at the next `heroku` on the machine itself, where nothing confines it.

The call is given a copy of the sign-in alone: `home/.netrc` (`home/_netrc` on Windows) and `data/heroku/login.json`, which holds the account's name. The copy is never brought back, and nothing is lost by that. Read in the source of the pinned 11.15.0 and of the `@heroku-cli/command` it uses, not run: nothing in them renews a session. Every command only reads the netrc (or `HEROKU_API_KEY`), and `login`, `logout` and `accounts` alone write it. On a 401 with no terminal it stops with `HEROKU_NONINTERACTIVE_LOGIN` and writes nothing. With `HEROKU_NETRC_WRITE=true` it neither reads nor writes `login.json`. A `.netrc.gpg` beside the netrc, which would be read in its place by running `gpg`, is not brought.

The node's first start that does this leaves those files of each profile where they are, as they are, and moves everything else in the profiles' folder to `integrations/set-aside/heroku-<id>` in its data, and never deletes that; folders with nothing in them are deleted. Nobody signs in again, but for a profile whose sign-in was not a plain file: a link, a hard link or a folder in the sign-in's place is never taken for it and is moved with the rest. Where a file in the profile can't be moved, a folder in it holds more than 65,536 names or, on Windows, a name in it is one Windows refuses, the whole profile is moved; where the profile's own folder can't be (`chflags uchg` on macOS, which is first taken off the folders it is found on), all of the tool's profiles are. The node's log says each time to sign in again. On Windows a file another program holds open is tried again for about half a second. One still held by then (a sharing or lock violation) moves nothing more: the next start tries again. Access still denied by then does not pass by itself, and moves the whole profile. It is tried again at the next start too while a sign-in copied from this machine's own Heroku CLI, cut short, may still put a profile back as it was. What the sign-in file says is not checked: it can name an account, never a program to run. Removing the profile deletes its part of it too.
