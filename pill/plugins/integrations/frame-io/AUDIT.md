# Audit: Frame.io (`dev.pill.frame-io`)

Audited 2026-12-18. Discovery endpoints read live from a clean cloud sandbox and again from a second network; manifest checks ran in a clean cloud sandbox.

| | |
|---|---|
| Server | Frame.io MCP, Adobe's own hosted server for Frame.io V4 |
| Address | `https://mcp.frame.io/v1/mcp` (Streamable HTTP) |
| Documentation | https://developer.frame.io/platform/mcp/docs/guide |
| Tier | `official_remote_mcp`, badged "Official Remote MCP: closed-source hosted server" |
| License | `LicenseRef-Proprietary-Remote-MCP`: closed source, run by Adobe |
| Install | `remote_mcp`: nothing is downloaded, so there is no version or checksum to pin |
| Sign-in | `remote_mcp_oauth`; tokens kept by the hub per profile (`oauth_token_set`) |
| Levels | `read_only`, `standard`; Read-only held by tool annotations |
| Category | `web_media_design` / `video_audio_images` |

Frame.io has no open-source CLI or MCP server of its own, and its public REST API needs an Adobe Developer Console app per member. Adobe's hosted MCP is the one reliable, OAuth-signed option.

## Discovery (read live 2026-12-18)

- `POST https://mcp.frame.io/v1/mcp` (`initialize`, no token) answers `401` with `WWW-Authenticate: Bearer error="invalid_token", resource_metadata="https://mcp.frame.io/.well-known/oauth-protected-resource/v1/mcp"`. The metadata is on the server's own origin.
- RFC 9728 metadata: `resource` `https://mcp.frame.io/v1/mcp` (the server's address exactly), `authorization_servers` `["https://mcp.frame.io"]`, `scopes_supported` `["openid", "AdobeID"]`.
- RFC 8414 metadata at `https://mcp.frame.io/.well-known/oauth-authorization-server`: issuer `https://mcp.frame.io` (matches exactly); `authorize`, `token` and `register` endpoints all on `https://mcp.frame.io`; PKCE `S256`; dynamic client registration offered; token endpoint auth `client_secret_post` or `client_secret_basic` (the registered client is given a secret). The server fronts Adobe IMS, where the member signs in with their Adobe ID.
- `permissions.network`: `mcp.frame.io` only. Every endpoint the hub calls is on that host.

## Runtime review

- **Where it runs.** `hub_direct`: the hub calls the hosted server itself. No program runs on any node, and nothing listens.
- **Accounts.** V4 accounts only: Adobe's documentation says Frame.io Legacy accounts are not supported. Each tool call runs with the signed-in user's own Frame.io permissions; anything past them returns a permission error.
- **Access levels.** The scopes the server offers (`openid`, `AdobeID`) do not separate reading from writing, so Read-only is held by tool annotations (`read_only_enforcement: "tool_annotations"`): only tools marked `readOnlyHint: true` and never `destructiveHint: true` are offered or run. Adobe's guide groups its tools as Setup, Read, Write, Delete and Feedback (`read_context`, `search_assets`, `read_assets`, `read_comments`, `read_shares`, `read_members`, `list_metadata_fields`, `get_upload_status`, `read_audit_logs`, `list_recently_deleted` read; `write_comments`, `manage_assets`, `manage_versions`, `change_structure`, `change_metadata`, `manage_shares`, `manage_reviewers`, `manage_members`, `upload_media`, `restore_assets` write; `delete_resources` deletes).
- **Feedback tool.** `report_tool_issue` sends a problem report to the Frame.io MCP team. It is never called on its own: `safety_notes` keeps it to when the member asks.
- **MCP Apps.** The server offers Preview, Upload and Share apps. Tools whose `_meta` visibility excludes the model are hidden from agents by the hub, and `_meta` is stripped from what agents see.
- **Data.** Whatever an agent reads, comments or uploads goes through Adobe's servers, as from Frame.io's own apps. Said in `tips` and `safety_notes`.
- **No webhooks, no telemetry from Pill.** Nothing listens; `permissions.public_webhook` is absent.

## Triggers

None yet. What `read_comments` takes and answers is not documented.

- **Looked at 2026-12-26, signed out:** Adobe's guide names the tool and says it shows a file's comments and replies. It gives no argument names and no answer.
- Once a signed-in `tools/list` and one answer are read, it can be added. Until then the manifest says nothing of triggers, and never that it has none for good.

## Known gaps

- The tool list and each tool's annotations are only served after sign-in. The names above are Adobe's documented ones; a signed-in check of `tools/list` (with a Frame.io V4 account) is still to be run, to confirm which tools carry `readOnlyHint` and whether `mandatory_init` is marked read-only.
