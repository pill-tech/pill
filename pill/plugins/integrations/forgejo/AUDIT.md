# Audit: Forgejo (`dev.pill.forgejo`)

Audited 2026-12-18.

## Upstream and provenance

| | |
|---|---|
| Program | `tea`, the official command-line client of the Gitea project (Go) |
| Repository | https://gitea.com/gitea/tea |
| Pinned release | `v0.16.0`, published 2026-09-10, tag commit `9c12138d6273ba8feb6e7578833cc330c0cd6461` |
| License | `MIT` (`LICENSE`, "Copyright (c) 2016 The Gitea Authors") |
| Install | `github_release` (an https download checked against its SHA-256), from upstream's own release host `gitea.com` |

| Platform | Asset | SHA-256 |
|---|---|---|
| `darwin_arm64` | `tea-0.16.0-darwin-arm64` | `f7f70f57dac1616d17edc0d010469648222642bf3462e09c05bca26b38f3dfdb` |
| `darwin_x86_64` | `tea-0.16.0-darwin-amd64` | `792fd7866a79ebb74d6cdbc01af0d8263e1814a0354911cf1e210fbec16f5bfb` |
| `linux_x86_64` | `tea-0.16.0-linux-amd64` | `9c142c8a0b31485eea2387031c1c404f12b7141075eb4ffbd7ced49441590636` |
| `linux_arm64` | `tea-0.16.0-linux-arm64` | `0e14a036322eeb1fc55e266acafeb8490e523ed99f9232034ae74861e2339879` |

Each asset is the bare binary. Upstream publishes a `.sha256` beside each `.xz`-compressed copy, not beside the bare binaries, so each pin was checked in two links. First, each `.xz` matched its upstream sum (`darwin-arm64` `23906f912cda592aa486c0f7601374c9c623f863902d513c7485ae9b5d7af152`, `darwin-amd64` `6e2e2087a3b8d191c59fa97666e7479000f409470474e2012b54e1e2d58ab2ce`, `linux-amd64` `92e0c966c98be0c6ca4c80b1912d08ff7887c7cb55e123542fa541842d875149`, `linux-arm64` `7ebeb8783ac0d69a1cac545e5a0d8f0c7dd7d6e943e73b32dfc051ef7686a60b`). Second, each decompressed `.xz` is byte for byte the bare binary pinned above. The bare binaries are pinned because Pill unpacks archives, not single compressed files. Downloads come from `https://gitea.com/gitea/tea/releases/download/`, which redirects to Gitea's object storage. That prefix is this integration's entry in `OFFICIAL_DOWNLOADS`.

### Why tea and not forgejo-cli

Forgejo's own community CLI, `forgejo-cli` (`fj`, `Apache-2.0 OR MIT`, crates.io 0.7.0), was reviewed first and set aside:

- It takes an access token only as a command argument (`fj auth add-token <token>`) or typed at a prompt. Pill passes secrets as environment variables and never on the command line, and its runs have no terminal, so a token sign-in for an arbitrary server can't be set up. Its browser sign-in only knows about 18 named servers.
- It keeps tokens in `keys.json` under the platform data folder. On macOS that is `~/Library/Application Support/forgejo-cli/`, which ignores the XDG folders, so every profile on a Mac would share one sign-in, including the member's own.
- Its releases ship no macOS binaries.

`tea` signs in from the environment alone (`modules/context/context_login.go`). When `GITEA_INSTANCE_URL` and `GITEA_TOKEN` are both set, it builds an in-memory login called `GITEA_LOGIN_VIA_ENV`, stores nothing, turns off its server version check, and uses that login unless a call names a saved one with `--login`/`-l` (applied after the environment login, `modules/context/context.go`). tea's flag parser (urfave/cli v3.10.1) takes any flag name or alias with one dash or two, so the login flag can be spelled `--login`, `-login`, `-l` or `--l`. `--login`, `-l` and `--l` are blocked by name, and `-login` is caught by the `-l` rule (a one-letter rule matches any single-dash word holding that letter). So every call runs as the profile's own server and token. Forgejo is a fork of Gitea and keeps its `/api/v1` compatible for the repository, issue, pull request, release, label, milestone, wiki and Actions calls tea makes. So any Forgejo server works, as does any Gitea server: codeberg.org, a self-hosted forge, and so on. The entry is named Forgejo with the alias Gitea.

## Sign-in and profiles

- `auth.flow: api_key_guided`, with one field, the server's https address (`GITEA_INSTANCE_URL`, default `https://codeberg.org`), and one secret, an access token (`GITEA_TOKEN`). The token page is `{server}/user/settings/applications`. The suggested scopes are `read:repository`, `read:issue`, `read:user`, `read:organization` and `read:notification` for Read-only, and the matching `write:` scopes for Standard. `test_args` is `repos list --limit 1`: it reads `/api/v1/user/repos?limit=1&page=1` with the profile's server and token, exits 0 on valid credentials (even with no repositories) and non-zero when the server is unreachable or the token is refused. `whoami` is not used because tea v0.16.0 prints `(disabled)` and follower counts and exits 0 even when the server doesn't resolve or the token is wrong.
- `multi_profile: true`, `isolation: xdg_env`. tea reads its config from `xdg.ConfigHome/tea` (`modules/config/config.go`, `credstore.go`), and its `xdg` library honours `XDG_CONFIG_HOME` on macOS too, so each profile's config folder is its own and holds no token. One fallback reaches outside it: with no `config.yml` in that folder, tea reads a legacy `~/.tea/tea.yml` under `$HOME`, which Pill does not move. tea only consults saved logins for `--login`/`-l` or when no environment login is set, and the profile always sets one and both flags are blocked, so a member's own saved tea logins are never used.
- `permissions.network` names `codeberg.org`, the default server. A self-hosted server is whatever address the member gives.

