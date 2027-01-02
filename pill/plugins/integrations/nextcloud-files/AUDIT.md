# Nextcloud Files: audit

Audited 2026-12-15 on 0.267.1, and again on 0.304.0 on 2026-12-30 (see "Re-audit on 0.304.0"). It replaces the rejected rclone draft. Live checks ran in clean cloud sandboxes: install, dependency, CLI, advisory, MCP and vector checks, with the `--help` check timed (36 of 36 checks pass), plus the repository's own checks. A later run repeated everything with the two dynaconf overrides set, adding vector 5 (settings files in the working folder): 40 of 40 checks pass.

| | |
|---|---|
| Upstream | https://github.com/cbcoutinho/nextcloud-mcp-server |
| License | `AGPL-3.0-only` (PyPI metadata of both `nextcloud-mcp-server` and its `nextcloud-client` dependency) |
| Program | `nextcloud-mcp-server` (open_source_mcp, runtime `stdio_mcp`), shown as "Nextcloud Files" |
| Pin | `uv` `nextcloud-mcp-server` at exactly `0.304.0`, `no_auto_update: true`, wheels only (`--no-build`) |
| Auth | `api_key_guided`: server address and username (fields), app password (secret) |
| Category | `files_documents` / `docs_knowledge` |

## Re-audit on 0.304.0 (2026-12-30)

0.304.0 is 37 minor versions on, so the live checks ran again on it, in a clean cloud sandbox: a fresh harness started the server as this manifest does (its arguments, seven overrides and cleared environment) against a 127.0.0.1 mock Nextcloud and an attacker listener. 52 of 52 checks pass. The sections below hold on 0.304.0 unless they name a version.

- **Same surface.** `run --help` is word for word 0.267.1's. The same 29 tools, one resource, one resource template and no prompts. No listening socket. `stdio.py` and `config_validators.py` are unchanged; `server/webdav.py` changed in its log lines alone.
- **What changed underneath.** File names and URLs are kept out of the logs, and a listing is read up to 64 MiB. The rest is in the HTTP server, OAuth, semantic search and the new Lance store, which stay off.
- **Vectors 2 to 5 again.** The attacker got no connection, `..` paths were refused with no request, and planted settings files in `$HOME` and the working folder loaded nothing with both dynaconf overrides or either alone. Controls: with neither override an include ran, and with `--nextcloud-host` let through the credentials left.
- **Vector 1 again.** The same search of the same files, and of the new `_entry.py`, `dav_urls.py` and `log_safety.py`, finds nothing.
- **Setup check.** Passes with the right password; a wrong one answers `isError: true` with HTTP 401; a missing one exits 1.
- **Not repeated:** the run against a real Nextcloud server (0.267.1, under Known gaps).

## License: AGPL-3.0-only

Pill never links, imports or vendors this code. uv installs it into its own tool venv, and Pill starts it as a separate process that it talks to over stdio JSON-RPC. That is the same arrangement as Blender's Baku (`GPL-3.0-or-later`). Pill ships no modified copy. The member's node downloads the unmodified wheel from PyPI.

## Why not rclone

The first draft used rclone v1.76.1. It was rejected on four attack vectors and one usability problem:

1. **Command execution.** rclone runs `bearer_token_command` / `password_command` from a remote's config.
2. **Credential exfiltration.** A caller can give an inline remote (`:webdav,url=https://attacker,...:`) and send the stored credentials to another host. No flag or variable turns inline remotes off, and Pill's `blocked_flags` cannot see inside a positional remote string.
3. **Host files.** `copy`/`sync` take local paths, so a caller could read or write anything the node can.
4. **Host config.** rclone falls back to `~/.config/rclone/rclone.conf`.
5. **Obscured passwords.** rclone needs passwords `rclone obscure`d, and no manifest secret transform exists for that.

The alternatives weighed (`webdav4`'s `dav`, `opendal`'s `oli`, `nxcloud`) each failed on credentials UX, host-path fallbacks or maturity. `nextcloud-mcp-server` closes all four with primitives Pill already ships (`uv`, `stdio_mcp`, `runtime.args`, `blocked_flags`, `blocked_subcommands`, `auth.fields` + `auth.secrets`). The evidence is under "Live verification" below.

## Provenance

