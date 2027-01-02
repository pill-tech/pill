# RCSB PDB & AlphaFold — integration audit

Audit record for the built-in `dev.pill.rcsb-pdb` manifest ([pill-plugin.json](pill-plugin.json)), Biology & Bioinformatics, 2026-12-14.

## Upstream

|  |  |
|---|---|
| Repository | https://github.com/cyanheads/protein-mcp-server |
| License (SPDX) | `Apache-2.0` (npm `license` field and `LICENSE`) |
| Program | `protein-mcp-server`, the npm package `@cyanheads/protein-mcp-server`. Its `bin` is `dist/index.js`, built ESM JavaScript run by Node.js 24 or newer (`engines.node >=24.0.0`). |
| Pinned version | `0.9.1` (published to npm 2026-11-14) |
| Why this version | npm `dist-tags.latest` is `0.9.1`. It federates RCSB PDB (search, data, files, models, alignment), PDBe/SIFTS, 3D-Beacons, AlphaFold DB, ModelArchive, Foldseek, UniProt and InterPro behind seven read-only tools. |

## Provenance and install

Strategy `npm`: Pill installs exactly `@cyanheads/protein-mcp-server@0.9.1` with install scripts off (`allow_scripts` is not set, so `--ignore-scripts`). npm's own integrity check applies; Pill keeps no SHA-256 of its own for npm.

|  |  |
|---|---|
| npm artifact | `protein-mcp-server-0.9.1.tgz` |
| SHA-256 (recomputed) | `1764ac6de98c957dbf3668dc1c8a7fb24aeb4620d21b44319cf84bf5798aeaa8` |
| npm integrity (registry) | `sha512-4P7foF0X3yf6EP+kt8aP6gaTX2Nv3byiFWlheDZnoYV0BQtS78h6uQtaErimj29SJxNyrfskUkrIsn6uz7mwOw==` |
| npm provenance attestation | none published |

- `npm install --ignore-scripts --no-audit @cyanheads/protein-mcp-server@0.9.1` in a temporary folder in a clean cloud sandbox exited 0 and added 38 packages. No package in the tree declares a `preinstall`, `install`, `postinstall` or `prepare` script, so turning scripts off loses nothing. `npm audit` over the tree: 0 vulnerabilities (info 0, low 0, moderate 0, high 0, critical 0).
- Direct dependencies are ranges (`@cyanheads/mcp-ts-core ^0.13.22`, `zod ^4.6.7`, `pino-pretty ^13.2.0`), so the tree's other packages are resolved at install, as for every `npm` built-in. The audited install resolved `@cyanheads/mcp-ts-core` `0.13.27`.
- Only `@opentelemetry/api` (the no-op API) is installed. The OpenTelemetry SDK and exporters are optional peers that this install does not pull in.

## Runtime

