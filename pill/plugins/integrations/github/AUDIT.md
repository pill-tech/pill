# GitHub — integration audit

## Upstream

- Repository: https://github.com/cli/cli (GitHub CLI, `gh`)
- License: MIT. LICENSE file: https://github.com/cli/cli/blob/v2.107.0/LICENSE ("MIT License, Copyright (c) 2019 GitHub Inc.")
- Binary: `gh`
- Maintainer: GitHub Inc. (the `cli` organisation; packages list `maintainer: GitHub`, https://github.com/cli/cli/blob/v2.107.0/.goreleaser.yml#L88-L93)

## Pinned release

- Version: 2.108.0 (tag `v2.108.0`), published 2026-12-16T21:45:37Z, the latest release on 2026-12-30. It replaced 2.107.0 that day (see "Moved to 2.108.0").
- Release page: https://github.com/cli/cli/releases/tag/v2.108.0

| Platform | URL | SHA-256 |
|---|---|---|
| darwin_arm64 | https://github.com/cli/cli/releases/download/v2.108.0/gh_2.108.0_macOS_arm64.zip | 1d64e18a3b08c9c22109179b4c7e71efee59851afdcf36a67f0dbedbb77dc509 |
| darwin_x86_64 | https://github.com/cli/cli/releases/download/v2.108.0/gh_2.108.0_macOS_amd64.zip | 6cbee34b495083414c5d24539741b1cd0628ac96f8ee1007ca205f1a4a3f50c4 |
| linux_x86_64 | https://github.com/cli/cli/releases/download/v2.108.0/gh_2.108.0_linux_amd64.tar.gz | 09e70fd99387e52be0194131aafbac111d3404970ccc0a936f77654bba5f691e |
| linux_arm64 | https://github.com/cli/cli/releases/download/v2.108.0/gh_2.108.0_linux_arm64.tar.gz | 46bb1b078dc84ce817b6a14dc1eeb3e1d7c7e6c16f61a84b73ed8a2f4466df02 |

Where the sums came from: the release's own checksum file
https://github.com/cli/cli/releases/download/v2.108.0/gh_2.108.0_checksums.txt. Each line was also
cross-checked against the GitHub API asset `digest` field (`sha256:...`) of the same release; all four agree.

Sandbox verification: checked in a clean cloud sandbox (2026-12-30). All four files, and the Windows one below, were downloaded and their SHA-256 computed: every sum matches the manifest. The archive listings hold the program at `gh_2.108.0_macOS_arm64/bin/gh`, `gh_2.108.0_macOS_amd64/bin/gh`, `gh_2.108.0_linux_amd64/bin/gh` and `gh_2.108.0_linux_arm64/bin/gh`. On 2026-12-13 the manifest, then at 2.107.0, also passed the manifest JSON schema (python-jsonschema and ajv, Draft 2020-12) and `IntegrationManifest::from_json` + `check(None, allow_built_in = true)`; the re-verification after the hardening fixes is under Hardening fixes below.
### Moved to 2.108.0 (2026-12-30)

2.108.0 fixes two low advisories: `GHSA-jxhj-jfw3-9f2v` (a local file name taken as an `scp` option by `gh codespace cp`, <= 2.107.0) and `GHSA-pm92-hqc9-6v6p` (an extension's own manifest could redirect `gh extension upgrade`; listed for <= 2.105.0, fixed in 2.108.0). Both commands are blocked here. No published advisory covers 2.108.0.

**Sign-in asks for a token that does not expire (`--no-expiring`).** 2.108.0 asks for expiring credentials unless told not to (`expiring_credentials` now defaults to `enabled`, `internal/config/config.go`), and renews them only in its own store. The node hands each run the token from `hosts.yml` as `GH_TOKEN` (see Known gaps), which gh never renews, so an expiring one would stop working once it ran out. `login_args` therefore passes `--no-expiring`, which 2.108.0 adds and 2.107.0 refuses as unknown. It is a preference: a host set up to issue only expiring tokens still does. A profile signed in before is not touched: its token is the kind that does not expire. The hub does not check the installed `gh`'s version before it starts `auth login`, so on a machine connected before the pin moved, two kinds of sign-in fail with gh's unknown-flag error for `--no-expiring` until the reconciler has installed 2.108.0: "Sign in again" on an existing profile, and one an agent starts (`integration_owner_step_start`, or `integration_owner_step` with `login`). A first sign-in or another account added in Settings installs the pinned `gh` first, and stops there if that fails. Existing sign-ins are untouched.

Compared with 2.107.0, on the pinned Linux build and in the source between the two tags:

- The same 241 commands. No option differs but that one: `--expiring` is now hidden and deprecated in its favour. `gh event` also takes a new event type, for comments on a pull request.
- `auth login` with these flags (and the scope `repo` alone) starts the device flow and prints a one-time code; it was not completed with an account. `api user` with a made-up token answers HTTP 401.
- `search prs`, `pr view`, `run list` and `release list` print the same `--json` field names, so the triggers read what they did.
- The links and line numbers in this file point at `v2.107.0`, where they were read. Of the files they name, these changed: `config.go`, `auth/login/login.go`, `auth/shared/login_flow.go` and `auth/refresh/refresh.go` for the new default and its messages, `auth/status/status.go` and `auth/token/token.go` in help text, `skills/install/install.go` (blocked) and `go.mod`.

## Install strategy

`github_release`. GitHub publishes plain archives per platform with a checksum file, built by goreleaser
(https://github.com/cli/cli/blob/v2.107.0/.goreleaser.yml#L63-L86). Only plain `.zip`/`.tar.gz` archives are used;
the `.pkg`, `.msi`, `.deb` and `.rpm` installers are not.

`asset_pattern` is left out. The program sits at a different path on each platform, because the archive's top folder differs
(`wrap_in_directory: true` with per-OS `name_template`, .goreleaser.yml lines 63-79; binary path `bin/gh`, line 29); with no
pattern pinned, the node takes the shallowest file named `gh` (`gh.exe` on Windows) in the unpacked archive, and refuses the
release if two are equally shallow. Per-platform `asset_patterns` could pin each path instead:

| Platform | Program path inside the archive |
|---|---|
| darwin_arm64 | `gh_2.108.0_macOS_arm64/bin/gh` |
| darwin_x86_64 | `gh_2.108.0_macOS_amd64/bin/gh` |
| linux_x86_64 | `gh_2.108.0_linux_amd64/bin/gh` |
| linux_arm64 | `gh_2.108.0_linux_arm64/bin/gh` |

## Telemetry & self-update

gh 2.107.0 ships usage telemetry, sent by a detached `gh send-telemetry` child process to `https://cafe.github.com`
(https://github.com/cli/cli/blob/v2.107.0/pkg/cmd/send-telemetry/send_telemetry.go#L21).

Environment overrides:

| Variable | Value | Why / citation |
|---|---|---|
| `GH_TELEMETRY` | `false` | Highest-precedence telemetry switch; `false` is in gh's falsey list and yields `Disabled`. https://github.com/cli/cli/blob/v2.107.0/internal/telemetry/telemetry.go#L90 and #L103-L123; documented in `gh help environment`, https://github.com/cli/cli/blob/v2.107.0/pkg/cmd/root/help_topic.go#L125-L126 |
| `DO_NOT_TRACK` | `1` | Also read by gh (telemetry.go#L125-L131, help_topic.go#L128-L129); Pill forces it anyway. |
| `GH_NO_UPDATE_NOTIFIER` | `1` | Turns off the 24-hourly version check. https://github.com/cli/cli/blob/v2.107.0/internal/update/update.go#L83 ; help_topic.go#L95 |
| `GH_NO_EXTENSION_UPDATE_NOTIFIER` | `1` | Turns off extension update checks. internal/update/update.go#L42 ; help_topic.go#L99 |
| `GH_PAGER` | `""` | Set-but-empty wins over config `pager` and `PAGER`: https://github.com/cli/cli/blob/v2.107.0/internal/ghcmd/cmd.go#L429-L436 |
| `GH_PROMPT_DISABLED` | `1` | No interactive prompts. internal/ghcmd/cmd.go#L393 ; help_topic.go#L112 |
| `GH_SPINNER_DISABLED` | `1` | Textual progress instead of the spinner. internal/ghcmd/cmd.go#L417 ; help_topic.go#L131 |

Blocked subcommands (matched after flags, any case):

| Entry | Why / citation |
|---|---|
| `extension install`, `upgrade`, `exec`, `create` and the same under `extensions` and `ext` | Extensions are arbitrary third-party programs. Aliases `extensions`, `ext`: https://github.com/cli/cli/blob/v2.107.0/pkg/cmd/extension/command.go#L59 ; install #L302, upgrade #L429, exec #L543, create #L582 |
| `aw`, `stack`, `webhook` | Official-extension stubs registered at the root (https://github.com/cli/cli/blob/v2.107.0/pkg/extensions/official.go#L25-L28). When run they offer to install, and in CI they install without asking (https://github.com/cli/cli/blob/v2.107.0/pkg/cmd/root/official_extension_stub.go#L41-L66). `webhook` is cli/gh-webhook, the webhook forwarder (inbound events tunnelled to a local port). |
| `alias set`, `alias import` | Aliases starting with `!` (or `alias set --shell`) run through a shell: https://github.com/cli/cli/blob/v2.107.0/pkg/cmd/alias/set/set.go#L49 and #L89 ; registered as shell commands at https://github.com/cli/cli/blob/v2.107.0/pkg/cmd/root/root.go#L225 . `alias import` (https://github.com/cli/cli/blob/v2.107.0/pkg/cmd/alias/imports/import.go#L35) can import the same. Flags can't be block words, so the whole subcommand is blocked. |
| `config set` | Writes `browser`, `editor` and `pager` (programs gh runs) and `telemetry` (https://github.com/cli/cli/blob/v2.107.0/internal/config/config.go#L29-L44). The env overrides above win over the stored `telemetry`/`pager`, but `browser`/`editor` would still let a call plant a program. |
| `copilot` | Downloads the latest Copilot CLI from `github/copilot-cli` releases and runs it: https://github.com/cli/cli/blob/v2.107.0/pkg/cmd/copilot/copilot.go#L58 , #L168 , #L266 |
| `skill install`, `skill add`, `skill update` and the same under `skills` | Installs agent skills from any repository into coding-agent folders (project or home scope). Group alias `skills`: https://github.com/cli/cli/blob/v2.107.0/pkg/cmd/skills/skills.go#L19-L27 ; `install` with alias `add`: pkg/cmd/skills/install/install.go#L86 and #L195 ; `update`: pkg/cmd/skills/update/update.go#L79 |
| `send-telemetry` | The telemetry uploader itself (send_telemetry.go#L35). |
| `auth token` | Prints the stored OAuth token to stdout (https://github.com/cli/cli/blob/v2.107.0/pkg/cmd/auth/token/token.go#L32). Pill only scrubs secrets it holds; this token lives in gh's own store, so it would reach the transcript. |
| `auth setup-git` | Writes gh as credential helper into the node's global git config (pkg/cmd/auth/setupgit/setupgit.go#L34), which is outside the profile and shared by all profiles. |
| `auth logout` | Deletes the per-user keychain item `gh:github.com`/<login> and, for the last user, the shared active item `gh:github.com`/"" even when the profile used `--insecure-storage` (https://github.com/cli/cli/blob/v2.107.0/internal/config/config.go#L674-L679 , called from pkg/cmd/auth/logout/logout.go#L180). The keychain is the member's, not the profile's, so this signs the member's own gh out. |
| `auth switch` | `SwitchUser` → `activateUser` → `setActiveCredential` deletes and rewrites the shared active keychain item `gh:github.com`/"" (pkg/cmd/auth/switch/switch.go#L166 ; internal/config/config.go#L718 , #L725-L727). |
| `auth refresh` | Runs a new device flow and stores the result with `LoginRefreshable(..., !opts.InsecureStorage)`, i.e. in the member's keychain unless `--insecure-storage` is passed, which a flag-blind block can't require (https://github.com/cli/cli/blob/v2.107.0/pkg/cmd/auth/refresh/refresh.go#L142 , #L289). |
| `codespace ports forward`, `codespace ports visibility`, `codespace ssh`, `codespace cp`, `codespace jupyter`, `codespace logs` and the same under `cs` | Group alias `cs`: https://github.com/cli/cli/blob/v2.107.0/pkg/cmd/codespace/root.go#L20-L22 . `ports forward` opens local listeners, with `--all-interfaces` on every interface (ports.go#L306, #L320, #L346). `ports visibility` makes a forwarded port public (ports.go#L222). `ssh`/`cp` open a local TCP listener for the tunnel and run the node's `ssh`/`scp` (ssh.go#L255, #L171). `jupyter` forwards a port to a local listener. `logs` (blocked in 0.3.0, never read-only) goes through `GetCodespaceConnection` → `waitUntilCodespaceConnectionReady`, which calls `StartCodespace` on a shut-down codespace (billable compute, up to 5 min), then opens the same `ListenTCP` + `StartSSHServer` tunnel and runs the node's `ssh` (`cat`/`tail -f` of the creation log) as `ssh`/`cp` do. |

## Webhooks

None. gh opens no inbound webhook listener of its own. The webhook forwarder (`gh webhook`, an extension) and
every extension install path are blocked, as are the codespace port-forwarding commands.

## Network egress

| Host | Why |
|---|---|
| `api.github.com` | REST and GraphQL API (`ghinstance.RESTPrefix` / `GraphQLEndpoint`, https://github.com/cli/cli/blob/v2.107.0/internal/ghinstance/host.go#L46-L60). |
| `github.com` | OAuth device and token endpoints (https://github.com/cli/oauth/blob/v1.3.0/oauth.go#L43-L45, cli/oauth v1.3.0 per https://github.com/cli/cli/blob/v2.107.0/go.mod#L23) and git over https. |
| `uploads.github.com` | Release-asset and user-asset uploads (`UserAssetUploadPrefix`, host.go#L93-L100; `gh release upload` posts to the API's `upload_url`, https://github.com/cli/cli/blob/v2.107.0/pkg/cmd/release/shared/upload.go#L111-L160). |
| `codeload.github.com` | Source archives: `gh release download --archive zip|tar.gz` and `gh api repos/OWNER/REPO/zipball|tarball/REF` redirect here (added in 0.3.0). GitHub's own archive host: it serves only repository archives, no content anyone else controls. |
| `*.githubusercontent.com` | Downloads redirect here: `gh release download` and `gh run download` (release-assets/objects.githubusercontent.com), raw file reads and avatars. |
| `*.blob.core.windows.net` | GitHub Actions run and job logs, job summaries, artifacts and caches: `api.github.com` answers `302 Found` with a short-lived signed (SAS) link on `productionresultssa<N>.blob.core.windows.net`, so `gh run view --log`, `gh run view --log-failed`, `gh run download` and `gh api repos/<owner>/<repo>/actions/jobs/<id>/logs` read from there. GitHub adds numbered storage hosts over time (its `/meta` lists `productionresultssa0`-`19`, `30`-`49` and `100`-`199` under `domains.actions`), and its self-hosted runner docs name `*.blob.core.windows.net`, so the wildcard is listed rather than each host. |

Not listed: `cafe.github.com` (telemetry, disabled) and `gist.github.com` (only `gh gist clone` over git).

## Sign-in & secrets

- Flow: `device_code`. gh's own OAuth app is "GitHub CLI", client ID `178c6fc778ccc68e1d6a`:
  https://github.com/cli/cli/blob/v2.107.0/internal/authflow/flow.go#L22-L26 . Scopes gh always requests:
  `repo`, `read:org`, `gist` (flow.go#L46-L47). Since 0.3.0 the owner's sign-in asks for the full set an agent needs to
  reach everything gh does (`auth.oauth.scopes`, passed as `--scopes` in `login_args`, which gh adds to its own three,
  login.go `--scopes`): `workflow`, `admin:org`, `project`, `notifications`, `user`, `delete_repo`, `write:packages`,
  `delete:packages`, `write:discussion`, `admin:public_key`, `admin:gpg_key`, `admin:repo_hook`, `admin:org_hook`,
  `codespace`. GitHub's device page lists each before the owner approves; the grant's tier (below) still decides what an
  agent may run. The device endpoint is `https://github.com/login/device/code` and the
  token endpoint `https://github.com/login/oauth/access_token` (cli/oauth `NewGitHubHost`, oauth.go#L43-L45). The device flow
  needs no client secret. gh uses `DetectFlow`, which tries the device flow first (oauth.go `DetectFlow`, #L105-L106).
- `login_args`: `gh auth login --hostname github.com --web --git-protocol https --insecure-storage --no-expiring --scopes <the scopes above, comma-joined>`. `--insecure-storage`
  (https://github.com/cli/cli/blob/v2.107.0/pkg/cmd/auth/login/login.go#L194 , passed as `SecureStorage: !opts.InsecureStorage` at #L289)
  keeps the token in the profile's `hosts.yml` (internal/config/config.go#L556-L560) instead of the member's keychain item
  `gh:github.com`/<login> (#L548-L550), which the member's own gh would share. With prompts off (`GH_PROMPT_DISABLED`)
  gh runs non-interactively, prints "First copy your one-time code" and the URL, and polls
  (flow.go#L73-L96; login flags https://github.com/cli/cli/blob/v2.107.0/pkg/cmd/auth/login/login.go#L182-L195).
  Non-interactive login never prompts to configure git's credential helper or upload SSH keys
  (https://github.com/cli/cli/blob/v2.107.0/pkg/cmd/auth/shared/login_flow.go#L111 , #L136 , #L150).
- `test_args`: `gh api user` (a read-only `GET /user`). It replaced `gh auth status` while `auth status` was blocked
  whole; `auth status` is open again since 0.3.0 with `-t`/`--show-token` blocked (see Blocked flags), and the test is
  unchanged.
- Where the token lives: with `--insecure-storage`, in plain text in `hosts.yml` under the profile's `GH_CONFIG_DIR`
  (`hosts.github.com.users.<login>.oauth_token`, mirrored to the host-level `oauth_token` on activation:
  https://github.com/cli/cli/blob/v2.107.0/internal/config/config.go#L556-L560 , #L740-L742). Without the flag gh would use the
  system keyring under service `gh:github.com` (config.go#L799-L801), account = the login (#L550) plus an unkeyed "active"
  item (account `""`, #L726), and that keyring is the member's, shared with their own gh, not per profile.
- No Pill-held secret env is used.

## Profiles

`xdg_env` plus `config_dir_env: GH_CONFIG_DIR`. gh documents `GH_CONFIG_DIR` as the folder for all its
configuration, falling back to `$XDG_CONFIG_HOME/gh`
(https://github.com/cli/cli/blob/v2.107.0/pkg/cmd/root/help_topic.go#L106-L110).

## Triggers

Eight polls, none a webhook. Five read GitHub search (REST `search/issues`) every 60 s; three watch one repository or pull request
([below](#one-repository-or-pull-request)). For the five, the JSON field names come from gh's export lists
`IssueFields` / `PullRequestFields` (https://github.com/cli/cli/blob/v2.107.0/pkg/search/result.go#L69-L91). `repository` is
exported as `{name, nameWithOwner}` and `author` as the user object with `login` (result.go#L405-L447, #L214-L221).
`createdAt` is a Go `time.Time`, so it prints as RFC 3339 (`2026-12-10T22:12:56Z`) and never starts with `-`.

| Trigger | Command | Cursor | Dedupe |
|---|---|---|---|
| `prs.opened` | `gh search prs --repo {param:repo} --involves @me --created >{cursor} --sort created --order asc --limit 100 --json number,title,url,createdAt,state,isDraft,repository,author` | `createdAt` | `url` |
| `issues.created` | `gh search issues --repo {param:repo} --involves @me --created >{cursor} --sort created --order asc --limit 100 --json number,title,url,createdAt,state,labels,repository,author` | `createdAt` | `url` |
| `prs.review_requested` | `gh search prs --repo {param:repo} --review-requested @me --state open --updated >{cursor} --sort updated --order asc --limit 100 --json number,title,url,updatedAt,state,isDraft,repository,author` | `updatedAt` | `url` |
| `prs.merged` | `gh search prs --repo {param:repo} --involves @me --merged --merged-at >{cursor} --sort updated --order asc --limit 100 --json number,title,url,closedAt,state,repository,author` | `closedAt` | `url` |
| `issues.assigned` | `gh search issues --repo {param:repo} --assignee @me --state open --updated >{cursor} --sort updated --order asc --limit 100 --json number,title,url,updatedAt,state,labels,repository,author` | `updatedAt` | `url` |

The three added in 0.3.0: search exports no `mergedAt`, and a merged pull request's `closedAt` is when it merged, so
`prs.merged` reads its cursor from `closedAt` and filters with `--merged-at` (`--merged` keeps it to merged ones). Search
sorts by `updated` at best there, so a page's last `closedAt` can sit behind an earlier one: the next poll reads those
again and `url` drops them. The other way round is a known gap kept on purpose: when more than 100 merges land
between two polls, the page is cut at `--limit 100` and the cursor moves to that page's last `closedAt`, so an unseen merge
whose `closedAt` is at or before it (sorted later by `updated`) is skipped for good. At a 60 s poll this needs 100+
merges involving the owner in a minute. `prs.opened` and `issues.created` sort on their own cursor field and can't hit
it. `prs.review_requested` and `issues.assigned` move on `updatedAt`: a pull request whose review
is asked again, or an issue assigned again, after it was seen once is not raised again (`url` dedupes it).

### One repository or pull request

Added in 0.5.0, each needing `repo`. Every field is in the list gh prints for `--json` with no value, and an empty list prints `[]`.

| Trigger | Command | Every | Known by |
|---|---|---|---|
| `pr.changed` | `gh pr view {param:pr} --repo {param:repo} --json number,title,url,state,isDraft,headRefOid,mergeStateStatus,reviewDecision,statusCheckRollup,updatedAt` | 20 s | one pull request; watches all but `number`, `title`, `url`, `updatedAt` |
| `runs.status_changed` | `gh run list --repo {param:repo} --branch {param:branch} --workflow {param:workflow} --limit 50 --json databaseId,number,attempt,status,conclusion,workflowName,displayTitle,headBranch,headSha,event,createdAt,url` | 30 s | `databaseId`; watches `status`, `conclusion`, `attempt` |
| `releases.new` | `gh release list --repo {param:repo} --exclude-drafts --limit 100 --json tagName,name,publishedAt,isPrerelease,isLatest` | 300 s | `tagName` |

- `pr` is a whole number, so never a branch or an address. `updatedAt` is not watched: a comment moves it. `mergeStateStatus` passes through `UNKNOWN` while GitHub works it out, and that is a change.
- `statusCheckRollup` holds check runs (`name`, `status`, `conclusion`) and commit statuses (`context`, `state`) (`api/export_pr.go`).
  `previous` and `current` each hold all of it. On a pull request with very many checks, an event past 64 KiB goes without its
  `snapshot`, and one still past it arrives with no payload at all (`payload_dropped`): it wakes whoever waits, and says nothing more.
- `runs.status_changed` watches the newest 50: an old run is `removed` as a new one comes. `--workflow` finds active workflows alone.
- Releases come by the date of their commit, not of publishing (`pkg/cmd/release/list/http.go`, `CREATED_AT`), so one is known by its tag wherever it lands on the page. An item is new when it was not among those already read, so on a list of the newest few, one taken away brings the next older one up as new. That takes a release deleted from a repository with over 100.

### The five searches

- Flags: `--created`, `--involves`, `--sort created`, `--order`, `--limit` and `--json` exist on both commands
  (https://github.com/cli/cli/blob/v2.107.0/pkg/cmd/search/prs/prs.go#L142-L174 ;
  https://github.com/cli/cli/blob/v2.107.0/pkg/cmd/search/issues/issues.go#L157-L192). `gh search issues` leaves out pull requests
  unless `--include-prs` is given (issues.go#L181).
- `--created ">{cursor}"` becomes the search qualifier `created:>2026-…Z`. gh quotes a value only when it holds whitespace or `"`
  (https://github.com/cli/cli/blob/v2.107.0/pkg/search/query.go#L286-L291). GitHub search takes ISO-8601 date-times with `>`.
- `--repo {param:repo}` (0.4.0) narrows any of the five to one repository: `-R, --repo` on both commands takes `OWNER/REPO`
  (prs.go#L187, issues.go#L205). It is optional, and the pair is left out when a routine sets none, so a routine from before
  runs the same words. gh splits its value on commas, and the parameter's pattern (one owner, `/`, one name) allows none.
- `url` is the dedupe key because `number` is only unique within a repository.
- Scope: `--involves @me` (author, assignee, mention, commenter, review request). Searching without a scope would return
  every public pull request on GitHub.

## Agent safety

Destructive commands named in `agent_hints.safety_notes`: `gh repo delete`, `gh repo archive`, `gh release delete`,
`gh issue delete`, `gh run delete`, `gh cache delete`, `gh secret delete`, `gh variable delete`, `gh label delete`,
`gh pr merge` (`--admin` bypasses branch protection; `--delete-branch`), `gh repo edit --visibility public`,
`gh workflow run` / `gh run rerun` (they can deploy), `gh repo sync OWNER/REPO --force` (hard-resets the destination branch through
the API), `gh pr update-branch --rebase` (rewrites the pull request branch on GitHub), and write calls through `gh api`. Regular pushes,
force pushes included, go through git outside the integration: on a call from elsewhere git is not on the exec allowlist (see Calls from
elsewhere). The two API branch rewrites above still work there, so the safety notes name them as destructive.

## Known gaps

- Per-platform `asset_patterns` could pin the program's path in each archive; until then the node finds it by name (see
  Install strategy).
- `gh codespace ports forward` stays blocked as a whole subcommand; it was audited before `runtime.blocked_flags`
  existed. (`gh auth status` was too, until 0.3.0 opened it with `-t`/`--show-token` blocked.)
- Keyring sharing. gh's
  keyring is the member's login keychain, not the profile's folder, and it holds two kinds of item: a per-user item
  `gh:github.com`/<login> and one shared active item `gh:github.com`/"" (https://github.com/cli/cli/blob/v2.107.0/internal/config/config.go#L799-L801).
  Every login, whatever the login, runs `setActiveCredential`, which deletes the shared active item and rewrites it
  (config.go#L592 → #L714-L727), so a profile sign-in clobbers the active item of the member's own gh even for a different
  login. With secure storage, a profile sign-in to the member's own login also overwrites their per-user item (#L550).
  `--insecure-storage` (now in `login_args`) stops the per-user write, and `auth logout`/`switch`/`refresh` are blocked, but
  two effects remain at sign-in: (1) the shared active item is still deleted (#L718); the member's gh resolves its token
  through the active user's per-user item first (`ActiveToken` → `TokenForUser`, #L363-L366 , #L768), so it keeps working,
  but anything reading only the unkeyed item (go-gh extensions, per the comment at #L563-L566 of `login`) loses it until the
  member next runs `gh auth login`/`switch`. (2) If the profile signs in to the same login the member uses, gh finds the
  member's per-user keychain item first and copies it into the active slot (#L725-L727), and `TokenForUser` then returns the
  member's keychain token ahead of the profile's `hosts.yml` token (#L768-L770). A fully separate store would need a
  per-profile keyring, which gh does not offer. The cost of `--insecure-storage` is a plaintext token file in the profile.
  Effect (2) no longer reaches a run: on every run that uses the sign-in (an agent's call, `test_args` and the
  host's probe, an MCP server; never `login_args` or a sign-out, since gh refuses `auth login` with `GH_TOKEN` set), the
  node reads `github.com`'s token from the profile's `hosts.yml` (the active `user`'s `users.<login>.oauth_token`, else
  the host's `oauth_token`; an Enterprise host's never) and hands it to gh as `GH_TOKEN`, which gh reads ahead of any
  stored sign-in (`gh help environment`: `GH_TOKEN` "takes precedence over previously stored credentials"). It is added
  to the profile's secrets, so it is scrubbed from output and refused in an argument. Only a `GH_CONFIG_DIR` that is the
  profile's folder itself (`<profile_dir>`, as `profiles.config_dir_env` sets it) is read, never a folder below it (which
  could link to another profile's) or elsewhere. A profile that keeps a non-empty `GH_TOKEN` or `GITHUB_TOKEN` itself,
  has no `hosts.yml`, keeps no token there (a Keychain-only sign-in from before `--insecure-storage`), or whose
  `hosts.yml` is not in the plain block layout gh writes (users left as `{}` are skipped) runs as before, on gh's own
  lookup. On every gh run, a sign-in and sign-out included (gh writes the file then), a `hosts.yml` that is a link, a hard
  link, a folder or a special file refuses the run; on a run that reads it, one over
  64 KiB or not UTF-8 refuses it too.
- `auth.oauth` is given for a Pill-native device flow, but the schema can't say which env variable gh should read the
  resulting token from (gh reads `GH_TOKEN`). Until the hub maps it, setup should use `login_args`, where gh owns the token.
- First poll: if the hub starts with an empty cursor, `>` alone is not a valid qualifier. The hub should seed the cursor
  with the setup time in RFC 3339.
- GitHub's search index lags creation by seconds to a minute, so an item created just before the cursor moves past it can
  be missed. A small overlap (cursor minus a few minutes, deduped by `url`) would close this.

## Hardening fixes

- `login_args`: added `--insecure-storage` so the token stays in the profile's `hosts.yml` instead of the member's keychain.
- `test_args`: `gh auth status ...` → `gh api user`.
- Blocked `auth logout`, `auth switch`, `auth refresh` (keychain writes/deletes). `auth status` was blocked whole here too; since 0.3.0 it is open with `-t`/`--show-token` blocked instead (they print the token; see Blocked flags).
- Known gaps: corrected the keyring-sharing note (shared active item, member's own gh) with citations.
- Verified in a clean cloud sandbox (commit `3c070a770`, base commit `39ef832b1`): the manifest validates against the Draft 2020-12 schema (python-jsonschema and ajv strict) and every pinned file was re-downloaded (0 SHA-256 mismatches). `from_json` + `check(None, true)` passes and `check(None, false)` refuses; every blocked entry was refused bare, behind flags, with a flag between its words and upper-case, as was every attack command raised in review; one normal call and `test_args` ran unblocked.
- Re-verified in a clean cloud sandbox (on main at `39ef832b1`) together with the other built-in manifests audited alongside it: Draft 2020-12 13/13 (python-jsonschema, ajv strict); `check(None, true)` 13/13 pass and `check(None, false)` 13/13 refused; 1,708 blocked-entry forms and 117 attack commands refused, including `go-migrate`, `sandbox cp`, `migrations squash` and Netlify `login`/`logout`/`switch`; normal calls and `test_args` run; `PLANETSCALE_ORG` no longer declared.

## Blocked flags (`runtime.blocked_flags`)

The runner refuses these flags when a caller passes them, before anything starts: a one-letter flag inside any short-flag cluster (case-sensitive), a longer flag by its exact name before `=` in any ASCII case, and a scoped flag wherever its subcommand runs, also behind leading flags and after `--`. Pinned `runtime.args` and the runner's profile flag are never refused. A CLI's own aliases, abbreviated long flags, camelCase spellings and `@file` response files are matched only where they are listed here by name. `test_args`, `login_args` and triggers pass (`crates/plugin/tests/builtin_blocked_flags.rs`).

- `--shell` under `alias set`
- `-s` under `alias set`
- `-t` under `auth status`
- `--show-token` under `auth status`

Defense in depth: `alias set` stays in `blocked_subcommands`, so the whole call is refused anyway. `-s` is scoped to `alias set`: elsewhere it is benign (`gh pr list -s open`).

`auth status` (0.3.0): open, so an agent can see which account and host a profile is signed in to and the token's
scopes, but never the token. `gh auth status -t` / `--show-token` prints it
(https://github.com/cli/cli/blob/v2.107.0/pkg/cmd/auth/status/status.go#L262 , #L367); both are refused, `-t` in any
short cluster (`-ht`, `-at`) and `--show-token` with or without `=`. Without them gh masks the token (`gho_****`). gh
reads no abbreviated long flag (pflag), so `--show` is no way around it.

## Calls from elsewhere (re-audit, 2026-12-16)

Verdict: **PROMOTED** (gh 2.107.0, source read at tag `v2.107.0`). The manifest sets `proxy_allowed: true`.

The earlier KEPT verdict had three reasons. `gh api` takes any absolute URL: now closed by egress, see bar 1. `repo clone` passes `-c core.sshCommand` to git: now closed by the exec allowlist, because on a call from elsewhere `git` is never execve'd, and `repo clone`, `pr create`, `pr checkout`, `repo sync` with no repository argument and `repo fork --clone` fail at the spawn. `pr create` reads the branch config and remotes through git even with `--repo`, `--base`, `--head`, `--title` and `--body` set (`pkg/cmd/pr/create/create.go`, `NewCreateContext`), so `agent_hints` steer pull request creation to `gh api -X POST repos/OWNER/REPO/pulls`. `config get` prints the token: now blocked.

1. **Egress.** `permissions.network` is `github.com`, `api.github.com`, `uploads.github.com`, `codeload.github.com`, `*.githubusercontent.com` and `*.blob.core.windows.net` (`*.blob.core.windows.net` added 2026-12-19 so Actions logs and artifacts download; 0.3.0 adds `codeload.github.com`, GitHub's own archive host, which `*.github.com` folding sends the token to as it does `github.com`; it serves only repository archives; see Network egress). Under the wildcards an attacker controls content (`raw.`, `gist.`, `objects.`, or a storage account they own on `<account>.blob.core.windows.net`), but gh never sends them the token. `api/http_client.go:276-300` (`addAuthHeaderRoundTripper`) looks the token up by `ghauth.NormalizeHostname(host)`, which folds only `*.github.com` to `github.com`, and drops it on any cross-host redirect. gh v2.107.0 `AddAuthTokenHeader` also falls back to `cfg.HostForAPIHost(host)`, which stays closed because `api_host` is read only from the profile's own `hosts.yml` (no env var, no default), `config set` is blocked, `login_args` never writes it, a call from elsewhere has only a copy of that file, and one a call left there before 2027-01-01 is taken out at the node's first start (the last section). So `gh api https://raw.githubusercontent.com/...` and the signed Actions log and artifact links on `*.blob.core.windows.net` go out without the GitHub token (the signature in the link is the only credential), and `--hostname`/absolute URLs to any other host are denied by egress. Microsoft runs the Azure Blob Storage front ends and none hands a storage account's owner a request's `Authorization` header (see `../azure/AUDIT.md`, bar 1), so even a caller-chosen `https://<account>.blob.core.windows.net/...` URL leaks nothing. Partial-label patterns such as `productionresultssa*.blob.core.windows.net` are not supported by the allowlist, and pinning every numbered host would break each time GitHub adds one.
2. **Token printing.**
   - `config get -h github.com oauth_token` prints the active token (`pkg/cmd/config/get/get.go:56-62`): now blocked as `["config","get"]`.
   - The hidden `auth git-credential` writes `password=<token>` (`pkg/cmd/auth/gitcredential/helper.go:43-46,193`): now blocked as `["auth","git-credential"]`.
   - Already blocked: `auth token`, `auth refresh`/`switch`/`logout`/`setup-git`; `auth status` is open since 0.3.0 with `-t`/`--show-token` blocked.
   - `config list` prints only `config.Options` keys (`pkg/cmd/config/list/list.go`, `listRun`) and stays open.
   - `api --verbose` logs through httpretty with `SkipSanitize` unset (`cli/go-gh` v2.17.1 `pkg/api/http_client.go:102-112`), so `Authorization` is redacted (`henvic/httpretty` v0.2.0 `printer.go:742-743`).
3. **Escapes.**
   - `auth login` (device/browser flow) is now blocked for agents as `["auth","login"]`. The owner's `login_args` run as an owner step and are exempt (`crates/node/src/integrations.rs` `owner_step`).
   - Already blocked: extensions (install/upgrade/exec/create) and the official extension stubs `aw`, `stack` and `webhook` (`pkg/extensions/official.go:26-28`, stubs registered in `pkg/cmd/root/root.go:244-251`); `alias set`/`import`; `config set`; `copilot`; `skill install/add/update`; codespace `ssh`/`cp`/`jupyter`/`logs`/`ports`.
   - Shell aliases and extensions would need a spawn the exec allowlist refuses anyway. Browsers and `$EDITOR` are refused at exec, and `GH_PROMPT_DISABLED=1` is set.
   - cobra/pflag has no dotted-flag parsing, so `block_dotted_flags` is unchanged.
4. **Smoke argv.** `["api","user"]` with a dummy token should get HTTP 401 `Bad credentials` from `api.github.com`.
5. **New blocks for regression tests.** `blocked_subcommands`: `["auth","login"]`, `["auth","git-credential"]`, `["config","get"]` (it also refuses `config -h github.com get oauth_token`). No new flags and no network change.

Residual: `gh secret`/`variable` cannot read secret values. CI variable values and repository contents are account data within the token's scopes.

### Live Linux proxy smoke

The node's `smoke_proxied_saas_clis_through_the_real_proxy` installed the pinned release as pill installs it and ran `api user` (a dummy `oauth_token` in the profile's `hosts.yml`) as a call from elsewhere in an isolated Linux sandbox (Linux 7.0, `Net::UserNetns`: a user and network namespace of the run's own, seccomp, Landlock and the exec allowlist), with a dummy credential, through the run's real proxy. Result: exit 1, HTTP 401 `Bad credentials` from `api.github.com`. Verdict: promoted: `"proxy_allowed": true`.

### Residual

User-defined aliases an owner already stored (`gh alias`, expanded before the command is parsed) pass pill's word matcher; creating one (`alias set`, `alias import`) is blocked, so a caller can only use what the owner made, and since 2027-01-01 a call from elsewhere finds none of them (see the end). `gh api` stays open as a raw passthrough bounded by the token's own scopes and the grant's tier (`POST /user/keys` and runner registration tokens included); over `http://` the token would cross the proxy in the clear (a port-80 credential-header guard is a follow-up).

## Filters and templates from elsewhere (`runtime.non_path_flags`, 2026-12-20)

A call from elsewhere is refused any word naming a host path, and that check splits every word at `=` and `@` and reads every suffix of a single-dash word as an attached value. A jq filter or Go template is full of both, so real calls were refused: `gh api repos/OWNER/REPO/commits/SHA/check-runs --jq '.total_count as $t | "total=\($t)", (.check_runs[] | [...] | @tsv)'` (the `=` before `\($t)` read as a `\` path), `-q.conclusion//"-"`, and `-t{{range .}}{{.owner}}/{{.name}}\n{{end}}`. The manifest now names the flags whose value is an in-memory expression, never a file, and the hub and the node read their values with fewer heuristics (`proxied_escaping_word` in `crates/proto/src/integrations_exec.rs`).

Source read at tag `v2.107.0`:

- `--jq` / `-q` is defined only in `pkg/cmd/api/api.go` and `pkg/cmdutil/json_flags.go` (`AddJSONFlags`, `AddFormatFlags`): a string handed to `gojq`, evaluated in memory against the response. It never opens a file and is a boolean on no command, so it is listed for every call: `{"flag": "--jq"}`, `{"flag": "-q"}`.
- `--template` / `-t` is a Go `text/template` string on `gh api` and on the commands `AddJSONFlags` adds it to, evaluated in memory. It is **not** that everywhere: on `pr create` and `issue create`, `--template` (`-T`) names a template **file** to read from the repository, and on `auth status`, `-t` is the boolean `--show-token` (blocked). So `--template` and `-t` are listed only under `api`, `pr list`, `pr view`, `pr status`, `pr checks`, `issue list`, `issue view`, `issue status`, `run list`, `run view`, `repo list`, `repo view`, `release list`, `release view`, `search code`, `search commits`, `search issues`, `search prs` and `search repos`, each matched only when the call starts with exactly those words with no flag before them (`gh -R o/r pr list -t ...` gets the full check). `pr create`, `issue create` and `auth status` are deliberately not listed.

What the exemption still refuses (tests in `crates/proto`, `crates/hub` and `crates/node`):

- The value, or what follows any `@` in it, starting at `/`, `\`, `~`, `file:`/`fileb:`, `..`, a rooted drive or a variable that expands to a path; a `..` component or a `file:/` or `fileb:/` anywhere, any case; a `scheme://` address on the host. So `gist create -d --jq /etc/passwd` (`-d` takes `--jq` as its value and `/etc/passwd` is a file to upload), `api -F --jq=@/etc/passwd`, `api -F -qfoo=@/etc/passwd` and `api --input -q/../../etc/passwd` are refused.
- One exception to the leading `\`: off a Windows host, a jq string interpolation `\(` starting the value, what follows an `@`, or a scheme's path after `://` is no path, so `"https://\(.full_name)@\(.default_branch)"` and `"\(.name)@\(.sha)"` pass (2026-12-22: before this, both were refused as host paths). On a Windows host, where a leading `\` roots a path, the node still refuses them, and the hub refuses them before sending the call when it knows the host is Windows. `\\host\share`, `\x`, `https://\etc\passwd` and a `..` after the interpolation (`https://\(/../../etc/passwd`) are refused everywhere.
- A next word starting with `-` gets the full check, so a flag that consumes `--jq` as its own value cannot smuggle a path: `api -X --jq --input=/etc/passwd` and `api -X --jq -Fbody=@/etc/passwd` are refused.
- A cluster is never read as the flag: `-Fq=...` is `-F` with `q=...` and gets the full check.
- After a standalone `--`, every word gets the full check (`api -- --jq "total=\($t)"` is refused).
- A hub or node from before this field sends or reads no rules, and holds every word to the full check (fail closed).

`blocked_subcommands`, `blocked_flags` and the egress allowlist are unchanged. Values `=`-split by `gh` itself are only `-F key=value` / `-f key=value` fields, where only a leading `@` reads a file, and that is still refused.

## Search terms from elsewhere (`runtime.non_path_positionals`, 2026-12-24)

A search for a route such as `gh search code /tx/info --owner OWNER --limit 30 --json repository,path` was refused from another machine or a sandbox, its term read as a host path. Unlike an endpoint of `gh api`, the leading `/` can't be dropped: it is part of what is searched for. The manifest now names the five searches as subcommands whose positional words are never a path, and the hub and the node read those words with fewer heuristics (`proxied_escaping_word_with` in `crates/proto/src/integrations_exec.rs`).

Source read at tag `v2.107.0` (`pkg/cmd/search/{code,commits,issues,prs,repos}/*.go`):

- Each command hands its positional arguments whole to `opts.Query.Keywords`, sent to GitHub's search API. None opens a file.
- `value_flags` lists, for each search, every flag that takes a value (`StringVar`, `StringSliceVar`, their `P` forms, `IntVarP`, `StringEnumFlag`, `StringSliceEnumFlag`, and `AddJSONFlags`'s `--json`). Left out on purpose: the switches (`--web`/`-w`, `--archived`, `--draft`, `--locked`, `--merge`, `--merged`, `--include-prs`, `--no-assignee`, `--no-label`, `--no-milestone`, `--no-project`), whose next word is a search term and not a value, and `--jq`/`-q` and `--template`/`-t`, which `non_path_flags` already names.

What is still refused (tests in `crates/proto`, `crates/plugin`, `crates/hub` and `crates/node`):

- A path in any flag's value: `search code --owner /etc/passwd`, `--owner=/etc/passwd`.
- A leading-`/` term after a switch or a flag not listed (`search code --web /tx/info`): put the term before it, or after the listed flags. The same after a separate value that starts with `-` (`--template --input /etc/passwd`).
- A term holding a `..` component, `file:/` or `fileb:/` anywhere, or starting, itself or after an `@`, at `//`, `/\`, `\` (but for `\(` off a Windows host), `~`, a drive or a variable that expands to a path. After an `@`, a single `/` is refused too (`a@/x`).
- After a standalone `--`, a word starting with `-` that names a path; after a `--` in a flag's value place, any word that does.
- The same words under any other subcommand (`gist create /etc/passwd`), or with a flag before `search`.
- A hub or node from before this field sends or reads no rules, and holds every word to the full check (fail closed).

## Full access (0.3.0)

Owner directive: an agent reaches everything gh does, through the same gates.

- **Read-only level** (`runtime.tier_subcommands.read_only`): a Read-only grant runs only the listed reads (`auth status`,
  `status`, `pr list|view|diff|checks|status`, `issue list|view|status`, `repo list|view`, the repo's `gitignore`,
  `license`, `deploy-key` and `autolink` reads, `run list|view|watch`, `workflow list|view`, `release list|view`, `search`,
  `gist list|view`, `label list`, `project list|view|field-list|item-list`, `ruleset list|view|check`, `cache list`,
  `variable list|get`, `secret list`, `ssh-key list`, `gpg-key list`, `org list`, `codespace`/`cs list|view`,
  `attestation verify|trusted-root`, `alias list`, `config list`, `extension`/`extensions`/`ext list|search`). Before
  0.3.0 a Read-only grant ran nothing. Since 0.6.0 `gh api` is among them, as a GET alone (see
  [below](#gh-api-at-read-only-060)). Standard and Admin list nothing, so they run every call not blocked above, any
  method through `gh api` included.
- **Standard input.** `integration_exec` takes `stdin` (UTF-8, at most 512 KiB), piped to gh then closed:
  `gh api --input -`, `gh api graphql --input -`, `--body-file -`, `--notes-file -`, `gh gist create -`,
  `gh secret set` / `gh variable set` without `--body`. Only to a node that says `integration_exec_stdin`; never logged,
  kept or said in an error.
- **Endpoints from the root.** `gh api /user` and `gh api -X PATCH /repos/o/r` lose their one leading `/` on the hub before
  any check reads them (`normalize_github_api_endpoint`), as gh itself reads them. Only the first word after `api` that
  is not a flag or a flag's value, and only a plain path (`/` then a letter or digit, no `//`, `..`, `\`, `~`, `$`,
  `%`, `://` or control characters). The path check of calls from elsewhere is unchanged: `--input /etc/passwd`,
  `-F x=@/etc/passwd` and `/../etc/passwd` are still refused. `%` stays refused on purpose (no `%2e%2e`/`%2f`
  confusion): a percent-encoded endpoint such as `search/issues?q=repo%3Ao%2Fr` is written without the leading `/`.
- **Short flags with `=`.** pflag reads `-i=t` as `--include=t` and takes no next word, so a short flag whose word holds
  `=` never makes the helper skip the next word (as for long flags): `api -i=t --input /etc/passwd user` keeps
  `/etc/passwd` as written (and the path check refuses it), and `api -i=t /user` names `user`.
- **Output.** `output_kb` goes up to 1024 per stream, so `gh run view --log-failed` and a large `gh pr diff` come back
  whole.
- **What the wider scopes open at Standard** (asked for by the owner; any Standard or Admin
  grant, sandbox threads included, through `gh api` and the matching subcommands):
  - `admin:public_key`: `gh ssh-key add` / `POST /user/keys` adds an SSH key to the account, i.e. lasting push access
    outside Pill.
  - `admin:gpg_key`: `gh gpg-key add` / `POST /user/gpg_keys` adds a signing key that GitHub then shows as Verified.
  - `admin:org_hook` / `admin:repo_hook`: org and repository webhooks to any URL, an ongoing feed of private events
    out of GitHub.
  - `delete_repo`: `gh repo delete` / `DELETE /repos/OWNER/REPO`.
  - `admin:org`: org membership, teams and settings.
  - `user`: the account's profile and private email addresses.
  A Read-only grant makes none of these changes (its `gh api` is a GET alone), though a GET reads whatever the token may.
  An admin-only profile is the alternative if the
  owner wants these kept off Standard.
- **Existing profiles must reconnect.** A profile signed in before 0.3.0 keeps the old three scopes (`repo`, `read:org`,
  `gist`), and `auth refresh` stays blocked, so `project`, `codespace`, `ssh-key list`, `gpg-key list`, notifications,
  packages and the rest fail with a scope error until the owner signs that profile in to GitHub again; the new sign-in
  asks for all 17.

## Windows (added 2026-12-27)

`windows_x86_64` is [gh_2.108.0_windows_amd64.zip](https://github.com/cli/cli/releases/download/v2.108.0/gh_2.108.0_windows_amd64.zip), SHA-256 `fbf16c540c4c167fd0b55da15e52cd62ee47a36bdb54e3092583699eff301ef7`, computed over the download and equal to the one its publisher gives. The program is `bin/gh.exe`. 2.107.0's imported no Visual C++ runtime (`objdump -p`), which a clean Windows lacks; 2.108.0's was not looked at again. Pill installs it in its version's folder and runs it from there; `USERPROFILE`, `APPDATA`, `LOCALAPPDATA`, `TEMP` and `TMP` are the profile's own folders, as `HOME` is on Linux. There is no build for Windows on Arm here.

gh's keyring there is Windows Credential Manager, the signed-in person's own, which moving those folders does not move. What Known gaps says of the member's login keychain under Keyring sharing holds of it: a profile's sign-in keeps its token in its own `hosts.yml` and a run is handed that one as `GH_TOKEN`, but a profile with no token of its own runs on gh's own lookup (`ActiveToken`), which finds the person's stored sign-in.

2.107.0 was run on Windows 11 on 2026-12-27, as a standard user on a PC without the Visual C++ runtime: Pill installed it and it started. The profile's check ran `gh api user`, which asked for a sign-in; no account was signed in, so the device-code sign-in is still untried there.

## `gh api` at Read-only (0.6.0)

`gh api` sends a GET unless a flag says otherwise (`pkg/cmd/api/api.go`, the same at v2.107.0 and v2.108.0): `--method`/`-X` names the method, and
with neither, any `--field`/`-F`, `--raw-field`/`-f` or `--input` turns it into a POST. Those four, in both spellings, are
refused at Read-only (`runtime.blocked_flags`, `"tier": "read_only"`, on `api`), and so is `--header`/`-H`, so no request
names another method to the server (`X-HTTP-Method-Override`). Standard and Admin keep them all.

Checked on the pinned program with a made-up token and `--verbose`, which prints the request line:

| Call | Sent |
|---|---|
| `api user`, `api graphql` | `GET` |
| `api user --raw-field a=b`, `--field=a=b` | `POST`: refused |
| `api user -iXDELETE`, `-iX=DELETE` (a cluster) | `DELETE`: refused, a one-letter flag is found inside a cluster |
| `--METHOD`, `--raw-f` | unknown flag: gh takes no other case and no abbreviation |

- **Parameters** go in the endpoint's own query string: `gh api "repos/OWNER/REPO/pulls?state=closed"`.
- **GraphQL** needs a body, so it stays at Standard; a GET of `graphql` carries no query.
- **Clusters.** A one-letter flag with its value attached is refused when the value holds `X`, `f`, `F` or `H`
  (`-q.files`): write the value as its own word (`-q .files`).
- **Reach.** A Read-only GET reads anything the token may, private repositories, hooks and key lists included. A profile
  signed in with narrower scopes is what narrows that.

## A call from elsewhere keeps nothing in the profile (2027-01-01)

A call from another machine or a sandbox gets empty folders of its own in place of the profile's, gone with the run, `GH_CONFIG_DIR` and `XDG_DATA_HOME` among them. An alias starting with `!` in `config.yml` runs in a shell, and an extension in `$XDG_DATA_HOME/gh/extensions` is a program: left by such a call, either would run at the next `gh` on the machine itself, where nothing confines it, with the token in its environment.

The call is given a copy of `hosts.yml` alone, and the node reads the token it hands over as `GH_TOKEN` from that copy. gh never renews that token (`--no-expiring`, above), so nothing a call does to its copy is missed: the copy is never brought back. The profile's `config.yml`, aliases and extensions are not brought, and what a call from elsewhere keeps in its own folders (an answer saved by `gh api --cache`) ends with it. `gh config set` and `gh alias set` are refused to every caller (`runtime.blocked_subcommands`).

The node's first start that does this moves everything but each profile's `hosts.yml` in the profiles' folder to `integrations/set-aside/github-<id>` in its data, and never deletes that; folders with nothing in them are deleted. `hosts.yml` can name no program, but it can name a server: gh sends a host's token to the one its `api_host` names, and it is still there after signing in again. So the file is read and written anew (`0600`, a new file moved into its place) with `github.com` alone: its active `user`, each user's `oauth_token`, the host's `oauth_token` (the active user's) and `git_protocol`. `api_host`, every other host and every other key are left out. A user with no token in the file (one kept in a keychain) is left out too.

Nobody signs in again, but for a profile whose `hosts.yml` is over 64 KiB, is not laid out as gh writes it or holds no token for `github.com`, and one whose sign-in was not a plain file: a link, a hard link or a folder in the sign-in's place is never taken for it. Those are moved with the rest. Where something in the profile can't be moved, a folder in it holds more than 65,536 names or, on Windows, a name in it is one Windows refuses, the whole profile is moved; where the profile's own folder can't be (`chflags uchg` on macOS, which is first taken off the folders it is found on), all of the GitHub profiles are. The node's log says each time to sign in again. On Windows a file another program holds open is tried again for about half a second. One still held by then (a sharing or lock violation) moves nothing more: the next start tries again. Access still denied by then does not pass by itself, and moves the whole profile. It is tried again at the next start too while a sign-in copied from this machine's own `gh`, cut short, may still put a profile back as it was. Removing the profile deletes its part of it too. Set again the preferences and aliases you need, on the machine itself.
