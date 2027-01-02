# Nextcloud Talk: audit

Audited 2026-12-17 on 0.267.1, and again on 0.304.0 on 2026-12-30 (see "Re-audit on 0.304.0"). It reuses the server already audited and shipped for Nextcloud Files (`nextcloud-files/AUDIT.md`), with its Talk app on instead of WebDAV. Live checks ran in a clean cloud sandbox on 0.267.1 (install, dependency, CLI, advisory, MCP, setup-probe and vector checks against a mock Nextcloud: 40 of 40 harness checks pass, plus the install, `uv tool list` and wheels-only resolution checks; also 40 of 40 in a second run). An earlier run of the same harness on 0.269.0 also passed 40 of 40.

| | |
|---|---|
| Upstream | https://github.com/cbcoutinho/nextcloud-mcp-server |
| License | `AGPL-3.0-only` (PyPI metadata of both `nextcloud-mcp-server` and its `nextcloud-client` dependency) |
| Program | `nextcloud-mcp-server` (open_source_mcp, runtime `stdio_mcp`), shown as "Nextcloud Talk" |
| Pin | `uv` `nextcloud-mcp-server` at exactly `0.304.0` (Nextcloud Files' pin), `no_auto_update: true`, wheels only (`--no-build`) |
| Auth | `api_key_guided`: server address and username (fields), app password (secret); setup check `talk_list_conversations` |
| Category | `everyday_personal` / `messaging` |

## Re-audit on 0.304.0 (2026-12-30)

0.304.0 is 37 minor versions on, so the live checks ran again on it with Nextcloud Files' (its `AUDIT.md` says what changed underneath), in a clean cloud sandbox, the server started as this manifest does against a 127.0.0.1 mock Nextcloud. 71 of 71 checks pass. The sections below hold on 0.304.0 unless they name a version.

- **Same surface.** `server/talk.py`, `models/talk.py` and `nextcloud_client`'s `talk.py` are unchanged from 0.267.1, and `run --help` is word for word the same. The same 11 tools, one resource, no prompts, no listening socket.
- **All 11 tools again**, every request alice's and only to the Talk API or the capabilities. `talk_get_messages` still asks with `setReadMarker=0` and `lookIntoFuture=0`. The three reaction tools are offered only by a server whose Talk advertises `reactions`, as at 0.267.1.
- **Vectors 2 to 5 again**, with the same results and controls as below.
- **Setup check.** A wrong password, no password and a server without Talk each still fail.

## License: AGPL-3.0-only

As for Nextcloud Files: Pill never links, imports or vendors this code. uv installs the unmodified wheel from PyPI into its own tool venv, and Pill starts it as a separate process it talks to over stdio JSON-RPC.

## Why this server

Upstream registers Nextcloud Talk (the `spreed` app) as one of its apps: `AVAILABLE_APPS["talk"]` is `configure_talk_tools`, and its tools are gated on the OCS capability key `spreed` (`APP_CAPABILITY_KEY["talk"]`, both read live from the installed 0.267.1, and the same at 0.304.0). The same lockdown that closed Nextcloud Files' vectors applies unchanged, so no new runtime primitive and no `remote_mcp` work is needed. It is stdio only: no webhook, no listener, no HTTP server.

## Provenance

PyPI `nextcloud-mcp-server` 0.304.0 was published 2026-12-30. Pill installs it with `uv tool install --no-cache --no-build nextcloud-mcp-server==0.304.0`, exactly as `installer.rs` builds it. Its console script is `nextcloud_mcp_server._entry:main`, which imports and runs `cli`.

### One program, one pin

Nextcloud Files runs the same program, and a node keeps one link per program name (`<data>/integrations/bin/nextcloud-mcp-server`). Two different pins would swap the version the other integration runs on every Connect. So Talk pins exactly Files' install block, 0.304.0. Moving it is one re-audit of both integrations together, as on 2026-12-30. `audit-integrations.mjs` (`sharedProgramProblems`) and `integration_manifest.rs` (`built_ins_sharing_a_program_pin_the_same_install`) fail if built-ins sharing a program ever pin different install blocks.

| File | SHA-256 |
|---|---|
| `nextcloud_mcp_server-0.304.0-py3-none-any.whl` | `97dfe8624b5c048e8a06c86691f51b1422a61a4aaea8def71e8b2f5e16e5e81e` |
| `nextcloud_mcp_server-0.304.0.tar.gz` | `5fe9f16b5f623ca263f2ee2d484437888b2456cbcdd286dbd53b916224a965aa` |
| `nextcloud_client-0.304.0-py3-none-any.whl` (pinned `==0.304.0` by the server) | `58f609e614a039b1fa6b54ecf5ead7f791619a715e13d0f6abee581c1922f9bd` |
| `nextcloud_client-0.304.0.tar.gz` | `4af942548d8c69937499a692308d2f94b4262a7bf08a5e60e5b83caadcb52891` |

These are PyPI's published digests. `uv` checks them on install.

### Install and dependency gate (`--no-build`, no `orjson`)

A real `uv tool install --no-cache --no-build nextcloud-mcp-server==0.304.0` (uv 0.12.0, Linux x86_64, Python 3.12.3, Pill's cleared install environment with `UV_TOOL_DIR`/`UV_TOOL_BIN_DIR` in the version folder) exited 0 and installed 106 packages, all from wheels. Nothing was built from source and `orjson` is not installed. `uv tool list` then shows `nextcloud-mcp-server v0.304.0`, the check Pill's node makes.

`uv pip compile --no-build` resolves to wheels only, with no `orjson`, for Python 3.12 and 3.13 on every platform:

| Platform | Result |
|---|---|
| `aarch64-apple-darwin` (macOS arm64) | OK, 106 packages |
| `x86_64-apple-darwin` (macOS x86_64) | OK, 106 packages |
| `x86_64-unknown-linux-gnu` (Linux x86_64) | OK, 106 packages |
| `aarch64-unknown-linux-gnu` (Linux arm64) | OK, 106 packages |
| `x86_64-pc-windows-msvc` (Windows x86_64) | OK, 108 packages |

`os_support` is macOS and Linux. Windows resolves too, and is left out for how it is held there (see "Windows"). Only Linux x86_64 was run end to end. No optional extra is installed.

## Advisories

- **Moved to 0.304.0 on 2026-12-30.** Five published after the first audit cover 0.267.1, and all are fixed in 0.304.0: `GHSA-79p9-449p-77v2` (high, <= 0.302.0, fixed in 0.302.1), and `GHSA-x2cp-8fc4-m4x6` (0.301.1), `GHSA-46vf-qgrw-9845` (0.290.0), `GHSA-5r9x-8fmv-2mg8` (0.278.0) and `GHSA-hch7-54p7-9f3g` (0.278.0), all medium. Each is in the HTTP server, its management API or semantic search, none of which runs here (stdio, BasicAuth, semantic search off).
- **OSV** (`PyPI`, version `0.304.0`): `{}` for both `nextcloud-mcp-server` and `nextcloud-client`.
- **GitHub repository advisories** (`cbcoutinho/nextcloud-mcp-server`): 22 published by 2026-12-30, none covering 0.304.0. `GHSA-x88r-fhx7-52h6` lists no patched version but affects only <= 0.126.3.
- **A dependency:** `pip-audit` names one, `pillow` 13.0.0 (`CVE-2026-137940`, no fixed release yet): a crash in its `ImageMath`, which neither `nextcloud_mcp_server` nor `nextcloud_client` uses. 0.267.1 installed the same version.
- `audit-integrations.mjs --only nextcloud-talk` (online) runs the same OSV and GitHub lookups on every catalog audit and in the daily CVE workflow.

## Telemetry and updates

Unchanged from Nextcloud Files: nothing phones home, the stdio transport leaves out the Prometheus endpoint and OTel setup, and there is no self-update command. `env_overrides` holds Nextcloud Files' seven switches (`ENABLE_SEMANTIC_SEARCH`, `ENABLE_BACKGROUND_OPERATIONS`, `ENABLE_DCR`, `METRICS_ENABLED`, `PYROSCOPE_ENABLED` all `"false"`; dynaconf's `SETTINGS_FILE_FOR_DYNACONF` and `CORE_LOADERS_FOR_DYNACONF` both `""`), plus one more:

- `MCP_DISABLE_CAPABILITY_GATING: "false"` keeps upstream's capability gate on, so a server without Talk hides the Talk tools and refuses their calls ("Tool … is unavailable here"). It is the gate the setup check relies on (see below). Pill's ambient environment is cleared anyway; the override keeps it on even if a future host passed the variable through.

Pill's baseline (`DO_NOT_TRACK=1`, `NO_UPDATE_NOTIFIER=1`, `OTEL_SDK_DISABLED=1`, `DISABLE_TELEMETRY=1`) applies on top.

## Runtime pin: stdio, Talk only, BasicAuth only

`runtime.args` is `["run", "--transport", "stdio", "--enable-app", "talk", "--no-oauth"]`, Nextcloud Files' pin with `talk` for `webdav`:

- **`run`** comes first, so every caller word is read as an option of `run`, which takes no positional argument. Live: `run … worker` and `run … vector-store maintain` exit 2.
- **`--transport stdio`**: no listener. Live: the running server holds no listening socket.
- **`--enable-app talk`** registers only the 11 Talk tools. `-e`/`--enable-app` is blocked, because Click's `multiple=True` would let a caller *add* apps.
- **`--no-oauth`** forces BasicAuth. With the password missing it exits 1 before the handshake.

`blocked_flags` holds every option of `run` at 0.304.0, the same as at 0.267.1 (the live `run --help`, the same 21 as Nextcloud Files'): `--transport`/`-t`, `--host`/`-h`, `--port`/`-p`, `--enable-app`/`-e`, `--oauth`, `--no-oauth`, `--nextcloud-host`, `--nextcloud-username`, `--nextcloud-password`, `--oauth-client-id`, `--oauth-client-secret`, `--mcp-server-url`, `--oauth-scopes`, `--oauth-token-type`, `--public-issuer-url`, `--log-level`/`-l`. `--help` is the only one left open. Click takes no abbreviated long options. `blocked_subcommands` holds `["worker"]`, `["db"]` and `["vector-store"]` (new since 0.267.1), which with `run` are every command the program has. `MCP_DEPLOYMENT_MODE` stays unset, as for Nextcloud Files (single-user BasicAuth is detected from the credentials, and stdio takes no other mode).

## MCP tools (live `tools/list`, MCP `2025-06-18`)

Exactly 11 tools, all `talk_*`. No WebDAV, Notes, Mail, Calendar, Contacts, Deck, Sharing, Tables, semantic or unified-search tool leaks in:

- **Read** (`readOnlyHint: true`): `talk_list_conversations`, `talk_get_conversation`, `talk_get_messages`, `talk_list_participants`, `talk_list_reactions`
- **Write** (no `readOnlyHint`): `talk_send_message`, `talk_mark_as_read`, `talk_create_conversation`, `talk_add_participant`, `talk_react`, `talk_remove_reaction`

Also registered: one resource, `nc://capabilities`; no prompts. No tool takes a host, URL, server, credential, header or local path: the parameters are room tokens, message text and ids, limits, emoji, a room name and type, and a participant id and source.

The tools send, react and add people, so `capability_tiers` is `["standard"]` only. Pill cannot hold an MCP server's tool calls to a read-only tier, so it claims none. Standard sends as you, and agents are told to ask before each send (Pill does not hold it).

## Setup check: `talk_list_conversations`

`auth.test_mcp_tool` is `{ "name": "talk_list_conversations", "arguments": {} }`. Upstream declares it `ToolAnnotations(read_only_hint=True, open_world_hint=True)`, so Pill's MCP probe calls it (the probe refuses a test tool not listed read-only). Like Nextcloud Files' `nc_webdav_list_directory`, this proves the app password, not just the install. The harness drives the real server the way Pill's node does (`crates/node/src/integrations/mcp_probe.rs`: `initialize`, `tools/list`, the read-only check, `tools/call`, a JSON-RPC error or `isError: true` fails):

| Mock Nextcloud | Result |
|---|---|
| HTTP 200, `spreed` capability advertised | **passes**: the answer lists the mock's room |
| Every request HTTP 401 | **fails closed**: `isError: true`, "Authentication failed … (HTTP 401)" |
| Wrong app password (the mock answers 401) | **fails closed**, the same way |
| Auth works, no `spreed` capability | **fails closed**: the capability gate hides the tool, so the probe finds no `talk_list_conversations` |
| No password at all | **fails closed**: the server exits 1 before `initialize` |

When the capabilities call itself fails, upstream's gate fails open (it lists the tool). The call then reaches the Talk API, which answers 401 or 404, and the probe still fails.

## Live verification (functional, then the five vectors)

Setup, as for Nextcloud Files:

- A 127.0.0.1 mock Nextcloud: BasicAuth `alice:test-app-pw`; OCS capabilities (with or without `spreed`); the Talk OCS API (`/ocs/v2.php/apps/spreed/api/v4/room…`, `…/v1/chat/…`, `…/v1/reaction/…`); `status.php`. It logs every request.
- Separate 127.0.0.1 attacker listeners that count every TCP connection.
- The server started the way Pill's runner starts it: cleared environment, passthrough `PATH`/`HOME`/`LANG`, the profile's `XDG_*` folders, the three inputs, all eight overrides and the baseline, working folder a fresh profile folder.

Results:

1. **Functional.** All 11 tools succeed against the mock (`isError` never true). `talk_send_message` posted exactly the text given. Every request carried alice's BasicAuth and went only to the Talk API or OCS capabilities. None went to WebDAV or any other app.
2. **Vector 1, command execution.** No caller argument reaches a command (see "Runtime pin"). There is no `subprocess`, `os.system`, `os.popen`, `shell=True`, `create_subprocess`, `os.exec*`, `pty`, `eval(` or `exec(` in `server/talk.py`, `stdio.py`, `http.py`, or `nextcloud_client`'s `talk.py`/`base.py`/`ocs.py`/`http.py`.
3. **Vector 2, credential exfiltration.**
   - No tool parameter names a host, URL or credential.
   - The attacker listener got 0 connections across a full session.
   - The app password and its base64 never appear in the server's log.
   - Positive control: with `--nextcloud-host <attacker>` let through, the attacker received `Authorization: Basic …`. The harness sees exfiltration, and `blocked_flags` is what stops it.
4. **Vector 3, host files.** The Talk tools take room tokens, never paths. `../../../../etc/passwd`, `..%2f..%2fetc%2fpasswd`, `abc123/../../../cloud/user`, an absolute canary path, `abc123?format=xml`, `abc 123` and `/etc/passwd` were refused by `_validate_token` (`^[A-Za-z0-9]+$`) with **zero** Talk requests, on `talk_get_conversation`, `talk_get_messages`, `talk_send_message` and `talk_list_participants`. No local bytes came back, and the canary kept its content, size, mtime and inode.
5. **Vector 4, `$HOME` config.** A fake `$HOME` held poisoned `settings.toml`, `.secrets.toml`, `.env` and `.config/nextcloud-mcp-server/settings.toml`, each pointing `NEXTCLOUD_HOST` at an attacker, disabling a tool, and (the TOML files) including a Python file. The server listed the same 11 tools and listing worked; the attacker got 0 connections, and no include ran.
6. **Vector 5, settings files in the working folder.** `settings.toml`, `settings.local.toml` and `.secrets.toml`, each naming its own disabled tool and its own include:

   | Overrides set | Includes run | Tools | Attacker |
   |---|---|---|---|
   | both (as shipped) | none | 11 | 0 connections |
   | only `SETTINGS_FILE_FOR_DYNACONF=""` | none | 11 | 0 |
   | only `CORE_LOADERS_FOR_DYNACONF=""` | none | 11 | 0 |
   | neither (positive control) | `settings.local.toml`'s | 10 (`talk_list_reactions` removed) | 0 |

## Triggers

Read on 2026-12-26 in the 0.267.1 wheels, and unchanged in the pinned 0.304.0's, `server/talk.py`, `models/talk.py` and `nextcloud_client`'s `talk.py`:

| Trigger | Tool and arguments | Answer |
|---|---|---|
| `messages.new` | `talk_get_messages` `token`, `thread_id`, `limit` (200 at most) | `{"results": [{"id", "actorId", "messageType", "systemMessage", "message", "threadId", ...}], "count", ...}`, newest first |
| `rooms.activity` | `talk_list_conversations` | `{"results": [{"token", "type", "lastActivity", "unreadMessages", ...}], "total"}` |

- **Nothing is marked as read.** `talk_get_messages` always asks with `setReadMarker=0`, and never waits for new messages on the server (`lookIntoFuture=0`). `talk_mark_as_read` is a tool of its own, not `readOnlyHint: true`, and never polled.
- **A room's token** is letters and digits alone, as the server itself holds it to (`_validate_token`), so none can name another path.
- **Talk's own messages.** Talk writes an edit, a deletion, a reaction and a vote into the room as messages of its own, `systemMessage` saying which (`message_edited`, `message_deleted`, `reaction`, `poll_voted`; https://github.com/nextcloud/spreed, `docs/chat.md`). Each may be told by `messages.new`; a filter on an empty `systemMessage` leaves what people write.
- **`rooms.activity` watches `lastActivity`**, not the unread count, which changes when the member reads.
- **Failures** come back as `isError: true`. An unknown thread is one on Talk 23 and later; Talk 22 gives an empty page.
- **Where it runs.** On the machine that keeps the profile, on the same arguments, blocked flags and environment as a thread's session.
- **Pace.** 30 and 60 seconds.

## Windows (2027-01-02)

**Not offered on Windows.** A thread's session is always held in the system's sandbox, and there this server is expected not to answer `initialize`. It is the program `nextcloud-files` runs, at the same version, and was not run again for this: its [AUDIT](../nextcloud-files/AUDIT.md) has what was seen and why.

## Known gaps

- **Talk must be on.** Without the Talk app for the account, the setup check fails and says so ("lists no tool talk_list_conversations"). The second tip tells members.
- **An app password reaches every room of its account.** Nextcloud app passwords cannot be scoped to rooms. The safety notes ask agents to confirm sends, new rooms and invites, and tell members to use a separate account to limit what agents see.
- **TLS.** Nothing here sets `NEXTCLOUD_VERIFY_SSL` or a CA bundle. Certificates are checked with the system trust store, plus Pill's passthrough `SSL_CERT_FILE`/`SSL_CERT_DIR`.
- **Plain http.** `type: "url"` asks for an `https://` address. Upstream itself also accepts `http://`; the mock ran over plain http on 127.0.0.1.

## Checks

- argv only: `runtime.command` is the bare program name, and nothing runs through a shell.
- No webhooks: the triggers poll two read tools (above), no listener (stdio only, `--transport`/`--host`/`--port` blocked), `permissions.public_webhook` absent.
- `permissions` is omitted, as for Nextcloud Files: the server address is the member's own, so there is no fixed host list.
- No TLS downgrades: no `*_VERIFY_SSL`, `*_INSECURE` or CA-override variable is set.
- No artificial fences: the safety notes ask for care on sends, new rooms and invites, and nothing else.
- `POLICIES['dev.pill.nextcloud-talk']` in `audit-integrations.mjs` fails the audit if any of the above changes: the args, every blocked flag, the eight overrides, the setup tool, the tier list, or a host list.
