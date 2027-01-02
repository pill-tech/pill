# InBody: audit

Audited 2026-12-16 for the InBody built-in. Live checks ran in four clean cloud sandbox runs:

- First run: digests, install with `mcp<2` alone, resolution matrix, stdio MCP `initialize` / `tools/list`, `.env` walk-up, telemetry search, OSV over the resolved union, and InBody's host table. OSV flagged `cryptography` 48.0.1 on Intel Macs.
- Second run: the same checks with `mcp<2` and `cryptography>=50`. Intel Macs then backtracked to `mcp` 1.19.0, which OSV flags.
- Third run: the same checks with `mcp>=1.30,<2` and `cryptography>=50`. Every check passes, and OSV is clean over the union.
- Final run: the same checks with the shipped constraints, `mcp>=1.30,<2`, `cryptography>=50` and `python-dotenv>=1.2`. It adds `resolution = "lowest"` and the `test_json_match` verdict on the live answer.

The repository's own checks are listed under "Repository checks", at the end.

| | |
|---|---|
| Upstream | https://github.com/rwestergren/inbody-api-mcp @ `f87f2b3693d602a9b0ff74f48a3118bbdfd13ca6` (tag `v0.1.0`, the repository's only commit) |
| License | `MIT` (`License-Expression: MIT`; `LICENSE` ships in the wheel) |
| Program | `inbody-api-mcp` (open_source_mcp, runtime `stdio_mcp`) |
| Pin | `uv` `inbody-api-mcp` at exactly `0.1.0`, `no_auto_update: true`, wheels only (`--no-build`), constraints `mcp>=1.30,<2`, `cryptography>=50` and `python-dotenv>=1.2` |
| Auth | `api_key_guided`: field `INBODY_COUNTRY_CODE`; secrets `INBODY_LOGIN_ID` (phone number) and `INBODY_LOGIN_PW` |
| Proof | `test_mcp_tool` `get_scan_count` (`{}`), its answer held to `test_json_match` `{"status": "success"}`: one read-only sign-in and count |
| Category | `everyday_personal` / `health_rides` (an expansion built-in: `CORE` is unchanged) |

## Provenance

- **One commit.** The repository has a single commit, `f87f2b3…` ("Add InBody MCP server with read-only scan access", 2026-06-19), tagged `v0.1.0`.
- **Wheel = source.** The wheel's `inbody_api_mcp/__init__.py`, `client.py` and `server.py` are byte-identical to `src/inbody_api_mcp/` at that commit.
- **PyPI.** https://pypi.org/project/inbody-api-mcp/0.1.0/ was published by GitHub Actions through PyPI's Trusted Publisher. Its PEP 740 provenance names `{"kind": "GitHub", "repository": "rwestergren/inbody-api-mcp", "workflow": "publish.yml", "environment": "release"}` and attests the wheel's SHA-256 below. 0.1.0 is the only release.
- **Console scripts.** One: `inbody-api-mcp = inbody_api_mcp.server:main`.
- **Install command.** `uv tool install --no-cache --python 3.14 --no-build --constraints <install_dir>/constraints.txt inbody-api-mcp==0.1.0` (`install.python: "3.14"`: the package requires Python 3.14 or later), with `constraints.txt` holding `mcp>=1.30,<2`, `cryptography>=50` and `python-dotenv>=1.2`, exactly as `installer.rs` builds it.

| File | Size | SHA-256 |
|---|---|---|
| `inbody_api_mcp-0.1.0-py3-none-any.whl` | 11,204 bytes | `383c6b78d7eb59b8cc0e0979387b7716b98258614f404ece78f981308edde388` |
| `inbody_api_mcp-0.1.0.tar.gz` | 37,515 bytes | `7c2bbe1c481e4a57718031a7a7a887add04b931dcddc886dc97232108f2039cd` |

These are PyPI's published digests. Both files were downloaded in the sandbox and re-hashed: both match, and neither is yanked.

