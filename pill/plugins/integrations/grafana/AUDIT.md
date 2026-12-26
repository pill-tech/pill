# Grafana: audit

Audited 2026-12-18. Sums computed and every check below run in a clean cloud sandbox, against a Grafana OSS 13.4.0 server started there for the purpose.

| | |
|---|---|
| Upstream | https://github.com/grafana/mcp-grafana (Grafana Labs' own MCP server) |
| License | `Apache-2.0` (`LICENSE`) |
| Program | `mcp-grafana` (open_source_mcp, runtime `stdio_mcp`) |
| Pin | `github_release` at exactly `v2.10.0` (published 2026-12-18), `no_auto_update: true` |
| Auth | `api_key_guided`: the Grafana address (`GRAFANA_URL`) and a service account token (`GRAFANA_SERVICE_ACCOUNT_TOKEN`) |
| Category | `software_cloud` / `monitoring_testing` |

## Provenance

GitHub release `v2.10.0`. Each sum was computed over the downloaded archive and is identical to the release's `mcp-grafana_2.10.0_checksums.txt` (which upstream also signs with Sigstore).

| File | SHA-256 |
|---|---|
| `mcp-grafana_Darwin_arm64.tar.gz` | `5833a6b68b73edb1b3ce0ef6dc40c0507f160d56547458e025abd6931373d12d` |
| `mcp-grafana_Darwin_x86_64.tar.gz` | `a74b3d0d9ea152165048de49bec671ae087333fca85d41610eefe947f8bb2975` |
| `mcp-grafana_Linux_x86_64.tar.gz` | `c9ff0e50fa5244639975259cb50ce4d68a5d716dba527f93306b3469aef88a9b` |
| `mcp-grafana_Linux_arm64.tar.gz` | `dfeecd4224d9e294ff2b681bd5b5821d07349ef97efcfaa13772b20555aa5435` |

Each archive holds the binary at its root (`asset_pattern: "mcp-grafana"`). `mcp-grafana --version` reports `2.10.0`. The release's other archives (`linux.x64.grafana.tar.gz` and the like) package the same server as an editor extension and are not used.

## What was run

`mcp-grafana`, installed from the pinned archive and started with no arguments (stdio is its default transport), against a live Grafana holding one dashboard, with a Viewer and an Editor service account token:

- `initialize` answers `mcp-grafana` `2.10.0`; `tools/list` lists 88 tools.
- 66 tools carry `readOnlyHint: true` without `destructiveHint`. These are the tools Pill offers at Read-only: searches, dashboards and panels, Prometheus, Loki, Tempo and Pyroscope queries, alert rules and silences (read), incidents, OnCall, annotations (read) and `user_info`. The other 22 (`create_folder`, `update_dashboard`, `alerting_rules_write`, `alerting_silences_write`, `create_annotation`, `delete_annotation`, `create_incident`, `install_plugin`, `create_datasource`, `grafana_api_request`, `query_datasource` and the rest) are marked writing or destructive and need Standard.
- The setup check, `user_info` with no arguments (`readOnlyHint: true`, not destructive), returns the service account's login for both tokens.
- `search_dashboards` finds the dashboard with either token.
- `create_folder` with the Viewer token fails with Grafana's own `403 ... Permissions needed: folders:create`; with the Editor token it creates the folder. The token's role is a second limit beneath the level.

## Telemetry, updates and network

mcp-grafana can send anonymous usage statistics. `env_overrides` sets `GRAFANA_USAGE_STATS=disabled`, and Pill's baseline `DO_NOT_TRACK=1` turns it off too. OpenTelemetry export is off under the baseline `OTEL_SDK_DISABLED=1`. There is no update check or self-update. The server reaches only the Grafana at `GRAFANA_URL` (and the data sources Grafana proxies). It starts no listener on stdio; the `sse` and `streamable-http` transports are never selected, and cross-origin redirects stay off (`GRAFANA_ALLOW_CROSS_ORIGIN_REDIRECTS` is not set).

## Levels

- **Read-only**: the 66 tools the server marks read-only and not destructive. Make the token a Viewer's.
- **Standard**: every tool. An Editor token lets dashboard, folder, annotation, alert rule and silence changes through.

## Checks

- argv only: `runtime.command` is the bare program name; nothing runs through a shell.
- No webhooks: stdio only, and `permissions.public_webhook` is absent. Its triggers are calls of two read tools (below).
- No TLS downgrades: `GRAFANA_TLS_SKIP_VERIFY` and `-tls-skip-verify` are never set.

## Triggers

Run at the pinned version on Linux x86_64 (2026-12-26), started as Pill starts it, against a local stand-in for the vendor's API and with no account: the tool and its hints were in `tools/list`, it took these arguments, and it answered with the fields named here.

| Trigger | Call | Every | Reads |
|---|---|---|---|
| `alerts.state_changed` | `alerting_rules_read` `{operation: "list", rule_type: "alerting", folder_uid?, rule_group?, rule_limit: 200}` | 30 s | `rules`, by `uid`: `state` and `health` |
| `incidents.changed` | `list_incidents` `{limit: 50}` | 60 s | `incidents`, by `incidentId`: `status` and `severity` |

- **Both only read** (`readOnlyHint: true`, `destructiveHint: false`). `alerting_rules_read` has three operations, and all three read.
- **Grafana's own rules.** Rules a data source keeps (Mimir, Loki) need `datasource_uid` and have no `uid`: not watched. Past 200 rules the answer is cut (`truncated`): name a folder or a group.
- **Rules, not instances.** A rule that is firing for one host and starts for another is no change.
- **Incidents need Grafana's incident app** (`grafana-irm-app`): without it the poll fails and says so. Newest first, drills left out; as new ones come the oldest leave the list, each a `removed` event.
- **Errors** come back with `isError: true`.

## Known gaps and design notes

- `permissions.network` is left out: each profile names its own Grafana, Grafana Cloud (`*.grafana.net`) or a self-hosted server.
- With `--disable-write` the server lists 70 tools, all read-only, but marks `query_datasource`, `grafana_api_request`, `render_grafana_app` and `generate_deeplink` read-only only in that mode (limited to safe forms). A stdio server is started once per profile, not per level, so Pill offers its annotated read-only tools at Read-only instead, and those four stay Standard.
