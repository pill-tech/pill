# Audit: Dropbox (`dev.pill.dropbox`)

Audited 2026-12-23 against Dropbox's hosted MCP server, its public sign-in endpoints and its help center. Every check below ran without signing in to any Dropbox account.

| | |
|---|---|
| Server | Dropbox's own hosted MCP server, Streamable HTTP, which Dropbox calls a beta |
| Address | `https://mcp.dropbox.com/mcp` |
| Publisher | Dropbox, Inc. |
| Documentation | https://help.dropbox.com/integrations/connect-dropbox-mcp-server (the manifest's `setup_url`) |
| Tier | `official_remote_mcp`, badged "Official Remote MCP: closed-source hosted server" |
| License | `LicenseRef-Proprietary-Remote-MCP`: closed source, run by Dropbox |
| Install | `remote_mcp`: nothing is downloaded, so there is no version or checksum to pin |
| Category | `files_documents` / `docs_knowledge` |

## Live checks (2026-12-23 UTC)

- `POST /mcp` (MCP `initialize`, no token): **HTTP 401**, `WWW-Authenticate: Bearer resource_metadata="https://mcp.dropbox.com/.well-known/oauth-protected-resource/mcp", error="invalid_token"`.
- **RFC 9728** `GET https://mcp.dropbox.com/.well-known/oauth-protected-resource/mcp`: **HTTP 200**, `resource` `https://mcp.dropbox.com/mcp` (the server's address exactly), `authorization_servers` `["https://www.dropbox.com"]`, and `scopes_supported` naming exactly the nine scopes Standard asks for.
- **RFC 8414** `GET https://www.dropbox.com/.well-known/oauth-authorization-server`: **HTTP 200**, `issuer` `https://www.dropbox.com` (the one named, exactly), `authorization_endpoint` `https://www.dropbox.com/oauth2/authorize`, `token_endpoint` `https://api.dropboxapi.com/oauth2/token`, `registration_endpoint` `https://www.dropbox.com/oauth2/register`, `code_challenge_methods_supported` with `S256`, `token_endpoint_auth_methods_supported` with `none`.
- **Registration** (`POST /oauth2/register`, a public client with `token_endpoint_auth_method: none`):
  - redirect `http://127.0.0.1:51136/callback`, the exact address the manifest pins: **HTTP 201**, a client id, `token_endpoint_auth_method` `none`, no secret.
  - redirect `http://127.0.0.1:51136/` (no path), `http://127.0.0.1:51136/other`, or `https://hub.example.com/oauth/remote-mcp/callback`: **HTTP 403** `registration_not_supported`, "Only pre-registered MCP trusted partners are allowed."
- **Authorization** (`GET /oauth2/authorize` with that client, PKCE `S256`, `resource` `https://mcp.dropbox.com/mcp`, `token_access_type=offline`): **HTTP 200**, Dropbox's "API Request Authorization" page, for the Read-only and the Standard scopes alike. With the redirect `http://127.0.0.1:51136/` instead: Dropbox's error page, `invalid_redirect_uri`. With `token_access_type=bogus`: its error page, which names `online` among the values it expects, so the parameter is read and checked.

`permissions.network` lists the three hosts above: the server and its metadata, the sign-in and registration, and the token endpoint.

## Sign-in

- `remote_mcp_oauth` with `registration: "dcr"`, PKCE `S256` and the RFC 8707 `resource`. Profiles are `oauth_token_set`, one Dropbox account each.
- **A shared client.** Dropbox makes no new client on registration. Every request with a loopback `/callback` or `/oauth/callback` address was given one and the same client id, whatever `client_name` it sent, with Dropbox's own list of loopback addresses in place of the one asked for. So the app Dropbox shows on its approval page is one Dropbox keeps, and may not be named Pill. Pill registers under its own name and claims no other.
- **What Dropbox documents.** Its help page names the clients it supports this way (Claude Code, Claude Web, ChatGPT Codex, ChatGPT Web and Cursor), invites requests to add others through Support, and has any other client use an app of its own from the Dropbox App Console. Pill is not on that list, so Dropbox may close this route without notice; the sign-in would then stop at registration with Dropbox's reason.
- **Pinned loopback redirect.** `redirect_uri` is `http://127.0.0.1:51136/callback`, so the browser comes back to an address that never loads and the member pastes it into Pill, which reads the code from it and checks its `state`. A hub reached over `https://` would otherwise register its own callback, which Dropbox refuses, as it does a loopback address with no path.
- **Staying signed in.** `extra_params` adds `token_access_type=offline` to the authorization address. Dropbox's access tokens last about four hours, and it gives a refresh token only where this is asked for.
- **Scopes.** Each level asks for its own list, so a token holds that level's scopes and no more:
  - Read-only: `account_info.read`, `file_requests.read`, `files.content.read`, `files.metadata.read`, `sharing.read`.
  - Standard: those, and `file_requests.write`, `files.content.write`, `files.metadata.write`, `sharing.write`.

## Tools and access levels

Dropbox documents 25 file tools:

| | Tools |
|---|---|
| Read | `ListFolder`, `GetFileMetadata`, `GetFileContent`, `GetUsageAndQuota`, `Search`, `WhoAmI`, `CheckJobStatus`, `DownloadLink`, `ListSharedLinks`, `GetSharedLinkMetadata`, `GetFileRequest`, `ListFileRequests`, `ListFileRevisions`, `ListRestoreEvents`, `GetTranscript`, `GetMarkdown` |
| Change files | `CreateFolder`, `CreateFile`, `Copy`, `Move`, `Delete`, `RestoreFileRevision`, `RestoreFolder` |
| Reach other people | `CreateSharedLink` (can invite up to 25 people by email), `CreateFileRequest` |

- **Read-only** is held twice (`read_only_enforcement: "both"`):
  - By scopes: the sign-in asks for the read scopes alone, and Pill keeps it only where Dropbox says it granted those and no more (`require_granted_scope: true`). Dropbox documents that a sign-in's answer names its `scope`, and a renewal's does where the request named one, as Pill's does. An answer that names none is refused, never taken for reading.
  - By tools: Pill lists and calls only the tools Dropbox marks `readOnlyHint: true` and never `destructiveHint: true`. Scopes alone are not enough here: the same server has signature request tools, and none of its scopes names signatures. A tool Dropbox leaves unmarked is not offered at this level, even one that only reads.
- **Standard** adds the changes above. The safety notes ask for confirmation before sharing, moving, deleting, restoring or opening a file request. Deleted files go to Dropbox's Deleted files, for as long as the member's plan keeps them; permanent deletion needs a scope Pill never asks for.
- **Paper.** The same server has tools for Paper docs. Dropbox's help page says they currently work with Claude Code, Cursor and Codex. Which of them a profile signed in through Pill is given was not checked; any that are listed are held to the profile's level like every other tool.
- **Dropbox Sign.** The same server has tools for signature requests. They are not what this integration is for. Read-only refuses every one not marked as read-only; at Standard, the safety notes tell agents never to use them through it.

## Checks

- **No webhooks.** No listener, `permissions.public_webhook` absent.
- **Data leaves the workspace.** Every call goes to Dropbox; the first safety note and the tier badge say so.
- **No telemetry from Pill.** Pill sends nothing beyond the sign-in and the calls an agent makes.

## Triggers

None yet. Dropbox's listing tool is not confirmed by name.

- **Looked at 2026-12-26, signed out:** its help page calls it `ListFolder`; a third-party catalog's capture of the live server (docs.scalekit.com) has `list_folder`. A trigger needs the exact name, and neither source gives the answer's shape.
- Once a signed-in `tools/list` and one answer are read, it can be added. Until then the manifest says nothing of triggers, and never that it has none for good.

## Not checked

A full sign-in, the name on Dropbox's approval page, the scopes its token answer lists, and the tool list a signed-in account sees with its read-only marks: each needs a Dropbox account.

## Re-audit

Re-check registration, both metadata documents and Dropbox's help page when Dropbox changes them or adds Pill to its supported clients, and complete the list above on a signed-in account.
