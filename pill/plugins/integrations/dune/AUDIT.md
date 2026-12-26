# Dune: audit

Audited 2026-12-18. Every endpoint below was read live from a clean cloud sandbox, signed out.

| | |
|---|---|
| Tier | `official_remote_mcp`: closed-source hosted server, badged as such |
| Server | `https://api.dune.com/mcp/v1` (Dune's own hosted server) |
| License | `LicenseRef-Proprietary-Remote-MCP` |
| Install | `remote_mcp`: nothing to install; the hub calls the hosted server itself (`hub_direct`), `no_auto_update: true` |
| Sign-in | `remote_mcp_oauth`: OAuth 2.1, PKCE (S256), dynamic client registration |
| Levels | `read_only` and `standard`; Read-only held by tool annotations (`read_only_enforcement: "tool_annotations"`) |
| Category | `research_data` / `notebooks_data` |

Dune's documentation (`https://dune.com/docs/docs/agents/mcp`, HTTP 200) calls this "Dune's official, hosted MCP server", running over Streamable HTTP. Dune retired its separate docs server at `https://docs.dune.com/mcp`.

### Sign-in, verified live (2026-12-18)

An unauthenticated MCP `initialize` returns HTTP 401 with a `WWW-Authenticate: Bearer` challenge naming its metadata at `https://api.dune.com/.well-known/oauth-protected-resource/mcp/v1`.

- **Protected resource metadata (RFC 9728):** HTTP 200, `resource` `https://api.dune.com/mcp/v1`, `authorization_servers` `["https://dune.com/oauth/mcp"]`, `scopes_supported` `["mcp:dune:full"]`.
- **Authorization server metadata (RFC 8414):** `https://dune.com/.well-known/oauth-authorization-server/oauth/mcp`, HTTP 200, `issuer` `https://dune.com/oauth/mcp` (matches exactly), authorization, token and registration endpoints under `https://dune.com/oauth/mcp/`, `token_endpoint_auth_methods_supported` `["none"]`, Client ID Metadata Documents also accepted, `code_challenge_methods_supported` `["S256"]`.
- **Dynamic client registration (RFC 7591):** a public client with the loopback redirect `http://127.0.0.1:53682/` was accepted (HTTP 201, a `client_id` issued). The client was never used to sign in.

## Read-only by tool annotations

Dune has one scope, `mcp:dune:full`, so a Read-only grant can't be held by scope. Dune's documentation lists every tool with its access, and says that column "comes from the annotations that the server sends with each tool": discovery (`searchDocs`, `searchTables`, `listBlockchains`, `searchTablesByContractAddress`, `getTableSize`), saved query reads (`getDuneQuery`, `searchDuneQueries`, `getExecutionResults`, `getLatestQueryResult`), `getUsage` and other getters are Read. `createAndExecuteQuery`, `createDuneQuery` and `executeQueryById` are Write; updates, archives and deletes are Destructive.

So on Read-only an agent finds tables and reads saved results but can't run a new query, which saves a query to the member's account and spends credits. The first `setup_steps` entry says so.

## Credits

Running queries and refreshing materialized views use the member's Dune credits. `tips` and `safety_notes` say so, and point agents to `getUsage` and `getLatestQueryResult` (no new run).

## Privacy and safety

- **No telemetry, no webhooks.** Nothing is installed or run locally, Pill registers no inbound endpoint, and no event is pushed to Pill: every call is a request the hub makes to the server above.
- **Network.** `permissions.network` lists only the hosts the server and its sign-in use: `api.dune.com`, `dune.com`.
- **Updates.** The server is hosted and changes on the vendor's schedule. Its tool list is read live at every connection; Pill pins no version.

## Triggers

One poll every 900 s: `query.result_changed`, `getLatestQueryResult` `{query_id, limit: 1}`; `executionId` and `state` are watched. Read from Dune's own documentation and Dune's own CLI, which calls this same tool ([`cmd/query/results.go`](https://github.com/duneanalytics/cli/blob/v0.1.28/cmd/query/results.go), `result_preview.go` and their tests, `v0.1.28`, read 2026-12-26). Not called signed in.

- **It never runs a query.** Dune marks the tool Read: it fetches the stored result "without running the query", and the CLI says this "starts no execution and uses no execution credits". No trigger here names `executeQueryById` or `createAndExecuteQuery`.
- **One row.** Dune's REST API says reading a result can cost credits by its size, and the MCP documentation does not say either way, so a poll asks for one row (`limit: 1`). `resultMetadata.totalRowCount` says how many there are.
- **No stored result yet** is an answer with a `notice` and no `executionId`: the first one stored is then a change. Editing the query's SQL does the same the other way.
- **Rows can be withheld** (licensed data): `notice` says why, and the change is still told.
- **Read-only.** Dune's documentation says its Read marks are the annotations the server sends; the hub checks them again before it calls.

## Known gaps

- The signed-in `tools/list` and its annotations have not been read yet; that needs a Dune account. The access per tool above is Dune's own documentation of its annotations.
