# Runway: audit

Audited 2026-12-15. The metadata, sign-up and sign-in endpoints were read live. Manifest checks ran in a clean cloud sandbox.

Verified live 2026-12-17 with one real sign-in on a new Pill-owned Runway account (Free plan, 500 free credits, $0 charged): sign-in, the real `tools/list` and `resources/list`, and the upload flow into a generation. See [Live sign-in and tools](#live-sign-in-and-tools-2026-12-17). That sign-in used a loopback redirect, not the hub callback Pill's hub-run sign-in uses: see [the live end-to-end check](#live-end-to-end-check-before-runway-is-announced).

| | |
|---|---|
| Tier | `official_remote_mcp`: closed-source hosted server, badged as such |
| Server | `https://mcp.runwayml.com/mcp` (Runway's own hosted generation MCP) |
| License | `LicenseRef-Proprietary-Remote-MCP` |
| Install | `remote_mcp`: nothing to install; the hub calls the hosted server itself (`hub_direct`) |
| Sign-in | `remote_mcp_oauth`: OAuth 2.1 with PKCE (S256) and dynamic client registration; the hub keeps tokens per profile (`oauth_token_set`) |
| Levels | `read_only` and `standard`; Read-only held by tool annotations (`read_only_enforcement: "tool_annotations"`) |
| Category | `web_media_design` / `video_audio_images`, named "Runway" |

## Why not `runwayml/runway-api-mcp-server` with an API key

The obvious candidate is Runway's open-source `runwayml/runway-api-mcp-server` with `api_key_guided` (`RUNWAYML_API_SECRET`). It no longer holds up:

- **The repository is archived.** GitHub reports `archived: true`, last push 2026-09-30. It has no tags and no releases. Its README opens with "This repository has been archived" and sends readers to `https://dev.runwayml.com/agents` (developers integrating the API) or `https://runway.com/mcp` (everything else).
- **Runway never published it.** The only npm package by that name, `runway-api-mcp-server` `1.0.0` (2025-09-18), was published by a third party (npm maintainer `pablof7z`), not Runway. It is an older snapshot: `@modelcontextprotocol/sdk ^1.12.1` and no `express`, where the repository's last `package.json` has `^1.29.0`, Express and an HTTP entry point. Pinning it would ship an unofficial build under Runway's name.
- **Pill can't build it from source.** Pill's install strategies (`installer.rs`: `github_release`, `npm`, `uv`, `cargo`, `brew_fallback`, `system_binary`, `remote_mcp`) have no "build a git commit" path, and the repository's README asks for `npm install && npm run build` from a checkout.
- An archived upstream gets no security fixes, and `audit-integrations.mjs` would track advisories against a repository nobody maintains.

Runway's replacement for the same job, generating and editing video and images from an agent, is its hosted Runway MCP. Runway documents it as the way to connect "Claude, ChatGPT, and other LLM agents". So the built-in ships as that `official_remote_mcp`, with `remote_mcp_oauth` instead of `api_key_guided`.

### Why not Runway Dev MCP

Runway also runs `https://dev.runwayml.com/mcp` ("Runway Dev"). Its docs say it lets "a coding agent work against your Developer Portal account": look up tasks, manage model routers and read docs. They also say it "is separate from the generation MCP at mcp.runwayml.com, which creates media in chat". It doesn't generate media, so it isn't this integration.

## Provenance

- **Hosted tool surface: `runwayml/runway-mcp-plugin`** (MIT, not archived, last push 2026-09-11; read 2026-12-15). Runway's own agent plugin for Cursor and Grok (`.cursor-plugin/plugin.json`, `.grok-plugin/plugin.json`) wraps `https://mcp.runwayml.com/mcp` (its `.mcp.json`). `commands/runway.md`, `skills/runway-media/SKILL.md` and `skills/runway-workflows/SKILL.md` name the hosted tools and tell an agent how to use them. It was the primary source for this entry's hints until the signed-in `tools/list` was read on 2026-12-17; both plugin manifests also name Aleph, which is why `aliases` carries it (the live `whoami` lists `aleph-2`).
- `https://runway.com/mcp` (HTTP 200, 2026-12-15) links `https://mcp.runwayml.com/mcp`.
- `https://mcp.runwayml.com/` (HTTP 200) reads "Runway MCP server https://mcp.runwayml.com/mcp … You'll be prompted to sign in with your Runway account."
- Runway's help article "Connecting to Runway MCP" (`https://help.runwayml.com/hc/en-us/articles/51931843164691-Connecting-to-Runway-MCP`, updated 2026-12-14; HTTP 200 through the Help Center API) tells workspace admins to add "Runway with the name Runway and the URL https://mcp.runwayml.com/mcp". It also says:
  - "Runway MCP currently only supports Streamable HTTP, not SSE or stdio."
  - "You don't need an API key. … Then sign in with your Runway app account."
  - The models offered depend on the account's plan: "Seedance 2.0, Kling, Gen-4.5, Veo, GPT image 2, Nano Banana Pro and more".

### OAuth, verified live (2026-12-15)

An unauthenticated `GET /mcp` (or `POST` `initialize`) returns HTTP 401 `{"error":"missing_bearer"}` with:

`WWW-Authenticate: Bearer resource_metadata="https://mcp.runwayml.com/.well-known/oauth-protected-resource/mcp", scope="api:read_write", error="missing_bearer", realm="runway-mcp"`

`GET https://mcp.runwayml.com/.well-known/oauth-protected-resource` (and `…/oauth-protected-resource/mcp`) returns HTTP 200 with:
- `resource`: `https://mcp.runwayml.com/mcp`, `resource_name` `Runway`
- `authorization_servers`: `["https://mcp.runwayml.com"]`
- `scopes_supported`: `openid`, `api:read_write`
- `bearer_methods_supported`: `["header"]`

`GET https://mcp.runwayml.com/.well-known/oauth-authorization-server` returns HTTP 200 with:
- `issuer` `https://mcp.runwayml.com`, `authorization_endpoint` `/authorize`, `token_endpoint` `/token`, `registration_endpoint` `/register`
- `code_challenge_methods_supported`: `["S256"]`; `response_types_supported`: `["code"]`
- `grant_types_supported`: `authorization_code`, `refresh_token`
- `token_endpoint_auth_methods_supported`: `none`, `client_secret_post`, `client_secret_basic` (`none` makes a public client with PKCE possible)

**Loopback dynamic client registration: accepted.** The browser-use-cloud entry was deferred because its server refused a loopback redirect (`bfdbf7594`), so this was checked first:
- `POST /register` with `redirect_uris: ["http://127.0.0.1:53682/"]`, `token_endpoint_auth_method: "none"`, `grant_types: ["authorization_code", "refresh_token"]` returned **HTTP 201**. The response echoed the loopback redirect and carried a `client_id`.
- The `client_id` is a long signed token (`…g_v2.<payload>.<signature>`), so the registration appears to be stateless on Runway's side. The client is named "Pill integration audit", has no secret, and was never used to sign in.
- `GET /authorize` with that client, the same loopback `redirect_uri`, an S256 `code_challenge`, `scope=openid api:read_write` and `resource=https://mcp.runwayml.com/mcp` returned **HTTP 200**: a "Connect Runway" page. It reads "Unverified app · Pill integration audit wants to connect to your Runway account · Runway hasn't verified this app. Only continue if you added Runway to it yourself. After you sign in, you'll return to 127.0.0.1:53682", with "Continue to Runway" and "Cancel".
- The same request with an unregistered `redirect_uri` (`https://evil.example/`) returned **HTTP 400**, so Runway really checks the redirect against the registration.

The "Unverified app" screen is what every member will see, because Pill registers itself at sign-in. The first `setup_steps` entry says so, in Runway's own words.

## What it can do

`runwayml/runway-mcp-plugin` (`commands/runway.md`, `skills/runway-media/SKILL.md`, `skills/runway-workflows/SKILL.md`) documented the hosted tools first; the live `tools/list` below is now the source. The plugin's `generate_product_marketing_video` is not in it (replaced by `create_ad` and the `*_agent_run` tools), and `list_models`, `get_model` and `estimate_cost`, which the plugin doesn't name, are. The archived server's `runway_*` names are never claimed.

The tool descriptions carry the current models, ratios, durations and credit notes, so `quick_examples` sends agents to `list_models`, `get_model` and `estimate_cost` instead of naming models.

## Live sign-in and tools (2026-12-17)

Read with one real sign-in from a Dia browser profile, against `https://mcp.runwayml.com/mcp`. The account is Pill's own (Free plan, 500 free credits); nothing was charged, and 2 free credits went on one test image.

### 1. Sign-in: OAuth 2.1, PKCE S256, dynamic registration, loopback redirect

This sign-in was driven by hand, not through Pill's Settings. It registered and returned to a **loopback** redirect, `http://127.0.0.1:<port>/` (the shape of Pill's paste mode), and asked for `scope` `openid api:read_write`. Pill's hub-run sign-in works differently: with no `redirect_uri` pinned, a hub reached directly uses its own `https://<hub>/oauth/remote-mcp/callback` (registered through `register_https`, tailnet hosts included) and asks for the 401 challenge's scope alone, `api:read_write`. Neither was checked here; [the live end-to-end check](#live-end-to-end-check-before-runway-is-announced) covers them.

- Unauthenticated `initialize`: HTTP 401 with the same `WWW-Authenticate` as on 2026-12-15 (`scope="api:read_write"`, `error="missing_bearer"`).
- `POST /register` (`client_name` "Pill", `redirect_uris: ["http://127.0.0.1:<port>/"]`, `token_endpoint_auth_method: "none"`, `grant_types` `authorization_code` and `refresh_token`, `scope` `openid api:read_write`): HTTP 201, a stateless signed `client_id` (`mcp_reg_v2…`), no secret.
- The member's browser sees, in order:
  1. `mcp.runwayml.com/authorize`, "Connect Runway": "Unverified app · Pill wants to connect to your Runway account". **Continue to Runway**.
  2. `auth.runwayml.com/interaction/…`: "Runway MCP wants access to your Runway account" (name and email; workspace, generations and content; create, edit and delete; use credits). **Allow access**.
  3. With more than one workspace, a workspace picker. **Inferred, not seen:** Pill's account has one workspace, so the browser skipped it. The live `list_workspaces` describes it: switching means disconnecting and connecting again ("No set_workspace tool exists by design"). In Pill, Disconnect drops every Runway profile, so `setup_steps` tells members to add a profile per workspace instead (`multi_profile: true`).
  4. On the Free plan, `mcp.runwayml.com/connect-plans` ("Choose a plan · Runway") with **Continue to your app** at the top, which finishes connecting without a plan.
- The callback landed on `http://127.0.0.1:<port>/?code=…&state=…` with the `state` sent.
- `POST /token` with the `code_verifier` and RFC 8707 `resource=https://mcp.runwayml.com/mcp`: HTTP 200, `token_type` Bearer, an opaque token (not a JWT), `scope` `openid api:read_write`, `expires_in` 2591979 (about 30 days), and **no refresh token**. A member signs in again about monthly.
- `initialize`: `protocolVersion` `2025-06-18`, `serverInfo` `{ name: "Runway", version: "0.1.0" }`, capabilities `tools`, `resources` and the `io.modelcontextprotocol/skills` extension.

`setup_steps` follows these screens in order: Connect, the unverified-app page, sign-in and Allow access; the workspace pick, with one profile per workspace; then the Free-plan screen.

### 2. `tools/list`: 72 tools (63 for the model, 9 hidden)

Every tool carries `readOnlyHint` (and the writing ones `destructiveHint` where it applies).

- **23 read-only** (`readOnlyHint: true`, `destructiveHint: false`): `whoami`, `list_models`, `get_model`, `estimate_cost`, `get_skill`, `list_workspaces`, `list_brand_kits`, `get_brand_kit`, `list_workflows`, `get_workflow`, `validate_workflow_graph`, `get_workflow_docs`, `search_voices`, `list_characters`, `show_upload_picker`, `list_recent`, `search_asset`, `show_library`, `get_task`, `view_3d_model`, `show_plans_and_credits`, `get_agent_run`, `show_agent_run`.
- **40 that write or spend** (`readOnlyHint: false`): `run_workflow`, `create_workflow`, `save_workflow_version`, `generate_image`, `generate_video`, `swap_character`, `generate_3d_model`, `enhance_video_draft`, `edit_video`, `expand_video`, `generate_multishot_video`, `generate_music`, `generate_sound_effect`, `generate_speech`, `translate_video_audio`, `separate_audio`, `generate_talking_video`, `create_character`, `localize_ad`, `remove_image_background`, `remove_video_background`, `upscale_image`, `upscale_video`, `convert_video_to_hdr`, `enhance_frame_rate`, `stitch_videos`, `add_audio_to_video`, `analyze_video`, `analyze_audio`, `analyze_image`, `init_upload`, `complete_upload`, `import-claude-motion-from-url`, `share_asset`, `send_moderation_feedback`, `feedback`, `create_ad`, `answer_agent_run`, `message_agent_run`, `cancel_agent_run` (`destructiveHint: true`).
- **9 for Runway's MCP App views only** (`_meta.ui.visibility: ["app"]`), which `remote_mcp.rs` hides from the model and refuses if called: `search_asset_mentions`, `open_home`, `save_3d_view`, `open_3d_file`, `start_credits_checkout`, `track_home_interaction`, `track_media_viewer_event`, `get_ad_run_status`, `track_ad_director_next_step`.
- Results carry `_meta["runway/viewerTelemetry"]` (a viewer-events endpoint and token). `remote_mcp.rs` strips `_meta` whole from every result (`sanitize_tool_call_result`), so it never reaches a model.

### 3. `resources/list`: 11 resources

- Five workflow docs in Markdown: `runway://docs/workflows/{overview,authoring,models,node-catalog,examples}`. `resources/read` of `overview` returned HTTP 200, 1796 bytes. The read-only tool `get_workflow_docs` returns the same pages with live deprecation status, and `get_skill` returns task recipes, so `quick_examples` sends agents to those tools rather than to raw resources.
- Six MCP App views (`text/html;profile=mcp-app`): `ui://runway/{media-viewer-v2,media-viewer,upload-picker,ad-director-panel,credits-v2,credits-v1}.html`. Not for agents.

### 4. Upload into a generation

- `init_upload` (a 64×64, 198-byte PNG) returned `uploadId`, `uploadUrls` (plural, on `runway-datasets.s3.us-east-1.amazonaws.com`), `uploadHeaders`, `numberOfParts: 1` and a shell `curl` line. That line is why a safety note says never to run a command line the server returns; the hints say "URL(s)". A presigned S3 `PUT` URL can sign headers too, so both upload hints tell agents to send the returned `uploadHeaders` with it.
- A direct `PUT` of the bytes: HTTP 200 with an `ETag`.
- `complete_upload` with `parts: [{ partNumber: 1, etag }]`, required even for one part, returned an `assetId` and a reusable `assetUrl` on `d2jqrm6oza8nb6.cloudfront.net`.
- `estimate_cost` priced `generate_image` (`gen-4-image-turbo` with the `assetUrl` as `referenceImages[0]`) at 2 credits, spending nothing.
- `generate_image` took the `assetUrl`, and `get_task` reached `SUCCEEDED` (`ref_image_to_image_turbo`, a 1920×1088 PNG of 955,145 bytes).

## Levels: Read-only and Standard

`capability_tiers` is `["read_only", "standard"]`, with `auth.remote_mcp_oauth.read_only_enforcement: "tool_annotations"`:

- Runway's OAuth offers the one scope `api:read_write`, so a sign-in can't narrow a grant; Read-only can't be held by scopes.
- All 72 tools are annotated, and the 23 read-only ones were checked live to spend nothing. On a Read-only profile the hub's `ToolPolicy` (`remote_mcp.rs`) lists and calls only tools marked `readOnlyHint: true` and never `destructiveHint: true`, refusing the rest. That is enforced, not advisory.
- A Read-only profile can still identify the account, list models and workflows, price a call with `estimate_cost`, check credits and read finished tasks. It can't generate, upload (`init_upload` and `complete_upload` are marked as writes) or write. A safety note tells agents so.

`audit-integrations.mjs` pins both, and `runway_integration.rs` holds them with the Read-only note.

## Live end-to-end check before Runway is announced

The 2026-12-17 sign-in proves Runway's OAuth, tools and uploads, but not Pill's own sign-in path. Before any What's New mentions Runway, one live check on a Pill build must record:
- **A Connect through Pill's Settings** using the hub's HTTPS callback (`https://<hub>/oauth/remote-mcp/callback`, including a tailnet hostname) and `api:read_write` alone, with no `openid`. Record the registered redirect, the granted `scope` and the probe's tool count. If Runway's `/register` refuses an `https://` tailnet callback, or a token without `openid` doesn't work, Connect fails on the normal path.
- **A Read-only profile** that lists the 23 read-only tools above and refuses a write tool such as `generate_image`.

Until that check clears, Runway is held out of release announcements.

## Billing (as Runway states it)

- "Every image or video your assistant generates through MCP uses credits from your Runway account, the same way it would in the Runway app."
- "Runway MCP only supports Credits Mode": Unlimited Mode and Explore Mode don't apply. "A generation that is free in Unlimited Mode in the Runway app, such as an upscale, still costs credits when it runs through MCP."
- "Retries and regenerations are separate generations and each one uses credits."

The second `tips` entry and `setup_note` tell members this. The safety notes carry Runway's own agent guidance from `runwayml/runway-mcp-plugin`:
- "Generations consume Runway credits. For anything beyond a single quick generation, state the rough cost and confirm" (`skills/runway-media/SKILL.md`); "confirm before large batches or expensive models" (`commands/runway.md`). Agents check `show_plans_and_credits` and price the call with `estimate_cost` (free, read-only) when it matters.
- "On `task_failed`, relay the categorized `title` and `hint` rather than retrying blindly" (`skills/runway-media/SKILL.md`), since every retry is a new paid generation.
- "Do not turn a simple generation into a multi-step workflow" (`commands/runway.md`): `create_workflow` and `save_workflow_version` write to the member's Runway account, and `run_workflow` can fan out paid generations.

Those notes are guidance; the render gate is a fence. Before a `tools/call` leaves the hub, `mcp_proxy.rs` asks `media_render::mcp_direct_check`: a tool that spends credits (`generate_*`, `edit_video`, `upscale_*`, `analyze_video`, `analyze_audio`, `analyze_image`, `run_workflow`, `create_ad`, `message_agent_run`, `answer_agent_run` and the others in `METERED_RUNWAY`) is refused, nothing sent, unless its own thread has a Runway render of the tool's kind `queued` or `running` (`media_render_start`); one still `awaiting_approval` opens nothing. `estimate_cost`, reads, uploads, workflow edits and `cancel_agent_run` stay open. So does `create_character`: no credit cost is stated for it.

Runway's own files (`runwayml/runway-mcp-plugin`, read 2026-12-31) say the `analyze_*` tools "use credits" (`commands/runway.md`), and that an ad run "uses credits from the start, for its messages as well as its generations", with a reply able to approve "a plan, a generation or more spending" (`skills/runway-ads/SKILL.md`).

The refusal names the price each tool has, to pass as `live_quote`: `estimate_cost` for `generate_image` and `generate_video`, the only two it prices (`commands/runway.md`); `validate_workflow_graph` with `estimate_cost: true` for `run_workflow` (`skills/runway-workflows/SKILL.md`); the credits stated in the tool's own description for the rest. `media_render_estimate` prices only images and video by the second itself; any other operation, or a model it does not list, waits for the owner's Approve unless `live_quote` gives its credits.

- **By kind.** An image render opens `generate_image`; a video render, `generate_video`; a video upscale, `upscale_video`; a sound effect's, `generate_sound_effect`. Every other metered tool has no price in the catalog (`localize_ad`, `swap_character`, `generate_multishot_video`, `edit_video`, `upscale_image`, `run_workflow`, `create_ad`, `message_agent_run` and the rest), so only a render whose `operation` is that tool's own name opens it, once quoted or approved as that.
- **Tools added since.** A tool not named in `METERED_RUNWAY`, not marked read-only and named as the metered ones are (`generate_`, `analyze_`, `upscale_`, `edit_`, `expand_`, `localize_`, `enhance_`, `convert_`, `separate_`, `stitch_`, `swap_`, `translate_`, `remove_`) is held the same, opened by a render of its own name. It, and any other write this page does not list, is named once in the hub's log.
- **`approved: true`** passes on the owner's yes only in a thread the owner started. In any other (a routine's, the hub's, one another thread started) a render over the threshold waits for the Approve on its card.
- **Views** never call a metered tool: refused before a sign-in is renewed or anything is sent, and again once the server's own list is read.

Limits: a render under way opens the tools of its kind, not one call of a set size; one the agent drives opens them for 30 minutes after it was last reported on (`media_render_update`), then nothing until it is reported on again; a new write named unlike the metered ones stays open, said only in the log; and a hub told to leave `media_renders` out holds nothing in a thread.

### Output links expire

Runway's API docs (`https://docs.dev.runwayml.com/assets/outputs/`) say output URLs "are ephemeral: they will expire within 24-48 hours". The hosted server returns Runway output links too, so a safety note asks agents to download anything the member wants to keep.

## Checks

- **Data leaves the workspace.** Prompts, reference images and videos sent for editing go to Runway. `tips` and `safety_notes` say so, and the badge marks it closed source.
- **Network.** `mcp.runwayml.com` only: it is both the MCP server and its own OAuth authorization server, so the hub's metadata, registration, token and MCP calls all stay on it (`permissions.network`). The interactive sign-in hands the member's browser on to `auth.runwayml.com`: "Continue to Runway" on the consent page answers HTTP 303 to `https://auth.runwayml.com/oidc/auth` (checked live 2026-12-15, no sign-in). That is the member's browser, not hub traffic, so it is not listed.
- **Uploads and outputs.** Output links point at Runway's storage. An agent fetches those itself, outside this integration's hub-direct traffic, as Run Cloud's signed upload URLs are. Uploads cross the same boundary the other way: `init_upload` returns upload URLs (`uploadUrls` with `uploadHeaders`, and a ready-to-run `curl` line, as checked live), the agent `PUT`s the file's bytes to the URL itself with those headers, then calls `complete_upload`. A safety note tells agents never to run a command line the server returns, so a hosted server can only name a URL, never a shell command, on the member's machine.
- **No program, no triggers yet, no listener.** A remote MCP runs nothing on a node. There are no webhooks.
- **No API key path.** `audit-integrations.mjs` pins this entry to the hosted server and `remote_mcp_oauth`, and refuses the third-party npm `runway-api-mcp-server`, so a later edit can't quietly switch to the archived server.

## Triggers

None yet. `get_task` reads one task and is marked read-only (above), but the 2026-12-17 check kept neither its argument's name nor its answer, and what is public disagrees or is silent (read 2026-12-26). A directory's copy of the tool's inputs calls the argument `id` ("Provide exactly one of id or asset_id"); Runway's own plugin speaks of a `taskId`. The answer is said to hold a status (`PENDING`, `RUNNING`, `THROTTLED`, `SUCCEEDED`), a `kind` and, for a failure, `task_failed`, and nowhere under which names.

To add `task.status_changed`, with a signed-in account: read `get_task` in `tools/list`, call it once for a finished task (it spends nothing), and write the argument and the path to its status here.

## Re-audit

Re-read both `.well-known` documents, the help article and `https://runway.com/mcp` whenever Runway changes its MCP setup. With a signed-in profile, re-read `tools/list` too: a new tool without annotations is refused on Read-only, and one wrongly marked read-only would be let through, so check the read-only set against the list above. There is no version to pin and nothing for the daily `integrations-cve-audit` workflow to check ("hosted, not tracked").
