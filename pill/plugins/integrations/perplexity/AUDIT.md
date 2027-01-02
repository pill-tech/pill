# Perplexity: audit

Audited 2026-12-14. The package was installed and run in clean cloud sandboxes (install, argv and telemetry checks; stdio `tools/list` and a listener check), on top of a read of the published tarball.

| | |
|---|---|
| Upstream | https://github.com/perplexityai/modelcontextprotocol (Perplexity's own) |
| License | `MIT` (npm metadata, the tarball's `LICENSE`, GitHub) |
| Program | `perplexity-mcp` (open_source_mcp, runtime `stdio_mcp`) |
| Pin | `npm` `@perplexity-ai/mcp-server` at exactly `1.5.0`, install scripts off, `no_auto_update: true` |
| Auth | `api_key_guided`: one secret, `PERPLEXITY_API_KEY` |
| Category | `research_data` / `papers_reports`, named "Perplexity" |

## Provenance

- npm `@perplexity-ai/mcp-server` `1.5.0` is the `latest` dist-tag. Its `repository` is `git+https://github.com/perplexityai/modelcontextprotocol.git`.
- Registry integrity: `sha512-dI1pFk2v1L2/nxeSWCNjcjfHnmLHk8/jXFKcv5SDMESK0bAZVDfxw/vCNqgA0uvlM0nT/pQwX7S6wtvDVCrvEw==`. npm checks it on install; Pill keeps no SHA-256 for npm.
- The upstream repository has no git tags. `1.5.0` is commit `51c650ae75`, "feat: add perplexity_context tool for the Context API (v1.5.0) (#157)".
- **Known regression in `1.5.0`:** `perplexity_research` returns `[web:N]` markers with no Citations block and sends no search progress. The `high` preset now turns on Perplexity's Code Mode, so its responses carry `program` items instead of `search_results`. Upstream PR #160, "fix: restore research citations and search progress" (commit `8543d4c600`, merged 2026-12-12 as `6986216d51`), fixes it, but it is **unreleased**: npm `latest` is still `1.5.0`. `perplexity_ask`, `perplexity_reason`, `perplexity_search` and `perplexity_context` are not affected. `agent_hints` tells agents to use `perplexity_ask` or `perplexity_search` when an answer needs source URLs. Re-pin once a release with #160 ships.
- The tarball holds only `dist/*.js`, `dist/*.d.ts`, `README.md`, `LICENSE`, `package.json` and `.claude-plugin/marketplace.json`.
- It has no `preinstall`, `install` or `postinstall` script. `prepare` runs only from a git checkout, and Pill installs with `--ignore-scripts` anyway.
- Runtime dependencies: `@modelcontextprotocol/sdk ^1.29.0`, `zod ^3.25.46`, `undici ^6.20.0`, `express ^4.21.2` and `cors ^2.8.5`. `express` and `cors` are used only by `dist/http.js`, which the pinned program never loads (see below).

### Why not `pplx` (`perplexityai/perplexity-cli`)

Perplexity's own CLI repository, `perplexityai/perplexity-cli` (latest `v0.2.3`), holds only:
- a `README.md` and an `install.sh`;
- prebuilt binaries: `dist/pplx-aarch64-apple-darwin.bin`, `pplx-aarch64-linux-gnu.bin` and `pplx-x86_64-linux-gnu.bin`.

There is no source code, and GitHub reports `license: null`. A binary with no source and no license can't be audited and can't carry `open_source_cli`. Pill's rules allow closed source only as an `official_remote_mcp`. So the open-source MCP server is the right fit.

### Why not Perplexity's hosted MCP

Perplexity also runs a hosted server, `https://api.perplexity.ai/mcp` (OAuth 2.1 with PKCE, per its MCP docs). Pill prefers an audited open-source MCP over a hosted one (docs/plugins/integration.md, "Categories and badges"), and the local server is the same code, MIT-licensed.

## The program and its arguments

- `bin.perplexity-mcp` is `dist/index.js`. It reads `PERPLEXITY_API_KEY`, exits 1 with "PERPLEXITY_API_KEY environment variable is required" if it is unset, and otherwise serves MCP over **stdio only** (`StdioServerTransport`).
- **It never reads `process.argv`.** There is no `yargs`, `commander` or `minimist`, and no argument parsing at all in `index.js` or `server.js`.
  - So there are no flags to block, and the `yargs` dot-notation residual does not apply.
  - `blocked_flags` and `blocked_subcommands` are left out on purpose.
- **The HTTP server is unreachable.** `dist/http.js` (Express, `PORT`, `BIND_ADDRESS`, `ALLOWED_ORIGINS`) runs only when `http.js` is itself the script (`process.argv[1]` ends in `/http.js`).
  - The `npm start:http` scripts are not bins, and Pill runs only the `perplexity-mcp` bin.
  - Sandbox check: while the stdio server ran, `ss -ltnp` showed no listening socket for its process.

### Environment it reads

| Variable | Effect | Pill |
|---|---|---|
| `PERPLEXITY_API_KEY` | The key | the sealed secret's `env` |
| `PERPLEXITY_BASE_URL` | API base, default `https://api.perplexity.ai` | never set; node variables do not reach the program |
| `PERPLEXITY_PROXY`, `HTTPS_PROXY`, `HTTP_PROXY` | Sends requests through a proxy (`undici` `ProxyAgent`) | never set; `HTTPS_PROXY`/`HTTP_PROXY` are refused names, and `PERPLEXITY_PROXY` is not passed from the node |
| `PERPLEXITY_TIMEOUT_MS` | Request timeout, default 300000 | not set (the default suits `perplexity_research`) |
| `PERPLEXITY_LOG_LEVEL` | stderr log level, default `ERROR` | not set |

Pill passes only the profile's variables, its baseline and the short safe list from the node. So the base URL and the proxy variables stay unset, and the key goes only to `api.perplexity.ai`.

## MCP tools: read-only

`tools/list` over stdio in the sandbox (dummy key, MCP `2025-06-18`, `serverInfo` `ai.perplexity/mcp-server` `1.5.0`) returned 5 tools. All carry `readOnlyHint: true, destructiveHint: false, openWorldHint: true`:

| Tool | API call |
|---|---|
| `perplexity_search` | `POST /search` |
| `perplexity_ask` | `POST /v1/agent` (preset `fast`) |
| `perplexity_reason` | `POST /v1/agent` (preset `medium`) |
| `perplexity_research` | `POST /v1/agent` (preset `high`; see the citations regression above) |
| `perplexity_context` | `POST /v1/context` |

The only other call is `POST /v1/agent/{id}/cancel`, which stops an abandoned run so it stops billing. Nothing writes data anywhere. `capability_tiers` is `["read_only"]`.

## Telemetry and updates

None.
- The dist has no analytics or error-reporting SDK, and no update check.
- Each request carries `User-Agent: perplexity-mcp/1.5.0`, `X-Source: pplx-mcp-server` and `X-Pplx-Integration: perplexity-mcp/1.5.0`. These identify the client to the API it is already calling; they are not a separate telemetry channel.
- There is no self-update command. `env_overrides` is empty.

## Network

`api.perplexity.ai` only.

## Credentials and setup

- `create_url` / `setup_url` `https://console.perplexity.ai/project/keys`: HTTP 200 on 2026-12-14. This is the page Perplexity's own MCP docs point to ("Navigate to the API Portal and generate a new key").
  - The older `https://www.perplexity.ai/account/api` also answers 200, but Perplexity's MCP docs now name the console page, so the manifest uses that.
- The label is "API key"; keys start with `pplx-`.
- No `pattern` is set, so a key in a newer format is never refused.
- No `permissions`: Perplexity API keys have no scopes to tick.

### `test_mcp_tool`: the key is proved by one search

`auth.flow: api_key_guided` needs a call that proves the key works. A CLI `test_args` can't do that here: the server ignores every argument, reads `PERPLEXITY_API_KEY` only when a tool is called, and exits 0 once stdin closes. With a key set, the old `["--help"]` passed whether Perplexity accepted the key or not.

So the manifest gives `test_mcp_tool` instead:

```json
"test_mcp_tool": { "name": "perplexity_search", "arguments": { "query": "Perplexity API", "max_results": 1, "max_tokens_per_page": 256 } }
```

The hosting node starts `perplexity-mcp` in the profile and sends `initialize` and `tools/list`. `perplexity_search` is listed with `readOnlyHint: true, destructiveHint: false`, so the node calls it once. Sandbox check (clean cloud sandbox, 2026-12-15, a made-up `pplx-` key):
- `initialize` and `tools/list` answer normally with a wrong key, so the handshake alone can't tell.
- `tools/call perplexity_search` answers `isError: true` with `Perplexity API error: 401 Unauthorized … "type":"invalid_api_key"`. Setup shows that line (kept values scrubbed) and does not finish.
- With no key, the server exits 1 ("PERPLEXITY_API_KEY environment variable is required") before its handshake.

Cost: one Search API request per check (`POST /search`, billed per request, not per token). It's a cheap call: `perplexity_ask`, `perplexity_reason` and `perplexity_research` run the Agent API (`POST /v1/agent`), and `perplexity_context` reads pages through `POST /v1/context`. `max_results: 1` and `max_tokens_per_page: 256` (the schema's minimum) keep the answer small. 1.5.0 also takes `search_type`, and Perplexity describes `"fast"` as lower latency and lower cost; it is left out until a billed run confirms it changes the price of one request. `setup_note` tells members about it. Since every check is billed, it must run only when the owner asks for one (setup, or a test), never in a health poll.

