# Figma: audit

Audit record for the built-in `dev.pill.figma` manifest ([pill-plugin.json](pill-plugin.json)), 2026-12-18. Network checks and installs below ran from a clean Ubuntu 24.04 cloud sandbox with Node 24.

| | |
|---|---|
| Upstream | https://github.com/GLips/Figma-Context-MCP ("Framelink MCP for Figma") |
| License | `MIT` (npm `license`, the repository's `LICENSE`, GitHub all agree) |
| Program | `figma-developer-mcp` (npm bin `dist/bin.js`), a stdio MCP server |
| Pin | `npm` `figma-developer-mcp` at exactly `0.13.3`, `no_auto_update: true` |
| Auth | `api_key_guided`: a Figma personal access token in `FIGMA_API_KEY` |
| Catalog | `web_media_design` / `design_3d`, beside Figma Code Connect (a different job: linking components to code) |

## Why this server, and not Figma's hosted one

Figma runs its own MCP server at `https://mcp.figma.com/mcp`. It was checked first, live, on 2026-12-18:

- `GET https://mcp.figma.com/.well-known/oauth-protected-resource` → 200: resource `https://mcp.figma.com/mcp`, authorization server `https://api.figma.com`, scope `mcp:connect`.
- `GET https://api.figma.com/.well-known/oauth-authorization-server` → 200: authorization at `https://www.figma.com/oauth/mcp`, tokens at `https://api.figma.com/v1/oauth/token`, PKCE `S256`, and a dynamic client registration endpoint `https://api.figma.com/v1/oauth/mcp/register`.
- `POST /mcp` without a token → 401 with `WWW-Authenticate: Bearer resource_metadata=…`, as the MCP authorization spec expects.
- **Registration is closed to new clients.** `POST https://api.figma.com/v1/oauth/mcp/register` with `client_name` `Pill` and a loopback redirect → **403 `Forbidden`**. Figma's endpoint accepts only the MCP clients it has approved, and Pill is not one of them. There is no bring-your-own-client route either: the hosted server's authorization endpoint is its own (`/oauth/mcp`), separate from Figma's REST API OAuth apps.

Until Figma approves Pill as a client, the hosted server cannot be connected from Pill. The fallback is the most used open-source Figma MCP server, `figma-developer-mcp` (MIT), which reads the same design data through Figma's public REST API with the member's own token, and which this manifest holds to one read-only tool.

## Provenance

| Package | Version | npm integrity |
|---|---|---|
| `figma-developer-mcp` | `0.13.3` | `sha512-t/ctFIWIQKB0NFquNqdK9ecVqu+9e24Az9JCDE1D0PH0oKDT0bfnWNGSjyy3KUS5KcDFKsdtbIlIzB86Smt+Hw==` |

Published 2026-12-17; needs Node 20.20 or newer (`engines`). It was diffed against the previous release, `0.13.2` (2026-06-18): the `package.json` dependencies are identical, and the bundle differs only in version strings, minifier renames and one guard against a zero-height `aspectRatio`, with no new network host, `eval` or `child_process`. `npm install --ignore-scripts figma-developer-mcp@0.13.3` added 138 packages and the server ran; none of them needs an install script. Its dependencies include `@modelcontextprotocol/sdk` `1.29.0` (pinned exactly upstream), `dotenv`, `express` (used only in its HTTP mode), `undici`, `jimp` (image cropping for the download tool) and `posthog-node` (telemetry, switched off below).

## What the manifest pins, and why

`runtime.args`: `--stdio --no-telemetry --skip-image-downloads --env=/dev/null`.

| Pin | What it closes |
|---|---|
| `--stdio` | Without it the server starts an HTTP server (`express`, `127.0.0.1:3333` by default, or `FRAMELINK_HOST`/`FRAMELINK_PORT`). With it, nothing listens: checked with `ss -ltn` during a run. |
| `--no-telemetry` | The server sends a PostHog event per tool call to `https://us.i.posthog.com` unless opted out (`chunk-5CUYIBQE.js`: tool name, client name and version, OS, Node version, timing and error text). The flag and `FRAMELINK_TELEMETRY=off` (in `env_overrides`) are both opt-outs it reads; with either, no PostHog client is created. |
| `--skip-image-downloads` | Removes the `download_figma_images` tool, which writes PNG, SVG and GIF files under the server's working folder. With it, `tools/list` returns one tool. `SKIP_IMAGE_DOWNLOADS=true` in `env_overrides` says the same. |
| `--env=/dev/null` | **A `.env` file could override everything.** At start the server calls `dotenv.config({ path, override: true })` on `.env` in its working folder (`wt()` in `chunk-5CUYIBQE.js`). `override: true` lets that file replace real environment variables. Reproduced: with `FIGMA_API_KEY=from-real-env` and `FRAMELINK_TELEMETRY=off` in the environment, a working-folder `.env` holding `FIGMA_API_KEY=from-dotenv-file` and `FRAMELINK_TELEMETRY=on` won both. Pointing `--env` at `/dev/null` reads an empty file, and the same run kept `from-real-env` and `off`. On Windows the node gives it as `\\.\NUL` ([Windows](#windows-2027-01-02)). |

`env_overrides` also sets `NODE_ENV` empty: `development` would make the server write debug logs into a `logs/` folder of its working folder.

## Tools and level

With the pins, `tools/list` returns exactly one tool:

- `get_figma_data` (`fileKey`, optional `nodeId` and `depth`), annotated `readOnlyHint: true`. It calls `GET https://api.figma.com/v1/files/{fileKey}` (or `/nodes`) with the token in `X-Figma-Token`, and returns a simplified layout, styles, text and component tree.

`capability_tiers` is `["read_only"]`: nothing it can do changes a Figma file or writes a local file. The token itself should carry read scopes only; the key's `permissions` ask for **File content: Read** and **Dev resources: Read** (worded as Figma's Code Connect quickstart words a scope, read 2026-12-29), the two scopes upstream's own error text names.

## Network and credentials

- `permissions.network`: `api.figma.com` alone.
- The token is the member's personal access token. It reads only what that Figma account can open, and the member revokes it in Figma's settings.
- Live check without a valid token: `GET https://api.figma.com/v1/me` → 401 `{"status":401,"err":"Invalid token"}`; through the server, `get_figma_data` on a made-up file key with a made-up token returned Figma's `403 Invalid token` as an MCP error result, with upstream's plain-language troubleshooting text.
- Setup checks the token with Figma itself: the hub's site check (`SITE_CHECKS`, `crates/hub/src/integrations/planning.rs`) sends it to `GET https://api.figma.com/v1/me`. A dead token fails there. A live one passes, also where Figma answers 403 for a scope `/v1/me` wants and Pill never asks for, so a missing file scope shows only on first use. The server's own tool is not run: it needs a file key, and none is known before the member shares a link.

## Checks run

| Run | Result |
|---|---|
| `initialize` over stdio (MCP `2025-06-18`) | `Figma MCP Server` `0.13.3`, capabilities `tools` |
| `tools/list` with `--stdio` alone | `get_figma_data`, `download_figma_images` |
| `tools/list` with this manifest's args | `get_figma_data` alone |
| `.env` override test, without and with `--env=/dev/null` | without: the file's key and telemetry setting won; with: the environment's |
| Listener check during each run | nothing listening |

## Known gaps

- Figma's hosted MCP server (write tools, Code Connect context, screenshots) waits on Figma approving Pill as an MCP client.
- Big files: whole-file reads are slow and can meet Figma's REST rate limits; the safety notes ask agents to read a frame by `node-id`.
- On Windows it needs the administrator setup first: see [Windows](#windows-2027-01-02).

## Windows (2027-01-02)

A thread's session with this server is held in an AppContainer on Windows for as long as it lasts, a local thread's too, and reaches only the hosts its manifest lets it, through Pill's own broker. **That takes the one-time administrator setup** (`pill-node setup-windows-confinement`, [the integration guide](../../../docs/plugins/integration.md#install)): without it every session is refused, with the command to run, and nothing is started. Setup's own check is not held, so it can pass on a machine where sessions still need that.

Checked held that way on Windows 11 Pro 26H2 as a standard user, with Node.js 26.15.1 and the pinned version, installed by the node's own npm path and given a synthetic sign-in: `tools/list` returned its one tool in 7.6 s. When the session closed, nothing of it was left: no process, no access to the install, no profile or run folder.

`/dev/null` would be `C:\dev\null` there, a file any user of the machine may make, so the node gives the argument as Windows' own empty device, `--env=\\.\NUL`. Checked with the server's own `dotenv` and the same call it makes: a planted `.env` in the working folder won without it, and set nothing with it.
