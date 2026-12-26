# Audit: Airtable (`dev.pill.airtable`)

Audited 2026-12-23 against Airtable's hosted MCP server and its developer documentation. Every check ran signed out of Airtable.

| | |
|---|---|
| Server | Airtable's own hosted MCP server, Streamable HTTP |
| Address | `https://mcp.airtable.com/mcp` |
| Documentation | https://airtable.com/developers/agents/mcp/getting-started (the manifest's `setup_url`), https://airtable.com/developers/agents/mcp/tools |
| Tier | `official_remote_mcp` |
| License | `LicenseRef-Proprietary-Remote-MCP`: closed source, run by Airtable |
| Install | `remote_mcp`: nothing is downloaded, so there is no version or checksum to pin |
| Category | `projects_tasks` |

## Live checks (2026-12-23 UTC)

- `POST /mcp` (`initialize`, no token): **HTTP 401**, `WWW-Authenticate: Bearer error="invalid_token"` with `resource_metadata="https://mcp.airtable.com/.well-known/oauth-protected-resource"`.
- **RFC 9728** `https://mcp.airtable.com/.well-known/oauth-protected-resource`: **HTTP 200**, `resource` `https://mcp.airtable.com` (the server's origin), `authorization_servers` `["https://airtable.com/oauth2/v1"]`, and the seven scopes below.
- **RFC 8414** `https://airtable.com/.well-known/oauth-authorization-server/oauth2/v1`: **HTTP 200**, `issuer` `https://airtable.com/oauth2/v1`, authorize, token and register endpoints under it, `code_challenge_methods_supported` `["S256"]`, `token_endpoint_auth_methods_supported` `["client_secret_basic", "none"]`.
- **Registration** (RFC 7591, a public client): **HTTP 201** with `token_endpoint_auth_method` `none`, both for a loopback redirect and for an `https://` one. No `redirect_uri` is pinned, so the hub uses its own callback.

## Sign-in and levels

`remote_mcp_oauth` with `registration: "dcr"`, PKCE `S256`, one token set per profile. The member picks the bases, interfaces and workspaces on Airtable's consent page and can change them there later.

| Level | Scopes |
|---|---|
| Read-only | `data.records:read`, `schema.bases:read`, `data.recordComments:read`, `workspacesAndBases:read` |
| Standard | the same, with `data.records:write`, `schema.bases:write`, `data.recordComments:write` |

**Read-only is held by scopes** (`read_only_enforcement: "oauth_scopes"`). These are the exact four scopes Airtable's help center gives for a read-only connection. Airtable also applies the member's own role in each base.

## Tools

Airtable documents tools to search and read bases, tables, records, interfaces and automations; to create and update them; and to delete records, tables, interfaces, pages and automations that are off. `submit_form` sends a real form response. A new automation is saved as a draft and stays off until a person turns it on in Airtable. The safety notes ask for confirmation before bulk edits, deletions and form responses.

## Checks

- **Data leaves the workspace.** Every call goes to Airtable; a tip and the first safety note say so.
- **Network.** `mcp.airtable.com` is the server, `airtable.com` the sign-in.
- **No program, no listener, no webhooks.** What Pill polls is under Triggers.

## Triggers

Read from Airtable's tools reference and its own `airtable-cli` skill (https://github.com/Airtable/skills, `812ee67`), 2026-12-26. Not yet run against a live account.

| Trigger | Tool | Every | Reads |
|---|---|---|---|
| `records.new` | `list_records_for_table` `{baseId, tableId, sort: [{fieldId, direction}], pageSize: 50}` | 300 s | `records`, newest first by the field named, each with its `id` |

- **What is documented.** The tool's name (tools reference); `baseId`, `tableId`, `sort` with `fieldId` and `direction`, and `pageSize` (the skill, whose command-line tool passes them to this server as they are).
- **What is not.** Airtable publishes no shape for the answer. `records` is from a third-party catalog's capture of the server's live `tools/list` (docs.composio.dev, docs.scalekit.com, read 2026-12-26); a record's `id` is as in Airtable's REST API. If `records` is elsewhere the poll fails and says so; if a record had no `id` it would be known by its whole contents, and an edit would read as new.
- **A page can shift.** Each poll reads the 50 records at the top and passes on any it had not seen. With more than 50, deleting one of them, or clearing the field it is sorted by, brings an older one into the page, and it reads as new.
- **New, not changed.** No field that says when a record was edited comes with every table, and the key a record's cells sit under is not documented, so nothing watches for edits.
- **Read-only.** The hub calls it only if the signed-in `tools/list` marks it `readOnlyHint: true`. That list was not read: if it is not marked so, the trigger calls nothing and says so.

## Not checked

No Airtable account was signed in, so the signed-in tool list and a refused write on a Read-only profile are still to be confirmed.

## Re-audit

Re-read both metadata documents and the tools reference when Airtable changes them; it says tool names and behavior may change.