PyPI `nextcloud-mcp-server` 0.304.0 was published 2026-12-30. Upstream publishes many versions a day, and later ones were out within hours; the pin stays at the audited 0.304.0 until a re-audit moves it. Pill installs it with `uv tool install --no-cache --no-build nextcloud-mcp-server==0.304.0`, exactly as `installer.rs` builds it. Its console script is `nextcloud_mcp_server._entry:main`, which imports and runs `cli`.

| File | SHA-256 |
|---|---|
| `nextcloud_mcp_server-0.304.0-py3-none-any.whl` | `97dfe8624b5c048e8a06c86691f51b1422a61a4aaea8def71e8b2f5e16e5e81e` |
| `nextcloud_mcp_server-0.304.0.tar.gz` | `5fe9f16b5f623ca263f2ee2d484437888b2456cbcdd286dbd53b916224a965aa` |
| `nextcloud_client-0.304.0-py3-none-any.whl` (pinned `==0.304.0` by the server) | `58f609e614a039b1fa6b54ecf5ead7f791619a715e13d0f6abee581c1922f9bd` |
| `nextcloud_client-0.304.0.tar.gz` | `4af942548d8c69937499a692308d2f94b4262a7bf08a5e60e5b83caadcb52891` |

These are PyPI's published digests, re-read in the sandbox. `uv` checks them on install.

### Install and dependency gate (`--no-build`, no `orjson`)

A real `uv tool install --no-cache --no-build nextcloud-mcp-server==0.304.0` (uv 0.12.0, Linux x86_64, Python 3.12.3) exited 0 and installed 106 packages, all from wheels.

**`orjson` is not installed.** Upstream's `langsmith` replaced it with `meteorjson`. Recorded versions:

| Package | Version |
|---|---|
| `langsmith` | 0.18.4 |
| `meteorjson` | 3.13.0 |
| `nextcloud-client` | 0.304.0 |
| `mcp` | 2.4.1 |
| `dynaconf` | 3.3.5 |
| `httpx2` | 2.18.4 |
| `click` | 8.5.1 |
| `langchain-core` / `langchain-text-splitters` | 1.9.8 / 1.2.0 |

`uv pip compile --no-build` resolves to wheels only, with no `orjson`, for Python 3.12 and 3.13 on every platform below:

| Platform | Result |
|---|---|
| `aarch64-apple-darwin` (macOS arm64) | OK, 106 packages |
| `x86_64-apple-darwin` (macOS x86_64) | OK, 106 packages |
| `x86_64-unknown-linux-gnu` (Linux x86_64) | OK, 106 packages |
| `aarch64-unknown-linux-gnu` (Linux arm64) | OK, 106 packages |
| `x86_64-pc-windows-msvc` (Windows x86_64) | OK, 108 packages |

`os_support` is macOS and Linux. This check passes for Windows too, which is left out for how it is held there (see "Windows"). Only Linux x86_64 was run end to end.

The optional extras (`documents`, `semantic`, `postgres`, `observability`) are not installed. So there is no PDF/Office parsing subprocess, no vector store, no Postgres worker and no Pyroscope agent.

## Advisories

- **Moved to 0.304.0 on 2026-12-30.** Five published after the first audit cover 0.267.1, and all are fixed in 0.304.0: `GHSA-79p9-449p-77v2` (high, <= 0.302.0, fixed in 0.302.1), and `GHSA-x2cp-8fc4-m4x6` (0.301.1), `GHSA-46vf-qgrw-9845` (0.290.0), `GHSA-5r9x-8fmv-2mg8` (0.278.0) and `GHSA-hch7-54p7-9f3g` (0.278.0), all medium. Each is in the HTTP server, its management API or semantic search, none of which runs here (stdio, BasicAuth, semantic search off).
- **OSV** (`PyPI`, version `0.304.0`): `{}` for both `nextcloud-mcp-server` and `nextcloud-client`.
- **GitHub repository advisories** (`cbcoutinho/nextcloud-mcp-server`): 22 published by 2026-12-30, none covering 0.304.0. `GHSA-x88r-fhx7-52h6` lists no patched version but affects only <= 0.126.3.
- **A dependency:** `pip-audit` names one, `pillow` 13.0.0 (`CVE-2026-137940`, no fixed release yet): a crash in its `ImageMath`, which neither `nextcloud_mcp_server` nor `nextcloud_client` uses. 0.267.1 installed the same version.
- `audit-integrations.mjs --only nextcloud-files` (online) runs the same OSV and GitHub lookups on every catalog audit and in the daily CVE workflow.

