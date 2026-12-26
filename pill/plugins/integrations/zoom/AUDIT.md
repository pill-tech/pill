# Audit: Zoom (`dev.pill.zoom`)

Audited 2026-12-23. The checks below are unauthenticated: no Zoom account was signed in to and no Zoom app was made. What only a signed-in session can show is marked **not verified**.

## Upstream and provenance

| | |
|---|---|
| Server | Zoom's own hosted Meetings MCP server |
| Address | `https://mcp.zoom.us/mcp/meeting/streamable` (Streamable HTTP) |
| Publisher | Zoom Communications, Inc. |
| Documentation | https://developers.zoom.us/docs/mcp/ and https://developers.zoom.us/docs/mcp/zoom-meetings-mcp-server/ (HTTP 200) |
| Tier | `official_remote_mcp`, badged "Official Remote MCP: closed-source hosted server" |
| License | `LicenseRef-Proprietary-Remote-MCP`: the hosted service Zoom runs |
| Install | `remote_mcp`: nothing is downloaded, so there is no version or checksum to pin |

## Live checks (2026-12-23 UTC)

- `POST https://mcp.zoom.us/mcp/meeting/streamable` (`initialize`, no token): **HTTP 401**, `WWW-Authenticate: Bearer resource_metadata="https://zoom.us/.well-known/oauth-protected-resource/mcp/meeting/streamable"`. That address is on `zoom.us`, another origin than the server's.
- **RFC 9728** on the server's own origin, `https://mcp.zoom.us/.well-known/oauth-protected-resource/mcp/meeting/streamable`, HTTP 200: `resource` `https://mcp.zoom.us/mcp/meeting/streamable` exactly, `authorization_servers` `["https://zoom.us"]`, `bearer_methods_supported` `["header"]`, and the eight scopes listed below.
- **RFC 8414** `https://zoom.us/.well-known/oauth-authorization-server`, HTTP 200: `issuer` `https://zoom.us`, `authorization_endpoint` `https://zoom.us/oauth/authorize`, `token_endpoint` `https://zoom.us/oauth/token`, `code_challenge_methods_supported` `["S256"]`, `token_endpoint_auth_methods_supported` `["client_secret_basic"]`. No `registration_endpoint` and no `client_id_metadata_document_supported`: the only way in is the member's own app.

**The metadata named on another origin.** Pill never fetches a `resource_metadata` address off the server's own origin. Here it reads the server's own well-known document instead, which `mcp.zoom.us` serves itself, and holds it to the same rules: its `resource` must be the server's address exactly. Were that document missing, the sign-in would stop.

## Which server

| Address | Why, or why not |
|---|---|
| `/mcp/meeting/streamable` | **Used.** Eight scopes, four that read and four that write, covering meetings, cloud recordings, transcripts and summaries |
| `/mcp/zoom/streamable` | Not used. Its metadata lists 22 scopes, adding Docs, Hub, Workflows, My Notes and Zoom's own AI search, some of which need separate products. An app that can't hold one of them can't sign in for the whole list |
| `mcp-eu`, `mcp-au` and `mcp-ca.zoom.us` | Not used. Each answers with metadata naming `https://mcp.zoom.us/mcp/meeting/streamable` as its `resource`, not its own address, which RFC 9728 has a client refuse |

## Sign-in: the member's own app, as a public client

From https://developers.zoom.us/docs/integrations/PKCE/ and https://developers.zoom.us/docs/mcp/servers/connect-to-zoom-mcp-servers/ (HTTP 200):

- Zoom's MCP servers "only support manual client registration through app creation". The member makes a General App in the Zoom App Marketplace, user-managed.
- "Loopback redirect is for PKCE-enabled clients or native app clients, not standard confidential OAuth clients." An app that signs in with its client secret is refused one ("Invalid redirect", error 4700) and must have a public `https://` address, which a hub at home has not. So the app's **Use Public Client OAuth** is turned on, and Pill uses its public client ID with PKCE `S256` and no secret.
- The loopback host is `127.0.0.1`, never `localhost`. Zoom ignores the port and matches the rest exactly. The public client keeps its own redirect URL, apart from the app's ordinary one; the allow list is shared.

