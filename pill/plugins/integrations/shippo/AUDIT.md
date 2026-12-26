# Audit: Shippo (`dev.pill.shippo`)

Audited 2026-12-18. Every check ran in a clean cloud sandbox with no account and no token.

## Upstream and provenance

| | |
|---|---|
| Server | Shippo's own hosted MCP server, `https://mcp.shippo.com/` (Streamable HTTP) |
| Publisher | Shippo (Popout, Inc.); listed in the MCP Registry as `com.shippo/shippo-mcp` |
| Documentation | https://docs.goshippo.com/guides/mcp-server-setup (the `setup_url`) and https://docs.goshippo.com/guides/mcp-server |
| Tier | `official_remote_mcp`, badged "Official Remote MCP: closed-source hosted server" |
| License | `LicenseRef-Proprietary-Remote-MCP`: closed source, run by Shippo. The npm bridge `@shippo/shippo-mcp` only forwards to this server, so it is not used |
| Install | `remote_mcp`: nothing is downloaded, so there is no version or checksum to pin |

## Live checks (2026-12-18, 22:47 UTC)

| Check | Result |
|---|---|
| `POST https://mcp.shippo.com/` (MCP `initialize`, no token) | **HTTP 401**, `{"error": {"code": -32001, "message": "Missing Bearer token"}}` |
| Its challenge | `Bearer realm="shippo-mcp", ..., resource_metadata="https://mcp.shippo.com/.well-known/oauth-protected-resource"`, sent as `x-amzn-remapped-www-authenticate` (the API gateway renames the header) |
| RFC 9728 `/.well-known/oauth-protected-resource` | **HTTP 200**: `resource` `https://mcp.shippo.com`, `authorization_servers` `["https://goshippo.com"]`, `scopes_supported` `["*"]` |
| RFC 8414 `https://goshippo.com/.well-known/oauth-authorization-server` | **HTTP 200**: `issuer` `https://goshippo.com` (exact match), `authorization_endpoint` `/oauth/authorize`, `token_endpoint` `/oauth/access_token`, **`registration_endpoint` `/oauth/clients`** (RFC 7591), `code_challenge_methods_supported` `["S256"]`, `token_endpoint_auth_methods_supported` `["none"]` |
| `POST https://mcp.shippo.com/mcp` | HTTP 403 from the gateway: the server lives at the root, not under `/mcp` |

- **How the hub finds the metadata.** The standard `WWW-Authenticate` header is not there (renamed by the gateway), so the hub falls back to `/.well-known/oauth-protected-resource` at the root, which answers. The declared `resource` `https://mcp.shippo.com` is the root address; `remote_mcp_url` is written `https://mcp.shippo.com/`, the same address with its root path.
- **Client.** `auto` registration: the server offers dynamic client registration and public clients (`none`), so the sign-in registers a public PKCE client with a loopback redirect. Nothing else is asked of the member.

## Access levels

- **Scopes.** Shippo offers one scope, `*`, so a sign-in cannot be narrowed. `read_only_enforcement` is `tool_annotations`: on a Read-only grant only tools Shippo marks `readOnlyHint: true` (and not destructive) are offered; the hub hides and refuses the rest.
- **Live account.** Shippo's documentation says the hosted server works on the member's live account and that buying labels is charged. A tip and the first safety note say so, and tell agents to confirm carrier, service, price and address before a purchase (an instruction, not a gate).
- **Tool list.** The tool list is only returned to a signed-in client, so which tools Shippo marks read-only can only be confirmed with an account. Until then, if Shippo marks none, a Read-only grant offers no tools (it fails closed, never open).
- **Webhooks.** Shippo's tools can manage the account's own webhooks. Pill never receives webhooks; a safety note tells agents never to create or change them.

## Runtime review

- `hub_direct`: no program runs on any machine and nothing listens.
- Profiles are `oauth_token_set`: each profile keeps its own tokens.
- `permissions.network`: `mcp.shippo.com` (the server) and `goshippo.com` (sign-in, token and registration endpoints).
- No telemetry of Pill's own.

## Triggers

None yet. A parcel's tracking is not a tool of its own: this server lists `shippo_list_tools`, `shippo_describe_tool`, `shippo_read_execute_tool` and `shippo_write_execute_tool`, and tracking (`GetTrack`) runs through `shippo_read_execute_tool`. Pill refuses a trigger whose tool's name says it runs or changes something (`writes_by_name`). Shippo also charges for tracking a parcel whose label it did not sell. Looked for on 2026-12-26.
