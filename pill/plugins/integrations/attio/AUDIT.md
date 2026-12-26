# Attio: audit

Audited 2026-12-18. Every address below was read live from a clean cloud sandbox, without signing in.

| | |
|---|---|
| Tier | `official_remote_mcp`: closed-source hosted server, badged as such |
| Server | `https://mcp.attio.com/mcp` (Attio's own hosted MCP) |
| License | `LicenseRef-Proprietary-Remote-MCP` |
| Install | `remote_mcp`: nothing to download, so no version or checksum to pin; `no_auto_update: true` |
| Runs | `hub_direct`: the hub calls the hosted server itself; nothing runs or listens on a node |
| Sign-in | `remote_mcp_oauth`: OAuth 2.1 with PKCE; the hub registers a public client itself (dynamic registration), so there is nothing to paste; tokens kept per profile (`oauth_token_set`) |
| Category | `business_finance` / `marketing_web_customers` |

## Provenance

Attio's documentation (https://docs.attio.com/mcp/overview) names this address: "add `https://mcp.attio.com/mcp` as a remote MCP server and complete the OAuth authentication when prompted."

## OAuth, verified live

- `POST https://mcp.attio.com/mcp` (MCP `initialize`, no token): HTTP 401, `WWW-Authenticate: Bearer resource_metadata="https://mcp.attio.com/.well-known/oauth-protected-resource", scope="openid offline_access mcp"`.
- `GET https://mcp.attio.com/.well-known/oauth-protected-resource`: HTTP 200, `resource` `https://mcp.attio.com/mcp`, `authorization_servers` `["https://app.attio.com"]`, `scopes_supported` `["openid", "offline_access", "mcp"]`, `bearer_methods_supported` `["header"]`.
- `GET https://app.attio.com/.well-known/oauth-authorization-server`: HTTP 200, `issuer` `https://app.attio.com`, `authorization_endpoint` `/oidc/authorize`, `token_endpoint` `/oidc/token`, `registration_endpoint` `/oauth/register`, `revocation_endpoint` `/oidc/revoke`, `code_challenge_methods_supported` `["S256"]`, `response_types_supported` `["code"]`, `token_endpoint_auth_methods_supported` includes `none`.

## Access levels

`capability_tiers` is `["read_only", "standard"]`. Attio's one `mcp` scope grants the whole server, so Read-only is held by tool annotations (`read_only_enforcement: tool_annotations`): only tools marked `readOnlyHint: true` and never `destructiveHint: true` are listed or called. Attio's docs group its read tools (`list-records`, `get-records-by-ids`, `get-note-body`, `get-call-recording`, `list-tasks` and others) apart from writes such as `create-record`, `create-note`, `update-data-model` and `delete-task`. Standard sees every tool; the agent hints ask for confirmation before writes, and for each data-model change or delete.

## Data and network

- **Data leaves the workspace.** Every call goes to Attio's servers and acts as the signed-in user. The `tips` and `agent_hints.safety_notes` say so.
- **Network.** `mcp.attio.com` (the server) and `app.attio.com` (sign-in, registration and tokens).
- **No program, no webhooks.** A remote MCP runs nothing on a node. No triggers yet (Triggers, below). Nothing is registered with the vendor to call back in.
- **No telemetry.** The hub sends only the MCP calls an agent makes and the OAuth requests a sign-in needs.

## Accounts for a live sign-in

Any Attio workspace member account; Attio's free plan is enough to sign in. No sign-in was made during the audit and no client was registered, so nothing was left behind.

## Triggers

None yet. `list-records` and `list-tasks` are documented (https://docs.attio.com/mcp/overview). Not published: the names of the object and sort arguments, which differ from the REST API's, and where the rows are in the answer. Left out until a signed-in `tools/list` and one answer have been read. Looked for on 2026-12-26.

## Re-audit

Re-read the protected resource and authorization server metadata when Attio changes its MCP docs or scopes.
