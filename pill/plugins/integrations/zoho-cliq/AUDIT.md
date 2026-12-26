# Audit: Zoho Cliq (`dev.pill.zoho-cliq`)

`dev.pill.zoho-cliq` · package `0.2.0` · audited 2026-12-18.

| | |
|---|---|
| Program | `pill-zoho-cliq`, pill's own helper, built from https://github.com/pill-tech/pill (`crates/plugin/src/bin/pill-zoho-cliq.rs`) |
| Upstream | https://github.com/pill-tech/pill |
| License | `MIT`, as the rest of pill |
| Install | `system_binary`: it ships in every pill release beside `pill-node`, and the node finds it there |
| Talks to | Zoho Cliq's REST API v2 (https://www.zoho.com/cliq/help/restapi/v2/) and Zoho Accounts' OAuth 2.0, nothing else |
| Tier | `open_source_cli` |
| Runs | `any_node` on macos and linux; proxied through the hub |

## Why a helper of pill's own

Zoho's hosted MCP server for Cliq (`cliq.zohomcp.<tld>`) runs every action through one opaque `ZohoMCP_executeTool` on a full-access sign-in. Nothing in it can be held to reading, and it has nothing to poll. The REST API has both: each endpoint names its own OAuth scope, and the chat and message lists take times to read from. The helper is a small Rust program with no dependency outside pill's own (hyper, rustls with `ring`, serde): it reads one access token from its environment, calls one Zoho data center, prints JSON and keeps nothing.

## Sign-in

- `auth.flow` `oauth_pkce`, run by the hub (its redirect is the hub's own callback where the hub's name is a public one, else `http://127.0.0.1:51180/` pasted back): the member's own Zoho OAuth client (API Console, Server-based Application, multi-DC turned on outside the United States), PKCE `S256`, a fresh `state`, `access_type=offline&prompt=consent` so a refresh token is granted, and the scopes joined with commas as Zoho takes them.
- The refresh token, the client and its secret stay encrypted in the hub's key store. The machine only ever holds the short-lived access token, as `ZOHO_CLIQ_ACCESS_TOKEN`, renewed by the hub before it runs out and taken back when the profile signs out.
- A refresh Zoho refuses for good (`invalid_code`, `invalid_grant`) signs the profile out and takes the token back from the machine; one that fails otherwise is tried again later, waiting longer each time (up to an hour).
- Every request sends `Authorization: Zoho-oauthtoken <token>` to `https://cliq.<domain>/api/v2` of the profile's data center alone; a `401` is told as signed out, never printed with the token.

## Levels, held by Zoho

| Level | Scopes asked for | Subcommands |
|---|---|---|
| Read-only | `ZohoCliq.Chats.READ`, `ZohoCliq.Channels.READ`, `ZohoCliq.Messages.READ`, `ZohoCliq.Users.READ`, `ZohoCliq.Attachments.READ` | `chats`, `channels`, `read`, `find`, `user`, `download`, `new`, `check` |
| Standard | the above, and `ZohoCliq.Messages.CREATE`, `ZohoCliq.Messages.UPDATE`, `ZohoCliq.Attachments.CREATE`, `ZohoCliq.Webhooks.CREATE` | the above, and `send`, `edit`, `upload` |

A Read-only profile signs in with reading scopes alone, so Zoho itself refuses a send even outside pill; `runtime.tier_subcommands` holds the same line on the machine. A sign-in whose granted scopes reach past what Read-only asked for is refused, and lowering a profile's level signs it out. `ZohoCliq.Attachments.READ` is asked at Read-only because `download` (`GET /api/v2/files/<id>`) needs it and changes nothing. `download` writes a new file only (`create_new`), never over one already there. Nothing runs forever: there is no `watch`, and `watch` is blocked.

## Polling, never a webhook

`triggers[messages.new]` is a `poll` every 30 seconds: `pill-zoho-cliq new --since {cursor} --json` lists the chats and channels that moved since the cursor (`GET /api/v2/chats` and `GET /api/v2/channels` with `modified_after`), reads each one's messages since then (`GET /api/v2/chats/<chat_id>/messages` with `fromtime`), and prints them oldest first, each once. `cursor_field` is the message's `time` (milliseconds), `dedupe_key` its `id`. A first poll with no cursor looks back ten minutes, and the node only takes note of what it finds. Zoho never calls in: pill opens no address for it.

`triggers[chat.message]` is a `poll` every 15 seconds of one chat: `pill-zoho-cliq read {param:chat} --limit 50 --json` (`GET /api/v2/chats/<chat_id>/messages`). It takes no `--from {cursor}` on purpose: a trigger that reads by a cursor passes nothing on until a poll finds nothing new, and in a chat being talked in that swallows the first replies. The page is noted at once instead. The chat's id is held to letters, digits, `_`, `-`, `.` and `@`.

**Not proven, to check on a real account before this is relied on:** Zoho's documentation says neither what order `messages` come in nor which end `limit` counts from, and `read` prints them as they came. If they come newest first, several new messages in one poll are passed on in reverse. If `limit` counts from the oldest, a chat with over 50 messages never sets it off. If it counts from the newest, a message deleted can bring an older one up as new.

## Data centers

Each profile reaches the one data center it picks (`auth.fields` `region`, a `select` whose options give `vars.domain`). The sign-in runs on `accounts.<domain>` and the API on `cliq.<domain>`:

| Region | Domain | Sign-in host | API host |
|---|---|---|---|
| `us` | `zoho.com` | `accounts.zoho.com` | `cliq.zoho.com` |
| `eu` | `zoho.eu` | `accounts.zoho.eu` | `cliq.zoho.eu` |
| `in` | `zoho.in` | `accounts.zoho.in` | `cliq.zoho.in` |
| `au` | `zoho.com.au` | `accounts.zoho.com.au` | `cliq.zoho.com.au` |
| `ca` | `zohocloud.ca` | `accounts.zohocloud.ca` | `cliq.zohocloud.ca` |
| `sa` | `zoho.sa` | `accounts.zoho.sa` | `cliq.zoho.sa` |
| `jp` | `zoho.jp` | `accounts.zoho.jp` | `cliq.zoho.jp` |
| `ae` | `zoho.ae` | `accounts.zoho.ae` | `cliq.zoho.ae` |
| `uk` | `zoho.uk` | `accounts.zoho.uk` | `cliq.zoho.uk` |

Canada is served on `zohocloud.ca`, not `zoho.ca`. The sign-in hosts are the hub's alone: the machine runs `pill-zoho-cliq` against the API, so `permissions.network` lists the 9 `cliq.<domain>` hosts and no other. The hosted MCP hosts (`*.zohomcp.*`, `mcp.zoho.*`) are no longer reached. A code returned from another data center than the profile's (Zoho's return names it, `location`) is refused with that data center named; the return's `accounts-server` is never used as a host.
