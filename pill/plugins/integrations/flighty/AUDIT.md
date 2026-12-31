# Flighty: audit

Audited 2026-12-15 for the Flighty built-in at `0.1.0`, re-audited 2026-12-23 for `0.1.1` and 2026-12-28 for `0.3.0`. Live checks ran in clean cloud sandboxes.

**On `0.3.0`:** provenance, the source diff, install, dependency matrix, OSV over the resolved set, settings, the endpoint layer, the MCP tool list, every write tool over stdio with and without a network, telemetry and host search (see "What 0.3.0 changed").

**On `0.1.1`, not repeated:** the live proxy and TLS table. The mirror's proxy patch is line for line the same, and `tests/test_proxy.py` passes on `0.3.0`.

**First done on `0.1.1`:** digests, provenance, the source diff, install, dependency matrix, OSV over the resolved set, settings, the endpoint layer, the MCP tool list, a write call over stdio, telemetry search, and the proxy and TLS checks.

**On `0.1.0`, not repeated:** the argparse prefix table, the full 29-tool write sweeps, the `*_FILE` probe and the no-network stdio run. `0.1.1` changes one setting and the two places that read it (see Provenance), and none of the code those checks cover.

The repository gates' counts are under "Repository checks", at the end.

| | |
|---|---|
| Upstream | https://github.com/swiftyspiffy/flighty-mcp @ `9a013a393d3555d21d388ccb7a62bbae9e5d254e` (its `v0.3.0`) |
| Mirror | https://github.com/pill-tech/pill-flighty-mcp, tag `v0.3.0`, commit `a140609b43c10254bb9e35f3c0b273b19d8d933f` |
| License | `MIT` (Copyright © 2026 Cole Jelinek; `LICENSE` ships in the wheel) |
| Program | `flighty-mcp` (open_source_mcp, runtime `stdio_mcp`) |
| Pin | `uv` `pill-flighty-mcp` at exactly `0.3.0`, `no_auto_update: true`, wheels only (`--no-build`) |
| Auth | Two `api_key_guided` ways in, one secret each, the Flighty account token (`FLIGHTY_TOKEN`): `macos_app` (read by the Mac's own node from the Flighty app, `local_secret_import: flighty_macos_app`, macOS only) and `token` (pasted, macOS and Linux; `legacy_provider`). Both proved by a live read-only `sync_account` call |
| Category | `everyday_personal` / `health_rides` (an expansion built-in: `CORE` is unchanged) |

## Why this server

Three open-source Flighty servers exist:

| | Data | OS | Writes |
|---|---|---|---|
| **`swiftyspiffy/flighty-mcp`** (picked) | Flighty's own sync API, with the account token | Any OS with a time zone database; the Flighty app need not run. Pill ships it for macOS and Linux (see "Windows: not shipped") | Every write refused at one choke point when `FLIGHTY_ALLOW_WRITES=false` |
| `LukasHaas/flighty-mcp` | Reads the Flighty Mac app's container database | macOS only; Flighty.app must run | `add_flight` inserts a local row that never syncs. There is no switch to turn it off. |
| `CPLX/flighty-mcp-server` | The Mac database, plus the API using a token scraped from it | macOS only | Writes to the API unless `FLIGHTY_READ_ONLY=1` is set |

None of them was on PyPI, npm or a tagged release when this one was picked, and the `uv` strategy refuses `git+https` by design. Pill uses a Pill-vetted PyPI mirror instead.

## What 0.3.0 changed

Upstream `71e6c258e9..9a013a393d` (`v0.2.0`, then `v0.3.0`), read in full on 2026-12-28. The mirror takes upstream's version from here on.

- **Hosts, dependencies, processes:** none new. `dependencies` is unchanged, and the source still names `api.flightyapp.com` and `websockets.flightyapp.com` alone.
- **Wi-Fi lookups, off by default.** `get_flight` and `search_flights` take `include_connectivity`. When true, that one request's capability header asks Flighty for its Wi-Fi record; nothing else is sent. `client.py` refuses it on any other operation.
- **More in what is read.** `list_flights` and `list_friend_flights` add `arrival_forecast`, `arrival_forecast_expired` and `flight_connectivity` when Flighty supplies them, and `list_friends` adds `live_activity`. The triggers' watched fields are unchanged, so none of these fires one.
- **One new write tool, `change_friend_setting`** (58 tools: 28 read, 30 write). It goes through `apply_changes`, whose first line refuses writes. All four of its actions answered "Writes are disabled".
- **`get_static_assets`** reads promotion metadata; it downloads and shows none.
- **App contract** `4.12.7 (4929)`, in the user agent and schema.

Live on the installed `0.3.0`, with the manifest's six overrides and a synthetic token: 35 endpoints, 19 not read-only; those 19 and `apply_changes` were refused with 0 requests. All 30 write tools came back as errors over stdio, with a network and under `unshare -rn`, and none reported a network failure (24 "Writes are disabled", 6 at their own input checks first, the same six as below). The control `search_airports` answered 401 with a network and "network/TLS request failed" without. The server exited 0, wrote nothing to stderr and left no file.

## Provenance

`0.3.0` first; the `0.1.1` record it builds on follows.

- **Mirror `0.3.0`.** Commit `a140609b43c10254bb9e35f3c0b273b19d8d933f` merges upstream `9a013a393d` into the mirror's `main` (`dec45fd442`). Against upstream, `src/` differs by the `0.1.1` patch below and nothing else: `config.py`, `client.py` and `server.py`, 11 changed lines. Outside `src/`: `pyproject.toml`, `uv.lock`, `README.md`, the two workflows, `tests/test_proxy.py`, and one word in `tests/test_protocol.py` (the mirror's distribution name).
- **Tests.** `ruff`, `mypy` and 411 tests pass on Python 3.11, 3.12, 3.13 and 3.14.
- **PyPI `0.3.0`.** https://pypi.org/project/pill-flighty-mcp/0.3.0/, published 2026-12-28 by GitHub Actions ([run](https://github.com/pill-tech/pill-flighty-mcp/actions/runs/52247501689)) from tag `v0.3.0` at the commit above, after the `pypi` environment's approval. The provenance, read from PyPI's integrity API, names `pill-tech/pill-flighty-mcp`, `publish.yml` and environment `pypi`, with 1 attestation for each file. Both files were downloaded and hashed: both match PyPI's digests, and neither is yanked. The wheel's 14 `flighty_mcp/` files are byte-identical to `src/flighty_mcp` at the tag.

