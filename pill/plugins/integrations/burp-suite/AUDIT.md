# Burp Suite: audit

`dev.pill.burp-suite` · package `0.1.0` · audited 2026-12-18.

| | |
|---|---|
| Upstream (program pill runs) | https://github.com/sparfenyuk/mcp-proxy |
| License | `MIT` (the bridge pill installs); Burp Suite itself is PortSwigger's, under the member's own license |
| Program | `mcp-proxy` (open_source_mcp, runtime `stdio_mcp`) |
| Pinned | `uv` `mcp-proxy` at exactly `0.15.2`, `no_auto_update: true`, wheels only (`--no-build`) |
| Burp side | PortSwigger's MCP Server extension (https://github.com/PortSwigger/mcp-server, `GPL-3.0`, BApp Store), installed by the member inside Burp |
| Catalog | `security_privacy` / `compliance_audits` |
| Sign-in | `none` |
| Runs | `local_host_only`, `per_machine`, on macos, linux, windows; level `standard`; reachable from other machines and sandboxes by default (the owner's switch turns it off) |

## How it connects

Burp Suite is not open source and pill ships none of it. PortSwigger's **MCP Server** extension (BApp Store id `9952290f04ed4f628e624d0aa9dccebc`, version 1.4.1; source read at commit `9ad4384b74cc61e48e8af925bdbfaae4b61f0751`) runs inside the member's Burp and serves MCP over Streamable HTTP at `http://127.0.0.1:9876/mcp` (legacy SSE at `/`). It runs on Burp Community and Professional.

pill's agents speak MCP over stdio, and a hub-reached MCP server may never be this machine, so pill runs a pinned stdio bridge on the same machine as Burp: `mcp-proxy --transport=streamablehttp http://127.0.0.1:9876/mcp`. The bridge is a client only in this mode: it opens no port, and relays `initialize`, `tools/list` and `tools/call` between stdio and Burp.

Bridges considered:

| Option | Verdict |
|---|---|
| PortSwigger's own stdio proxy (`mcp-proxy-all.jar`, packaged in the extension) | Needs Java and a jar that only exists inside the member's Burp install, with no published release to pin; an interpreter can only be the program when its script ships in the package. Not used. |
| npm `mcp-remote` | Adds an OAuth browser flow and token storage that a loopback server without auth does not need. Not used. |
| PyPI `mcp-proxy` (`sparfenyuk/mcp-proxy`) | Small, MIT, PyPI trusted publishing with attestations, wheels for every dependency, Streamable HTTP client mode. **Used.** |

## Provenance

PyPI `mcp-proxy` 0.15.2 (published 2026-12-01), the newest release when audited, from tag `v0.15.2` (commit `b669f07818d45166004a62f4dd0854ca44d945c5`). The wheel carries a PyPI trusted-publishing attestation from `sparfenyuk/mcp-proxy`, workflow `ci.yaml`, environment `release`. pill installs it with `uv tool install --no-cache --no-build mcp-proxy==0.15.2`.

| File | SHA-256 |
|---|---|
| `mcp_proxy-0.15.2-py3-none-any.whl` | `2852c15356310e746e0ca4b8b90d55077b52d6f0e34320b4bbaadbea5024bac2` |
| `mcp_proxy-0.15.2.tar.gz` | `badd373b150de5ac7aeb910bd15fdf3af523b69e1f2961be1c0d20a2ccf38c16` |

PyPI's published digests, recomputed from the downloaded files. The wheel's console scripts are `mcp-proxy` and `mcp-reverse-proxy` (the same entry point); its dependencies are `anyio`, `certifi`, `cryptography`, `httpx-auth`, `mcp` (`>=1.30,<2`), `pydantic-settings`, `pyjwt`, `python-multipart`, `starlette` and `uvicorn`, all available as wheels.

## Burp's own safeguards

Read from the extension's source (`config/McpConfig.kt`, `KtorServerManager.kt`, `tools/Tools.kt`). These are Burp's settings, kept in Burp; pill does not change them, and the setup steps ask the member to leave them at their defaults:

- **Approval before sending requests** (`requireHttpRequestApproval`, default on): Burp asks the member before an agent's HTTP/1.1 or HTTP/2 request goes out, unless the member auto-approved that target.
- **Approval before reading history** (`requireDataAccessApproval`, default on): Burp asks before proxy HTTP, WebSocket or Organizer history is read, unless the member chose "always allow".
- **Config editing off** (`configEditingTooling`, default off): `set_project_options` and `set_user_options` refuse until the member ticks "Enable tools that can edit your config".
- **Credentials filtered** (`filterConfigCredentials`, default on) when config is exported.
- Listens on `127.0.0.1:9876` by default, refuses requests whose `Host`, `Origin` or `Referer` is not `localhost` / `127.0.0.1`, and refuses browser requests, so a web page cannot drive it.

## Levels and the token question

The extension marks none of its tools with MCP annotations (`readOnlyHint`), and pill offers a read-only level for a local MCP server only through those annotations. So `capability_tiers` is `["standard"]`; Burp's approval prompts above are what keep an agent from sending traffic or reading history unseen.

The extension has no authentication token: its endpoint is loopback-only and unauthenticated, so any program on the machine can reach it while it is enabled. pill adds no token of its own; each agent session gets its own bridge process, started and stopped by pill on that machine, and calls always run on the machine where Burp is open. Like every connected integration, it is reachable from the owner's other machines and sandboxes by default once a project has an access grant; the owner can turn that off with the "Other machines and sandboxes" switch in Settings, which is worth doing for Burp unless remote threads need it, since a granted caller drives the member's Burp. `env_overrides` empties `API_ACCESS_TOKEN` and `MCP_PROXY_AUTH_TOKEN` (which the bridge would otherwise send as a bearer header or require of clients) and `SSE_URL` (a fallback target address).

## Transport and flags

`runtime.args` pins `--transport=streamablehttp` and the address `http://127.0.0.1:9876/mcp`. A different port set in Burp's MCP tab is not reachable: the setup steps say to keep 9876.

The bridge is built on Python `argparse` with abbreviations allowed. Every flag that would make it listen, spawn a program, send other headers or credentials, or change TLS checks is blocked with each prefix argparse resolves to it: `--port`, `--sse-port`, `--host`, `--sse-host`, `--allow-origin`, `--allowed-host`, `--auth-bearer-token`, `--expose-header`, `--stateless`, `--initialization-timeout` (server mode, which opens a port); `--named-server`, `--named-server-config`, `--pass-environment`, `--env` / `-e`, `--cwd` (spawn other programs); `--headers` / `-H`, `--client-id`, `--client-secret`, `--token-url`, `--username`, `--password`, `--digest` (credentials); `--verify-ssl`, `--no-verify-ssl` (TLS); and `--transport`. `--version`, `--debug` and `--log-level` stay open. The list was checked against the bridge's own parser (see [Checks](#checks)).

## Telemetry and updates

None found: the bridge makes no outbound call except to the pinned address, and has no update check or self-update command. pill's baseline (`DO_NOT_TRACK=1`, `NO_UPDATE_NOTIFIER=1`, `OTEL_SDK_DISABLED=1`, `DISABLE_TELEMETRY=1`) applies. The Burp extension's own telemetry, if any, is Burp's under the member's license.

## Webhooks and listeners

None opened by pill. The listener is Burp's, enabled by the member inside their own app on loopback. The manifest declares no triggers and `permissions.public_webhook` is absent.

## Profiles

Single profile, `xdg_env`, `per_machine`: it reaches the Burp open on the machine it is set up on.

## Connect check

`auth.flow` is `none` and no `test_mcp_tool` is set: a setup check may only call a tool its server marks read-only, and Burp marks none. Connect runs the MCP handshake (`initialize`, `tools/list`) through the bridge, which needs Burp open with the extension enabled. With nothing on `127.0.0.1:9876` the bridge exits with a connection error instead of waiting (see [Checks](#checks)), and the check says to open Burp Suite instead of the bridge's log: once a server fails, `mcp_probe`'s `closed_app` asks whether the loopback address in its own arguments refuses a connection.

## Advisories

- OSV (`PyPI` / `mcp-proxy` @ `0.15.2`): none (`{}` from `/v1/query`).
- The extension's repository (`PortSwigger/mcp-server`) publishes no security advisories.

## Notes

- The BApp Store listing says Burp Suite Professional also has a native MCP integration of its own. This entry uses the extension, which works on Community and Professional alike.

## Checks

Run in a clean cloud sandbox (Ubuntu 24.04, Linux x86_64) with the same `uv tool install` arguments pill uses:

- The wheel and source archive above were downloaded again and their SHA-256 matched.
- `uv tool install --no-cache --no-build mcp-proxy==0.15.2` built nothing from source; `mcp-proxy --version` prints `mcp-proxy 0.15.2`. The resolved `mcp` SDK is 1.30.0.
- A harness built on the bridge's own `ArgumentParser` checked 198 spellings that resolve to the 27 refused options (flags and their `--no-` forms): every one is blocked, and `--version`, `--debug` and `--log-level` stay open.
- With nothing listening on `127.0.0.1:9876`, the bridge started with the pinned arguments exits with code 1 and a connection error about one second after `initialize`; it does not hang.
- With a local stand-in for the extension (the `mcp` SDK's Streamable HTTP server on `127.0.0.1:9876/mcp`, one tool named and shaped like Burp's `url_encode`), the bridge relayed `initialize`, `tools/list` and `tools/call` over stdio: `url_encode` of `a b&c=d` returned `a%20b%26c%3Dd`, and the tool's `readOnlyHint` came through unchanged.
- Burp Suite itself is licensed software and was not run; its side was read from the extension's source.
