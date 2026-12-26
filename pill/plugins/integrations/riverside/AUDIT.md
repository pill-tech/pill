# Audit: Riverside (`dev.pill.riverside`)

Audited 2026-12-18. Discovery endpoints read live from a clean cloud sandbox and again from a second network; manifest checks ran in a clean cloud sandbox.

| | |
|---|---|
| Server | Riverside MCP, Riverside's own hosted server |
| Address | `https://mcp.riverside.com/mcp` (Streamable HTTP) |
| Documentation | https://support.riverside.com/hc/en-us/articles/37803607978141-Connect-to-Riverside-MCP and https://github.com/riversidefm/riverside-mcp-public |
| Tier | `official_remote_mcp`, badged "Official Remote MCP: closed-source hosted server" |
| License | `LicenseRef-Proprietary-Remote-MCP`: closed source, run by Riverside (its public plugin repository, skills only, is MIT) |
| Install | `remote_mcp`: nothing is downloaded, so there is no version or checksum to pin |
| Sign-in | `remote_mcp_oauth`; tokens kept by the hub per profile (`oauth_token_set`) |
| Levels | `read_only`, `standard`; Read-only held by tool annotations |
| Category | `web_media_design` / `video_audio_images` |

Riverside has no CLI or open-source MCP server; its hosted MCP is the documented way to reach recordings, edits and publishing from an agent.

## Discovery (read live 2026-12-18)

- `POST https://mcp.riverside.com/mcp` (`initialize`, no token) answers `401` with `WWW-Authenticate: Bearer resource_metadata="https://mcp.riverside.com/.well-known/oauth-protected-resource/mcp"`.
- RFC 9728 metadata: `resource` `https://mcp.riverside.com/mcp` (exact), `authorization_servers` `["https://riverside.com/auth"]`, `mcp_protocol_version` `2025-06-18`.
- RFC 8414 metadata: the issuer has a path, so it is read at `https://riverside.com/.well-known/oauth-authorization-server/auth` (path inserted, as RFC 8414 says; the same document is also served at `https://riverside.com/auth/.well-known/oauth-authorization-server`). Issuer `https://riverside.com/auth` (matches exactly); `authorize`, `token` and `register` under `https://riverside.com/auth/oauth2/`; PKCE `S256`; dynamic registration offered; token endpoint auth `none`.
- `permissions.network`: `mcp.riverside.com` and `riverside.com`.

## Runtime review

- **Where it runs.** `hub_direct`: the hub calls the hosted server itself. No program runs on any node, and nothing listens.
- **Plans.** Riverside's README: "A qualifying paid plan is required — Free and Pro accounts can't use the MCP." Said in `setup_note`.
- **Sign-in length.** "A connection currently lasts 7 days. There is no silent token refresh": the member reconnects when it runs out. Said in `setup_steps`.
- **Access levels.** Riverside's metadata names no scopes, so Read-only is held by tool annotations: only tools marked `readOnlyHint: true` and never `destructiveHint: true` run.
- **What it can do.** Search recordings by spoken content or title; list productions, studios, projects, recordings, edits and transcripts; make and edit edits (captions, filler-word removal, brand kits); write a studio's teleprompter script; publish or schedule clips, edits, images and captions to YouTube, TikTok, Instagram, Facebook, LinkedIn and X. Publishing is public: `safety_notes` asks for confirmation of the clip, caption, account and time.
- **Data.** Everything goes through Riverside's servers, as from its own app. Said in `tips` and `safety_notes`.
- **No webhooks.** Nothing listens; `permissions.public_webhook` is absent.

## Triggers

None yet. The one tool of Riverside's that is documented well enough is refused by its name.

- **Looked at 2026-12-26, signed out:** its public plugin repository (https://github.com/riversidefm/riverside-mcp-public, `2a3fc0a`) names the live tools (`expected-tools.txt`). It says `social_get_upload_status(uploadId)` "only reads" and names each field it returns (`status`, `terminal`, `scheduledAt`, `reasonCode`), so a post could be followed until it is live. Pill refuses a trigger's tool whose name holds a word that changes something, and here "upload" is a noun. For `platform_list_recordings` and `exports_get_export` it sends clients to the signed-in tool list for the arguments or the shape.
- Once that rule tells the noun from the verb (`writes_by_name` in `crates/plugin/src/integration.rs`, and its twin in `scripts/audit-integrations.mjs`), or a signed-in `tools/list` and one answer of another tool are read, one can be added. Until then the manifest says nothing of triggers, and never that it has none for good.

## Known gaps

- `tools/list` and its annotations are served only after sign-in, and only to a qualifying paid plan. A signed-in check needs a Riverside account on such a plan, to confirm the tool names and which are annotated read-only.
