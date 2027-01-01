# Email (Himalaya): audit

`dev.pill.emails` · package `0.2.0` · audited 2026-12-15, Google and Microsoft sign-in added 2026-12-18.

| | |
|---|---|
| Upstream | https://github.com/pimalaya/himalaya |
| License | `MIT OR Apache-2.0` |
| Program | `himalaya` |
| Pinned | `v3.0.0` via `github_release` |
| Catalog | `everyday_personal` · `mail_calendar` · tier `open_source_cli` · named by its job: **Email** |
| Sign-in | seven ways in: Google and Outlook signed in with OAuth by pill (`oauth_pkce`, XOAUTH2); Gmail, Outlook, iCloud, Fastmail and Another server with an app password (`api_key_guided`) |
| Runs | `any_node` on macos, linux; proxied through the hub |

Source citations point at tag `v3.0.0` (commit `24f28e0f0a98d646cc72f68680891e8e1aa5ff29`, 2026-11-26) of `pimalaya/himalaya` (`H/` below), and at the crates it pins in `Cargo.lock`: `pimalaya-config 0.6.0` (`PC/`), `pimalaya-cli 0.8.1` (`PL/`) and `dirs 7.0.0`. Every check below ran in clean cloud sandboxes.

## Provenance

`v3.0.0` is the newest release (`GET /repos/pimalaya/himalaya/releases/latest`, 2026-12-15). `himalaya --version` prints `himalaya v3.0.0 +gmail +imap +jmap +maildir +mbox +msgraph +pimdir +rustls-ring +sieve +smtp`, `git: nix-flake-20261126162934, rev 24f28e0f…`.

License: `Cargo.toml` declares `license = "MIT OR Apache-2.0"` and the repository ships `LICENSE-MIT` ("Copyright (c) 2022-2026 soywod") and `LICENSE-APACHE`.

Each archive was downloaded again and hashed. Every SHA-256 equals the `digest` GitHub publishes for the asset:

| Platform | Asset | SHA-256 |
|---|---|---|
| darwin_arm64 | `himalaya.aarch64-darwin.tgz` | `9668e824c7d518ce0db4f01a10aa2f6a8d6c631b03a4ad20c4aba58f19d85ccb` |
| darwin_x86_64 | `himalaya.x86_64-darwin.tgz` | `1e25542b573d23072b03cf24869ecf44daad33ed5813f8fd4d6f8ca905e3c882` |
| linux_x86_64 | `himalaya.x86_64-linux.tgz` | `508514408465f03578b36d2c57e7ad5bbcfd023193931d7524a3a36664a2128b` |
| linux_arm64 | `himalaya.aarch64-linux.tgz` | `2045bb610f8c6829866a5f89f5e0e91606c3612c66533ff93c7eebbf36c1815f` |

All from `https://github.com/pimalaya/himalaya/releases/download/v3.0.0/`. Each archive holds the program at its root (`himalaya`, then `share/` with man pages, completions and JSON schemas), so `asset_pattern` is `himalaya`. The Linux builds are static musl binaries. The Windows build is not offered: the sandbox and `pill-printenv`, which hands the password over, were checked on macOS and Linux alone.

## Version 3

v3 is a rewrite: the config is `imap.*` / `smtp.*` with `sasl.*` tables (`H/config.sample.toml`), `backend.*` is refused (`unknown field backend`), and there is no `account configure` wizard and no OAuth listener: pill signs Google and Microsoft accounts in itself (below). The template is written for v3 and was parsed by v3 (`account list` → `main imap,smtp default`).

## The config file, on macOS too

