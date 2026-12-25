# Audit: WhatsApp (`dev.pill.wacli`)

Audited 2026-12-13. Background sync, the `messages.new` trigger and phone/LID merging reviewed 2026-12-18 against the same release.

**Id.** `dev.pill.wacli`, not `dev.pill.whatsapp`: that id belongs to the WhatsApp assistant channel (`plugins/whatsapp`), and plugin rows are keyed by id alone. This integration is the member's own WhatsApp account, distinct from the assistant channel. The folder is `plugins/integrations/wacli/`, so every built-in keeps `id = dev.pill.<folder>`.

## Upstream and provenance

| | |
|---|---|
| Program | wacli (Go, built on whatsmeow) |
| Repository | https://github.com/openclaw/wacli |
| Pinned release | `v0.28.0`, published 2026-12-09, tag commit `60ba4e5dcc70c884b970ff3d0661cfd1553c0163` |
| License | `MIT` (`LICENSE`) |
| Install | `github_release`. Each tarball holds `wacli`, `LICENSE` and `README.md` at its root. The release also ships `checksums.txt` and a `SIGNING-MANIFEST.json`. |

| Platform | Asset | SHA-256 |
|---|---|---|
| `darwin_arm64` | `wacli_0.28.0_darwin_arm64.tar.gz` | `98ecb5ac8dfd7c12cc62d4ced25e15f43feac60df3b4e654646bd23b94eadec3` |
| `darwin_x86_64` | `wacli_0.28.0_darwin_amd64.tar.gz` | `0baa5e997cf5beb301379ec4423eacdfa9a70d383d4bc76ffb06301028cef60a` |
| `linux_x86_64` | `wacli_0.28.0_linux_amd64.tar.gz` | `cda688e7381c047c7cb2d4ad1dcedb8f52c91ad3086ea8a5f3a7a2ba77f01e1d` |
| `linux_arm64` | `wacli_0.28.0_linux_arm64.tar.gz` | `3cd1781b70980b78e0f1086b11fed28db6193311870ccf1118520a6d87ee1521` |

The sums match GitHub's published asset digests and were checked against fresh downloads in a clean cloud sandbox.

## Runtime review

- **Telemetry and updates.** None found: no self-update, update check or telemetry code.
- **Network.** WhatsApp only: the `web.whatsapp.com` websocket and `*.whatsapp.net` media hosts. Sending text with a link fetches that link for a preview unless `--no-preview` is passed. The agent notes say to pass it.
- **Listeners.** None inbound. `sync --follow` opens a local unix socket in the profile's store folder so later `send` calls go through the running session. It is not HTTP.
- **`sync --webhook`.** It POSTs synced messages out to a URL (`--webhook`, `--webhook-secret`, `--webhook-allow-private`, `--webhook-events`). It is an outbound push, not an inbound listener, but it would send the member's messages elsewhere. Listing it in `blocked_subcommands` does not work, because those entries are subcommand words. The schema (`^[^\s-]\S*$`) and Pill's manifest check refuse a `-` token, and flags are skipped when matching. `blocked_subcommands` could not block it without blocking `sync`, which would stop the local store from ever updating. It is now closed by `runtime.blocked_flags` (all four flags, scoped to `sync`; see "Blocked flags" below), and still named in `agent_hints.safety_notes`.
- **Profiles.** `config_dir_flag` `--store <folder>`: each profile is its own linked device with its own session and SQLite store. `--store` and `--account` can't be combined, so Pill never uses wacli's `--account`.
- **wacli's own account registry is blocked.** `wacli accounts add|list|show|use|remove` keeps a `config.yaml` and new linked-device stores under the member's HOME (`~/.local/state/wacli/config.yaml` on Linux), outside any profile. `list` and `show` would also reveal the member's own stores. `blocked_subcommands: [["accounts"]]`.
- **Sign-in.** `wacli auth --qr-format text` prints the raw QR payload to stdout for Pill's QR sheet. `wacli auth --phone <number>` pairs with a code instead; on a phone the setup sheet offers the code first. `wacli --json auth status` is the test call.

## Access levels: no Admin

Read-only and Standard only, by design: WhatsApp has no level that sends without approval, to keep the member's number safe from bans. Standard is "Send and reply as you, after you approve each send", human-paced, one message at a time.

The read-only note names what a read-only grant must not run: `send`, `presence` (typing indicators and online-state), `poll` (voting), `messages delete|revoke|edit|forward|purge`, `groups`, `channels`, `chats archive|pin|mute|cleanup`, `profile`, `contacts save`, `store cleanup` and `auth logout`.

