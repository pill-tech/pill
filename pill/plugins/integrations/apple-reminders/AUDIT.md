# Audit: Apple Reminders (`dev.pill.apple-reminders`)

Audited 2026-12-18. Moved to v0.4.2 on 2026-12-31: see "v0.4.0 to v0.4.2".

## Upstream and provenance

| | |
|---|---|
| Program | `remindctl` (Swift, Apple's public EventKit framework) |
| Repository | https://github.com/openclaw/remindctl |
| Pinned release | `v0.4.2`, published 2026-12-22, tag commit `67666ddfbc9b2e12b3417fc224d23e0ebd14fcaf` |
| License | `MIT` (`LICENSE`) |
| Install | `github_release`, macOS only. `remindctl-macos.zip` is one universal build (arm64 + x86_64) holding the single `remindctl` binary, so both Mac platforms pin the same file. |

| Platform | Asset | SHA-256 |
|---|---|---|
| `darwin_arm64` | `remindctl-macos.zip` | `e8cd200f00670b01aaa72ae63018a4c7bffdd27eb884ee50e418bd3b128b331e` |
| `darwin_x86_64` | `remindctl-macos.zip` (same universal file) | `e8cd200f00670b01aaa72ae63018a4c7bffdd27eb884ee50e418bd3b128b331e` |

The sum matches GitHub's published asset digest, the release's own `checksums.txt` and a fresh download. The release also publishes `SIGNING-MANIFEST.json` and `ASSET-INVENTORY.json`. Upstream's CI builds both architectures with a macOS 14 deployment target and runs the universal binary natively and under Rosetta.

## Placement: macOS node only

- `execution_locality: macos_node_only`, `os_support: ["macos"]`, `per_machine: true`: EventKit reads the reminders of the Mac it runs on. Threads elsewhere reach it through the hub.
- `auth.flow: local_permission`. macOS keeps Reminders access under its own Privacy & Security pane. `permissions.os_permissions` and `auth.os_permissions` both declare `reminders`, the pane EventKit's access is kept under, so the setup sheet's row, its button and the setup steps all name the Reminders pane. On a Mac the node reads EventKit's Reminders status before the test and words a refusal as Pill Node and System Settings › Privacy & Security › Reminders, never remindctl's own `remindctl authorize` advice. `test_args` is `list --json`, a read that read-only already allows. The setup sheet's **Allow access** has Pill Node raise the macOS Reminders prompt before this test runs, so the test itself does not (with a hub from before that, the test still does, on first run). It exits 1 when access is denied (EventKit's `requestAccess` fails with `accessDenied`), so setup can't pass without access. `status --json` was not used: it prints the permission state and exits 0 whatever it is.
- `multi_profile: false`: one Reminders database per macOS user.

## v0.4.0 to v0.4.2 (2026-12-31)

Read as a source diff between the two tags. remindctl runs on a Mac alone, so the new binary was downloaded, hashed and unpacked here but not run.

- **An empty list name or ID is refused** (v0.4.1). Before, `--list ""` fell back to the default list, or matched reminders it should not. An empty title is refused too, and a wrong edit is said before anything is read (v0.4.2). Both triggers pass `--list` only where a list is given, and its pattern takes no blank one.
- **The full-access prompt has its words** (v0.4.2): the binary's `Info.plist` holds `NSRemindersFullAccessUsageDescription`, which macOS 14 and later ask for, in place of `NSRemindersUsageDescription`. Pill Node still raises the prompt itself, before the test.
- **The same commands and flags.** `list` still changes lists through `--create`, `--delete`/`-d` and `--rename`/`-r` alone, so the read-only rules hold as they are.
- **The same output**: the fields the triggers read (`Models.swift`) and the words of a refusal (`Errors.swift`) did not change.
- **Not checked:** the first prompt on a Mac that never had one, which upstream did not test either.

## Runtime review

- **Network.** None of its own: EventKit syncs through iCloud. Address-only location triggers (`add --location`) geocode through Apple's CoreLocation. `permissions.network` is empty.
- **Telemetry and updates.** None found.
- **Files.** None written. `export` prints JSON or CSV to the caller.
- **Limits.** Upstream sticks to public EventKit, so sections, tags, smart lists, attachments and the "Urgent" flag are out of reach (said in `tips`).

## Triggers

Two polls every 60 s of the Mac's own reminders, both on the read-only list. No webhook and no network.

| Trigger | Command | Known by |
|---|---|---|
| `reminders.changed` | `remindctl show open --list {param:list} --json` | `id`; watches `title`, `notes`, `dueDate`, `priority`, `listName` |
| `reminders.overdue` | `remindctl show overdue --list {param:list} --json` | `id+dueDate` |

- **Fields** are `ReminderItem` (`Sources/RemindCore/Models.swift`), printed as an array, `[]` when there is none, with dates in ISO 8601; a field with no value is left out.
- **`show open`, not `all`.** `all` lists every reminder ever completed too, and a trigger watches at most 1,000 things: past that the poll fails. So one completed goes off the list (`removed`), as one deleted does.
- **Overdue** means due before today began (`ReminderFilter.swift`), so it is passed on at midnight after the day it was due, never at its hour. A poll reads 256 items, and remindctl prints them unsorted: past 256 overdue, which are read is arbitrary.
- **A removal has only `previous`**: `current` and `snapshot` are null, so a filter on either never passes one on. `previous.title` and `previous.listName` may be filtered on for that.
- **Changing the Mac's time zone sets them off again** (from source, not run). Due dates print in UTC, so an all-day one moves with the zone: it is a change to `reminders.changed`, and new to `reminders.overdue`.
- `show open` is the filter. `open`, which opens Reminders.app, stays blocked.

## Access levels

`capability_tiers: ["read_only", "standard"]`, enforced by `runtime.tier_subcommands`:

- **Read-only** may run only `show`, the filter shortcuts `today`, `tomorrow`, `week`, `overdue`, `upcoming`, `completed` and `all`, plus `list`, `search`, `info`, `status`, `doctor`, `export` and `link`. `list` also creates, renames and deletes lists through flags, so `--create`, `--delete`/`-d` and `--rename`/`-r` are refused under `list` at this level (`blocked_flags` with `tier: read_only`).
- **Standard** adds `add`, `edit`, `complete` and `delete`, and list management. `delete` and `list --delete` ask for confirmation, which can't be answered without a terminal, so they need `--force`. The agent notes say to confirm with the member first.

## Blocked (`blocked_subcommands`)

- `authorize`: macOS asks on first use. A prompt from a background run would land on the wrong app.
- `open`: opens Reminders.app on the Mac. The "open reminders" filter is still reachable as `show open`.
- `completion`: shell setup, of no use here.
