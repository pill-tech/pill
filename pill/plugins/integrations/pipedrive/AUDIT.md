# Pipedrive: audit

Audited 2026-12-23. The addresses below were read live, without signing in to a Pipedrive account.

| | |
|---|---|
| Tier | `official_remote_mcp`: closed-source hosted server, badged as such |
| Server | `https://mcp.pipedrive.ai/mcp` (Pipedrive's own hosted MCP) |
| License | `LicenseRef-Proprietary-Remote-MCP` |
| Install | `remote_mcp`: nothing to download, so no version or checksum to pin; `no_auto_update: true` |
| Runs | `hub_direct`: the hub calls the hosted server itself; nothing runs or listens on a node |
| Sign-in | `remote_mcp_oauth`: OAuth 2.1 with PKCE; the hub registers a public client itself (dynamic registration), so there is nothing to paste; tokens kept per profile (`oauth_token_set`) |
| Category | `business_finance` / `marketing_web_customers` |

## Provenance

Pipedrive's help center documents the server (https://support.pipedrive.com/en/article/mcp) and gives this address in its ChatGPT guide (https://support.pipedrive.com/en/article/mcp-chatgpt). Pipedrive says it is available on every plan, within the plan's token limits.

## OAuth, verified live

- `POST https://mcp.pipedrive.ai/mcp` (MCP `initialize`, no token): HTTP 401. The `WWW-Authenticate: Bearer` challenge names `resource_metadata="https://mcp.pipedrive.ai/mcp/.well-known/oauth-protected-resource"`, on the server's own origin.
- That document, and the two standard addresses, answer with `resource` `https://mcp.pipedrive.ai/mcp` and `authorization_servers` `["https://oauth.pipedrive.com"]`.
- `GET https://oauth.pipedrive.com/.well-known/oauth-authorization-server`: `issuer` `https://oauth.pipedrive.com`, `authorization_endpoint` `/oauth/authorize`, `token_endpoint` `/oauth/token`, `registration_endpoint` `/oauth/register`, `code_challenge_methods_supported` includes `S256`, `token_endpoint_auth_methods_supported` includes `none`, `grant_types_supported` includes `refresh_token`.
- **Registration.** A public client (`token_endpoint_auth_method: none`, a `http://127.0.0.1` redirect) was accepted and given an id with no secret.
- **The `resource` parameter.** The metadata says `resource_indicators_supported: false`, and Pill always names the server as its `resource`. With and without it, the authorization address sends the browser to Pipedrive's login page, and the token address gives the same `invalid_grant` for a made-up code and a made-up refresh token. Nothing up to the login page refuses it. What follows a real login was not tested.

## Access levels

`capability_tiers` is `["read_only", "standard"]`.

- **One broad sign-in.** Pipedrive offers `:full` scopes for each kind of record, with no read-only ones, and also asks for `admin` and `mail-sending:full`. So a sign-in can do all the member can, at either level.
- **Read-only** is therefore held by tool annotations (`read_only_enforcement: tool_annotations`): only tools marked `readOnlyHint: true` and never `destructiveHint: true` are listed or called. A tool Pipedrive leaves unmarked is refused. The annotations themselves can only be read after signing in, so they were not checked here.
- **Standard** sees every tool: Pipedrive documents creating and updating deals, people, organizations, leads, activities, notes, products and projects.
- **Email.** Pipedrive's own tool list has tools that read email and edit thread details. A public directory of the server's tools also lists `createMailDraft` and `sendMailDraft`. The agent hints therefore ask for a clear yes, with the exact recipients and text, before any tool that sends.
- **Deletes.** No delete tool appears in Pipedrive's list or in that directory.

## Data and network

- **Data leaves the workspace.** Every call goes to Pipedrive's servers and acts as the signed-in user. The `tips` and `agent_hints.safety_notes` say so.
- **Network.** `mcp.pipedrive.ai` (the server) and `oauth.pipedrive.com` (sign-in, registration and tokens).
- **No program, no webhooks.** A remote MCP runs nothing on a node. Triggers are the hub's own calls (Triggers, below).
- **No telemetry.** The hub sends only the MCP calls an agent makes and the OAuth requests a sign-in needs.

## Accounts for a live sign-in

Any Pipedrive user, on any plan. No sign-in was made during the audit. The one client registered for the check above has no secret and no tokens.

## Triggers

Read from Pipedrive's own list of this server's tools (https://support.pipedrive.com/en/article/mcp-tools), its public plugin for it (https://github.com/pipedrive/pipedrive-skills, today's and `798c50cc30817a2832ef9c57416886d126eaf0cc`) and the API v2 reference, 2026-12-26. Not yet run against a live account.

| Trigger | Call | Every | Reads |
|---|---|---|---|
| `deals.changed` | `getDeals` `{sort_by: "update_time", sort_direction: "desc", limit: 50}` | 600 s | `data`, by `id` and `update_time` |
| `activities.changed` | `getActivities`, the same arguments | 600 s | `data`, by `id` and `update_time` |

- **What is proven how.** Both tools, all three arguments and rows in `data` are in the plugin, which calls and reads this server. `getActivities` sorted by `update_time` is in its October release; today's sorts it by `due_date`, and API v2 still takes both. The fields of a row are from API v2, whose operations have the same names.
- **Not `searchDeals`.** It needs a word to search for, so it is no feed.
- **A deleted or archived deal** leaves the page, and the one that takes its place at the end may be passed on though it did not just change.
- **Pace.** Pipedrive gives a company a daily budget of tokens, 30,000 for each seat on its smallest plan, and a list costs 10. Every 600 s is 1,440 a day for each trigger.
- The hub calls it only if the signed-in `tools/list` marks it `readOnlyHint: true`; no page says it does.

## Re-audit

Re-read the metadata and the tool list when Pipedrive changes its MCP docs. After a first live sign-in, check that every reading tool carries `readOnlyHint`.
