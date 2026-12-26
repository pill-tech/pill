# Close CRM: audit

Audited 2026-12-18. Every address below was read live from a clean cloud sandbox, without signing in.

| | |
|---|---|
| Tier | `official_remote_mcp`: closed-source hosted server, badged as such |
| Server | `https://mcp.close.com/mcp` (Close's own hosted MCP) |
| License | `LicenseRef-Proprietary-Remote-MCP` |
| Install | `remote_mcp`: nothing to download, so no version or checksum to pin; `no_auto_update: true` |
| Runs | `hub_direct`: the hub calls the hosted server itself; nothing runs or listens on a node |
| Sign-in | `remote_mcp_oauth`: OAuth 2.1 with PKCE; the hub registers a public client itself (dynamic registration), so there is nothing to paste; tokens kept per profile (`oauth_token_set`) |
| Category | `business_finance` / `marketing_web_customers` |

## Provenance

Close's documentation (https://help.close.com/integrations/close-mcp-server) names this address: "The MCP server URL is `https://mcp.close.com/mcp` and has \"HTTP Streamable\" and \"OAuth 2.0 Dynamic Client Registration (DCR)\" support." Its tool reference (https://developer.close.com/mcp/tools) lists the tools per scope, each scope including the ones below it.

## OAuth, verified live

- `POST https://mcp.close.com/mcp` (MCP `initialize`, no token): HTTP 401, `WWW-Authenticate: Bearer error="invalid_token", ..., resource_metadata="https://mcp.close.com/.well-known/oauth-protected-resource/mcp"`.
- `GET https://mcp.close.com/.well-known/oauth-protected-resource/mcp`: HTTP 200, `resource` `https://mcp.close.com/mcp`, `authorization_servers` `["https://api.close.com"]`, `scopes_supported` `["mcp.read", "mcp.write_destructive", "mcp.write_safe", "offline_access"]`, `bearer_methods_supported` `["header"]`.
- `GET https://api.close.com/.well-known/oauth-authorization-server`: HTTP 200, `issuer` `https://api.close.com`, `authorization_endpoint` `https://app.close.com/oauth2/authorize/`, `token_endpoint` `/oauth2/token/`, `registration_endpoint` `/oauth2/register/`, `revocation_endpoint` `/oauth2/revoke/`, `code_challenge_methods_supported` `["S256"]`, `token_endpoint_auth_methods_supported` includes `none`. (The same path on `mcp.close.com` redirects there; the hub reads the issuer's own address and never follows a redirect.)

## Access levels

`capability_tiers` is `["read_only", "standard", "admin"]`, mapped one to one onto Close's own scopes:

| Level | Scopes asked for | What Close allows |
|---|---|---|
| Read-only | `mcp.read`, `offline_access` | search, fetch and aggregate; no changes |
| Standard | adds `mcp.write_safe` | create and update leads, contacts, opportunities, tasks, notes and more |
| Admin | adds `mcp.write_destructive` | deletes, merges, cancelling sends and bulk task changes |

`read_only_enforcement` is `both`: a Read-only profile signs in with the read scope alone, and the hub also lists only tools marked read-only. Close itself refuses a tool outside the granted scope.

## Data and network

- **Data leaves the workspace.** Every call goes to Close's servers and acts as the signed-in user. The `tips` and `agent_hints.safety_notes` say so.
- **Network.** `mcp.close.com` (the server), `api.close.com` (registration and tokens) and `app.close.com` (the sign-in page).
- **No program, no webhooks.** A remote MCP runs nothing on a node. No triggers yet (Triggers, below). Nothing is registered with the vendor to call back in.
- **No telemetry.** The hub sends only the MCP calls an agent makes and the OAuth requests a sign-in needs.

## Accounts for a live sign-in

Any Close user account; a Close trial is enough to sign in. No sign-in was made during the audit and no client was registered, so nothing was left behind.

## Triggers

None yet. `find_activities` is documented (https://developer.close.com/mcp/tools): no argument is needed and the newest come first. Not published: where the rows are in the answer. One signed-in call settles it. `find_opportunities` cannot sort by change. Left out until a signed-in `tools/list` and one answer have been read. Looked for on 2026-12-26.

## Re-audit

Re-read the protected resource and authorization server metadata when Close changes its MCP docs or scopes.
