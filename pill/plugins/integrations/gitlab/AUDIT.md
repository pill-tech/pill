# GitLab — integration audit

Source citations below point at tag `v1.138.0` of https://gitlab.com/gitlab-org/cli (`/-/blob/v1.138.0/<path>#L<n>`).

## Upstream

- Repository: https://gitlab.com/gitlab-org/cli (GitLab CLI, `glab`)
- License: MIT. LICENSE: https://gitlab.com/gitlab-org/cli/-/blob/v1.138.0/LICENSE ("MIT License, Copyright (c) 2022-present GitLab Inc., Copyright (c) 2019 GitHub Inc.")
- Binary: `glab`
- Maintainer: GitLab Inc. (`vendor: GitLab`, https://gitlab.com/gitlab-org/cli/-/blob/v1.138.0/.goreleaser.yml#L122)

## Pinned release

- Version: 1.138.0 (tag `v1.138.0`), released 2026-12-09T20:32:55Z. It is the newest entry returned by
  `GET https://gitlab.com/api/v4/projects/gitlab-org%2Fcli/releases` on 2026-12-13.
- Release page: https://gitlab.com/gitlab-org/cli/-/releases/v1.138.0

| Platform | URL | SHA-256 |
|---|---|---|
| darwin_arm64 | https://gitlab.com/gitlab-org/cli/-/releases/v1.138.0/downloads/glab_1.138.0_darwin_arm64.tar.gz | cb55e007079663a9a5ecb76dc18e546b8c516d187c2d05db500ab5cae9135c18 |
| darwin_x86_64 | https://gitlab.com/gitlab-org/cli/-/releases/v1.138.0/downloads/glab_1.138.0_darwin_amd64.tar.gz | 2b24e47d386bfe955bf943f70bcca9e30f76d45d8da1d21fbc6829d20760bf2d |
| linux_x86_64 | https://gitlab.com/gitlab-org/cli/-/releases/v1.138.0/downloads/glab_1.138.0_linux_amd64.tar.gz | e05114f037d4d93a80003c410473c271421808c2939163d490fc30d4107d9971 |
| linux_arm64 | https://gitlab.com/gitlab-org/cli/-/releases/v1.138.0/downloads/glab_1.138.0_linux_arm64.tar.gz | 568c4b073c3d5c3740e03652e54fdd879424108571c5d4b91313ad1ca2143f93 |

- URLs: each is the release asset link's `direct_asset_url` from the releases API. It redirects to the generic-package file
  `https://gitlab.com/api/v4/projects/gitlab-org%2Fcli/packages/generic/glab/1%2E138%2E0/<file>` (the link's `url`), because
  goreleaser publishes to the package registry (`gitlab_urls.use_package_registry: true`, .goreleaser.yml#L48-L51).
- Where the sums came from: the release's own `checksums.txt`,
  https://gitlab.com/gitlab-org/cli/-/releases/v1.138.0/downloads/checksums.txt (a release asset link).

Sandbox verification: re-checked on a clean cloud sandbox (2026-12-13). All four files were downloaded again and their SHA-256 recomputed: every sum matches the manifest, and each archive holds `bin/glab` (`asset_pattern`). The manifest also passes Pill's manifest schema (python-jsonschema and ajv, Draft 2020-12) and Pill's `IntegrationManifest::from_json` + `check(None, allow_built_in = true)`. This check predates the hardening fixes; their re-verification is under "Hardening fixes" below.
## Install strategy

`github_release` (the schema's name for "pinned https download + SHA-256"; the files are on gitlab.com, not GitHub).
Plain `.tar.gz` archives only; the `.deb`/`.rpm`/`.apk` packages and the Windows installer are not used (Windows: the `.zip`, below).

`asset_pattern: "bin/glab"` is uniform across platforms: every build sets `binary: bin/glab`
(.goreleaser.yml#L15-L17), and the `nix` archive for macOS, Linux and FreeBSD is not wrapped in a folder
(`wrap_in_directory: false`, .goreleaser.yml#L99-L102).

## Telemetry & self-update

glab sends usage events to the GitLab instance it talks to (`POST usage_data/track_event`,
cmd/glab/telemetry.go#L167-L168), on by default (config key `telemetry`, internal/config/schema.go#L239-L243).

| Variable | Value | Why / citation |
|---|---|---|
| `GLAB_SEND_TELEMETRY` | `false` | Env wins over config: cmd/glab/telemetry.go#L92-L95; schema.go#L239-L243. Parsed with `strconv.ParseBool` (internal/utils/utils.go#L359-L372). |
| `GLAB_CHECK_UPDATE` | `false` | Turns off the automatic update check: cmd/glab/main.go#L267-L270; schema.go#L166-L170. Only `true` forces a check (internal/commands/update/check_update.go#L356-L366). |
| `GLAB_SHOW_WHATS_NEW` | `false` | Post-upgrade banner off: schema.go#L178-L182. |
| `GLAB_NOTIFY_SKILL_UPDATES` | `false` | "Agent skills out of date" notice off: schema.go#L201-L205. |
| `GLAB_NO_MINDER_PROMPT` | `true` | Stops glab from prompting (and from telling coding agents to ask) to run `glab minder setup`: schema.go#L207-L211. |
| `GLAB_NO_PROMPT` | `true` | No interactive prompts: schema.go#L232-L236; cmd/glab/main.go#L107. The unprefixed `NO_PROMPT` also works but prints a deprecation warning (utils.go#L369-L371). |
| `GLAB_PAGER` | `""` | Set-but-empty wins over `PAGER`: internal/iostreams/pager.go#L5-L11 (the `glab_pager` config key, schema.go#L135-L139). |
| `GLAB_DUO_CLI_AUTO_DOWNLOAD`, `GLAB_ORBIT_CLI_AUTO_DOWNLOAD`, `GLAB_MINDER_CLI_AUTO_DOWNLOAD` | `false` | glab downloads the Duo CLI, Orbit CLI and Endpoint Agent binaries on demand (schema.go#L253, #L293, #L333; internal/binarymgr/runner.go#L72-L75). Defence in depth: the commands themselves are blocked below. |
| `DO_NOT_TRACK` | `1` | Pill baseline. |

Blocked subcommands:

| Entry | Why / citation |
|---|---|
| `check-update`, `update` | The update check, with alias `update` (internal/commands/update/check_update.go#L34-L37, #L84-L113). It also checks the Duo/Orbit/Endpoint Agent binaries. |
| `duo cli` | Downloads and runs the GitLab Duo CLI binary (internal/commands/duo/cli/cli.go#L72-L73, binarymgr). |
| `orbit` | Downloads and runs the Orbit CLI binary (internal/commands/orbit/orbit.go#L32-L33; binarymgr runner). |
| `minder` | Downloads and runs the Endpoint Agent Platform binary (internal/commands/minder/minder.go#L33-L34, #L118). |
| `govern` | Hidden legacy name of `minder` (internal/commands/govern/govern.go#L58-L60). `govern setup` configures the machine to record AI agent sessions (internal/commands/govern/setup/setup.go#L60-L61). |
| `skills install`, `skills update` | Writes agent skills into coding-agent folders (internal/commands/skills/install/install.go#L46-L47; update/update.go#L37-L38). |
| `dependency-firewall`, `df` | Runs any package manager (npm, pip, cargo...) with arguments passed through, behind a local MITM proxy (internal/commands/df/df.go#L32-L41). |
| `cluster graph` | Starts a local HTTP server, address set by `--listen-addr` (internal/commands/cluster/graph/graph.go#L61, #L153; server.go#L43-L48). |
| `alias set` | `--shell` aliases run through `sh` (internal/commands/alias/set/alias_set.go#L46-L48). |
| `config set`, `config edit` | Can set `browser`, `glab_pager`, `check_update` and `telemetry` (schema.go#L128-L170, #L239). `edit` opens an editor. |
| `auth configure-docker` | Registers glab as a Docker credential helper in the node's Docker config (internal/commands/auth/docker/docker.go#L21-L24). That config is outside the profile. |
| `config get token` | `token` is the positional key of the `config get <key>` subcommand, so it is a subcommand-path word and can be blocked; `glab config get token` prints the stored OAuth token (https://gitlab.com/gitlab-org/cli/-/blob/v1.138.0/internal/commands/config/get/config_get.go#L29 , #L73). Other `config get` keys stay allowed. |
| `auth status` | `glab auth status -t` / `--show-token` prints the token (https://gitlab.com/gitlab-org/cli/-/blob/v1.138.0/internal/commands/auth/status/status.go#L92). The whole subcommand stays blocked (audited before `runtime.blocked_flags`). `test_args` (`glab api user`) does not use it. |
| `cluster agent bootstrap`, `cluster agent bs` | Runs the node's own `kubectl` and `flux` from `$PATH` (https://gitlab.com/gitlab-org/cli/-/blob/v1.138.0/internal/commands/cluster/agent/bootstrap/agent_bootstrap.go#L53-L54 , #L117 ; spawned via `exec.Command` in exec.go#L41-L56) against the member's kubeconfig, which is outside the profile, and installs the agent into that cluster. Alias `bs`: agent_bootstrap.go#L172. |

## Webhooks

None. glab has no webhook listener. Its local listeners are blocked: `cluster graph`, the dependency-firewall proxy, and
the browser OAuth callback. The callback is avoided because `login_args` uses `--device` (the way's flow is `device_code`), not `--web`; `--web` listens on
`:7171`, every interface (internal/oauth2/config.go#L20-L21).

## Network egress

| Host | Why |
|---|---|
| `gitlab.com` | REST/GraphQL API (`https://gitlab.com/api/v4`), OAuth (`/oauth/authorize`, `/oauth/token`, `/oauth/authorize_device`, https://gitlab.com/gitlab-org/api/client-go/-/blob/v3.63.0/gitlaboauth2/config.go#L84-L86; client-go v3.63.0 per go.mod#L53), telemetry (`usage_data/track_event`, now off), and git over https. |

## Sign-in & secrets

- Flow: `device_code` (RFC 8628), run by glab itself (`login_args`); the manifest's `oauth` names the endpoints:
  `device_url` `https://{host}/oauth/authorize_device` (where glab asks for a code) and `token_url`
  `https://{host}/oauth/token` (where it polls). glab prints the code and the page on stderr
  (internal/oauth2/device.go#L63-L65 at v1.138.0): `First copy your one-time code: <code>`, then
  `Then open this URL on any device to authorize: <verification_uri>` (GitLab answers `https://{host}/oauth/device`).
  The node's sign-in parser reads that code after `copy` and the page, and the sheet shows both; glab prints no
  expiry, so the session waits the full device window (15 minutes). glab's built-in gitlab.com OAuth application ID is
  `41d48f9422ebd655dd9cf2947d6979681dfaddc6d0c56f7628f6ada59559af1e` (`glinstance.DefaultClientID`,
  internal/glinstance/host.go#L13; used for gitlab.com at internal/oauth2/config.go#L44-L55). Scopes glab requests:
  `openid profile read_user write_repository api` (internal/oauth2/config.go#L24). glab's other sign-in, `--web`, is
  a PKCE browser flow with a loopback callback on `:7171` (redirect `http://localhost:7171/auth/redirect`,
  internal/oauth2/config.go#L20); it is not used.
- `login_args`: `glab auth login --device --insecure-storage`, the host from `GITLAB_HOST` (the way's `host` field).
  - `--device` is the RFC 8628 device flow with the same client ID and scopes, and no local listener
    (internal/oauth2/device.go#L22, #L54-L66; flags internal/commands/auth/login/login.go#L233-L247). It needs GitLab 17.9+,
    which gitlab.com runs.
  - `--insecure-storage` keeps the token in the profile's `config.yml` (see Profiles for why).
  - Non-interactive login is allowed with `--device` (login.go#L182-L184).
- `test_args`: `glab api user --hostname gitlab.com`. Read-only `GET /api/v4/user`; fails with 401 when signed out.
- Where tokens live: with `--insecure-storage`, in `$GLAB_CONFIG_DIR/config.yml` (per profile). glab also reads
  `GITLAB_TOKEN` / `GITLAB_ACCESS_TOKEN` / `OAUTH_TOKEN` (schema.go#L395-L399).

## Profiles

`xdg_env` plus `config_dir_env: GLAB_CONFIG_DIR`. `GLAB_CONFIG_DIR` overrides every other config location
(internal/config/config_file.go#L35-L41, #L57-L75).

The keyring isn't profile-aware: glab's keyring keys are `glab:<host>:<key>`, e.g. `glab:gitlab.com:token`
(internal/config/config.go#L513-L517, #L609). Two profiles on gitlab.com would overwrite each other's keyring token.
`login_args` therefore uses `--insecure-storage` (login.go#L238), which keeps the token in the profile's own folder.

## Triggers

Four polls, outbound alone, never a webhook. Two list what is new to the member, every 60 s, and two watch one project,
every 30 s, for a change of state.

### New to the member

Both go through `glab api` against the global list endpoints. `--method GET` is required: with
fields and no `--method`, glab sends a POST (internal/commands/api/api.go#L196-L198). `--raw-field` values go into
the query string, percent-encoded, and are never type-converted or placeholder-expanded (api.go#L143-L178, #L334).

| Trigger | Command | Cursor | Dedupe |
|---|---|---|---|
| `prs.opened` | `glab api --hostname gitlab.com --method GET merge_requests -f scope=reviews_for_me -f state=opened -f created_after={cursor} -f order_by=created_at -f sort=asc -f per_page=100` | `created_at` | `web_url` |
| `issues.created` | `glab api --hostname gitlab.com --method GET issues -f scope=assigned_to_me -f created_after={cursor} -f order_by=created_at -f sort=asc -f per_page=100` | `created_at` | `web_url` |

(`-f` is written `--raw-field` in the manifest.)

- API parameters and fields:
  - Merge requests (https://docs.gitlab.com/api/merge_requests/#list-merge-requests): `scope` (`reviews_for_me`),
    `created_after` (ISO 8601, "on or after"), `order_by=created_at`, `sort=asc`. Response fields `id`, `iid`,
    `project_id`, `title`, `web_url`, `created_at`, `state`, `author.username`, `references.full`. Source:
    https://gitlab.com/gitlab-org/gitlab/-/blob/master/doc/api/merge_requests.md, parameter table L84-L108, attribute table
    L144-L238.
  - Issues (https://docs.gitlab.com/api/issues/#list-issues): `scope=assigned_to_me`, `created_after`, `order_by`, `sort`
    (doc/api/issues.md L78-L97). Same field names in its example response (L123-L139).
- `created_at` is ISO 8601 with a `Z` suffix on gitlab.com (`2016-01-04T15:31:39.996Z` in the docs), so the cursor
  never starts with `-`.
- `created_after` is inclusive, so the last item comes back once more; dedupe on `web_url` drops it. `web_url` is
  unique across projects; `iid` is not.
- Scope choice: the global `issues` endpoint returns `400` for `scope=all` on gitlab.com (doc/api/issues.md L95). A
  global `scope=all` merge-request list would cover every project the user can see. So the triggers watch what is
  addressed to the member: merge requests asking for their review, and issues assigned to them.
- Each may be narrowed by `references.full` (`group/project!42`, so `prefix` picks a project), `author.username` and
  `state`.
- Both ask the profile's own server (`GITLAB_HOST`), as every other command does. They named gitlab.com before 0.3.1
  (`--hostname`), which sent a self-hosted profile's access token there and never worked.

### One project

| Trigger | Command | Known by | Watches |
|---|---|---|---|
| `pipelines.status_changed` | `glab ci list -R {param:project} --ref {param:branch} --per-page 50 --output json` | `id` | `status` |
| `mr.changed` | `glab mr view {param:mr} -R {param:project} --output json --jq <fields>` | `web_url` | `state`, `draft`, `sha`, `detailed_merge_status`, `pipeline_status` |

Both are on the read-only list. Run on the pinned program against a local stand-in for GitLab's API (2026-12-26, Linux
x86_64, no account): the words were taken, each made one `GET`, and the fields named in the manifest were in what it
printed. No pipelines print `[]`. A merge request that does not exist ends with exit 1, so its poll fails and says so.
Both were then run with no sign-in on a public project of gitlab.com (`gitlab-org/cli`, 2026-12-26), and printed the
same fields.

- **`<fields>`** is `{iid,title,web_url,state,draft,author:(.author|{username}),source_branch,target_branch,sha,detailed_merge_status,has_conflicts,pipeline_status:.head_pipeline.status,updated_at}`.
  An event is kept and read by an agent, and without `--jq` `mr view` prints all of the merge request, its description
  among it, as written and as a page. A title is anyone's words, and never instructions.
- **A project is a path, never an address.** `-R` also takes a URL or `git@host:path`, and glab then calls the host it
  names (seen on the pinned program). The parameter's pattern has no `:` and no `@`, so neither passes. Nor does a first
  part with a dot in it: glab reads `gitlab.com/a/b` as that host on every profile, and any other name as one where the
  profile's own glab config lists it (internal/glrepo/repo.go, `matchFullNameHost`), so a self-hosted profile's token
  would go there. The cost: a top-level group with a dot in its name cannot be watched.
- **They ask the profile's own server**, so they work with a self-hosted GitLab that has a public `https://` address on
  port 443. A trigger always runs in the node's own sandbox, which reaches no private address.
- **A merge request's own pipelines** run on `refs/merge-requests/<number>/head` or `/merge`, never on its source branch,
  so `branch` set to its source branch passes them over. Watch the merge request, or filter on `snapshot.ref`.
- **The newest 50 pipelines.** As new ones come the oldest leave the list, each a `removed` event with only `previous`.
  Filter on `change` to pass those over. One retried after it left is not seen.
- **`updated_at` is not watched**, so a comment or a label sets nothing off.
- **`detailed_merge_status` moves by itself**: GitLab works it out again after a push to either branch, and it can say
  `unchecked` or `checking` meanwhile. Filter on the value waited for (`current.detailed_merge_status` is `mergeable`).
- **Run as Pill runs a trigger.** A trigger always runs in the node's own sandbox, which reaches only the hosts named
  here and starts only the program's own files. Run so on Linux x86_64 with a made-up token (2026-12-26), both started
  and GitLab answered 401. Not run on a Mac or with an account.

## Agent safety

Named in `agent_hints.safety_notes`:
- Delete commands: `glab repo delete`, `glab release delete`, `glab variable delete`, `glab label delete`,
  `glab deploy-key delete`, `glab ssh-key delete`, `glab schedule delete`, `glab token revoke`, and DELETE/PUT through `glab api`.
- `glab mr merge`; `--remove-source-branch` also deletes the source branch.
- Pipeline starts: `glab ci run`, `glab ci retry`, `glab schedule run`.
- `glab token create`/`rotate`, which print secrets.
- Force pushes go through git.

`glab repo transfer` and `glab repo archive` also change ownership or state and are worth confirming.

## Known gaps

- The browser way is `device_code`, run by glab's own `--device` flow, so glab owns the token. A Pill-native
  sign-in with glab's client ID is not used: its PKCE redirect is the fixed loopback
  `http://localhost:7171/auth/redirect`, and the token would have to reach glab as `GITLAB_TOKEN`.
- The device flow needs GitLab 17.9+ and the device grant enabled on the application; glab says so when the server
  refuses (device.go#L77-L86).
- `--insecure-storage` stores the OAuth token in plain text in the profile folder, with permissions set by glab. The
  keyring alternative isn't profile-safe (see Profiles).
- `glab auth status` (`--show-token`) and `glab config get token` stay blocked as whole subcommand
  paths (an earlier version of this audit said `config get token` could not be blocked; `token` is a positional subcommand word, so it can).
  `glab auth login --setup-git-credential-helper` still writes the node's global git config. The binarymgr commands are blocked,
  but `--yes` on them would bypass the `*_AUTO_DOWNLOAD=false` overrides (runner.go#L73-L75).
- First poll: an empty cursor sends `created_after=` (GitLab ignores or rejects it). The hub should seed the cursor with
  the setup time.
- `per_page=100` without `--paginate`: a burst of more than 100 new items in one interval is caught up over the next
  polls, because the results are ascending and the cursor advances.

## Hardening fixes

- Blocked `config get token` and `auth status` (both print the stored token) and `cluster agent bootstrap` / `bs` (runs the
  node's `kubectl`/`flux` against the member's kubeconfig). `config set` stays blocked.
- Known gaps: corrected the note that said `config get token` could not be blocked.
- `test_args` (`glab api user --hostname gitlab.com`) hits none of the new entries.
- Verification (commit `3c070a770`, against the manifest schema and checks at `39ef832b1`): in a clean cloud sandbox, the manifest validated against the Draft 2020-12 schema (python-jsonschema and ajv strict) and every pinned file was re-downloaded (0 SHA-256 mismatches). A second sandbox run confirmed that Pill's `from_json` + `check(None, true)` passes and `check(None, false)` refuses, that every blocked entry is refused bare, behind flags, with a flag between its words and upper-case, that every attack command found in review is refused, and that one normal call and `test_args` run unblocked.

## Re-verification

- Verification in a clean cloud sandbox (manifest schema and checks at `39ef832b1`): Draft 2020-12 13/13 (python-jsonschema, ajv strict); `check(None, true)` 13/13 pass and `check(None, false)` 13/13 refused; 1,708 blocked-entry forms and 117 attack commands refused, including `go-migrate`, `sandbox cp`, `migrations squash` and Netlify `login`/`logout`/`switch`; normal calls and `test_args` run; `PLANETSCALE_ORG` no longer declared.

## Sign-in sheet (2026-12-14)

Two ways in (`How to connect`): **Browser sign-in** (`device_code`: the sheet shows glab's one-time code, approved at the page glab names) and **Access token** (`api_key_guided`, `GITLAB_TOKEN`, with per-level `permissions`), each asking for the server first (`host`, default `gitlab.com`, `GITLAB_HOST`, which glab reads for its default host). `login_args` and `test_args` no longer pin `--hostname gitlab.com`, so the host comes from `GITLAB_HOST`. The OAuth endpoints follow the host (`https://{host}/oauth/...`); the client ID is glab's own gitlab.com application, so a browser sign-in on a self-managed server needs that server's own application, and the token way is the one that works there today. The token page (`https://{host}/-/user_settings/personal_access_tokens`) is GitLab's documented path; gitlab.com answers 403 to an unsigned-in bot, so it was not checked live.

**Self-managed servers.** The browser way's `oauth.client_id` is glab's own application on gitlab.com. A self-managed server does not know it, so a browser sign-in there needs an application registered on that server (`oauth.client_id` for it, or the member's own, as WHOOP's way takes one); until the sheet offers that, the access-token way is the one to use on a self-managed server. glab reads `GITLAB_HOST` for `auth login` when it runs without a terminal (`internal/commands/auth/login/login.go` on glab's main branch); this is still to be confirmed on the pinned 1.138.0. The browser way declares `device_code`, matching the `--device` sign-in its `login_args` run (until 2026-12-22 it declared `oauth_pkce`).

## Blocked flags (`runtime.blocked_flags`)

The runner refuses these flags when a caller passes them, before anything starts: a one-letter flag inside any short-flag cluster (case-sensitive), a longer flag by its exact name before `=` in any ASCII case, and a scoped flag wherever its subcommand runs, also behind leading flags and after `--`. Pinned `runtime.args` and the runner's profile flag are never refused. A CLI's own aliases, abbreviated long flags, camelCase spellings and `@file` response files are matched only where they are listed here by name. `test_args`, `login_args` and triggers pass (`crates/plugin/tests/builtin_blocked_flags.rs`).

- `--shell` under `alias set`
- `-s` under `alias set`

Verified against glab 1.138.0 (`glab alias set --help`: `-s --shell`). Defense in depth: `alias set` stays in `blocked_subcommands`. `-s` is scoped to `alias set` and still runs elsewhere.

## Calls from elsewhere (re-audit, 2026-12-16)

Verdict: **KEPT to the owner's switch after a further review and the macOS smoke (below)**. The first audit for calls from elsewhere had it **PROMOTED** (glab 1.138.0, source read at tag `v1.138.0` on gitlab.com).

The old KEPT reason was "`--hostname` routes its token to any host" (`GITLAB_TOKEN` applies to any host glab is pointed at). It is now closed by egress. Only `gitlab.com` and the profile's own `host` field (type `host`) are reachable, so `--hostname`, `-R otherhost/group/repo` and `api https://other/...` are denied before any byte leaves. No wildcard is listed.

1. **Egress.** `["gitlab.com"]`, unchanged. A self-managed server comes only from the owner-set `host` field.
2. **Token printing.** Now blocked:
   - `config get <key>` prints any stored key: `token`, `oauth2_refresh_token` and so on (`internal/commands/config/get/config_get.go:73-79`). The old block covered only `config get token`, and the `conf` alias (`internal/commands/config/config.go:30`) bypassed every `config` block. Now `["config","get"]`, `["conf","get"]`, `["conf","set"]` and `["conf","edit"]`.
   - The `auth` group: the hidden `auth credential-helper` (`auth/credentialhelper/credentialhelper.go:92,112,190`) returns the token. `auth docker-helper` (`auth/docker/docker.go:54`, `helper.go:62-107`) returns registry credentials. Add `auth dpop-gen`, `auth login`, `auth logout` and the already-blocked `auth status`/`configure-docker`. Now `["auth"]` as a whole. The owner's `login_args` and `test_args` (`api user`) are owner steps and exempt.
   - `artifact-registry` (alias `ar`, `artifactregistry.go:18-20`): `get-token` prints a token minted from the stored one (`gettoken/gettoken.go:48-49,177-194`). `go-auth` emits GOAUTH header lines, and `login` writes package-manager credentials. Now `["artifact-registry"]` and `["ar"]`.
   - `cluster agent get-token` (`cluster/agent/get_token/agent_get_token.go:56-57`) and `cluster agent update-kubeconfig`.
   - `api -i` prints response headers only (`api/api.go:337,547-549`), never `PRIVATE-TOKEN`.
3. **Escapes.**
   - Now blocked: `opentofu`/`terraform`/`tf` `init`. It would exec `tofu` with `-backend-config=password=<token>` (`opentofu/init/init.go:126,147`; aliases `opentofu.go:23`); the exec allowlist refuses it, and the block makes that explicit. `skills` as a whole is also blocked (writes agent skill files).
   - Already blocked: `df`/`dependency-firewall` (incl. `job-proxy serve` listener), `cluster graph`, `duo cli`, `orbit`, `minder`, `govern`, `update`/`check-update`, `alias set` (`--shell`), `config set`/`edit`, and `cluster agent bootstrap`.
   - Exec allowlist: `repo clone`, `mr checkout`, `stack` (git), `attestation verify` (cosign) and `duo ask` suggestions fail at the spawn.
   - cobra has no dotted flags.
4. **Smoke argv.** `["api","user"]` with a dummy `GITLAB_TOKEN` should get HTTP 401 `{"message":"401 Unauthorized"}` from `gitlab.com`.
5. **New blocks for regression tests.** `["auth"]`, `["config","get"]`, `["conf","get"]`, `["conf","set"]`, `["conf","edit"]`, `["artifact-registry"]`, `["ar"]`, `["cluster","agent","get-token"]`, `["cluster","agent","update-kubeconfig"]`, `["opentofu","init"]`, `["terraform","init"]`, `["tf","init"]`, `["skills"]`. No flag or network change.

Residual: `variable get/list/export` and `glab api .../variables` return CI/CD variable values the token's role can read. That is account data bounded by the PAT's scopes and role, not the integration's credential. `token create/rotate`, `deploy-token create` and `service-account token` mint new tokens, which is an API power the token already has.

### Live Linux proxy smoke

The node's `smoke_proxied_saas_clis_through_the_real_proxy` installed the pinned release as pill installs it and ran `api user` as a call from elsewhere in an isolated Linux sandbox (Linux 7.0, `Net::UserNetns`: a user and network namespace of the run's own, seccomp, Landlock and the exec allowlist), with a dummy credential, through the run's real proxy. Result: exit 1, HTTP 401 `Unauthorized` from `gitlab.com`. Verdict: promoted at first, then returned to the owner's switch (below).

### Kept to the owner's switch

`proxy_allowed` is off again, and `token rotate` and its alias `token rot` are blocked (`internal/commands/token/rotate/rotate.go` lines 57, 123, 204-213, 317-348): `glab token rotate --self` revokes the profile's own token and prints the replacement, which the scrubber does not know. `glab api -X POST personal_access_tokens/self/rotate` does the same through the raw API, which no block closes at the standard and admin tiers (`api` scope). Re-promotion waits for a remote-only `read_only` clamp (`read_api` cannot self-rotate).

Residual for the owner's own agents too: user-defined aliases an owner already stored (`glab alias`, expanded before parsing) pass pill's matcher; creating one is blocked.

## Read-only from elsewhere (2026-12-16): `runtime.proxy_max_tier`

Verdict: **PROMOTED** (`proxy_allowed: true`, `proxy_max_tier: "read_only"`), confirmed by the macOS Seatbelt smoke below. This closes the note above ("Re-promotion waits for a remote-only `read_only` clamp").

- **The primitive.** `runtime.proxy_max_tier` (manifest, schema and hub): a call from another machine or a sandbox runs at `min(grant, proxy_max_tier)`, held down before `tier_subcommands` is read, never lifted (`crates/hub/src/integrations/planning.rs`, `proxy_granted`; `exec` and a routine gate's `plan_routine_poll`; the catalog says the held level). Calls on the hosting machine and its triggers keep their grant. The manifest check fails closed: it needs `proxy_allowed: true`, a `cli`, an offered level, and a non-empty `tier_subcommands` list for it and every offered level below it.
- **Why it closes the token-rotation gap.** A held call runs only the read-only allowlist below, whatever the token's scopes (`api` included): `glab api -X POST personal_access_tokens/self/rotate`, `glab api graphql`, merges, CI runs and every other write are refused before the hosting machine is asked. `token rotate` / `token rot` stay blocked at every level, the host included.
- **`tier_subcommands.read_only`, audited at `v1.138.0`** (every entry a leaf command with no child commands; cobra's prefix matching is off, so an alias that is not listed is refused, never expanded):
  - `mr list|view|diff|issues|approvers`: `internal/commands/mr/{list,view,diff,issues,approvers}`; reads alone (no create, update, delete, approve, merge or subscribe call). `mr view --web` opens a browser through `utils.OpenInBrowser`, which a proxied run's exec allowlist refuses.
  - `issue list|view`: `internal/commands/issuable/{list,view}`.
  - `ci list|get|trace`: `internal/commands/ci/{list,get,trace}`. **Not** `ci status` (its prompt offers Retry, `client.Pipelines.RetryPipelineBuild`, `ci/status/status.go` lines 303-331), `ci view` (an interactive viewer that runs and cancels jobs) or `ci lint` (posts a local file).
  - `repo list|view|search|contributors`: `internal/commands/project/{list,view,search,contributors}`.
  - `release list|view` (not `download`), `label list|get`, `milestone list|get`, `schedule list` (not `run`), `user events`, `version`.
  - Never listed: `api`, `auth`, `config`/`conf`, `token`, `variable` (prints CI/CD variable values), `alias`, `ar`/`artifact-registry`, `cluster`, `deploy-key`, `deploy-token`, `service-account`, `ssh-key`, `gpg-key`, `securefile`, `stack`, `skills`, `duo`, and every create, update, delete, merge, close, reopen, run, retry, cancel, download, clone or checkout.
- **Behaviour change for a local read-only grant.** `tier_subcommands.read_only` is the read-only level's list for every *caller*: a read-only grant on the host now runs the list above, where before it ran anything not blocked on a profile whose own sign-in was read-only (`read_api`), `glab api` included. Standard and admin grants on the host are unchanged (`api` included). The triggers (`glab api --method GET merge_requests|issues ...`) are the manifest's own pinned polls, not a caller's words: since the follow-up fixes below, `plan_trigger` holds them to the offered levels and the read-only rule but not to a level's list, so a read-only profile at a read-only grant plans both, as before `proxy_max_tier`.
- **Tests.** `crates/plugin/tests/integration_manifest.rs` (`a_proxy_max_tier_holds_calls_from_elsewhere_to_a_listed_level_and_fails_closed`, `gitlab_is_held_to_its_read_only_allowlist_from_elsewhere`), `crates/plugin/tests/schema_validation.rs` (`a_proxy_max_tier_comes_only_with_an_opt_in_and_an_allowlist`), `crates/hub/tests/integrations_proxy.rs` (`a_call_from_elsewhere_runs_no_higher_than_the_manifests_proxy_max_tier`: an admin grant from the laptop is refused `api user`, the self-rotation, `mr merge`, `variable list` and `ci status` before the studio is asked, runs `mr list` contained, and is listed at read-only; `gitlabs_own_machine_keeps_its_grant_and_its_triggers`).
- **Live Linux smoke** (an isolated Linux sandbox, `Net::UserNetns`, the run's real proxy, commit `359986c`): `mr list -R gitlab-org/cli`, exit 1, `GET https://gitlab.com/api/v4/projects/gitlab-org%2Fcli/merge_requests: 401`; `api user`, exit 1, `401 Unauthorized`. The smoke harness plans its run directly (`plan_run`), past the hub's hold: that `glab api` is refused from elsewhere is proven by the hub tests above, which drive `integration_exec` as a thread on another machine.

### Follow-up fixes

- **`ci get --with-variables`** prints a pipeline's variable values (`internal/commands/ci/get/get.go` lines 129-133, 168, 223-234, `GetPipelineVariables`), the reason `variable` is off the list. Now `blocked_flags` `{ "subcommand": ["ci", "get"], "flag": "--with-variables", "tier": "read_only" }`: refused wherever a call runs at read-only, so from elsewhere at any grant; `ci get` itself still reads, and a standard grant on the host keeps the flag.
- **Triggers on a read-only profile** plan again (above); hub test `gitlabs_own_machine_keeps_its_grant_and_its_triggers`.
- **`agent_hints`**: the two `glab api` quick examples are replaced by `mr diff` and `ci trace`, and a safety note says `glab api` and every write run only from a thread on the machine that keeps GitLab.
- **macOS Seatbelt smoke** (`glab` 1.138.0 `darwin_arm64`): `CONNECT gitlab.com:443`, `mr list -R gitlab-org/cli` 401.

## Windows (added 2026-12-27)

`windows_x86_64` is [glab_1.138.0_windows_amd64.zip](https://gitlab.com/gitlab-org/cli/-/releases/v1.138.0/downloads/glab_1.138.0_windows_amd64.zip), SHA-256 `71861d71896de594bc20cc0dec21067fdd981187b85dafaa32096ab2436dc7af`, computed over the download and equal to the one its publisher gives. The program is `bin/glab.exe`. It imports no Visual C++ runtime (`objdump -p`), which a clean Windows lacks. Pill installs it in its version's folder and runs it from there; `USERPROFILE`, `APPDATA`, `LOCALAPPDATA`, `TEMP` and `TMP` are the profile's own folders, as `HOME` is on Linux. There is no build for Windows on Arm here.

Run on Windows 11 on 2026-12-27, as a standard user on a PC without the Visual C++ runtime: Pill installed it and it started. Only `glab --version` was run (started by hand from Pill's install, with the environment Pill gives a run); no account was signed in.

## A call from elsewhere gives back only its renewed sign-in (2027-01-02)

A call from another machine or a sandbox gets empty folders of its own in place of the profile's, gone with the run, `GLAB_CONFIG_DIR` among them. glab runs what its config names (`editor`, `browser`, `glab_pager`, `duo_cli_binary_path`, a host's `custom_headers` with a command for their value), sends a host's token to its `api_host`, and runs an alias starting with `!` in a shell: left by such a call, any would be used at the next `glab` on the machine itself, where nothing confines it.

The call is given a copy of `config.yml` alone (up to 256 KiB), never of `aliases.yml`.

**What comes back.** Once the call is over, whatever it ended with and after a timeout too, the node reads that copy again: only a plain file of one name, within its size, held open and never through a link. Where it is another than the call was given, its tokens go in the profile's file: for each host the profile already had with a refresh token, `token`, `is_oauth2`, `oauth2_refresh_token`, `oauth2_expiry_date` (taken out where the renewed sign-in gives none) and `oauth2_issuing_client_id`, and never another host. A host signed in to with a token that is not renewed (a personal access token) never changes. The file is written only under the profile's lock, and only while the profile's own is still, byte for byte, what the call was given (a new `0600` file, moved into its place): a sign-in made meanwhile or another call's renewal stays, and a profile removed meanwhile is not made again. Nothing else the call wrote comes back, and no file is made that the profile did not have. A host with an empty token, or whose refresh token is gone, is not taken: glab wipes a host's sign-in once GitLab refuses to renew it, which may only mean that another call renewed it first. Why nothing was put back is in the node's log, never with a token in it, and never fails the call.

**What stays in the profile.** The node's first start that does this reads each profile's `config.yml` and writes it anew with the sign-in alone: `version`, `hosts`, and `host` where it is one of them; for each host with a token `token`, `is_oauth2`, the four `oauth2_*` names above, `user`, `api_protocol`, `git_protocol` and `job_token`. Every other name is left out, a host with a port too. So are they when a renewal is put back: set a preference of this machine's own again after one, or give it as a flag or a variable. The file is read a line at a time, in the form glab writes it in, not as YAML of every kind: one with an anchor or an alias (`&a` and `*a`, by which a small file can unfold to gigabytes), or with its hosts in braces on one line, does not count as glab's. Everything else in the profiles' folder, `aliases.yml` among it, is moved to `integrations/set-aside/gitlab-<id>` in the node's data, and never deleted from there; folders with nothing in them are deleted. Nobody signs in again, but for a profile whose `config.yml` is over 256 KiB, is not laid out as glab writes it, holds no token (one kept in a keychain) or is no plain file: that is moved with the rest. Where something in the profile can't be moved, a folder in it holds more than 65,536 names or, on Windows, a name in it is one Windows refuses, the whole profile is moved; where the profile's own folder can't be (`chflags uchg` on macOS, which is first taken off the folders it is found on), all of the tool's profiles are. The node's log says each time to sign in again. On Windows a file another program holds open is tried again for about half a second. One still held by then (a sharing or lock violation) moves nothing more: the next start tries again. Access still denied by then does not pass by itself, and moves the whole profile. It is tried again at the next start too while a sign-in copied from this machine's own glab, cut short, may still put a profile back as it was. Removing the profile deletes its part of it too.

**Still open (trade-offs).** A caller that can have the CLI write its own tokens there could leave others for a host the profile already has with a refresh token: they are checked for their form, not asked about. Calls at the same moment each have a copy: the first renewal put back stays, and the other's is dropped. GitLab's refresh tokens work once, so a call still running with the one another call used may fail to renew, and is to be run again. A call the node itself does not see the end of (stopped with it, or killed) puts nothing back.