**Read-only is enforced by wacli's own switch** (`runtime.tier_runtime.read_only.env`: `WACLI_READONLY=1`). At v0.28.0, `cmd/wacli/root.go` `isReadOnly()` reads the `--read-only` flag and falls back to `WACLI_READONLY` (`1`, `true`, `yes`, `on`). So a caller's `--read-only=false` leaves the variable in force, and no word of a caller's can unset it. In that mode, `internal/app/app.go` opens the index read-only and refuses any command that would open the session store ("read-only mode: command would open the WhatsApp session store") or connect to WhatsApp ("read-only mode: command would connect to WhatsApp"). So read-only never writes to WhatsApp and never opens a WhatsApp session. One exception reaches WhatsApp's servers: `media download --output P` fetches a message's media bytes from WhatsApp's media hosts and replaces the file at P (`cmd/wacli/media_download.go:95-110`, `internal/wa/media.go:263`). It writes nothing to WhatsApp.

**Read-only stays strictly read-only, sync included.** `WACLI_READONLY=1` also refuses `sync` and `history` (`cmd/wacli/sync.go:36`, `internal/app/app.go:327-328`). The hub sets it on every agent call at read-only, and at the lowest level when the caller's level is unknown. It is never set on the owner's own sign-in or test (`auth`, `auth status`), nor on the background sync below, which is the hosting machine's own and never an agent's call.

## Background sync

Once a profile is linked (its store holds `session.db`), the machine that keeps it runs `wacli --store <profile folder> sync --follow --presence-mode quiet` for it, so every level reads a store that is current:

- **Outbound only.** It holds WhatsApp's own websocket and the local unix socket `sync --follow` opens in the store folder for sends. It never passes `--webhook` or any other flag, and listens on no port.
- **Quiet.** `--presence-mode quiet` (`internal/app/sync.go:41-56`) never marks the account online, so the member's phone keeps its notifications.
- **Supervised.** It is restarted after a backoff (2 s, doubling, at most 5 minutes) and stops retrying after five failures within five minutes until the profile is next used. When it says the device is signed out (`not authenticated`, `logged out`), it stops until the owner's sign-in check passes again.
- **Out of the way.** wacli holds one lock per store. Sends, presence, polls, `profile picture-info`, media downloads, edits, chat archive/pin/mute, contact saves and checks, and group admin steps are handed to the running sync over its socket (`cmd/wacli/send_ipc.go`). Lock-free reads need nothing, `sync health` (which asks the running sync), `history coverage|fill` and `groups list` included. A writable call that takes the lock itself pauses the sync while it runs: `auth` (a sign-in on a linked store syncs as it starts), `sync`, `history backfill`, `store cleanup`, `chats cleanup`, `media retry|backfill`, `channels`, group changes, `contacts refresh|alias|tags`, `contacts import-system` (unless `--dry-run`), `messages delete|revoke|forward|purge`, `profile set-picture|remove-picture|set-about|set-name|get-about|business` (`cmd/wacli/profile.go`) and `doctor --connect`. `auth logout`, and the owner's own sign-in and sign-out, stop it until the owner's sign-in check passes again; a store WhatsApp revoked (`SESSION_REVOKED`) never starts it.
- **Remembered.** What it runs is kept (`0600`, no secret in it) so it starts again when the machine restarts. It never names a webhook: the exact words about to run are checked before each start. Removing the profile stops it, forgets it, and holds it back until the profile is linked and checked again.

Read-only grants still cannot sync, send or write: the sync is the hosting machine's upkeep of its own linked device, and it is what makes `sync` and `history` unnecessary at read-only. Each start runs wacli's own LID-to-phone migration (`internal/app/app.go:275`, `internal/app/lid_migration.go`), which also keeps the store's phone/LID halves together (below).

## Caller arguments re-pointing a profile (closed by `runtime.blocked_flags`)

