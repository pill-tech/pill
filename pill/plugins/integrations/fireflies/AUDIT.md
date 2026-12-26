# Fireflies: audit

Audited 2026-12-18. Every address below was read live from a clean cloud sandbox, without signing in.

| | |
|---|---|
| Tier | `official_remote_mcp`: closed-source hosted server, badged as such |
| Server | `https://api.fireflies.ai/mcp` (Fireflies' own hosted MCP) |
| License | `LicenseRef-Proprietary-Remote-MCP` |
| Install | `remote_mcp`: nothing to download, so no version or checksum to pin; `no_auto_update: true` |
| Runs | `hub_direct`: the hub calls the hosted server itself; nothing runs or listens on a node |
| Sign-in | `remote_mcp_oauth`: OAuth 2.1 with PKCE; the hub registers a public client itself (dynamic registration), so there is nothing to paste; tokens kept per profile (`oauth_token_set`) |
| Category | `files_documents` / `docs_knowledge` |

## Provenance

Fireflies's documentation (https://docs.fireflies.ai/getting-started/mcp-configuration) names this address: "The remote server URL is https://api.fireflies.ai/mcp which uses OAuth with your Fireflies account." Its tool reference (https://docs.fireflies.ai/mcp-tools/overview) marks each tool Read or Write.

## OAuth, verified live

- `POST https://api.fireflies.ai/mcp` (MCP `initialize`, no token): HTTP 401, `WWW-Authenticate: Bearer error="invalid_token", error_description="Missing Authorization header", resource_metadata="https://api.fireflies.ai/.well-known/oauth-protected-resource/mcp"`.
- `GET https://api.fireflies.ai/.well-known/oauth-protected-resource/mcp`: HTTP 200, `resource` `https://api.fireflies.ai/mcp`, `authorization_servers` `["https://api.fireflies.ai/"]`, `scopes_supported` `["profile", "email", "meetings.upload", "askfred.read", "askfred.write"]`.
- `GET https://api.fireflies.ai/.well-known/oauth-authorization-server`: HTTP 200, `issuer` `https://api.fireflies.ai/`, `authorization_endpoint` `/authorize`, `token_endpoint` `/token`, `registration_endpoint` `/register`, `revocation_endpoint` `/revoke`, `client_id_metadata_document_supported` `true`, `code_challenge_methods_supported` `["S256"]`, `response_types_supported` `["code"]`, `token_endpoint_auth_methods_supported` includes `none`.

## Access levels

`capability_tiers` is `["read_only", "standard"]`. Fireflies' scopes cover uploads and AskFred, not reading transcripts or sharing meetings, so they cannot hold a Read-only line. Read-only is held by tool annotations (`read_only_enforcement: tool_annotations`): only tools marked `readOnlyHint: true` and never `destructiveHint: true` are listed or called. Fireflies' reference marks transcript, summary, search, channel and analytics tools as Read, and `fireflies_share_meeting`, `fireflies_revoke_meeting_access`, `fireflies_create_upload_url`, soundbite creation and `fred_session_create` as Write. Standard sees every tool; the agent hints ask for confirmation before sharing (with every recipient named) or uploading.

## Data and network

- **Data leaves the workspace.** Every call goes to Fireflies's servers and acts as the signed-in user. The `tips` and `agent_hints.safety_notes` say so.
- **Network.** `api.fireflies.ai` only: the server, sign-in, registration and tokens all live there.
- **No program, no webhooks.** A remote MCP runs nothing on a node. What Pill polls is under Triggers. Nothing is registered with the vendor to call back in.
- **No telemetry.** The hub sends only the MCP calls an agent makes and the OAuth requests a sign-in needs.

## Accounts for a live sign-in

Any Fireflies account; the free plan is enough to sign in, though the tools listed vary by plan. No sign-in was made during the audit and no client was registered, so nothing was left behind.

## Triggers

None yet. In what order `fireflies_get_transcripts` lists meetings, and where in its answer they are, is not documented.

- **Looked at 2026-12-26, signed out:** Fireflies' tool reference documents every argument (`fromDate`, `limit` of at most 50, `format: "json"`). It gives no order, so the newest meeting may be outside the 50 read, and no example answer. One open-source client reads a plain array from it.
- Once a signed-in `tools/list` and one answer are read, it can be added. Until then the manifest says nothing of triggers, and never that it has none for good.

## Re-audit

Re-read the protected resource and authorization server metadata when Fireflies changes its MCP docs or scopes.