## Runtime review

- **Telemetry and updates.** None found. The only version check (against the server's own version) is off for environment logins.
- **Credential printers.** `login` and `logins` (`add`, `list`, `edit`, `default`, `delete`, and `helper`, a git credential helper that prints the token) and `logout` are blocked. A profile is signed in by its environment, so nothing there is needed.
- **Programs it starts.** `open` (alias `o`) opens a browser and is blocked. v0.16.0 runs git through the `git` command (`modules/git/backend.go`, no Go git library), and for https it passes the token as `-c http.extraHeader=Authorization: Basic …` on git's command line (`modules/git/cli_backend.go`), where `ps` on the machine can read it. So every subcommand that runs git is blocked: `clone` (alias `C`), `pulls checkout` (`co`) and `pulls clean`, under `pulls`, `pull` and `pr`, and `pulls create --agit`, with its one-dash spelling `-agit` (`blocked_flags`). No call puts the token in an argument list.
- **Raw API.** `tea api` reaches any endpoint of the signed-in server, bounded by the token's scopes. It is Standard only.

## Triggers

Four polls through `tea`, each on the read-only list. None is a webhook, and the token stays in the environment. `--output json` prints an array of rows whose values are all text (`modules/print/table.go` `outputJSON`), empty as `[]`, with times in UTC (`formatters.go` `FormatTime`).

| Trigger | Command | Every | Known by |
|---|---|---|---|
| `notifications.new` | `tea notifications list --mine --states unread --fields id,status,updated,index,type,state,title,repository --limit 50 --output json` | 60 s | `id+updated` |
| `pulls.changed` | `tea pulls list --repo {param:repo} --state open --fields index,title,state,author-id,base,head,labels,updated,url --limit 50 --output json` | 60 s | `index`; watches `state`, `title`, `updated` |
| `issues.new` | `tea issues list --repo {param:repo} --state all --kind issues --fields index,title,state,author-id,labels,created,url --limit 50 --output json` | 60 s | `index` |
| `runs.status_changed` | `tea actions runs list --repo {param:repo} --limit 50 --output json` | 30 s | `id`; watches `status` |

- Lists come newest first, 50 being the most a server gives a page by default. An item is new when it was not among those already read, so on a list of the newest few, one taken away brings the next older one up as new. `issues.new` reads open and closed ones alike, so closing or reopening one changes nothing. `notifications.new` reads unread ones alone, since marking one read moves its `updated`; with more than 50 unread, reading one can bring an older one up.
- `pulls.changed` watches open ones: one closed or merged goes off the list (`removed`), and which of the two is not said. A removal has only `previous` (`state`, `title`, `updated`): `current` and `snapshot` are null, so a filter on either never passes one on. One on the author, a branch or a label therefore misses every close and merge; `previous.title` does not. The `ci` field is left out: it asks the server once for each pull request and prints a failed look-up among the JSON (`cmd/pulls/list.go`).
- **A repository with no run** gets `No workflow runs found` on stdout and exit 0, whatever `--output` says (`modules/print/actions_runs.go`). That is not JSON, so the poll fails until the first run, and is parked after five failures.
- **A run's status is the server's word.** tea prints `status` and never `conclusion`. Forgejo's `status` is the outcome itself (`success`, `failure`); Gitea's is `completed` either way. `duration` counts up and is not watched.

## Access levels

`capability_tiers: ["read_only", "standard"]`, enforced by `runtime.tier_subcommands`. Read-only may run only `whoami` and these subcommands, each under the aliases tea v0.16.0 accepts: `list`/`ls` of issues, pulls, releases (`r`), milestones, labels, branches, comments, notifications and organizations; `repos list` and `repos search`; `pulls review-comments` (`rc`); `wiki list`, `view` and `revisions` (`history`); and `actions runs list`, `view` (`show`, `get`) and `logs` (`log`), and `actions workflows list` and `view`. `milestones issues` is not among them: its children `add` and `remove` assign issues to a milestone, and a word-prefix allow would let them through. Read-only lists a milestone's issues with `issues list --milestones <name>` instead. tea has no single-issue view command (`tea issues <n>` is not a list), so read-only reads bodies with `issues list --fields index,title,body`. The comments alias `c` is unavailable at every level, because blocking clone's alias `C` matches it too (subcommands match case aside); `comments` works. Everything else needs Standard: creating, editing, merging, closing, deleting, `tea api`, webhooks, secrets and variables. `clone` and the other git-running commands are blocked at every level (see above). A token with only `read:` scopes keeps a Standard grant read-only at the server as well.

Calls from other machines and sandboxes are allowed by default, like every connected integration, once a project has an access grant; the owner can turn them off with the "Other machines and sandboxes" switch in Settings. A self-hosted server has no fixed hosts to confine a remote run to, so a call from elsewhere is held only by the run's own folder and programs and by what the profile's token may do on that server. Turn the switch off if that server should not be reached from other machines.

`blocked_subcommands`: `login`, `logins`, `logout`, `open`, `o`, `completion`, `clone`, `C`, and `checkout`, `co` and `clean` under `pulls`, `pull` and `pr`.

`blocked_flags`, at every level, each spelling tea's one-or-two-dash parser accepts that the runner's rules would not otherwise catch: `--login`, `-l` and `--l` (a saved login in place of the profile's; `-login` falls to `-l`; `-l` also catches `-lm`, so lists use `--limit`; `--l` also catches `--L`, so label filters use `--labels` or `-L`), and `--agit` and `-agit` (git on the command line).

create and edit with no fields open an interactive form, which fails without a terminal; the agent notes say to always pass them.
