# Granola: audit

Audited 2026-12-18. Every address below was read live from a clean cloud sandbox, without signing in.

| | |
|---|---|
| Tier | `official_remote_mcp`: closed-source hosted server, badged as such |
| Server | `https://mcp.granola.ai/mcp` (Granola's own hosted MCP) |
| License | `LicenseRef-Proprietary-Remote-MCP` |
| Install | `remote_mcp`: nothing to download, so no version or checksum to pin; `no_auto_update: true` |
| Runs | `hub_direct`: the hub calls the hosted server itself; nothing runs or listens on a node |
| Sign-in | `remote_mcp_oauth`: OAuth 2.1 with PKCE; the hub registers a public client itself (dynamic registration), so there is nothing to paste; tokens kept per profile (`oauth_token_set`) |
| Category | `files_documents` / `docs_knowledge` |

## Provenance

Granola's documentation (https://docs.granola.ai/help-center/sharing/integrations/mcp) names this address: "Add `https://mcp.granola.ai/mcp` as a custom MCP connection," over Streamable HTTP with OAuth. The same page lists each tool as read-only or not, and what each plan reaches.

## OAuth, verified live

- `POST https://mcp.granola.ai/mcp` (MCP `initialize`, no token): HTTP 401, `WWW-Authenticate: Bearer resource_metadata="https://mcp.granola.ai/.well-known/oauth-protected-resource"`.
- `GET https://mcp.granola.ai/.well-known/oauth-protected-resource`: HTTP 200, `resource` `https://mcp.granola.ai/mcp`, `authorization_servers` `["https://mcp-auth.granola.ai"]`, `scopes_supported` `["mcp"]`, `bearer_methods_supported` `["header"]`.
- `GET https://mcp-auth.granola.ai/.well-known/oauth-authorization-server`: HTTP 200, `issuer` `https://mcp-auth.granola.ai`, `authorization_endpoint` `/oauth2/authorize`, `token_endpoint` `/oauth2/token`, `registration_endpoint` `/oauth2/register`, `revocation_endpoint` `/oauth2/revoke`, `client_id_metadata_document_supported` `true`, `code_challenge_methods_supported` `["S256"]`, `response_types_supported` `["code"]`, `token_endpoint_auth_methods_supported` includes `none`.

## Access levels

`capability_tiers` is `["read_only", "standard"]`. Granola has no read-only scope below Enterprise admin controls, so Read-only is held by tool annotations (`read_only_enforcement: tool_annotations`). Granola documents `search_meetings`, `search_transcripts`, `get_meetings`, `get_meeting_transcript`, `get_meeting_attachment`, `list_meeting_folders` and `list_templates` as read-only; its note-editing, folder, import and sharing tools are not. Standard sees every tool; the agent hints ask for confirmation before edits or shares.

Plans limit what any level reaches: the free Basic plan reaches personal and public notes from the last 30 days, without transcripts or editing; Business reaches everything; on Enterprise, workspace admins choose.

## Data and network

- **Data leaves the workspace.** Every call goes to Granola's servers and acts as the signed-in user. The `tips` and `agent_hints.safety_notes` say so.
- **Network.** `mcp.granola.ai` (the server) and `mcp-auth.granola.ai` (sign-in, registration and tokens).
- **No program, no webhooks.** A remote MCP runs nothing on a node. What Pill polls is under Triggers. Nothing is registered with the vendor to call back in.
- **No telemetry.** The hub sends only the MCP calls an agent makes and the OAuth requests a sign-in needs.

## Accounts for a live sign-in

Any Granola account signs in; transcripts and full history need a paid plan. No sign-in was made during the audit and no client was registered, so nothing was left behind.

## Triggers

None yet. What `search_meetings` takes and answers is not documented.

- **Looked at 2026-12-26, signed out:** Granola's MCP page names the tool as read-only and says what it searches by, in words. It gives no argument names and no answer, and `list_meetings` is no longer listed.
- Once a signed-in `tools/list` and one answer are read, it can be added. Until then the manifest says nothing of triggers, and never that it has none for good.

## Re-audit

Re-read the protected resource and authorization server metadata when Granola changes its MCP docs or scopes.