| File | Size | SHA-256 |
|---|---|---|
| `pill_flighty_mcp-0.3.0-py3-none-any.whl` | 71,553 bytes | `6498a8b1cab212c5f7a48f59c718385bc833217e6a1df6e89e4799a76b4e012f` |
| `pill_flighty_mcp-0.3.0.tar.gz` | 1,786,130 bytes | `a4eb71d3f50c6cb281793201e95b07285d7dea574eb29975e5d54ab9f105d830` |

### The `0.1.1` record


- **Mirror.** `pill-tech/pill-flighty-mcp` tag `v0.1.1` (annotated tag `4e461ef57ef016fff03857b280abcfaa086d35cf`, commit `646b8dd8d3a4108c794e9e49c531414859d3fc70`) is 5 commits ahead of upstream `71e6c258e`, the audited base. `0.1.0` was packaging only. `0.1.1` adds one small functional patch, `FLIGHTY_TRUST_ENV_PROXY`.
  - **The patch.** `git diff 71e6c258e v0.1.1 -- src` touches four files:
    - `config.py`: a `trust_env_proxy` setting, read from `FLIGHTY_TRUST_ENV_PROXY`, `false` by default. Only `true`, `false`, `1` and `0` are accepted; anything else stops the server.
    - `client.py`: `httpx.AsyncClient(trust_env=...)` takes that setting instead of a fixed `False`.
    - `server.py`: the websocket's `proxy` is `True` (read the environment) when it is on, and `None` (never a proxy) when it is off, as before.
    - `__init__.py`: the version.
  - **Everything else that differs from upstream:** `pyproject.toml` (distribution name `pill-flighty-mcp`, version, URLs, maintainers, `license-files`), `uv.lock`, `README.md` (mirror banner, the new setting), `tests/test_proxy.py` (added), `.github/workflows/ci.yml` (actions pinned by SHA; upstream's Docker/GHCR jobs dropped) and `.github/workflows/publish.yml` (added).
  - The `0.1.1` wheel's `flighty_mcp/` is byte-identical to `src/flighty_mcp` at the tag. Compared with the `0.1.0` wheel, only the four files above differ.
- **PyPI.** https://pypi.org/project/pill-flighty-mcp/0.1.1/ was published by GitHub Actions through PyPI's OIDC Trusted Publisher. The PEP 740 provenance, re-read live from PyPI's integrity API, names the publisher `{"kind": "GitHub", "repository": "pill-tech/pill-flighty-mcp", "workflow": "publish.yml", "environment": "pypi"}` and carries 1 attestation, for the wheel and for the sdist.
- **Mirror CI.** Runs `ruff`, `mypy`, `pytest` and `uv build` on Python 3.11 to 3.14. `0.1.0` was green with 324 tests; `0.1.1` adds `tests/test_proxy.py`, which covers the setting on and off with real sockets against a loopback proxy.
- **Publish hardening** (read live from the GitHub API for `0.1.0`):
  - The `pypi` environment requires approval from the repository owner's account (user id `12951142`, rule `76705995`). Its deployment policy is custom and tag-only: `v*` (policy id `71056502`, type `tag`).
  - The tag ruleset `Protect release tags (v*)` (id `29571451`) is `active` on `refs/tags/v*`. It blocks `deletion`, `non_fast_forward` and `update`, with `bypass_actors: []`. Before it was switched on, the `v0.1.0` tag was moved twice while the publish workflow was being debugged: publish runs on `6656ad5` and `f510128` failed, and `82c3074` succeeded. It is now immutable.
  - `workflow_dispatch:` is removed from `.github/workflows/publish.yml` on `main` (`2237b81277afc3b0b5356561eb5d54751c6eee41`), so a publish starts only on `push: tags: ["v*"]`. The `v0.1.1` tag holds that workflow.
  - Residual: the `v0.1.0` tag's own tree still holds the old `publish.yml`, with `workflow_dispatch`. A manual run on that ref would still need the `pypi` environment's required approval.
- **Install command.** Pill installs it with `uv tool install --no-cache --no-build pill-flighty-mcp==0.3.0`, exactly as `installer.rs` builds it.
- **Console scripts.** `flighty-mcp = flighty_mcp.server:main` and `flighty-token = flighty_mcp.token:main`. Pill runs only `flighty-mcp`. `flighty-token` is a local helper that extracts a token from a file the user names. It is installed but never started, since `runtime.command` is `flighty-mcp`.

| File | Size | SHA-256 |
|---|---|---|
| `pill_flighty_mcp-0.1.1-py3-none-any.whl` | 65,936 bytes | `757c3b65c19f00e69e6e33ccd60134693ac3b514d37b3124cfc1cc506b6ec8c5` |
| `pill_flighty_mcp-0.1.1.tar.gz` | 1,768,875 bytes | `3196eb3156a8e9fa6d1d4ea4ee8a98bab32e12e783956936da0131e045f634b7` |

These are PyPI's published digests. Both files were downloaded in the sandbox and re-hashed: both match, and neither is yanked.

The manifest pins the version (`0.3.0`), not these digests. The `uv` strategy has no per-file hash pin, and transitive dependencies resolve at install time (the residual noted at `installer.rs` `build_package_install_argv`). PyPI never lets an existing file be replaced. It does accept *new* filenames in a release, though, so a new wheel added to 0.3.0 would be installed. That path is closed by the publish hardening above: the release tag is immutable, publishing runs only from `v*` tags, and every publish needs the owner's review.

### Install and dependency gate (`--no-build`, no `orjson`)

`requires_dist`: `httpx<1,>=0.28`, `mcp<3,>=2.3`, `protobuf<8,>=6.33`, `websockets<17,>=15`; `requires_python >=3.11`.

`uv tool install --no-cache --no-build` of `0.3.0` (Linux x86_64, Python 3.12) exited 0. It installed 34 packages, every one from a wheel, and **`orjson` is not installed**. Recorded versions:

| Package | Version |
|---|---|
| `pill-flighty-mcp` | 0.3.0 |
| `mcp` / `mcp-types` | 2.4.1 |
| `httpx` | 0.29.0 |
| `websockets` | 16.1.1 |
| `protobuf` | 7.37.1 |
| `pydantic` / `pydantic-core` | 2.14.4 / 2.50.5 |
| `cryptography` | 51.0.1 (48.0.1 on Intel Macs: see Known gaps) |
| `uvicorn` / `starlette` | 0.58.0 / 1.11.2 (pulled in by `mcp`; unused over stdio) |
| `opentelemetry-api` | 1.46.2 (the API only: no SDK, no exporter, so every call is a no-op) |

`uv pip compile --no-build` resolves to wheels only, with no `orjson`, on every platform below for both Python 3.12 and 3.13:

| Platform | Result |
|---|---|
| `aarch64-apple-darwin` (macOS arm64) | OK, 34 packages |
| `x86_64-apple-darwin` (macOS x86_64) | OK, 34 packages |
| `x86_64-unknown-linux-gnu` (Linux x86_64) | OK, 34 packages |
| `aarch64-unknown-linux-gnu` (Linux arm64) | OK, 34 packages |
| `x86_64-pc-windows-msvc` (Windows x86_64) | Resolves to 35 packages (adds `pywin32` 312, from `mcp`), but **not shipped**: see below |

`os_support` is `["macos", "linux"]`. Only Linux x86_64 was run end to end.

### Windows: not shipped

`service.py` turns every flight's times into local time with `ZoneInfo(timezone or "UTC")`. On `ZoneInfoNotFoundError` it falls back to `ZoneInfo("UTC")`, which needs the same database: PEP 615 does not special-case UTC.

`list_flights`, `list_friend_flights` and `flighty://flights/*` build that summary for every record. Python on Windows has no system time zone database and reads the `tzdata` package instead, and 0.3.0 does not depend on `tzdata`; the Windows resolution above has none. So on Windows those tools would fail for any account with a scheduled flight.

`os_support` therefore leaves Windows out. `POLICIES['dev.pill.flighty']` and the Rust test pin `["macos", "linux"]`.

Windows can come back with a packaging-only mirror release that adds `tzdata; sys_platform == "win32"`, verified end to end on Windows.

macOS ships `/usr/share/zoneinfo`, and so does every desktop and server Linux. A minimal Linux container without the system `tzdata` package would hit the same failure, so such a host needs that package installed.

## Advisories

- **OSV** (`PyPI`, `pill-flighty-mcp` and `flighty-mcp` `0.3.0`): none.
- **GitHub repository advisories** (`swiftyspiffy/flighty-mcp`): `[]`, none published.
- **Dependencies:** an OSV `querybatch` over every package and version resolved across Linux, macOS and Windows (37 pairs, on `0.3.0`) found nothing on macOS arm64 or either Linux. On Intel Macs alone, `cryptography` resolves to 48.0.1, which has three advisories (see Known gaps).
- **Catalog audit.** `audit-integrations.mjs --only flighty` (online) runs the same lookups on every catalog audit and in the daily CVE workflow, with no failed lookups (see Repository checks, below).
  - **OSV** is asked about both names at `0.3.0`: the mirror, `pill-flighty-mcp`, and upstream's own distribution, `flighty-mcp` (`OSV_PACKAGES['dev.pill.flighty']`). A record on either counts as Flighty's.
  - **GitHub** reads the advisories of `upstream_repo`. They match in every pip spelling of either name (`flighty-mcp`, `flighty_mcp`, `pill-flighty-mcp`).
  - **Drift.** The mirror's PyPI version never moves when upstream does. `MIRRORED_UPSTREAMS['dev.pill.flighty']` therefore compares the head of upstream's `main` with the audited commit `9a013a393…`.
    - Same commit: the audit reports it as current.
    - Upstream moved: it reports an update, linked to the GitHub compare from the audited commit.
    - Head unreadable: it reports `unknown`, never current.
  - **Upstream now.** On 2026-12-28 its `main` was at the audited commit, `9a013a393d35`, so the audit reports it as current.
  - `--self-test` covers all of these cases.

## Telemetry and updates

- **No phone-home.** A search of the whole tool venv for `posthog`, `sentry_sdk`, `mixpanel`, `segment.io`, `amplitude`, `pypi.org/pypi`, `api.github.com`, `check_for_update` and `update_check` found nothing.
- **OpenTelemetry.** The only `telemetry` hits are `opentelemetry-api`, which `mcp` uses for optional tracing, and Flighty's own telemetry switch. With no SDK installed, every OpenTelemetry call is a no-op, and Pill's baseline `OTEL_SDK_DISABLED=1` applies on top.
- **Hosts.** `flighty_mcp` names exactly two: `https://api.flightyapp.com` and `wss://websockets.flightyapp.com`. Those are `permissions.network`. A third, `http://127.0.0.1`, appears only in `healthcheck.py`, a Docker health probe that is not a console script and is never started.
- **Proxy: on for Pill, off by default.** The manifest sets `FLIGHTY_TRUST_ENV_PROXY` to `"true"`; see "Egress proxy", below.
- **Flighty's app telemetry.** `FLIGHTY_ALLOW_TELEMETRY` defaults to `true` upstream. The manifest sets it to `"false"`. That refuses the `submit_attribution` endpoint and the `inFlightConnectivityReportAction` / `metricKitRawReportAction` / `metricKitCompressedReportAction` sync actions before any request. With writes off they are refused even earlier, as writes (live results below).
- **Updates.** There is no self-update. Upgrades come only from a new pinned version here.

## Egress proxy (`FLIGHTY_TRUST_ENV_PROXY=true`)

Pill runs an agent's session with this server in the OS's own sandbox, where the only address it can reach is the node's egress proxy (`crates/node/src/integration_egress.rs`). The node names that proxy in `HTTPS_PROXY` and its siblings, and the proxy connects only to `permissions.network`. `0.1.0` ignored those variables (`trust_env=False`, `proxy=None`), so it dialed Flighty directly and the sandbox refused every call. A setup test runs outside that sandbox, so it passed.

`0.1.1` reads them when `FLIGHTY_TRUST_ENV_PROXY` is `true`, which the manifest sets. The default stays `false` for anyone running the server on its own. `POLICIES['dev.pill.flighty']` and the Rust test hold the value to exactly `"true"`: upstream's parser refuses `on` and `yes`, which `env_overrides` would otherwise allow.

This opens no host. In the sandbox the server could reach nothing before, and now reaches only the two hosts in `permissions.network`. The manifest names no proxy, and cannot: `check_env_override` refuses `HTTPS_PROXY`, `NO_PROXY` and the rest. The node sets them after every other variable.

Live on the installed `0.1.1`, over stdio, with a synthetic token and a recording proxy on loopback:

| Case | Result |
|---|---|
| On, `sync_account`, proxy tunnels | One `CONNECT api.flightyapp.com:443`. TLS completed with the real host, which answered 401 to the synthetic token. The token was not in the `CONNECT` request, and everything after it is encrypted end to end. |
| On, `wait_for_sync` | One `CONNECT websockets.flightyapp.com:443` |
| Unset, or `false` | The proxy was never contacted |
| On, proxy answers with its own certificate | Refused ("network/TLS request failed"), and no request was sent |
| On, `~/.netrc` holds a login for `api.flightyapp.com` | Not used: `Authorization` was the `Bearer` token alone. `httpx` reads `.netrc` only through an explicit `NetRCAuth`, which the server never uses. |
| On, `create_share_link` | "Writes are disabled", and the proxy was never contacted |
| `on`, `yes` or empty | The server exits 1: "FLIGHTY_TRUST_ENV_PROXY must be true or false." |

Certificate checks stay on in every case. Two effects of `httpx`'s `trust_env` reach past the proxy:

- **Trusted roots.** With it on, `httpx` takes its certificate authorities from `SSL_CERT_FILE` or `SSL_CERT_DIR` when one is set, instead of its bundled list. The node passes on its own values of those two, set by whoever runs the machine, to every integration. No manifest can set them (`DANGEROUS_ENV`).
- **System proxy on a Mac.** Outside the sandbox (a setup test) the node sets no proxy, and Python then reads the proxy set in macOS System Settings. A Mac behind a company proxy uses it, where `0.1.0` went around it. This is from reading Python's `getproxies` and `httpx`; it was not run on a Mac.

## Runtime pin: stdio only

`runtime.args` is `["--transport", "stdio"]`. `streamable-http` would start uvicorn on `--host`/`--port`/`--path`.

The live `--help` lists exactly four options besides `-h/--help`: `--transport {stdio,streamable-http}`, `--host`, `--port` and `--path`.

### Why `FLIGHTY_TRANSPORT` is not set

`FLIGHTY_TRANSPORT` is only argparse's default for `--transport`. It configures rather than opts out, so `check_env_override` refuses it.

The pinned `--transport stdio` overrides any default anyway. `runner.rs` starts integrations with a cleared environment, so no inherited `FLIGHTY_TRANSPORT`, `FLIGHTY_HOST`, `FLIGHTY_PORT` or `FLIGHTY_PATH` reaches it. The node's MCP host starts the server through the same preparation (see Known gaps).

`POLICIES['dev.pill.flighty']` fails the audit if `FLIGHTY_TRANSPORT` is ever added to `env_overrides`.

### Blocked flags (argparse abbreviations)

Upstream uses `argparse` with its default `allow_abbrev=True`, so any unique prefix of a long option is accepted. The table shows the live resolution on the shipped parser (`argparse_probe.py`, which parses only and starts no server):

| Caller words | argparse result |
|---|---|
| `--transport`, `--transpor`, `--transpo`, `--transp`, `--trans`, `--tran`, `--tra`, `--tr`, `--t` (and `--trans=…`) | accepted as `--transport streamable-http` |
| `--host`, `--hos`, `--ho` | accepted as `--host 0.0.0.0` |
| `--port`, `--por`, `--po` | accepted as `--port 1` |
| `--path`, `--pat`, `--pa` | accepted as `--path /x` |
| `--p` | exit 2, "ambiguous option: --p could match --port, --path" |
| `--h` | exit 2, "ambiguous option: --h could match --help, --host" |
| `--TRANSPORT` | exit 2, unrecognized (argparse is case-sensitive) |
| `--he`, `-h` | help, exit 0 |

`blocked_flags` holds all 19: every full option and every prefix argparse accepts, plus `--p`. `--p` is ambiguous today, but it would resolve to `--port` or `--path` if upstream ever dropped the other option.

How the rules match:

- Pill's matcher compares the name before `=`, in any ASCII case, so `--Port=8000` and `--pat=/mcp` are refused too.
- `--` hides nothing.
- `--help` (and its prefix `--he`) is the only option left open.
- Pill's own pinned `--transport stdio` comes from the manifest and is never refused.

`integration_manifest.rs` (`flighty_runs_vetted_mirror_over_stdio_read_only`) checks this against the shipped manifest:

- the 19 entries, in order;
- each spelling plain, upper-cased, as `=value`, and after `--help --`;
- `--trans=streamable-http`, `--hos=0.0.0.0`, `--Port=8000`, `--pat=/mcp` and `--help -- --port 1`.

`POLICIES['dev.pill.flighty']` also fails the audit if any entry is missing, or if `runtime.command` is anything but `flighty-mcp`. That keeps the wheel's `flighty-token`, which reads a file the caller names, from being substituted.

## Read-only: closed in upstream's code

The manifest sets three of upstream's own opt-outs:

| Variable | Upstream default | Manifest |
|---|---|---|
| `FLIGHTY_ALLOW_WRITES` | `true` | `"false"` |
| `FLIGHTY_ALLOW_ACCOUNT_DELETION` | `false` | `"false"` |
| `FLIGHTY_ALLOW_TELEMETRY` | `true` | `"false"` |

The writes switch is enforced in two places, both before any HTTP request:

- **`FlightyClient.request`.** For any endpoint not marked `read_only`, `require_writes()` runs before the body is encoded or a connection opened. Account deletion has its own extra check here, and telemetry endpoints have theirs.
- **`FlightyClient.apply_changes`.** `require_writes()` is its first line, before the batch is validated.

Every write tool reaches one of the two. The endpoint catalog is closed: callers cannot supply a URL or an HTTP method.

### Live results

On `0.1.1`, with the six overrides (repeated on `0.3.0`: "What 0.3.0 changed"):

- `Settings.from_env()` reads `allow_writes=False`, `allow_account_deletion=False`, `allow_telemetry=False`, `build_token=''` and `trust_env_proxy=True`.
- All 19 non-read-only endpoints (of 35) and `apply_changes` raised `WritesDisabled`, with **0 requests**.
- `tools/list` has the same 57 tools, 28 read and 29 write. `create_share_link`, called over stdio with valid arguments, returned "Writes are disabled".

The full sweeps below ran on `0.1.0`, whose write checks are the same code. The server ran as `runner.rs` starts integrations: a cleared environment, passthrough `PATH`/`HOME`/`LANG`, the profile's `XDG_*` folders, a well-formed JWT-shaped test token in `FLIGHTY_TOKEN`, the five overrides that manifest had, and Pill's telemetry baseline.

1. **Settings.** Under the overrides, `Settings.from_env()` reads `allow_writes=False`, `allow_account_deletion=False`, `allow_telemetry=False` and `build_token=''`. Without them upstream reads `True / False / True`, so it is the overrides that make it read-only.
2. **Endpoint layer.** There are 35 endpoints: 16 read-only and 19 not. All 19 non-read-only endpoints plus `apply_changes` raised `WritesDisabled`: 20 of 20. The counting `httpx.MockTransport` recorded **0 requests**.
3. **MCP layer, in process.** `tools/list` has 57 tools: 28 with `readOnlyHint: true` and 29 write tools. All 29 were called through the MCP server with the same counting transport, and it recorded **0 requests**.
4. **MCP layer, over stdio with no network.** The installed `flighty-mcp` ran under `unshare -rn`, so any request attempt would surface as a network error.
   - Every one of the 29 write tools came back `isError`, and none reported a network failure.
   - 23 of them returned "Writes are disabled".
   - The other six stopped first at their own input checks. Called again with valid arguments, all six returned "Writes are disabled": `create_share_link` (a live.flighty.app URL), `delete_account` (the token's own subject), `delete_flight` (confirmation = flight id, manual and not), `mark_year_in_review_viewed` (`"2026"`), `submit_attribution` (`service: "ASA"`) and `upsert_manual_flight` (all four ids).
   - `apply_changes` with a telemetry action and `confirm_destructive: true` also returned "Writes are disabled".
   - Control: the read tool `search_airports` under the same isolation returned "Flighty API network/TLS request failed". A request attempt is visible, so the write refusals above happened before any request.
5. **Positive controls** (writes on, telemetry and deletion off, same counting transport).
   - `create_share_link` made 1 request, so the harness does see requests.
   - `submit_attribution` and `apply_changes` with `metricKitRawReportAction` raised `TelemetryDisabled`.
   - `delete_account` raised `WritesDisabled` ("Account deletion is disabled separately from ordinary writes").
   - The request count stayed at 1.

`capability_tiers` is therefore `["read_only"]`. Unlike servers whose tools write, here upstream itself refuses every write, by its own switch, in code that runs before the network.

The write tools still appear in `tools/list`. Calling one returns an error and changes nothing. The safety note tells agents that adding or editing flights stays in the Flighty app or the booking-email forward.

## Local file reads: closed (`*_FILE`)

`secret_env()` (`config.py`) reads `NAME` or, Docker-style, the file that `NAME_FILE` names. It does this for `FLIGHTY_TOKEN` and `FLIGHTY_BUILD_TOKEN`.

If either `_FILE` variable named a path, the server would read that local file and send its contents to Flighty as the bearer or the `X-Flighty-Build-Token` header. The manifest empties both, and upstream skips an empty `_FILE`.

Live (`file_probe.py`):

- With `FLIGHTY_TOKEN_FILE=""` and `FLIGHTY_BUILD_TOKEN_FILE=""`, the token comes only from `FLIGHTY_TOKEN`, and `build_token` is `''`.
- Control: `FLIGHTY_BUILD_TOKEN_FILE=<canary>` read the canary file into `build_token`, and `FLIGHTY_TOKEN_FILE=<canary>` read it as the token. The vector is real, and the overrides close it.

`POLICIES['dev.pill.flighty']` fails the audit unless both are `""`.

## MCP surface (live, MCP `2025-06-18`)

`initialize` answers with `serverInfo {"name": "flighty", "version": "0.3.0"}` and capabilities `prompts`, `resources` and `tools`. The server exited 0 when stdin closed, logged nothing to stderr, and never echoed the token. It wrote no file under `HOME`, the `XDG_*` folders or its working folder: it keeps its account cache in memory only.

- **Read tools (28):**
  - Flights: `list_flights`, `get_flight`, `poll_flight`, `search_flights`, `list_friends`, `list_friend_flights`, `list_when_to_leave_plans`, `estimate_when_to_leave`, `get_when_to_leave_holidays`, `lookup_aircraft`
  - Airports and catalogs: `get_airport_status`, `get_airport_mini_status`, `get_airport_board`, `get_airports_home`, `get_airports_map`, `get_radar_layers`, `get_static_assets`, `search_airports`, `search_airlines`, `search_aircraft_types`, `search_metro_areas`
  - Account and local: `get_avatar`, `get_friend_invite`, `sync_account`, `get_account_records`, `wait_for_sync`, `get_schema`, `get_endpoint_catalog`
- **Write tools (30, all refused):** `accept_friend_invite`, `apply_changes`, `change_friend_setting`, `change_when_to_leave_plan`, `create_friend_invite`, `create_share_link`, `delete_account`, `delete_flight`, `import_calendar`, `link_account`, `mark_year_in_review_viewed`, `record_passport_shared`, `redeem_promo_code`, `register_anonymous_user`, `register_device`, `remove_profile_avatar`, `request_bulk_import`, `request_export`, `save_when_to_leave_plan`, `set_flight_archived`, `set_flight_mine`, `set_flight_note`, `start_live_activity`, `submit_attribution`, `subscribe_flight`, `subscribe_random_flight`, `subscribe_shared_flights`, `update_ticket`, `upload_receipt`, `upsert_manual_flight`
- **Resource templates:** `flighty://flights/{when}`, `flighty://account/{kind}` and `flighty://schema/{name}`. There are no static resources and no prompts.

Every tool named in `agent_hints.quick_examples` (`list_flights`, `get_flight`, `list_friend_flights`, `search_airlines`, `search_flights`) is in this live list.

`wait_for_sync` is a read: it registers the token on Flighty's websocket, `wss://websockets.flightyapp.com/ws`, and waits up to 30 s for a sync notice. The tool cannot change data.

Process, eval and file primitives in `flighty_mcp`:

- There is no `subprocess`, `os.system`, `os.popen`, `exec`, `eval` or `pickle`.
- The server reads only two files: its own bundled `data/schema.json`, and the `*_FILE` paths, which are closed above.

## Setup proves the token (`test_mcp_tool: sync_account`)

Both ways in replace the old `test_args: ["--help"]` (which proved only the install) with a live, read-only proof:

- `test_mcp_tool: { "name": "sync_account", "arguments": { "refresh": false } }`. The hosting machine starts the server as any profile run, completes `initialize` and `tools/list`, and calls the tool only because the pinned `0.3.0` lists it `readOnlyHint: true`, `destructiveHint: false`.
- `sync_account(refresh: false)` runs the server's own read-only account sync once for its process: it loads the account's state from `api.flightyapp.com` with the token into the server's in-memory cache (never to disk) and reports it. `refresh: false` reuses a sync this process already made rather than forcing another, and a fresh probe process has none, so the call always reaches Flighty once. It succeeds with zero upcoming flights and fails at once on a 401 (revoked, replaced or mistyped token).
- `test_json_match: { "writes_enabled": false }`. The answer must report writes off, live, so the proof also checks that the `FLIGHTY_ALLOW_WRITES=false` override reached the server.
- It costs nothing (no metered API), so `test_metered` stays unset and background health checks run it too.

## One-click sign-in on a Mac (`local_secret_import: flighty_macos_app`)

The `macos_app` way reads the token that the Flighty app for macOS already keeps, so a Mac member never copies a token. It is one explicit owner click in Settings ("Connect from Flighty app").

- **Closed importer, built-ins only.** `LocalSecretImport` is a closed Rust enum with one member. A manifest names it and never a path or a query. `IntegrationManifest::check` refuses it on any manifest that is not `built_in`, on any integration but `dev.pill.flighty`, on any flow but `api_key_guided`, with anything but exactly one secret kept as `FLIGHTY_TOKEN`, with `os_support` other than `["macos"]`, or beside fields, `login_args`, `oauth` or a vault. The hub refuses `integration.profile_secret_import` for a manifest that is not built in or comes from a plugin folder, and for a way with no importer. The node refuses any other source or variable.
- **Where it reads.** Only `<home>/Library/Containers/com.flightyapp.flighty/Data/Documents`, in the node's own Rust (`crates/node/src/integrations/local_import.rs`). It reads `MainFlightyDatabase.db` first (`Account.authToken`, and the name from `Profile.fullName` or `firstName`), then the older Core Data store `Flighty.sqlite` (`ZUSER.ZTOKEN`, and `ZPROFILE` where present). It never runs `flighty-token`, a shell or any other program.
- **Bounded, off the node's async workers.** macOS holds a read of another app's container in the kernel until its privacy prompt is answered, however long. The read runs on a thread of its own (`fs_probe::probe_bounded_async`, keyed by the container folder) and is waited for at most 20 seconds, within the hub's 35-second wait on the order, under no lock. A read held past that is refused with "macOS is waiting for permission to read Flighty's app data. Answer the macOS prompt on this Mac, then try again, or switch to Account token." A token read only after that is dropped and wiped, never kept. The profile's lock is taken only to keep a token read in time.
- **Pinned to Flighty on the node too.** The node keeps a `flighty_macos_app` read only for the built-in's catalog id `flighty`, and only as `FLIGHTY_TOKEN`. Any other integration or variable is refused.
- **Read-only, no sidecars.** Each database must be a regular file directly in that folder. A symlink, a folder, a path whose canonical form leaves the folder, or a `-wal`, `-shm` or `-journal` that is a symlink is refused. The file is opened with `SQLITE_OPEN_READ_ONLY | SQLITE_OPEN_NO_MUTEX | SQLITE_OPEN_NOFOLLOW`.
  - When the app's write-ahead log and shared memory both exist (Flighty open), SQLite reads them in place, so a sign-in not yet checkpointed is seen, and no file is created.
  - When a rollback `-journal` is there (a write the app had under way, or one it keeps) and the database's own header says rollback-journal mode (bytes 18 and 19 both 1), the file is opened `?mode=ro`, never `immutable`. A WAL database (either byte 2) with a stray `-journal` stays `immutable`, so no `-wal` or `-shm` is ever made. In rollback mode SQLite weighs the journal rather than reading half-written pages. A journal it cannot weigh without writing is refused, never read around.
  - Otherwise the database holds everything, and it is opened `?mode=ro&immutable=1`. SQLite then creates no `-shm` or `-wal` and takes no lock. A lone `-wal` with no `-shm` is read the same way: a read-only open would have to create the `-shm`. A log left with no shared memory is one its writer ended without checkpointing, and the app replays it itself. A read-only open with a live log that fails for want of a sidecar is retried `immutable`.
  - Tests assert that the folder listing is unchanged after a read, in both cases.
- **Zero wire exposure.** The node checks the token (20–8192 printable ASCII characters, no whitespace, and the way's JWT `pattern`) and writes it into the profile's `0600` secrets file under the profile lock, through the same `secrets_set` as a pasted token. The answer carries only `{ saved: ["FLIGHTY_TOKEN"], account_label }`, and the hub passes on `{ saved_keys: ["token"], account_label }`. The token is in no answer, error, log or `Debug` output, and its buffers are overwritten once kept.
- **Reconnecting.** A successful import or a saved token clears the hub's refused-token window for that profile, and ends every warm session its server opened with the old token, here and on its host. The next call starts the server with the new token, and a late 401 from an old call never marks the fresh token expired. A passing test with no secret changed clears the window too, but keeps live sessions.
- **Removed mid-read.** A profile removed while its read is under way keeps nothing: the node counts each wipe under the profile's lock, and a read whose profile was wiped since it started drops its token ("Sign-in was canceled before it finished.") and writes no secrets file.
- **Account name.** The node and the hub each clean `account_label`: control and bidi characters removed, spaces folded, at most 80 characters. A label that looks like a token (`eyJ…`, or dotted words with no space) is dropped. The sheet shows it as "Connected as …".
- **Plain failures.** Each failure is one fixed sentence that names no path and no value:
  - Not installed: "Flighty app was not found on this Mac…"
  - macOS privacy controls (`EPERM`): "…Allow Full Disk Access for Pill in System Settings → Privacy & Security…"
  - Database with no token: "…you aren't signed in yet…"
  - Token of the wrong shape: "…wasn't in the expected format…"
  - Anything SQLite cannot read safely: "Pill couldn't safely read Flighty's app data on this Mac…"
- **Other machines.** A Linux node answers "One-click Flighty sign-in is only available on macOS. Choose your Mac or switch to Account token." A node from before the `integration_local_secret_import` feature is never sent the order, and the hub says "Update pill.dev on this machine for one-click Flighty sign-in, or switch to Account token." The sheet defaults to `token` on a Linux host.
- **Locality is unchanged.** `execution_locality` stays `any_node`. The token is read once, on the Mac, and kept there. Agents on other machines and in `sandbox:auto` reach the server through the hub's default-on proxy, and never receive the token.
- **Refreshing.** "Refresh from Flighty app" re-reads the token over the kept one, for example after the member signs in to Flighty again. An older `token` profile on a Mac can be refreshed from the app by naming `provider: "macos_app"`, since both ways keep the same secret (`token` → `FLIGHTY_TOKEN`).

## Known gaps

- **Unofficial API.** It speaks Flighty's private app protocol: protobuf, with app contract `4.12.7 (4929)`. Flighty can change or block it without notice. A break shows as tool errors, not wrong data, and the fix is a re-audited new pin. The safety note says so and asks agents not to poll, since rate limits are undocumented.
- **The token is the whole account.** The Flighty account token is a credential for the entire account, with no expiry date (upstream notes it can still be revoked). Pill keeps it sealed, as the profile's secret, and passes it only as `FLIGHTY_TOKEN`. The one-click import reads the same credential the Mac app holds, and never widens it. The server never takes it in a tool argument and never logs it (verified: absent from stderr). Read-only holds because upstream refuses writes. Flighty itself offers no scoped or read-only token.
- **The token never expires on its own, but can be revoked.** A revoked or replaced token answers every call with "Flighty API rejected authentication/access (401)", as an ordinary MCP error result. The hub reads that answer (`mcp_proxy::auth_rejected`) and keeps the profile as signed out, with the reason "Flighty rejected this token — reconnect in Settings → Integrations → Flighty to refresh it." (at most once per 10 minutes per profile). The background health check classifies the same words as an ended sign-in (`health::AUTH_ENDED`, "rejected authentication"), never as an outage, since the message has no HTTP word beside its 401. Its 403 ("Flighty API rejected authentication/access (403)", upstream's hint "Check account and app build tokens") is treated as expired too, although a blocked app build token is Flighty's own and would not recover by reconnecting the account. Pill sets no build token (`FLIGHTY_BUILD_TOKEN_FILE` is emptied), so a 403 almost always means the account token, and the reconnect prompt stays the most useful step.
- **Getting the token by hand (iPhone or Linux).** Flighty has no web sign-in, no token settings page and no official API.
  - `setup_url` opens upstream's own guide, pinned to the audited commit: `README.md#1-get-your-flighty-token` at `9a013a393…`.
  - The `token` way's `create_note` keeps upstream's caveats and closes the Mail risk. Press and hold the standalone **Report Data Issue** button on a flight's page, not the item in the flight menu. That opens a Mail draft *addressed to Flighty support* with `CloudKit-Debug-Log.txt` attached. The note says to save the attachment to Files and discard the draft, and never to send it to Flighty support. Copy only the value after `Current token:`, without spaces or quotes.
  - The secret's `pattern` (`^[A-Za-z0-9_-]+\.[A-Za-z0-9_-]+\.[A-Za-z0-9_-]+$`, a JWT's three base64url parts) catches paste errors before the live proof runs.
- **Upstream's wording assumes writes.** Upstream's MCP `instructions` (`server.py:74`) still say "Writes are enabled by default and require explicit user intent". Each refusal says "Writes are disabled. Set FLIGHTY_ALLOW_WRITES=true to enable mutations."
  - Pill overrides that switch in `env_overrides`, so neither sentence describes Pill's setup.
  - The safety notes tell agents the integration is strictly read-only. The text itself stays unchanged in the mirror, whose only source change is the proxy setting.
- **Run as an MCP server only.** The hub refuses to run it as a one-off program (`crates/hub/src/integrations/planning.rs`: "is an MCP server, not a program run once per call"). The node's MCP host (`crates/node/src/mcp_host.rs`) starts it through `Runner::prepare_mcp`, the same preparation as any integration's run: a cleared environment, `env_overrides`, and no caller words on the command line.
- **Intel Macs get an older `cryptography`.** `mcp` brings in `cryptography` through `pyjwt[crypto]`, and `cryptography` ships no Intel Mac wheel after 48.0.1, so a wheels-only install there resolves to that version. OSV lists three advisories against it: GHSA-g6cj-pr64-35w5 (PKCS#7 decryption, fixed in 50.0.0), and GHSA-jwv3-5hgf-82ww and GHSA-m2h6-j472-rp4c (X.509 chain checks, both fixed in 49.0.0). `flighty_mcp` never imports `cryptography`, decrypts no PKCS#7 and checks certificates with Python's `ssl`. The dependency ranges are the same as in `0.1.0`. A `cryptography>=50` constraint would close it by refusing to install on Intel Macs, as InBody's does; this manifest does not set one.
- **Unset configuration.** `FLIGHTY_DEVICE_ID`, `FLIGHTY_LOCALE`, `FLIGHTY_USER_AGENT`, `FLIGHTY_TIMEOUT`, `FLIGHTY_CACHE_TTL` and `FLIGHTY_MAX_PAGES` stay unset, so upstream defaults apply. They configure rather than opt out, and the runner's cleared environment keeps the member's own values out.

## Checks

- argv only: `runtime.command` is the bare program name, and nothing runs through a shell.
- No webhooks: no triggers and no listener (stdio only; `--transport`/`--host`/`--port`/`--path` and their prefixes are blocked). `permissions.public_webhook` is absent.
- `permissions.network` is exactly `api.flightyapp.com` and `websockets.flightyapp.com`, the two hosts the code names.
- No TLS downgrades: no `*_VERIFY*`, `*_INSECURE` or CA-override variable is set.
- No artificial fences. The safety notes cover the unofficial API, the token's reach and where flights are added. Nothing else.

## Triggers

Read from the source at the pinned commit (`server.py`, `service.py`, `client.py`, `config.py`, `data/schema.json`), 2026-12-25. Not yet run against a live account.

Both call `list_flights` (`readOnlyHint: true`), which answers one object: `flights`, each a flat summary (`flight_summary`) with an `id`, `flight_number`, times, gates, terminals and `canceled`. A failure is raised, so it comes back `isError: true`.

| Trigger | Call | Every | For |
|---|---|---|---|
| `flight.status_changed` | `when: all`, `start_date` = `end_date` = the day asked for, `refresh: true` | 120 s | live subscriptions alone |
| `flights.changed` | `when: upcoming` | 600 s | anyone |

- **Not `poll_flight`.** It answers `data`, a list of `SyncResponseData` wrappers (27 kinds, one field each), in no stated order and over pages. No path names a gate or a status in it, and nothing in the source says which kinds come. `list_flights` narrowed to one day carries the same facts under fixed names, and still lists the flight once it has left (`when: all`), to its arrival.
- **Following one flight** is a filter on `snapshot.id` or `snapshot.flight_number`.
- **`removed` from `flights.changed`** is a flight deleted, or one whose scheduled departure has passed (`when: upcoming` drops it then).
- **Pace.** Flighty's private API states no limits, and the safety note says to avoid polling. The server itself syncs an account at most once a minute (`MIN_SYNC_INTERVAL`) and otherwise answers from memory for two. `POLICIES['dev.pill.flighty']` refuses a trigger faster than 120 s, or than 600 s where a routine could run it around the clock.
- **At most 200 flights** a poll, the tool's own limit, earliest first.

## Repository checks

Run for `0.3.0` from `pill/`, all passing:

- `node scripts/audit-integrations.mjs --offline --require-icons`
- `node scripts/audit-integrations.mjs --self-test`
- `node scripts/audit-integrations.mjs --only flighty` (online): up to date with upstream, no advisories, no failed lookups.
- `cargo test -p pill-plugin --test integration_manifest --test schema_validation`, including `flighty_runs_vetted_mirror_over_stdio_read_only`.
- `e2e/scripts/release-connect-matrix-gate.sh --only flighty,your-browser`: installs the pinned release on Linux and opens every Connect sheet.
