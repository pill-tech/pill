# HubSpot: audit

Audited 2026-12-18. Every address below was read live from a clean cloud sandbox, without signing in.

| | |
|---|---|
| Tier | `official_remote_mcp`: closed-source hosted server, badged as such |
| Server | `https://mcp.hubspot.com` (HubSpot's own hosted MCP, generally available) |
| License | `LicenseRef-Proprietary-Remote-MCP` |
| Install | `remote_mcp`: nothing to download, so no version or checksum to pin; `no_auto_update: true` |
| Runs | `hub_direct`: the hub calls the hosted server itself; nothing runs or listens on a node |
| Sign-in | `remote_mcp_oauth` with the member's own MCP connector (`byo_client`): client ID and secret, PKCE, redirect `http://localhost:51129/callback` |
| Category | `business_finance` / `marketing_web_customers` |

## Provenance

HubSpot's docs name this address for every client: "connect your client to the HubSpot MCP server at `https://mcp.hubspot.com` using the connector's OAuth credentials" (https://developers.hubspot.com/docs/apps/developer-platform/build-apps/create-a-custom-mcp-connector). HubSpot announced the server as generally available in its developer changelog. It is separate from HubSpot's developer MCP server, which builds apps and is not used here.

## OAuth, verified live

- `POST https://mcp.hubspot.com` (MCP `initialize`, no token): HTTP 401, `WWW-Authenticate: Bearer resource_metadata="https://mcp.hubspot.com/.well-known/oauth-protected-resource"`. `https://mcp.hubspot.com/mcp` answers 404, so the root is the server.
- `GET https://mcp.hubspot.com/.well-known/oauth-protected-resource`: HTTP 200, `resource` `https://mcp.hubspot.com`, `authorization_servers` `["https://mcp.hubspot.com"]`, `scopes_supported` `[]`.
- `GET https://mcp.hubspot.com/.well-known/oauth-authorization-server`: HTTP 200, `issuer` `https://mcp.hubspot.com`, `authorization_endpoint` `/oauth/authorize/user`, `token_endpoint` `/oauth/v3/token`, `code_challenge_methods_supported` `["S256"]`, `token_endpoint_auth_methods_supported` `["client_secret_post"]`, no `registration_endpoint`.

With no dynamic registration and a confidential client required, the member makes an MCP connector in their own HubSpot account (Development, then MCP Connectors) and pastes its client ID and secret. The secret is kept by the hub and sent with `client_secret_post`, as the server asks. The connector's redirect URL is `http://localhost:51129/callback`; HubSpot's docs show loopback redirects in use (MCP Inspector's `http://localhost:6274/...`).

## Access levels

`capability_tiers` is `["read_only", "standard"]`. HubSpot advertises no scopes and grants the connector what the signed-in user may do, so scopes cannot narrow a grant. Read-only is held by tool annotations (`read_only_enforcement: tool_annotations`): the hub lists and calls only tools HubSpot marks `readOnlyHint: true` and never `destructiveHint: true`. Standard sees every tool, and the agent hints ask for confirmation before any create or update. No Admin level is offered.

## Data and network

- **Data leaves the workspace.** Every call goes to HubSpot's servers and acts as the signed-in user, within that user's HubSpot permissions. The `tips` and `agent_hints.safety_notes` say so.
- **Network.** `mcp.hubspot.com` only: the server, its metadata and its token endpoint all live there.
- **No program, no webhooks.** A remote MCP runs nothing on a node. No triggers yet (Triggers, below). Nothing is registered with the vendor to call back in.
- **No telemetry.** The hub sends only the MCP calls an agent makes and the OAuth requests a sign-in needs.

## Accounts for a live sign-in

Any HubSpot account where the member can open Development and create an MCP connector; HubSpot's free CRM is enough to sign in. No sign-in was made during the audit and no connector was created.

## Triggers

None yet. `search_crm_objects` is documented and can sort (https://developers.hubspot.com/docs/apps/developer-platform/build-apps/remote-mcp-server-tools). Not published: how it takes its filters and sort. Without the sort, REST gives the oldest records first, so a plain call is no feed. Left out until a signed-in `tools/list` and one answer have been read. Looked for on 2026-12-26.

## Re-audit

Re-read the protected resource and authorization server metadata when HubSpot changes its MCP docs, and switch to dynamic registration if HubSpot starts offering it.