## Checks

- argv only, no shell. `runtime.command` is the bin name. It is not a launcher: `npx` is never used, and Pill installs the exact version under its own prefix.
- No webhooks or listeners, as shown above.
- No TLS downgrades and no CA overrides.
- Reachable from elsewhere by default: like every connected integration, a call from another machine, a sandbox or an Isolated VM goes through the hub once its project has an access grant, and the owner can turn that off for the connection with the "Other machines and sandboxes" switch in Settings. Proxied calls get only scrubbed output, and the key stays on the hosting node.
- No artificial fences: the safety notes point out what costs the most, and that questions go to Perplexity ("keep secrets and private personal data out of them unless the member asks").

## Windows (2027-01-02)

A thread's session with this server is held in an AppContainer on Windows for as long as it lasts, a local thread's too, and reaches only the hosts its manifest lets it, through Pill's own broker. **That takes the one-time administrator setup** (`pill-node setup-windows-confinement`, [the integration guide](../../../docs/plugins/integration.md#install)): without it every session is refused, with the command to run, and nothing is started. Setup's own check is not held, so it can pass on a machine where sessions still need that.

Checked held that way on Windows 11 Pro 26H2 as a standard user, with Node.js 26.15.1 and the pinned version, installed by the node's own npm path and given a synthetic sign-in: `tools/list` returned 5 tools in 4.1 s, and a call reached Perplexity, which refused the made-up key (401). When the session closed, nothing of it was left: no process, no access to the install, no profile or run folder.