- With no `-c`, the config is read from `dirs::config_dir()` and then `$HOME/.config/himalaya/config.toml` (`PC/src/toml.rs` `default_path()`, `default_paths()`). On macOS `dirs::config_dir()` is `~/Library/Application Support` (`dirs-7.0.0/src/mac.rs:10`, `app_support_dir()`), which ignores `XDG_CONFIG_HOME`. pill keeps the real `HOME` on macOS, so the defaults are the member's own files.
- `-c` takes a **file**: `-c <dir>` fails with `Read TOML config file … error: Is a directory (os error 21)`. `HIMALAYA_CONFIG` is not read.
- The `-c` value is shell-expanded before use (`PL/src/clap/args.rs` `ConfigFlags`: `value_parser = path_parser`, "Paths are shell-expanded, then canonicalized when applicable"). So the manifest pins `runtime.args: ["--config=$XDG_CONFIG_HOME/himalaya/config.toml"]`, and pill sets `XDG_CONFIG_HOME` to the profile's own `config/` folder on every OS (`xdg_env`). Verified with `HOME=/nonexistent-home himalaya '--config=$XDG_CONFIG_HOME/himalaya/config.toml' account list` → `main imap,smtp default`; `--config=${XDG_CONFIG_HOME}/…` reads the same file.
- An explicit `-c` is the only file read: with `--config=~/x.toml` and `HOME=/nonexistent-home`, himalaya reports `No configuration found at /nonexistent-home/x.toml` and does not fall back to the default path, which existed (`PC/src/toml.rs` `target_path()`).
- Callers may not pass `-c` or `--config` (`blocked_flags`). A repeated `-c` would merge a second file on top of pill's ("Repeat the flag to merge several files").
- The file is `profiles.seed_files` `config/himalaya/config.toml`, `mode: template`, `overwrite: true`: written again before every run, so nothing an agent changes in it lasts.

## The password never touches disk, and no shell runs

`PC/src/secret.rs`: a secret is `Raw` (a literal in the file) or `Command`. There is no environment-variable variant. `PC/src/command.rs`: a command is a string, run through `/bin/sh -c`, or "**Sequence of strings**: `command = ["pass", "show", "foo"]`. First element is the program, the rest are its arguments. No shell is involved". The template uses the sequence form only:

```toml
imap.sasl.login.password.command = ["{{secret_env_helper}}", "HIMALAYA_PASSWORD"]
smtp.sasl.plain.password.command = ["{{secret_env_helper}}", "HIMALAYA_PASSWORD"]
```

`{{secret_env_helper}}` is where the machine that runs it has Pill's own `pill-printenv` (an absolute path, escaped for the string it is in): a program of a few lines beside `pill-node` that prints the one variable it is given and nothing else (`crates/node/src/bin/pill-printenv.rs`). No shell reads the path, so a space in it changes nothing. A machine whose Pill is from before it is written `printenv` instead, the system's, as the file held until 2026-12-26.

`HIMALAYA_PASSWORD` is the way's secret (`auth.providers[].secrets[].env`), set by pill for the run alone. Verified against a fake IMAP server on 127.0.0.1: `HIMALAYA_PASSWORD=S3NTINEL-PW himalaya … envelope list` sent `LOGIN probe@example.com S3NTINEL-PW`; with the variable unset, `account check` reports `Secret command error: printenv failed with exit status: 1` (checked with the system's `printenv`; `pill-printenv` exits 1 likewise). Nothing secret is in `seed_files`, and pill refuses a template that names a secret.

## No TOML injection from a member's values

The template interpolates only `{{field.email}}`, `{{field.imap_host}}`, `{{field.imap_port}}`, `{{field.smtp_host}}` and `{{field.smtp_port}}`, each inside a TOML basic string or as a port:

