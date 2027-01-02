# EdgarTools (SEC Filings): audit

Audited 2026-12-14 for the uv extras follow-up, on top of an earlier 2026-12-13 draft. Upstream checks ran in clean cloud sandboxes.

| | |
|---|---|
| Upstream | https://github.com/dgunning/edgartools |
| License | `MIT` (PyPI metadata, the wheel's `LICENSE`, and GitHub all agree) |
| Program | `edgartools` (open_source_mcp, runtime `stdio_mcp`) |
| Pin | `uv` `edgartools[ai]` at exactly `6.6.0`, `no_auto_update: true`, wheels only (`--no-build`) |
| Auth | `none`, with one plain field: `EDGAR_IDENTITY` |
| Category | `business_finance` / `accounting_finance`, shown as "SEC Filings" |

## Provenance

PyPI `edgartools` 6.6.0, published 2026-12-10, which is the latest release on PyPI. The upstream tag is `v6.6.0`. pill installs it with `uv tool install --no-cache --no-build edgartools[ai]==6.6.0`.

| File | SHA-256 |
|---|---|
| `edgartools-6.6.0-py3-none-any.whl` | `5e6ea451aed01a40b762f3783f2548c3ed4542a70563adcccf1d1cd655da1482` |
| `edgartools-6.6.0.tar.gz` | `3d7f05a6e940e35c604c6a7ca1f37b957c34013dc3026ff60b8afeddb74b18f7` |

These are PyPI's published digests, re-read in the sandbox. `uv` checks them on install.

### Why the `[ai]` extra

The package has two console scripts: `edgartools` (`edgar._cli:main`) and `edgartools-mcp` (`edgar.ai.mcp.server:main`). `edgartools` accepts only `mcp`, and `edgartools mcp` imports `mcp`, `starlette`, `uvicorn` and `tiktoken`. Only the `[ai]` extra installs those. Without it the program exits with "edgartools mcp needs the [ai] extra". The uv strategy now takes PEP 508 extras (`name[extra]`), so the spec is `edgartools[ai]`.

### Wheel check (`--no-build`)

`uv pip compile --no-build` on `edgartools[ai]==6.6.0` (uv 0.12.0) resolves to prebuilt wheels only, for Python 3.12 and 3.13, on every platform below. No sdist build is needed anywhere.

| Platform | Result |
|---|---|
| `aarch64-apple-darwin` (macOS arm64) | OK, 63 packages |
| `x86_64-apple-darwin` (macOS x86_64) | OK, 63 packages |
| `x86_64-unknown-linux-gnu` (Linux x86_64) | OK, 63 packages |
| `aarch64-unknown-linux-gnu` (Linux arm64) | OK, 63 packages |
| `x86_64-pc-windows-msvc` (Windows x86_64) | OK, 65 packages |

A real `uv tool install --no-cache --no-build edgartools[ai]==6.6.0` on Linux x86_64 installed both scripts. `edgartools mcp --test` then passed: "13 tools registered", "EDGAR_IDENTITY configured". `os_support` is macOS and Linux. The wheel check passes for Windows too, which is left out for how it is held there (see "Windows"). Only Linux x86_64 was run end to end; the others are verified by wheel resolution.

## Advisories

- OSV (`PyPI` / `edgartools` @ `6.6.0`): none (`{}` from `/v1/query` and `/v1/querybatch`).
- GitHub repository advisories (`dgunning/edgartools`): none.
- GitHub global advisories (`ecosystem=pip`, `affects=edgartools`): none.
- `audit-integrations.mjs` strips the extras before every lookup, so it asks PyPI, OSV and GitHub about `edgartools`, not `edgartools[ai]`. Its online run (`--only edgartools`) reports pinned 6.6.0, latest 6.6.0, no advisories from OSV or GitHub, and no failed lookups.

## Telemetry

None found. A word-bounded search of the installed package for `posthog`, `sentry_sdk`, `mixpanel`, `amplitude`, `telemetry`, `analytics`, `segment.io`, `datadog` and `opentelemetry` matched only docstrings. There is no update check and no call to `pypi.org`. The only thing sent with each SEC request is the `EDGAR_IDENTITY` User-Agent, which the SEC requires.

`env_overrides`: none needed. pill's baseline (`DO_NOT_TRACK=1`, `NO_UPDATE_NOTIFIER=1`, `OTEL_SDK_DISABLED=1`, `DISABLE_TELEMETRY=1`) applies.

The manifest deliberately sets none of upstream's switches:
- `EDGAR_VERIFY_SSL` would turn TLS checks off, and pill's validators refuse any `*VERIFY_SSL*` name anyway.
- `EDGAR_BASE_URL`, `EDGAR_DATA_URL` and `EDGAR_XBRL_URL` would point requests at another host.
- `EDGAR_USE_HTTP2` and `EDGAR_ALLOW_NETWORK_FALLBACK` change transport and caching.

## Updates

There is no self-update command. Upgrades come only from a new pinned version in this manifest.

## Network

`www.sec.gov`, `data.sec.gov` (XBRL company facts and submissions) and `efts.sec.gov` (full-text search, `EFTS_BASE_URL`).

`raw.githubusercontent.com` is deliberately left out. Upstream uses it only for `get_icon_from_ticker` (company logos from `nvstly/icons`), which no MCP tool calls (checked in the `v6.6.0` sources).

## Credentials

There is nothing to sign in to: `flow: none`. The SEC's fair access rules (https://www.sec.gov/search-filings/edgar-search-assistance/accessing-edgar-data, HTTP 200 on 2026-12-14; the older `/os/accessing-edgar-data` returns a 301 to it) ask every automated client to send a User-Agent naming the person and an email, and to stay under 10 requests a second. EdgarTools reads that User-Agent from `EDGAR_IDENTITY`.

So `EDGAR_IDENTITY` is a plain `auth.fields[]` input, not a secret:
- It is a name and an email the member chooses, sent in clear to the SEC on every request.
- `flow: none` takes non-secret `fields` (as `agent-browser`'s optional input does), so the sign-in rules did not need to change.
- The field's `pattern` asks for some text, a space, then an email.
- Its `create_url` is the fair access page above.
- `test_args` is `--test`, the server's own self-check, which never calls the SEC.
  - It checks that the package imports, the MCP framework loads and the tools register; any failure exits 1.
  - It only reports whether `EDGAR_IDENTITY` is set: unset is a warning, and the check still exits 0 (`test_server()` in `edgar/ai/mcp/server.py`).
  - In pill the identity is always set, because the field is required (`required` defaults to true) and is passed in `EDGAR_IDENTITY` on every run.

## Transport: stdio only, no listener

`runtime.args` pins `["mcp", "--transport", "stdio"]`. The other transport, `streamable-http`, binds a uvicorn HTTP server on `--host`/`--port`. Live check: while the stdio server ran, nothing listened on any TCP port.

A caller's words can never select HTTP. `blocked_flags` refuses `--transport`, `--host` and `--port`, plus every abbreviation Python's argparse accepts:
- `--tr` through `--transpor`;
- `--ho` and `--hos`;
- `--p`, `--po` and `--por`.

Each was checked against the real program: argparse resolves all of them, while `--t` and `--h` are ambiguous and refused by argparse itself. A `--flag=value` spelling is caught too, because flags match on the name before `=`. pill's own pinned `--transport` is the manifest's and never refused.

`blocked_subcommands` is not used. `streamable-http` is a flag's value, not a subcommand, so a subcommand rule would never match it; `blocked_flags` is the rule that holds.

## MCP tools

The 13 tools are `edgar_company`, `edgar_search`, `edgar_filing`, `edgar_read`, `edgar_compare`, `edgar_ownership`, `edgar_monitor`, `edgar_trends`, `edgar_screen`, `edgar_text_search`, `edgar_fund`, `edgar_proxy` and `edgar_notes`. All carry `readOnlyHint: true, destructiveHint: false` (`tools/list` over stdio, MCP `2025-06-18`). `capability_tiers` is `["read_only"]`.

## Windows (2027-01-02)

**Not offered on Windows.** A thread's session is always held in the system's sandbox, and there this server never answers `initialize`. Checked on Windows 11 Pro 26H2 as a standard user, with the pinned version, held in an AppContainer after the administrator setup: it was still starting when its 15 seconds were up, and its stack showed it waiting as `asyncio` made its event loop.

The cause is in how Python starts there. Its `asyncio` opens a connection to itself over `127.0.0.1` for every event loop on Windows (`socket.socketpair()`, called by `_make_self_pipe` in `asyncio/proactor_events.py`). A server that needs the network is held behind Pill's own broker, whose filters stop it reaching this machine's own addresses, so that the other programs on the machine stay out of its reach. They cannot tell its own address from theirs, so the connection is never made and Python waits on it. Offer it again once Python makes that pair without the network or the node can hold a program that does this.

## Files it writes

The tools change nothing at the SEC, but EdgarTools caches what it downloads:
- **SEC responses, submissions and reference data** go under its data root, `EDGAR_LOCAL_DATA_DIR`. This includes the HTTP cache `_tcache` (`edgar/paths.py`, `get_cache_directory()` in `edgar/httpclient.py`).
  - Upstream's default is `~/.edgar`. The manifest sets `profiles.config_dir_env: "EDGAR_LOCAL_DATA_DIR"`, so pill points it at the profile's own folder and nothing lands in the member's `~/.edgar`.
- **Known gap: document search caches.** Their root is a separate variable, `EDGAR_CACHE_DIR`, whose upstream default is `~/.edgar_cache` (`get_search_cache_directory()` and `get_anchor_cache_directory()` in `edgar/paths.py`). So document search may still write `~/.edgar_cache/search` and `~/.edgar_cache/anchors`.
  - pill cannot move it today. A profile names one folder variable (`config_dir_env`), and `runtime.env_overrides` takes only opt-out values, never a path. Under pill's `xdg_env` isolation `HOME` stays the member's.
  - The caches hold public SEC text only, never the identity or anything secret.

## Checks

- argv only: `runtime.command` is the bare program name; nothing runs through a shell.
- No webhooks: no listener is reachable through allowed arguments, `permissions.public_webhook` is absent; its triggers are Pill's own calls of two tools (Triggers, below). Upstream's `Attachments.serve` helper (a local `socketserver`) is library code that no MCP tool calls: none of the 18 `edgar/ai/mcp/*.py` files at `v6.6.0` names `.serve(`, `socketserver`, `TCPServer` or the ticker-icon helpers.
- No TLS downgrades: no `*_VERIFY_SSL`, `NODE_TLS_REJECT_UNAUTHORIZED`, `*_INSECURE` or CA-override variable is set.
- No artificial fences: the one safety note repeats the SEC's own 10-requests-a-second limit and asks for nothing else.

## Triggers

Read from the source at the pinned version (`edgar/ai/mcp/tools/search.py`, `monitor.py`, `base.py` and `server.py` of `6.6.0`, its checksum the one above), 2026-12-26. Not yet run against the SEC.

| Trigger | Call | Every | Reads |
|---|---|---|---|
| `company_filings.new` | `edgar_search` `{search_type: "filings", identifier, form?, limit: 50}` | 300 s | `data.filings`, by `accession_number` |
| `filings.new` | `edgar_monitor` `{limit: 100}` | 60 s | `data.filings`, by `accession_number` and `cik` |

- **They only read** (`readOnlyHint=True` for every tool, in `server.py`), and answer JSON as text, not Markdown.
- **A failure that says it worked.** For a ticker it does not know, or when the SEC refuses, `edgar_search` answers `success: true` with `data.filings` as `[{"error": "..."}]`. `error_field: "data.filings.0.error"` fails that poll; without it the error would pass for a filing.
- **`filings.new` asks for no form.** The tool sends `form` to the SEC, which ignores it (upstream issue 501), and filters nothing itself. The trigger is filtered on each filing's own `form` instead. `edgar_search` filters in the library, so there the parameter holds.
- **One filing, several rows.** The live feed lists a filing once for each party (a Form 4's company and its owner), so `cik` is part of the key: a filter on either party finds it.
- **Order.** Both keep the SEC's own order, which the code takes for newest first and does not sort. Pages are 50 and 100; the feed has held thousands of rows at a busy close, and what falls between two polls is missed.
- **Pace.** One request to the SEC for each poll of the feed; a few for a company with a long history. Both far under the SEC's 10 a second.

## Known gaps and design notes

- The runtime is `open_source_mcp` / `stdio_mcp`, not a CLI: edgartools 6.6.0 ships no general CLI, and `edgar/_cli.py` accepts only `mcp`.
- The category moved from the earlier draft's `finance_commerce` / `market_data`, which no longer exist, to the current `business_finance` / `accounting_finance`.
- `EDGAR_IDENTITY` moved from the earlier draft's `api_key_guided` secret to a `flow: none` field. It is not secret, and showing it again on a second sign-in is right.
