# BioMCP — integration audit

Audit record for the built-in `dev.pill.biomcp` manifest ([pill-plugin.json](pill-plugin.json)), pill.dev Integrations, Biology & Bioinformatics domain. First audited 2026-12-14 at `0.9.3`; read again from the start 2026-12-31 at `1.0.4`, since 1.0 is a new program: a new workspace of crates, a new command line and a new HTTP client.

## Upstream

|  |  |
|---|---|
| Repository | https://github.com/genomoncology/biomcp |
| License (SPDX) | `MIT` (`Cargo.toml` `license = "MIT"`, `LICENSE`) |
| Program | `biomcp` (Rust, workspace `crates/biomcp*`) |
| Pinned version | `1.0.4` (upstream release `v1.0.4`, 2026-12-30) |
| Why this version | Newest release on 2026-12-31. The pinned Linux build prints `biomcp 1.0.4`, commit `c70f41edbd287e17e9805edc0f2f7ebdf13e74b0`. |

## Provenance and checksums

Strategy `github_release`: Pill downloads the platform's file over HTTPS and refuses it unless its SHA-256 matches.

| Platform | Artifact | SHA-256 |
|---|---|---|
| darwin_arm64 | [biomcp-darwin-arm64.tar.gz](https://github.com/genomoncology/biomcp/releases/download/v1.0.4/biomcp-darwin-arm64.tar.gz) | `b05f02cb965d60d3026a945c140d7ac314b10f552bde4f6e33bb54d370a4fca1` |
| darwin_x86_64 | [biomcp-darwin-x86_64.tar.gz](https://github.com/genomoncology/biomcp/releases/download/v1.0.4/biomcp-darwin-x86_64.tar.gz) | `030380d8c07b687a7111516a8b7f9856c52b55d52a2afcd0af8cecc26ccb9d2e` |
| linux_x86_64 | [biomcp-linux-x86_64.tar.gz](https://github.com/genomoncology/biomcp/releases/download/v1.0.4/biomcp-linux-x86_64.tar.gz) | `7323354d60c759fe596196b7bab387c6533f4ddb478a2adf3f65a423cbdba710` |
| linux_arm64 | [biomcp-linux-arm64.tar.gz](https://github.com/genomoncology/biomcp/releases/download/v1.0.4/biomcp-linux-arm64.tar.gz) | `e866207d605c829f7173c45b198156de31836315715db4111f58950c23d5a70e` |
| windows_x86_64 | [biomcp-windows-x86_64.zip](https://github.com/genomoncology/biomcp/releases/download/v1.0.4/biomcp-windows-x86_64.zip) | `7e0991c4822735a266ece86e4aebdee65ff20bd3741fb08af781902356a4fdc3` |

- **Recomputed, not copied:** all five archives were downloaded in a cloud sandbox and summed with `sha256sum`. Each matches the `.sha256` file upstream publishes beside it and GitHub's own asset digest.
- **What is inside changed.** Each archive now holds the program (`biomcp`, or `biomcp.exe` on Windows) with `LICENSE` and `THIRD-PARTY-NOTICES.txt` at its root; at `0.9.3` it held the program alone. So the manifest names the program: `asset_pattern` `biomcp`, and `asset_patterns.windows_x86_64` `biomcp.exe`.
- The release also carries `.mcpb` bundles and `biomcp-plugin.zip`, for MCP clients. None is used.

## Runtime

- argv: `biomcp <caller arguments>`, no shell, `execution_locality: any_node`, `os_support`: macos, linux, windows. `mode: cli`, tier `open_source_cli`. `env_overrides`: none.
- `blocked_subcommands` (every top-level command of the pinned build was listed with its `help`):
  - `serve`: the MCP server, over stdio, or a Streamable HTTP listener at `/mcp` with `--http [ADDR]`, which signs nobody in ("neither authenticates callers").
  - `run`: the retired Python client's name for `serve`. No help page lists it (`crates/biomcp/src/legacy.rs`): `run` alone starts the stdio server.
  - `key`: sets, removes, lists and checks source API keys in the profile's `config.json`. No key is set here (see Sign-in).
  - `skill install`: writes guidance into another agent's folder. `skill`, `skill list`, `skill render` and `skill status` only print or read, and stay allowed.
- The blocks hold by exact word. The program takes no abbreviation, other case or other order for a command: `serv`, `Serve`, `install skill`, `set key` and `skills install` were each run on the pinned build and answered `usage.unknown_command`. A flag first (`--format json skill install DIR`) does run, and Pill's check reads past it.
- `blocked_flags`:
  - `--config` (any command): names another configuration file, which may set a `proxy`, a `ca_bundle` and `keys` (`crates/biomcp/src/config.rs`).
  - `--record`, `--replay`, `--observe` and `--case-cache` (any command): upstream's own testing options, which no help page lists (`crates/biomcp/src/grammar/process_arguments.rs`). `--record DIR` and `--observe FILE` write the source traffic to a path the caller names, `--case-cache DIR` makes a folder and a database there, and `--replay` answers from local files as if from the source. The pinned build refuses `--rec`, `--recor`, `--obs`, `--Record` and `--RECORD`. `--record-type`, a filter of posted trial results, is another option and runs.
  - `--save`, at Read-only: writes an article PDF, a supplement or a trial document to a path the caller names. The pinned build refuses `--sav`, `--out`, `--output` and `-o`.
- Gone since `0.9.3`, so no longer blocked: `mcp`, `serve-http`, `update` and `uninstall` are unknown commands, and 1.0 has no self-update at all.
- Left allowed: `search`, `get`, the entity commands, `sync` (whole datasets into the profile's own cache), `store clean`, `saved` and `--save-as` (named searches, lists and notes in the profile's own data folder), `health`, `source`, `schema`, `version`, `help` and `mcp-config` (prints a client's configuration).
- **Called from another machine or a sandbox** (since 2027-01-02): on macOS and Linux such a call keeps its cache folder alone from one call to the next (the datasets `sync` downloads), and no run on this machine reads it. On Windows it keeps nothing: BioMCP takes its cache from `%LOCALAPPDATA%` alone there, a folder of the run's own, and no variable of its own names another, so each such call downloads again what it needs. Its settings, saved searches, lists and notes are in folders of the run's own, empty and gone with it, so it finds none saved on the machine and keeps none. BioMCP sends its requests, keys among them, through a proxy its `config.json` names: one put there was used by the next run (tested on Linux). The node's first start that does this moves what it finds in the profile, all but that `cache` folder, to `integrations/set-aside/biomcp-<id>` in its data, and never deletes it; a folder with no file in it is deleted instead. Save again the searches, lists and notes you need.
- One hidden first word, `__pdf-read`, is the program starting itself to read a PDF under limits. It reads standard input alone, and a call from elsewhere may run it: it is the program's own binary.

## What 1.0 breaks for a caller

From the release notes and upstream's `docs/upgrade.md`. `quick_examples` and `safety_notes` were rewritten for it, and each example was run on the pinned build.

- **JSON is the default output**, in new envelopes (`status`, `result`, `problems`, `next`). `--format md` prints Markdown. `-j`/`--json` and `--no-cache` are gone (`--format json`, `--fresh`).
- **Gone:** `discover`, `search all`, `batch`, `enrich`, `list`, `cache`, `chart`, local `study` analysis, and the `ema|who|cvx|ddinter|gtr|gencc|who-ivd sync` spellings (now `sync <bundle>`; CVX is dropped).
- **Changed selectors:** `search trial -c` is `--condition`, `search article -g` is `--gene`, and a gene and protein change is found with `search variant --gene BRAF --protein V600E` before `get variant ID`.
- **Drugs@FDA:** search rows and approvals link to FDA's application overview (`identity.url`, `header.url`), new in 1.0.4.
- **MCP:** `serve` now lists two compact tools, and HTTP moved to `serve --http` at `/mcp`. Neither reaches Pill, which runs the CLI alone.

## Telemetry, self-updates and listeners

- No telemetry, analytics or crash-reporting client: `telemetry`, `posthog`, `sentry` and `analytics` match nothing in the workspace's Rust source. Nothing checks for a newer release.
- Listeners: `serve --http` alone (blocked).
- No webhook or tunnel is declared, and no TLS-weakening variable is set.
- Advisories: the repository has published no GitHub security advisory (2026-12-31).

## Network

- `permissions.network` holds the origin of every source declaration (`base:` and `Destinations::Additional` in `crates/biomcp-adapters/src`, tests left out): 58 hosts. `crates/biomcp-fetch/src/hosts.rs` refuses a request to any other origin before it is sent, and no redirect is followed on its own.
- Left out, because each answers only with a key and none is set: `www.oncokb.org`, `clinicaltrialsapi.cancer.gov` (NCI) and `gdmscience.googleapis.com` (AlphaGenome).
- New hosts of note: `github.com` and `release-assets.githubusercontent.com` (the Human Phenotype Ontology's releases), `api.github.com` (cBioPortal's public data files), `storage.googleapis.com` (HGNC and gnomAD releases), `web.archive.org` and `wayback.archive-it.org` (FDA pages kept there). String-db is pinned upstream to `version-12-5.string-db.org`.
- 24 hosts of `0.9.3` left with their sources (KEGG, GTEx, DGIdb, Figshare, PharmacoDB, g:Profiler and others).
- **One command reaches past the list.** `article pdf` downloads from the publisher's own address. It checks that the address is public, and refuses to run at all behind a proxy, so a call from elsewhere cannot use it. It is named in `safety_notes`.

## Sign-in and profiles

- `auth.flow: none`. Run with no key set, `get gene`, `search trial`, `search article`, `search variant`, `search drug`, `search disease` and `search study` all answered `complete`, and `health` ran.
- Optional keys are read from `NCBI_API_KEY`, `S2_API_KEY`, `OPENFDA_API_KEY`, `ONCOKB_TOKEN`, `NCI_API_KEY`, `ALPHAGENOME_API_KEY` and `ORCID_ACCESS_TOKEN`. Pill passes none, and the base-URL overrides of `0.9.3` are gone.
- Profiles: `xdg_env`, `multi_profile: false`. Its folders are `$XDG_CONFIG_HOME/biomcp`, `$XDG_CACHE_HOME/biomcp` and `$XDG_DATA_HOME/biomcp` on macOS as on Linux (`crates/biomcp/src/paths.rs`), so on a Mac it now stays in the profile's own folders too. On Windows it uses `%APPDATA%` and `%LOCALAPPDATA%` alone, which Pill points into the run's own home: the profile's for a run on this machine, and one gone with the run for a call from elsewhere. The reply cache is capped at 2 GiB.

## Calls from elsewhere

At `0.9.3` every HTTP client was built with `.no_proxy()`, so a call from another machine never reached its run's proxy and failed. **1.0 fixes that**: it reads `https_proxy`, `http_proxy` and `no_proxy`, in either case (`crates/biomcp/src/config.rs`, `network`).

- Traced on Linux x86_64 with those variables pointed at a logging CONNECT proxy: nine calls, `health` among them, all exited 0, and the proxy saw a CONNECT for each source they asked.
- The node's `smoke_proxied_saas_clis_through_the_real_proxy` installed the pinned release as pill installs it (it answered `1.0.4`) and ran `get gene BRAF` as a call from elsewhere in an isolated Linux sandbox (Linux 7.0, `Net::UserNetns`: a user and network namespace of the run's own, seccomp, Landlock and the exec allowlist), through the run's real proxy, with no credential. Result: exit 0, `"status":"complete"`, in 4.5 s.
- It is not opted in by its manifest (`proxy_allowed` stays out): the smoke under macOS's confinement has not been run. Like every integration it can be called from elsewhere anyway, unless the owner turns that off for the connection.

A call from elsewhere runs on the machine that keeps the connection, in a scratch folder of its own, with network access to the hosts listed above alone. There is no credential to print or send: `auth.flow` is `none`.

## Validation

- `audit-integrations.mjs --offline --require-icons --only biomcp,firebase,hostinger` and `gen-integrations-roster.mjs --check`.
- `cargo test --locked -p pill-plugin`: `biomcp_1_0_serves_nothing_keeps_no_key_and_names_its_program` (`crates/plugin/tests/builtin_blocked_flags.rs`) holds the blocks, the two flags and the program named on all five platforms.

## Known gaps and follow-ups

- The optional API keys could become optional secrets once `auth` can carry them beside `flow: none`.
- At Read-only, `saved` still changes the profile's own named searches and notes, and `sync` still fills its cache. Neither leaves the profile.
- With each new pin: read `crates/biomcp/src/legacy.rs` and `grammar/` for new command names, and list the source origins again.
