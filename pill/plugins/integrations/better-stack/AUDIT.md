# Better Stack: audit

| | |
|---|---|
| Tier | `official_remote_mcp`, closed-source hosted server, badged as such |
| Server | `https://mcp.betterstack.com` (Better Stack's own hosted MCP) |
| License | `LicenseRef-Proprietary-Remote-MCP` |
| Install | none: the hub calls the hosted server directly (`hub_direct`) |
| Sign-in | `remote_mcp_oauth`: OAuth 2.1 with the server, tokens kept by the hub per profile |
| Audited | 2026-12-13, against Better Stack's MCP documentation (https://betterstack.com/docs/mcp/) |

## Why a hosted MCP

Better Stack ships no open-source CLI covering logs, metrics, uptime,
incidents and errors together; its hosted MCP server is the one reliable,
maintained option. The catalog approved it as one of three Official Remote
MCP entries.

## Checks

- **Provenance.** The URL is the one Better Stack documents for HTTP MCP
  clients ("OAuth configuration (recommended)": `https://mcp.betterstack.com`).
  The same host serves `/readonly` and `?toolsets=` variants; pill uses the
  root and limits what a project may do with `capability_tiers`.
- **Data leaves the workspace.** Every call is sent to Better Stack's
  servers. `agent_hints.safety_notes` say so, and the tier badge marks it
  closed source.
- **Network.** `mcp.betterstack.com` only.
- **No program.** A remote MCP runs nothing on a node. Its triggers are the
  hub's own calls of two read tools (below).
- **Write actions.** Acknowledging, resolving or escalating incidents and
  changing monitors notify people or change alerting; the safety notes ask
  for the member's confirmation.

## Triggers

Read live on 2026-12-25, one call of each tool on a signed-in account,
nothing changed:

| Tool | Answers | Trigger |
|---|---|---|
| `incident` `{id}` | a line naming the request, a blank line, then JSON: `{"data": {"id", "type", "attributes": {"status", "acknowledged_at", "resolved_at", ...}}}` | `incident.status_changed` |
| `monitor` `{id}` | the same, `attributes.status` among them | `monitor.status_changed` |
| `incidents`, `monitors` | the same first line, then a **Markdown table** and words. No JSON, and long cells are cut | none |

- **One record each, not the lists.** The list tools give no JSON to read, and
  no documented way to ask for any. So a trigger follows one incident or one
  monitor, named to it (`params`), and nothing yet says that a new incident
  began. Re-check when Better Stack gives the lists `structuredContent`.
- **`items_path` is `data.attributes`**, so an event carries the record's
  attributes alone. The server leaves secret fields out, and says it may give
  one-time links to them (`secret_links`); none was in the answers read. The
  fields kept between polls are the watched ones alone.
- **Read-only.** Better Stack's own `get_tool` says `monitor` is a read. The hub
  still calls either only if `tools/list` marks it `readOnlyHint: true`, which
  these reads did not show: if it does not, the trigger calls nothing and says so.
- **Pace.** 30 and 60 seconds. A `429` or a `Retry-After` is waited out.

## Re-audit

Re-check the documented server URL and its OAuth behaviour when Better
Stack changes its MCP docs; the daily `integrations-cve-audit` workflow has
nothing to pin here.
