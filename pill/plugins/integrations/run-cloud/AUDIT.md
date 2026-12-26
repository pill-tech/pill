# Run Cloud: audit

Audited 2026-12-14. The metadata was read live from a local machine and again in a clean cloud sandbox.

| | |
|---|---|
| Tier | `official_remote_mcp`: closed-source hosted server, badged as such |
| Server | `https://mcp.run.cloud/mcp` (Run Cloud's own hosted MCP) |
| License | `LicenseRef-Proprietary-Remote-MCP` |
| Install | `remote_mcp`: nothing to install; the hub calls the hosted server itself (`hub_direct`) |
| Sign-in | `remote_mcp_oauth`: OAuth 2.1 with PKCE and dynamic client registration; the hub keeps tokens per profile (`oauth_token_set`) |
| Category | `software_cloud` / `monitoring_testing`, named "Run Cloud" |

## Provenance

Run Cloud's documentation, `https://docs.run.cloud/integrations/mcp.md` (HTTP 200, 2026-12-14), names this exact URL: "One URL, sign in with your run.cloud account". It says the server "speaks streamable HTTP and signs you in with OAuth 2.1 and dynamic client registration, so there is no API key to copy", and that "The MCP server does not accept API keys".

### OAuth, verified live

`GET https://mcp.run.cloud/.well-known/oauth-protected-resource` (also served at `/.well-known/oauth-protected-resource/mcp`) returns HTTP 200 with:
- `resource`: `https://mcp.run.cloud/mcp`
- `authorization_servers`: `["https://api.run.cloud/api/auth"]`
- `scopes_supported`: `simulators.read`, `simulators.write`, `apps.read`, `apps.write`, `builds.read`, `builds.write`, `offline_access`
- `bearer_methods_supported`: `["header"]`

`GET https://api.run.cloud/api/auth/.well-known/oauth-authorization-server` returns HTTP 200 with:
- `issuer`: `https://api.run.cloud/api/auth`
- `authorization_endpoint`: `.../oauth2/authorize`; `token_endpoint`: `.../oauth2/token`
- `registration_endpoint`: `.../oauth2/register` (dynamic client registration)
- `revocation_endpoint`: `.../oauth2/revoke`; `introspection_endpoint`: `.../oauth2/introspect`
- `code_challenge_methods_supported`: `["S256"]`; `response_types_supported`: `["code"]`
- `grant_types_supported`: `authorization_code`, `client_credentials`, `refresh_token`
- `token_endpoint_auth_methods_supported` includes `none` (a public client with PKCE)

`/oauth2/register` answers `GET` with 404, as a POST-only endpoint should. No client was registered during the audit, so no state was left behind.

The authorization server's metadata is also served at the RFC 8414 path-insertion address, `https://api.run.cloud/.well-known/oauth-authorization-server/api/auth` (HTTP 200, same document). So a client that follows the spec strictly from the issuer `https://api.run.cloud/api/auth` finds it too.

Run Cloud's docs ask that other clients use "a loopback callback (`http://localhost` or `http://127.0.0.1`)". The hub's remote-MCP engine (`pill/crates/hub/src/remote_mcp.rs`) now does the RFC 9728 and RFC 8414 discovery above, sends the RFC 8707 `resource` `https://mcp.run.cloud/mcp`, and registers a public client with a loopback `redirect_uri` (`http://127.0.0.1:<port>/`, `token_endpoint_auth_method: none`), as Run Cloud asks. The hub calls this server through that engine on every tool call (`pill/crates/hub/src/mcp_proxy.rs`). Confirm with one real sign-in before members see it.

An unauthenticated MCP `initialize` POST to `/mcp` returns `serverInfo.name` `run.cloud`, behind Cloudflare. Its `instructions` describe the tools below and say: "Stop simulators with stop_simulator when done; they are billed while they run."

## Why a hosted MCP, not the `runcloud` CLI

npm `runcloud` (`0.2.271`) claims `license: Apache-2.0` and `repository: git+https://github.com/newly-app/newly.git`. That repository returns **404** (`gh api repos/newly-app/newly`): it is private or gone. So:
- The CLI's source can't be audited or matched to the published tarball.
- GitHub security advisories can't be checked against its repository, which `audit-integrations.mjs` does for every built-in.

It can't honestly carry `open_source_cli`. The hosted MCP is Run Cloud's documented, maintained agent interface, so it ships as `official_remote_mcp` and is badged closed source. Private local wrapper scripts around Run Cloud are not published, versioned or auditable upstreams. They are therefore excluded, and none of their names is used as an alias.

## What it can do

The documentation and the server's own `instructions` list these tools:
- sessions: start, list, keep alive, tag and stop iOS simulators and Android emulators;
- apps: upload (`create_app_upload`, a signed `PUT`, `finish_app_upload`), install, launch and reload;
- screens and interaction: open URLs or deep links, screenshots, on-screen elements, device logs, taps, swipes, typing, keys, hardware buttons and rotation;
- recordings and media;
- Xcode builds for the simulator. These send the project's source to Run Cloud.

`capability_tiers` is `["read_only", "standard"]`:
- **Read-only grants** are held three ways, never advisory alone (`auth.remote_mcp_oauth.read_only_enforcement: "both"`; see `notion/AUDIT.md:28` on per-tool filtering):
  - **The safety note.** On a Read-only grant, agents are told to only list and look at simulators, apps and builds, and never to start, drive, install on or stop a simulator. The hub's engine holds it too (the two points below).
  - **Scopes.** A Read-only sign-in asks only for `simulators.read`, `apps.read`, `builds.read` and `offline_access` (`auth.remote_mcp_oauth.scopes.read_only`); Standard adds the three `.write` scopes. The hub's engine checks the token answer's `scope` against what was asked. Every scope named is one the server's RFC 9728 and RFC 8414 metadata list (re-read in a clean cloud sandbox, 2026-12-15 00:04 UTC).
  - **Annotations.** Run Cloud's live `tools/list` (read without sign-in during the audit) has **47 tools, all annotated: 16 with `readOnlyHint: true`** (`list_simulators`, `get_simulator`, `take_screenshot`, `read_screen`, `get_device_logs`, `list_apps`, and the build and recording getters) and 31 without. Each tool also names its own OAuth scopes in `_meta.securitySchemes`. The engine lists and calls only the 16, and refuses the rest. "What it can do" above matches that list. A re-read of `tools/list` on 2026-12-15 (same sandbox) got `initialize` 200 but `tools/list` HTTP 502, so the counts are from the earlier read.
  - The engine (`pill/crates/hub/src/remote_mcp.rs`) also strips `_meta` (`openai/outputTemplate`, `ui.resourceUri`, `securitySchemes`) from every tool and result before an agent sees it, and hides a tool whose `openai/visibility` is not `"public"`.
  - The scope check and the tool filter run on every list and call the hub makes to this server (`ToolPolicy::new`, `tools_for_model`, `authorize_tool_call`).
- **Standard grants** may start, drive and stop simulators, upload apps and build.
- There is no admin level: the server cannot reach API keys, billing settings or other organizations ("It cannot see your API keys, secrets, billing settings or other organizations you belong to").

## Billing and limits (as Run Cloud states them)

- Simulators are billed to the organization chosen at sign-in, at $0.02 per active simulator minute.
- MCP sessions close after 5 minutes without activity and after 30 minutes at most.
- An organization can have at most 3 running while an agent is starting them.

Pill adds its own billing guard on top, in the hub's remote-MCP engine (`pill/crates/hub/src/integrations/run_cloud_guard.rs`), on every tool call to this server:
- **Owner and heartbeat.** Each simulator `start_simulator` returns is kept with the thread that started it, the profile, when it started and when it was last used. Any call of the owner that names it counts as a heartbeat. `stop_simulator` lets it go. An idle one gets a reminder every 15 minutes, sent to the owning thread's sessions with this server under the same profile and added to that thread's next result, until it is stopped. The record is kept in memory only, by profile and simulator, and lets a simulator go 35 minutes after its last use: Run Cloud's own 30-minute cap has closed it by then, so the notes say it "may still be billed" rather than that it is.
- **Handoff.** A call from another thread that names an owned simulator still goes through, with a warning. The warning never names the owner, which may be another project's thread. The owner hands it over with `set_simulator_tags` and a `pill-handoff=<thread id>` tag. It becomes that thread's on its next call.
- **Upload size.** `create_app_upload` and `upload_app` are checked before anything is sent or billed. An `.xcarchive` is refused, and so is DerivedData itself, a project's whole folder in it, its `Intermediates.noindex`, `Index.noindex` or `ModuleCache.noindex`, or anything in it outside `Build/Products`. A built `.app` or `.app.zip` under `DerivedData/<project>/Build/Products/<config>-iphonesimulator`, where Xcode puts it, is fine. A declared size past 1024 MiB is refused too; a size is read as a whole, decimal or scientific number, or as text with a unit (`"1.5 GB"`). Past 256 MiB, an unzipped `.app` or `.tar`, or a device `.ipa` goes through with a warning. Both limits can be changed on the hub (`PILL_RUN_CLOUD_UPLOAD_MOST_MIB`, `PILL_RUN_CLOUD_UPLOAD_WARN_MIB`). The argument names read for size and file name come from Run Cloud's documentation, since its live `tools/list` was offline on 2026-12-18 (HTTP 503 `service_unavailable`). Every common spelling is read (`sizeBytes`, `fileSize`, `size`, `filename`, `fileName`, `path` and others). Re-read the live schemas when the server is back.

What the guard says is added to the call's result as one more text item, so the agent reads it. A refused upload comes back as a tool error that says what to upload instead.

## Checks

- **Data leaves the workspace.** Every call, uploaded app, Xcode project source sent for a cloud build, and screenshot goes to Run Cloud. `tips` and `safety_notes` say so, and the badge marks it closed source.
- **Network.** `mcp.run.cloud` (the MCP server) and `api.run.cloud` (its OAuth authorization server).
  - Uploads use a short-lived signed URL that the server returns. The example has agents `PUT` the file to that URL themselves, outside this integration's hub-direct traffic. The live `create_app_upload` description says to "run the returned curl command with the local path", and nothing enforces the example over it. An agent that uses the returned curl command instead should check it is a plain `PUT` of that one file to that signed URL, and nothing else.
- **No program, no listener.** A remote MCP runs nothing on a node. Its triggers are the hub's own calls of three read tools (Triggers, below).

## Triggers

The live `tools/list` was read again on 2026-12-26, without a sign-in (47 tools, 16 of them `readOnlyHint: true`), and each answer below on a signed-in account, nothing started or changed:

| Trigger | Tool and arguments | Answer |
|---|---|---|
| `xcode_build.status_changed` | `get_xcode_build` `buildId` | `{"build": {"buildId", "status", "stage", "failure", "app", ...}}` |
| `xcode_builds.status_changed` | `list_xcode_builds` `limit` (50 at most) | `{"builds": [...]}`, newest first |
| `simulators.status_changed` | `list_simulators` `includeEnded`, `platform` | `{"simulators": [{"simulatorId", "status", "platform", "expiresAt", "releasedAt", ...}]}`, newest first |

- **A poll never keeps a simulator running.** Run Cloud closes a session after 5 minutes without activity and bills it until then. It doesn't say whether `get_simulator`, which names one, counts as activity, so no trigger calls it: one simulator is followed by filtering the list on `simulatorId`. `keep_simulator_alive` isn't marked `readOnlyHint: true`, and is never polled. The hub's own guard above sees none of these calls, so a trigger is no heartbeat there either.
- **A build that ended first.** `xcode_build.status_changed` passes on a change alone, and its first poll only takes note: a build already finished when the subscription starts is never reported (one can fail within a minute). Its description says to check it once with `get_xcode_build` after subscribing.
- **Each state once.** Builds and simulators are known by id and `status` together, so one that leaves the list is no event.
- **Only reading.** The hub calls a tool only if the server's own `tools/list` gives it `readOnlyHint: true` and no `destructiveHint: true`, looked at under each sign-in; otherwise the trigger calls nothing and says why.
- **Pace.** 20 seconds for one build, 60 for the lists.

## Re-audit

Re-read both `.well-known` documents and the MCP docs page whenever Run Cloud changes its MCP setup. There is no version to pin and nothing for the daily `integrations-cve-audit` workflow to check.
