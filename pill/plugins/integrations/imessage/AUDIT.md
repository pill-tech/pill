# Audit: iMessage (`dev.pill.imessage`)

Audited 2026-12-13. Moved to v0.22.3 on 2026-12-31: see "v0.22.0 to v0.22.3".

## Upstream and provenance

| | |
|---|---|
| Program | imsg (Swift) |
| Repository | https://github.com/openclaw/imsg |
| Pinned release | `v0.22.3`, published 2026-12-23, tag commit `44083727c6179bd30695b5180ea09c42aec21117` |
| License | `MIT` (`LICENSE`) |
| Install | `github_release`, macOS only. `imsg-macos.zip` is one universal build (x86_64 + arm64), so both Mac platforms pin the same file. The zip root holds `imsg`, `imsg-bridge-helper.dylib` (the SIP-off injection helper, never loaded here) and two resource bundles. |

| Platform | Asset | SHA-256 |
|---|---|---|
| `darwin_arm64` | `imsg-macos.zip` | `cf86f2f56e1c5a16579718ae56d9b5837c801ea1ee6bb149557705dfdddb2af1` |
| `darwin_x86_64` | `imsg-macos.zip` (same universal file) | `cf86f2f56e1c5a16579718ae56d9b5837c801ea1ee6bb149557705dfdddb2af1` |

The sum matches GitHub's published digest and the release's `SHA256SUMS`, and was checked against a fresh download in the sandbox verification job. The Linux asset (`imsg-linux-x86_64.tar.gz`) is a read-only preview over a copied `chat.db`, so it is not offered.

## Placement: macOS node only, SIP on

- `execution_locality: macos_node_only`, `os_support: ["macos"]`. It runs on the Mac where Messages is signed in; threads elsewhere reach it through the hub.
- **SIP-on standard mode only.** Reading `chat.db` needs Full Disk Access. Sending goes through Messages.app's AppleScript surface and needs Automation (Messages). Everything that needs System Integrity Protection off goes through `imsg launch`, which injects `imsg-bridge-helper.dylib` into Messages. That command and every one that needs it are in `blocked_subcommands`:
  `launch`, `read`, `typing`, `send-rich`, `send-multipart`, `send-attachment`, `send-sticker`, `send-balloon`, `poll`, `tapback`, `edit`, `unsend`, `delete-message`, `notify-anyways`, `chat-create`, `chat-name`, `chat-photo`, `chat-add-member`, `chat-remove-member`, `chat-leave`, `chat-delete`, `chat-mark`, `name-photo`, `icloud`. The list comes from `CommandRouter.swift` and `docs/advanced-imcore.md` at the tag.
  - `account`, `whois` and `nickname` need SIP off unless given `--local`. A flag can't be allowed while the word is blocked, so they are blocked whole.
  - `rpc` (JSON-RPC over stdio, which reaches the same methods) is blocked too.
  - `watch --bb-events` needs the injected helper. It can't run without `launch`, and `runtime.blocked_flags` now refuses `--bb-events` under `watch` (see "Blocked flags" below).
  - `react` is blocked too, although it runs with SIP on. Upstream (`ReactCommand.swift`) drives the Messages window through System Events. That needs **Accessibility**, which this manifest does not ask for, and it "cannot reliably select a specific message", so a retry may toggle a reaction. It can come back with `accessibility` declared and a reliable target.
  - Still allowed with SIP on: `chats`, `group` (read-only participants), `history`, `search`, `watch`, `send` (text and `--file`), `status`, `stats`, `scheduled`, `chat-background`, `database-check`, `completions`.
- `launch --install-agent` would install a LaunchAgent; it is covered by blocking `launch`.

## v0.22.0 to v0.22.3 (2026-12-31)

Read as a source diff between the two tags. imsg runs on a Mac alone, so the new binary was downloaded, hashed and unpacked here but not run.

