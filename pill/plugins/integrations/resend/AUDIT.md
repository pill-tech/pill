# Resend: audit

Audited 2026-12-13. Sums computed in a clean cloud sandbox.

| | |
|---|---|
| Upstream | https://github.com/resend/resend-cli |
| License | `MIT` |
| Program | `resend` (open_source_cli, runtime `cli`) |
| Pin | `github_release` at exactly `v2.31.0`, `no_auto_update: true` |
| Auth | `api_key_guided` |
| Category | `marketing_design` / `email` |

## Provenance

GitHub release `v2.31.0` (published 2026-12-01) of resend/resend-cli.

| File | SHA-256 |
|---|---|
| `resend-darwin-arm64.tar.gz` | `ed89b3ad9543c706efb227892b891169974bd96bc7f51b9c4a28babd933c8382` |
| `resend-darwin-x64.tar.gz` | `3d56316d8feae2128a8444db2f9f23931cc45a0444abf7beafd2ec91bd26d0b0` |
| `resend-linux-x64.tar.gz` | `c9ee725e054de5d469a48c69d75d1418c1efb70145d919244c0cb220a4b10c75` |
| `resend-linux-arm64.tar.gz` | `ecdc41b6c4f636254914ba55b9fa823f5cde9448b23a0ac77171678ac586ea5e` |

Each computed in the sandbox job and identical to upstream's `checksums.txt`. Each archive holds a single `resend` binary at its root.

## Telemetry