## Telemetry and updates

- Nothing phones home. A search of the installed `nextcloud_mcp_server` and `nextcloud_client` for `posthog`, `sentry_sdk`, `mixpanel`, `segment.io`, `amplitude` and `pypi.org/pypi` found nothing.
- The stdio transport leaves out the Prometheus endpoint and OTel tracing setup (`stdio.py`).
- `env_overrides` turns the remaining switches off: `ENABLE_SEMANTIC_SEARCH`, `ENABLE_BACKGROUND_OPERATIONS`, `ENABLE_DCR`, `METRICS_ENABLED` and `PYROSCOPE_ENABLED`, all `"false"`. Pill's baseline (`DO_NOT_TRACK=1`, `NO_UPDATE_NOTIFIER=1`, `OTEL_SDK_DISABLED=1`, `DISABLE_TELEMETRY=1`) applies on top.
- It also sets dynaconf's own `SETTINGS_FILE_FOR_DYNACONF` and `CORE_LOADERS_FOR_DYNACONF` to `""`, so no settings file is ever read (see "Settings files: closed").
- There is no self-update command. Upgrades come only from a new pinned version here.

## Runtime pin: stdio, Files only, BasicAuth only

`runtime.args` is `["run", "--transport", "stdio", "--enable-app", "webdav", "--no-oauth"]`:

- **`run`** comes first, so every caller word is read as an option of `run`. `run` takes no positional arguments. Live: `run … worker`, `run … db upgrade` and `run … vector-store maintain` exit 2 with "Got unexpected extra argument(s)".
- **`--transport stdio`** means no listener. `streamable-http` / `http` would bind uvicorn on `--host`/`--port`.
- **`--enable-app webdav`** registers only the Files tools. The option is a Click `multiple=True`, so a caller's `-e notes` would *add* Notes on top. That is why `-e` / `--enable-app` are blocked.
- **`--no-oauth`** forces BasicAuth. It exits if username or password is missing.

### Deployment mode (why `MCP_DEPLOYMENT_MODE` is not set)

Setting `MCP_DEPLOYMENT_MODE=single_user_basic` was considered. `runtime.env_overrides` takes opt-out values only (`check_env_override`), so the manifest leaves it unset. It is not needed:

- `detect_auth_mode` (`config_validators.py`) returns `SINGLE_USER_BASIC` when username and password are both set.
- `get_stdio_mcp()` (`stdio.py`) refuses to start in any other mode.

Live, with a cleared environment:

| Setup | Result |
|---|---|
| Host, username and password set, `MCP_DEPLOYMENT_MODE` unset | Starts in single-user BasicAuth; exits 0 when stdin closes |
| Password missing | Exit 1: "--no-oauth flag set but NEXTCLOUD_USERNAME or NEXTCLOUD_PASSWORD not set" |
| `MCP_DEPLOYMENT_MODE=login_flow` injected, credentials set | Exit 1: "Configuration validation failed for login_flow mode: NEXTCLOUD_USERNAME should not be set … NEXTCLOUD_PASSWORD should not be set" |

`POLICIES['dev.pill.nextcloud-files']` in `audit-integrations.mjs` fails the audit if `MCP_DEPLOYMENT_MODE` is ever added.

### Blocked flags and subcommands

`blocked_flags` holds every option of `run` at 0.304.0 (the same as at 0.267.1), as listed by the live `run --help`:

- **Transport and listener:** `--transport`/`-t`, `--host`/`-h`, `--port`/`-p`
- **Apps:** `--enable-app`/`-e`
- **Auth mode:** `--oauth`, `--no-oauth`
- **Server and credentials:** `--nextcloud-host`, `--nextcloud-username`, `--nextcloud-password`
- **OAuth:** `--oauth-client-id`, `--oauth-client-secret`, `--mcp-server-url`, `--oauth-scopes`, `--oauth-token-type`, `--public-issuer-url`
- **Logs:** `--log-level`/`-l`

`--help` is the only one left open. Click gives `-h` to `--host`, so `--help` has no short form.

How the rules match:

- Long flags match by name before `=`, in any ASCII case.
- One-letter flags also match inside clusters (`-te`, `-tstdio`, `-lwarning`).
- Click does not accept abbreviated long options. Live: `--transp`, `--nextcloud-h` and `--enable` all exit 2 with "No such option". So no abbreviations need blocking, unlike EdgarTools' argparse.
- `--` hides nothing.