The manifest pins the version, not these digests. The `uv` strategy has no per-file hash pin, and transitive dependencies resolve at install time (the residual noted at `installer.rs` `build_package_install_argv`).

## Install and dependencies

`requires_dist`: `httpx>=0.27.0`, `mcp>=1.0.0`, `python-dotenv>=1.0.0`; `requires_python >=3.14`. On a machine without Python 3.14, uv fetches a managed CPython 3.14 on first install (3.14.6 in the sandbox), the residual `installer.rs` already names.

### Why `mcp>=1.30,<2`

`server.py` imports `from mcp.server.fastmcp import FastMCP`. Unbounded, `mcp>=1.0.0` resolves to `mcp` 2.3.0, where that module is gone: `ModuleNotFoundError: No module named 'mcp.server.fastmcp'. This is mcp 2.x, where FastMCP was renamed to MCPServer`. With `mcp<2` it resolves to `mcp` 1.30.0.

The floor matters on Intel Macs (next section). There, with `mcp<2` and `cryptography>=50` alone, uv backtracked to `mcp` 1.19.0, which OSV flags with 11 records (second run). Among them are GHSA-qx49-fqc8-xw99 (OAuth credentials sent to another authorization server), GHSA-jpw9-pfvf-9f58 and GHSA-9h52-p55h-vw2f, fixed between 1.23.0 and 1.30.0. `mcp>=1.30` keeps every platform on the audited `mcp` 1.30.0 or later 1.x.

### Why `cryptography>=50`: no Intel Macs

`mcp` 1.x depends on `pyjwt[crypto]`, so `cryptography` comes along. `cryptography` publishes no Intel Mac wheel after 48.0.1. With `mcp<2` alone, `x86_64-apple-darwin` resolved to 48.0.1, and OSV lists three advisories against that version (first run):

| Advisory | Severity | Fixed in |
|---|---|---|
| GHSA-g6cj-pr64-35w5 (CVE-2026-69247): PKCS#7 EnvelopedData Bleichenbacher oracle | High | 50.0.0 |
| GHSA-jwv3-5hgf-82ww (CVE-2026-69249): exponential X.509 path building | High | 49.0.0 |
| GHSA-m2h6-j472-rp4c (CVE-2026-69248): wildcard DNS names escape `permittedSubtrees` | Moderate | 49.0.0 |

The server reaches none of them: it never decrypts PKCS#7 or verifies X.509 chains with `cryptography`, and `httpx` uses Python's `ssl`. Pill still ships no known-vulnerable package, so `cryptography>=50` makes Intel Macs fail to install, as Azure does (see its `AUDIT.md`). With the `mcp>=1.30` floor, uv cannot backtrack past them either: `x86_64-apple-darwin` stops with `cryptography>=50.0.0 has no usable wheels … mcp==1.30.0 cannot be used` (third run). A tip says so on the setup sheet. Apple silicon Macs, Linux and Windows resolve to `cryptography` 51.0.1. `os_support` cannot name a CPU, so it stays `["macos", "linux", "windows"]`.

### Why `python-dotenv>=1.2`

`runtime.env_overrides` sets `PYTHON_DOTENV_DISABLED=1` (see "`.env` loading"). Only `python-dotenv` 1.2.0 and later read that switch; 1.1.1 has no `_load_dotenv_disabled()`. Upstream asks only for `python-dotenv>=1.0.0`. The uv install passes `HOME` and no `--no-config`, so a member's own `~/.config/uv/uv.toml` with `resolution = "lowest"` could otherwise reach an older one, and the `.env` walk-up would come back.

Live, `uv pip compile --resolution lowest` resolved `python-dotenv` 1.2.0 both with and without the floor (final run). That is the observed result alone: which constraint held it there was not traced. The explicit `python-dotenv>=1.2` keeps it at 1.2.0 or later whatever the other packages ask for later, and it is the bound the switch itself needs.

### Resolved set

A real install on Linux x86_64 (uv 0.12.0) installed 30 packages, every one from a wheel. Key versions:

