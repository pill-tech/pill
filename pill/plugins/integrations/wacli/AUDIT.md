# Audit: WhatsApp (`dev.pill.wacli`)

Audited 2026-12-13. Background sync, the `messages.new` trigger and phone/LID merging reviewed 2026-12-18 against v0.28.0. Moved to v0.31.0 on 2026-12-31: see "v0.28.0 to v0.31.0".

**Id.** `dev.pill.wacli`, not `dev.pill.whatsapp`: that id belongs to the WhatsApp assistant channel (`plugins/whatsapp`), and plugin rows are keyed by id alone. This integration is the member's own WhatsApp account, distinct from the assistant channel. The folder is `plugins/integrations/wacli/`, so every built-in keeps `id = dev.pill.<folder>`.

## Upstream and provenance

| | |
|---|---|
| Program | wacli (Go, built on whatsmeow) |
| Repository | https://github.com/openclaw/wacli |
| Pinned release | `v0.31.0`, published 2026-12-24, tag commit `4172f544a0fc2e9308c18b1bf44a4c82eb370be8` |
| License | `MIT` (`LICENSE`) |
| Install | `github_release`. Each tarball holds `wacli`, `LICENSE` and `README.md` at its root. The release also ships `checksums.txt` and a `SIGNING-MANIFEST.json`. |

| Platform | Asset | SHA-256 |
|---|---|---|
| `darwin_arm64` | `wacli_0.31.0_darwin_arm64.tar.gz` | `94210577de74639d34f463d84adc44b07d9b75c46043a981efbe70d2a39a275e` |
| `darwin_x86_64` | `wacli_0.31.0_darwin_amd64.tar.gz` | `8f721f86a4b2425ac6636539a8c7b805c8436b59d73ef69dc2f29e344763610c` |
| `linux_x86_64` | `wacli_0.31.0_linux_amd64.tar.gz` | `fc6cda6e09caa11512effd121388ea5395c5d54a748c0798a4dbe4704a83260d` |
| `linux_arm64` | `wacli_0.31.0_linux_arm64.tar.gz` | `0ab1108db10bb32c0e4e2d92766e4914b99958c634c2baa0276531f1aad4ec23` |

The sums match GitHub's published asset digests and were checked against fresh downloads in a clean cloud sandbox.

## Runtime review

- **Telemetry and updates.** None found: no self-update, update check or telemetry code.
- **Network.** WhatsApp only: the `web.whatsapp.com` websocket and `*.whatsapp.net` media hosts. Sending text with a link fetches that link for a preview unless `--no-preview` is passed. The agent notes say to pass it.
- **Listeners.** None inbound. `sync --follow` opens a local unix socket in the profile's store folder so later `send` calls go through the running session. It is not HTTP.
- **`sync --webhook`.** It POSTs synced messages out to a URL (`--webhook`, `--webhook-secret`, `--webhook-secret-file`, `--webhook-allow-private`, `--webhook-events`). It is an outbound push, not an inbound listener, but it would send the member's messages elsewhere. Listing it in `blocked_subcommands` does not work, because those entries are subcommand words. The schema (`^[^\s-]\S*$`) and Pill's manifest check refuse a `-` token, and flags are skipped when matching. `blocked_subcommands` could not block it without blocking `sync`, which would stop the local store from ever updating. It is now closed by `runtime.blocked_flags` (all five flags, scoped to `sync`; see "Blocked flags" below), and still named in `agent_hints.safety_notes`.
- **Profiles.** `config_dir_flag` `--store <folder>`: each profile is its own linked device with its own session and SQLite store. `--store` and `--account` can't be combined, so Pill never uses wacli's `--account`.
- **wacli's own account registry is blocked.** `wacli accounts add|list|show|use|remove` keeps a `config.yaml` and new linked-device stores under the member's HOME (`~/.local/state/wacli/config.yaml` on Linux), outside any profile. `list` and `show` would also reveal the member's own stores. `blocked_subcommands: [["accounts"]]`.
- **Sign-in.** `wacli auth --qr-format text` prints the raw QR payload to stdout for Pill's QR sheet. `wacli auth --phone <number>` pairs with a code instead; on a phone the setup sheet offers the code first. `wacli --json auth status` is the test call.

## v0.28.0 to v0.31.0 (2026-12-31)