Pill's own pinned `--transport`, `--enable-app` and `--no-oauth` are the manifest's and are never refused.

`blocked_subcommands` holds `["worker"]` (the ingest worker), `["db"]` (Alembic migrations, including `db migrate`, which writes files) and `["vector-store"]` (new since 0.267.1: builds and maintains a Lance search index). With `run`, they are every command the program has. Because `run` is pinned first, none is reachable through `run` anyway (Click exits 2). The entries keep them refused if the pin ever changes.

`nextcloud_files_integration.rs` checks all of this against the shipped manifest.

### Settings files: closed

Upstream configures itself through dynaconf. By default it reads `./settings.toml`, `./settings.local.toml` and `./.secrets.toml` from its working folder, or the file `NEXTCLOUD_MCP_SETTINGS_FILE` names (`_resolve_settings_files` in `config.py`). A `dynaconf_include` in any of them runs a Python file. A planted file could therefore run code, or quietly change settings the environment does not set (`MCP_DISABLED_TOOLS`, `EXCLUDED_TAGS`, `NEXTCLOUD_VERIFY_SSL`, …).

The manifest closes this itself, with two of dynaconf's own opt-outs in `runtime.env_overrides`:

- `SETTINGS_FILE_FOR_DYNACONF: ""`: no settings file.
- `CORE_LOADERS_FOR_DYNACONF: ""`: no file loaders at all (TOML, YAML, INI, JSON, Python), so no include can load either.

It does not rely on where the server is started. No Pill host runs `stdio_mcp` servers yet: the hub refuses to run one as a one-off program (`crates/hub/src/integrations/planning.rs`), and the stdio-MCP host that will start them is unwritten. So the manifest closes the hole ahead of hosting instead of depending on that host's future working folder. `NEXTCLOUD_MCP_SETTINGS_FILE` stays unset: it names a path, not an opt-out, and upstream fails if the file is missing.

Live proof (vector 5 below): with both overrides set, planted settings files in the working folder have no effect. Each override alone is also enough. Without either, `settings.local.toml` loaded, its include ran, and its `MCP_DISABLED_TOOLS` removed a tool. `POLICIES['dev.pill.nextcloud-files']` fails the audit unless both are `""`.

## MCP tools (live `tools/list`, MCP `2025-06-18`)

29 tools, all `nc_webdav_*`:

- **Read:** `list_directory`, `read_file`, `grep_file`, `view_image`, `download_file`, `search_files`, `find_by_name`, `find_by_type`, `find_by_tag_name`, `list_favorites`, `list_comments`, `list_trash`, `list_versions`, `read_version`, `diff_versions`, `list_tags`, `get_file_tags`
- **Write:** `write_file` (fail-closed: never overwrites without `if_match`), `edit_file`, `create_directory`, `delete_resource` (`destructiveHint`), `move_resource`, `copy_resource`, `create_comment`, `restore_from_trash`, `restore_version`, `set_version_label`, `tag_file`, `untag_file`

There are no Notes, Mail, Calendar, Contacts, Talk, Deck, Sharing, Tables or Semantic tools. Also registered:

- one resource, `nc://capabilities`;
- one resource template, `nc://Files/{file_id}/{etag}` (`download_file`'s link), which re-checks access on every read;
- no prompts.

The tools write, move and delete, so `capability_tiers` is `["standard"]` only. Pill cannot enforce a read-only tier on an MCP server's tool calls, so it claims none.

## Live verification (the four rclone vectors, plus settings files)

Setup:

- A 127.0.0.1 mock Nextcloud: BasicAuth `alice:test-app-pw`; `PROPFIND`/`GET`/`PUT`/`MKCOL`/`DELETE` under `/remote.php/dav/files/alice/`; DAV principal discovery; OCS; `status.php`.
- Separate 127.0.0.1 attacker listeners that count every TCP connection.
- The server is started the way Pill's runner starts it: cleared environment, passthrough `PATH`/`HOME`/`LANG`, the profile's `XDG_*` folders, the three inputs, all seven overrides (five `"false"`, two dynaconf `""`) and the baseline, working folder = a fresh test profile folder.

Results:

1. **Functional + scoping.** `initialize`, `tools/list`, then real `tools/call`:
   - `nc_webdav_list_directory("Documents")` listed `hello.txt`.
   - `nc_webdav_read_file("Documents/hello.txt")` returned its exact text.
   - `nc_webdav_write_file("Documents/new.txt")` created it on the mock, with byte-exact content.
   - Every request carried alice's BasicAuth header.
   - Every request went to alice's DAV home, apart from one `PROPFIND /remote.php/dav/` per session to the same server. That request is `current-user-principal` discovery and carries no caller input.
2. **Vector 1, command execution.** No caller argument reaches a command (see "Blocked flags").
   - No `subprocess`, `os.system`, `os.popen`, `shell=True`, `create_subprocess`, `os.exec*`, `pty`, `eval(` or `exec(` in `stdio.py`, `server/webdav*.py`, `http.py`, or `nextcloud_client`'s `webdav.py`/`base.py`/`http.py`.
   - The only subprocess in the package is the PDF-parse isolation of the uninstalled `documents` extra.
3. **Vector 2, credential exfiltration.**
   - No tool schema has a host, URL, server, endpoint, credential, token, header or local-path parameter. The parameters are paths, contents, queries, tags, ids and limits.
   - The attacker listener got 0 connections across the session.
   - The app password and its base64 never appear in the server's logs.
   - Positive control: with `--nextcloud-host <attacker>` let through, the attacker received the BasicAuth header (2 connections). The harness sees exfiltration, and `blocked_flags` is what stops it.
4. **Vector 3, host files.** Paths tried with `nc_webdav_read_file`, `nc_webdav_list_directory` and `nc_webdav_delete_resource`:
   - `../../../../tmp/pill_nc_canary_<rand>.txt`, `..\..\..\..\etc\passwd` and `Documents/../../bob/secret.txt` were refused ("Path may not contain '..' segments") with **zero** HTTP requests. `_reject_path_traversal` in `nextcloud_client/webdav.py` guards the one place every DAV path is built, and folds `\` to `/` first.
   - `/etc/passwd`, the canary's absolute path and its relative form only ever became `PROPFIND`/`GET`/`DELETE` under `/remote.php/dav/files/alice/…`, which got 404 from the mock.
   - No local bytes came back: no sentinel, no `root:x:0:0`.
   - The canary kept its content, size, mtime and inode.
5. **Vector 4, `$HOME` config.** A fake `$HOME` held poisoned `settings.toml`, `.secrets.toml`, `.env`, `.config/rclone/rclone.conf`, `.rclone.conf` and `.config/nextcloud-mcp-server/settings.toml`. Each pointed `NEXTCLOUD_HOST` at an attacker listener, and the TOML files carried a `dynaconf_include` of a Python file.
   - The server talked only to the legit mock (same 29 tools, listing worked).
   - The attacker got 0 connections, and no include ran.
   - Upstream never reads settings from `$HOME`: only from `NEXTCLOUD_MCP_SETTINGS_FILE` or `./settings.toml`, `./settings.local.toml` and `./.secrets.toml` in its working folder (dynaconf with `load_dotenv=False`), and the overrides turn those off too.
6. **Vector 5, settings files in the working folder.** The working folder held all three of the following. Each file named its own disabled tool and its own include marker, so it would show which file loaded.
   - `settings.toml`, with `[default]`, `[development]` and `[global]` sections, pointing `NEXTCLOUD_HOST` at an attacker, setting `MCP_DISABLED_TOOLS`, and including an absolute and a relative (`poison_settings_rel.py`, beside it) Python file;
   - `settings.local.toml`, the same with its own include;
   - `.secrets.toml`, the same with its own include.

   Results:

   | Overrides set | Includes run | Tools | list/read/write | Attacker |
   |---|---|---|---|---|
   | both (as shipped) | none | 29, none missing | succeed | 0 connections |
   | only `SETTINGS_FILE_FOR_DYNACONF=""` | none | 29 | succeed | 0 |
   | only `CORE_LOADERS_FOR_DYNACONF=""` | none | 29 | succeed | 0 |
   | neither | `settings.local.toml`'s include | 28 (`nc_webdav_list_tags` removed) | succeed | 0 (env wins for `NEXTCLOUD_HOST`) |

## Triggers

Read from the source at 0.267.1 (`nextcloud_mcp_server/server/webdav.py`, `models/webdav.py`, and `nextcloud_client/webdav.py`), 2026-12-26. At the pinned 0.304.0 the models are unchanged, and the other two differ in log lines and in how large an answer they read. Both tools were run on 2026-12-30 against the mock, never a live server.

| Trigger | Tool | Every | Reads |
|---|---|---|---|
| `files.changed` | `nc_webdav_list_directory` `{path}` | 120 s | `files`, told apart by `path`; watches `etag` |
| `file.comment_added` | `nc_webdav_list_comments` `{path, limit: 50}` | 60 s | `results`, newest first, each with its `id` |

- **They only read** (`read_only_hint=True` in the source). A failure is raised, so it comes back `isError: true`.
- **One folder's own list.** A folder in it carries an `etag` that moves when anything inside does, so it reads as `changed`, without saying what changed.
- **A rename or a move** is one `removed` and one `added`: a file is known by its path.
- **At most 1,000 entries** in a folder, Pill's limit for a watched list. In a larger one the poll fails and says so.
- **A page can shift.** Each poll reads the 50 newest comments (`file.comment_added`) and passes on any it had not seen. With more than 50, deleting one of them brings an older one into the page, and it reads as new.
- **No webhook.** Pill asks; nothing listens.

## Windows (2027-01-02)

**Not offered on Windows.** A thread's session is always held in the system's sandbox, and there this server never answers `initialize`. Checked on Windows 11 Pro 26H2 as a standard user, with the pinned version, held in an AppContainer after the administrator setup: it was still starting each time its 15 seconds were up.

Two things are against it. It is large: 13,671 files once compiled, which took about 5 seconds to open to a session, and with nothing holding it the server needs about 7 more to answer. Six seconds after it started, its stack showed it still loading its own modules. And it runs on Python's `asyncio`, which opens a connection to itself over `127.0.0.1` for every event loop on Windows. Pill's filters for a server that needs the network stop that connection, as they stop every other to this machine's own addresses, and Python waits on it for good. That was seen in the stacks of four other Python servers (the [Telegram audit](../telegram/AUDIT.md) has the detail), not in this one's, which was not caught that far along. Offer it again once Python makes that pair without the network, or the node can hold a program that does this, and it answers in time.

## Known gaps

- **Setup proves the password with one read.** `auth.test_mcp_tool` is `{ "name": "nc_webdav_list_directory", "arguments": {} }` and `test_args` is left out, as for Nextcloud Talk. Upstream lists the tool with `readOnlyHint: true` and no required arguments, so Pill's MCP probe calls it (the probe refuses a test tool not listed read-only).
  - Live, 0.267.1 against a fresh Nextcloud 30.0.17 server: the right app password lists the home folder (`HTTP 207`, a `success: true` answer); a wrong password answers `isError: true` with `Authentication failed … (HTTP 401)` in about 2 s; an address that does not resolve answers `isError: true` (`could not reach Nextcloud`) after its retries, about 12 s.
  - A missing password fails before the server starts: the node refuses a profile missing a secret its way in requires.
  - `setup_note` says Connect checks the password by listing the member's files ("Connect checks your password by listing your files.").
- **Tag filters are not set.** Upstream's `EXCLUDED_TAGS` / `ALLOWED_TAGS` fence files off by system tag, but they are server settings that Pill does not expose. The app password reaches every file of its account.
  - The safety note tells agents to confirm deletes and overwrites.
  - It also tells members to use a separate Nextcloud account to limit what agents can see.
  - Nextcloud app passwords cannot be scoped to a folder.
- **TLS.** Nothing here sets `NEXTCLOUD_VERIFY_SSL` (Pill's validators refuse any `*VERIFY_SSL*` name) or a CA bundle. Certificates are checked with the system trust store, plus Pill's passthrough `SSL_CERT_FILE`/`SSL_CERT_DIR`.
- **Plain http.** `type: "url"` asks for an `https://` address. Upstream itself also accepts `http://`; the mock ran over plain http on 127.0.0.1.

## Checks

- argv only: `runtime.command` is the bare program name, and nothing runs through a shell.
- No webhooks: no listener (stdio only, `--transport`/`--host`/`--port` blocked), `permissions.public_webhook` absent.
- `permissions` is omitted, as for OpenBao: the server address is the member's own, so there is no fixed host list.
- No TLS downgrades: no `*_VERIFY_SSL`, `*_INSECURE` or CA-override variable is set.
- No artificial fences: the safety notes ask for care on deletes and overwrites, and nothing else.