| Package | Version |
|---|---|
| `inbody-api-mcp` | 0.1.0 |
| `mcp` | 1.30.0 |
| `httpx` / `httpcore` | 0.29.0 / 1.0.9 |
| `python-dotenv` | 1.2.4 |
| `pydantic` / `pydantic-core` / `pydantic-settings` | 2.14.4 / 2.50.5 / 2.16.4 |
| `cryptography` / `pyjwt` | 51.0.1 / 2.15.1 (pulled in by `mcp`'s `pyjwt[crypto]`) |
| `uvicorn` / `starlette` / `sse-starlette` | 0.58.0 / 1.10.0 / 4.0.1 (pulled in by `mcp`; no HTTP server starts over stdio) |

`uv pip compile --no-build --python-version 3.14`, with the three constraints (final run). Each platform that installs resolves `python-dotenv` 1.2.4:

| Platform | Result |
|---|---|
| `aarch64-apple-darwin` (macOS arm64) | OK, 30 packages, `mcp` 1.30.0 |
| `x86_64-apple-darwin` (macOS Intel) | **Unsatisfiable**, so install fails (no `cryptography>=50` wheel) |
| `x86_64-unknown-linux-gnu` | OK, 30 packages, `mcp` 1.30.0 |
| `aarch64-unknown-linux-gnu` | OK, 30 packages, `mcp` 1.30.0 |
| `x86_64-pc-windows-msvc` | OK, 31 packages (adds `pywin32` 312, from `mcp`) |
| `aarch64-pc-windows-msvc` | OK, 31 packages (adds `pywin32` 312) |

Only Linux x86_64 was installed and run end to end. The wheel is pure Python and nothing in it is OS-specific: `httpx`, `os.getenv` and stdio, with no paths, time zones or subprocesses. It installs on Windows too, which `os_support` leaves out for how it is held there (see "Windows").

`uv tool list` reads `inbody-api-mcp v0.1.0` / `- inbody-api-mcp`, which `check_uv_tool_list` accepts as the pinned version.

## Advisories

- **OSV** (`PyPI`, `inbody-api-mcp` `0.1.0`): none.
- **GitHub repository advisories** (`rwestergren/inbody-api-mcp`): `[]`, none published.
- **Dependencies:** an OSV `querybatch` over all 31 packages resolved across the five installable platforms, at their resolved versions, found 0 advisories (third run; again with `python-dotenv>=1.2` in the final run).

## Live MCP probe

Over stdio, in an empty scratch folder with no credentials (third run, again in the final run):

- `initialize`: `serverInfo` `{"name": "inbody", "version": "1.30.0"}` (FastMCP reports the `mcp` version), protocol `2025-06-18`. Capabilities: tools, resources and prompts, each `listChanged: false`.
- `tools/list`: exactly four tools, each annotated `readOnlyHint: true`, `destructiveHint: false`, `idempotentHint: true`, `openWorldHint: true`:

| Tool | Arguments |
|---|---|
| `get_profile` | none |
| `get_scan_count` | none |
| `list_scans` | `limit` (int, 20), `offset` (int, 0) |
| `get_scan` | `raw_datetime` (string or null; the newest scan when left out) |

- `resources/list` and `prompts/list`: both empty.
- `tools/call get_scan_count` with no credentials answers before any request. The answer is an ordinary result with `isError: false`, whose text is `{"status": "error", "message": "InBodyError: INBODY_LOGIN_ID and INBODY_LOGIN_PW env vars must be set"}`. Held to `test_json_match` `{"status": "success"}`, that answer fails, as Connect must (final run).

### Connect's check: the answer, not just `isError`

Every tool catches every exception and **returns** `_err(e)`, `{"status": "error", "message": …}`, as an ordinary string (`server.py:129-137`, `:39-59`). mcp 1.30.0 sets `isError: true` only for errors a tool raises. So a wrong password, a mistyped phone number, an unknown country, InBody being down or a 429 all come back with `isError: false`.

A check on `isError` alone would pass all of them. So the manifest adds `auth.test_json_match: {"status": "success"}`:

- The node reads the test tool's text blocks as one JSON value and matches it path by path (`expect_json_matches`), failing closed. Text that is not JSON, JSON with no `status`, or any other value fails Connect.
- The tool's text is part of the reason, so a member sees `Login failed: …`. The runner scrubs every kept value out of it first, the phone number included.
- Only a node that says `integration_mcp_json_probe` is sent such a check. An older node is told to update, so a check that would be dropped is never sent.
- A safety note tells agents that a `"status": "error"` answer is a failure, not to be retried in a loop. Each call after a failed sign-in signs in again (`client.py:205-207`), against the member's real account.

### Phone number fixtures

Fixtures and the placeholder use `2015550123` (a `555-01xx` number).

### Read-only

`client.py` calls exactly four endpoints, all reads:

- `POST /CommonAPI/GetCountryInfoV2` on `appapicommon.lookinbody.com`: the host table, unauthenticated.
- `POST /V2/Main/GetLoginWithSyncDataPartV2`: sign-in.
- `POST /V2/Main/GetUserInfo`, `/V2/InBody/GetInBodyDataTotalCount` and `/V2/InBody/GetInBodyData`: reads.

There is no write, delete or upload path. The API is InBody's private mobile app API (reverse-engineered from the Android app 2.8.31), so it can change without notice. Tips and safety notes say so.

`get_scan` always fetches the newest 100 scans (`number=100, index=0`) and looks for `raw_datetime` only among them. `list_scans` returns only an 8-field summary per scan. So scans older than the newest 100 have no path to their full metrics. The agent hints say exactly that: `list_scans` with an offset gives those scans' headline metrics, and their full metrics aren't reachable.

### Arguments and transport

`main()` reads no arguments and always runs `mcp.run(transport="stdio")`. There is no HTTP transport to reach, so the manifest blocks no flags. Upstream's Docker image adds HTTP through `supergateway`, which Pill does not use.

## Triggers

`scans.new` calls `list_scans` with `limit: 5`. Read on 2026-12-26 in the pinned wheel (its SHA-256 as above), `server.py`:

- **Answer:** a text holding `{"status": "success", "count", "scans": [{"raw_datetime", "datetime", "weight_kg", "bmi", ...}]}`, newest first. A scan is known by `raw_datetime`, its time to the second.
- **Failures are ordinary answers** (above): `{"status": "error", "message": "..."}` with `isError: false`. `error_field` is `message`, which only a failure has, so a wrong password or an outage is told as a failure, never as no scans, and "Rate limit exceeded" makes the trigger wait.
- **A deleted scan** leaves the page of 5, and the one that takes its place at the end may be passed on though it is old. Only where more leave than come in.
- **Every 6 hours, and no faster.** This is InBody's private app API, with no known limits, and a server started for a poll signs in to the member's account again. A routine may slow it, never speed it up. The safety note tells agents not to poll it themselves.
- **Health data.** An event carries the scan's headline numbers (weight, BMI, body fat, muscle mass, body water) to the routine or thread that asked and to nobody else. Point one only at a project or a thread the member alone reads. Between polls the machine keeps the scans' times, no number of theirs.

## Hosts

`permissions.network` is `["appapicommon.lookinbody.com", "*.lookinbody.com", "wechat.lookinbody.cn"]`. It confines only runs from other machines and sandboxes. A run on the owner's own machine, and Connect's check, are not confined by it.

The package names two hosts: `https://appapicommon.lookinbody.com` and, in a docstring, `appapiusav2.lookinbody.com`.

Every other host comes from `GetCountryInfoV2`. Read live, it has 248 `API` rows. The client picks the row whose `Code2` matches `INBODY_COUNTRY_CODE`. Sample rows:

| Code | API host |
|---|---|
| US | `appapiusav2.lookinbody.com` |
| CA | `appapican.lookinbody.com` |
| GB, DE, AE | `appapieurv3.lookinbody.com` |
| KR | `appapikrv3.lookinbody.com` |
| JP | `appapijpnv3.lookinbody.com` |
| AU | `appapiaus.lookinbody.com` |

Every real region but one is under `*.lookinbody.com`:

- **`CN`** maps to `wechat.lookinbody.cn`, an exact vendor host from the same table. It is in `permissions.network`, so mainland China accounts reach their API host both locally and from other machines (untested: no CN account was tried).
- **`XX`, `99991` and `99992`** map to InBody's own test servers on `*.azurewebsites.net`. Stale `azurewebsites.net` names are a known subdomain-takeover risk, so a member's sign-in must never reach them.
  - The country field's pattern, `^(?:[A-WYZa-wyz][A-Za-z]|[Xx][A-WYZa-wyz])$`, refuses `XX` in any case, locally and during Connect alike. It needs no lookaround, so it reads the same in Rust's `regex` and in JavaScript. `AX` and `XK` still pass.
  - `99991` and `99992` are not two letters, so the pattern refuses them too.
  - `*.azurewebsites.net` is also left out of `permissions.network`.

## Credentials and logs

- **Phone number and password are both secrets.** `client.login()` logs `Logging in to InBody as <INBODY_LOGIN_ID>` at INFO to stderr (`logging.basicConfig(level=INFO)`), and after sign-in the UID and the JWT's first 12 characters. The JWT prefix is its fixed, base64-encoded `{"alg":…` header. Keeping `INBODY_LOGIN_ID` in `secrets`, not `fields`, means the runner's `SecretScrubber` replaces it with `[REDACTED]` in that line and in any error text.
- **Long enough to scrub.** The scrubber skips values under `MIN_SECRET_LEN` (6 bytes), so the phone number's pattern is `^[0-9]{6,20}$`, not `{4,20}`. Every number it accepts is scrubbed. The Rust test pins this.
- **Errors.** `_err()` returns `"<type>: <message>"`. Login failures carry InBody's `ErrorMsg` or response body, never the password.

## `.env` loading: turned off

`main()` calls `load_dotenv(find_dotenv(usecwd=True), override=False)`. `override=False` keeps variables Pill sets authoritative. `find_dotenv` does not stop at the working folder, though: it walks up to `/`. Pill starts the server in its profile folder, so a stray `.env` in any folder above it (a member's `~/.env`, say) could set variables Pill leaves unset.

Live, with `INBODY_COUNTRY_CODE=ZZ` and `HTTPS_PROXY=http://127.0.0.1:9` in a `.env` two levels above the working folder:

- **As shipped upstream:** the server logs `Loaded .env from …/scratch/.env`, and `HTTPS_PROXY` reaches `os.environ`. `httpx.Client` runs with its default `trust_env=True`, so that would route the sign-in through the proxy.
- **With `PYTHON_DOTENV_DISABLED=1`:** nothing is logged. `load_dotenv` returns `False` and `HTTPS_PROXY` stays unset.

`python-dotenv` 1.2.0 and later read `PYTHON_DOTENV_DISABLED` (`_load_dotenv_disabled()`), so `runtime.env_overrides` sets it to `"1"`, and `install.constraints` holds `python-dotenv>=1.2` so an older one is never installed. `check_env_override` takes the switch as an opt-out value.

FastMCP's own settings (`env_prefix="FASTMCP_"`, `env_file=".env"`) read only `./.env` in the working folder, which is Pill's own `0700` profile folder. They only set `FASTMCP_*` logging and HTTP options that stdio never uses.

## Telemetry and updates

- A search of the whole tool venv for `posthog`, `sentry_sdk`, `mixpanel`, `segment.io`, `amplitude`, `pypi.org/pypi`, `api.github.com`, `check_for_update` and `update_check` found nothing.
- There is no self-update. Upgrades come only from a new pinned version here.

## Windows (2027-01-02)

**Not offered on Windows.** A thread's session is always held in the system's sandbox, and there this server never answers `initialize`. Checked on Windows 11 Pro 26H2 as a standard user, with the pinned version, held in an AppContainer after the administrator setup: it was still starting when its 15 seconds were up, and its stack showed it waiting as `asyncio` made its event loop.

The cause is in how Python starts there. Its `asyncio` opens a connection to itself over `127.0.0.1` for every event loop on Windows (`socket.socketpair()`, called by `_make_self_pipe` in `asyncio/proactor_events.py`). A server that needs the network is held behind Pill's own broker, whose filters stop it reaching this machine's own addresses, so that the other programs on the machine stay out of its reach. They cannot tell its own address from theirs, so the connection is never made and Python waits on it. Offer it again once Python makes that pair without the network or the node can hold a program that does this.

## Other machines

Personal health data under the owner's own sign-in. Like every connected integration, it is reachable from the owner's other machines and sandboxes by default once a project has an access grant; the owner can turn that off with the "Other machines and sandboxes" switch in Settings, and may well want to for health data. The sign-in stays on the machine that keeps it. `inbody` is in the Rust test's `PERSONAL` list.

## Repository checks

### Initial run (`679dafb`)

A clean cloud sandbox ran these from the repository root, fail-fast. Each step stops the run on a non-zero exit:

| Step | Result |
|---|---|
| `node pill/client/app/tools/gen-integrations-roster.mjs --check` | 96 manifests, up to date |
| `node pill/scripts/audit-integrations.mjs --offline --require-icons` | 96 integrations, 0 invalid |
| `node pill/scripts/audit-integrations.mjs --self-test` | all checks passed |
| `node pill/scripts/audit-integrations.mjs --only inbody --fail-on-advisory` (online) | `advisories=none(OSV+GitHub)`, 0 failed lookups |
| `cargo clippy -p pill-plugin -p pill-hub --all-targets -- -D warnings` | clean |
| `cargo test -p pill-plugin --test integration_manifest --test schema_validation --test uv_verify` | 146 / 33 / 13 passed |
| `cargo test -p pill-hub --lib integrations` | 38 passed, 1 ignored |

### JSON check of the test tool's answer

Two clean cloud sandbox runs checked the final tree, fail-fast. Cargo ran with `CARGO_BUILD_JOBS=2 CARGO_INCREMENTAL=0 RUSTFLAGS="-C debuginfo=0"`.

The first run covered the whole tree. It stopped at the node crate's clippy, on a test line that was already on main (`trim_end_matches(|c: char| c == 'a')`, flagged by `manual_pattern_char_comparison`).

That line became `trim_end_matches('a')`, a test-only change in the node crate. A second run then re-ran the node steps. Nothing else changed between the two runs.

| Step | Run | Result |
|---|---|---|
| roster `--check` | first | 96 manifests, up to date |
| audit `--offline --require-icons` / `--self-test` | first | 96 integrations, 0 invalid / all checks passed |
| audit online `--only inbody --fail-on-advisory` | first | `advisories=none(OSV+GitHub)` |
| `cargo clippy -p pill-proto -p pill-plugin -p pill-hub --all-targets -D warnings` | first | clean |
| `cargo test -p pill-proto --lib integrations_exec` | first | 43 passed |
| `cargo test -p pill-plugin --test integration_manifest --test schema_validation --test uv_verify` | first | 146 / 33 / 13 passed |
| `cargo test -p pill-hub --lib integrations` | first | 39 passed, 1 ignored (incl. `inbodys_probe_holds_its_test_tools_answer_to_its_json_check`) |
| `cargo test -p pill-hub --lib files` | first | 68 passed (incl. `an_mcp_probe_goes_only_to_a_machine_that_runs_it`) |
| `cargo clippy --manifest-path pill/crates/node/Cargo.toml --all-targets -D warnings` | second | clean |
| `cargo test --manifest-path pill/crates/node/Cargo.toml --lib integration` | second | 103 passed, 2 ignored (incl. `an_mcp_test_tools_json_answer_is_checked_and_its_error_scrubbed`, `a_test_tools_answer_is_held_to_its_json_check_failing_closed`, `a_json_check_beside_a_site_or_mcp_check_fails_closed`) |