- argv: `protein-mcp-server`, no arguments, no shell. `mode: stdio_mcp`, tier `open_source_mcp`, `execution_locality: any_node`, `os_support`: macos, linux (why not [Windows](#windows-2027-01-02)). `capability_tiers: ["read_only"]`: every tool reads public data.
- **stdio only, never a listener.** The transport comes from `MCP_TRANSPORT_TYPE`, parsed by `@cyanheads/mcp-ts-core` as `z.enum(['stdio', 'http']).default('stdio')` with an empty value read as unset. Pill passes no node variable through, and `env_overrides` sets `MCP_TRANSPORT_TYPE=""`, so the default `stdio` always wins and the Streamable HTTP server (`MCP_HTTP_PORT`, default 3010) never starts. Smoke test (the server started with only `PATH`, `HOME` and Pill's baseline): `initialize` answered over stdio (`protein-mcp-server` `0.9.1`, protocol `2025-06-18`). The server's log said `Starting transport: stdio`. The server and its children held **0 TCP sockets and 0 listeners** (from `/proc/<pid>/fd` and `/proc/net/tcp{,6}`).
- **No command-line options.** The server's `dist/` never reads `process.argv`; `process.argv` appears only in `mcp-ts-core`'s own `cli/` (a separate `mcp-ts-core` bin, not run here) and in `appRoot.js`, which reads only the entry script's path. So there is no yargs/commander parser and no `blocked_flags` residual (the yargs dot-notation residual does not apply). A `stdio_mcp` runtime takes no caller arguments anyway.
- `env_overrides` (on top of Pill's baseline `DO_NOT_TRACK=1`, `NO_UPDATE_NOTIFIER=1`, `OTEL_SDK_DISABLED=1`, `DISABLE_TELEMETRY=1`). Every value is one `env_overrides` allows, and every name passes `dangerousEnv`:
  - `MCP_TRANSPORT_TYPE=""`: the default, stdio (above).
  - `STORAGE_PROVIDER_TYPE=""`: the default, `in-memory` (the log said `Storage: in-memory`). Not `filesystem`, Supabase or Cloudflare.
  - `OTEL_ENABLED=false`: OpenTelemetry off (also the default, and no SDK is installed).
  - `LOG_LLM_INTERACTIONS=false`, `LOG_TOOL_FAILURE_PAYLOADS=false`: the defaults. No transcripts and no failed-call arguments in the log files.
  - The 12 base-URL variables, each `""`: `RCSB_SEARCH_BASE_URL`, `RCSB_DATA_BASE_URL`, `RCSB_FILES_BASE_URL`, `RCSB_MODELS_BASE_URL`, `RCSB_ALIGNMENT_BASE_URL`, `BEACONS_BASE_URL`, `PDBE_API_BASE_URL`, `ALPHAFOLD_BASE_URL`, `MODELARCHIVE_BASE_URL`, `FOLDSEEK_BASE_URL`, `UNIPROT_BASE_URL`, `INTERPRO_BASE_URL` (the full `envMap` of `getServerConfig()` in `dist/config/server-config.js` besides the five `PROTEIN_*` limits). `parseEnvConfig` reads an empty value as unset (`emptyStringAsUndefined`), so each keeps its built-in `https://` default (Network, below), and being set, none can be filled in from a `.env` file.
- **`./.env` in the working folder.** `mcp-ts-core` loads `./.env` from the process's working folder once at startup (`config/envFile.js`: Node's `process.loadEnvFile()`, called from `parseEnvConfig` and `createApp`). Variables already set are never overridden. Pill's environment holds only the profile's variables, the baseline, `env_overrides` and the short safe list, so a `.env` in the folder a call runs in fills in everything else. That is why the transport, storage, OTel, log switches, every base URL and `LOGS_DIR` (the profile variable, below) are all set by Pill, empty where the default is wanted.
  - What a `.env` can still set: `MCP_LOG_LEVEL` and the other log tuning (`LOG_LEVEL`, `MCP_LOG_RATE_LIMIT_*`), the five `PROTEIN_*` limits (poll timeout, batch and compare caps, facet cap, fan-out, each range-checked by zod), the server's own name/version/description strings, `NODE_ENV`, timing knobs (`MCP_HEARTBEAT_*`, `MCP_GC_PRESSURE_INTERVAL_MS`), `CANVAS_PROVIDER_TYPE` (its only other value, `duckdb`, needs a package this install does not have), and the `OPENROUTER_*`, `SPEECH_*`, `SUPABASE_*`, `STORAGE_FILESYSTEM_PATH` and `MCP_AUTH_*`/`MCP_JWT_*`/`MCP_HTTP_*` settings. Those last groups are unused here: this server calls no LLM or speech service, its storage is pinned to in-memory, and the HTTP transport they configure is pinned off. None of them moves a base URL, opens a listener or turns telemetry on.
  - **Hostile `.env` proof.** A `.env` holding `MCP_TRANSPORT_TYPE=http`, `RCSB_DATA_BASE_URL=http://127.0.0.1:9`, `LOGS_DIR=/tmp/wrong` and `MCP_LOG_LEVEL=debug` sat in the working folder. The server ran with exactly the manifest's 17 `env_overrides`, Pill's baseline, `LOGS_DIR=<temporary profile folder>`, `PATH` and `HOME`.
    - Results: `initialize` answered over stdio; the log said `Starting transport: stdio`; 0 TCP listeners.
    - `protein_get_structure` for `4HHB` returned the real haemoglobin entry from `data.rcsb.org`.
    - `error.log`, `combined.log` and `interactions.log` were written in the profile folder only. There was no `logs/` folder in `node_modules/@cyanheads/protein-mcp-server/`, and `/tmp/wrong` was never created.
    - The `.env`'s one unset variable, `MCP_LOG_LEVEL=debug`, did apply (27 debug lines), which shows the file was read.
    - Control run, the same `.env` with only Pill's baseline and none of the overrides: the server started Streamable HTTP on `127.0.0.1:3010`, never answered over stdio, and wrote its logs to `/tmp/wrong`. The overrides are what stop that.
- Tools (`tools/list` in the smoke test): `protein_search_structures`, `protein_get_structure`, `protein_find_similar`, `protein_track_ligands`, `protein_compare_structures`, `protein_analyze_collection`, `protein_get_annotations`; 2 resources, 0 prompts. A live `protein_get_structure` call for `4HHB` with no key returned the haemoglobin entry (X-ray, 1.74 Å, its two polymer entities and ligands).

## Telemetry, self-updates and listeners

- No update check: neither the server's `dist/` nor `mcp-ts-core`'s calls `registry.npmjs.org`, `api.github.com` or an update notifier. Pill's `NO_UPDATE_NOTIFIER=1` applies anyway.
- Telemetry: `mcp-ts-core` carries optional OpenTelemetry tracing and metrics. It is off by default, off by `OTEL_ENABLED=false` and Pill's `OTEL_SDK_DISABLED=1`, and its SDK and exporters are not installed.
- Listeners: none in stdio mode (smoke test above). The HTTP transport (`@hono/node-server`) exists in the framework but only runs with `MCP_TRANSPORT_TYPE=http`.
- Log files: in Node the framework writes `combined.log`, `error.log` and `interactions.log` under `LOGS_DIR` when it is an absolute path, else under `<app root>/logs` (the package's own install folder, as the first smoke test saw). The manifest names `LOGS_DIR` as `profiles.config_dir_env`, so Pill sets it to the profile's own folder on every start and the logs land there, never in the install folder and never where a `.env` points (proof above). With the two `LOG_*` switches off they hold log lines and metadata, not transcripts. Named in `safety_notes`.
- Usage reporting: `mcp-ts-core` has opt-in usage reporting (`core/usageReporting/usageReportingSettings.js`). It is off three ways here. `resolveUsageReporting` returns `enabled: false` when the app's `createApp` gives no `usageReporting` endpoint, and this server's `dist/index.js` gives none. It also needs `MCP_USAGE_REPORTING=true`, which nothing sets. And any `DO_NOT_TRACK` other than `0`/`false`/`no`/`off` turns it off, and Pill always sets `DO_NOT_TRACK=1`.
- No TLS-weakening variable (`NODE_TLS_REJECT_UNAUTHORIZED`, `PYTHONHTTPSVERIFY`, `*_INSECURE`, `*_CA_BUNDLE`, proxies) is set anywhere in the manifest.
- No webhook or tunnel is declared: the manifest has no `triggers`, and `permissions.public_webhook` is absent.
- Advisories: `npm audit` 0 (above). `audit-integrations.mjs --only rcsb-pdb --fail-on-advisory` asks OSV (npm `@cyanheads/protein-mcp-server@0.9.1`) and the repository's GitHub security advisories.

## Network, sign-in and profiles

- `permissions.network`, the server's configured base URLs (`dist/config/server-config.js` defaults): `search.rcsb.org`, `data.rcsb.org`, `files.rcsb.org`, `models.rcsb.org`, `alignment.rcsb.org`, `www.ebi.ac.uk` (PDBe API `/pdbe/api`, 3D-Beacons `/pdbe/pdbe-kb/3dbeacons/api`, InterPro `/interpro/api`), `alphafold.ebi.ac.uk`, `modelarchive.org`, `search.foldseek.com` and `rest.uniprot.org`.
- Not called: `3d-beacons.org`, `swissmodel.expasy.org`, `bfvd.steineggerlab.workers.dev`, `www.modelarchive.org`, `www.rcsb.org`, `www.uniprot.org` and `geneontology.org` appear only as attribution homepages and links. A 3D-Beacons `model_url` is returned to the caller as a coordinate link (`get-structure.tool.js`), never fetched.
- `protein_find_similar` and `protein_compare_structures` send the query structure to Foldseek (`search.foldseek.com`) and RCSB's alignment service: named in `safety_notes`.
- `auth.flow: none`. Every upstream is public and needs no key.
- Profiles: `xdg_env`, `multi_profile: false`, `config_dir_env: LOGS_DIR` (the profile's folder, which holds its log files). In-memory storage, so no state survives a restart beyond those logs.

## Validation

Run in clean cloud sandboxes:
- `audit-integrations.mjs --offline --require-icons --only <slugs>`, `--offline` over all built-ins, `--self-test`, and `--only <slugs> --fail-on-advisory` (live npm latest-version, OSV and GitHub advisory lookups).
- `cargo test --locked -p pill-plugin --no-fail-fast`, and a scratch test, run only in the sandbox's throwaway copy: `from_json` plus `check(Some(package_dir), true)` (which checks the `stdio_mcp` runtime, the `npm` install and every `env_overrides` name and value), and a JSON round trip.

## Windows (2027-01-02)

**Not offered on Windows.** A thread's session is always held in the system's sandbox, and there this server stops before it answers `initialize`. Checked on Windows 11 Pro 26H2 as a standard user, with Node.js 26.15.1 and the pinned version, held in an AppContainer after the administrator setup: it ended with `Skills folder … cannot be served … ENOENT`, naming a `skills` folder in the run's working folder.

The cause, read in its source: `@cyanheads/mcp-ts-core` finds the package's folder with `realpathSync(process.argv[1])` (`dist/config/appRoot.js`). Node.js asks about every parent folder for that, the AppContainer refuses the ones above the install, and the framework then falls back to the working folder, which holds none of the package's files. Offer it again once the framework finds its folder another way or the node can hold a program that does this.

## Known gaps and follow-ups

- Transitive npm dependencies float within their ranges at install, as for every `npm` built-in. A lockfile pin is not part of the `npm` strategy.
- Needs Node.js 24 or newer on the node; the setup check should say so.
- A `.env` in the working folder can still set the log level and the `PROTEIN_*` limits (see Runtime); pinning those would need `env_overrides` values that `env_overrides` does not allow (a level name, a number).