- `email` (every way): `pattern` `[A-Za-z0-9._%+'-]{1,64}@[A-Za-z0-9-]{1,63}(\.[A-Za-z0-9-]{1,63}){1,8}`. No `"`, `\`, `$`, `~`, `#`, `=`, `[`, `]`, space or line break, so a value can neither close its string nor start a key. `'` is allowed (`o'brien@example.com`): inside a TOML basic string it is a plain character, and himalaya's shell expansion reads only `$` and `~`. `$` and `~` matter too: `sasl.*.username` is shell-expanded by himalaya (`H/src/config/sasl.rs` `deserialize_with = "shell_expanded_string"`), so a `$HIMALAYA_PASSWORD` in it would otherwise be expanded.
- `imap_host`, `smtp_host` (Another server): `type: host` (letters, digits, `.`, `-`, `_`) and a `pattern` of dot-separated labels with no `:`. Their ports are checked by the hub as 1 to 65535.
- Gmail, iCloud and Fastmail fix the servers in `preset`, never typed.

The Rust tests (`crates/plugin/tests/integration_manifest.rs`) render the template for every way. They check each rendered line against a strict line pattern: a table header, a comment, or one `key = value` whose value is a plain string, `true` or the `pill-printenv` argv. They assert the exact `imap.server`, `smtp.server` and `email` lines, and they refuse `"`, `\`, `$`, `~`, `#`, spaces and line breaks in every field (and `'` in every field but `email`) when the profile is made. This is not a TOML parser: `pill-plugin` has no TOML dev-dependency, and none is added for this integration. The line check proves each line is one plain key, and the field patterns prove no value can close its string.

## Ways in

All four sign in with a password the provider issues for one app, kept as `HIMALAYA_PASSWORD`. IMAP is implicit TLS on 993 (`imaps://`, `H/src/imap/client.rs` `parse_imap_server`). SMTP is submission on 587 with STARTTLS (`smtp://` plus `smtp.starttls = true`, `H/src/smtp/client.rs`). The address is also the user name.

| Way | Servers | Where the password is made (checked 2026-12-15) |
|---|---|---|
| Gmail | `imap.gmail.com`, `smtp.gmail.com` | https://myaccount.google.com/apppasswords (200; signed out it shows Google's sign-in page) |
| iCloud | `imap.mail.me.com`, `smtp.mail.me.com` | https://account.apple.com (200) |
| Fastmail | `imap.fastmail.com`, `smtp.fastmail.com` | https://app.fastmail.com/settings/security/integrations (200) |
| Another server | the member's own: IMAP over implicit TLS (`imaps://`, 993 by default) and SMTP submission with STARTTLS (`smtp://` + `starttls = true`, 587 by default) | the server's own |

**Outlook is not offered.** Microsoft no longer accepts passwords or app passwords over IMAP and SMTP for Outlook.com accounts ("Modern authentication methods now needed to continue syncing Outlook email in non-Microsoft email apps", support.microsoft.com, 200). v3 reaches Outlook only through `msgraph` or SASL `xoauth2` with an OAuth token from an external `token.command` (`H/config.sample.toml`), which would need an `oauth_pkce` way with a Microsoft app and `token_env`. That is a follow-up; offering a way that cannot sign in would be a broken provider.

A server whose user name is not the address is not supported yet. pill renders one template for every way, and the known providers ask only for the address.

`test_args` is `account check`: it opens every configured backend and signs in, which "exercises the same handshake and authentication paths a real command takes", and exits 3 if one fails (`himalaya account check --help`). It writes nothing.

## Telemetry and updates

None. A search of `H/src` for update, telemetry and analytics code finds only Gmail's "update" API commands. The only pimalaya URLs are the sample-config link in an error message and the IMAP `ID` `support-url` value, which is sent only when `imap.id.auto` is set (it is not). `no_auto_update` is `true`, and no `env_overrides` are needed. The program has no self-update command.

## Blocked subcommands and flags

The top-level parser sets clap's `infer_subcommands = true` (`H/src/cli.rs:78`), and inference works at every level: in the sandbox `himalaya rep` ran `repl`, `mc` ran `mcp`, `comp` ran `completion`, `man` ran `manual`, `acc` ran `account`, `account l` ran `account list`, and `mess send` ran `message send`. So each blocked command lists every unique prefix it answers to, aliases included:

