# Fathom: audit

Audited 2026-12-18. Every address below was read live from a clean cloud sandbox, without signing in.

| | |
|---|---|
| Tier | `official_remote_mcp`: closed-source hosted server, badged as such |
| Server | `https://api.fathom.ai/mcp` (Fathom's own hosted MCP, for the Fathom AI meeting notetaker) |
| License | `LicenseRef-Proprietary-Remote-MCP` |
| Install | `remote_mcp`: nothing to download, so no version or checksum to pin; `no_auto_update: true` |
| Runs | `hub_direct`: the hub calls the hosted server itself; nothing runs or listens on a node |
| Sign-in | `remote_mcp_oauth`: OAuth 2.1 with PKCE; the hub registers a public client itself (dynamic registration), so there is nothing to paste; tokens kept per profile (`oauth_token_set`) |
| Category | `files_documents` / `docs_knowledge` |

## Provenance

Fathom's documentation (https://developers.fathom.ai/mcp-docs) names this address: "**MCP server URL:** `https://api.fathom.ai/mcp`", then "authenticate to access your meeting data". This is Fathom the meeting notetaker (fathom.ai, fathom.video), not Fathom HQ, an unrelated financial reporting product whose server is at `api.fathom.dev`.

## OAuth, verified live

- `POST https://api.fathom.ai/mcp` (MCP `initialize`, no token): HTTP 401, `WWW-Authenticate: Bearer resource_metadata="https://api.fathom.ai/.well-known/oauth-protected-resource/mcp"`.
- `GET https://api.fathom.ai/.well-known/oauth-protected-resource/mcp`: HTTP 200, `resource` `https://api.fathom.ai/mcp`, `authorization_servers` `["https://api.fathom.ai"]`, `scopes_supported` `["mcp"]`.
- `GET https://api.fathom.ai/.well-known/oauth-authorization-server`: HTTP 200, `issuer` `https://api.fathom.ai`, `authorization_endpoint` `https://fathom.video/mcp/oauth/authorize`, `token_endpoint` `https://api.fathom.ai/mcp/oauth/token`, `registration_endpoint` `https://api.fathom.ai/mcp/oauth/register`, `code_challenge_methods_supported` `["S256"]`, `response_types_supported` `["code"]`, `token_endpoint_auth_methods_supported` `["none"]`.
- `https://mcp.fathom.ai` and `https://api.fathom.video` do not resolve, so no other address is in use.

## Access levels

`capability_tiers` is `["read_only", "standard"]`. Fathom's one `mcp` scope grants the whole server, so Read-only is held by tool annotations (`read_only_enforcement: tool_annotations`): only tools marked `readOnlyHint: true` and never `destructiveHint: true` are listed or called. Fathom describes the server as reading the meetings the user can already view in Fathom ("MCP doesn't open up any new data"). Standard sees every tool.

Fathom includes MCP with Premium and paid Team plans; free accounts get a 30-day trial, after which up to 5 free users per work email domain keep access.

## Data and network

- **Data leaves the workspace.** Every call goes to Fathom's servers and acts as the signed-in user. The `tips` and `agent_hints.safety_notes` say so.
- **Network.** `api.fathom.ai` (the server, registration and tokens) and `fathom.video` (the sign-in page).
- **No program, no webhooks.** A remote MCP runs nothing on a node. What Pill polls is under Triggers. Nothing is registered with the vendor to call back in.
- **No telemetry.** The hub sends only the MCP calls an agent makes and the OAuth requests a sign-in needs.

## Accounts for a live sign-in

A Fathom account on a Premium or paid Team plan, or within the free 30-day trial. No sign-in was made during the audit and no client was registered, so nothing was left behind.

## Triggers

None yet. What `list_meetings` answers is not documented.

- **Looked at 2026-12-26, signed out:** Fathom's tools page (https://developers.fathom.ai/mcp-docs/tools) names the tool and describes its filters in words. It gives no argument names, no order and no answer.
- Once a signed-in `tools/list` and one answer are read, it can be added. Until then the manifest says nothing of triggers, and never that it has none for good.

## Re-audit

Re-read the protected resource and authorization server metadata when Fathom changes its MCP docs or scopes.
