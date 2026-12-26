# CircleCI: audit

`dev.pill.circleci` · package `0.2.0` · audited 2026-12-18, triggers 2026-12-25.

| | |
|---|---|
| Upstream | https://github.com/CircleCI-Public/circleci-cli (CircleCI's own, Go) |
| License | `MIT` |
| Program | `circleci` |
| Pinned | `1.23.0` via `github_release` (release `v1.23.0`, 2026-12-08) |
| Catalog | `software_cloud` / `code` · tier `open_source_cli` |
| Sign-in | `api_key_guided`: a personal API token in `CIRCLE_TOKEN`; checked with `circleci auth me --json` |
| Runs | `any_node` on macos, linux |

## Why the CLI, not an MCP server

Three ways in were checked on 2026-12-18:

- **`@circleci/mcp-server-circleci` 0.21.0** (npm, Apache-2.0): prints "This
  self-hosted MCP server is deprecated and no longer maintained" on start. Its 13
  tools carry no `readOnlyHint`, so a Read-only grant would see none of them.
- **`circleci mcp start`** (this CLI's own MCP server): 193 tools, none with
  `readOnlyHint`. Same problem.
- **The hosted server** `https://mcp.circleci.com/v1/mcp`: OAuth with dynamic
  registration, metadata as documented; tools are only listed after sign-in.

The CLI itself is open source, pinned, and can be held to read-only commands by
name, so it is the way in.

## Provenance

GitHub release `v1.23.0` of `CircleCI-Public/circleci-cli`. Each archive holds
`circleci` at its root, `LICENSE` and shell completions.

Every SHA-256 was computed from a fresh download and matches both the release's
`circleci-cli_1.23.0_checksums.txt` and the digest GitHub shows for the asset.

| Platform | File | SHA-256 | Upstream sums | GitHub digest |
|---|---|---|---|---|
| `darwin_arm64` | `circleci-cli_1.23.0_darwin_arm64.tar.gz` | `95e95be15af095b13e77479ca03f75189ae1172bcd697518706c90c9c0072910` | match | match |
| `darwin_x86_64` | `circleci-cli_1.23.0_darwin_amd64.tar.gz` | `e35ba83af158967bf5e8108b7b7c5dcb9f5543355de80a67cadc7a6c7ad81f2c` | match | match |
| `linux_x86_64` | `circleci-cli_1.23.0_linux_amd64.tar.gz` | `263a30dec51382018aec019ea0a67a0cb5b6bc263a4a9589a4422461ccdd6e99` | match | match |
| `linux_arm64` | `circleci-cli_1.23.0_linux_arm64.tar.gz` | `bf4cd727aab36dc0c244c4f7327a9d0f965290f19102596d78a9019cead6c1d5` | match | match |

## Run on Linux x86_64 (2026-12-18)

- `circleci version` printed `circleci 1.23.0 (0acdbe2d3fdb)`. Every Read-only
  command below exists in this version (`<command> --help` exits 0).
- Run with only the profile's folders, pill's baseline and this manifest's
  `env_overrides`, `circleci setting list --json` reports `"telemetry": false` and
  `"update_check": false`, and `circleci help environment` documents
  `CIRCLE_NO_TELEMETRY`, `NO_ANALYTICS` and `DO_NOT_TRACK` ("set to any value to
  disable telemetry") and `CIRCLE_NO_UPDATE_CHECK`.

## Read-only

`runtime.tier_subcommands.read_only` holds a Read-only grant to: `version`,
`auth me`, `my runs`; `run list`, `get`, `watch`, `artifacts`; `job get`, `output`,
`artifact`, `resource-usage`; `artifact`; `workflow list`, `get`; `pipeline list`;
`project list`, `get`; `testresult list`, `get`, `flaky`; `org list`, `get`;
`context list`, `get`; `envvar list`; `deploy list`, `settings`; `config validate`,
`process`, `pack`.

A personal API token can do what its account can, so the command list is what
holds Read-only. Standard and Admin add `run trigger`, `approve`, `cancel`,
`workflow rerun`, `cancel`, `envvar set`, `context` changes, `deploy rollback` and
the rest.

## Telemetry and updates

- The CLI collects telemetry by default. CircleCI documents three switches that
  turn it off for a run: `CIRCLE_NO_TELEMETRY=1`, `DO_NOT_TRACK=1` and
  `NO_ANALYTICS=1`. Pill's baseline sets `DO_NOT_TRACK=1`; `env_overrides` adds
  the other two.
- `CIRCLE_NO_UPDATE_CHECK=1` turns off the check for newer CLI and extension
  releases. `no_auto_update` is `true`.
- `CIRCLE_SPINNER_DISABLED=1` keeps output plain.

## Blocked subcommands

- `auth login`, `auth logout`, `auth signup`: the token comes from `CIRCLE_TOKEN`.
- `setting`: would store a token, a host or turn telemetry and update checks back on.
- `env`: `env subst` expands variables such as `${CIRCLE_TOKEN}` into its output.
- `mcp`: `mcp stream` serves MCP over HTTP (a listener), and `mcp claude`,
  `cursor`, `vscode` edit other apps' config files.
- `extension`, `testsuite`: extensions are separate programs the CLI downloads and
  runs.
- `completion`: writes into the node user's shell profile.
- `onboard`, `runner init`: interactive set-up flows. `feedback`: sends a message to
  CircleCI. `help agents`: installs CircleCI's skills into AI agents' folders.
- `run open`, `job open`, `workflow open`, `project open`, `context open`,
  `deploy open`, `runner open`: open a browser on the node.

## Blocked flags

Global, at every level:

- `--jq`: its filters run with the process environment in reach (`$ENV`, `env`), so
  `--jq '$ENV.CIRCLE_TOKEN|explode'` would print the kept token as numbers, past
  any output scrubber. Agents use `--json` and read the JSON themselves. The CLI's
  flag parser takes no abbreviations, and the name is refused in any case and as
  `--jq=...`.
- `--config` and `-c`: a call can never point the CLI at another config file
  holding another token or host.

At Read-only only: `-o` and `--output`, which only the artifact commands (`artifact`,
`job artifact`, `run artifacts`) take, to download files into a folder. A Read-only
call lists artifacts and their addresses but writes no file; Standard and Admin may
download.

## Webhooks and listeners

None. `mcp stream`, the one listener, is blocked with `mcp`.

## Triggers

One poll every 30 s, on the read-only list: `runs.status_changed`, `circleci run list --project {param:project} --branch {param:branch} --limit 50 --json`. Runs are known by `id`; `phase`, `outcome` and `current_outcome` are watched. Run on the pinned program against a local stand-in for the vendor's API (2026-12-25, Linux x86_64, no account): the words below were taken, and the fields named here were in what it printed.

- **There is no `status`.** The JSON says where a run stands (`phase`), how it ended (`outcome`, absent before then) and how it is going so far (`current_outcome`, `failed` as soon as a job has failed) (`internal/cmd/run/list.go`).
- **It reads by a `POST`.** The search is `POST /api/v3/runs/search`, which changes nothing. A poll is up to four requests: the project, then pages of 20.
- **`--project` is needed**: without it the CLI reads the git remote of its folder, and a run's folder is empty.
- **Older ones drop off.** As new ones come the oldest leave the list, each a `removed` event with only `previous`. Filter on `change` to pass those over. One that changes after it left is not seen.
- **Run as Pill runs a trigger.** A trigger always runs in the node's own sandbox, which reaches only the hosts named here and starts only the program's own files. Run so on Linux x86_64 with a made-up sign-in (2026-12-26), it started and CircleCI refused the token. Not run on a Mac.

## Profiles

Each profile has its own XDG folders, so the CLI's `circleci/config.yml` (which
holds a per-install `device_id`) is the profile's own.

## Advisories

On 2026-12-18: GitHub security advisories for `CircleCI-Public/circleci-cli`, none;
OSV for `Go:github.com/CircleCI-Public/circleci-cli@1.23.0`, none.