Read as a source diff between the two tags (`cmd/wacli`, `internal`, `go.mod`), and run on the pinned linux_amd64 binary in a clean cloud sandbox.

**Fixed upstream.** Go 1.27.5 (four security fixes, v0.29.0). An empty `--jid` made `chats cleanup --confirm` delete every eligible chat, and an empty `--store` or `--account` reached the default archive (v0.30.2). Control characters in text output are shown as codes, and a Windows store is kept to its own account (v0.31.0).

| New | What it does | Here |
|---|---|---|
| `sync --webhook-secret-file <path>` | Reads the webhook's signing secret from a file | Blocked, with the other webhook flags |
| `messages pin` (`--for 24h\|7d\|30d`, `--unpin`) | Pins a message for everyone in the chat | Standard only; the notes say to confirm it. Handed to the running sync |
| `messages delete\|revoke`, `--sender` | A group admin may now take down another member's message | Standard only; the notes say so |
| `messages delete --for-me` | May be handed to the running sync | The node still pauses the sync: with `--delete-media` it needs the store's lock |
| `send text --reply-to-chat <group>` | Answers a group message privately, to its author | Standard only; the notes say whom to show the member |
| `messages forward --caption` | Replaces or removes a forwarded file's caption | Standard only |
| `messages show` | Adds who received and read a message, buttons and a location's coordinates | A read |

- **Read-only still holds.** Every new command that writes calls `requireWritable`. `WACLI_READONLY=1` refused `messages pin`, `delete`, `revoke` and `send text --reply-to-chat`, and `--read-only=false` did not undo it.
- **Empty values are refused** before a command runs (`cmd/wacli/arguments.go`). Nothing Pill runs passes one: not the sign-in, the test, the background sync or the trigger.
- **What the node reads is unchanged**: `auth status`, the QR on stdout, `messages list`, its paging and cursor refusal, `contacts resolve`, `SESSION_REVOKED`, and the words of a signed-out sync. Message records only gained fields.
- **`auth logout` of a revoked session** now clears it on this machine without connecting.
- **Scheduled messages.** One somebody else scheduled is stored when WhatsApp releases it, at the time it was set for, so `messages.new` passes it on then.
- **The background sync** is started again from the new program when an install turns to it, which upstream asks for after this update.
- **Back up the archive first.** Upstream says to, before this upgrade (`CHANGELOG.md`, v0.30.1): a full replay an older version had already queued can still run after the upgrade, and can discard saved app state if its verification fails. The copy is of the profile's whole store folder, with the sync stopped, and is as secret as the store: `session.db` is the linked device's sign-in.
- **Going back is untested.** v0.31.0 moves the store's schema on (migrations 47 to 52, `internal/store/migrations.go`), and v0.28.0 has not been run on a store it has opened.
- **Hosts.** No new one in the source.
- **Not checked:** a linked account. The recovery of a "Keep chats archived" setting (v0.30.1) and the look of a private reply are untested upstream against live WhatsApp too.

## Access levels: no Admin

Read-only and Standard only, by design: WhatsApp has no level where agents are told they may send without asking, to keep the member's number safe from bans. Standard sends and replies as you, and agents are told to ask before each send (Pill does not hold it), human-paced, one message at a time.

The read-only note names what a read-only grant must not run: `send`, `presence` (typing indicators and online-state), `poll` (voting), `messages delete|revoke|edit|forward|pin|purge`, `groups`, `channels`, `chats archive|pin|mute|cleanup`, `profile`, `contacts save`, `store cleanup` and `auth logout`.

**Read-only is enforced by wacli's own switch** (`runtime.tier_runtime.read_only.env`: `WACLI_READONLY=1`). At v0.31.0, as at v0.28.0, `cmd/wacli/root.go` `isReadOnly()` reads the `--read-only` flag and falls back to `WACLI_READONLY` (`1`, `true`, `yes`, `on`). So a caller's `--read-only=false` leaves the variable in force, and no word of a caller's can unset it. In that mode, `internal/app/app.go` opens the index read-only and refuses any command that would open the session store ("read-only mode: command would open the WhatsApp session store") or connect to WhatsApp ("read-only mode: command would connect to WhatsApp"). So read-only never writes to WhatsApp and never opens a WhatsApp session. One exception reaches WhatsApp's servers: `media download --output P` fetches a message's media bytes from WhatsApp's media hosts and replaces the file at P (`cmd/wacli/media_download.go`, `internal/wa/media.go`). It writes nothing to WhatsApp.

