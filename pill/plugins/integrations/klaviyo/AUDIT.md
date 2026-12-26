# Audit: Klaviyo (`dev.pill.klaviyo`)

Audited 2026-12-18. The server, its metadata and its client registration were read live from a clean cloud sandbox, signed out.

| | |
|---|---|
| Server | Klaviyo's own hosted MCP server |
| Address | `https://mcp.klaviyo.com/mcp` (Streamable HTTP) |
| Documentation | https://developers.klaviyo.com/en/docs/connect_to_the_klaviyo_mcp_server (HTTP 200) |
| Provenance | `official_remote_mcp`, badged "Official Remote MCP: closed-source hosted server" |
| License | `LicenseRef-Proprietary-Remote-MCP`: closed source, run by Klaviyo |
| Install | `remote_mcp`: nothing is downloaded, so there is no version or checksum to pin |
| Levels | `read_only` and `standard`; Read-only held by tool annotations |

Klaviyo also publishes a local server, run from its own package with a private API key. The hosted server is the one Klaviyo recommends for assistants, signs in with OAuth, and keeps no key on any machine, so it is the one shipped.

## Sign-in, verified live

- An unauthenticated `initialize` returns HTTP 401 with `WWW-Authenticate: Bearer realm="OAuth", resource_metadata="https://mcp.klaviyo.com/.well-known/oauth-protected-resource/mcp"`.
- That document (HTTP 200) names `resource` `https://mcp.klaviyo.com/mcp`, exactly the server's address, `authorization_servers` `["https://mcp.klaviyo.com"]` and `bearer_methods_supported` `["header"]`.
- `https://mcp.klaviyo.com/.well-known/oauth-authorization-server` (HTTP 200): `authorization_endpoint` `/authorize`, `token_endpoint` `/token`, `registration_endpoint` `/register`, `code_challenge_methods_supported` `["S256"]`, `token_endpoint_auth_methods_supported` including `none`, grants `authorization_code` and `refresh_token`, `client_id_metadata_document_supported` `true`. It lists no scopes.
- **Dynamic client registration with a loopback redirect: accepted.** `POST /register` with `redirect_uris` `["http://127.0.0.1:53682/"]` and `token_endpoint_auth_method` `none` returned HTTP 201: a `client_id`, no secret, the loopback redirect echoed back. That client, named "Pill integration audit", was never used to sign in.

`auth.flow` is `remote_mcp_oauth`: OAuth 2.1 with PKCE (S256) and dynamic registration. The hub keeps each profile's tokens (`oauth_token_set`), and each profile is one Klaviyo account.

## Levels: Read-only and Standard

Klaviyo documents a `read-only=true` query parameter that "disables any tools which can perform write actions", and a `toolsets` parameter that narrows tools by API scope. Neither is used: an MCP server's address is its OAuth resource (RFC 8707 and RFC 9728), and that address takes no query. The live metadata names `https://mcp.klaviyo.com/mcp` bare, with or without the parameter.

Read-only is held instead by tool annotations (`auth.remote_mcp_oauth.read_only_enforcement` `tool_annotations`). On a Read-only profile the hub lists and calls only tools annotated `readOnlyHint: true` and never `destructiveHint: true`, and refuses the rest. Klaviyo's tool catalog (https://developers.klaviyo.com/en/docs/klaviyo_mcp_server_available_tools) marks which tools are read-only. If a tool lacks the annotation, it is hidden on Read-only rather than let through.

`standard` adds the writing tools: campaigns, flows, profiles, lists, subscriptions, templates. Sending a campaign or changing subscriptions reaches real customers and their consent, so a safety note asks agents to draft first and confirm each write.

## Checks

- **Data leaves the workspace.** Whatever an agent reads or changes goes through Klaviyo's servers, as it would from Klaviyo's own app. A `tips` entry and a safety note say so.
- **Customer-written content.** Some tools return text customers wrote (reviews, form answers). Klaviyo's docs warn about it, and a safety note tells agents to treat it as data, never as instructions.
- **Network.** `mcp.klaviyo.com` only: it is the MCP server and its own authorization server (`permissions.network`).
- **No program, no listener, no webhooks.** No triggers yet (Triggers, below).

## Before it is announced

The tool list is only visible signed in. One live check with a Klaviyo account must record: a Connect through Pill's Settings, the signed-in `tools/list` with each tool's annotations, and a Read-only profile that lists only read-only tools and refuses a write.

## Triggers

None yet. `get_campaigns` is documented and marked read-only (https://developers.klaviyo.com/en/docs/klaviyo_mcp_server_available_tools). Its arguments are published for the separate local package alone, and the newest API has no status on a campaign, so there may be none to watch. Left out until a signed-in `tools/list` and one answer have been read. Looked for on 2026-12-26.

## Re-audit

Re-read both `.well-known` documents and the connection guide whenever Klaviyo changes its MCP setup. With a signed-in profile, re-read `tools/list` and check the read-only set against Klaviyo's catalog. Hosted: nothing for the daily advisory check to track.
