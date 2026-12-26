# fal.ai: audit

Audited 2026-12-22. The server's sign-in metadata, dynamic client registration and authorization endpoint were read live, without signing in. Manifest checks ran in a clean cloud sandbox.

**Not yet verified with a live fal account.** No one has signed in to the server, so its real `tools/list`, the tools' annotations and a paid run are unverified. See [Live end-to-end check](#live-end-to-end-check-before-fal-is-announced).

| | |
|---|---|
| Tier | `official_remote_mcp`: closed-source hosted server, badged as such |
| Server | `https://mcp.fal.ai/mcp-relay` (fal's own hosted model-generation MCP) |
| License | `LicenseRef-Proprietary-Remote-MCP` |
| Install | `remote_mcp`: nothing to install; the hub calls the hosted server itself (`hub_direct`) |
| Sign-in | `remote_mcp_oauth`: OAuth 2.1 with PKCE (S256) and dynamic client registration at `https://authkit.fal.ai`; the hub keeps tokens per profile (`oauth_token_set`) |
| Levels | `read_only` and `standard`; Read-only held by tool annotations (`read_only_enforcement: "tool_annotations"`) |
| Category | `web_media_design` / `video_audio_images`, named "fal.ai" |

## Why not `genmedia-cli`

fal's terminal client, `fal-ai-community/genmedia-cli`, was the first candidate (`api_key_guided`, `FAL_KEY`). It is rejected:

- **Its latest release bundles a vulnerable client.** The newest release is still `v0.7.1` (2026-10-22, read 2026-12-22 from GitHub Releases). The last commit (`66f7bf73b`, 2026-10-28) is unreleased. `v0.7.1` bundles `@fal-ai/client` `1.10.0`. That version's check for whether a URL belongs to fal can be fooled by a look-alike host such as `https://attackerfal.ai/x`, which then receives the `FAL_KEY` header. A model result or a prompt-injected URL is enough to trigger it.
- **It runs on the member's machine with the key in its environment.** Pill's egress allowlist for command-line integrations only applies to proxied runs. A local run of `genmedia-cli` would reach any host it was pointed at.
- **Other local risks.** Its `--download` path writes to locations the caller names. As a Bun-compiled binary, it also loads config from the folder it is started in. Both matter only because it runs locally with a key.

A hosted MCP has none of this: no local binary, no key on the node, and `@fal-ai/client` never runs in a member's workspace. If a `genmedia-cli` release ships a fixed `@fal-ai/client` (`1.11.0` or later is on npm), re-read it as a command-line option for members who want API-key billing.

### Why the model-generation relay, not fal's other MCP servers

fal runs three MCP servers. Its setup page (`https://fal.ai/docs/documentation/setting-up/mcp`) says which does what:

- **`https://mcp.fal.ai/mcp-relay`**: "This is the model-generation connection." Streamable HTTP with OAuth: "You don't need to create an API key or add an authorization header for these connections." This integration uses it.
- **`https://api.fal.ai/v1/mcp/platform`** (the Platform MCP): "account operations and serverless debugging". Live, an unauthenticated `initialize` answers HTTP 401 `{"error":{"type":"authorization_error","message":"API key authentication required"}}`, with no OAuth challenge. It is for teams running their own apps on fal, and it doesn't generate media.
- **`https://fal.ai/docs/mcp`**: "searches public documentation without accessing your account or generating media". Live, it answers `initialize` with no sign-in. The relay's own `search_docs` tool covers the same need.

## Provenance

- **fal's setup page**, `https://fal.ai/docs/documentation/setting-up/mcp` (HTTP 200, read 2026-12-22): names the relay URL, its transport and OAuth sign-in. It also gives the tool table and tool reference used below, and the "Active MCP account" billing rules.
- **`fal-ai/fal-mcp`** on GitHub (MIT, not archived, last push 2026-12-03): fal's own setup guides and client configs. Its README says "It is a hosted remote server … You don't need an API key, and nothing runs on your machine", and "The server itself is hosted by fal". The repository has no server code: the server is closed source.
- **The official MCP Registry** lists `io.github.fal-ai-community/mcp` ("fal.ai", status `active`, published 2026-11-07) with one remote, `streamable-http` at `https://mcp.fal.ai/mcp-relay`.
- `https://fal.ai/mcp` is fal's product page for the server and links the same URL.

## Sign-in, verified live (2026-12-22)

### Discovery

An unauthenticated `POST /mcp-relay` (`initialize`) answers HTTP 401 `{"error":"Authentication required"}` with:

`WWW-Authenticate: Bearer resource_metadata="https://mcp.fal.ai/.well-known/oauth-protected-resource/mcp-relay"`

The challenge names no `scope`.

`GET https://mcp.fal.ai/.well-known/oauth-protected-resource/mcp-relay` answers HTTP 200:
- `resource`: `https://mcp.fal.ai/mcp-relay`, the server's own address exactly
- `authorization_servers`: `["https://authkit.fal.ai"]`
- `scopes_supported`: `openid`, `profile`, `email`, `offline_access`
- `bearer_methods_supported`: `["header"]`

The origin's root document, `https://mcp.fal.ai/.well-known/oauth-protected-resource`, describes a different resource: `https://mcp.fal.ai/mcp`, signed in at `https://mcp.fal.ai`. Pill never reads it for this server. When the 401 challenge names `resource_metadata` on the server's own origin, the hub reads that one address and nothing else (`protected_resource_candidates`, `remote_mcp.rs`). That document then has to name `https://mcp.fal.ai/mcp-relay` exactly (`read_protected_resource`). It does.

`GET https://authkit.fal.ai/.well-known/oauth-authorization-server` answers HTTP 200. It is a WorkOS AuthKit authorization server:
- `issuer` `https://authkit.fal.ai`, matching the address the hub asked for, which the hub requires
- `authorization_endpoint` `/oauth2/authorize`, `token_endpoint` `/oauth2/token`, `registration_endpoint` `/oauth2/register`, `revocation_endpoint` `/oauth2/revoke`
- `code_challenge_methods_supported`: `["S256"]`; `response_types_supported`: `["code"]`
- `grant_types_supported`: `authorization_code`, `refresh_token`, plus device code and token exchange, which Pill doesn't use
- `token_endpoint_auth_methods_supported`: `none`, `client_secret_post`, `client_secret_basic`. `none` lets the hub sign in as a public client with PKCE.
- `scopes_supported`: `email`, `offline_access`, `openid`, `profile`
- `client_id_metadata_document_supported`: `true`. The manifest doesn't name a client metadata document, so the hub registers a client dynamically, as it does for Runway.

### Scopes

The manifest names no scopes. With none in the manifest or the challenge, the hub asks for what the resource metadata lists: `openid profile email offline_access` (`scopes_to_request`). `offline_access` asks for a refresh token, so a member shouldn't have to sign in again when the access token runs out. AuthKit offers dynamically registered clients only these four OpenID Connect scopes. None of them covers fal tools, so scopes can't narrow a grant.

### Dynamic client registration: the hub's callback is accepted

`POST https://authkit.fal.ai/oauth2/register` was sent the body the hub sends (`registration_request`): `token_endpoint_auth_method: "none"`, `grant_types` `authorization_code` and `refresh_token`, `response_types` `["code"]` and `scope` `openid profile email offline_access`. It was tried with three redirect addresses:

| `redirect_uris` | Answer |
|---|---|
| `https://hub.example.tail/oauth/remote-mcp/callback` (host redacted) (a hub on a tailnet name) | HTTP 201 |
| `https://hub.example-tailnet.ts.net/oauth/remote-mcp/callback` | HTTP 201 |
| `http://127.0.0.1:53682/` (loopback, the shape of Pill's paste mode) | HTTP 201 |

Each answer echoed the redirect. Each gave a `client_`-prefixed `client_id` with no secret, `token_endpoint_auth_method: "none"` and `application_type: "web"`. So the hub's own HTTPS callback, the normal path, is accepted. The pasted-loopback fallback is not needed, but it works too. AuthKit creates a new client for every registration, and the hub reuses a registration it already holds. The test clients were named "Pill integration audit" and none was used to sign in.

### Authorization: the resource is checked, so tokens carry it as their audience

With a client registered for `https://hub.example.tail/oauth/remote-mcp/callback` (host redacted), `GET /oauth2/authorize` was sent with an S256 `code_challenge` and `scope` `openid profile email offline_access`:

| `resource` | `redirect_uri` | Answer |
|---|---|---|
| `https://mcp.fal.ai/mcp-relay` | the registered one | HTTP 302 to fal's own sign-in, `https://fal.ai/connect/mcp?external_auth_id=…` |
| `https://evil.example/mcp` | the registered one | HTTP 302 back to the callback with `error=invalid_target` |
| `https://mcp.fal.ai/mcp` (fal's other resource) | the registered one | HTTP 302 back with `error=invalid_target` |
| `https://mcp.fal.ai/mcp-relay` | `https://evil.example/cb`, unregistered | HTTP 302 to AuthKit's error page, `error=invalid_redirect_uri` |

This matters because the hub checks every access token's audience (`verify_token_audience`). WorkOS documents that AuthKit "Access tokens will be issued with an `aud` claim that matches the requested `resource`" once the server's address is configured as a Resource Indicator. Without one, the audience is an id unique to the WorkOS environment, which the hub would refuse. `invalid_target` for any other `resource` shows that `https://mcp.fal.ai/mcp-relay` is a configured Resource Indicator. So a token from this sign-in should be issued for `https://mcp.fal.ai/mcp-relay`: the RFC 8707 `resource` the hub sends, and the one it checks. The unregistered redirect is refused, so AuthKit checks the redirect against the registration.

The member's browser goes from `authkit.fal.ai` to `fal.ai/connect/mcp`, fal's own sign-in and consent page. That is browser traffic, not the hub's, so `fal.ai` is not in `permissions.network`. The consent screen's wording wasn't seen, because that needs a fal account. WorkOS says dynamically registered clients "display an unverified application warning on the consent screen unless verified by WorkOS". `setup_steps` doesn't quote a screen nobody has seen.

### Hub compatibility

Read against `pill/crates/hub/src/remote_mcp.rs` and `remote_mcp_oauth.rs`:

- The resource and its authorization server are on different hosts (`mcp.fal.ai` to `authkit.fal.ai`), which the hub supports. The hub reads `authorization_servers` and checks each is a public `https://` address (`read_protected_resource`). It reads that server's RFC 8414 document at `/.well-known/oauth-authorization-server` and holds it to the issuer named (`discover_authorization_server`, `read_authorization_server`). Granola (`mcp-auth.granola.ai`) and Ashby (`mcp-auth.ashbyhq.com`) already sign in this way.
- PKCE S256, the `code` response type and every endpoint as a public `https://` address: all required by `read_authorization_server`, all met.
- Dynamic registration as a public client (`register_client`): AuthKit takes `none` and answers without a secret. The hub then uses `none` at the token endpoint.
- The redirect: the hub's own callback (`callback_redirect`, `https://<hub>/oauth/remote-mcp/callback`) was accepted, as shown above.
- The token's audience: see above.

No incompatibility was found. Nothing in the hub changes for this integration.

## What it can do

From fal's setup page (tool table and tool reference) and the `fal-ai/fal-mcp` README, which list the same eleven tools:

| Tool | What it does | Spends or writes? |
|---|---|---|
| `search_models` | Search the model catalog by keyword or category | No |
| `recommend_model` | Candidate models for a described task | No |
| `get_model_schema` | A model's input and output parameters | No |
| `get_pricing` | A model's price, up to 50 models at once | No |
| `search_docs` | Search fal's documentation | No |
| `check_job` | A job's status | No |
| `get_job_result` | A finished job's output | No |
| `run_model` | Run a model with a bounded wait (45 s by default) | **Yes**: a paid run |
| `submit_job` | Queue a long-running job | **Yes**: a paid run |
| `cancel_job` | Cancel a queued or running job | Yes: changes a job |
| `upload_file` | A signed upload URL, or upload from a public URL or base64 data | Yes: stores a file on fal's CDN |

fal also says: "Tool availability can change; use your client's tool list to see what is enabled." The agent hints name these tools only. They take model choice, inputs and prices from `recommend_model`, `get_model_schema` and `get_pricing`, and never name models.

Guidance from fal's tool reference that the hints carry:

- "For long-running models (video, 3D, training), use `submit_job` → `check_job` → `get_job_result` from the start." Pass `status_url` and `response_url` back, and respect `poll_after_seconds`. "Do not resubmit to check progress: another `run_model` or `submit_job` call creates a new billable job."
- `store_payload: false` "disable[s] request payload storage in fal and omit[s] `recipe.input` from the response". A quick example suggests it for private prompts.
- Local files go through `upload_file` with `prepare_upload: true`, `file_name` and `file_size` (1 byte to 90 MB). The client then PUTs "the raw bytes … to the returned `upload_url` with HTTP PUT and the returned headers. Do not add an Authorization header or follow redirects; keep the signed upload URL private". `file_url` is used only after a 2xx PUT. "The hosted server cannot read a local path."

## Levels: Read-only and Standard

`capability_tiers` is `["read_only", "standard"]`, with `auth.remote_mcp_oauth.read_only_enforcement: "tool_annotations"`:

- Scopes can't hold Read-only: AuthKit offers only the four OpenID Connect scopes, and they say nothing about fal tools.
- The hub's `ToolPolicy` (`remote_mcp.rs`) enforces Read-only rather than advising it. On a Read-only profile it lists and calls only tools marked `readOnlyHint: true` and never `destructiveHint: true`, and it refuses every other tool. A tool with no annotations is refused.
- **Whether fal annotates its tools is unverified.** Reading `tools/list` needs a signed-in session. If fal marks the seven reads above as read-only, a Read-only profile can find, inspect and price models and read finished jobs, but can't run, queue, cancel or upload. If fal annotates nothing, a Read-only profile lists no tools at all. That fails closed: it never lets a paid run through. A safety note tells agents which tools a Read-only grant may use "where fal marks them read-only".

`audit-integrations.mjs` pins both, and `fal_ai_integration.rs` holds them along with the Read-only note.

## Live end-to-end check before fal is announced

Before any release note mentions fal.ai, one live check on a Pill build, with a real fal account, must record:

- **A Connect through Pill's Settings** using the hub's HTTPS callback (`https://<hub>/oauth/remote-mcp/callback`). Record the consent screens in order, the granted `scope`, and whether a refresh token comes back (`offline_access`). Also record the access token's `aud`, which should be `https://mcp.fal.ai/mcp-relay`, and the probe's tool count. Fix `setup_steps` to match the screens if they differ.
- **A refresh after the access token expires.** Let the first access token run out, or wait past its `expires_in`, then make a tool call, so the hub refreshes it. The hub's refresh (`refresh_tokens`, `remote_mcp.rs`) checks the new token's audience as the sign-in did (`verify_token_audience`). Record the refreshed token's `aud` and whether a new refresh token came back with it. If AuthKit drops the resource on refresh, the audience becomes an id the hub refuses, and the profile signs out at its first expiry rather than at sign-in.
- **The real `tools/list`**: names, annotations, and any tools that are hidden or only for an app view. Update this file's tool table and the Read-only safety note to match. If fal doesn't annotate its tools, record that Read-only lists nothing. Then either drop `read_only` from `capability_tiers` or keep it as a level that fails closed and say so in the copy.
- **A Read-only profile** that lists only the reads and refuses `run_model`.
- **One cheap run**: price an image model with `get_pricing`, run it with `store_payload: false`, then download the output. Also try `upload_file` with `prepare_upload: true` and one small PUT.

Until that check clears, fal.ai stays out of release announcements.

## Billing (as fal states it)

- "Generations use fal credits. Confirm the estimated cost before approving generation." fal's own sample prompts tell agents to "Show the estimated cost. Ask for approval before generation". fal also says those prompts "do not add a server-side approval gate". So the safety notes ask agents to price with `get_pricing` and confirm anything beyond a single quick image. Pill adds no limit of its own.
- **Which account pays.** Under "Active MCP account": "Uploads and new generations use this account and its credits across your connected apps. … Your personal account is the default until you choose another." The choice is made at fal's dashboard under MCP & connectors (`https://fal.ai/dashboard/ai-tools`, behind sign-in). It applies to all of that fal user's OAuth connections, so a Pill profile can't pick a team by itself. Separate Pill profiles are for separate fal sign-ins. "If access to the selected account fails, operations stop instead of using personal credits." The second `setup_steps` entry and a safety note say so.
- **Retries are paid runs.** Resubmitting creates "a new billable job". The safety notes say to poll with `check_job` instead, and to relay a failure rather than retrying blindly.

### Output links expire

`run_model` and `submit_job` take `expiration_seconds`, a "CDN lifetime in seconds for generated media", and use the account default if it's left out. A safety note asks agents to download anything the member wants to keep.

## Checks

- **Data leaves the workspace.** Prompts, model inputs and uploaded files go to fal. `tips` and `safety_notes` say so, and the badge marks the server closed source.
- **Network.** `permissions.network` lists `mcp.fal.ai` (the MCP server and its resource metadata) and `authkit.fal.ai` (authorization server metadata, registration, token and revocation). That is all the hub's own traffic. `fal.ai` (sign-in pages) is reached only by the member's browser. fal's CDN, upload and result links are fetched by the agent itself, outside this integration's hub traffic, as with Runway's and Run Cloud's signed URLs. A safety note says never to run a command line the server returns, so a hosted server can only name a URL, never a command on the member's machine.
- **No API key path.** The relay's own GET answer says it also takes `Authorization: Key <key_id>:<key_secret>` with a fal API key. Pill doesn't offer that path: it wasn't checked live, fal documents OAuth as the way to connect apps, and a key would bill the key's owning account rather than the Active MCP account. `audit-integrations.mjs` pins this entry to OAuth with no secrets, and refuses `genmedia-cli` and `FAL_KEY` in the manifest.
- **No program, no listener.** A remote MCP runs nothing on a node, and its one trigger is the hub's own call of a tool that reads (below). There are no webhooks.

## Triggers

One poll every 15 s: `job.status_changed`, `check_job` `{endpoint_id, request_id}`; `status` is watched. Read from fal's tool reference (`https://fal.ai/docs/documentation/setting-up/mcp`, 2026-12-26): both arguments, and `status: "COMPLETED"` with a `response_url` in the answer. Not called signed in.

- **`COMPLETED` is not success.** fal's queue says it of a failed request too, with an `error` and `error_type` beside it (`https://fal.ai/docs/documentation/model-apis/inference/queue`). Whether `check_job` hands those on is not documented, so no field here promises them: `get_job_result` tells.
- **A job that ended first is never told.** The first poll only takes note, and it is made as the subscription starts: a fast job may be done by then, and nothing changes after. The description says to call `check_job` once after subscribing.
- **It starts nothing and costs nothing**: `check_job` reads a job that is already queued. No trigger names `run_model` or `submit_job`.
- **No URL is taken.** The tool also takes a `status_url`; the trigger leaves it out, so nothing a listener gives names an address.
- **`poll_after_seconds` is not followed**: a trigger's pace is fixed. 15 seconds, and a `429` or `Retry-After` is waited out.
- **For a live subscription alone** (`subscription_only`): one job ends, and a routine would go on asking about it for good.
- **Read-only.** The hub calls it only if `tools/list` marks it `readOnlyHint: true`; not seen signed in. If it does not, the trigger calls nothing and says so.

## Re-audit

Re-read both `.well-known` documents, fal's setup page and `fal-ai/fal-mcp` whenever fal changes its MCP setup. Check in particular that `resource_metadata` still points to the `/mcp-relay` document, and that `/oauth2/authorize` still takes `resource=https://mcp.fal.ai/mcp-relay`. With a signed-in profile, re-read `tools/list` too. A new tool without annotations is refused on Read-only. A tool wrongly marked read-only would be allowed through, so check the read-only set against the table above. There is no version to pin and nothing for the daily `integrations-cve-audit` workflow to check ("hosted, not tracked").
