# Audit: Dovetail (`dev.pill.dovetail`)

Audited 2026-12-20. The server's metadata, its authorization server and Pill's client document were read live in a
clean cloud sandbox, with no account and no token, and the authorization endpoint was asked to start a sign-in with
Pill's client. No Dovetail workspace was signed in.

| | |
|---|---|
| Tier | `official_remote_mcp`: closed-source hosted server, badged as such |
| Server | `https://dovetail.com/api/mcp` (Streamable HTTP), run by Dovetail |
| License | `LicenseRef-Proprietary-Remote-MCP` |
| Install | `remote_mcp`: nothing is downloaded, so there is no version or checksum to pin and no CVE surface on a machine |
| Sign-in | `remote_mcp_oauth`: OAuth 2.1, PKCE `S256`, Pill's Client ID Metadata Document (`https://pill.dev/oauth/client.json`), a public client (`none`) |
| Levels | `read_only` and `standard`, Read-only held by scopes (`read_only_enforcement: "oauth_scopes"`, `require_granted_scope: true`) |
| Category | `projects_tasks`, beside Productboard and Canny |

## Upstream choice

Dovetail documents three ways in (https://developers.dovetail.com/docs/mcp, read 2026-12-20): its hosted endpoint with
OAuth, the same endpoint with a personal API token in an `Authorization` header, and a self-hosted stdio server that
also runs on an API token. A personal API token reaches everything its owner can, with no Read-only of its own, and
would sit in a header Pill would have to keep. The hosted endpoint with OAuth lets the person signing in pick the
permissions at Dovetail's own consent screen ("An app never receives more permissions than it asked for"), so it is
the one way in here.

Dovetail's endpoint offers no dynamic client registration ("The hosted endpoint does not offer OAuth 2.0 Dynamic
Client Registration (DCR). Clients identify themselves with a CIMD instead."), so Pill signs in with its own Client ID
Metadata Document.

## Live checks (2026-12-20, no token)

- `https://pill.dev/oauth/client.json`, HTTP 200: `client_id` is that same address, `redirect_uris` is
  `["http://127.0.0.1:51180/"]`, grants `authorization_code` and `refresh_token`, `token_endpoint_auth_method` `none`.
- `POST https://dovetail.com/api/mcp` (MCP `initialize`): **HTTP 401**,
  `WWW-Authenticate: Bearer resource_metadata="https://dovetail.com/.well-known/oauth-protected-resource/api/mcp"`,
  on the server's own origin. The root `/.well-known/oauth-protected-resource` is a 404 page.
- **RFC 9728**, the path-inserted document, HTTP 200: `resource` is `https://dovetail.com/api/mcp` exactly,
  `authorization_servers` is `["https://auth.dovetail.com/"]`, `bearer_methods_supported` `["header"]`, and
  `scopes_supported` lists `offline_access` and each `<area>:read`, `:write` and `:delete` scope (agent, audit_logs,
  channel, chat, comment, contact, field, file, folder, insight, ip_allowlist, note, project, search, user) plus
  `data:file_import` and `doc:file_import`.
- **RFC 8414** `https://auth.dovetail.com/.well-known/oauth-authorization-server` (and the OpenID document, the same),
  HTTP 200: `issuer` `https://auth.dovetail.com/` (exactly the one named), `authorization_endpoint` `/authorize`,
  `token_endpoint` `/oauth/token`, both on `auth.dovetail.com`; `code_challenge_methods_supported`
  `["S256", "plain"]`; `token_endpoint_auth_methods_supported` includes `none`;
  `client_id_metadata_document_supported: true`; no `registration_endpoint`.
- `GET https://auth.dovetail.com/authorize` with `client_id=https://pill.dev/oauth/client.json`,
  `redirect_uri=http://127.0.0.1:51180/`, an S256 challenge, `scope=project:read insight:read offline_access` and
  `resource=https://dovetail.com/api/mcp`: **HTTP 302** to Dovetail's workspace picker and then its log-in page. Dovetail
  took Pill's client document and its redirect.
- The same request with `resource=https://dovetail.com/api/mcp-bogus-int10`: **HTTP 403**, `access_denied : Service not
  found: https://dovetail.com/api/mcp-bogus-int10`. Dovetail's authorization server reads the RFC 8707 `resource` as
  the token's audience, so the token Pill gets is minted for `https://dovetail.com/api/mcp` and no
  `token_audiences` entry is needed.
- `dovetail.com` and `auth.dovetail.com` resolved to public addresses only.

`permissions.network` is `dovetail.com` (the server and its metadata) and `auth.dovetail.com` (the authorization
server and its token endpoint). Dovetail's own log-in pages open in the member's browser.

## Sign-in

- `registration: "cimd"` with `cimd_url` `https://pill.dev/oauth/client.json`: the hub reads the document before the
  browser opens and sends the browser back only to an address it lists.
- `redirect_uri` is pinned to `http://127.0.0.1:51180/`, the one address the document lists, so the member pastes the
  address the browser lands on back into Pill (setup steps say so).
- A workspace admin must first turn on **Allow apps that connect with CIMD** (Settings, Login methods), and the
  workspace's external tool access must allow MCP. Dovetail answers 403 with "This app is not enabled for your Dovetail
  workspace" or "Access to Dovetail from external tools has been blocked" otherwise; the tips say a retry does not help.
- `offline_access` is asked for at both levels, for a refresh token.

## Levels: Read-only and Standard

Dovetail's scope table (https://developers.dovetail.com/docs/scopes, read 2026-12-20) names the tools each scope
unlocks; the server lists only the tools the granted scopes allow.

| Scope | Tools |
|---|---|
| `search:read` | `search_workspace` |
| `project:read` | `list_folders`, `get_folder`, `get_folder_contents`, `list_project_templates`, `get_dovetail_projects`, `get_project`, `get_project_context` |
| `note:read` | `list_project_data`, `get_project_data`, `get_data_content`, `get_project_highlights`, `get_highlight`, `list_tags`, `list_tag_boards`, `get_tag` |
| `insight:read` | `list_docs`, `list_personal_docs`, `get_doc`, `get_doc_content`, `get_doc_blocks`, `get_doc_permissions`, `get_workspace_context` |
| `comment:read` | `list_doc_comments`, `get_doc_comment` |
| `channel:read` | `list_channels`, `get_channel`, `list_channel_data`, `get_channel_datum`, `list_channel_themes`, `list_channel_tags`, `list_channel_evidence`, `list_idea_evidence` |
| `field:read`, `file:read`, `user:read`, `agent:read` | fields, file metadata and download links, members, Dovetail agents and their answers |
| `note:write` | `create_data`, `create_transcript_highlight`, `apply_tags`, `create_tag` |
| `insight:write` | `create_doc`, `edit_doc`, `edit_doc_content`, `update_doc_permissions`, `add_workspace_context_doc` |
| `data:file_import`, `doc:file_import` | `upload_file`, `complete_file_upload`, `import_file_to_data`, `import_file_to_doc` |

- `scopes.read_only`: `offline_access` and the `:read` scopes of search, project, folder, note, insight, comment,
  channel, contact, field, file, user and agent.
- `scopes.standard`: those, plus `project:write`, `folder:write`, `note:write`, `insight:write`, `comment:write`,
  `channel:write`, `data:file_import` and `doc:file_import`.
- Left out on purpose at every level: every `:delete` scope (no documented tool needs one), `audit_logs:read` (its
  tools start an export job), `ip_allowlist:*` (workspace security settings), `chat:*` (no documented tool),
  `contact:write` and `field:write` (no documented tool), and `agent:write`, which unlocks `create_agent`,
  `update_agent` and `ask_agent`: an agent of Pill's never creates, changes or runs the workspace's own Dovetail
  agents.
- **How Read-only holds.** `oauth_scopes` with `require_granted_scope`: a Read-only profile asks for read scopes alone,
  and the hub refuses every tool unless the token says it was granted no more than that. Dovetail's consent screen
  lets the person pick Full access, Read only or a custom set, but never more than was asked for. Dovetail's server
  refuses a tool whose scope the token lacks (`403` with `error="insufficient_scope"`).
- Why not `both`: whether Dovetail marks its read tools `readOnlyHint` is not documented. Its own docs say clients mark
  `update_doc_permissions` destructive; that tool needs `insight:write`, which Read-only never asks for.

## Containment and guidance

- `hub_direct`: the hub calls the server itself; no program, no files, no Keychain on any machine.
- `isolation: oauth_token_set`: each profile's tokens are its own, so two workspaces are two profiles.
- Safety notes: hosted and closed source; customer research is sensitive; changes to docs, tags and comments apply at
  once; `update_doc_permissions` changes who can see a doc and is confirmed per call.
- Nothing listens. What Pill polls is under Triggers. No telemetry setting applies: nothing runs on a machine.

## Still to check with a workspace

Sign in once on a Dovetail workspace with CIMD apps allowed: read the token answer's `scope` and the access token's
`aud`, the real `tools/list` and its annotations, and confirm that a Read-only profile is refused `create_doc`.

## Triggers

None yet. What `get_project_highlights` takes and answers is not documented.

- **Looked at 2026-12-26, signed out:** Dovetail's MCP page and scope table name the tool alone. The server whose source it publishes (https://github.com/dovetail/dovetail-mcp, `88a7389`) is the self-hosted one, and has no tool for highlights.
- Once a signed-in `tools/list` and one answer are read, it can be added. Until then the manifest says nothing of triggers, and never that it has none for good.
