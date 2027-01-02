# Audit: Google Search Console (`dev.pill.google-search-console`)

Audited 2026-12-18. The install, the server's start, its tool list and one call were run live in a clean cloud sandbox. Sign-in re-audited 2026-12-23, from the pinned packages' source and live the same way, when it moved to the member's own Google Desktop OAuth client.

| | |
|---|---|
| Server | `mcp-server-gsc` by GitHub user `ahonn`, an open-source Search Console MCP server |
| Upstream | https://github.com/ahonn/mcp-server-gsc (not archived, last push 2026-11-24) |
| License | `MIT` (the repository's `LICENSE`, `package.json` and the npm registry) |
| Pinned | `mcp-server-gsc` `0.4.0` from npm, the newest release (git tag `v0.4.0`, commit `e167b6364c78bc934d64e4e9beb72a940698b299`; npm integrity `sha512-TS+WZWgJ32eNeko1O/7yzsRntQQ3Ai1nGns7BcLwjYEKVWKdUS4SNrNKIU8RRsR25chhmXoGu9DAaI4eyx/9Ag==`, sole maintainer `ahonn`) |
| Install | `npm install --ignore-scripts --save-exact mcp-server-gsc@0.4.0`: no install scripts run (its only lifecycle script, `prepare`, is one npm runs for git checkouts, not registry installs) |
| Mode | `stdio_mcp`, provenance `open_source_mcp` |
| Levels | `read_only` only |

## Why this server

Google publishes no Search Console MCP server. Two maintained, permissively licensed ones were compared:

- **`AminForou/mcp-gsc`** (MIT, PyPI `mcp-search-console` `0.6.0`, the most widely used). Clean code, read-only scope by default, writes behind `GSC_ALLOW_WRITE` and `GSC_ALLOW_DESTRUCTIVE`. But none of its 23 tools carries MCP tool annotations. Pill lists only tools annotated `readOnlyHint: true` on a Read-only grant, so a Read-only profile would see no tools at all. Its `reauthenticate` tool also starts a browser sign-in on the machine.
- **`ahonn/mcp-server-gsc`** (MIT, npm). Every tool is annotated, write tools aren't even listed unless `GSC_ALLOW_WRITE` is `true`, and Google credentials are read from `GOOGLE_APPLICATION_CREDENTIALS` directly. This is the one shipped.

## What runs

`mcp-server-gsc` with no arguments speaks MCP over stdio (`dist/index.js`, `StdioServerTransport`). It listens on nothing. Its only other entry is `mcp-server-gsc auth login`, a browser sign-in that writes a token file. `blocked_subcommands` refuses `auth`. The package also holds a hosted variant (`src/remote.ts`, a Cloudflare Worker) that the installed program never runs.

Live, with the pinned version installed exactly as above:

- `initialize` answered `serverInfo` `mcp-server-gsc` `0.4.0`, protocol `2025-06-18`.
- `tools/list` (the shipped setting, `GSC_ALLOW_WRITE` `false`) returned 15 tools, every one `readOnlyHint: true`: `list_sites`, `search_analytics`, `detect_quick_wins`, `compare_periods`, `detect_traffic_drops`, `detect_content_decay`, `find_cannibalization`, `find_ctr_opportunities`, `brand_split`, `diagnose_site`, `multi_site_overview`, `index_inspect`, `batch_url_inspect`, `list_sitemaps`, `get_sitemap`.
- With `GSC_ALLOW_WRITE` `true`, only as a check, it listed 19: the four more are `submit_sitemap`, `add_site` (`readOnlyHint: false`) and `delete_sitemap`, `delete_site` (`destructiveHint: true`). The server also refuses a write tool's call when writes are off (`src/server.ts`).
- `tools/call` `list_sites` with an `authorized_user` file of a well-formed but unregistered client in `GOOGLE_APPLICATION_CREDENTIALS` returned Google's own `invalid_client` as an `isError` result (2026-12-23). The file reached Google's token service and the error reached the caller. `auth.test_mcp_tool` runs this same call after sign-in.

## Read-only, held three ways

1. **Write tools are never listed or run.** `env_overrides` pins `GSC_ALLOW_WRITE` to `false`.
2. **The sign-in asks only for `https://www.googleapis.com/auth/webmasters.readonly`.** Upstream asks for `webmasters` only when writes are on (`src/search-console.ts`).
3. **A wider grant is refused.** The hub keeps a sign-in, and each renewal, only when Google granted no more than that scope.

`capability_tiers` is `["read_only"]`.

## Sign-in

`oauth_pkce`, run by the hub (`auth.oauth.token_format: google_authorized_user_file`), with the member's own Google Desktop OAuth client. No sign-in runs on the machine and no `gcloud` is needed.

- The browser goes to Google with PKCE `S256`, a fresh `state`, `access_type=offline`, `prompt=consent` and `include_granted_scopes=false`, so access given to the same client for another integration is not added to this one. It comes back to a loopback address the member pastes into Pill (`redirect: loopback`, the only kind a Desktop client takes).
- A sign-in Google grants more than the scope above is refused, never kept.
- The hub keeps the tokens and the client secret sealed. It hands the machine that keeps the profile an `authorized_user` credentials JSON (`client_id`, `client_secret`, `refresh_token`), never the access token. The node keeps it with the profile's secrets and writes it to a private `0600` file for a run alone, its path in `GOOGLE_APPLICATION_CREDENTIALS`. The file is removed when the run ends, and the client secret and refresh token are scrubbed from output.
- The server passes the path to `google-auth-library` (`GoogleAuth({ keyFile })` in `dist/search-console.js`), which takes `authorized_user` credentials (`UserRefreshClient`) and renews its own access token at `oauth2.googleapis.com`. With that variable set the server never reads its own saved-login file.
- The hub renews the sign-in too. Once Google refuses it (access removed in the Google Account), the profile is signed out, the machine's copy is taken back, live sessions end and no thread is given the server.
- Profiles are isolated (`xdg_env`), each with its own sign-in.

## Network and data

- `searchconsole.googleapis.com` and `www.googleapis.com` (the Search Console APIs), and `oauth2.googleapis.com` (the server's token renewal). The installed `dist` names no other API host. The only other addresses in it are documentation links and example URLs.
- No telemetry, no update check, no listener, no webhooks.

## Triggers

Read from the source at the pinned version (`dist/tools.js`, `schemas.js`, `search-console.js` and `server.js` of `0.4.0`), 2026-12-26, and from Google's own client (`webmasters` v3, `sitemaps.list`), whose answer the tool passes on unchanged. Not yet run against a live account.

| Trigger | Call | Every | Reads |
|---|---|---|---|
| `sitemaps.changed` | `list_sitemaps` `{siteUrl}` | 3600 s | `sitemap`, by `path`: `errors`, `warnings` |

- **It only reads** (`readOnlyHint: true`), and a failure comes back `isError: true`.
- **Not `lastDownloaded`.** It moves each time Google fetches the file, with nothing wrong, so it is not a watched field. It is in the event.
- **A site with none.** Google's answer leaves `sitemap` out when there is none: the server guards for that elsewhere (`.data.sitemap ?? []`), and `list_sitemaps` passes the answer on as it came. `missing_items_empty` reads that as an empty list, so a site's first sitemap is told as added and the removal of its last as removed.
- **A failure is never an empty list.** The server catches each one and answers `isError: true` with a sentence (`Access denied: ...`, `Google quota or rate limit reached: ...`; `dist/tool-errors.js`), which fails the poll before any list is looked for. Were Google's own `{"error": {...}}` ever passed on as an answer, a missing list beside an `error` fails the poll too.
- **Counts are text** (`"0"`) in Google's client: a filter compares them so.
- **Not search traffic.** It lags two to three days, and needs a date range that a trigger cannot move by itself.

## Re-audit

On a new release: re-read `src/index.ts` (entry points and subcommands), `src/server.ts` and `src/tools.ts` (the write gate and annotations) and `src/search-console.ts` (scopes); re-run the install with `--ignore-scripts` and `tools/list` with writes off and on.

## Windows (2027-01-02)

A thread's session with this server is held in an AppContainer on Windows for as long as it lasts, a local thread's too, and reaches only the hosts its manifest lets it, through Pill's own broker. **That takes the one-time administrator setup** (`pill-node setup-windows-confinement`, [the integration guide](../../../docs/plugins/integration.md#install)): without it every session is refused, with the command to run, and nothing is started. Setup's own check is not held, so it can pass on a machine where sessions still need that.

Checked held that way on Windows 11 Pro 26H2 as a standard user, with Node.js 26.15.1 and the pinned version, installed by the node's own npm path and given a synthetic sign-in: `tools/list` returned 15 tools in 7.7 s, and `list_sites` came back with Google's own refusal of the made-up client (`invalid_client`). Its 5,827 files make each start slower there, as access to them is given and then taken back: about 14 s from the start of a session to the last of it being cleared. When the session closed, nothing of it was left: no process, no access to the install, no profile or run folder. No real sign-in was made there. With no sign-in the server ends with its own `No credentials found`, as it does elsewhere.
