# Audit: Google Analytics (`dev.pill.google-analytics`)

Audited 2026-12-18. The install, the server's start, its tool list and one call were run live in a clean cloud sandbox. Sign-in re-audited 2026-12-23, from the pinned package's source and live the same way, when it moved to the member's own Google Desktop OAuth client.

| | |
|---|---|
| Server | Google Analytics MCP Server, Google's own (`analytics-mcp` on PyPI) |
| Upstream | https://github.com/googleanalytics/google-analytics-mcp (owned by the `googleanalytics` organization, not archived, last push 2026-12-14) |
| License | `Apache-2.0` (the repository's `LICENSE` and `pyproject.toml`) |
| Pinned | `analytics-mcp` `1.1.1` from PyPI, the newest release (git tag `1.1.1`, commit `7354e4898be71300604621ac61fbf70cc02ab8a8`) |
| Install | `uv tool install --no-cache --no-build analytics-mcp==1.1.1`: wheels only, so nothing is built and no package code runs at install |
| Mode | `stdio_mcp`, provenance `open_source_mcp` |
| Levels | `read_only` only |

## What runs

`analytics-mcp` with no arguments speaks MCP over stdio. It listens on nothing in that mode. It runs read-only unless `--allow-write` or `ANALYTICS_MCP_ALLOW_WRITE` turns on its three write tools (`create_property_annotation`, `create_custom_dimension`, `create_key_event`).

Live, with the pinned version installed exactly as above (resolved alongside `google-adk` `2.17.1`, `mcp` `2.3.0` and `google-auth` `2.63.7`):

- `initialize` answered `serverInfo` `Google Analytics MCP Server` `1.1.1`, protocol `2025-06-18`.
- `tools/list` returned 10 tools, every one annotated `readOnlyHint: true`, `destructiveHint: false`: `get_account_summaries`, `list_google_ads_links`, `get_property_details`, `list_property_annotations`, `list_key_events`, `get_custom_dimensions_and_metrics`, `run_report`, `run_realtime_report`, `run_funnel_report`, `run_conversions_report`.
- `tools/call` `get_account_summaries` with an `authorized_user` file of a well-formed but unregistered client in `GOOGLE_APPLICATION_CREDENTIALS` returned Google's own `invalid_client: The OAuth client was not found` as an `isError` result (2026-12-23). The file reached Google's token service and the error reached the caller. `auth.test_mcp_tool` runs this same call after sign-in.

## Read-only, held three ways

1. **Write tools are never listed.** `env_overrides` sets `ANALYTICS_MCP_ALLOW_WRITE` to `false`, and `--allow-write` is blocked.
2. **The sign-in asks only for `https://www.googleapis.com/auth/analytics.readonly`.** Upstream adds `analytics.edit` only when writes are on (`analytics_mcp/tools/client.py`, `get_required_scopes`), and that scope can't be renewed under a sign-in that was never granted it.
3. **A wider grant is refused.** The hub keeps a sign-in, and each renewal, only when Google granted no more than that scope.

`capability_tiers` is `["read_only"]`.

## Flags and modes that never run

Upstream's other modes start a web server (`--transport http`, `--host`, `--port`, `--stateless-http`) with its own OAuth proxy (`--oauth`, `--issuer-url`, `--allowed-redirect-uris`, `--dcr-token`). None of them is wanted. Its parser is Python's `argparse` with abbreviations allowed, so a unique prefix of an option works as the option. The prefixes the shipped parser accepts were read live (parse only, no server started):

| Option | Shortest prefix accepted |
|---|---|
| `--allow-write` | `--allow-` |
| `--transport` | `--t` |
| `--host` | `--ho` |
| `--port` | `--p` |
| `--stateless-http` | `--s` |
| `--oauth` | `--o` |
| `--issuer-url` | `--i` |
| `--allowed-redirect-uris` | `--allowe` |
| `--dcr-token` | `--d` |

`blocked_flags` holds all 82: every option and every prefix of it down to three characters. That covers every accepted prefix, plus the ambiguous ones (`--allow`, `--h`), which would resolve to an option if upstream ever dropped the other one. `env_overrides` also pins `ANALYTICS_MCP_OAUTH` and `ANALYTICS_MCP_STATELESS_HTTP` to `false`.

## Sign-in

`oauth_pkce`, run by the hub (`auth.oauth.token_format: google_authorized_user_file`), with the member's own Google Desktop OAuth client. No sign-in runs on the machine and no `gcloud` is needed.

- The browser goes to Google with PKCE `S256`, a fresh `state`, `access_type=offline`, `prompt=consent` and `include_granted_scopes=false`, so access given to the same client for another integration is not added to this one. It comes back to a loopback address the member pastes into Pill (`redirect: loopback`, the only kind a Desktop client takes).
- A sign-in Google grants more than the scope above is refused, never kept.
- The hub keeps the tokens and the client secret sealed. It hands the machine that keeps the profile an `authorized_user` credentials JSON (`client_id`, `client_secret`, `refresh_token`), never the access token. The node keeps it with the profile's secrets and writes it to a private `0600` file for a run alone, its path in `GOOGLE_APPLICATION_CREDENTIALS`. The file is removed when the run ends, and the client secret and refresh token are scrubbed from output.
- The server reads it through Application Default Credentials (`google.auth.default(scopes=...)` in `analytics_mcp/tools/client.py`), which takes `authorized_user` credentials, the same kind upstream's documented `gcloud auth application-default login` writes, and renews its own access token.
- The hub renews the sign-in too. Once Google refuses it (access removed in the Google Account), the profile is signed out, the machine's copy is taken back, live sessions end and no thread is given the server.
- `NO_GCE_CHECK` is `true`, so the library never probes a cloud metadata server for credentials.
- Profiles are isolated (`xdg_env`). Each profile holds its own sign-in, so each can reach a different set of properties.

## Network and data

- `analyticsdata.googleapis.com` (reports), `analyticsadmin.googleapis.com` (accounts, properties, links, annotations, custom fields) and `oauth2.googleapis.com` (the server's token renewal). No other host appears in the package's source.
- The server sends no telemetry. Its Google API calls carry the user agent `analytics-mcp/1.1.1`, as every Google client library call names its client. Pill's baseline switches off OpenTelemetry (`OTEL_SDK_DISABLED`), which `google-adk` would otherwise honor.
- No listener, no webhooks.

## Triggers

None yet. The four tools of `1.1.1` that give traffic (`run_report`, `run_realtime_report`, `run_funnel_report`, `run_conversions_report`) all begin with `run`. Pill refuses a trigger whose tool's name says it runs or changes something (`writes_by_name`). The source marks them read-only, so `run_realtime_report` could be polled if that rule let an audited tool through. The other six give settings alone: accounts, a property, links, custom fields and annotations. Looked for on 2026-12-26.

## Re-audit

On a new release: re-read `analytics_mcp/server.py` for new options (each one and its prefixes go into `blocked_flags`), `analytics_mcp/coordinator.py` for the read-only tool set and annotations, and `analytics_mcp/tools/client.py` for scopes; re-run the install wheels-only and `tools/list`.
