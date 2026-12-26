# Asana: audit

Audited 2026-12-23. Every address below was read live, without signing in to any Asana workspace.

| | |
|---|---|
| Tier | `official_remote_mcp`: closed-source hosted server, badged as such |
| Server | `https://mcp.asana.com/v2/mcp` (Asana's own hosted MCP, V2, generally available), Streamable HTTP |
| License | `LicenseRef-Proprietary-Remote-MCP` |
| Install | `remote_mcp`: nothing to download, so no version or checksum to pin; `no_auto_update: true` |
| Runs | `hub_direct`: the hub calls the hosted server itself; nothing runs or listens on a node |
| Sign-in | `remote_mcp_oauth` with the member's own MCP app (`byo_client`): client ID and secret, PKCE, redirect `http://localhost:51137/callback` |
| Category | `projects_tasks` |

## Provenance

Asana's docs name this address for every client: "Configure your client to connect to `https://mcp.asana.com/v2/mcp`" (https://developers.asana.com/docs/using-asanas-mcp-server). The app it needs is described in https://developers.asana.com/docs/integrating-with-asanas-mcp-server, the manifest's `setup_url`. The older V1 beta server at `https://mcp.asana.com/sse` is deprecated by Asana and is not used.

## OAuth, verified live

- `POST https://mcp.asana.com/v2/mcp` (MCP `initialize`, no token): HTTP 401, `WWW-Authenticate: Bearer realm="Asana MCP", resource_metadata="https://mcp.asana.com/.well-known/oauth-protected-resource/v2"`.
- `GET https://mcp.asana.com/.well-known/oauth-protected-resource/v2`: HTTP 200, `resource` `https://mcp.asana.com/v2/mcp` (exactly the server's address), `authorization_servers` `["https://app.asana.com"]`, `scopes_supported` `["default"]`, `bearer_methods_supported` `["header"]`. The path-derived address, `/.well-known/oauth-protected-resource/v2/mcp`, answers the same document.
- `GET https://app.asana.com/.well-known/oauth-authorization-server`: HTTP 200, `issuer` `https://app.asana.com`, `authorization_endpoint` `/-/oauth_authorize`, `token_endpoint` `/-/oauth_token`, `revocation_endpoint` `/-/oauth_revoke`, `code_challenge_methods_supported` `["S256"]`, `token_endpoint_auth_methods_supported` `["client_secret_post", "client_secret_basic"]`.
- **No `registration_endpoint`** and no sign of Client ID Metadata Document support, so Pill cannot register itself.

## Sign-in: the member's own MCP app

- **Why their own app.** V2 takes only clients registered in Asana's developer console. The member creates an app there, of the type **MCP app**, and pastes its Client ID and Client secret. Asana keeps the two types apart: a token issued to an MCP app works only with the MCP server, never with Asana's REST API.
- **Secret.** Kept by the hub as a secret and sent with `client_secret_post`, which the server lists.
- **Redirect.** Pinned to `http://localhost:51137/callback`. Asana's own client guide uses `http://localhost` addresses with a port and says the address must match the app's exactly, so the setup steps give it whole. Nothing has to listen there: the member can paste the address the browser lands on back into Pill.
- **Distribution.** An app with no workspace allowed under **Manage distribution** is refused at sign-in as not available to the workspace. The setup steps ask for it before the first sign-in. A workspace whose admins block apps also has to allow this one.
- **Scopes.** None are listed in the manifest, so the server's own `default` is asked for. Asana documents that MCP apps do not use permission scopes.
- **Workspace.** Asana binds each sign-in to the one workspace picked while approving. A tip asks for one profile per workspace.

`permissions.network` lists `mcp.asana.com` (the server and its metadata) and `app.asana.com` (metadata, token and revocation).

## Tools and access levels

Asana documents these tools, and says the list changes over time (https://developers.asana.com/docs/mcp-tools-reference).

| | Tools |
|---|---|
| Read | `search_objects`, `search_tasks`, `get_task`, `get_tasks`, `get_my_tasks`, `get_task_stories`, `get_project`, `get_projects`, `get_portfolio`, `get_portfolios`, `get_items_for_portfolio`, `get_status_overview`, `get_attachments`, `get_notifications`, `get_user`, `get_me`, `get_users`, `get_teams`, `get_agent`, `get_workspace_agents`, `get_table`, `get_tables`, `get_record`, `get_records`, `search_records` |
| Write | `create_tasks`, `update_tasks`, `create_task_from_template`, `add_comment`, `create_project`, `create_project_from_template`, `update_project`, `create_project_status_update`, `update_notifications`, `create_table`, `update_table`, `create_records`, `update_records`, `add_record_comment` |
| Delete | `delete_task`, `delete_record` |

- **Read-only** cannot be held by scopes: a token may call every tool the user may. It is held by tool annotations (`read_only_enforcement: tool_annotations`): the hub lists and calls only tools marked `readOnlyHint: true` and never `destructiveHint: true`. A tool with no annotation is left out, so a missing mark hides a tool and never lets a change through.
- **Standard** sees every tool. The safety notes ask for confirmation before any change, name the two deletes, and warn that bulk calls of up to 50 tasks apply at once and can partly fail.
- No Admin level is offered.

## Data and network

- **Data leaves the workspace.** Every call goes to Asana's servers and acts as the signed-in user, within that user's Asana permissions. The `tips` and `agent_hints.safety_notes` say so.
- **No program, no webhooks.** A remote MCP runs nothing on a node. What Pill polls is under Triggers. Nothing is registered with Asana to call back in.
- **No telemetry.** The hub sends only the MCP calls an agent makes and the OAuth requests a sign-in needs.

## Triggers

None yet. Asana names its tools and not their arguments or answers.

- **Looked at 2026-12-26, signed out:** its tools reference (https://developers.asana.com/docs/mcp-tools-reference) lists `get_my_tasks`, `get_task_stories` and `get_notifications`, says `tools/list` is the only source for "parameter names, types, and constraints", and shows no answer. Its older public tools (`asana_…`) are another server's.
- Once a signed-in `tools/list` and one answer are read, it can be added. Until then the manifest says nothing of triggers, and never that it has none for good.

## Not checked

No sign-in was made and no app was created during the audit, so the annotations Asana puts on its tools were not read. Confirm them on a signed-in workspace.

## Re-audit

Re-read the protected resource and authorization server metadata when Asana changes its MCP docs, and switch to dynamic registration or Client ID Metadata Documents if Asana starts offering either.
