# PlanetScale — integration audit

Base for source links: `https://github.com/planetscale/cli/blob/v0.363.0/` (written `P/` below).

## Upstream

- Repository: https://github.com/planetscale/cli
- License: Apache-2.0 (GitHub license API reports `Apache-2.0`). License file: https://github.com/planetscale/cli/blob/v0.363.0/LICENSE
- Binary: `pscale`, built from `./cmd/pscale/main.go` (P/.goreleaser.yml#L22-L27)
- Maintainer: PlanetScale, Inc. (`planetscale` GitHub organization)
- Language: Go, released with goreleaser

## Pinned release

- Version: `0.363.0` (tag `v0.363.0`, published 2026-12-11T17:12:43Z). This was `releases/latest` when checked on 2026-12-13.
- Release: https://github.com/planetscale/cli/releases/tag/v0.363.0

| Platform | Asset | SHA-256 |
|---|---|---|
| darwin_arm64 | https://github.com/planetscale/cli/releases/download/v0.363.0/pscale_0.363.0_macOS_arm64.tar.gz | `a6d11802d1f6d820976861696963435420cc111f45ff627e54c143943fa8c3b7` |
| darwin_x86_64 | https://github.com/planetscale/cli/releases/download/v0.363.0/pscale_0.363.0_macOS_amd64.tar.gz | `aba6c2ad1f6439602d8e9aa06f2934cf0660f4a6edc39e1f5dcb3f83471e9256` |
| linux_x86_64 | https://github.com/planetscale/cli/releases/download/v0.363.0/pscale_0.363.0_linux_amd64.tar.gz | `f29e1032adea1d349074dcb74e80fbd8ddd22d13441a0c84eda01e1128041081` |
| linux_arm64 | https://github.com/planetscale/cli/releases/download/v0.363.0/pscale_0.363.0_linux_arm64.tar.gz | `fedac2b4c6a15099827717d5d3132b6472b9f5a6cfa52ab906a6091a0ca65273` |

- Where the sums came from: the release's `pscale_0.363.0_checksums.txt` (https://github.com/planetscale/cli/releases/download/v0.363.0/pscale_0.363.0_checksums.txt). Each value also matches the GitHub API `digest` field of the same asset.
- Sandbox verification: re-checked on a clean cloud sandbox (2026-12-13). All four files were downloaded again and their SHA-256 recomputed: every sum matches the manifest, and each archive holds `pscale` at its root (`asset_pattern`). The manifest also passes the manifest schema (python-jsonschema and ajv, Draft 2020-12) and `IntegrationManifest::from_json` + `check(None, allow_built_in = true)`. This check predates the hardening fixes; their re-verification is in the Hardening fixes section below.
- Asset naming: goreleaser `name_template` `{{ .ProjectName }}_{{ .Version }}_{{ macOS | .Os }}_{{ .Arch }}` (P/.goreleaser.yml#L150-L157). Darwin archives are named `macOS`.
- Archive layout: the `archives` block has no `wrap_in_directory` and adds only `README.md`, `LICENSE` and `completions/*` (P/.goreleaser.yml#L150-L161). Every build sets `binary: "pscale"` (P/.goreleaser.yml#L27, #L43, #L62). So the program is `pscale` at the archive root on all platforms, which gives `asset_pattern: "pscale"`.
- Linux builds use `CGO_ENABLED=0`, so they are static (P/.goreleaser.yml#L44-L62). Darwin builds are CGO with `MACOSX_DEPLOYMENT_TARGET=11.0` (P/.goreleaser.yml#L10-L43).

## Install strategy

`github_release`: plain `.tar.gz` archives plus a published checksums file. The `.deb` and `.rpm` installers and the Homebrew tap are not used. Windows is not offered.

## Telemetry & self-update

| Override | Why | Citation |
|---|---|---|
| `PSCALE_NO_UPDATE_NOTIFIER=1` | The update check (GitHub `releases/latest` at `https://api.github.com/repos/planetscale/cli/releases/latest`, state cached in `~/.config/planetscale/state.yml`) runs before every command unless this variable is **present**, with any value. `CI`, `GITHUB_ACTION` and `BUILDKITE` also disable it. They are not set here because the dedicated opt-out is enough. | P/internal/update/update.go#L26-L50, #L97-L118, #L135; it is called from P/internal/cmd/root.go#L107-L131 |
| `DO_NOT_TRACK=1` | The baseline, set for every integration. pscale has no analytics or telemetry client: a code search of the repository for `telemetry` returns nothing, and the only `analytics` hit is a feature name in `internal/cmd/dedicatedreadreplica/update.go`. | — |

No pager variable exists.

Blocked subcommands:

| Entry | Why |
|---|---|
| `["connect"]` | Opens a long-running local MySQL proxy listener, by default `127.0.0.1:3306`. `--host` can bind any interface (`0.0.0.0`). `--execute` runs an arbitrary local command with `DATABASE_URL` set. This is an inbound tunnel to the database, so it is blocked (P/internal/cmd/connect/connect.go#L43-L46, #L159-L175, #L220-L229, #L240-L248, #L264). |
| `["shell"]` | For MySQL it starts the same local proxy (`127.0.0.1:0`, or any `--local-addr`) and then execs the `mysql` client found on `PATH`. For Postgres it execs `psql`. It is interactive and runs an unpinned external program (P/internal/cmd/shell/shell.go#L207-L208, #L245, #L273, #L498-L516). The non-interactive `pscale sql` covers the agent use case. |

Kept on purpose:

- `pscale sql` (P/internal/sqlquery/sqlquery.go#L164-L225) runs one query through an **in-process** proxy on `127.0.0.1:0`. The proxy is not configurable and is closed when the query ends. No other process is told the port.
- `pscale database dump` and `database restore-dump` use the same short-lived loopback proxy by default, but take `--local-addr` (P/internal/cmd/database/dump.go#L59-L60, #L198-L200; P/internal/cmd/database/restore.go#L48, #L128-L130). They are useful for backups, so they stay allowed. The risk of `--local-addr` is named in `safety_notes`, because flags cannot be blocked.

There is no self-update, upgrade or telemetry-enable command. The full command list is P/internal/cmd/root.go#L251-L409. The hidden top-level `login` and `logout` are aliases of `auth login` and `auth logout` (P/internal/cmd/root.go#L259-L265).

## Webhooks

None that listen. `pscale webhook create|update|test|...` manages PlanetScale-side outbound webhooks: PlanetScale posts to a URL the member owns (P/internal/cmd/webhook/create.go#L21-L22, P/internal/cmd/webhook/test.go#L14-L15). The CLI opens no receiver, so these are not blocked. Local proxy commands are handled above.

## Network egress

| Host | Why |
|---|---|
| `api.planetscale.com` | API base URL `https://api.planetscale.com/` (P/internal/planetscale/client.go#L23, P/internal/cmd/root.go#L193-L194) |
| `auth.planetscale.com` | OAuth device flow (P/internal/auth/authenticator.go#L19) |
| `*.connect.psdb.cloud` | MySQL/Vitess branch hosts used by `pscale sql`, `database dump` and `restore-dump`. The API returns the host name (`pw.Password.Hostname`). The domain is from P/internal/cmd/ping/ping.go#L24. |
| `*.psdb.cloud` | Postgres role access hosts (`AccessHostURL`, e.g. `pg.psdb.cloud`) used by `pscale sql` for Postgres (P/internal/sqlquery/sqlquery.go#L384-L386; fixture P/internal/cmd/role/get_test.go#L38) |

`api.github.com` is used only by the update check, which is turned off.

## Sign-in & secrets

> **Superseded (see Hardening fixes):** sign-in is now `api_key_guided` with a service token (`PLANETSCALE_SERVICE_TOKEN_ID`, `PLANETSCALE_SERVICE_TOKEN`); calls pass `--org` (`PLANETSCALE_ORG` is no longer a secret). The device-code `auth login` flow below wrote the member's own keychain and is now blocked.

- Flow: `device_code`. `login_args` is `["auth","login","--format","json"]`. Without a TTY, `auth login` refuses to run unless `--format json` is given (P/internal/cmd/auth/login.go#L34-L38). In JSON mode it prints a `pending` envelope with `verification_url` and `user_code` on stderr, then polls until the member approves (P/internal/cmd/auth/login.go#L66-L82, #L102-L108). It also tries to open a browser on the node (#L66).
- `auth.oauth` is given as well. These values are hard-coded in the CLI as a public client:
  - device endpoint `https://auth.planetscale.com/oauth/authorize_device`
  - token endpoint `https://auth.planetscale.com/oauth/token`
  - `client_id` `wzzkYKOfRcxFAiMgDgfbhO9yIikNIlt9-yhosmvPBQA`
  - scopes `read_databases write_databases read_user read_organization`

  Sources: P/internal/auth/authenticator.go#L18-L24 (`DefaultBaseURL`, `OAuthClientID`), #L148-L157 (`oauth/authorize_device`, scopes), #L237-L242 (`oauth/token`, device-code grant), and P/internal/cmd/auth/oauth_flags.go#L16-L26. The device and token requests send only `client_id`. The CLI also hard-codes an `OAuthClientSecret`, which upstream comments call non-confidential (authenticator.go#L21-L24). It is not used in either device request and is **not** copied here.
- The CLI binds its login token to a DPoP key it generates (`dpop.NewKey()`, `WithDPoPKey`) and stores the token together with that key (P/internal/cmd/auth/login.go#L40-L48, #L115-L121). A token Pill obtained through `auth.oauth` would be a different credential. pscale reads it only through `--api-token` or the viper-bound `PLANETSCALE_API_TOKEN`, so `login_args` is the primary path.
- `test_args`: `auth check --format json`. It loads the stored token and calls the API through `ch.Client()` to report `authenticated`. It is read-only (P/internal/cmd/auth/check.go#L10-L26, P/internal/cmd/auth/onboarding.go#L31-L66).
- Where tokens live: the OS keyring, service `pscale`, key `access-token`. The backends are macOS Keychain (with `KeychainSynchronizable: true`), Secret Service, KWallet and WinCred. If no keyring backend exists, the token goes to `~/.config/planetscale/access-token` (mode 0600) (P/internal/config/config.go#L21-L29, #L188-L235, #L286-L318, #L342-L363). Service tokens can also come from `PLANETSCALE_SERVICE_TOKEN_ID` and `PLANETSCALE_SERVICE_TOKEN` (P/internal/cmdutil/auth.go#L57-L58).

## Profiles

> **Updated (see Hardening fixes):** `multi_profile` is now `true`. With service-token auth nothing is stored in the keychain item `pscale/access-token`, and each profile passes its own token, so profiles no longer collide. `~/.config/planetscale` is still hard-coded and shared, but with a service token it holds no credential.

`multi_profile: false`, `isolation: xdg_env`. Of the available isolation modes, xdg_env is the closest; it is a no-op for pscale (see below).

- The config dir is hard-coded to `~/.config/planetscale` through `homedir.Expand` (HOME). It does not follow XDG and has no env or flag override (P/internal/config/config.go#L22, #L145-L153).
- `--config` names a single **file** (`viper.SetConfigFile`), not a directory, and only feeds `pscale.yml` settings (P/internal/cmd/root.go#L179-L180, #L485-L489). Passing a profile folder would make `ReadInConfig` fail fatally. `config_dir_flag` is therefore wrong.
- The login token is stored in one keyring entry per OS user (`pscale`/`access-token`). On macOS that entry is iCloud-synchronizable. No env or flag changes the entry name.

So two Pill profiles on one node would share one PlanetScale login. A single profile per node is the honest setting.

## Triggers

One poll every 60 s: `deploy_requests.changed`, `pscale deploy-request list {param:database} --org {param:org} --format json`. It is a `GET`, never a webhook. Requests are known by `id`; `state`, `deployment_state` and `approved` are watched. Run on the pinned program against a local stand-in for the vendor's API (2026-12-25, Linux x86_64, no account): the words below were taken, and the fields named here were in what it printed.

- **`--org` is needed**: pscale refuses the command without it, and a profile's organization is not passed to runs.
- **Output.** An array of the API's own objects (`internal/planetscale/deploy_requests.go`, `DeployRequest`), `[]` when there is none.
- **One page.** `list` takes no filter and no page, so it watches the first page the API gives. One that leaves it is a `removed` event with only `previous`.
- **Read-only.** A routine's trigger is not held to the commands a level names (`plan_trigger` in `crates/hub/src/integrations/routine_triggers.rs` checks it against no list), so a Read-only grant on a profile that can write is refused, here as for every integration. A live subscription may go by the manifest's own Read-only commands (`plan_subscription_trigger`), and this manifest names `deploy-request list`, so it runs with a Read-only grant. A routine's trigger needs a Standard grant, or a profile that is itself Read-only.
- **Run as Pill runs a trigger.** A trigger always runs in the node's own sandbox, which reaches only the hosts named here and starts only the program's own files. Run so on Linux x86_64 with a made-up sign-in (2026-12-26), it started and the PlanetScale API answered that there is no such database. Not run on a Mac.

## Agent safety

Named in `safety_notes`:
- `database delete` and `branch delete`
- `deploy-request deploy` and `deploy-request revert` (production schema changes; `dr` is an alias: P/internal/cmd/deployrequest/dr.go#L17-L20)
- `sql` (arbitrary DML/DDL)
- `database restore-dump` and `backup restore` (P/internal/cmd/backup/restore.go#L26-L27)
- `password create` and `token create`, which print credentials
- the `--local-addr` risk

## Known gaps

- `auth login` / `logout` are blocked (they write or erase the member's synchronizable keychain item). Profiles use service
  tokens, so `multi_profile` is `true` (the earlier gap about no per-profile isolation and the informational `auth.oauth` no longer apply).
- `~/.config/planetscale` (`pscale.yml`) is hard-coded and shared by every profile; with service tokens it holds no credential,
  but `org switch` would write its default organization, so a safety note tells agents not to run it.
- `database dump`, `restore-dump` and `sql` briefly bind a loopback port in-process. Not blocked (see Telemetry & self-update).
- Project files `.pscale.yml` in the git root or cwd may set org, database and branch only (P/internal/cmd/root.go#L514-L537).

## Hardening fixes

| Blocked | Why |
|---|---|
| `auth login`, `login` | `auth login` stores the one per-user keychain item `pscale/access-token` with `KeychainSynchronizable: true` (planetscale/cli v0.363.0 `internal/config/config.go#L352`), overwriting the member's own login and syncing it to iCloud. |
| `auth logout`, `logout` | Erase that same item. |

- Sign-in: `api_key_guided` with three values the CLI reads from the environment. viper uses
  `SetEnvPrefix("planetscale")` + `AutomaticEnv()` (`internal/cmd/root.go#L500-L502`), and `presetRequiredFlags` copies them
  into the running command's flags (`#L561-L575`). So `PLANETSCALE_SERVICE_TOKEN_ID` and `PLANETSCALE_SERVICE_TOKEN` fill
  `--service-token-id` / `--service-token` (`#L230-L232`), and `PLANETSCALE_ORG` fills `--org`. Service tokens are scoped
  to one organization, hence the third value; it is not secret, but the secret prompt is the only per-profile variable the
  contract has. `IsAuthenticated` accepts the pair (`internal/config/config.go#L87-L111`).
- `test_args`: `database list --format json` (read-only, and works with a service token, unlike `auth check`).
- `multi_profile`: now `true` (see Profiles).
- (Corrected below: `auth check` does work with a service token.)
- Verification (commit `3c070a770`, based on main at `39ef832b1`): a clean cloud sandbox validated the manifest against the Draft 2020-12 schema (python-jsonschema and ajv strict) and re-downloaded every pinned file (0 SHA-256 mismatches). A second sandbox run checked `from_json` + `check(None, true)` (passes) and `check(None, false)` (refused), refused every blocked entry bare, behind flags, with a flag between its words and upper-case, refused every attack command raised in review, and ran one normal call and `test_args` unblocked.

## Further hardening

- `PLANETSCALE_ORG` was removed from `auth.secrets`. As a secret, its value was refused in any argv word
  (`runner.rs#L803`, `SecretInArgv`) and scrubbed from all output (`#L883`), so `--org <org>`, `org show <org>` and names
  containing the org slug broke, and org names came back `[REDACTED]`. Calls now pass `--org <organization>`, which
  `setup_note`, the secret hint, `quick_examples` and a safety note all say. A non-secret settings field (a planned
  follow-up) would let a profile carry its default organization.
- `test_args` was set to `auth check --format json` here (superseded below). With a service token, `LoadAccessToken` skips the keychain
  (`internal/config/config.go#L61-L66`) and `buildAuthCheckResponse` calls `Organizations.List`, returning
  `authenticated: false` on a bad token (`internal/cmd/auth/onboarding.go#L43-L44`, `#L51`, `#L82-L92`). It needs no
  organization. `database list` without `--org` would have failed once the organization was no longer supplied.
- Corrected: an earlier revision said `auth check` and `org list` report the keychain login under service-token auth; they don't.
  (The `auth check` quick example was later replaced with `org list`.)
- Known gaps: removed the stale "No per-profile isolation" and informational `auth.oauth` lines.
- Verification in a clean cloud sandbox (main at `39ef832b1`): Draft 2020-12 13/13 (python-jsonschema, ajv strict); `check(None, true)` 13/13 pass and `check(None, false)` 13/13 refused; 1,708 blocked-entry forms and 117 attack commands refused, including `go-migrate`, `sandbox cp`, `migrations squash` and Netlify `login`/`logout`/`switch`; normal calls and `test_args` run; `PLANETSCALE_ORG` no longer declared.

## Test command and `org switch`

- `test_args` is now `org list --format json`. `auth check --format json` authenticates a service token correctly, but
  it adds a `NO_ORG` issue when no default organization is configured (`internal/cmd/auth/onboarding.go#L94-L100`) and
  exits 1 (`authCheckExitCode`), which is always the case here because profiles pass `--org` per call. `org list` makes the
  same `Organizations.List` call (`internal/cmd/org/list.go#L23`), needs no organization, and is read-only. The
  `quick_examples` entry changed the same way.
- Blocked `["org", "switch"]`: it writes the default organization into `~/.config/planetscale/pscale.yml`, which is
  hard-coded and shared by every profile and by the member's own pscale. The safety note now says it is blocked.
- Verification in a clean cloud sandbox, run on `git archive 19f021acd` (main at `39ef832b1`):
  - Draft 2020-12 13/13 (python-jsonschema; ajv strict exits 0).
  - `check(None, true)` 13/13 pass and `check(None, false)` 13/13 refused.
  - `test_args` (`org list --format json`) runs, and `org switch acme` is refused, bare and behind flags.
  - 1,714 blocked-entry forms and 119 attack commands refused.
  - `PLANETSCALE_ORG` is not declared.

## Sign-in sheet (2026-12-14)

`organization` is a new `text` field (no variable: calls still pass `--org`), and `service_token_id` moved to `auth.fields` (`PLANETSCALE_SERVICE_TOKEN_ID`). Both point at `https://app.planetscale.com/{organization}/settings/service-tokens`; the path is PlanetScale's settings page for an organization, which needs a sign-in to load, so only `app.planetscale.com` itself was checked live (200).

## Calls from elsewhere (re-audit, 2026-12-16)

Verdict: **PROMOTED** (`proxy_allowed` set after the live smoke below). Read at `v0.363.0` (`P/` as above).

1. **Egress.** The service token goes only to `cfg.BaseURL` (`https://api.planetscale.com/`). The old KEEP reason was `--api-url` (P/internal/cmd/root.go#L193-L194). Egress now stops it reaching any host outside the list, but `*.psdb.cloud` is still a wildcard, so it is blocked outright. `--config` is blocked too: it names a viper file whose keys fill flags, `api-url` included (P/internal/cmd/root.go#L178-L180, #L561-L575). **New flag blocks: `--api-url`, `--config`.** `pscale api <endpoint>` joins the caller's words under `v1/` on the base URL (`path.Join`) and refuses credentialed redirects to other hosts (P/internal/cmd/api/api.go#L155-L262).
2. **Credential printing. New blocks:**
   - `password create` and its alias `password p`: prints the plaintext password and access host (P/internal/cmd/password/create.go#L25, P/internal/cmd/password/password.go#L123-L132).
   - `role`, the whole tree: `get` (alias `show`), `default`, `create`, `reset`, `reset-default`, `renew` and `update` print `password` and a password-bearing `database_url` (P/internal/cmd/role/reset_default.go#L105-L181, P/internal/cmd/role/get.go#L69-L81).
   - `service-token create` and `duplicate`: print the new token (P/internal/cmd/token/token.go#L171, P/internal/cmd/token/create.go#L59, P/internal/cmd/token/duplicate.go#L56).
   - `webhook create` and `webhook show`: print the signing secret (P/internal/cmd/webhook/webhook.go#L74-L78).
   - `api`: the raw passthrough reaches all of those endpoints.

   `sql`, `database dump` and `restore-dump` create a short-lived password internally and do not print it.
3. **Escapes.** Already blocked: `connect` and `shell` (local proxy, `--execute`, `mysql`/`psql`), `auth login`/`logout` (with their aliases `login`/`logout`), and `org switch`. **New blocks:**
   - `--local-addr` (flag): `database dump` and `restore-dump` would `net.Listen` on any address the caller names (P/internal/cmd/database/dump.go#L59, #L216; P/internal/cmd/database/restore.go#L48, #L146).
   - `signup` and its aliases `register` and `sign-up` (P/internal/cmd/signup/signup.go#L45): an interactive account sign-up.

   The spawns that remain (`git` for the repository root, `brew`/`mysql --version`, the browser opener) are refused at exec and do nothing first. cobra prefix matching is off; `TraverseChildren` is on, and the runner's matcher handles it.
4. **Smoke argv:** `pscale org list --format json` with `PLANETSCALE_SERVICE_TOKEN_ID=dummyid` and `PLANETSCALE_SERVICE_TOKEN=pscale_tkn_dummy`. Expected: HTTP 401 from `api.planetscale.com`.
5. **Regression tests to add:**
   - Blocked subcommands: `["api"]`, `["signup"]`, `["register"]`, `["sign-up"]`, `["password","create"]`, `["password","p"]`, `["role"]`, `["service-token","create"]`, `["service-token","duplicate"]`, `["webhook","create"]`, `["webhook","show"]`.
   - Blocked flags: `--api-url`, `--config`, `--local-addr`.
   - `test_args` (`org list`) still runs.

### Live Linux proxy smoke

The node's `smoke_proxied_saas_clis_through_the_real_proxy` installed the pinned release as pill installs it and ran `org list --format json` as a call from elsewhere in an isolated Linux sandbox (Linux 7.0, `Net::UserNetns`: a user and network namespace of the run's own, seccomp, Landlock and the exec allowlist), with a dummy credential, through the run's real proxy. Result: exit 2, `Requires authentication` (`unauthorized`) from the PlanetScale API. Verdict: promoted: `"proxy_allowed": true`.

### Proxy hardening

- `webhook` (whole group) replaces `webhook create` and `webhook show`: `webhook list` and `webhook update -f json` marshal the raw object (`internal/cmd/webhook/webhook.go` lines 48-50), signing `secret` included (`internal/planetscale/webhooks.go` line 33).
- `oidc-trust create`, `oidc-trust update`: mint a trust that issues credentials outside the run.
- `--remote-addr`: `database dump` and `restore-dump` send a fresh password to a caller-named host (`database/dump.go` lines 61, 203-213; `restore.go` lines 50, 133-142); egress holds it today, blocked by the same rule as `--api-url`.
- Raw API passthrough: `pscale api` was already blocked by the re-audit above. Live Linux proxy smoke re-run after these blocks were added.

## Browser sign-in (2026-12-23)

Two ways in: `browser` (first) and `service_token`, the organization, token ID and token as before (same names and variables). A profile made before this keeps signing in with its service token (`legacy_provider`).

- **Why not `pscale auth login`.** It keeps its token in one login keychain entry per person, synced through iCloud, with no flag or variable to turn that off (`internal/config/config.go`, the same through v0.367.0). Two profiles would share it, the person's own sign-in would be overwritten, and a contained run could not read it. It stays blocked for everyone.
- **Sign-in.** The node runs the same OAuth device flow itself (RFC 8628), with the CLI's own public client id and four of its scopes: `https://auth.planetscale.com/oauth/authorize_device` for the code, `/oauth/token` for the token. No program runs. PlanetScale starts the flow without the DPoP key the CLI adds; the node takes a plain bearer token alone and refuses any other kind.
- **Where it is kept.** With the profile's secrets on that machine alone. pscale reads it from `PLANETSCALE_API_TOKEN`, and with it set never opens a keychain (`LoadStoredAccessToken`), on macOS and Linux.
- **Check.** `pscale auth check --format json` must say `"authenticated": true`: it exits 0 or 1, and a token PlanetScale refuses reads `AUTH_INVALID`.
- **Sign-out.** The node posts the token to `/oauth/revoke` and forgets it.
- **Blocked flags.** `--api-token`, `--service-token` and `--service-token-id`, so no call brings a sign-in of its own in the profile's place.

Checked in a clean Linux cloud sandbox with pscale 0.363.0 and against auth.planetscale.com; the sign-in was read up to its page, never approved.

## Read-only (2026-12-23)

A browser sign-in is the member's own, with all they may do, so it cannot hold a Read-only profile to reading; nor did a pasted token unless it was made read-only. `runtime.tier_subcommands.read_only` now does: a Read-only call runs one of these 20 commands and nothing else, whichever way the profile signs in. It is matched word for word from the call's first word, so flags go after the subcommand.

`auth check`, `org list`, `org show`, `database list`, `database show`, `branch list`, `branch show`, `branch schema`, `branch diff`, `deploy-request list`, `deploy-request show`, `deploy-request diff`, `backup list`, `backup show`, `region list`, `keyspace list`, `keyspace show`, `insights queries`, `insights anomalies`, `insights recommendations`.

`--web` and `-w` are blocked at Read-only: every list and show takes one to open the page in a browser on the machine instead.

Each is named by the pinned build's own `--help`.

Left to Standard on purpose:

- `sql`, `inspect`, `logs`, `insights errors|tags`: run a query, or print what an app sent.
- `password list|show`, `role`, `service-token list|show`: who may connect, and how.
- `audit-log list`: other people's addresses and actions.
- `org member`, `org team`, `org custom-role`, `org sso`, `org update`, `billing payment-method delete`: change members, roles, teams, single sign-on and billing, not only read them.
- `service-token add-access`: gives a token that exists more access.
- `database dump`: copies the data.
