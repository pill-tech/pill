# BioMCP — integration audit

Audit record for the built-in `dev.pill.biomcp` manifest ([pill-plugin.json](pill-plugin.json)), pill.dev Integrations, Biology & Bioinformatics domain, 2026-12-14.

## Upstream

|  |  |
|---|---|
| Repository | https://github.com/genomoncology/biomcp |
| License (SPDX) | `MIT` (`Cargo.toml` `license = "MIT"`, `LICENSE`) |
| Program | `biomcp` (Rust, crate `biomcp-cli`) |
| Pinned version | `0.9.3` (upstream release `v0.9.3`, 2026-10-18) |
| Why this version | Latest release (`releases/latest` is `v0.9.3`). `biomcp --version` of the pinned build prints `biomcp 0.9.3`; the build reports `git 5641de7d, build 2026-10-18T10:31:58-04:00`. |

## Provenance and checksums

Strategy `github_release`: Pill downloads the platform's file over HTTPS and refuses it unless its SHA-256 matches.

| Platform | Artifact | SHA-256 |
|---|---|---|
| darwin_arm64 | [biomcp-darwin-arm64.tar.gz](https://github.com/genomoncology/biomcp/releases/download/v0.9.3/biomcp-darwin-arm64.tar.gz) | `e637062c18c6692f3ec49c5847e69b29f6feee7f7909345970bd504d72174994` |
| darwin_x86_64 | [biomcp-darwin-x86_64.tar.gz](https://github.com/genomoncology/biomcp/releases/download/v0.9.3/biomcp-darwin-x86_64.tar.gz) | `9a6d6511565a2e24ab46e8c8a37df0fb9e62ed4be837c5e691dfe3548c6db094` |
| linux_x86_64 | [biomcp-linux-x86_64.tar.gz](https://github.com/genomoncology/biomcp/releases/download/v0.9.3/biomcp-linux-x86_64.tar.gz) | `c21292950988962eb32de2df56a5c56ccff707f83365b0f2e94a358fa9a0b5d0` |
| linux_arm64 | [biomcp-linux-arm64.tar.gz](https://github.com/genomoncology/biomcp/releases/download/v0.9.3/biomcp-linux-arm64.tar.gz) | `fb76b9ec47c580ba020ed9395877e118bef3ef1ead1670229fe2553eea5a1a49` |
| windows_x86_64 | [biomcp-windows-x86_64.zip](https://github.com/genomoncology/biomcp/releases/download/v0.9.3/biomcp-windows-x86_64.zip) | `29dc53bf037c9d210280b6317e6155b84cd82f2c357a94046b9d5053b1c9a881` |

- **Where each sum came from:** upstream publishes a `<asset>.sha256` file beside every archive, and GitHub publishes each asset's `digest: sha256:…`. All three agree.
- **Recomputed, not copied:** all five archives and their `.sha256` files were downloaded in a clean cloud sandbox and each archive's SHA-256 recomputed with `sha256sum`; every one matched its upstream `.sha256` file.
- **Program inside the archive** (listed in the same job): every archive holds one file at its root, `biomcp` on macOS and Linux (tar.gz, mode `0755`) and `biomcp.exe` on Windows (zip).
- **`asset_pattern`:** left out. The program is `biomcp` on four platforms and `biomcp.exe` on Windows, and the installer's placeholders (`{os}`, `{arch}`, `{goarch}`, `{platform}`, `{version}`) have no `.exe` suffix, so no single pattern names both; with no pattern pinned, the node takes the shallowest file named `biomcp` (`biomcp.exe` on Windows) in the unpacked archive, and refuses the release if two are equally shallow. Per-platform `asset_patterns` could pin each path instead. A scratch check during the audit unpacked each real archive with `installer::extract_verified_archive_asset`, naming `biomcp` (or `biomcp.exe` on Windows): all five resolve to a regular file, and a wrong sum is refused.

## Runtime

- argv: `biomcp <caller arguments>`, no shell, `execution_locality: any_node`, `os_support`: macos, linux, windows. `mode: cli`, tier `open_source_cli`.
- `env_overrides`: none. BioMCP has no telemetry or update-check switch to turn off (see below); Pill's baseline still applies.
- `blocked_subcommands` (every top-level command of the pinned build was listed with `--help` in a clean cloud sandbox):
  - `mcp`: "Run MCP server over stdio". A long-running server, outside this CLI integration (its `mcp tools` child only prints the tool list and is blocked with it).
  - `serve`: an alias of `mcp`.
  - `serve-http`: "Run the MCP Streamable HTTP server at /mcp", binding `127.0.0.1:8080` by default, with `--host`, `--port` and `--unsafe-allow-any-host`. A listener.
  - `update`: "Update the biomcp binary from GitHub releases" (and `update --check` calls `api.github.com`). A new version is a reviewed manifest change.
  - `uninstall`: "Uninstall biomcp from the current location": would delete the pinned program.
  - `skill install`: "Install BioMCP skill guidance to an agent directory": writes into other agents' configuration folders. `skill`, `skill list`, `skill render` and `skill status` only print and stay allowed.
- Left allowed: `mcp-config` (only prints a client config), `cache path|stats|clean|clear` (BioMCP's own cache folder in the profile), `health` (probes each source once), and the data commands (`search`, `get`, `batch`, `discover`, `enrich`, the cross-entity helpers, `study`, `chart`, `list`, `version`).
- `blocked_flags`: none. The global flags are `--json`, `--no-cache` and `--disable-sources`.
- Environment it reads (from the `v0.9.3` source): optional keys (`NCBI_API_KEY`, `S2_API_KEY`, `OPENFDA_API_KEY`, `ONCOKB_TOKEN`, `NCI_API_KEY`, `DISGENET_API_KEY`, `ALPHAGENOME_API_KEY`, `UMLS_API_KEY`, `ORCID_ACCESS_TOKEN`), folder and cache settings (`BIOMCP_CACHE_DIR`, `BIOMCP_STUDY_DIR`, `BIOMCP_*_DIR`, `BIOMCP_CACHE_*`), base-URL overrides used by its tests (`BIOMCP_CTGOV_BASE`, `BIOMCP_GENCC_BASE`, `BIOMCP_FDA_ORPHAN_BASE`, `BIOMCP_UNIPROT_BASE`, `BIOMCP_HEALTH_PROBE_BASE`) and `BIOMCP_TEST_*` switches. Pill passes none of them: a program gets only the profile's variables, the baseline, `env_overrides` and the short safe list, so no base URL can be moved and no key reaches it. The manifest names no variable `dangerousEnv` refuses.

## Telemetry, self-updates and listeners

- No telemetry or analytics client in the source; the only "telemetry" match is a code comment about trial-filter failure counts. The source was searched for `telemetry`, `posthog`, `sentry`, `analytics`, update checks and listeners.
- The only GitHub calls are `update` / `update --check` (origins `api.github.com`, `github.com`, `objects.githubusercontent.com`, `release-assets.githubusercontent.com` in `src/sources/provider_url_policy.rs`). Nothing checks for updates on its own, and `update` is blocked.
- Listeners: `serve-http` (blocked). Every other `TcpListener::bind` in the source is in test code.
- No TLS-weakening variable (`NODE_TLS_REJECT_UNAUTHORIZED`, `PYTHONHTTPSVERIFY`, `*_INSECURE`, `*_CA_BUNDLE`, proxies) is set anywhere in the manifest.
- No webhook or tunnel is declared: the manifest has no `triggers`, and `permissions.public_webhook` is absent.
- Advisories: `audit-integrations.mjs --only biomcp --fail-on-advisory` asks the repository's GitHub security advisories (OSV has no package record for this release binary).

## Network, sign-in and profiles

- `permissions.network`: the API hosts the `v0.9.3` source uses as base URLs outside test code (base-URL constants in `src/sources/*`, plus the inline bases for GenCC, DDInter, NCBI GTR, SEER, AlphaFold, Europe PMC, PMC linked assets and Figshare): 65 hosts, from `alphafold.ebi.ac.uk` to `www2.cdc.gov`, listed in the manifest. `www.ebi.ac.uk` carries ChEMBL, QuickGO, InterPro, OLS4, ComplexPortal, the GWAS Catalog and Europe PMC; `www.ncbi.nlm.nih.gov` carries PubTator3, LitVar2 and LitSense2.
- Left out on purpose: the key-only sources (`www.oncokb.org`, `api.disgenet.com`, `www.disgenet.com`, `clinicaltrialsapi.cancer.gov`, `uts-ws.nlm.nih.gov`, `gdmscience.googleapis.com`), which cannot run since no key reaches the program; the GitHub update hosts (`update` is blocked); and hosts that only appear as evidence links in output (`doi.org`, `www.omim.org`, `www.ensembl.org`, `cancer.sanger.ac.uk`, `medlineplus.gov`, `dailymed.nlm.nih.gov`, `orcid.org`, …).
- One flag reaches beyond the list: `--pdf` (article full text, the final fallback) fetches the open-access PDF at whatever publisher URL Semantic Scholar vouches for (`OriginRule::ProviderVouchedUrl`). It is named in `safety_notes` rather than blocked, because full text is a core use.
- `auth.flow: none`. Checked live in a clean cloud sandbox with no key set: `get gene BRAF`, `search trial -c melanoma`, `search article -g BRAF` and `get variant "BRAF V600E"` all returned data, and `health --apis-only` reported 54 sources ok, 5 excluded for want of a key and 3 upstream errors (Europe PMC timeout, FDA orphan designations, GWAS Catalog HTTP 410), none caused by setup.
- Profiles: `xdg_env`, `multi_profile: false`. BioMCP keeps its HTTP cache and downloaded data in the platform's cache and data folders (`dirs::cache_dir()`, `dirs::data_dir()`). On Linux these are the profile's own XDG folders (seen at `$HOME/.cache/biomcp/http` in the sandbox, where no XDG variable was set). On macOS (`~/Library/Caches`, `~/Library/Application Support`) and Windows they are the system folders every profile shares; they only hold public data.

## Validation

Run in clean cloud sandboxes:
- `audit-integrations.mjs --offline --require-icons --only <slugs>`, `--offline` over all built-ins, `--self-test`, and `--only <slugs> --fail-on-advisory` (live latest-version, OSV and GitHub advisory lookups).
- `cargo test --locked -p pill-plugin --no-fail-fast`, and a scratch test, run only in the sandbox's throwaway copy: `IntegrationManifest::from_json` plus `check(Some(package_dir), true)`, a JSON round trip, `build_manifest_install_plan` on all five platforms, every real archive through `extract_verified_archive_asset`, and the runner's `check_blocked_subcommands`. All six blocked entries refuse their calls (also after a flag, in upper case and after `--`), and ordinary calls run.

## Known gaps and follow-ups

- Per-platform `asset_patterns` (`biomcp` / `biomcp.exe`) could pin the program's path in each archive; until then the node finds it by name (see `asset_pattern` above).
- The optional API keys (NCBI, Semantic Scholar, OpenFDA, OncoKB, NCI, DisGeNET, UMLS, AlphaGenome) could become optional secrets in a later version, once `auth` can carry optional keys alongside `flow: none`.
- **Why `profiles.config_dir_env` is not `BIOMCP_CACHE_DIR`**. `v0.9.3` does read `BIOMCP_CACHE_DIR` (`src/cache/config.rs`, `resolve_cache_config`), but Pill sets a `config_dir_env` variable to the profile's root folder, the same folder that holds the profile's `config/`, `data/`, `cache/` and `state/`. BioMCP treats its cache root as wholly its own:
  - In a clean cloud sandbox, with `BIOMCP_CACHE_DIR` set to a profile-like folder, one `get gene BRAF` changed that folder to `0700` and put `.biomcp-key-locks/`, `.biomcp-operation.lock`, `.body-limit-cache-v1`, `.body-limit-cache-v1.lock` and `http/` in it.
  - `cache clear` (`src/cli/cache.rs`, `execute_managed_clear`) first runs `secure_managed_tree(cache_root, recurse = true)` (`src/cache/private.rs`). That walks the whole root, forces every file to `0600` and every folder to `0700`, and fails on any file with more than one hard link or of another type, before deleting `http/`, `sessions/` and the citation-evidence folder.
  - Over a profile root that would rewrite modes in, or break on, folders BioMCP does not own. So the cache stays where `dirs::cache_dir()` puts it. On Linux that is the profile's own XDG cache (`$XDG_CACHE_HOME/biomcp`). On macOS and Windows it is the shared system cache folder, holding only public data (see profiles above). A `config_dir_env` that points at a subfolder of the profile would fix this.

## Calls from elsewhere (re-audit, 2026-12-16)

Verdict: **KEEP**: every audit bar but the live smoke passes, and the smoke fails (below). Read at `v0.9.3`.

1. **Egress.** All 65 public data hosts the source uses are listed. The old KEEP reason was `--pdf`, which fetches whatever publisher URL Semantic Scholar vouches for (`src/sources/provider_url_policy.rs#L186-L189`). Egress confinement now closes it: an unlisted host is refused, so a proxied `--pdf` simply falls back. Two S3 hosts are listed: `pmc-oa-opendata.s3.amazonaws.com` (`src/sources/pmc_oa.rs#L16`) and the path-style `s3-eu-west-1.amazonaws.com`. A caller could aim the second at their own bucket, but nothing secret can be sent there: `auth.flow` is `none`, no key reaches the program, and the run sees only its own scratch folder.
2. **Credential printing.** There are no credentials: `auth.flow: none` and no `auth.secrets`.
3. **Escapes.** Already blocked:
   - `mcp`, `serve`: servers (`src/cli/commands.rs#L161-L166`).
   - `serve-http`: a listener (`#L179`).
   - `update`, `uninstall`: self-update and self-delete (`#L207-L209`).
   - `skill install`: writes into other agents' folders.

   The only process spawn outside tests re-executes BioMCP itself as `__supplement-text-worker` (`src/entities/article/supplement_search.rs#L448-L457`), which the exec allowlist allows: it is the program's own binary. clap is used without `infer_subcommands`/`infer_long_args`, and there is no plugin or extension mechanism. No change is needed.
4. **Smoke argv:** `biomcp get gene BRAF --json`. This is a public API, so it should succeed and return the gene record from `mygene.info`.
5. **Changes:** none to the manifest. Existing blocks stay as they are.

### Live Linux proxy smoke

The node's `smoke_proxied_saas_clis_through_the_real_proxy` installed the pinned release as pill installs it and ran `get gene BRAF --json` as a call from elsewhere in a clean cloud sandbox (Linux 7.0, `Net::UserNetns`: a user and network namespace of the run's own, seccomp, Landlock and the exec allowlist), with a dummy credential, through the run's real proxy. Result: exit 1, `HTTP request to MyGene.info failed`. The same call unconfined on the same sandbox succeeds and `mygene.info` answers 200, so the CLI's MyGene client does not get through the run's proxy (likely an HTTP client built without the environment's proxy); needs a proxy trace. Verdict: **KEEP**: the live smoke fails.

## Proxy trace (2026-12-16): kept, with the cause

Verdict: **KEPT to the owner's switch.** No manifest change routes it through a run's proxy.

- **Trace** (in a clean cloud sandbox, with the pinned `biomcp-linux-x86_64.tar.gz` v0.9.3, SHA-256 checked, running `get gene BRAF --json`). Unconfined, it reaches `mygene.info` and `api.platform.opentargets.org` and exits 0. With `HTTP_PROXY`, `HTTPS_PROXY`, `ALL_PROXY` (and their lower-case forms) pointed at a logging CONNECT proxy, it still dials `mygene.info` directly (`hyper_util ... connecting to 184.35.137.150:443`), and the proxy sees no request at all. In a proxied run's network namespace, where the run's proxy is the only way out, that direct dial fails: `HTTP request to MyGene.info failed`.
- **Cause, in the source at `v0.9.3`** (still the newest release). Every HTTP client is built with `.no_proxy()` and BioMCP's own resolver (its SSRF guard): `src/sources/ordinary_url_policy.rs` lines 193-200 (`ordinary_http_client_builder`), 252-257 (`middleware_client_for_base`), 284-289 (`provider_policy_client_builder`), and `src/entities/trial/documents.rs` line 236. No variable or flag turns a proxy back on; `BIOMCP_*_BASE` overrides move a provider's origin only.
- **Real proxy, again** (in a clean cloud sandbox): `get gene BRAF --json`, exit 1, `HTTP request to MyGene.info failed`.
- **What would unblock it.** Either upstream honouring `HTTPS_PROXY`, or a transparent-egress mode in the node's proxy (a run's port 443 sent to its per-run proxy, SNI-checked). The second is a change to `crates/node/src/integration_egress.rs`, tracked as a platform follow-up, never a weaker `permissions.network`.

## Reachable from elsewhere by default (2026-12-20)

The verdicts above were written when an integration was reached from other machines only once the owner turned that on. That is no longer so: every connected integration, BioMCP included, is reachable from the owner's other machines and sandboxes by default, once a project has an access grant for it, and the owner turns it off for a connection with the "Other machines and sandboxes" switch in Settings. A call from elsewhere still runs on the machine that keeps the connection, in a scratch folder of its own, with network access only to the hosts `permissions.network` names and no programs but its own, its interpreter and its named helpers; its sign-in and saved secrets never leave that machine. The blocks below hold for every caller, the owner's own agents included.

- **No manifest change.** Every HTTP client of v0.9.3 is built with `.no_proxy()` and its own resolver, so from elsewhere it never reaches the run's proxy and its calls fail; nothing in a manifest routes it there. Calls on the machine that keeps it work as before.
- **Still open (trade-off).** It reads public biomedical APIs with no sign-in, so from elsewhere the cost of its failure is only that calls do not work there; turn the switch off to stop agents elsewhere trying it.
