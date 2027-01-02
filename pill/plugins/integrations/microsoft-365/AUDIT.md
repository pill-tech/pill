# Microsoft 365: audit

Audited 2026-12-22. The published tarball's `dist/*.js` and `dist/lib/*.js` were read, and the package was installed with its install scripts off and run over stdio in clean Linux cloud sandboxes, with the arguments and variables this manifest gives it. No Microsoft account was signed in: what happens after a sign-in is read from the code.

| | |
|---|---|
| Upstream | https://github.com/Softeria/ms-365-mcp-server |
| License | `MIT` (npm metadata, the tarball's `LICENSE`) |
| Program | `ms-365-mcp-server` (open_source_mcp, runtime `stdio_mcp`) |
| Pin | `npm` `@softeria/ms-365-mcp-server` at exactly `0.207.2`, install scripts off, `no_auto_update: true` |
| Auth | `device_code`: Personal, or Work or school |
| Levels | Read-only and Standard |
| Category | `everyday_personal` / `mail_calendar` |

## Provenance

- Tarball: `https://registry.npmjs.org/@softeria/ms-365-mcp-server/-/ms-365-mcp-server-0.207.2.tgz`
- SHA-512: `sha512-YKxYE1kvDQUfCmJgZrprz87rswRbBZFIopzn6Rxq+KW7aHOGqmSZll1tv/TEqfFPK/I2B15ZyIDkRf5HIb5KrQ==`
- SHA-1: `fe16cd3e7af04fdbc6d8713673f0db3ea27e9032`
- Both were worked out from the downloaded tarball and match the registry. npm checks the SHA-512 on install.
- `gitHead`: `119cd2baca7fee52652e0bfeaf5e20c184ab67fb`.
- Published from GitHub Actions through npm's trusted publishing (OIDC), with an SLSA provenance v1 attestation. The attestation names the same SHA-512, the repository `Softeria/ms-365-mcp-server`, its workflow `.github/workflows/release.yml` on `main`, and the commit above.
- The installed tree is 185 packages. One of them, the optional `keytar@7.9.0`, has an install script (a native keychain module). With scripts off it is never built, and the server is told not to use it (see below). `npm audit` reported 0 known vulnerabilities.

## Advisories

Both are fixed in the pinned version, checked in its code:

- **`GHSA-9w34-3f56-vwmh`** (settings taken from a `.env` file in the working folder). `dist/load-env.js` now takes four names from that file and ignores every other: `MS365_MCP_CLIENT_ID`, `MS365_MCP_CLIENT_SECRET`, `MS365_MCP_TENANT_ID` and `MS365_MCP_CLOUD_TYPE`. `MS365_MCP_AUTH_CACHE_COMMAND`, which names a program to run, is not one of them. Pill also starts the server with a cleared environment in a working folder of its own.
- **`GHSA-42wc-j69p-jppq`** (a value given for one part of a Graph address reaching another). `dist/lib/attachment-tickets.js` and `dist/graph-tools.js` refuse `.` and `..` segments, backslashes, fragments, `//` and values that add path segments.

## Network

Microsoft's hosts alone:

| Host | For |
|---|---|
| `login.microsoftonline.com` | Sign-in and token renewal |
| `graph.microsoft.com` | Every tool |
| `*.sharepoint.com`, `*.svc.ms`, `*.1drv.com`, `*.livefilestore.com`, `*.microsoftpersonalcontent.com` | File contents: Graph answers a download with a redirect to one of these, the last for a personal OneDrive |

- No analytics, crash reporting or update check. `dist` holds no such library and names no other host that it calls.
- A sign-in was started through a logging proxy, once per account type: `login.microsoftonline.com` was the only host reached.
- Microsoft's sign-in library adds its name and version to its requests to Microsoft.
- The China and US Government clouds need another sign-in host (`MS365_MCP_CLOUD_TYPE`), which this manifest does not set.

## Sign-in

`--login` prints Microsoft's page and a one-time code. Pill shows both, and the person signs in on Microsoft's own page. No password or secret is typed into Pill.

- **Personal** signs in at the `consumers` tenant (`MS365_MCP_TENANT_ID=consumers`). The server's default, `common`, hands personal accounts refresh tokens that Microsoft has rejected since June 2026 (`dist/auth.js` says so itself), so a personal sign-in made there stops working once its first access token runs out.
- **Work or school** signs in at `organizations` unless it is given a tenant, so only a work or school account can. Left blank, the server itself would take `common`; Pill fills in `organizations` instead. It also sets `MS365_MCP_ORG_MODE=true`, which adds the Teams, SharePoint, meeting and directory tools and asks for their permissions.
- The built-in sign-in uses the server's own public Entra app, `084a3e9f-a9f4-43f7-89f9-d229cf97853e`, registered by Softeria. It has no secret. A work account can use its own app instead: its application ID, and its tenant's ID or domain (which a single-tenant app needs).
- **Many organizations need an admin's approval.** Organization mode asks for permissions such as `Group.ReadWrite.All`, `Directory.Read.All` and `Sites.ReadWrite.All`, which Entra lets only an admin approve in most tenants.
- One sign-in serves both levels, so it asks for the permissions Standard needs even where a project is given Read-only. The level is held by Pill and by the server's switch, not by the token.

### The check

`verify-login` reads the person's name from Graph (`GET /me`). Signed out, it answers

```json
{"success":false,"message":"Login failed: No valid token found"}
```

as an ordinary answer, not an MCP error. So `test_json_match: { "success": true }` decides, and a signed-out profile never shows as connected. The command-line `--verify-login` is not used: it exits 0 either way.

### Signing out, and switching accounts

The server keeps the account in memory and writes it back to the token file when it renews it, so a session left running could undo a sign-out. Pill ends every session of the profile on its machine, at both levels, before `--login` or `--logout` runs and again once it ends, and starts none while `--logout` runs. A `verify-login` check runs a server of its own, which could do the same: one under way is stopped before `--logout`, and before a profile is removed.

`--login` adds an account and removes none. To switch, sign out first.

## Where a profile's files go

| Variable | File, in the profile's folder |
|---|---|
| `MS365_MCP_TOKEN_CACHE_PATH` | `ms365/token-cache.json` (encrypted, `0600`) |
| (beside it) | `ms365/.cache-key` (`0600`) |
| `MS365_MCP_SELECTED_ACCOUNT_PATH` | `ms365/selected-account.json` (encrypted, `0600`) |
| `MS365_MCP_LOG_DIR` | `ms365/logs/` (`0600` files) |

- **`MS365_MCP_USE_KEYTAR=false`** keeps the sign-in off the macOS Keychain, Windows Credential Manager and the Linux Secret Service. Those entries have one fixed name, so two profiles would share one sign-in.
- The key sits beside the file it opens. It guards against a glance, not against someone who can already read the profile's folder.
- On Windows the file modes do not apply: the folder's own permissions protect it. The variables and paths are the same on all three systems. This was checked on Linux alone.
- After each run (starting, listing tools, checking the sign-in, starting a sign-in, `--logout`, `--list-permissions`), the home, working and temporary folders were empty.
- The logs stay on the machine. They describe what a call was given by its kind and size rather than writing it out, and addresses are redacted. `audit.log` keeps one line per tool call (its name, the Graph address, how it ended) and is not capped in size; the other two are.

## Levels

Read-only is held twice:

1. The server itself is started with `--read-only`, so a write tool is never there to call. Each level has its own process.
2. Pill checks each call against the server's `readOnlyHint` and refuses any other tool.

Neither relies on the other. At Read-only every tool listed carried `readOnlyHint: true`.

### Tools no agent is given

`--enabled-tools` leaves out ten, at both levels:

- `login`, `logout`, `select-account`, `remove-account`: the sign-in is its owner's.
- `download-bytes-to-file`, `upload-attachment-from-file`: they write and read files on the machine. The first is offered even with `--read-only`, so the level alone would not remove it.
- `create-subscription`, `update-subscription`, `reauthorize-subscription`: they have Microsoft send notices of new mail or changed files to any web address, and keep it going. Agents can still list, read and delete subscriptions.
- `graph-batch`: it carries any request to Graph, a new subscription included, so leaving out the three above would not be enough. `read-mail-text` batches its own reads and still works.

None was listed in any mode, and calling each by name was refused.

### What was listed

Bytes are the tools as Pill keeps them. It keeps 1,048,576 for one server and refuses a call to a tool past that.

| Account | Level | Tools | Definitions in full | As pinned |
|---|---|---|---|---|
| Personal | Read-only | 80 | 230,970 | 230,970 |
| Personal | Standard | 194 | 1,019,948 | 471,279 |
| Work or school | Read-only | 193 | 555,739 | 544,760 |
| Work or school | Standard | 383 | **2,121,106** | 941,324 |

**`MS365_MCP_TOOL_DEFINITION_BUDGET=2048`** is why the last column fits. It shortens the description of a request body, never the list of tools or what a call may send. Upstream's suggested `4096` still came to 1,075,278 for a work account at Standard. Lower values save little (877,732 at the very least) and hide the field names of many more write tools: 31 of 149 at `2048`, 130 at `1024`.

**Keep one account in a profile.** With two signed in, the server adds an `account` input to 380 tools, each naming every address. A work account at Standard then came to 1,030,278 with two 41-character addresses. That leaves 18,298 bytes, about 48 a tool, so two addresses averaging some 65 characters are already past the limit; four of 41 were, at 1,058,773. The last tools are then refused, never let through unchecked.

## What to know at Standard

- Mail and invitations wait for the member's yes in Inbox where the hub offers that (`outward_email_cal_drafts`), and are then built by the hub from what was approved. `send-mail`, `send-shared-mailbox-mail` and the three `create-…-event` tools (with attendees) take an approved draft. Replies, forwards, sending a saved draft, and any change, cancellation or answer to an event are refused: an Inbox draft does not show which message or event it is. An event with no attendees is made at once.
- An email carries files of under 3 MB each and 4 MB in all, the limits Graph puts on `sendMail`, and always keeps a copy in Sent.
- The server sends a message again only after a `429`. It says a timeout or a lost connection as an error with no `_meta.http_status`, so only a `4xx` there is taken as not sent.
- That holds by tool name, so a new version's tools are read again before the pin moves: `crates/hub/tests/fixtures/ms365-tools-0.207.2.txt` lists all 383 by their Graph address.
- The server's schema takes a body's `contentType` as `text` or `html` in lowercase alone. Given `Text`, it wraps the whole body in another and Graph refuses it.
- Teams messages go out as the person at once.
- `delete-mail-message` moves mail to Deleted Items. `delete-mail-message-skip-deleted-items` does not.
- `create-drive-item-share-link` can make a link that anyone may open.
- `create-mail-rule` can make a rule that forwards mail to an outside address for as long as it stands.

The agent notes say to ask first for each.

## Triggers

Read from the pinned package, `@softeria/ms-365-mcp-server` 0.207.2 (`dist/endpoints.json`, `dist/generated/client.js`, `dist/graph-tools.js`, `dist/graph-client.js`), 2026-12-26. Not yet run against a live account.

| Trigger | Tool | Every | Reads |
|---|---|---|---|
| `mail.received` | `list-mail-folder-messages` `{mailFolderId, top: 50, filter, orderby, select}` | 60 s | `value`, newest first, each with its `id`; goes on from the newest `receivedDateTime` |

- **It only reads.** It is a `GET`, and the server marks those `readOnlyHint: true`. It is there at Read-only and at Standard.
- **The answer** is Microsoft Graph's own body (`{"value": [...]}`) as JSON text, less most `@odata.` keys. A failure comes back `isError: true`.
- **One folder, always named.** `select` keeps a message to its headers and preview: no body, no attachment. Nothing is marked as read.
- **Only what came since.** `filter` is `receivedDateTime ge` the newest one seen, and is left out until there is one. Without it, archiving or deleting one of the 50 newest would bring an older message into the page, and it would read as new. `ge` reads the newest one again, which its `id` tells apart.
- **What that misses.** A message moved into the folder that was received before the newest one seen there, and all but the newest 50 of more than 50 between two polls.
- **Left out: Teams chats and channels.** Microsoft lets an app poll them once a day ("If your app polls to see whether a resource has changed, you can only do that once per day"), and counts faster polling as a violation of the Microsoft APIs Terms of Use, for which it may throttle, suspend or end an app's use (https://learn.microsoft.com/en-us/graph/api/resources/teams-api-overview#polling-requirements, read 2026-12-26). What it offers instead is change notifications, which are webhooks, and Pill takes none.
- **Left out: calendar changes.** `get-calendar-view` needs a start and an end, which a trigger cannot move along.

## Windows (2027-01-02)

A thread's session with this server is held in an AppContainer on Windows for as long as it lasts, a local thread's too, and reaches only the hosts its manifest lets it, through Pill's own broker. **That takes the one-time administrator setup** (`pill-node setup-windows-confinement`, [the integration guide](../../../docs/plugins/integration.md#install)): without it every session is refused, with the command to run, and nothing is started. Setup's own check is not held, so it can pass on a machine where sessions still need that.

Checked held that way on Windows 11 Pro 26H2 as a standard user, with Node.js 26.15.1 and the pinned version, installed by the node's own npm path and given a synthetic sign-in: `tools/list` returned 194 tools in 12.0 s, and `verify-login` answered that there is no token. When the session closed, nothing of it was left: no process, no access to the install, no profile or run folder. No real sign-in was made there.