| Blocked | Why |
|---|---|
| `r`, `re`, `rep`, `repl` | An interactive session over the account that reads commands from stdin. No other top-level command starts with `r`. |
| `mc`, `mcp` | A long-running MCP server over stdio (`H/src/mcp.rs`). `m` alone is ambiguous. |
| `c` … `completion`, `completions` | Writes shell completion scripts, into any folder with `--dir` (`PL/src/clap/commands/completion.rs`). No other top-level command starts with `c`. |
| `man`, `manu`, `manua`, `manual`, `manuals` | Writes man pages, into any folder with `--dir` (`PL/src/clap/commands/manual.rs:86-95`). `ma` is ambiguous (mailbox, maildir). |
| `sm`, `smt`, `smtp` | Sends mail outright (`smtp send`, `smtp raw`), past the draft the member approves in Inbox (NI-W5). `s` alone is ambiguous (sieve). |
| `js`, `jso`, `json`, `json-` … `json-schema`, `json-schemas` | Writes one JSON Schema file per command, into any folder with `-d, --dir`, creating it if needed (`PL/src/clap/commands/json_schema.rs`). Without `--dir` it only prints. Blocked for the same reason as `completion` and `manual`. `j` is ambiguous (jmap). |

| Blocked flag | Why |
|---|---|
| `-c`, `--config` | Would read, or merge on top of pill's, a config the caller names: other servers, `command` secrets that run programs. `-c` is a global flag, so no subcommand reuses the letter. |
| `-a`, `--account` | The profile has one account, `main`. |
| `--log-file` | Appends logs to any path the caller names. Verified that it created the file. |
| `--seen` | `message read` marks the message `\Seen` only with `--seen` (IMAP `BODY.PEEK` otherwise, `H/src/imap/backend.rs:444`). Blocked everywhere so Read-only never changes a flag, however `message read` is abbreviated. `flag add` marks a message seen. |


No command opens an editor or a pager. v3 builds messages from flags (`compose`/`write`, `reply`, `forward`) or reads a raw message from a file or stdin (`send`, `add`). A search of `H/src` for `EDITOR`, `VISUAL`, `PAGER` and `Command::new` finds only an IMAP command constructor in a test. The only programs it runs are the config's own secret `command`s, which pill writes.

## Read-only

`tier_subcommands.read_only` lists only commands that change nothing on the server and write nothing on the machine: `envelope list`, `envelope search`, `mailbox list`, `message read` (peek, see above), `attachment list`, `account list`, `account check` and `account capability`. A Read-only caller is held to these words as written: an abbreviation (`env l`) is refused, never widened. Read-only still gets a message's bytes through `message read --raw` or `--json`.

Left out:
- `attachment download`: `-d, --dir <PATH>` writes sender-chosen bytes into any folder the caller names, and on a local run nothing contains that. A Read-only thread could drop a file into `~/Library/LaunchAgents` or `~/.ssh`. It stays in Standard.
- `message parse`: reads any local file the caller names (a plain `PathBuf`, `H/src/unified/message/parse.rs:46-47,101`, never shell-expanded).
- `vacation get` and `vacation set`: v3 serves the auto-reply over JMAP or Gmail only (`run_vacation`: "this build keeps no client for it"), and no way here configures either, so both always fail. `vacation set` is also gone from `safety_notes`.
- `json-schema`: blocked at every level (above).

Standard adds sending, flagging, moving, deleting and the protocol-level `imap` and `sieve` commands. Sending is the hub's: it runs `message send` itself, with a draft the member approved, and refuses a thread's (`integrations::outward_email_cal`); `smtp` is blocked at every level.

## Variables in path arguments

