# Audit: Transistor (`dev.pill.transistor`)

Audited 2026-12-18. Discovery endpoints read live from a clean cloud sandbox and again from a second network; manifest checks ran in a clean cloud sandbox.

| | |
|---|---|
| Server | Transistor MCP, Transistor's own hosted server |
| Address | `https://mcp.transistor.fm/` (Streamable HTTP) |
| Documentation | https://support.transistor.fm/en/article/does-transistor-have-an-mcp-server-1ou45uk/ and https://mcp.transistor.fm/ |
| Tier | `official_remote_mcp`, badged "Official Remote MCP: closed-source hosted server" |
| License | `LicenseRef-Proprietary-Remote-MCP`: closed source, run by Transistor |
| Install | `remote_mcp`: nothing is downloaded, so there is no version or checksum to pin |
| Sign-in | `remote_mcp_oauth`; tokens kept by the hub per profile (`oauth_token_set`) |
| Levels | `read_only` (scope `mcp`) and `standard` (scopes `mcp`, `mcp:write`); enforced by scopes and tool annotations |
| Category | `web_media_design` / `video_audio_images` |

Transistor publishes no CLI or open-source MCP server. Its REST API takes a personal API key with full account access and no read-only key; the hosted MCP signs in with OAuth and offers a read-only scope, so it is the safer option.

## Discovery (read live 2026-12-18)

- `POST https://mcp.transistor.fm/` (`initialize`, no token) answers `401` with `WWW-Authenticate: Bearer resource_metadata="https://mcp.transistor.fm/.well-known/oauth-protected-resource"`.
- RFC 9728 metadata: `resource` `https://mcp.transistor.fm/`, with the trailing slash, so `runtime.remote_mcp_url` is written exactly so; `authorization_servers` `["https://dashboard.transistor.fm"]`; `scopes_supported` `["mcp", "mcp:write"]`.
- RFC 8414 metadata at `https://dashboard.transistor.fm/.well-known/oauth-authorization-server`: issuer `https://dashboard.transistor.fm` (matches exactly); `authorize` `/oauth/authorize`, `token` `/oauth/token`, `register` `/oauth/register`; PKCE `S256`; token endpoint auth `none` (a public client); scopes `mcp`, `mcp:write`.
- `permissions.network`: `mcp.transistor.fm` and `dashboard.transistor.fm` (the authorization server the hub registers with and exchanges codes at).

## Runtime review

- **Where it runs.** `hub_direct`: the hub calls the hosted server itself. No program runs on any node, and nothing listens.
- **Access levels.** Transistor's own documentation: "enter `mcp` and `mcp:write`, or just `mcp` for read-only access", and "If your assistant says it only has read-only access, disconnect and reconnect Transistor, and approve access to make changes". So a Read-only profile asks for `mcp` alone and the server itself refuses writes; `read_only_enforcement: "both"` also hides any tool not annotated read-only.
- **What it can change.** Draft, edit, publish, schedule, backdate and unpublish episodes; bulk-edit up to 500 episodes; update show details; order transcripts. New episodes are always created as drafts. It cannot create a podcast or change a show's category, language or time zone.
- **Spend.** Ordering a transcript uses the account's transcription credits, one per minute of audio. Said in `tips` and `safety_notes`.
- **Plans.** Included on every Transistor plan, the free trial too.
- **Data.** Everything goes through Transistor's servers, as from the dashboard. Said in `tips` and `safety_notes`.
- **No webhooks.** Nothing listens; `permissions.public_webhook` is absent. Transistor's own webhooks stay in its dashboard and REST API, which this integration does not use.

## Triggers

None yet. Transistor does not name its tools.

- **Looked at 2026-12-26, signed out:** its help article says what an assistant can do (list shows, draft and publish episodes, read downloads) and names no tool, argument or answer.
- Once a signed-in `tools/list` and one answer are read, it can be added. Until then the manifest says nothing of triggers, and never that it has none for good.

## Known gaps

- `tools/list` and its annotations are served only after sign-in. A signed-in check with a Transistor account (free trial) is still to be run, to confirm the read-only scope's tool list and whether the token answer states the granted scope.