| key | value | why |
|---|---|---|
| `auth.fields[client_id]` | text, `code`, `create_url` `https://marketplace.zoom.us/develop/create` (HTTP 200) | the public client ID; not a secret |
| `remote_mcp_oauth.registration` | `byo_client` | no dynamic registration or metadata document upstream |
| `remote_mcp_oauth.redirect_uri` | `http://127.0.0.1:51138/callback` | the address the sign-in sheet has the member add to the app; pasted back |
| `remote_mcp_oauth.token_endpoint_auth_method` | `none` | Zoom's public client sends no secret, though the metadata lists only `client_secret_basic` |
| `remote_mcp_oauth.token_audiences` | `https://oauth.zoom.us` | see below |

**The token's audience.** Zoom's access tokens are JWTs. Every decoded one its developer forum shows, from 2019 to 2025, names `https://oauth.zoom.us` as `aud`, and Zoom's MCP documentation sends these same tokens to its MCP servers. That host is a subdomain of the issuer's, `zoom.us`. Pill takes it because this manifest writes it out whole and Pill ships this manifest; any other audience is refused. Whether a token asked for with an RFC 8707 `resource` names the MCP server instead is **not verified**; Pill takes that too.

`permissions.network` lists `mcp.zoom.us` (the server), `zoom.us` (sign-in and token endpoint) and `oauth.zoom.us` (the audience above; nothing is sent to it).

## Levels: Read-only and Standard

| Scope | Tool | Level |
|---|---|---|
| `meeting:read:search` | `search_meetings` | Read-only, Standard |
| `meeting:read:assets` | `get_meeting_assets` | Read-only, Standard |
| `cloud_recording:read:list_user_recordings` | `recordings_list` | Read-only, Standard |
| `cloud_recording:read:content` | `get_recording_resource` | Read-only, Standard |
| `meeting:write:meeting` | `meeting_create` | Standard |
| `meeting:update:meeting` | `meeting_update` | Standard |
| `meeting:delete:meeting` | `meeting_delete` | Standard |
| `meeting:update:in_meeting_controls` | `in_meeting_control` | Standard |

- **Read-only** is `read_only_enforcement` `oauth_scopes` with `require_granted_scope`. Zoom documents no way to ask for fewer scopes than the app holds, so Pill reads the `scope` Zoom's token answer gives (documented for its other sign-ins; **not verified** for a public client). More than the four read scopes, or no answer, and the sign-in is not kept. The sign-in sheet lists the scopes for the level picked (`permissions`, the same lists as `scopes`), and the tips have the member use an app with only the read scopes for a Read-only profile.
- **Standard** asks for all eight.
- No `admin` level.

## Access and data

- Making an app needs developer access on the Zoom account. An unpublished app works only for people on that account.
- Listing cloud recordings needs a Pro plan or higher with cloud recording turned on. Creating and changing meetings is limited to 100 requests a day each, by host.
- `meeting_delete` without an `occurrence_id` deletes a recurring series. `in_meeting_control` starts and stops recording and Zoom AI and calls people into a live meeting. The safety notes ask for confirmation.
- Transcripts, summaries, recordings and attendee lists hold personal data; the safety notes keep agents to what a task needs.
- Access tokens last an hour and refresh tokens 90 days; the hub renews with the latest one.

## Icon

Drawn by pill.dev: a white camera on Zoom's blue. Zoom's own wordmark can't be read at the size icons are shown.

## Runtime review

- **Where it runs.** `hub_direct`: the hub calls Zoom itself. No program runs on any node, and nothing listens publicly; the redirect is a loopback address.
- **Webhooks.** None. Zoom's event subscriptions are not used. What Pill polls is under Triggers.
- **Telemetry.** None of Pill's.

## Triggers

None yet. What `recordings_list` and `search_meetings` answer is not documented.

- **Looked at 2026-12-26, signed out:** Zoom's page for this server names both, and its own skill (https://github.com/zoom/skills, `6b69d03`) their arguments (`from`, `to`, `page_size`). Neither shows an answer or an order, and Zoom's public server card lists no tools.
- Once a signed-in `tools/list` and one answer are read, it can be added. Until then the manifest says nothing of triggers, and never that it has none for good.

## Open-source alternatives considered

Zoom publishes skills and plugins (https://github.com/zoom/skills) that connect to these same hosted servers. A search of GitHub (2026-12-23) found no open-source server of Zoom's own for meetings, and no community one of any standing. Kept as the hosted server.

## Re-audit

Re-check the endpoints and both metadata addresses, whether the regional servers name their own address, Zoom's loopback and public client rules, and, in a signed-in session, the token's `aud` and `scope` and the annotations in `tools/list`.
