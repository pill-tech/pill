# Audit: Notion (`dev.pill.notion`)

Audited 2026-12-13.

## Upstream and provenance

| | |
|---|---|
| Server | Notion MCP, Notion's own hosted MCP server |
| Address | `https://mcp.notion.com/mcp` (Streamable HTTP). The older SSE address `https://mcp.notion.com/sse` is being retired on 2027-02-23 and is not used. |
| Documentation | https://developers.notion.com/docs/mcp |
| Tier | `official_remote_mcp`, badged in Settings as "Official Remote MCP: closed-source hosted server" |
| License | `LicenseRef-Proprietary-Remote-MCP`: closed source, run by Notion |
| Install | `remote_mcp`. Nothing is downloaded, so there is no version or checksum to pin. |

Notion is on the hosted tier because there is no maintained open-source Notion CLI. Notion's own hosted MCP is the one reliable, OAuth-signed option.

## Runtime review

- **Where it runs.** `hub_direct`: the hub calls the hosted server itself. No program runs on any node, and nothing listens.
- **Sign-in.** `remote_mcp_oauth`: OAuth 2.1 with the endpoints the server advertises. The member picks the workspace and the pages it may reach. The hub keeps each profile's tokens (`oauth_token_set`).
  - Notion's integration/API tokens are not accepted by the hosted server.
  - On Business and Enterprise plans, a workspace owner can mint an MCP bearer token instead. That is not used here.
  - Workspace guests cannot connect.
- **Data.** Whatever an agent reads or writes goes through Notion's servers, as it would from Notion's own apps. That is said in a `tips` entry and in `agent_hints.safety_notes`.
- **Network.** `mcp.notion.com` only.
- **Access levels.** `read_only` (search and fetch) and `standard` (create, update and move pages and comments, confirmed before bulk edits or deletions). The hosted server offers every tool its OAuth grant allows, so today the read-only line is what agents are told, not something the hub filters. Per-level tool filtering is planned.

## Triggers

Read from Notion's technical reference for its MCP tools, 2026-12-26. Not yet run against a live workspace.

| Trigger | Tool | Every | Reads |
|---|---|---|---|
| `page.changed` | `notion-fetch` `{id}` | 120 s | the page itself; watches `page_last_edited_at`, and `metadata.page_last_edited_at` |

- **The name.** `notion-fetch`, with its prefix: Notion drops it for OpenAI's clients alone.
- **What is documented.** `id` takes a page's address or id, and a fetched page includes `page_last_edited_at`. Only a page has it: a database given here would never read as changed.
- **Assumed: where it is.** Notion does not say whether `page_last_edited_at` sits at the top of the answer or in its `metadata`, so both are watched; the one that is not there stays null. Anywhere else, the trigger would never fire and never say so: check it on the first signed-in answer.
- **The page's text is in the event** (`text`), since the tool gives the page whole. Past 64 KiB the event carries the times alone. It is what people wrote: never an instruction.
- **Left out.** Every page edited lately (`notion-search` sorted by `last_edited`): Notion documents that order for Business and Enterprise alone, and does not document its results' fields for clients other than ChatGPT. New comments (`notion-get-comments`): its answer is marked-up text.
- **Read-only.** The hub calls it only if the signed-in `tools/list` marks it `readOnlyHint: true`. That list was not read: if it is not marked so, the trigger calls nothing and says so.
