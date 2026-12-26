# Box: audit

Audited 2026-12-23. Every address below was read live, without signing in to any Box account.

| | |
|---|---|
| Tier | `official_remote_mcp`: closed-source hosted server, badged as such |
| Server | `https://mcp.box.com` (Box's own hosted MCP) |
| License | `LicenseRef-Proprietary-Remote-MCP` |
| Install | `remote_mcp`: nothing to download, so no version or checksum to pin; `no_auto_update: true` |
| Runs | `hub_direct`: the hub calls the hosted server itself; nothing runs or listens on a node |
| Sign-in | `remote_mcp_oauth` with the company's own integration credentials (`byo_client`): client ID and secret, PKCE, redirect `http://localhost:51135/callback` |
| Category | `files_documents` / `docs_knowledge` |

## Provenance

Box's docs name this address for every client: "Add endpoint URL: `https://mcp.box.com`" (https://developer.box.com/guides/box-mcp/setup, the manifest's `setup_url`). Box also published a self-hosted, open-source server; Box now calls it deprecated and asks that no new work start on it, so it is not used.

## OAuth, verified live

- `POST https://mcp.box.com` (MCP `initialize`, no token): HTTP 401, `WWW-Authenticate: Bearer realm="Service", ..., resource_metadata="https://mcp.box.com/.well-known/oauth-protected-resource"`.
- `GET https://mcp.box.com/.well-known/oauth-protected-resource`: HTTP 200, `resource` `https://mcp.box.com`, `authorization_servers` `["https://api.box.com"]`, `bearer_methods_supported` `["header"]`, no `scopes_supported`.
- `GET https://api.box.com/.well-known/oauth-authorization-server`: HTTP 200, `issuer` `https://api.box.com`, `authorization_endpoint` `https://account.box.com/api/oauth2/authorize`, `token_endpoint` `https://api.box.com/oauth2/token`, `revocation_endpoint` `https://api.box.com/oauth2/revoke`, `code_challenge_methods_supported` `["S256"]`, `token_endpoint_auth_methods_supported` `["client_secret_basic", "client_secret_post"]`.
- **No `registration_endpoint`** and no sign of Client ID Metadata Document support, so Pill cannot register itself.

## Sign-in: the company's own credentials

- **Why their own.** Box gives a client it does not list its ID and secret only from the company's Admin Console: Integrations, then Box MCP server, then Configure, then **+ Add Integration Credentials**. A Box admin does this once. Each person then signs in with their own Box account.
- **Secret.** Kept by the hub as a secret and sent with `client_secret_post`, which the server lists.
- **Redirect.** Pinned to `http://localhost:51135/callback`. Box takes plain `http` only for localhost and loopback addresses, and matches the scheme, host and path exactly. Nothing has to listen there: the member can paste the address the browser lands on back into Pill.
- **Scopes.** None are listed in the manifest, so the sign-in gets the Access Scopes the admin picked for the credentials. The setup steps ask for `root_readwrite`, and `ai.readwrite` where agents may use Box AI. `docgen.readwrite` needs an Enterprise Advanced license, so asking for it from every account would break sign-in for most.

`permissions.network` lists `mcp.box.com` (the server and its metadata), `api.box.com` (metadata, token and revocation) and `account.box.com` (the sign-in page).

## Tools and access levels

Box documents these groups (https://developer.box.com/guides/box-mcp/tools). An admin can turn any of them on or off.

| | Tools |
|---|---|
| Read | the signed-in user (`who_am_i`), files and folders (`get_file_content`, `get_file_details`, `get_folder_details`, `list_folder_content_by_folder_id`, `get_file_preview`, `get_preview_page`), search (`search_files_keyword`, `search_files_metadata`, `search_folders_by_name`), comments, collaborations and tasks on a file, hubs, metadata templates |
| Box AI | questions about files and hubs (`ai_qa_single_file`, `ai_qa_multi_file`, `ai_qa_hub`) and pulling out fields (`ai_extract_*`) |
| Read, off until an admin turns it on | `get_download_url`: a temporary, single-use link to download a file |
| Box Agent | `ask_box_agent`, `ask_custom_agent`, `list_custom_agents`: on at first only for integrations Box publishes, and only on plans with Box Agent (Enterprise Plus and Enterprise Advanced; custom agents need Enterprise Advanced) |
| Write, on at first | `upload_file`, `create_folder`, `create_box_note`, `copy_file`, `copy_folder`, `create_file_comment`, `create_metadata_template`, `create_hub`, `copy_hub`, `add_items_to_hub`, `create_docgen_template` |
| Write, off until an admin turns them on | `get_upload_url` (a temporary, single-use link to upload a file), moving and renaming, new file versions, setting metadata, shared links (`add_file_shared_link`, `add_folder_shared_link`), collaborators (`create_collaboration`, `update_collaboration`), `update_hub`, `create_docgen_batch` |

- **Read-only** is held by tool annotations (`read_only_enforcement: tool_annotations`): the hub lists and calls only tools marked `readOnlyHint: true` and never `destructiveHint: true`. A tool with no annotation is left out, so a missing mark hides a tool and never lets a change through. Scopes are not used for it: Box documents only `root_readwrite` for content on this server, with no read-only counterpart.
- **Box's own switch.** An admin can choose **Enable read only tools** for each kind of tool on the Box MCP Server tab, or set tools for one integration alone. Box then refuses the rest itself. A tip says so.
- **Standard** sees every tool the admin left on. The safety notes ask for confirmation before any change, and each time before a shared link or a new collaborator, which can open files to people outside the company.
- No Admin level is offered.

## Data and network

- **Data leaves the workspace.** Every call goes to Box's servers and acts as the signed-in user, within that user's Box permissions. The `tips` and `agent_hints.safety_notes` say so.
- **Cost.** Box AI tools can use the company's paid Box AI units. A safety note asks agents to read a file directly where that is enough.
- **No program, no webhooks.** A remote MCP runs nothing on a node. What Pill polls is under Triggers. Nothing is registered with Box to call back in.
- **No telemetry.** The hub sends only the MCP calls an agent makes and the OAuth requests a sign-in needs.

## Triggers

None yet. What `list_folder_content_by_folder_id` answers is not documented.

- **Looked at 2026-12-26, signed out:** Box's tools page names the tool, `folder_id` and `limit`, and says each item has `id`, `type`, `name` and `etag`, which is enough to watch a folder. It does not say where in the answer the items are, and neither does any capture of the server found.
- Once a signed-in `tools/list` and one answer are read, it can be added. Until then the manifest says nothing of triggers, and never that it has none for good.

## Not checked

No sign-in was made and no credentials were created during the audit, so the annotations Box puts on its tools were not read. Confirm them on a signed-in account.

## Re-audit

Re-read the protected resource and authorization server metadata when Box changes its MCP docs, and switch to dynamic registration or Client ID Metadata Documents if Box starts offering either.