The CLI sends usage events to PostHog unless turned off (`src/lib/telemetry.ts`). `isDisabled()` honours `DO_NOT_TRACK=1` (pill's baseline) and `RESEND_TELEMETRY_DISABLED=1` (set in `env_overrides`).

`env_overrides`: `RESEND_TELEMETRY_DISABLED=1`, `RESEND_NO_UPDATE_NOTIFIER=1`. pill's baseline (`DO_NOT_TRACK=1`, `NO_UPDATE_NOTIFIER=1`, `OTEL_SDK_DISABLED=1`, `DISABLE_TELEMETRY=1`) applies on top.

## Updates

An update notifier runs unless `RESEND_NO_UPDATE_NOTIFIER=1` (set). `update` is blocked.

## Network

`api.resend.com`.

## Credentials

`api_key_guided` with `RESEND_API_KEY` (read in `src/lib/config.ts`). Config lives under `XDG_CONFIG_HOME/resend`, so the `xdg_env` isolation keeps profiles apart.

## Blocked subcommands

`update`, and `doctor` (it makes the same GitHub version call); `open` and `docs` (they launch a browser on the node); `login` and `auth login` (they write a key into the OS keychain, shared across profiles); and the whole `webhooks` group: `webhooks listen` opens a local HTTP server for a public tunnel, and `webhooks create/update` would register webhook endpoints, which pill never does.

## Checks

- argv only: `runtime.command` is the bare program name; nothing runs through a shell.
- No webhooks: no listener is reachable through allowed commands, `permissions.public_webhook` is absent, and both triggers are outbound: a stream and a poll (Triggers).
- No TLS downgrades: no `*_VERIFY_SSL`, `NODE_TLS_REJECT_UNAUTHORIZED`, `*_INSECURE` or CA-override variable is set.
- No artificial fences: the safety notes ask for confirmation only where the upstream action is destructive or reaches other people.

## Triggers

Neither is a webhook. The commands were run on the pinned program against a local stand-in for Resend's API (2026-12-26, Linux x86_64, no account), but for the stream, which was read in the source.

| Trigger | Command | How | Known by |
|---|---|---|---|
| `emails.received` | `resend emails receiving listen --json --interval 15` | stream | `id` |
| `emails.status_changed` | `resend emails list --limit 100 --json` | poll, every 120 s | `id`, in `data`; `last_event` is watched |

- **`emails.received`** may be narrowed by `from`, `to` (a list: use `contains`) and `subject`. `from` can hold a name with the address, so `contains` suits it too.
- **`emails.status_changed`** prints `{"object": "list", "has_more": ..., "data": [...]}` (`src/commands/emails/list.ts`), and an empty `data` with no email. `last_event` is `queued`, `scheduled`, `sent`, `delivered`, `delivery_delayed`, `bounced`, `complained`, `suppressed`, `failed`, `canceled`, `opened` or `clicked` (the `resend` SDK 6.39.0 it is built with), or null.
- **What it hands on.** Who each email is from and to, `cc`, `bcc`, `reply_to`, its `message_id` and its subject, never its text, its tags or a key. A subject can itself hold a one-time code, where the member's own mail puts one there.
- **The newest 100.** As new ones are sent the oldest leave the list, each a `removed` event with only `previous`; a new one is `added`, with where it stands. Filter on `current.last_event` (`bounced`, `complained`) to pass over both. More than 100 sent in two minutes are not all seen, and a status that changes after its email left the list is not either.
- **One poll sees where an email stands, not each step.** One sent and delivered between two polls comes once.
- **It needs a Full access key.** With a Sending access key Resend refuses the list, the program ends with exit 1, and the poll fails and says so.
- **Run as Pill runs a trigger.** A trigger always runs in the node's own sandbox, which reaches only the hosts named here and starts only the program's own files. Run so on Linux x86_64 with a made-up key (2026-12-26), `emails list` started and Resend refused the key. Not run on a Mac or with an account.

## Known gaps and design notes

- The stream starts from the moment it starts, so mail that arrives while it restarts is not replayed. A routine can backfill with `emails receiving list --after <id>`; the safety notes say so.

## Sign-in sheet (2026-12-14)

The key keeps its keystore name, variable and page. It gains the sheet's own words from the sign-in catalog where it has them: the vendor's name for the key, the step title and where to look on the page (`create_label`, `create_note`), and the vendor's own permission names per level (`permissions`).

## Blocked flags (`runtime.blocked_flags`)

The runner refuses these flags when a caller passes them, before anything starts: a one-letter flag inside any short-flag cluster (case-sensitive), a longer flag by its exact name before `=` in any ASCII case.

- `--api-key`, `--profile` (global)
- `-p` (Read-only alone)

Run on the pinned 2.31.0: `--api-key` replaces the profile's key for the call (`emails list --api-key re_other` signed in with `re_other`), so another account's key would travel in a call's words. `--profile` and its short name `-p` pick a sign-in saved by the CLI itself; while `RESEND_API_KEY` is set, as it always is here, they change nothing. `-p` is held to Read-only because it is refused inside any one-dash word, and an email's text can start with a dash. `--api` and `--api-key:x` are errors to the program.

## Read-only (2026-12-27)

Before this, a profile kept at Read-only ran anything its key allowed. Resend makes Full access and Sending access keys, and no read-only one, so a Full access key at Read-only sent email and deleted domains. A Read-only grant on a Standard or Admin profile ran nothing at all. Both now run the list, and only the list. It is matched word for word from the call's first word, so flags go after the subcommand.

79 commands: `whoami`, `commands`, `usage`, `emails list`, `emails ls`, `emails get`, `emails metrics`, `emails attachments`, `emails attachment`, `emails receiving list`, `emails receiving ls`, `emails receiving get`, `emails receiving attachments`, `emails receiving attachment`, `emails receiving listen`, `domains list`, `domains ls`, `domains get`, `domains claim get`, `broadcasts list`, `broadcasts ls`, `broadcasts get`, `broadcasts recipients`, `broadcasts clicked-links`, `contacts list`, `contacts ls`, `contacts get`, `contacts segments`, `contacts topics`, `contacts imports list`, `contacts imports ls`, `contacts imports get`, `contact-properties list`, `contact-properties ls`, `contact-properties get`, `segments list`, `segments ls`, `segments get`, `segments contacts`, `topics list`, `topics ls`, `topics get`, `templates list`, `templates ls`, `templates get`, `automations list`, `automations ls`, `automations get`, `automations runs list`, `automations runs ls`, `automations runs get`, `events list`, `events ls`, `events get`, `suppressions list`, `suppressions ls`, `suppressions get`, `inboxes list`, `inboxes ls`, `inboxes get`, `inboxes agent get`, `inboxes drafts list`, `inboxes drafts ls`, `inboxes drafts get`, `inboxes labels list`, `inboxes labels ls`, `inboxes threads list`, `inboxes threads ls`, `inboxes threads search`, `inboxes threads get`, `inboxes threads emails list`, `inboxes threads emails ls`, `inboxes threads emails get`, `logs list`, `logs ls`, `api-keys list`, `api-keys ls`, `oauth-grants list`, `oauth-grants ls`.

Read in the source at tag `v2.31.0` and run on 2026-12-27 with the pinned linux-x64 program (SHA-256 checked) against a local stand-in for the API. Every listed command sent only `GET`s and wrote no file; `whoami` and `commands` sent nothing. `whoami` shows the first three and last four characters of the key. No run used a real account.

Left out:

- **What sends or publishes.** `emails send`, `batch`, `forward`; `broadcasts send`; `inboxes threads emails reply` and `forward`; `inboxes drafts send`; `events send`; `feedback`; `careers apply`. `emails share` makes a public link to an email.
- **What changes something.** Every `create`, `update`, `delete` (`rm`), `cancel`, `duplicate`, `verify`, `publish`, `stop`, `add`, `remove`, `set`, `enable`, `revoke` and `imports create`.
- **`logs get`.** It prints an API call's stored request and answer, and the answer to making an API key is the key. `logs list` has neither.
- **What is about this machine.** `auth` and `logout` change the CLI's own saved sign-ins, `completion --install` edits the shell's startup file, and the hidden `telemetry flush` posts a file. The `open` commands start a browser.
- `careers`, which lists jobs at Resend.

A group's bare name (`emails`, `domains`) runs its `list`, but a list entry of one word would let in the whole group, so `list` has to be written.

An ID goes into the request's path. For `events`, `suppressions` and `inboxes` the program encodes its slashes (`inboxes get a/b` sent `GET /inboxes/a%2Fb`). For the others it sends a slash as written (`domains get a/b` sent `GET /domains/a/b`) but refuses an ID with `.` or `..` as a part (`domains get ../webhooks/x`: "Path parameters cannot be `.` or `..`"). A `#` in one of these cuts the path short (`domains get a#b` sent `GET /domains/a`), and what is left is a listed read too. So an ID can only lengthen or shorten the path of the read it is given to, always with `GET`: a read cannot be turned into a webhook's signing secret, which is under another path. A percent-encoded one (`%2e%2e%2fwebhooks`) was sent as written; what Resend makes of it was not checked.

What stays and is worth knowing: an email's own text can hold a one-time code or a reset link. `emails attachment` and `attachments`, and `emails receiving get`, give links to a file that work for about an hour, and the program downloads nothing itself. `automations get` prints an automation's steps as written.

## A call from elsewhere keeps nothing in the profile (2027-01-01)

A call from another machine or a sandbox gets empty folders of its own in place of the profile's, gone with the run, `XDG_CONFIG_HOME/resend` among them, and `HOME` on Linux and Windows. Node looks for a module it can't find elsewhere in `$HOME/.node_modules`, so a package left there by such a call could be loaded by the next run on the machine itself, where nothing confines it. On macOS `HOME` is the owner's real home, which such a call can't write.

The node's first start that does this moves the profiles' folder, where any file is in it, to `integrations/set-aside/resend-<id>` in its data, and never deletes that; one with nothing in it but empty folders is deleted. Nobody signs in again: the API key is in the node's secrets, not in the profile's folder. Removing the profile deletes its part of it too.
