# ComfyUI: audit

Audited 2026-12-15. Upstream checks ran in clean cloud sandboxes: command help, the command tree and routing, wheels, OSV and routing at 1.31.0, and wheels, OSV, install and a live CPU ComfyUI run at 1.32.0. Final checks are listed under [Checks](#checks).

| | |
|---|---|
| Upstream | https://github.com/Comfy-Org/comfy-cli |
| License | `GPL-3.0-only` (PyPI `License`, the wheel's `LICENSE`, and GitHub's GPL-3.0 all agree) |
| Program | `comfy` (open_source_cli, runtime `cli`), run once per call as `comfy --where=local --json <words>` |
| Pin | `uv` `comfy-cli` at exactly `1.32.0`, `no_auto_update: true`, wheels only (`--no-build`) |
| Auth | `none`: the server address (`COMFY_LOCAL_URL`), plus an optional Comfy API key (`COMFY_API_KEY`) |
| Category | `web_media_design` / `video_audio_images`, beside the Audio & Video Converter and the Image Editor |

## Why this program

The original request named `artokun/comfyui-mcp`. An earlier audit refused it: its 0.52.x line has an agent-callable runtime self-updater that ignores its opt-out variables, native install scripts and a `cloudflared` tunnel. This audit looked at Comfy-Org's own options instead:

- **`comfy-mcp` 0.12.0 (Comfy-Org, AGPL-3.0-or-later OR commercial).** It says it is "a thin wrapper over comfy-cli". It does not depend on `comfy-cli`, though: it shells out to whatever `comfy` is on `PATH` (or `COMFY_BIN`). A `uv` manifest installs one package, so pill cannot ship the pair as one pinned integration. It also exposes `install_node`, `update_comfyui`, `switch_comfyui_version` and `launch_comfyui` as MCP tools. Those run arbitrary custom-node code, git pulls and pip installs, and a manifest has no way to block a single MCP tool.
- **`https://cloud.comfy.org/mcp` (hosted).** It runs on Comfy Cloud, not on the member's own server, so it is out of this integration's scope (local and self-hosted).
- **`comfy-cli` 1.32.0 (Comfy-Org, GPL-3.0-only).** This is the official CLI that `comfy-mcp` wraps. It drives a running ComfyUI over its HTTP API and is agent-first (a JSON envelope on every call, `comfy discover`). As a `cli` manifest, every command can be allowlisted per level and every dangerous one blocked. It is the pin.

## Provenance

PyPI `comfy-cli` 1.32.0 was published 2026-12-15 and is the latest release. Its upstream tag `v1.32.0` points at commit `53d387bd3f90d0ed03992891efffc8208f962fa5` ("docs(changelog): cut 1.32.0 (#1313)"), which GitHub reports as verified. PyPI holds a Trusted Publishing attestation for the wheel: GitHub, `Comfy-Org/comfy-cli`, workflow `publish_package.yml`. pill installs it with `uv tool install --no-cache --no-build comfy-cli==1.32.0`.

The audit started on 1.31.0 (tag commit `7632bc6d`, also verified and attested), and 1.32.0 shipped while it ran. The pin moved after a review of the 25 commits in `v1.31.0...v1.32.0`. They are fixes, plus:
- 10 more path-valued options redacted from analytics;
- Windows background workers started with `CREATE_NO_WINDOW`;
- a model-download state folder;
- a new `storage` command that issues Comfy Cloud storage-daemon credentials, blocked below.

Nothing in the diff changes routing, the env switches, or how the allowed commands reach the server.

| File | SHA-256 |
|---|---|
| `comfy_cli-1.32.0-py3-none-any.whl` | `093a6010804ba997375aa61d0f06277335837c91fd960416c757b30fd88e6986` |
| `comfy_cli-1.32.0.tar.gz` | `087d0fe5032a2f6b9532c1c01c459b1c5896ab4af4ec0dfb91510a5f78798ea8` |

These are PyPI's published digests. The wheel's digest was recomputed from the downloaded file, and `uv` checks the digests on install.

The wheel is pure Python and needs Python 3.10 or newer. It has three console scripts for one entry point (`comfy`, `comfy-cli`, `comfycli` → `comfy_cli.__main__:main`); the manifest runs `comfy`. Among its dependencies are `uv`, `ruff`, `gitpython` and `cookiecutter`, which only the blocked install, node and scaffold commands use, and `comfy-sdk>=0.6.0` (unpinned), which only the blocked `generate` imports. It also depends on `mixpanel` and `posthog`, which are turned off below, and on `imageio-ffmpeg`, which ships ffmpeg for `preview`.

### Wheel check (`--no-build`)

`uv pip compile --no-build` on `comfy-cli==1.32.0` (uv 0.12.0) resolves to prebuilt wheels only, for Python 3.12 and 3.13, on every platform below:

| Platform | Result |
|---|---|
| `aarch64-apple-darwin` | ok, 54 packages |
| `x86_64-apple-darwin` | ok, 54 packages |
| `x86_64-unknown-linux-gnu` | ok, 54 packages |
| `aarch64-unknown-linux-gnu` | ok, 54 packages |
| `x86_64-pc-windows-msvc` | ok, 55 packages (adds `colorama`) |

The install pill runs (`UV_TOOL_DIR`/`UV_TOOL_BIN_DIR` in its own folder, `--no-cache --no-build`) succeeded, and `uv tool list` reported `comfy-cli v1.32.0`.

### Advisories

All 54 resolved packages (the Linux x86_64 and macOS arm64 sets, Python 3.12) were queried against OSV. Two records come back; neither applies.

**GHSA-562r-8445-54r2 (CVE-2026-22777, PYSEC-2026-1260): filed under the wrong project.**
- **What it is.** A CRLF injection in ComfyUI-Manager's `config.ini` handler, reachable over HTTP when ComfyUI runs with `--listen`. It is fixed in ComfyUI-Manager 3.39.2 and 4.0.5.
- **Why it hits comfy-cli.** OSV's PyPI record names the package `comfy-cli` but carries Manager's version ranges: `0`–`3.39.2` and `4.0.0`–`4.0.5`. comfy-cli's own versions are 1.x, so every one of them falls inside the first range.
- **Why it does not apply.** comfy-cli has no such handler. Its `manager` and `node` commands, which drive ComfyUI-Manager, are blocked here.
- **How the audit treats it.** `scripts/audit-integrations.mjs` lists the record under `NOT_AFFECTED` for exactly `dev.pill.comfyui` 1.32.0. It is still reported, as `not-affected=GHSA-562r-8445-54r2`, but never fails `--fail-on-advisory` or opens the tracking issue. Any other pinned version is checked afresh.

**GHSA-3qgw-g8j9-rcg4 (CVE-2026-140095): `semver` 3.0.4, a ReDoS in `Version.bump_build()`.**
- **Why it does not apply.** comfy-cli only calls `semver.VersionInfo.parse`, and only from the install, update and outdated code paths, which are blocked. It never calls `bump_build`.
- **Why it cannot be pinned away.** The fix is in `semver` 3.1.3, but comfy-cli requires `semver~=3.0.2` (that is, below 3.1), so a constraint cannot reach it.

The integration audit itself checks only the pinned package (`comfy-cli`), so this transitive record is recorded here, not waived. The online run reported `pinned=1.32.0 latest=1.32.0 advisories=none(OSV+GitHub) not-affected=GHSA-562r-8445-54r2`.

## Pinned to the member's server

### Routing: `--where=local`

comfy-cli sends a command either to a local ComfyUI or to Comfy Cloud. It picks the target in this order: the `--where` flag, then `COMFY_WHERE`, then `defaults.where` in a `comfy.yaml` found from the working folder upward, then `where_default` in its config file, and finally "cloud if any cloud credential is configured". A manifest override cannot set `COMFY_WHERE=local`, because overrides only take opt-out values. So `runtime.args` pins the flag itself, `--where=local`, ahead of every caller word, and `--where` is a blocked flag. The flag outranks all the other sources:

| Call (working folder holds `comfy.yaml` with `defaults.where: cloud`) | `where` | Result |
|---|---|---|
| `comfy --json system-stats` with `COMFY_CLOUD_API_KEY` set | `cloud` | Answered by Comfy Cloud (`deploy_environment: cloud`). |
| `comfy --where=local --json system-stats`, same environment | `local` | Answered by the local ComfyUI 0.49.1. |
| `comfy --where=local --json which` with `COMFY_WHERE=cloud` | local | The local workspace. |
| `comfy --json system-stats` with `COMFY_API_KEY` only (1.31.0 probe) | `cloud` (from `comfy.yaml`) | Refused: "cloud target requires credentials". The partner key is never a cloud credential. |

This matters most on macOS, where comfy-cli's config file sits under the member's own home folder (below), not the profile's. Without the pin, a member who had set `where_default` with their own comfy-cli, or a `comfy.yaml` planted in a project folder, would route agents' runs, uploads and downloads to Comfy Cloud. The pin covers routing only. The stored Comfy Cloud sign-in is a second path, through partner-node credentials, and is closed separately: see [Credentials](#credentials).

### The server: `COMFY_LOCAL_URL`

- **Where the address comes from.** The profile's one field, `server`, is read from `COMFY_LOCAL_URL`. comfy-cli resolves the address as flag > `COMFY_LOCAL_URL` > a background ComfyUI it launched > `127.0.0.1:8188`. `--host` and `--port` are blocked, so the profile's address is the only one. Without that block a caller could send `upload` (any readable file) or `run` to another host on the member's network.
- **What comfy-cli accepts.** Its parser (`local_address.parse_local_url`) takes `http://host[:port]` only and drops any path. pill's `url` field type is `https://` only, so the field is a text field with a pattern: `http://`, a host name, IPv4 or bracketed IPv6, a **required** port from 1 to 65535, and an optional trailing `/`. No user info, path or query.
- **Why the port is required and bounded.** comfy-cli drops a whole `COMFY_LOCAL_URL` whose port is outside 1–65535 (`_to_port`), with only a warning on stderr. It then falls back to the shared `config.background` or `127.0.0.1:8188`. A host with no port also takes its port from there, not 80. Either way the call would go to a server other than the one entered, so the pattern refuses `:0`, `:65536` and up, and a bare host.
- **What is left to the member.** The address is plain HTTP. For a server on another machine, `setup_note` and this audit say to use a private network such as Tailscale. On a LAN, the optional Comfy API key goes to the server in each request that carries partner nodes (in `extra_data`).

### Allowlists by level

`capability_tiers` is `read_only` and `standard`, and both are listed in `runtime.tier_subcommands`, so anything not listed is refused at both levels. That includes a bare flag before the command, deprecated aliases (`models`, `validate`) and the welcome screen.

- **Read-only** may run: `which`, `system-stats` and `discover`; `jobs ls`/`status`/`wait`/`watch`; `nodes` lookups (`categories`, `downstream`, `ls`, `path`, `search`, `show`, `types`, `upstream`, `widget-catalog`); `model list-folders`/`list-folder`/`search`/`show`; `templates ls`/`show`/`check`; and `workflow validate`/`ls-nodes`/`notes`/`print`/`slots`/`models`/`list`.
- **Standard** may run all of that, plus:
  - `run` and `run-template`;
  - `upload`, `download`, `free` and `preview`;
  - `jobs cancel`;
  - `templates fetch`/`get`/`refresh`;
  - the workflow-file editors (`add-node`, `apply`, `capture`, `clear`, `compose`, `connect`, `decompose`, `define-subgraph`, `delete-node(s)`, `disconnect`, `foreach`, `fragment`, `insert-workflow`, `reset-doc`, `set-node-field`, `set-slot`, `set-widget`, `vary`);
  - the server's saved workflows (`workflow get`/`save`/`delete`).
- **Admin** is not offered.

### Blocked at every level

These are refused whatever the level, as a second line behind the allowlists.

| Commands | Why |
|---|---|
| `install`, `update`, `launch`, `stop`, `standalone`, `dependency`, `node`, `manager` | Install, start, stop or update ComfyUI and its custom nodes. These run git, pip and uv, and custom-node code. `update cli` upgrades comfy-cli itself. |
| `cloud`, `deploy`, `storage`, `build`, `assets`, `generate`, `knowledge` | Comfy Cloud, its serverless deployments, storage-daemon credentials and asset library, and the partner-API proxy (`generate` spends credits off the member's server; `generate consent always` persists auto-confirm). |
| `set-default`, `setup`, `tracking`, `project` | Write comfy-cli's own settings, the routing default or a `comfy.yaml`. |
| `auth`, `agent`, `extension` | Store third-party tokens, widen comfy-cli's local agent sandbox, toggle custom-node frontend code. |
| `skills`, `skill` | Write agent skills into Claude Code, Cursor and `AGENTS.md`. |
| `feedback`, `agent-review` | Send free text to Comfy's analytics: `feedback` is sent even without telemetry consent (only `DO_NOT_TRACK`/`COMFY_NO_TELEMETRY` stop it). |
| `_watch`, `model _download-worker`, `templates _refresh-cache` | Hidden detached workers. Blocking them stops callers only: comfy-cli still starts `templates _refresh-cache` itself (see [Known gaps](#known-gaps)). |
| `model download`/`remove`/`upload` | Fetch models from any URL into a local install, delete them, or upload to Comfy Cloud. |
| `code-search`, `code-search-context`, `cs`, `pr-cache`, `run-cli` | A remote code-search service, PR build caches and the interactive demo. |

### Blocked flags (every run)

| Flag | Why |
|---|---|
| `--where` | Routing (above). |
| `--host`, `--port` | Another server (above). |
| `--api-key` | A key on the command line, where it shows in process lists and logs. The profile's `COMFY_API_KEY` is used instead. |
| `--notify` | Spawns a detached `comfy _watch` process that runs `osascript` or `notify-send`. |
| `--cloud-project`, `--cloud-project-none` | Comfy Cloud only. |
| `--workspace`, `--recent`, `--here` | Pick a local ComfyUI install folder, which only the blocked install and node commands use. |
| `--install-completion`, `--show-completion` | Write the member's shell startup files. |

## Telemetry and updates

| Behaviour | Switch | How it is set |
|---|---|---|
| Mixpanel and PostHog analytics (`t.comfy.org`) | `DO_NOT_TRACK`, `COMFY_NO_TELEMETRY` | pill's baseline sets `DO_NOT_TRACK=1`; `env_overrides` adds `COMFY_NO_TELEMETRY=1`. Either one is a hard opt-out (`tracking._telemetry_disabled_by_env`), which also stops `feedback`. Non-interactive runs default to no tracking anyway. |
| PyPI "newer version" check | `COMFY_NO_UPDATE_CHECK=1` | `env_overrides`. comfy-cli never upgrades itself except through `update cli`, which is blocked. |
| Node annotations fetched from `Comfy-Org/comfy-complete`'s mutable `main` | `COMFY_CLI_NO_REMOTE_REFRESH=1` | `env_overrides`: uses the bundled copy only. |
| Detached background watcher after `run` without `--wait` (polls for up to 6 h and holds credentials after the call ends) | `COMFY_NO_WATCH=1` | `env_overrides`. It stops only this watcher, not the template-cache refresher (Known gaps). |
| Comfy Cloud model-asset lookup during workflow checks | `COMFY_CLI_NO_MODEL_ASSET_LOOKUP=1` | `env_overrides`. It only runs against Comfy Cloud, which the pin rules out; this turns it off outright. |
| Node "knowledge" bundle fetched for `nodes`/`workflow` output | `COMFY_KNOWLEDGE_DISABLE=1` | `env_overrides`. Inert under the pin today; this turns it off outright. |

## Files it reads and writes

- **comfy-cli's config.** It keeps its config (`config.ini`) and job records (`jobs/`) at a fixed path under `HOME`, ignoring `XDG_CONFIG_HOME`: `~/Library/Application Support/comfy-cli` on macOS, `~/.config/comfy-cli` on Linux, `%LOCALAPPDATA%\comfy-cli` on Windows.
  - **Linux and Windows: each profile's own.** pill sets `HOME` to `<profile>/home` on both, and on Windows `USERPROFILE`, `APPDATA` and `LOCALAPPDATA` too (`WINDOWS_HOME_ENV`), which Python and comfy-cli find their folders by. So the config and job records are per profile.
  - **macOS: shared.** pill leaves `HOME` as the member's there, so profiles share `~/Library/Application Support/comfy-cli` with each other and with the member's own comfy-cli: its `config.ini` (including `where_default` and `default_project_dir`) and its local job list. It is declared in `permissions.files` for the member to approve at install. So is `%LOCALAPPDATA%\comfy-cli`, from when pill left Windows' folders as the member's: a run's own `%LOCALAPPDATA%` is now in its profile.
  - **Not shared anywhere.** The server address and the key come from each profile's environment and are never written to disk by the allowed commands. comfy-cli's secrets store (Comfy Cloud sign-in, partner-node token, `cloud set-key` key) is the profile's own on every platform, through `COMFY_SECRETS_PATH` (see [Credentials](#credentials)).
  - **Caches.** The gallery index, node annotations and `object_info` follow `XDG_CACHE_HOME`, so they stay in the profile's own folder.
  - **Called from another machine or a sandbox** (since 2027-01-02): such a call has settings, job records and caches of its own, in the profile's `elsewhere` folder, kept from one such call to the next, as its later calls ask after a job an earlier one started. No run on this machine reads them: `download <id>` fetches whatever address the job's record holds, and a record put in the profile had the next run on the machine fetch it (tested on Linux). So a job is followed from where it was started. The node's first start that does this moves what it finds in the profile, job records among it, to `integrations/set-aside/comfyui-<id>` in its data, and never deletes it; a folder with no file in it is deleted instead. The server's address and the key are the profile's own fields and stay.
- **The working folder.** Outputs go there: `download --out-dir`, `templates fetch --out`, `workflow ... --in-place`/`--out`, and `preview --out`.
- **Local files.** Any readable file can be named for `upload`, which sends it to the profile's server.
- **`comfy.yaml`.** comfy-cli reads no `.env`, but a `comfy.yaml` in the working folder or any folder above it (a comfy-cli "project") does more than set `defaults.where`, which the pin overrides:
  - `download` without `--out-dir` writes into `<project>/outputs`; with no project, into `<default_project_dir>/outputs` when comfy-cli's config (the member's own on macOS) names a `default_project_dir` whose `outputs` folder exists; else into `./outputs`;
  - `run` appends a line per run to `<project>/.comfy/runs.jsonl`.

  `project init` is blocked, so pill never creates one; one the member made is used as is. Agents should pass `--out-dir`.

## Network

| Host | When |
|---|---|
| The profile's ComfyUI server | Every call but the local workflow-file edits. |
| `raw.githubusercontent.com` | `templates`/`run-template`: the official gallery index and workflows, read from `Comfy-Org/workflow_templates` `main`. Also the detached cache refresher (Known gaps). |
| Whatever URLs a job record holds | `download <id>` fetches the output URLs saved in the job's record (`jobs/<id>.json`), not URLs it builds from the profile's server. On Linux and Windows those records are the profile's own. On macOS the jobs folder is shared (above), so `download` of an id that another profile or the member's own comfy-cli recorded fetches from that record's server, or from Comfy Cloud output URLs, unauthenticated. |

Partner nodes inside a workflow are called by the member's ComfyUI server, not by comfy-cli. comfy-cli only passes the key in `extra_data`.

## Credentials

- **The key.** `COMFY_API_KEY` is optional. comfy-cli reads it as the partner-node key only (`credentials._PURPOSES["partner"]`), never as a Comfy Cloud credential. Cloud routing needs `COMFY_CLOUD_API_KEY`, `COMFY_CLOUD_AUTH_TOKEN` or a stored sign-in, and none of the allowed commands write one.
- **Spending.** A workflow with partner nodes is refused unless the caller passes `--allow-spend` (`spend_consent_required`; non-interactive runs never prompt). That flag is allowed on the Standard level and named in `safety_notes`. `generate`'s persisted auto-confirm is unreachable, because `generate` is blocked.
- **No borrowed sign-in: `COMFY_SECRETS_PATH`.** For a local run with partner nodes, comfy-cli takes the first credential it finds (`credentials.resolve_partner_credential`): `COMFY_API_KEY` from the environment; else the stored Comfy Cloud OAuth session, refreshed or swapped for a partner-node token through Comfy's API; else the stored `cloud set-key` key. That store is `COMFY_SECRETS_PATH`, else `<config folder>/secrets.json` (`auth/store.py::secrets_path`).
  - **The gap this closes.** On macOS the config folder is the member's own. Without an override, a `run --allow-spend` from a profile with no key would spend with, and send to the server, the member's own Comfy Cloud sign-in or key, which pill never held. `--where=local` does not stop this: it governs routing, not partner credentials.
  - **The fix.** `profiles.extra_dir_envs` sets `COMFY_SECRETS_PATH` to `<profile>/comfy-cli/secrets.json` on every platform. The node makes that path as an empty `0700` folder. comfy-cli 1.32.0's `_read_all` returns an empty store on any `OSError`, and reading a folder raises one (`IsADirectoryError` on Linux and macOS, `PermissionError` on Windows). Every lookup (session, partner-node token, stored key) comes back empty, and nothing can be written there either: `os.replace` onto a folder fails, and no allowed command writes the store.
  - **Live proof.** See [Live check: `COMFY_SECRETS_PATH`](#live-check-comfy_secrets_path). With the member's store planted, a profile run without a key is refused (`partner_node_requires_credential`) and sends nothing; with the profile's `COMFY_API_KEY`, that key is what reaches the server.

## Live run

In a clean cloud sandbox, ComfyUI v0.49.1 ran on CPU (`main.py --cpu --listen 127.0.0.1 --port 8189`, torch 2.15.0+cpu). Each call ran as the runner makes it:
- **Environment.** `env -i`, with the profile's XDG folders, pill's telemetry baseline, the four `env_overrides`, and `COMFY_LOCAL_URL=http://127.0.0.1:8189` (not ComfyUI's default port, so the field is what reached the server).
- **Argv and folder.** `comfy --where=local --json <words>`, run from a working folder holding the planted `comfy.yaml`.

| Call | Level | Result |
|---|---|---|
| `system-stats` (`auth.test_args`) | read_only | `ok`, `where: local`, ComfyUI 0.49.1, exit 0. With `COMFY_LOCAL_URL=http://127.0.0.1:9`: `server_not_running`, exit 1. |
| `nodes search invert --limit 3` | read_only | `ImageInvert`, `InvertMask` |
| `workflow validate --workflow demo.json` | read_only | `valid: true`, `spends_credits: false` |
| `model list-folders` | read_only | 27 folders from `http://127.0.0.1:8189/models` |
| `upload red.png` | standard | Uploaded to the server's `input` folder. |
| `run --workflow demo.json --wait` | standard | `completed` in 0.5 s. The workflow is `EmptyImage → ImageInvert → SaveImage`, comfy-cli's own no-model demo. |
| `jobs status <id>`, `jobs ls --limit 3` | read_only | Both report the job as `completed`. |
| `download <id> --out-dir out` | standard | `out/aaaea899_000.png`, 2274 bytes |
| `free` | standard | `unload_models: true` requested |
| `templates ls --type video --limit 2` | read_only | 842 templates in the gallery, 304 of them video |

Afterwards no `comfy _watch` or download worker was running, so `COMFY_NO_WATCH=1` held for the run watcher. The run started with an empty template cache, so it never reached the stale-cache refresher, which `COMFY_NO_WATCH` does not cover (Known gaps). This run used neither the Linux `HOME` move nor the macOS sandbox, so comfy-cli wrote:
- **Under the profile's `XDG_CACHE_HOME`:** the gallery index, the parsed node annotations and `object_info`.
- **At its fixed config path:** the job record (`~/.config/comfy-cli/jobs/<id>.json`).

## Live check: `COMFY_SECRETS_PATH`

Run in a clean cloud sandbox (Linux x86_64, uv 0.12.0, `comfy-cli` 1.32.0 installed as pill installs it, `auth/store.py` SHA-256 `1593a5f2eb6d15c2cff154f076c316ec7fcc514d418e147a40d02c20ff19ac03`).
- **The member's state.** `HOME` is left as the member's, as on macOS. `<config folder>/secrets.json` is planted with a live Comfy Cloud OAuth session (`HOST_OAUTH_SENTINEL`) and a `cloud set-key` key (`HOST_SETKEY_SENTINEL`).
- **The profile.** Its own XDG folders, plus `<profile>/comfy-cli/secrets.json` made as an empty `0700` folder, as the node makes `extra_dir_envs` folders.
- **The server.** A stub ComfyUI whose `object_info` marks one node `api_node: true`, and which logs every request. `HTTPS_PROXY` points at a listener that logs any outbound attempt.
- **Each call.** `env -i`, telemetry baseline, all six `env_overrides`, `comfy --where=local --json <words>`.

| Case | Result |
|---|---|
| Control, no `COMFY_SECRETS_PATH`, no key: `run --workflow paid.json --allow-spend` | Submitted with `extra_data.auth_token_comfy_org = HOST_OAUTH_SENTINEL`. With the session removed: `api_key_comfy_org = HOST_SETKEY_SENTINEL`. This is the gap. |
| The store on the folder (`_read_all`, `get_cloud_session`, `list_records`, `get_partner_node_token`, `resolve_partner_credential`) | `read_text` raises `IsADirectoryError` (an `OSError`). The store reads as empty, and every credential lookup returns `None`, with no crash. |
| Fix, no key: `run ... --allow-spend`, with and without `--wait` | Exit 1, `partner_node_requires_credential`. No `POST /prompt`. Neither sentinel appears in any request, and there are no outbound attempts. |
| Fix, profile `COMFY_API_KEY=PROFILE_KEY_SENTINEL`: `run ... --allow-spend` | `ok`, `extra_data.api_key_comfy_org = PROFILE_KEY_SENTINEL`. |
| Fix: `system-stats`, `jobs ls --limit 3`, `workflow validate` | All `ok`, no tracebacks. |
| Afterwards | The member's `secrets.json` is byte-identical. The profile's `secrets.json` is still an empty folder (beside it, comfy-cli's empty `secrets.json.lock`). |

On macOS 27.0.1 (Python 3, stdlib only), `Path.read_text` on a folder also raises `IsADirectoryError`. On Windows it raises `PermissionError`, which is also an `OSError`.

## Triggers

One poll every 10 s, on the read-only list: `jobs.status_changed`, `comfy --where=local --json jobs ls --limit 100` (the first two flags are the pinned `runtime.args`). It reads the profile's own server, never Comfy Cloud, and is no webhook. Jobs are known by `prompt_id`, in `data.jobs` of comfy-cli's envelope, and `status` is watched: `pending`, `running`, `completed` or `error`. Run on the pinned program against a local stand-in for the vendor's API (2026-12-25, Linux x86_64, no account): the words below were taken, and the fields named here were in what it printed.

- **A server that does not answer reads as an empty list.** `jobs ls` then exits 0 with the jobs comfy-cli itself keeps on disk, often none (`command/jobs.py`, `ls_cmd`; seen with nothing on the port). Each job it had listed is `removed`, and `added` again once the server is back. So a network drop, or a server too busy to answer, can pass on up to 100 jobs that finished long ago, each `added` with `current.status` `completed`.
- **Filter on `change` = `changed`**, never on `current.status` alone, which lets those through; the two together tell how a job ended. The cost: a job that starts and ends between two polls (10 s) is only ever `added`, so this filter misses it.
- **A restart forgets.** ComfyUI keeps its history in memory, so its jobs are `removed` then too.
- **Older ones drop off.** As new ones come the oldest leave the list, each a `removed` event with only `previous`. One that changes after it left is not seen.
- **Jobs started in ComfyUI's own web page can be missed as they end.** `jobs ls` lists jobs not yet ended first, then ended ones by the date comfy-cli kept for them (`_merge_jobs`). A job from the web page has no date, so once it ends it sorts below every dated one. With 100 or more jobs above it, it is cut from the list and comes as `removed`, never as `completed`.
- On macOS the jobs folder is shared (above), so jobs of the member's own comfy-cli may be listed with these.

## Checks

- `cargo clippy --locked -p pill-plugin --all-targets -- -D warnings`: clean.
- `cargo test --locked -p pill-plugin`: every suite passes, including `comfyui_integration` (9 tests, among them the `COMFY_SECRETS_PATH` pin and the 1–65535 port rule), `integration_manifest`, `schema_validation` and `a3b_runner` (which compares the hub's tier and flag rules with the runner's for every shipped manifest).
- `node pill/scripts/audit-integrations.mjs`:
  - `--offline --require-icons`: every integration valid. `--offline` also checks each `NOT_AFFECTED` rule against the pinned version and this file.
  - `--self-test`: passes, including the `NOT_AFFECTED` checks and the ComfyUI policy (blocked commands, read-only templates, `COMFY_SECRETS_PATH`).
  - Online `--only comfyui --fail-on-advisory`: pinned = latest (1.32.0), no advisories, `not-affected=GHSA-562r-8445-54r2`, exit 0.

## Known gaps

- **One failed test leaves the profile signed in, by design.** With the server down, `system-stats` says `Connection refused`, which Pill reads as an outage that may pass by itself, for a keyless tool as for any other. The test says it failed and the profile keeps it as its last error, but its state stays `ok` until a second failure in a row (another test, or the next background check, about every 15 minutes) makes it `unreachable`. Both states let agents call it. Held by `a_members_own_server_that_is_closed_is_a_passing_outage` (`pill-hub`) and `transient_failures_are_counted_before_a_profile_is_unreachable` (`pill-record`).
- **Shared state on macOS.** There, comfy-cli's config and job records sit at a fixed path under the member's home folder, shared by profiles and with the member's own comfy-cli (Files above; declared in `permissions.files`). On Linux and Windows they are each profile's own. A member's own `comfy set-default --where cloud` stored there is ignored under the pin. A Comfy Cloud sign-in or `cloud set-key` key stored there is never read, because `COMFY_SECRETS_PATH` points at the profile's own folder (Credentials). `download <id>` can still fetch the output URLs of a job another profile or the member recorded (Network).
- **A detached template-cache refresher.** When the profile's gallery cache is more than 24 h old, `templates ls` (read_only), `templates get` and `run-template` answer from the stale copy and start `python -P -m comfy_cli templates _refresh-cache` detached (`start_new_session=True` on POSIX, breakaway flags on Windows), so it can outlive the call and pill's process group.
  - **What it does.** It inherits the profile's environment, including `COMFY_API_KEY`, with telemetry forced off. It makes one fetch of the gallery index from `raw.githubusercontent.com`, with a 15 s timeout, and rewrites the profile's cache. It is debounced: at most one in flight.
  - **Why it is not switched off.** comfy-cli 1.32.0 has no variable for it. `COMFY_NO_WATCH` stops only the run watcher, and blocking `templates _refresh-cache` stops only callers.
  - **What agents should do.** `agent_hints` says to pass `--refresh`, which fetches in the call itself and starts nothing. An upstream opt-out would close it.
- **Proxied and sandboxed runs on a macOS host fail.** Runs from another machine or a cloud sandbox are allowed by default, like every connected integration (the owner can turn them off with the "Other machines and sandboxes" switch in Settings), but on a macOS host they fail.
  - **Why they fail.** When it is on, such runs go through Seatbelt with the person's home folder denied. comfy-cli builds `ConfigManager()` at import, which calls `os.makedirs(~/Library/Application Support/comfy-cli/tmp, exist_ok=True)`. Under that rule it raises `FileExistsError` (folder present, its stat denied) or `PermissionError` (folder absent), so every command fails before it starts.
  - **Why setup looks fine.** The setup test runs unconfined as an owner step, so it still passes.
  - **Scope.** Linux hosts are unaffected. A fix needs a platform change (declared host paths in the Seatbelt profile) or an upstream config-folder variable, so it is out of this catalog entry's scope.
- **Mutable templates.** Templates come from the `main` branch of `Comfy-Org/workflow_templates`, with no pinned tag or digest. A template is data: it runs only the nodes the member's server already has. Partner nodes still need `--allow-spend`.
- **Plain HTTP.** comfy-cli speaks `http://` only. For a server on another machine, use a private network.
- **Long runs and the call timeout.** A `run --wait` of a long video workflow can outlive the runner's default 120 s call timeout. `agent_hints` shows the other way: submit without `--wait`, then `jobs wait <id> --timeout 100` until the job finishes.
- **`discover` lists every command.** That includes the blocked ones, which pill refuses with a blocked-command error.

## Per-run working folder (2026-12-20)

Every run, local, owner-step or proxied, starts in a fresh, empty working folder of its own (`<data>/integrations/runs/<id>`), removed when the run ends.

Checked on the pinned 1.32.0: `comfy download` without `--out-dir` writes to the governing project's `outputs/`, else the `default_project_dir` config key's, else `./outputs`, which is the run's own folder. The examples and safety note pass an absolute `--out-dir`.
