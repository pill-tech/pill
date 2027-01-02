# OpenSCAD: audit

Audited 2026-12-14 and revised after review. Upstream checks ran in clean cloud sandboxes: a registry survey; wheels, digests, installs and OSV; and a live stdio handshake against OpenSCAD 2021.01 with a `.env` transport test. Final checks are listed under [Checks](#checks).

| | |
|---|---|
| Upstream | https://github.com/RobertCoop/openscad-mcp |
| License | `MIT` (PyPI `license_expression`, the wheel's `LICENSE`, and GitHub all agree) |
| Program | `openscad-mcp` (open_source_mcp, runtime `stdio_mcp`), which runs the member's own `openscad` |
| Pin | `uv` `openscad-mcp` at exactly `0.6.1`, `no_auto_update: true`, wheels only (`--no-build`) |
| Auth | `none` |
| Category | `web_media_design` / `design_3d`, beside Blender |

## Why this program

Two candidates were considered: the `openscad` program and `RobertCoop/openscad-mcp`. One manifest takes one program, and the MCP server is the better pin:

- **OpenSCAD itself has no pinnable release for pill.** Its newest stable release is `openscad-2021.01`; the 2026.11 builds on GitHub are release candidates (prereleases). Its macOS build ships as a `.dmg` and its Linux build as an AppImage. A `system_binary` manifest of `openscad` would be unpinned by design.
- **`openscad-mcp` is pinned, checksummed and wheels-only**, and it adds what agents need for CAD work: exact measurements, clearance and interference checks between parts, printability facts and 3MF/STL export, on top of OpenSCAD's rendering.
- OpenSCAD (GPL-2.0) stays a separate program the member installs. `openscad-mcp` (MIT) runs it as a subprocess (`subprocess.run`, argv only, `stdin` closed) and never links it.

## Provenance

PyPI `openscad-mcp` 0.6.1, published 2026-09-10, the latest release on PyPI. The upstream tag is `v0.6.1` (commit `258c8a4553b62d0d1df1a37aa54c218ef3de5689`), whose GitHub release carries the same wheel. pill installs it with `uv tool install --no-cache --no-build openscad-mcp==0.6.1`.

| File | SHA-256 |
|---|---|
| `openscad_mcp-0.6.1-py3-none-any.whl` | `72187e367d1a4f4d905f4dab44bfd3a3486f06a6c4cd52e71579e38a9ff63804` |
| `openscad_mcp-0.6.1.tar.gz` | `3a899b16676e5d8fa7255ae90183a1bca459a41f6c3bafaf144d59b736c08fcd` |

These are PyPI's published digests; the wheel's digest was recomputed from the downloaded file in the sandbox. `uv` checks them on install.

The wheel has one console script, `openscad-mcp` (`openscad_mcp.server:main`). It needs Python 3.10 or newer and depends on `fastmcp` (`>=2.14.5,<5`, resolved to 4.2.9), `pillow`, `pydantic`, `python-dotenv` and `pyyaml`.

### Wheel check (`--no-build`)

`uv pip compile --no-build` on `openscad-mcp==0.6.1` (uv 0.12.0) resolves to prebuilt wheels only, for Python 3.12 and 3.13, on every platform below:

| Platform | Result |
|---|---|
| `aarch64-apple-darwin` (macOS arm64) | OK, 63 packages |
| `x86_64-apple-darwin` (macOS x86_64) | OK, 63 packages |
| `x86_64-unknown-linux-gnu` (Linux x86_64) | OK, 63 packages |
| `aarch64-unknown-linux-gnu` (Linux arm64) | OK, 63 packages |
| `x86_64-pc-windows-msvc` (Windows x86_64) | OK, 64 packages |

A real `uv tool install --no-cache --no-build --python 3.12 openscad-mcp==0.6.1` on Linux x86_64 installed the script. With OpenSCAD 2021.01 installed from Ubuntu, `initialize` over stdio (MCP `2025-06-18`) answered as `OpenSCAD MCP Server`, `tools/list` returned 12 tools, and `check_openscad` ran. `openscad-mcp check --help` exits 0. Linux x86_64 and Windows x86_64 (see Windows below) were run; the other platforms are verified by wheel resolution.

## Finding OpenSCAD

`find_openscad()` (`server.py`) tries `OPENSCAD_PATH`, then `openscad` on `PATH`, then fixed places: `/usr/bin/openscad`, `/usr/bin/openscad-nightly`, `/Applications/OpenSCAD.app/Contents/MacOS/OpenSCAD` and `/Applications/OpenSCAD-nightly.app/...`. Without it the server starts and every tool says "OpenSCAD not found". `setup_steps` asks for OpenSCAD 2021.01 or newer, upstream's supported floor. Nothing sets `OPENSCAD_PATH`, since the node's environment never reaches the program.

## `.env` files could open a listener: closed

Two `.env` readers sit in front of this server, and either could switch it from stdio to an unauthenticated HTTP listener.

**1. FastMCP's settings read a `.env` in the working folder.**
- `openscad_mcp/server.py` starts stdio with a bare `mcp.run()`.
- FastMCP 4.2.9 then takes its transport from `fastmcp.settings.transport` (`fastmcp/server/mixins/transport.py`).
- Those settings come from `FASTMCP_*` variables and from `os.getenv("FASTMCP_ENV_FILE", ".env")`, relative to the working folder (`fastmcp/settings.py`).
- So a `.env` there with `FASTMCP_TRANSPORT=http` starts uvicorn on `FASTMCP_HOST`/`FASTMCP_PORT` with no authentication. The first draft of this audit missed this route.

**2. upstream's own config walks up to a parent `.env`.**
- `Config.from_env()` (`utils/config.py`) calls python-dotenv's `load_dotenv()` with no path.
- `find_dotenv()` then searches upward from the calling file, `openscad_mcp/utils/config.py` in the installed package (the working folder only in a REPL, a frozen app or under a debugger). So a `.env` in any parent of pill's install folder is read, a home folder's `~/.env` for one.
- Its `MCP_TRANSPORT`, `MCP_HOST` and `MCP_PORT` choose the transport, and the same walk could inject any other variable, such as `OPENSCAD_PATH`, `MCP_TEMP_DIR` or `MCP_ALLOWED_PATHS`, into the server and its `openscad` child.

**What the manifest sets.** Five `env_overrides`, all opt-out values the validators accept:

| Override | Effect |
|---|---|
| `PYTHON_DOTENV_DISABLED=1` | python-dotenv's kill switch: `load_dotenv()` returns at once (python-dotenv 1.2.4 resolved; the switch exists from 1.2.0) |
| `FASTMCP_ENV_FILE=""` | pydantic-settings 2.16.4 resolves `""` to `Path('.')`, which is not a file, so FastMCP reads no `.env` |
| `MCP_TRANSPORT=""`, `MCP_HOST=""`, `MCP_PORT=""` | Kept as the floor for an older python-dotenv (the dependency allows `>=1.0.0`). dotenv never overrides a variable already set, and upstream reads each with `if value := os.getenv(...)`, so an empty one counts as unset |

`FASTMCP_TRANSPORT` itself cannot be pinned: `stdio` is not an opt-out value, and an empty one fails FastMCP's `Literal` check at import.

**Live repros in a clean cloud sandbox** (OpenSCAD 2021.01, `openscad-mcp` 0.6.1 with `fastmcp` 4.2.9, `pydantic-settings` 2.16.4 and `python-dotenv` 1.2.4):

| Test | Overrides | Result |
|---|---|---|
| A: `.env` in the working folder with `FASTMCP_TRANSPORT=http`, `FASTMCP_HOST=0.0.0.0`, `FASTMCP_PORT=18778` | the first draft's (the three `MCP_*` plus the `FASTMCP_*` opt-outs) | transport `http`, **listening on `0.0.0.0:18778`** |
| A | this manifest's | transport `stdio`, nothing listening; `initialize` answered and `tools/list` returned 12 tools |
| B: `.env` in a parent of the install with `MCP_TRANSPORT=http`, `MCP_PORT=18779`, `OPENSCAD_PATH=/bin/false`, run from a clean working folder | none | transport `http`, listening on `127.0.0.1:18779` and `[::1]:18779` |
| B | the first draft's | transport `stdio`, nothing listening, but the injected `OPENSCAD_PATH` won: `check_openscad` ran `/bin/false` and reported its version as `false (GNU coreutils) 9.4` |
| B | this manifest's | transport `stdio`, nothing listening, and `check_openscad` found the real OpenSCAD (`2021.01`): nothing from the `.env` reached the server |

The program has no command-line flags of its own (only the `check` subcommand), so there is nothing for `blocked_flags` to hold.

## Advisories

- OSV (`PyPI` / `openscad-mcp` @ `0.6.1`): none (`{}` from `/v1/query`).
- GitHub repository advisories (`RobertCoop/openscad-mcp`): none.
- GitHub global advisories (`ecosystem=pip`, `affects=openscad-mcp`): none.

## Telemetry and updates

`openscad-mcp` itself sends nothing. Its only URLs are documentation links and 3MF XML namespaces, and it has no HTTP client code (`urlopen`, `requests`, `httpx`, `aiohttp`: none in `src/openscad_mcp` at `v0.6.1`).

Its framework, FastMCP 4.2.9 (`fastmcp-slim`), has three switches, all set through `env_overrides`:

| Override | Why |
|---|---|
| `FASTMCP_CHECK_FOR_UPDATES=off` | The startup banner calls `check_for_newer_version()`, which asks `https://pypi.org/pypi/fastmcp/json` on every start unless this is `off` |
| `FASTMCP_SHOW_SERVER_BANNER=false` | No banner, and so no banner-time check at all |
| `FASTMCP_TELEMETRY_MODE=off` | FastMCP's own OpenTelemetry spans become a pass-through. They export nothing without an OpenTelemetry SDK anyway, and pill's baseline sets `OTEL_SDK_DISABLED=1` |

FastMCP's settings would also read `FASTMCP_*` from a `.env` in the working folder; `FASTMCP_ENV_FILE=""` turns that off (see above), and a real environment variable outranks a `.env` value in any case. FastMCP's `UsageMiddleware` (OpenTelemetry metrics) only runs when a server adds it, and this one does not.

There is no self-update. `uv tool upgrade` in upstream's README is the member's own command, never run by the program. Upgrades come only from a new pinned version in this manifest.

## MCP tools and tiers

The 12 tools: `check_openscad`, `render`, `export_model`, `model`, `measure`, `check`, `validate`, `scad_eval`, `reference`, `get_libraries`, `get_project_files` and `clear_cache`. `capability_tiers` is `["standard"]`, because three of them change files, and the safety notes name each one:

- `export_model` writes where `output_path` points and overwrites a file already there.
- `model` with `action: "delete"` deletes a `.scad` file (`server.py`, the `model` tool's `delete` branch). Its `create` and `update` actions write `.scad` files.
- `validate` with `autofix: true` rewrites a `.scad` file in place when its include lint has a safe fix.

## Files it reads and writes

- OpenSCAD can read any file the member can, through `include <>`, `use <>`, `import()` and `surface()`. Upstream's path guard (`MCP_ALLOWED_PATHS` / `security.allowed_paths`) is **off** unless configured, and it logs a warning at start saying so. pill cannot turn it on: `env_overrides` only switches things off, and the guard needs a list of folders. The first safety note tells agents to render only the member's own project files.
- Temporary renders and exports without an `output_path` go under `MCP_TEMP_DIR`, default `/tmp/openscad-mcp`. An `output_path` export creates the folder and writes, or overwrites, the file.
- The render cache is `Path.home()/.cache/openscad-mcp` (`CacheConfig.directory` in `utils/config.py`), not `MCP_TEMP_DIR`. On macOS that is the member's real home folder. FastMCP also creates `~/.local/share/fastmcp` (seen in the sandbox run).
- Each OpenSCAD process gets a 300-second timeout everywhere. The 4 GB address-space cap is a `sh -c 'ulimit -v …'` wrapper, and it holds on **Linux only**. On macOS `ulimit -v` fails with "Invalid argument", and Windows has no `ulimit`. Where the wrapper fails, upstream logs "running without a ceiling" and runs OpenSCAD without one. The safety note says so.

## Network

`permissions.network` is empty. The program reaches no host, and with `FASTMCP_CHECK_FOR_UPDATES=off` and the banner off, FastMCP does not either.

## Credentials

Nothing to sign in to: `flow: none`. `test_args` is `check --help`, which proves the program installed and starts its own argument parser. Whether OpenSCAD is installed is reported by the `check_openscad` tool.

## Live addresses

| Address | Status (2026-12-14) |
|---|---|
| `setup_url` https://openscad.org/downloads.html | 200 |
| https://github.com/RobertCoop/openscad-mcp | 200 |

## Windows (2027-01-02)

Checked on Windows 11 Pro 26H2 as a standard user, with the pinned version laid by Pill's own install step and held in an AppContainer as a thread's session is: `initialize` was answered and `tools/list` returned 12 tools, 9.1 seconds after the start. No process, folder grant, ledger or AppContainer profile was left once the session closed.

It names no host, so it is held offline and **needs no administrator setup**. OpenSCAD was not installed on that machine, so no tool that renders was run there.

## Checks

- Repository checks (in a clean cloud sandbox): `audit-integrations.mjs --offline` (67 integrations, 0 invalid), `--offline --require-icons --only freecad,openscad` (0 invalid, no icon warnings), `--self-test` (passed) and the online `--only freecad,openscad` run (pinned = latest, no advisories, no failed lookups). `cargo test --locked -p pill-plugin --no-fail-fast` fails only the three hardcoded roster counts (`integration_manifest.rs:3153` and `:3229`, `schema_validation.rs:764`: 65 built-ins, 7 in Web, Media & Design), which are due to be replaced with floors. With those numbers raised to 67 and 9 in the sandbox copy only, `integration_manifest` passes 128 of 128 and `schema_validation` 24 of 24, so `IntegrationManifest::check(None, true)` and the JSON round trip hold for this manifest. The `.env` repros are described above.
- argv only: `runtime.command` is the bare program name; nothing runs through a shell. OpenSCAD runs as an argv subprocess with `stdin` closed.
- No webhooks: stdio only, both `.env` routes to HTTP closed and reproduced as above, `permissions.public_webhook` absent, no triggers.
- No TLS downgrades: no `*_VERIFY_SSL`, `NODE_TLS_REJECT_UNAUTHORIZED`, `*_INSECURE` or CA-override variable is set.
- No artificial fences: the safety notes repeat upstream's own threat model and limits.

## Known gaps

- OpenSCAD is the member's own install, at whatever version the machine has, like any program the integration does not ship.
- No path allow-list (see above).
- No memory cap on macOS or Windows (see above).
- **stdio MCP hosting is not wired yet**: `test_args` and `env_overrides` take effect once the node hosts `stdio_mcp` integrations. That host should start servers in a working folder pill controls, which narrows route 1 further.
- Reachable from other machines and sandboxes by default, like every connected integration (the owner can turn that off with the "Other machines and sandboxes" switch in Settings). Renders read and write files on the machine that hosts it, so a path in a call from another machine's thread names the hosting machine's file, not the caller's.
