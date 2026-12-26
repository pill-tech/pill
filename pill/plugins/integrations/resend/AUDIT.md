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
- **What it hands on.** Who each email is from and to, `cc`, `bcc`, `reply_to` and its subject, never its text, its tags or a key. A subject can itself hold a one-time code, where the member's own mail puts one there.
- **The newest 100.** As new ones are sent the oldest leave the list, each a `removed` event with only `previous`; a new one is `added`, with where it stands. Filter on `current.last_event` (`bounced`, `complained`) to pass over both. More than 100 sent in two minutes are not all seen, and a status that changes after its email left the list is not either.
- **One poll sees where an email stands, not each step.** One sent and delivered between two polls comes once.
- **It needs a Full access key.** With a Sending access key Resend refuses the list, the program ends with exit 1, and the poll fails and says so.
- **Run as Pill runs a trigger.** A trigger always runs in the node's own sandbox, which reaches only the hosts named here and starts only the program's own files. Run so on Linux x86_64 with a made-up key (2026-12-26), `emails list` started and Resend refused the key. Not run on a Mac or with an account.

## Known gaps and design notes

- The stream starts from the moment it starts, so mail that arrives while it restarts is not replayed. A routine can backfill with `emails receiving list --after <id>`; the safety notes say so.

## Sign-in sheet (2026-12-14)

The key keeps its keystore name, variable and page. It gains the sheet's own words from the sign-in catalog where it has them: the vendor's name for the key, the step title and where to look on the page (`create_label`, `create_note`), and the vendor's own permission names per level (`permissions`).
