# Audit: ElevenLabs (`dev.pill.elevenlabs`)

Audited 2026-12-26, for the move from the `elevenlabs/cli` program to ElevenLabs's own hosted MCP server (manifest
`0.3.0`), and again the same day signed in to a workspace on the global server (manifest `0.3.1`). The four servers'
metadata and Pill's client document were read live from a cloud sandbox, with no account and no token. What is still
open is under [Still to check](#still-to-check-with-a-signed-in-workspace).

| | |
|---|---|
| Tier | `official_remote_mcp`: closed-source hosted server, badged as such |
| Server | `https://{region.mcp}/v1/mcp` (Streamable HTTP), one per data-residency region, run by ElevenLabs |
| Documentation | https://elevenlabs.io/docs/eleven-api/resources/mcp-server (the manifest's `setup_url`), https://elevenlabs.io/docs/eleven-creative/mcp and https://elevenlabs.io/docs/eleven-agents/operate/hosted-mcp |
| License | `LicenseRef-Proprietary-Remote-MCP` |
| Install | `remote_mcp`: nothing is downloaded, so there is no version or checksum to pin and no CVE surface on a machine |
| Sign-in | `remote_mcp_oauth`: OAuth 2.1, PKCE `S256`, Pill's Client ID Metadata Document, a public client (`none`) |
| Levels | `read_only` and `standard`, Read-only held by scopes (`read_only_enforcement: "oauth_scopes"`, `require_granted_scope: true`) |
| Category | `web_media_design` / `video_audio_images` |

## Why the CLI was retired

Manifest `0.2.0` installed `elevenlabs/cli` 1.18.0 with an API key. Its macOS builds use `native-tls`
(`Security.framework`), and 1.21.0's still do. Pill's macOS sandbox denies the Keychain's services
(`com.apple.SecurityServer`), so a confined call on a Mac failed TLS with `client error
(Connect): bad certificate format`, exit 5. Opening the Keychain to a sandboxed program is not an option, and no
manifest setting picks another TLS library.

ElevenLabs's own local MCP server is no alternative: ElevenLabs deprecated it in August 2026 for the hosted one. The
hosted server runs nothing on any machine, keeps no key, and lets the person signing in see and approve each
permission, so it is the one way in here.

ElevenLabs also hosts `/v1/mcp-creative`, the creative tools alone. `/v1/mcp` has all of those and the voice agent
tools, which the CLI entry covered too, so it is the one used.

## Live checks (2026-12-26, no token)

For each region, `POST /v1/mcp` (MCP `initialize`) returns **HTTP 401** with `WWW-Authenticate: Bearer
resource_metadata="https://<server>/.well-known/oauth-protected-resource"`, on the server's own origin.

| Region | Server (`resource`, exactly) | Authorization server (`issuer`, exactly) | Sign-in page |
|---|---|---|---|
| `global` (default) | `https://api.elevenlabs.io/v1/mcp` | `https://api.us.elevenlabs.io` | `https://elevenlabs.io/app/oauth/authorize` |
| `eu` | `https://api.eu.residency.elevenlabs.io/v1/mcp` | `https://api.eu.residency.elevenlabs.io` | `https://eu.residency.elevenlabs.io/app/oauth/authorize` |
| `in` | `https://api.in.residency.elevenlabs.io/v1/mcp` | `https://api.in.residency.elevenlabs.io` | `https://in.residency.elevenlabs.io/app/oauth/authorize` |
| `sg` | `https://api.sg.residency.elevenlabs.io/v1/mcp` | `https://api.sg.residency.elevenlabs.io` | `https://sg.residency.elevenlabs.io/app/oauth/authorize` |

- **RFC 9728**, HTTP 200 in all four: the `resource` and `authorization_servers` above, `bearer_methods_supported`
  `["header"]`, and the same 17 `scopes_supported` (see Levels).
- **RFC 8414**, HTTP 200 in all four: `token_endpoint` `/v1/oauth/token` and `revocation_endpoint` `/v1/oauth/revoke`
  on the issuer, `code_challenge_methods_supported` `["S256"]`, `grant_types_supported` `["authorization_code",
  "refresh_token"]`, `token_endpoint_auth_methods_supported` `["none", "client_secret_post", "private_key_jwt"]`,
  `client_id_metadata_document_supported: true`, `authorization_response_iss_parameter_supported: true`, and **no
  `registration_endpoint`**.
- `https://pill.dev/oauth/client.json`, HTTP 200: `client_id` is that same address, `redirect_uris` is
  `["http://127.0.0.1:51180/", "https://app.pill.link/oauth/callback"]`, grants `authorization_code` and
  `refresh_token`, `token_endpoint_auth_method` `none`.

## Signed-in checks (2026-12-26, global server)

What a real sign-in gave, and what its token does:

| What | Found |
|---|---|
| Access token | A JWT, with `iss` `https://api.us.elevenlabs.io` (the issuer above, exactly) and `aud` `elevenlabs-api` |
| `scope` | In the token answer and in the JWT's `scope` claim, space-separated |
| Renewal | A `refresh_token`, with `expires_in: 3600` |
| `POST https://api.elevenlabs.io/v1/mcp` (`initialize`) with the token | HTTP 200, stateless Streamable HTTP |
| `POST /v1/oauth/revoke` | HTTP 200 |

- **The audience is a name, not an address.** `elevenlabs-api` is not the `resource` Pill asked for, so `0.3.0` refused
  every sign-in ("the access token is for another audience"). `token_audiences: ["elevenlabs-api"]` lets it through.
  Such a name says nothing of whose it is, so the hub takes it from a built-in's manifest alone, byte for byte, and only
  in a token whose `iss` is the authorization server found at sign-in. A token naming the server's own address would
  still pass.
- The three isolated regions were not signed in to. Each has its own issuer, which is what a token's `iss` is held to
  there; that their `aud` is the same name is assumed. Another one would be refused, never let through.

## Network

`permissions.network` is the hosts of the table under Live checks and no other: the four servers (three of them their
own authorization server), `api.us.elevenlabs.io` for the global one, and the four sign-in hosts. The `region` select
fills the address only from its own options, so no other host can be reached. An isolated region is a separate
environment with separate accounts, which the first setup step says.

## Sign-in

- `registration: "cimd"`: the server registers no clients, so Pill signs in with its own document, as it does for
  Dovetail. The hub reads the document before the browser opens and sends the browser back only to an address it lists.
- The manifest pins `redirect_uri` to `http://127.0.0.1:51180/`, one of the two addresses the document lists, so the
  member pastes the address the browser lands on back into Pill (the last setup step).
- No scope for a refresh token exists (`offline_access` is not among the 17), so none is asked for; the server lists
  the `refresh_token` grant all the same.

## Levels: Read-only and Standard

| Scope | Read-only | Standard |
|---|---|---|
| `user_read` | yes | yes |
| `speech_history_read` | yes | yes |
| `convai_read` (voice agents and their conversations) | yes | yes |
| `pronunciation_dictionaries_read` | yes | yes |
| `ads_read` | yes | yes |
| `text_to_speech` | | yes |
| `voice_generation` | | yes |
| `image_video_generation` | | yes |
| `flows` | | yes |
| `convai_write` | | yes |
| `pronunciation_dictionaries_write` | | yes |
| `ads_write` | | yes |
| `webhooks_write` | never asked for | never asked for |
| `workspace_members_read` | never asked for | never asked for |
| `workspace_members_invite` | never asked for | never asked for |
| `workspace_members_update` | never asked for | never asked for |
| `group_members_manage` | never asked for | never asked for |

- **Read-only** asks for the five read scopes: nothing that generates, spends credits or changes the workspace.
  `flows` has no read form, so it is left to Standard.
- **Standard** adds what makes and changes things. The last five are left out at every level: they administer the
  workspace, or send its events to an outside address.
- **How Read-only holds.** ElevenLabs's docs: the assistant "can only perform actions covered by the permissions you
  approve and by your role in the workspace". The token answer and the token both name what was granted, so
  `require_granted_scope` is `true`: a Read-only sign-in that says nothing of its scopes verifies nothing, and one that
  names a wider grant is refused.
- **No Admin level, and what that changes.** The CLI entry kept deletes for Admin. `convai_write` and `flows` cover
  creating, changing and deleting alike, so a Standard profile can delete a voice agent, and an agent's change is
  published at once, on `main` by default. A safety note has agents name each such change and confirm it first.

## What it can do

From ElevenLabs's documentation: speech (two takes a line), voice design, transcription, and, as Flow nodes through
`creative_generate_in_flow`, music, sound effects, dubbing, lipsync, voice changing and noise removal; images and
video; brand kits; and voice agents with their conversations, tools, knowledge base, tests, branches and issues. The
hints name only tools listed at https://elevenlabs.io/docs/eleven-creative/mcp. The agent tools' names are not
documented, so none is given.

The CLI had voice cloning and Studio projects; the documentation names no tool for either. The listing no longer promises cloning; a voice
cloned in the ElevenLabs app is still there to use. The `clone` search tags stay, so a member who asks is brought here
and told that.

## Credits and metered renders

Each generation, retry and Flow node run spends the workspace's credits, and ElevenLabs warns that retrying one that is
still running starts and charges another. ElevenLabs stays one of the providers Pill's render tools price and track,
used as Runway is:

1. `media_render_estimate` prices it, spending nothing.
2. `media_render_start` with no `command` opens its card and, over the cost threshold, waits for the owner's Approve. A
   `command` is refused: there is no program to run.
3. The agent calls the ElevenLabs tool, and reports progress, credits and the downloaded file with
   `media_render_update`.

This is guidance, not a fence: the hub does not hold back a generation called without a render, as it does not for
Runway.

**Output links.** Files come back as signed links on `elevenlabsusercontent.com` that expire about two hours later. The
agent downloads them itself, outside the hub's own calls, so that host is not in `permissions.network`.

## Containment

- `hub_direct`: the hub calls the server itself; no program, no files, no Keychain on any machine.
- `isolation: oauth_token_set`: each profile's tokens are its own, so two workspaces are two profiles.
- **No triggers.** A remote MCP declares none, so the CLI entry's `conversations.new` poll is gone, and routines that
  started on it no longer run. A tip says so.
- No telemetry setting applies: nothing runs on a machine.

## Moving from the CLI

A profile made with an API key is signed in again in place, so the projects given it keep their access:

- *When the hub starts on this version* it gives the connection this entry's tier and levels, lets its machine go, holds
  an Admin profile to Standard, and marks the profile signed out.
- *Signing in again* asks for the region and keeps it on the profile.
- *A project held to Read-only* on a profile signed in at Standard gets no ElevenLabs tools: a Standard sign-in's scopes
  never count as Read-only. It needs a second profile, signed in at Read-only.
- *The old key file stays on the machine that kept it.* The hub start lets that machine go, so Pill no longer knows
  where to delete the file: not when the profile signs in again, is removed or is disconnected. Deleting the key in
  ElevenLabs is what revokes it, and a tip has the member do that.

## Still to check with a signed-in workspace

- A sign-in in the Europe, India and Singapore environments: the access token's `iss` and `aud`.
- The real `tools/list` and its annotations, and that a Read-only profile is refused a generation.
- Whether a tool tells the plan's remaining credits (`user_read` is granted; the documentation names no such tool).

## Re-audit

Re-read both metadata documents in all four regions, and the three documentation pages, when ElevenLabs changes its MCP
setup. There is no version to pin and nothing for the daily advisory audit to check.
