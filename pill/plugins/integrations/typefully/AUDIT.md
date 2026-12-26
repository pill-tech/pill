# Audit: Typefully (`dev.pill.typefully`)

Audited 2026-12-18. The server, its metadata and its client registration were read live from a clean cloud sandbox, signed out.

| | |
|---|---|
| Server | Typefully's own hosted MCP server |
| Address | `https://mcp.typefully.com/mcp` (Streamable HTTP, stateless) |
| Documentation | https://support.typefully.com/en/articles/13128440-typefully-mcp-server (HTTP 200) |
| Provenance | `official_remote_mcp`, badged "Official Remote MCP: closed-source hosted server" |
| License | `LicenseRef-Proprietary-Remote-MCP`: closed source, run by Typefully |
| Install | `remote_mcp`: nothing to download, version or checksum to pin |
| Levels | `read_only` and `standard`; Read-only held by tool annotations |

## Sign-in, verified live

- An unauthenticated `initialize` returns HTTP 401 with `WWW-Authenticate: Bearer resource_metadata="https://mcp.typefully.com/.well-known/oauth-protected-resource", scope="full_access"`.
- That document (HTTP 200) names `resource` `https://mcp.typefully.com/mcp`, exactly the server's address, `authorization_servers` `["https://api.typefully.com"]`, `scopes_supported` `["full_access"]` and `bearer_methods_supported` `["header"]`.
- `https://api.typefully.com/.well-known/oauth-authorization-server` (HTTP 200): `authorization_endpoint` `/oauth2/authorize`, `token_endpoint` `/oauth2/token`, `registration_endpoint` `/oauth2/register`, `code_challenge_methods_supported` `["S256"]`, `token_endpoint_auth_methods_supported` `["none"]`, grants `authorization_code` and `refresh_token`.
- **Dynamic client registration with a loopback redirect: accepted.** `POST /oauth2/register` with `redirect_uris` `["http://127.0.0.1:53682/"]` and `token_endpoint_auth_method` `none` returned HTTP 201: a `client_id`, no secret, the loopback redirect echoed. That client, named "Pill integration audit", was never used to sign in.
- `GET https://mcp.typefully.com/health`: HTTP 200 `{"status":"ok","mode":"http"}`.

`auth.flow` is `remote_mcp_oauth`. The hub keeps each profile's tokens (`oauth_token_set`). Typefully also takes an API key as a bearer token for headless clients; that path is not used.

## Levels: Read-only and Standard

Typefully's OAuth has one scope, `full_access`, so a grant can't be narrowed by scope. Read-only is held by tool annotations (`read_only_enforcement` `tool_annotations`): on a Read-only profile the hub lists and calls only tools annotated `readOnlyHint: true` and never `destructiveHint: true`. Typefully's own plugin (https://github.com/typefully/typefully-plugin) says its server "exposes 26 tools, each with behavior annotations: read-only tools (listing drafts, analytics) are marked as such, and tools with irreversible effects (publishing to a social platform, deleting content) are marked destructive". On team workspaces, the member's own read, write or publish access in Typefully also applies to every call.

## Draft first

Posts reach the member's public social accounts, and a published post can't be unsent. The safety notes and a `tips` entry tell agents to save drafts, show them, and schedule or publish only after the member confirms text, accounts and time. Typefully's own guidance matches: dated drafts "never auto-publish until you confirm".

## Checks

- **Data leaves the workspace.** Drafts, media and comments go to Typefully. `tips` and a safety note say so.
- **Network.** `mcp.typefully.com` (the server) and `api.typefully.com` (its authorization server, where the hub registers, signs in and refreshes tokens).
- **No program, no listener, no webhooks.** What Pill polls is under Triggers.

## Before it is announced

One live check with a Typefully account must record: a Connect through Pill's Settings, the signed-in `tools/list` with annotations, and a Read-only profile that lists drafts but refuses to create, schedule or publish one.

## Triggers

None yet. Typefully does not name its tools.

- **Looked at 2026-12-26, signed out:** its help article and plugin repository (https://github.com/typefully/typefully-plugin, `c265cc2`) say there are 26, that those listing drafts are marked read-only, and name none. The commands in its agent skills are its REST API's.
- Once a signed-in `tools/list` and one answer are read, it can be added. Until then the manifest says nothing of triggers, and never that it has none for good.

## Re-audit

Re-read the `.well-known` documents and the help article whenever Typefully changes its MCP setup; with a signed-in profile, re-check the read-only and destructive annotations. Hosted: nothing for the daily advisory check to track.
