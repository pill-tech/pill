# Squawk: audit

Audited 2026-12-18. Sums computed and every check below run in a clean cloud sandbox.

| | |
|---|---|
| Upstream | https://github.com/sbdchd/squawk |
| License | `(Apache-2.0 OR MIT)`: `license = "Apache-2.0 OR MIT"` in the workspace `Cargo.toml`, with `LICENSE-APACHE` and `LICENSE-MIT` |
| Program | `squawk` (open_source_cli, runtime `cli`) |
| Pin | `github_release` at exactly `v2.75.0` (published 2026-12-07), `no_auto_update: true` |
| Auth | `none` |
| Category | `software_cloud` / `databases` |

## Provenance

GitHub release `v2.75.0`. The release publishes no checksum file, so each sum was checked against the SHA-256 digest GitHub records for the asset, and computed over the downloaded file.

| File | SHA-256 |
|---|---|
| `squawk-darwin-arm64` | `7bf59e81ba20e523cf31bfad4cb2664fec300456bf9014b35cba6d49e5d5c5aa` |
| `squawk-darwin-x64` | `d688d4940b29f08a138ffe5a133e781593d790c2b5f8f301865ddbcc4c90fc2f` |
| `squawk-linux-x64` | `def514307e277cb4cd3a9de2c5c7b8eb1b600d02466afe45266b55737a2d6cc0` |
| `squawk-linux-arm64` | `75deab7c0b2982f6806fdde1ba03d7505d06d5c906e34793d985177351d48b77` |

The files are bare binaries, so there is no `asset_pattern`. `squawk --version` reports `squawk 2.75.0`.

## What was run

With networking removed entirely (`unshare -rn`), on a migration holding `ADD COLUMN ... NOT NULL DEFAULT`, a plain `CREATE INDEX` and `ALTER COLUMN ... TYPE bigint`:

- `squawk check --reporter gcc 0042.sql` and `--reporter json` exit 1 and flag `require-lock-timeout`, `require-statement-timeout`, `prefer-robust-stmts`, `require-concurrent-index-creation` and `changing-column-type` ("rewrites the table under an `access exclusive` lock"), each with the safe form.
- `squawk format fmt.sql` rewrote the file in place, so formatting is Standard only.

## Telemetry, updates and network

No telemetry, no update check and no self-update command. Linting is offline: Squawk parses SQL itself and never connects to a database. The one networked command, `upload-to-github` (which comments lint results on a pull request with a GitHub token), is blocked, and so is `server` (a language server for editors).

## Levels

- **Read-only** runs `squawk check` alone (`runtime.tier_subcommands`).
- **Standard** runs anything not blocked: `check`, bare paths, and `format`, which rewrites SQL files.

## Checks

- argv only: `runtime.command` is the bare program name; nothing runs through a shell.
- No webhooks: no listener is reachable, `permissions.public_webhook` is absent, and there are no triggers.
- No TLS downgrades: no variable is set.

## Known gaps and design notes

- A `.squawk.toml` in the working folder can turn rules off or on; the findings follow it, as they do in the team's own CI.

## Per-run working folder (2026-12-20)

Every run, local, owner-step or proxied, starts in a fresh, empty working folder of its own (`<data>/integrations/runs/<id>`), removed when the run ends.

Rechecked on the pinned v2.75.0 from an empty working folder, with `squawk check --reporter gcc`:

- a quoted absolute glob (`'/absolute/path/migrations/*.sql'`): squawk expands it itself, no shell needed, and lints every match;
- an absolute folder (`/absolute/path/migrations/`) and an absolute file: both lint the same files;
- a relative glob (`'migrations/*.sql'`): `Failed to find files for provided patterns`, exit 1.

So every example names its files, globs and folders by absolute path. Since the working folder is empty, a project's own `.squawk.toml` there (see above) is not read.