Himalaya runs some path words through `shellexpand::full`, which expands `$VAR`, `${VAR}`, `${VAR:-default}` and `~` anywhere in the word: `MessageArg` (`H/src/unified/message/arg.rs:61-66`) goes through `path_parser` (`PL/src/clap/parsers.rs:7-23`), behind `message send`, `message add`, `smtp send`, `imap message save` and the maildir, mbox and pimdir `add`; so does `-c`/`--config`, which is blocked. `--log-file` is blocked too (`blocked_flags`, above). `message parse` and `attachment download -d` take a plain `PathBuf` and expand nothing.

Two runtime switches hold a caller's words:
- `runtime.blocked_arg_substrings: ["${", "$HIMALAYA_", "$NO_PROXY"]` refuses a caller's word holding any of them anywhere in it (any case), on a local run and on a proxied one (on the hub before it is sent and on the node again). `${` closes the braced mid-word forms the path check reads past: `a/.${X:-}./.${X:-}./etc/passwd` becomes `a/../../etc/passwd` only after expansion, with no variable set, and `x${HOME}` or `x${HIMALAYA_PASSWORD}` would read a variable into a path. `$HIMALAYA_` closes bare mid-word references to Himalaya's own secrets: `x$HIMALAYA_PASSWORD`, `x$HIMALAYA_ACCESS_TOKEN`, `x$HIMALAYA_OAUTH_CLIENT_SECRET` (every secret and `token_env` the manifest names starts `HIMALAYA_`, pinned by its test). `$NO_PROXY` closes the same traversal bare on an older node: a proxied run now leaves `NO_PROXY` and `no_proxy` unset, so `shellexpand` fails the call, but a node from before that change sets them to `""`, and there `a/.$NO_PROXY./etc/passwd` would become `a/../etc/passwd`. The limit this puts on mail text: a subject, body or search holding `${` (a shell or JS template), `$HIMALAYA_` or `$NO_PROXY` is refused; a bare `$` still passes (`$50`, `$1,250`, `2 seats @ $49/mo`, `^foo$`).
- `runtime.block_bare_env_vars: true`: a call from another machine or a sandbox is already refused any word naming a host path (`$HOME/x`, `${HOME}`, `~/x`, `/x`, `../x`, a rooted drive `C:\x` on any host, a drive-relative `C:x` on a Windows host), and with this switch a bare variable too (`--dir=$HOME`, `-d$HOME`, `$TMPDIR`, `$HOME.bak`), on the hub and on the node. A run on the member's own machine is not held to it, as it is not to any path check.

`runtime.args` (`--config=$XDG_CONFIG_HOME/...`) is pill's own and never checked by either switch or by the path check.

What is left: a bare `$VAR` in the middle of a word still expands in `MessageArg` when the variable is set, since mail text holds `$` too: a set, non-secret variable (`x$HOME`). An unset variable makes `shellexpand` fail the call, and a host variable passed through to the run (`LANG`, `TZ`) but empty on the host is now left unset; only a node from before that change passes it on as `""`, where `a/.$LANG./x` would become `a/../x`. On a proxied run the OS sandbox confines the paths the run can reach, and the runner and node scrub the run's secrets (those of 6 bytes or more) from what it prints, as defense in depth.

## Webhooks and listeners

None: the triggers below are polls. v3 opens no listener of its own: `TcpListener` appears in `H/src` only inside `#[cfg(test)]` fake servers.

## Triggers

Two polls every 60 s, both `envelope search`, which Read-only may run and which changes no flag. No webhook, no `IDLE`.

| Trigger | Command |
|---|---|
| `messages.new` | `himalaya envelope search --json --mailbox {param:mailbox} --sort newest-first --page-size 200 date:yesterday..` |
| `messages.search` | the same, with `( {param:query} )` before the date |

