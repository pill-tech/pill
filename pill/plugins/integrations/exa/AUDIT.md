# Audit: Exa (`dev.pill.exa`)

Audited 2026-12-18.

## Upstream and provenance

| | |
|---|---|
| Program | `exa-mcp-server` (stdio MCP server, TypeScript bundled into one file, `dist/stdio.cjs`) |
| Repository | https://github.com/exa-labs/exa-mcp-server |
| Pinned version | npm `exa-mcp-server` `3.5.2`, published 2026-12-13 |
| License | `MIT` (`LICENSE`, `package.json`) |
| Install | `npm`, exactly `3.5.2`, `no_auto_update: true`, install scripts off |

The registry's integrity for the tarball is `sha512-73jzmKO0MkqW4BDy4QMBn7TkYnzNSvvKh4KsNiBciWB49BwD4B+QKwIMxan5cZvDKkb1vdxLjx9TsgRK4Lte3A==`, which npm checks on install. The published package is prebuilt: its `prepare` and `prepublishOnly` scripts only run upstream's own bundler before publishing, and nothing runs on install. The bundle needs Node 20 or newer.

## What it runs

`exa-mcp-server` starts the stdio server (`src/stdio-cli.ts`) and reads its settings from the environment (`buildConfigFromEnv`):

- `EXA_API_KEY`: the member's key, from `auth.secrets`.
- `EXA_API_BASE_URL`: where API calls go when set. `runtime.env_overrides` pins it empty, so calls always go to the SDK's default `https://api.exa.ai`.
- `ENABLED_TOOLS`/`TOOLS`, `DEBUG`, `DEFAULT_SEARCH_TYPE`, `DYNAMIC_HIGHLIGHTS` and a few timing knobs are left at upstream's defaults.

With a key, upstream's default tools are `web_search_exa` (search with highlights), `web_fetch_exa` (page text as Markdown) and `agent_run` (Exa's multi-step research agent). Deprecated tools stay off unless named in `ENABLED_TOOLS`. None of them changes anything at Exa beyond billing the account, so the only level is Read-only (`capability_tiers: ["read_only"]`).

## Runtime review

- **Network.** Only `api.exa.ai` (`permissions.network`). The bundle also names `mcp.exa.ai` and `dashboard.exa.ai`, but only in help and error text, never as a call target.
- **Headers.** Each request carries `x-exa-integration`-style client headers naming the MCP server and tool, for Exa's own accounting. They hold no member data.
- **Telemetry and updates.** None beyond those request headers. There is no update check.
- **Files.** None written. It locates its bundled `skills/exa-agent/SKILL.md` inside the package to describe `agent_run`.
- **Cost.** Every call is billed to the member's Exa account, and `agent_run` costs the most. Setup checks the key with one `web_search_exa` call for one result.

## Placement

- `execution_locality: any_node`, `os_support: ["macos", "linux", "windows"]`: pure Node, nothing machine-specific.
- `multi_profile: true` with `xdg_env` isolation: each profile has its own key.
- Calls from other machines and sandboxes are allowed by default, as for every connected integration, once a project has an access grant; the owner can turn them off with the "Other machines and sandboxes" switch in Settings. The key stays on the machine that keeps the connection.

## Windows (2027-01-02)

A thread's session with this server is held in an AppContainer on Windows for as long as it lasts, a local thread's too, and reaches only the hosts its manifest lets it, through Pill's own broker. **That takes the one-time administrator setup** (`pill-node setup-windows-confinement`, [the integration guide](../../../docs/plugins/integration.md#install)): without it every session is refused, with the command to run, and nothing is started. Setup's own check is not held, so it can pass on a machine where sessions still need that.

Checked held that way on Windows 11 Pro 26H2 as a standard user, with Node.js 26.15.1 and the pinned version, installed by the node's own npm path and given a synthetic sign-in: `tools/list` returned 3 tools in 3.0 s, and a search reached Exa, which refused the made-up key (401). When the session closed, nothing of it was left: no process, no access to the install, no profile or run folder.
