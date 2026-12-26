# Rootly: audit

`dev.pill.rootly` · package `0.1.0` · audited 2026-12-18.

| | |
|---|---|
| Upstream | https://github.com/rootlyhq/rootly-mcp-server (Rootly's own, Python) |
| License | `Apache-2.0` (GitHub's license field, PyPI's `License-Expression` and its classifier agree) |
| Program | `rootly-mcp-server`, run as `rootly-mcp-server --transport stdio` |
| Pinned | `3.0.0` via `uv` (PyPI `rootly-mcp-server`; tag `v3.0.0`, commit `03dd58f953ac6bb8e59302b35f937cde5dc06d10`, 2026-11-20) |
| Catalog | `software_cloud` / `monitoring_testing` · tier `open_source_mcp` |
| Sign-in | `api_key_guided`: a Rootly API key in `ROOTLY_API_TOKEN`; checked with the read-only `get_current_user` tool |
| Runs | `any_node` on macos, linux; a local MCP server over stdio |

## Why the open-source server

Rootly also runs a hosted server at `https://mcp.rootly.com/mcp`, with OAuth (its
RFC 9728 metadata at `/.well-known/oauth-protected-resource` names the origin,
`https://mcp.rootly.com`, as the resource; the path-specific document answers 404).
The open-source package is preferred because it is the same code Rootly hosts (its
`--hosted` mode), but pinned to one release whose wheel and source can be read and
checked, and it keeps calls between the node and `api.rootly.com` alone.

The repository moved from `Rootly-AI-Labs/Rootly-MCP-server` to
`rootlyhq/rootly-mcp-server`; PyPI's project links name the new address.

## Provenance

PyPI `rootly-mcp-server` `3.0.0`, Python `>=3.12`:

| File | SHA-256 (PyPI's digest) |
|---|---|
| `rootly_mcp_server-3.0.0-py3-none-any.whl` | `99e06f517f01af422fccc6f56cebcc7dd439d6f8db2e9969da03be331767ffc7` |
| `rootly_mcp_server-3.0.0.tar.gz` | `0233d09d8ebc0395d81ddd6475e95a7f19cfe29bc6fa8484ed8bce91fca02189` |

`uv tool install --no-cache --no-build 'rootly-mcp-server==3.0.0'` installed it from
wheels alone (no build step) on Linux x86_64 with Python 3.12, with one program,
`rootly-mcp-server`.

## Run on Linux x86_64 (2026-12-18)

- `rootly-mcp-server --transport stdio` answered MCP `initialize` and `tools/list`
  with a placeholder key: 282 tools, 163 with `readOnlyHint: true` and no
  `destructiveHint`. Every create, update and delete tool carries
  `readOnlyHint: false`. The server's own `--no-enable-write-tools` lists the same
  163.
- With no key set it exits with `ROOTLY_API_TOKEN environment variable is not
  set`; a key that is too short is refused before it starts.

## Read-only

A local MCP server is started once for many calls, so its level is held by the
tools' annotations: a Read-only grant sees and calls only the 163 tools marked
read-only. The key's own role in Rootly is the second line.

## Telemetry and updates

- **Product analytics are opt-in.** `posthog_analytics.build_posthog_client` turns
  PostHog on only when `POSTHOG_PROJECT_TOKEN` is set ("Opt-in via
  POSTHOG_PROJECT_TOKEN, so self-hosted and local runs send nothing"). Pill never
  sets it, and passes nothing else from the node's environment.
- `ROOTLY_TOOL_USAGE_LOGGING` (on by default) writes a log line per tool call to the
  server's own log; `env_overrides` sets it to `false`.
- The server is built on FastMCP 4.2.0 (`fastmcp/settings.py`: `show_server_banner`,
  `check_for_updates`): `FASTMCP_SHOW_SERVER_BANNER=false` drops its start banner
  and `FASTMCP_CHECK_FOR_UPDATES=off` its release check. FastMCP's OpenTelemetry
  spans go nowhere without an exporter, and pill's baseline sets
  `OTEL_SDK_DISABLED=1`.
- `no_auto_update` is `true`.

## Webhooks and listeners

None. `runtime.args` pins `--transport stdio`; the `streamable-http`, `both` and
`--hosted` modes, which listen on a port, are never started.

## Triggers

One poll every 30 s: `incidents.changed`, `list_incidents` `{team_ids?, service_ids?, sort: "-created_at", page_size: 100}` (`readOnlyHint: true`, `destructiveHint: false`). Incidents are at `incidents`, known by `incident_id`; `status` and `severity` are watched. Run at the pinned version on Linux x86_64 (2026-12-26), started as Pill starts it, against a local stand-in for the vendor's API and with no account: the tool and its hints were in `tools/list`, it took these arguments, and it answered with the fields named here.

- **A failure is an ordinary answer.** The tool gives `{"error": true, "message": ...}` with `isError: false` (`mcp_error.py`): `error_field` is `message`, which no good answer has, and a `429` said there is waited out.
- **Older ones drop off.** As new ones come the oldest leave the list, each a `removed` event with only `previous`. Filter on `change` to pass those over. One that changes after it left is not seen.
- **`alerts.new` is left out.** `list_alerts` takes a start time and 20 alerts at most, and has no `sort`; neither the tool nor Rootly's API description says which end it lists from, and Rootly's own CLI asks for `-created_at` by name. Were it oldest first, a new trigger would tell an account's old alerts as new. With an account, call `list_alerts` `{page_size: 2, fields_alerts: "id,created_at"}` once and see. Give `fields_alerts` whatever happens: left out, no choice of fields reaches Rootly at all, though the tool lists it as required.

## Profiles

Each profile has its own XDG folders and its own key. `permissions.network` is
`api.rootly.com`.

## Advisories

OSV for `PyPI:rootly-mcp-server@3.0.0` and the repository's GitHub security
advisories on 2026-12-18: none.