- **Fixed upstream.** `history` and `watch` showed everyone's messages where `--participants` was empty or had no value (v0.22.3). Contact names are looked up once for a page, so long chat lists answer much sooner (v0.22.2).
- **Empty values are refused** before a command runs (`Sources/imsg/CommandProgram.swift`). Nothing Pill runs passes one: `test_args` (`chats --limit 1 --json`), the trigger (`watch --json`) and the examples each give every option a value. The agent notes say to leave an option out instead.
- **The same commands.** `CommandRouter.swift` lists the same ones at both tags, so `blocked_subcommands` and the read-only list still name every one. No option was added.
- **The same output.** The JSON of `chats`, `history`, `search` and `watch` is unchanged, the trigger's `guid` and `type` included.
- **The same permissions**: Full Disk Access and Automation. The words of a refused database changed; what the node reads of them (`authorization denied`, `Full Disk Access`) is still there.
- The macOS 26 fixes of v0.22.1 (leaving a group, Name & Photo) are to commands blocked here.

## Runtime review

- **Telemetry and updates.** None found.
- **Network.** imsg itself opens no connections; Messages.app does the networking. `permissions.network` is empty.
- **Files.** It reads `~/Library/Messages` (`chat.db` and attachments), declared in `permissions.files`.
- **Profiles.** One Apple ID per macOS user, so `multi_profile: false`. Per-machine profiles (one per Mac) follow Pill's rule for local tools.

## Access levels

Pill's access-level rule: read-only never sends; Standard sends "as you, after you approve each send"; Admin sends without asking each time.

**Read-only is enforced (2026-12-24).** `runtime.tier_subcommands.read_only` lists what a Read-only call may run, and the hub refuses the rest before any Mac is asked. Before this the level was advice: a profile kept at Read-only could run `send`, and a Read-only grant on a Standard or Admin profile ran nothing at all. The list is matched word for word from the call's first word, so flags go after the subcommand.

11 commands: `chats`, `group`, `history`, `search`, `watch`, `status`, `stats`, `scheduled list`, `chat-background status`, `database-check`, `completions`.

These are every command left unblocked but `send`, read from the source at the tag (`Sources/imsg/Commands`). They open `chat.db` read-only (`MessageStore.swift`, `DatabaseReadiness.swift`) and send nothing. Two flags do a little more:

- `--convert-attachments` (`history`, `watch`) runs the Mac's own `ffmpeg`, where there is one, and keeps the converted copy in the user's cache folder. It changes no message, so it stays.
- `--db` opens another Messages database, read-only.

Standard's approval before each send is still what agents are told (`tips`, `agent_hints.safety_notes`), not something the runner holds.

## Trigger

`stream` `messages.new`: `imsg watch --json` watches the local Messages database (filesystem events) and prints one JSON object per message: `id` (rowid), `guid`, `chat_id`, `chat_guid`, `sender`, `is_from_me`, `text`, `created_at`, and `type` (`edited` / `unsent`) for changes (`docs/json.md`). It is local and outbound only; nothing listens on the network. `dedupe_key` is `guid`.

An edit or unsend arrives with `type` `edited` / `unsent` and **the same `guid`** as the original message (upstream `docs/json.md`), so deduping on `guid` passes on only the first version of a message. Edits and unsends are dropped. This is said in the trigger's `description` and `event_schema`. Passing them on needs a key that includes the edit time (`edited_at`): a `guid` + `type` key would still drop a second edit, and `watch --since-rowid` misses them because edits reuse an older rowid (upstream `docs/json.md`). Recorded as a follow-up.

## Blocked flags (`runtime.blocked_flags`)

The runner refuses these flags when a caller passes them, before anything starts: a one-letter flag inside any short-flag cluster (case-sensitive), a longer flag by its exact name before `=` in any ASCII case, and a scoped flag wherever its subcommand runs, also behind leading flags and after `--`. Pinned `runtime.args` and the runner's profile flag are never refused. A CLI's own aliases, abbreviated long flags, camelCase spellings and `@file` response files are matched only where they are listed here by name. `test_args`, `login_args` and triggers pass (`crates/plugin/tests/builtin_blocked_flags.rs`).

- `--bb-events` under `watch`