- **Shape.** `{envelopes, nextPage, total, errors}` (`H/src/unified/envelope/list.rs` `EnvelopeListOutput`), so `items_path` is `envelopes`. An envelope is `id`, `messageId`, `inReplyTo`, `flags`, `subject`, `from`, `to`, `date`, `size`, `hasAttachment` (`H/src/unified/email/envelope.rs`).
- **Why a search and not `envelope list`.** An item is new when it was not among those already read, so on a list of the newest few, one taken away brings the next older one up as new. `envelope list` is such a list, and archiving mail is everyday use. `date:yesterday..` bounds the page by the message's `Date` instead (IMAP `SENTSINCE`, a day in the machine's own zone, `query.rs`). `list` takes no filter.
- **What that misses.** A message whose own `Date` is older than yesterday (sent late, or moved in) is not passed on. With more than 200 messages since yesterday, only the newest 200 are read.
- **`id`** is the IMAP UID, unique within its mailbox. The output does not name the mailbox, so it cannot join the key; it need not, since a trigger's state is kept apart for each value of its parameters.
- **`from` and `to`** are lists, so a filter reads `from.0.email`. A flag is an object (`{raw, iana}`), which no filter can match, so `flags` is not offered.
- **The query** is one argument. Himalaya joins its words with spaces, so the parentheses keep a caller's `or` from reaching past the date. The parameter's pattern allows no parenthesis, no `$` and no open quote.
- **A failed read.** Himalaya exits 3 when it lists a page but cannot read one of its messages; the poll then fails, and says so.

## Profiles

`xdg_env`, several profiles. Each profile's config, downloads and any cache live under its own XDG folders. The `mbox` cache uses `dirs::cache_dir()` (`H/src/mbox/client.rs:78`), but the profile's config configures no mbox backend. Git is not used.

## Network

`permissions.network` lists the IMAP and SMTP servers of the three known providers. Another server reaches the member's own servers.

### A call from another machine or a sandbox (2026-12-25)

Such a call runs in the OS's own sandbox, and its only way out is Pill's proxy. Two things are declared for it:

- **`runtime.exec_helpers: ["pill-printenv"]`.** The config's secret `command` is `["{{secret_env_helper}}", "HIMALAYA_..."]` (above), and a sandboxed run may start no program its manifest does not name: without this every sign-in ended with `Spawn secret command error: Operation not permitted (os error 1)` on macOS, and was refused on Linux too. It was the system's `printenv` until 2026-12-26. Where that is one file with `env` (`coreutils` on Ubuntu 25.10 and later, BusyBox on Alpine) the call was refused, as allowing that file would allow `env`; `pill-printenv` is a file of its own on every machine. It is taken from beside `pill-node` alone, never from the `PATH`, and the sandbox is let that one file, never the folder it is in. It prints one variable of the run's own environment and starts nothing, so it is no launcher (`env` is, and stays refused). A machine whose Pill is from before it still runs the system's, and still refuses where that is `env`: update Pill there. A caller cannot choose what it prints: the config is Pill's, and `-c` is blocked.
- **`runtime.egress_ports`.** 993 (`tls`) and 587 (`smtp_starttls`), and for Another server the profile's own `imap_port` and `smtp_port`. The proxy opens these on the hosts above and the profile's own servers alone. On an IMAP port the first thing sent must be a TLS ClientHello for the server asked for. On an SMTP port only the server's greeting, one `EHLO`, `STARTTLS` and their answers pass before the same ClientHello, so a password or a message never leaves in the clear, even if the server's offer of `STARTTLS` was stripped on the way. A server on port 25, or on another port under 1024 that is not 465, 587, 993 or 995, is refused from elsewhere and still works on the machine that keeps the profile.

`proxy.url` is not needed in the config. With none, v3 reads `all_proxy`, then `https_proxy`, either case, an empty value read as unset (`pimalaya-stream 0.4.1` `src/proxy.rs` `Proxy::from_env`). Checked with the pinned Linux build against a `CONNECT` proxy, a TLS IMAP server and a STARTTLS SMTP server: `account check` sent `CONNECT imap.example.com:993` and `CONNECT smtp.example.com:587`, with `NO_PROXY` unset or empty. All it said on 587 before TLS was `EHLO [127.0.0.1]` and `STARTTLS`; the password went only inside TLS. A loopback host is never sent to the proxy.