The runner passes the profile's `--store <folder>` first, then the call's own arguments. Before `runtime.blocked_flags`, only `blocked_subcommands` were checked against them, and wacli takes the **last** `--store` it is given: `wacli --store work … --store personal` used `personal` (reproduced). Profile folders sit at predictable paths, so a caller could act as another profile's linked device, or as the member's own `~/.wacli`. The agent notes say never to pass `--store` or `--account`, and `runtime.blocked_flags` now refuses both from a caller (the runner's own `--store <profile folder>` is never refused). File-path flags (`media download --output`, `send file`): a call from another machine or a sandbox is confined by the hosting node, which refuses any caller word naming a path outside the run's own folder (`escapes`). A run on the hosting machine itself is the member's own and names its own paths.

## Trigger: `messages.new`

wacli v0.28.0 prints no message stream on stdout: `sync --follow` writes to its store, and `--events` prints NDJSON **lifecycle** events (connected, progress, warnings) to stderr only. `messages changes` is content-free, and `messages wait` needs `--chat`.

So `messages.new` is a stream read from the store: while it runs, the background sync above keeps the store current, and the hosting machine reads it every two seconds with the manifest's own words, `wacli --json messages list --asc --limit 200 --after {cursor}`, which takes no lock and works alongside `sync --follow`. While a page says there is more (`data.page.has_more`), it reads on by time: the same words from one second before the newest message read (`--after` is to the second; the overlap is known by id). wacli's own `--cursor` is refused whenever the running sync writes anything ("archive changed since cursor", `internal/store/retrieval.go:242-244`), so it is tried only when a full page shares one second, once; refused, the read steps past that second. Nothing listens on the network.

- **Each message once.** Events are keyed by the message id. `{cursor}` is the newest message's time; each read starts ten minutes before it, so a message stored late (sent while a phone was offline, delivered on reconnect) is still passed on once. The first run reads nothing: it sets its cursor ten minutes ahead of that moment, so every later read starts at or after the moment the trigger began, and nothing already in the store is ever passed on as new.
- **Event shape.** `id`, `chat_jid`, `chat_name`, `sender_jid`, `sender_name`, `is_from_me`, `text` (its text, or a media caption), `media_type` and `created_at` (UTC, to the second), oldest first.
- **Pace.** A read every two seconds, each one local, so a message is passed on within a few seconds of the sync storing it. `contacts resolve` runs only for messages not passed on yet. A read that fails waits as any poll does (5 s, then longer).
- **Bounds.** One read is at most 10 pages of 200 messages (2,000), oldest first. A larger backlog (after the machine slept, or a busy group) continues on the next reads, a few seconds apart, from the newest message read; a page that cannot be read ends that read early the same way. Each read starts ten minutes before the newest message read, so it makes progress while fewer than 2,000 messages fall within any ten minutes. More than 200 messages within one second, with wacli's cursor refused, pass on their first 200.

## Phone numbers and LIDs

WhatsApp names some contacts by a LID (`…@lid`) instead of their phone JID (`…@s.whatsapp.net`), so one person's chat can be stored under both. wacli v0.28.0 handles this itself, and the integration relies on it:

- **Reads.** `messages list|search|show|context|export --chat <number or either JID>` read both halves together, using the session's verified phone/LID map (`cmd/wacli/messages_helpers.go:18-46`, `internal/store/messages.go:480-490`). This works at read-only.
- **The store.** Each `sync` start migrates LID-keyed rows to the phone JID wherever the session knows the pair (`internal/app/lid_migration.go`), so the background sync merges halves as soon as WhatsApp reveals a number.
- **Lookups.** `contacts resolve <lid|phone|jid>` maps one to the other offline, alongside a running sync (`cmd/wacli/contacts_resolve.go`).
- **Trigger events.** A chat or sender still under a LID is resolved the same way and named by its phone JID, the LID kept beside it (`chat_lid`, `sender_lid`). One the session cannot match stays as its LID. Every LID of a read is asked for, 64 to a run. Where a run fails and the routine filters on a JID, the read fails with nothing noted and is made again, so no message is left out because a name could not be looked up. A filter for someone the session may not match names both: `in: [phone JID, LID]`.

The agent notes say to pass `--chat` as a number and to use `contacts resolve` rather than reading either half alone.

## Blocked flags (`runtime.blocked_flags`)

The runner refuses these flags when a caller passes them, before anything starts: a one-letter flag inside any short-flag cluster (case-sensitive), a longer flag by its exact name before `=` in any ASCII case, and a scoped flag wherever its subcommand runs, also behind leading flags and after `--`. Pinned `runtime.args` and the runner's profile flag are never refused. A CLI's own aliases, abbreviated long flags, camelCase spellings and `@file` response files are matched only where they are listed here by name. `test_args`, `login_args` and triggers pass (`crates/plugin/tests/builtin_blocked_flags.rs`).

- `--webhook` under `sync`
- `--webhook-secret` under `sync`
- `--webhook-allow-private` under `sync`
- `--webhook-events` under `sync`
- `--store` (global)
- `--account` (global)

The runner's injected `--store <profile folder>` is the profile's own and never refused.
