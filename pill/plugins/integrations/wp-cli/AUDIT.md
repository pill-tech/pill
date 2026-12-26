# WP-CLI: audit

Audited 2026-12-13. Sums computed in a clean cloud sandbox.

| | |
|---|---|
| Upstream | https://github.com/wp-cli/wp-cli |
| License | `MIT` |
| Program | `wp` (open_source_cli, runtime `cli`) |
| Pin | `github_release` at exactly `v3.0.1`, `no_auto_update: true` |
| Auth | `none` |
| Category | `marketing_design` / `cms` |

## Provenance

GitHub release `v3.0.1` (published 2026-12-01): the single `wp-cli-3.0.1.phar`.

| File | SHA-256 |
|---|---|
| `wp-cli-3.0.1.phar` | `9fa301a5a49818abc77f5a0c70656978487cefc53150c1abc3ac2562d733a161` |

Computed in the sandbox job and identical to upstream's `wp-cli-3.0.1.phar.sha256`. The phar starts with `#!/usr/bin/env php` and is the same file on every platform, so each platform key points at it; it is staged as `wp`. Needs PHP on the node.

## Telemetry

None, apart from the update check below.

`env_overrides`: `WP_CLI_DISABLE_AUTO_CHECK_UPDATE=1`. pill's baseline (`DO_NOT_TRACK=1`, `NO_UPDATE_NOTIFIER=1`, `OTEL_SDK_DISABLED=1`, `DISABLE_TELEMETRY=1`) applies on top.

## Updates

WP-CLI checks for new versions on its own once a day, only on a TTY and only when the phar is writable; `WP_CLI_DISABLE_AUTO_CHECK_UPDATE=1` turns that off as well. `cli update` and `cli check-update` are blocked.

## Network

`api.wordpress.org` and `downloads.wordpress.org` (core, plugin and theme downloads), plus whatever WordPress site or SSH host the member points it at.

## Credentials

**`none`, not `api_key_guided`.** WP-CLI has no API key: it works on a WordPress folder on the node (`--path`) or over SSH (`--ssh=`, with the node's own SSH setup). WordPress application passwords are for the REST API, which WP-CLI does not use. A secret it never reads would only make setup look like it works.

## Blocked subcommands

`cli update`, `cli check-update` (self-update), `package install` and `package update` (pull and run third-party PHP packages), `server` (PHP's built-in web server, an inbound listener), `shell` (an interactive REPL), and `eval` and `eval-file`, which run any PHP as the node user even with no WordPress (`--skip-wordpress`), so a granted project or a sandbox thread could otherwise run code on the hosting node.

## Checks

- argv only: `runtime.command` is the bare program name; nothing runs through a shell.
- No webhooks: no listener is reachable through allowed commands, `permissions.public_webhook` is absent, and there are no triggers (see [Why no trigger](#why-no-trigger)).
- No TLS downgrades: no `*_VERIFY_SSL`, `NODE_TLS_REJECT_UNAUTHORIZED`, `*_INSECURE` or CA-override variable is set.
- No artificial fences: the safety notes ask for confirmation only where the upstream action is destructive or reaches other people.

## Why no trigger

`triggers_policy: "none"` (`no_upstream_read_api`, the nearest of the reasons there are). WP-CLI can list posts and comments as JSON (`wp post list --format=json`), but no trigger can point it at a site:

- **Site and password.** WP-CLI does not read an application password (see [Credentials](#credentials)), so this way in gives it no site.
- **Folder.** A trigger runs in a new, empty folder. The site's own is an absolute `--path`, and a trigger's parameter that names a path outside its folder is refused.
- **SSH.** `--ssh` starts the machine's own `ssh` with the member's keys. A trigger runs in the sandbox a call from elsewhere has, which starts no program but the integration's own and cannot read the member's home.

Reading a site's posts through its REST API, as the sign-in check already does, would be another integration's work.

## Known gaps

- `--exec=<php>` and `--require=<file>` run or load arbitrary PHP on any command. `runtime.blocked_flags` refuses both, and the safety notes forbid them.
- `~/.wp-cli/packages` and `require:` lines in the node user's `config.yml` still load whatever PHP that user installed; pill installs none. So does a `wp-cli.yml` or `wp-cli.local.yml` in the run's folder or any parent folder: its `require:` loads PHP, and pill does not check for one.
- Profiles stay single: WP-CLI keeps its config in `~/.wp-cli` (or `WP_CLI_CONFIG_PATH`, a file path, not a folder), so pill cannot give each profile its own.

## Sign-in sheet (2026-12-14)

Two ways in: **Site and password** (`api_key_guided`: site address, username, and an application password made at `https://{site}/wp-admin/profile.php#application-passwords-section`, `WP_APPLICATION_PASSWORD`) and **Folder or SSH** (`flow: none`, WP-CLI's own way). WP-CLI has no core command that signs in to a remote site with an application password, so the site way has no `test_args` (by design: no call that only proves `wp` runs). Its sign-in is proved by a site probe: the hub plans it (`SITE_PROBES`) and the hosting node sends `GET {site}/wp-json/wp/v2/users/me` with HTTP Basic authentication (the username and the `WP_APPLICATION_PASSWORD` kept on that machine), which answers 200 with the user for a good password and 401 otherwise.

## Blocked flags (`runtime.blocked_flags`)

The runner refuses these flags when a caller passes them, before anything starts: a one-letter flag inside any short-flag cluster (case-sensitive), a longer flag by its exact name before `=` in any ASCII case, and a scoped flag wherever its subcommand runs, also behind leading flags and after `--`. Pinned `runtime.args` and the runner's profile flag are never refused. A CLI's own aliases, abbreviated long flags, camelCase spellings and `@file` response files are matched only where they are listed here by name. `test_args`, `login_args` and triggers pass (`crates/plugin/tests/builtin_blocked_flags.rs`).

- `--exec` (global)
- `--require` (global)