**Read-only stays strictly read-only, sync included.** `WACLI_READONLY=1` also refuses `sync` and `history` (`requireWritable` in `cmd/wacli/sync.go` and `cmd/wacli/history.go`). The hub sets it on every agent call at read-only, and at the lowest level when the caller's level is unknown. It is never set on the owner's own sign-in or test (`auth`, `auth status`), nor on the background sync below, which is the hosting machine's own and never an agent's call.

## Background sync

Once a profile is linked (its store holds `session.db`), the machine that keeps it runs `wacli --store <profile folder> sync --follow --presence-mode quiet` for it, so every level reads a store that is current:

- **Outbound only.** It holds WhatsApp's own websocket and the local unix socket `sync --follow` opens in the store folder for sends. It never passes `--webhook` or any other flag, and listens on no port.
- **Quiet.** `--presence-mode quiet` (`internal/app/sync.go:41-56`) never marks the account online, so the member's phone keeps its notifications.
- **Supervised.** It is restarted after a backoff (2 s, doubling, at most 5 minutes) and stops retrying after five failures within five minutes until the profile is next used. When it says the device is signed out (`not authenticated`, `logged out`), it stops until the owner's sign-in check passes again.
- **Out of the way.** wacli holds one lock per store. Sends, presence, polls, `profile picture-info`, media downloads, edits, message pins, chat archive/pin/mute, contact saves and checks, and group admin steps are handed to the running sync over its socket (`cmd/wacli/send_ipc.go`). Lock-free reads need nothing, `sync health` (which asks the running sync), `history coverage|fill` and `groups list` included. A writable call that takes the lock itself pauses the sync while it runs: `auth` (a sign-in on a linked store syncs as it starts), `sync`, `history backfill`, `store cleanup`, `chats cleanup`, `media retry|backfill`, `channels`, group changes, `contacts refresh|alias|tags`, `contacts import-system` (unless `--dry-run`), `messages delete|revoke|forward|purge`, `profile set-picture|remove-picture|set-about|set-name|get-about|business` (`cmd/wacli/profile.go`) and `doctor --connect`. Since v0.30.0 a running sync takes some of these over too (`messages delete|revoke` of a stored message, `groups info`), but not every one, so the node pauses it for all of them as before. `auth logout`, and the owner's own sign-in and sign-out, stop it until the owner's sign-in check passes again; a store WhatsApp revoked (`SESSION_REVOKED`) never starts it.
- **Remembered.** What it runs is kept (`0600`, no secret in it) so it starts again when the machine restarts. It never names a webhook: the exact words about to run are checked before each start. Removing the profile stops it, forgets it, and holds it back until the profile is linked and checked again.

Read-only grants still cannot sync, send or write: the sync is the hosting machine's upkeep of its own linked device, and it is what makes `sync` and `history` unnecessary at read-only. Each start runs wacli's own LID-to-phone migration (`internal/app/app.go:275`, `internal/app/lid_migration.go`), which also keeps the store's phone/LID halves together (below).

## Caller arguments re-pointing a profile (closed by `runtime.blocked_flags`)

