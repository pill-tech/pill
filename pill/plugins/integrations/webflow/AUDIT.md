# Audit: Webflow (`dev.pill.webflow`)

Audited 2026-12-18. The server, its metadata and its client registration were read live from a clean cloud sandbox, signed out.

| | |
|---|---|
| Server | Webflow's own hosted MCP server |
| Address | `https://mcp.webflow.com/mcp` (Streamable HTTP). The older `https://mcp.webflow.com/sse` also answers but is not used |
| Documentation | https://developers.webflow.com/mcp/reference/how-it-works (HTTP 200) and Webflow's help article "Webflow MCP server overview" |
| Provenance | `official_remote_mcp`, badged "Official Remote MCP: closed-source hosted server" |
| License | `LicenseRef-Proprietary-Remote-MCP`: closed source, run by Webflow |
| Install | `remote_mcp`: nothing to download, version or checksum to pin |
| Levels | `read_only` and `standard`; Read-only held by tool annotations |

Webflow also publishes an open-source local server that takes a site API token. The hosted one is what Webflow documents for assistants: it signs in with OAuth per site or Workspace, needs no token on any machine, and enforces the member's own Webflow role. It is the one shipped.

## Sign-in, verified live

- An unauthenticated `initialize` returns HTTP 401 `{"error":"invalid_token"}` with `WWW-Authenticate: Bearer realm="OAuth", resource_metadata="https://mcp.webflow.com/.well-known/oauth-protected-resource/mcp"`.
- That document (HTTP 200) names `resource` `https://mcp.webflow.com/mcp`, exactly the server's address, `authorization_servers` `["https://mcp.webflow.com"]` and `bearer_methods_supported` `["header"]`.
- `https://mcp.webflow.com/.well-known/oauth-authorization-server` (HTTP 200): `authorization_endpoint` `/oauth/authorize`, `token_endpoint` `/oauth/token`, `registration_endpoint` `/oauth/register`, `code_challenge_methods_supported` `["plain", "S256"]` (the hub uses S256 only), `token_endpoint_auth_methods_supported` including `none`, grants `authorization_code` and `refresh_token`. It lists no scopes.
- **Dynamic client registration with a loopback redirect: accepted.** `POST /oauth/register` with `redirect_uris` `["http://127.0.0.1:53682/"]` and `token_endpoint_auth_method` `none` returned HTTP 201: a `client_id`, no secret, the loopback redirect echoed. That client, named "Pill integration audit", was never used to sign in.

`auth.flow` is `remote_mcp_oauth`; the hub keeps each profile's tokens (`oauth_token_set`). At sign-in the member picks the sites or the Workspace it may reach. Webflow installs its MCP Bridge App on those sites, which Designer tools need open in the Webflow Designer (`setup_steps`).

## Levels: Read-only and Standard

Webflow's OAuth offers no narrower scope for this server, so Read-only is held by tool annotations (`read_only_enforcement` `tool_annotations`). On a Read-only profile the hub lists and calls only tools annotated `readOnlyHint: true` and never `destructiveHint: true`.

Webflow's help article says the server "has separate read and write tools for pages and forms, and a read tool for sites", and that "the older tools aren't read-only": `data_sites_tool`, `data_pages_tool` and `data_forms_tool`, which it is retiring. `data_cms_tool` both reads and edits CMS items and can publish them. A tool that is not marked read-only is hidden on Read-only, so none of these reaches a Read-only grant.

Publishing (`data_publish_tool`: a site, a page branch or CMS items) makes changes live for visitors. On Standard, the safety notes tell agents to publish only when the member asks, say what goes live, and confirm first. The server also enforces the member's own Webflow role (a Reviewer can't connect), and it logs agent changes in each site's activity log.

## Checks

- **Data leaves the workspace.** Page content, CMS items and form data go through Webflow. `tips` and a safety note say so.
- **Network.** `mcp.webflow.com` only: it is the server and its own authorization server.
- **No program, no listener, no webhooks.** What Pill polls is under Triggers.

## Before it is announced

One live check with a Webflow account must record: a Connect through Pill's Settings, the signed-in `tools/list` with annotations, and a Read-only profile that lists a site's pages but refuses `data_publish_tool` and a page write.

## Triggers

None yet. How Webflow's reading tools take an action, and what they answer, is not documented.

- **Looked at 2026-12-26, signed out:** its data tools page (https://developers.webflow.com/mcp/tools/data-tools) names `data_forms_read_tool`, its `list_form_submissions` action and what that requires, and not how a call holds an action. The open-source server (https://github.com/webflow/mcp-server, `f995c63`) wraps them in `actions`, but Webflow says the hosted one is developed apart from it. `data_cms_tool` and `data_comments_tool` also write, so no trigger may call them.
- Once a signed-in `tools/list` and one answer are read, it can be added. Until then the manifest says nothing of triggers, and never that it has none for good.

## Re-audit

Re-read both `.well-known` documents and the MCP docs whenever Webflow changes its setup (its older tools are being removed). With a signed-in profile, re-check which tools are annotated read-only. Hosted: nothing for the daily advisory check to track.
