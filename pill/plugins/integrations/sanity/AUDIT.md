# Sanity: audit

Audited 2026-12-13. Sums computed in a clean cloud sandbox.

| | |
|---|---|
| Upstream | https://github.com/sanity-io/cli |
| License | `MIT` |
| Program | `sanity` (open_source_cli, runtime `cli`) |
| Pin | `npm` `@sanity/cli` at exactly `8.40.1`, `no_auto_update: true` |
| Auth | `api_key_guided` |
| Category | `marketing_design` / `cms` |

## Provenance

npm `@sanity/cli` 8.40.1 (published 2026-12-08), from the sanity-io/cli monorepo.

| File | SHA-256 |
|---|---|
| `sanity-cli-8.40.1.tgz` | `84dda263e07c1aba87e7756cececee979f793beeabfb4208f14802720f6649b1` |

npm checks the registry integrity (`sha512-9/wD+Rjx56GzWLsUnbF/bb+Dj5kl1K5iogek8ZwDeOilXpnQcBQG3GSmPEZ6Nrd7IEdY8pu4BD/MEPHcQlc30w==`); the SHA-256 above is of the packed tarball. Install scripts stay off.

## Telemetry

The CLI records usage telemetry (`dist/hooks/prerun/setupTelemetry.js`, `@sanity/telemetry`). Its consent check (`actions/telemetry/resolveConsent.ts`) denies consent when `DO_NOT_TRACK` is set, which pill's baseline always does. `telemetry enable` is blocked so it cannot be switched back on.

`env_overrides`: none needed. pill's baseline (`DO_NOT_TRACK=1`, `NO_UPDATE_NOTIFIER=1`, `OTEL_SDK_DISABLED=1`, `DISABLE_TELEMETRY=1`) applies.

## Updates

The update check honours `NO_UPDATE_NOTIFIER` (baseline). `upgrade` is blocked.

## Network

`api.sanity.io` and `*.api.sanity.io` (project hosts).

## Credentials

`api_key_guided` with `SANITY_AUTH_TOKEN`, which the CLI reads (`util/cliClient.ts`, `cli-core/executionContext.ts`). `test_args` is `whoami`.

## Blocked subcommands

`dev`, `start`, `preview` and `functions dev` / `functions:dev` (local dev servers and a WebSocket, inbound listeners); `functions add` / `functions:add`, `functions test` / `functions:test` and `blueprints init` / `blueprints:init` (scaffold or run a project's function code and its package installs on the host); `hook`, `hooks` and every `hook:*` and `hooks:*` command (GROQ webhooks); `mcp` / `mcp:configure` (writes MCP entries into `~/.claude.json`, `~/.cursor/mcp.json`, `~/.codex/config.toml` and other agents' config), `skills` / `skills:install` (writes skills into every detected agent) and `init` (runs the same editor MCP and skills setup plus a package manager); `exec` (runs a local script, optionally with the member's token), `install`, `new` and `codemod` (package managers and project rewrites); `telemetry enable`; `login` (a browser flow with a local callback port, and a second unmanaged token). 8.40.1 has no `upgrade` command, so that entry was dropped.

## Checks

- argv only: `runtime.command` is the bare program name; nothing runs through a shell.
- No webhooks: no listener is reachable through allowed commands, `permissions.public_webhook` is absent, and the one trigger is a poll.
- No TLS downgrades: no `*_VERIFY_SSL`, `NODE_TLS_REJECT_UNAUTHORIZED`, `*_INSECURE` or CA-override variable is set.
- No artificial fences: the safety notes ask for confirmation only where the upstream action is destructive or reaches other people.

## Triggers

One poll of a read. No webhook: `hook` and `hooks` stay blocked.

| Trigger | Command | Every | Known by |
|---|---|---|---|
| `documents.published` | `sanity documents query '<GROQ>' --project <id> --dataset <name> --api-version 2025-08-15` | 60 s | `_id+_rev`, from `_updatedAt` on |

The query: `*[_type == {quoted:type} && _updatedAt >= {quoted:cursor}] | order(_updatedAt desc) [0..99] {_id, _type, _createdAt, _updatedAt, _rev}`

- **How it was checked.** Run on 2026-12-27 on the pinned 8.40.1 (Linux x86-64) in a network namespace whose only way out was a `CONNECT` proxy taking port 443 alone, as a trigger's network is, against a local stand-in for the API. No Sanity account was used. It makes one `GET` of `/data/query/<dataset>` and prints the bare result, `[]` for none.
- **Only a query.** `documents query` reads. The type and the cursor go in as quoted literals, escaped, so neither can add to the query; project and dataset are flags with a pattern.
- **No content.** The query asks for the document's id, type, revision and dates alone, and `field_allowlist` holds the event to those.
- **Newest first, from the cursor.** The first poll notes the newest page and passes nothing on, whatever the size of the dataset. That one page is all there is to catch up on, as it holds at most 100 of the 256 items a poll reads, so what is published after it is told by the second poll (`take_items`, `crates/trigger-engine/src/take.rs`). More than 100 published between two polls: the oldest of them are missed.
- **Drafts.** `--api-version` is pinned: from `v2025-02-19` on a query reads published documents unless told otherwise. Deletions leave nothing to list and are not told.

## Per-run working folder (2026-12-21)

Every run starts in a fresh, empty working folder of its own, removed when the run ends. Checked on the pinned `8.40.1`:

- `sanity deploy` finds the project from `sanity.cli.{ts,js}` in the working folder. From an empty folder it stops with `ProjectRootNotFoundError: No project root found`, and passing the studio folder as its `[SOURCEDIR]` argument does not change that. `deploy` has no flag that names the project's root, so it does not work in Pill yet: the safety notes send it to the member's own terminal.
- `sanity datasets export [NAME] [DESTINATION]` takes the destination file path as an argument, so the safety notes ask for an absolute one.

## Known gaps

- One flow per manifest, either `oauth_pkce` or `api_key_guided`. Sanity publishes no public OAuth client for third parties, so this is `api_key_guided` with a project token.

## Sign-in sheet (2026-12-14)

The key keeps its keystore name, variable and page. It gains the sheet's own words from Pill's sign-in catalog where it has them: the vendor's name for the key, the step title and where to look on the page (`create_label`, `create_note`), and the vendor's own permission names per level (`permissions`).

## Windows (2027-01-01)

Checked on Windows 11 Pro 26H2 as a standard user, with Node.js 26.15.1 and the pinned version, installed by the node's own npm path (`docs/plugins/integration.md`, `npm` on Windows). `sanity --version` and, with a made-up token, `sanity whoami` ran on the machine itself. Held in an AppContainer with no network, `whoami` said so and ended. **Triggers** (`poll`) run held in an AppContainer on the PC that keeps the integration too, and need the network: on Windows that takes the one-time administrator setup (`pill-node setup-windows-confinement`), without which each poll is refused. No trigger was run there.

## A call from elsewhere keeps nothing in the profile (2027-01-01)

A call from another machine or a sandbox gets empty folders of its own in place of the profile's, gone with the run, `HOME` among them on Linux and Windows. Node looks for a module it can't find elsewhere in `$HOME/.node_modules`, so a package left there by such a call could be loaded by the next run on the machine itself, where nothing confines it. On macOS `HOME` is the owner's real home, which such a call can't write.

The node's first start that does this moves the profiles' folder, where any file is in it, to `integrations/set-aside/sanity-<id>` in its data, and never deletes that; one with nothing in it but empty folders is deleted. Nobody signs in again: the token is in the node's secrets, not in the profile's folder. Removing the profile deletes its part of it too.