## Advisories

OSV `crates.io/himalaya@3.0.0`: `{}`. GitHub security advisories for `pimalaya/himalaya`: `[]`. Both checked 2026-12-15.

## Notes

- Built with `rustls-ring` (no OpenSSL). Proxy and TLS overrides (`proxy.*`, `tls.*`) are not written by pill and cannot be added by a caller, because `-c` is blocked.
- `message send` and `compose … --send` save a copy to the sent mailbox unless `message.send.save-copy = false`. Gmail also keeps its own copy, so a sent message may appear twice there.

## Hardening fixes

- Read-only drops `attachment download` and `json-schema` (each writes into any folder named by `--dir`), plus `message parse` (reads any local file) and `vacation get` (no shipped way serves it). Read-only now lists 8 entries.
- `json-schema` is blocked at every unique prefix (`js` … `json-schema`) and its alias `json-schemas`, like `completion` and `manual`.
- `vacation set` is gone from `safety_notes`. `setup_url` is now the repository (https://github.com/pimalaya/himalaya), not the sample config. The Gmail step says to enter the 16-character app password without spaces, and the placeholder no longer has spaces.

## Google and Microsoft sign-in (XOAUTH2, 2026-12-18)

Himalaya v3 speaks XOAUTH2 on IMAP and SMTP and reads the access token from a command, as it reads a password (`H/config.sample.toml`: `imap.sasl.xoauth2.username`, `imap.sasl.xoauth2.token.command`, and the same under `smtp.sasl.xoauth2`). It runs no OAuth flow of its own, so pill runs it:

- **Who signs in.** The member's own OAuth client: a Google Cloud client (Desktop app, or Web application with pill's redirect addresses) or a Microsoft Entra app registration (any organization and personal accounts; a public client needs no secret). pill opens the vendor's page with PKCE `S256` and a fresh `state`, `access_type=offline&prompt=consent` for Google, and `offline_access` for Microsoft, so a refresh token is always granted.
- **What is asked for.** Google: `https://mail.google.com/` (Google offers no narrower IMAP scope). Microsoft: `https://outlook.office.com/IMAP.AccessAsUser.All` and `offline_access` at Read-only, plus `https://outlook.office.com/SMTP.Send` at Standard, so a Read-only Outlook profile cannot send even outside pill.
- **Where it is kept.** The refresh token, the client and its secret stay encrypted in the hub's key store and are never written to the machine. The machine is handed the short-lived access token alone, as `HIMALAYA_ACCESS_TOKEN`, renewed by the hub before it runs out.
- **The config.** One template serves every way: each way's `preset` names its SASL mechanism (`login` and `plain` with `HIMALAYA_PASSWORD` for an app password, exactly the lines written before; `xoauth2` with `HIMALAYA_ACCESS_TOKEN` for a sign-in). The token reaches Himalaya through `pill-printenv` alone, never the file, an argument or a shell.
- **Servers.** Google: `imap.gmail.com:993`, `smtp.gmail.com:587` (STARTTLS). Outlook and Microsoft 365: `outlook.office365.com:993`, `smtp-mail.outlook.com:587` (STARTTLS); an Outlook app password uses the same servers. `permissions.network` adds `outlook.office365.com`, `smtp-mail.outlook.com` and `smtp.office365.com`. The sign-in hosts (`accounts.google.com`, `oauth2.googleapis.com`, `login.microsoftonline.com`) are reached by the hub alone, never by the machine, so they are not listed.
- **Where the browser comes back.** Google's Desktop app clients take a loopback return alone, so the Google way pins it (`auth.oauth.redirect: loopback`): the member pastes back `http://127.0.0.1:51180/`. Microsoft's is the hub's own callback where the hub's name is a public one, else the same loopback address. The sheet shows only the address that is sent.
