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

**`none`, not `api_key_guided`.** WP-CLI has no API key: it works on a WordPress folder on the node (`--path`) or over SSH (`--ssh=`, with the node's own SSH setup). WordPress application passwords are for the REST API, which WP-CLI does not use. A secret it never reads would only make setup look like it works. The pinned phar was searched again on 2026-12-28: `WP_APPLICATION_PASSWORD` is nowhere in it. Its `user application-password` commands manage a site's application passwords, from a folder or over SSH; none signs in with one.

## Blocked subcommands

`cli update`, `cli check-update` (self-update), `package install` and `package update` (pull and run third-party PHP packages), `server` (PHP's built-in web server, an inbound listener), `shell` (an interactive REPL), and `eval` and `eval-file`, which run any PHP as the node user even with no WordPress (`--skip-wordpress`), so a granted project or a sandbox thread could otherwise run code on the hosting node.

## Checks

- argv only: `runtime.command` is the bare program name; nothing runs through a shell.
- No webhooks: no listener is reachable through allowed commands, `permissions.public_webhook` is absent, and there are no triggers (see [Why no trigger](#why-no-trigger)).
- No TLS downgrades: no `*_VERIFY_SSL`, `NODE_TLS_REJECT_UNAUTHORIZED`, `*_INSECURE` or CA-override variable is set.
- No artificial fences: the safety notes ask for confirmation only where the upstream action is destructive or reaches other people.

## Why no trigger

`triggers_policy: "none"` (`no_upstream_read_api`, the nearest of the reasons there are). WP-CLI can list posts and comments as JSON (`wp post list --format=json`), but no trigger can point it at a site:

- **Folder.** A trigger runs in a new, empty folder. The site's own is an absolute `--path`, and a trigger's parameter that names a path outside its folder is refused.
- **SSH.** `--ssh` starts the machine's own `ssh` with the member's keys. A trigger runs in the sandbox a call from elsewhere has, which starts no program but the integration's own and cannot read the member's home.

Reading a site's posts through its REST API would be another integration's work.

## Known gaps

- `--exec=<php>` and `--require=<file>` run or load arbitrary PHP on any command, and `--ssh-args=` can start any program. `runtime.blocked_flags` refuses all three.
- `~/.wp-cli/packages` and `require:` lines in the node user's `config.yml` still load whatever PHP that user installed; pill installs none. So does a `wp-cli.yml` or `wp-cli.local.yml` in the run's folder or any parent folder: its `require:` loads PHP, and pill does not check for one.
- A call from another machine or a sandbox gets empty folders of its own in place of the profile's, gone with the run: on Linux `~/.wp-cli` is in the profile's own home, and a `require:` line or a package such a call left there would load PHP in a later run on the machine itself. So it finds no site saved there with `wp cli alias add`, and keeps none. The node's first start that does this moves the profiles' folder, where any file is in it, to `integrations/set-aside/wp-cli-<id>` in its data, and never deletes that; one with nothing in it but empty folders is deleted. Save again the sites you need, and delete the old folder. Removing the profile deletes its part of it too. On macOS `~/.wp-cli` is the person's own and is not moved.
- Profiles stay single: WP-CLI keeps its config in `~/.wp-cli` (or `WP_CLI_CONFIG_PATH`, a file path, not a folder), so pill cannot give each profile its own.

## Sign-in sheet (2026-12-28)

One way in, `flow: none`: a WordPress folder on the machine (`--path=`) or a site over SSH (`--ssh=`, which runs the `wp` installed on that server), each named by the call.

From 2026-12-14 the sheet also offered **Site and password** (a site address, a username and an application password, proved by the hub's own `GET {site}/wp-json/wp/v2/users/me`). The probe passed, but no `wp` command ever used the password, so a site connected that way could not be managed. It was removed, and the probe with it. A profile made either way keeps working: the hub clears its way in at its next start (`hub.integration_sync_catalog`) and never marks it signed out, as WP-CLI signs in to nothing. A password kept for one is given to no run, and goes when the profile is removed.

## Blocked flags (`runtime.blocked_flags`)

The runner refuses these flags when a caller passes them, before anything starts: a one-letter flag inside any short-flag cluster (case-sensitive), a longer flag by its exact name before `=` in any ASCII case, and a scoped flag wherever its subcommand runs, also behind leading flags and after `--`. Pinned `runtime.args` and the runner's profile flag are never refused. A CLI's own aliases, abbreviated long flags, camelCase spellings and `@file` response files are matched only where they are listed here by name. `test_args`, `login_args` and triggers pass (`crates/plugin/tests/builtin_blocked_flags.rs`).

- `--exec` (global)
- `--require` (global)
- `--ssh-args` (global)
- `--field`, `--fields`, `--meta_key`, `--meta_value`, `--meta_value_num`, `--meta_query`, `--context`, `--prompt` (Read-only alone; see Read-only)

`--ssh-args` is handed to `ssh` (or `docker`, or `vagrant`) as it is, and `--ssh-args=-oProxyCommand=<command>` ran a program on the machine (3.0.1, 2026-12-27). That is what `eval`, `--exec` and `--require` are blocked for, so it is blocked at every level too. `--ssh=` stays open: WP-CLI refuses a host or a user that starts with `-` and quotes the rest. `--ssh=` takes a port itself; a key or a jump host belongs in the machine's own `~/.ssh/config`.

## Read-only (2026-12-27)

Before this, a profile kept at Read-only ran anything not blocked: there is no sign-in here for a vendor to hold to reading. A Read-only grant on a Standard or Admin profile ran nothing at all. Both now run the list, and only the list. It is matched word for word from the call's first word, so flags go after the subcommand. WP-CLI reads `--path=`, `--ssh=`, `--url=` and `--alias=` anywhere in a call, so they go after it too. `--alias=<name>` picks a site the member saved, as a leading `@<name>` does; the leading form is refused.

61 commands: `core version`, `core is-installed`, `core check-update`, `core check-update-db`, `core verify-checksums`, `plugin list`, `plugin status`, `plugin get`, `plugin path`, `plugin is-installed`, `plugin is-active`, `plugin check-update`, `plugin search`, `plugin verify-checksums`, `plugin auto-updates status`, `theme list`, `theme status`, `theme get`, `theme path`, `theme is-installed`, `theme is-active`, `theme check-update`, `theme search`, `theme auto-updates status`, `post list`, `post get`, `post exists`, `post url-to-id`, `post term list`, `post-type list`, `post-type get`, `comment list`, `comment get`, `comment count`, `comment status`, `comment exists`, `taxonomy list`, `taxonomy get`, `term list`, `term get`, `menu list`, `menu item list`, `menu location list`, `sidebar list`, `role list`, `role exists`, `cap list`, `super-admin list`, `rewrite list`, `cron event list`, `cron schedule list`, `site list`, `site get`, `language core list`, `language plugin list`, `language theme list`, `maintenance-mode status`, `maintenance-mode is-active`, `cli version`, `cli info`, `cli has-command`.

Run on 2026-12-27 with the pinned 3.0.1 on WordPress 7.2, on one site and on a network of two, with marked values planted in the database password, an option, a post's hidden field, a scheduled event and a plugin's update address. No listed command printed one, and posts, settings and files were the same afterwards. What does change is WordPress's own: `core check-update` and the `plugin`, `theme` and `language` lists refresh its update cache, `plugin` and `theme` commands open a session as an administrator and close it as they end, and a site loaded for the first time fills in its own defaults, as on any visit.

Left out:

- **What prints a password or a key.** `config`, `option`, `transient`, `cache`, `db`, `export`, `post meta` and the other `meta` commands, `site option`, `network meta`, `theme mod` and `widget list` (settings plugins keep keys in). `user` in every form: `user list --fields=user_pass` and `user get` print password hashes. `cli param-dump` and `cli alias` print the machine's own settings.
- **What writes.** Every command that makes, changes, moves, deletes, installs or runs something, `cron event run` and `cron test` among them.
- **What was not looked at.** `ability`, `ai`, `block`, `connectors`, `embed`, `font`, `icon`, `media`, `package`, `post revision` and `site-health`.

Blocked at Read-only, on every listed command:

- `--field` and `--fields`: they reach past a command's usual columns. `post list --fields=<name>` printed the post's hidden field of that name, `plugin list --fields=update_package` a licence key in a paid plugin's update address, and `cron event list --fields=args` a token. `--format=json` gives the usual columns, `--format=ids` the ids, and `post get` the whole post.
- `--meta_key`, `--meta_value`, `--meta_value_num` and `--meta_query`: they filter by a hidden field, and a pattern (`--meta_compare=RLIKE`) finds its value a character at a time.
- `--context`: `--context=admin` fires every plugin's `admin_init`. `plugin` and `theme` commands always run that way.
- `--prompt`: it asks for the values above on standard input.

Still open: `post get` prints the password of a protected post beside the text it guards, and what plugins keep as posts. Every command loads the site's own PHP, so `--path=` runs whatever is in the folder it names. `--ssh=docker-compose-run:<service>` starts a new container to run the command in (read from the source, not run); it needs a Compose file in the run's folder, which is empty, or in one above it.