The runner passes the profile's `--store <folder>` first, then the call's own arguments. Before `runtime.blocked_flags`, only `blocked_subcommands` were checked against them, and wacli takes the **last** `--store` it is given: `wacli --store work … --store personal` used `personal` (reproduced). Profile folders sit at predictable paths, so a caller could act as another profile's linked device, or as the member's own `~/.wacli`. The agent notes say never to pass `--store` or `--account`, and `runtime.blocked_flags` now refuses both from a caller (the runner's own `--store <profile folder>` is never refused). File-path flags (`media download --output`, `send file`): a call from another machine or a sandbox is confined by the hosting node, which refuses any caller word naming a path outside the run's own folder (`escapes`). A run on the hosting machine itself is the member's own and names its own paths.

## Trigger: `messages.new`

wacli v0.31.0 prints no message stream on stdout: `sync --follow` writes to its store, and `--events` prints NDJSON **lifecycle** events (connected, progress, warnings) to stderr only. `messages changes` is content-free, and `messages wait` needs `--chat`.

So `messages.new` is a stream read from the store: while it runs, the background sync above keeps the store current, and the hosting machine reads it every two seconds with the manifest's own words, `wacli --json messages list --asc --limit 200 --after {cursor}`, which takes no lock and works alongside `sync --follow`. While a page says there is more (`data.page.has_more`), it reads on by time: the same words from one second before the newest message read (`--after` is to the second; the overlap is known by id). wacli's own `--cursor` is refused whenever the running sync writes anything ("archive changed since cursor", `internal/store/retrieval.go`), so it is tried only when a full page shares one second, once; refused, the read steps past that second. Nothing listens on the network.

- **Each message once.** Events are keyed by the message id. `{cursor}` is the newest message's time; each read starts ten minutes before it, so a message stored late (sent while a phone was offline, delivered on reconnect) is still passed on once. The first run reads nothing: it sets its cursor ten minutes ahead of that moment, so every later read starts at or after the moment the trigger began, and nothing already in the store is ever passed on as new.
- **Event shape.** `id`, `chat_jid`, `chat_name`, `sender_jid`, `sender_name`, `is_from_me`, `text` (its text, or a media caption), `media_type` and `created_at` (UTC, to the second), oldest first.
- **Pace.** A read every two seconds, each one local, so a message is passed on within a few seconds of the sync storing it. `contacts resolve` runs only for messages not passed on yet. A read that fails waits as any poll does (5 s, then longer).
- **Bounds.** One read is at most 10 pages of 200 messages (2,000), oldest first. A larger backlog (after the machine slept, or a busy group) continues on the next reads, a few seconds apart, from the newest message read; a page that cannot be read ends that read early the same way. Each read starts ten minutes before the newest message read, so it makes progress while fewer than 2,000 messages fall within any ten minutes. More than 200 messages within one second, with wacli's cursor refused, pass on their first 200.

## Phone numbers and LIDs

WhatsApp names some contacts by a LID (`…@lid`) instead of their phone JID (`…@s.whatsapp.net`), so one person's chat can be stored under both. wacli handles this itself (the same at v0.31.0), and the integration relies on it:

- **Reads.** `messages list|search|show|context|export --chat <number or either JID>` read both halves together, using the session's verified phone/LID map (`cmd/wacli/messages_helpers.go:18-46`, `internal/store/messages.go:480-490`). This works at read-only.
- **The store.** Each `sync` start migrates LID-keyed rows to the phone JID wherever the session knows the pair (`internal/app/lid_migration.go`), so the background sync merges halves as soon as WhatsApp reveals a number.
- **Lookups.** `contacts resolve <lid|phone|jid>` maps one to the other offline, alongside a running sync (`cmd/wacli/contacts_resolve.go`).
- **Trigger events.** A chat or sender still under a LID is resolved the same way and named by its phone JID, the LID kept beside it (`chat_lid`, `sender_lid`). One the session cannot match stays as its LID. Every LID of a read is asked for, 64 to a run. Where a run fails and the routine filters on a JID, the read fails with nothing noted and is made again, so no message is left out because a name could not be looked up. A filter for someone the session may not match names both: `in: [phone JID, LID]`.

The agent notes say to pass `--chat` as a number and to use `contacts resolve` rather than reading either half alone.

## Blocked flags (`runtime.blocked_flags`)

The runner refuses these flags when a caller passes them, before anything starts: a one-letter flag inside any short-flag cluster (case-sensitive), a longer flag by its exact name before `=` in any ASCII case, and a scoped flag wherever its subcommand runs, also behind leading flags and after `--`. Pinned `runtime.args` and the runner's profile flag are never refused. A CLI's own aliases, abbreviated long flags, camelCase spellings and `@file` response files are matched only where they are listed here by name. `test_args`, `login_args` and triggers pass (`crates/plugin/tests/builtin_blocked_flags.rs`).

- `--webhook` under `sync`
- `--webhook-secret` under `sync`
- `--webhook-secret-file` under `sync`
- `--webhook-allow-private` under `sync`
- `--webhook-events` under `sync`
- `--store` (global)
- `--account` (global)

The runner's injected `--store <profile folder>` is the profile's own and never refused.
