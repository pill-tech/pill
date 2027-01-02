# Telegram: audit

Audited 2026-12-17 at 3.5.33, and moved to 3.5.93 on 2026-12-31: see "3.5.33 to 3.5.93". The first audit's live checks ran in a clean cloud sandbox: install with the manifest's constraints, provenance, advisory, MCP, setup-probe and vector checks: 32 of 32 harness checks pass, plus the install, `uv tool list` and build-source checks; the 5-platform resolution matrix ran in a separate sandbox run. An earlier run (31 of 31) had five overrides and no constraints. A first run found that `TELEGRAM_SERVER_ROOTS_ONLY` does nothing without server roots (see "Host files"). It has since been dropped.

| | |
|---|---|
| Upstream | https://github.com/chigwell/telegram-mcp |
| License | `Apache-2.0` (its `LICENSE` and the installed package's metadata) |
| Program | `telegram-mcp` (open_source_mcp, runtime `stdio_mcp`), Telethon over MTProto |
| Pin | `uv`, `telegram-mcp` 3.5.93, built from commit `5d1c740ce810a4e4d43d2302c43b9af63c542f2c` of `https://github.com/chigwell/telegram-mcp.git` (tag `v3.5.93`), `allow_scripts: true`, `no_auto_update: true`, with `python-socks==3.2.2` beside it |
| Auth | Two ways in. `telegram_login` (first): `qr_code` with `telegram_auth`, the node's own sign-in by a QR or a phone number and code, on Pill's own Telegram app: it asks for nothing. `session_string` (and every profile from before, `auth.legacy_provider`): `api_key_guided`, API ID (field), API hash and session string (secrets). Setup check for both: `get_me` held to `{ "type": "user" }` |
| Category | `everyday_personal` / `messaging` |

## Pill never gets access to user data

The owner's rule for this integration (2026-12-22): *"As long as we never get access to user data or can get access to [it]"*. It holds by construction, and a change that breaks any clause below is refused in review.

### No Pill server in the sign-in or the data path

- Every MTProto connection (the QR token, the phone code, the cloud password's SRP check, `get_me`, and every MCP tool call) is opened by a process on the member's own machine, straight to Telegram's data centres. There is no Pill server or relay in between, and nothing in the driver or the manifest names one. The sign-in's Telethon is given no `proxy` and no `connection`.
- A session held in the machine's own sandbox goes through one local hop: the node's own proxy, on that machine's loopback, made for that run alone. It opens a plain tunnel to Telegram's published addresses and passes the encrypted bytes on as they are (see "Network"). It is part of the member's own node, not a server of Pill's, and holds no key to what it carries.
- What the member types to sign in (phone number, code, cloud password) goes from their screen to their own hub, then to their own machine, and is handed to the sign-in on stdin. The hub checks its size and shape, passes it on and drops it: never recorded, logged, kept for a replay, or said back in an answer or an error (`integration.owner_step_input`).
- An API hash and a session string pasted the other way take the path of every integration's secrets (`integration.profile_secret_set`): through the hub once, unrecorded, to be sealed on the member's machine. No sign-in is given them.
- With the optional `pill.link` remote relay on, the line between a screen and the member's own hub crosses that relay as ciphertext, under keys the relay never sees (`SECURITY.md`, Remote relay). Telegram's own traffic never crosses it.

### The session stays on the member's machine

- The result of a sign-in is a Telethon `StringSession`: the whole account. The driver holds it in memory alone (`TelegramClient(StringSession(), …)`: no `.session` file, no `.env`), and says it once, on a pipe to the node.
- The node seals it in `<data>/integrations/secrets/telegram/<profile>.json` (`0600`, in a `0700` folder, written beside and moved into place), with the profile's other secrets. It goes nowhere else: not to the hub, a screen, a log or an error.
- A run gets it in its environment alone, and it is scrubbed from all the run says, in every encoding the node knows.
- Pill Technologies OÜ never has it and has no way to ask for it: no wire message carries it from a node (`ProfileSecretsStatus` says which secrets are kept, never a value).

### What an API ID and API hash are

Telegram requires every client to say which *application* it is, by an `api_id` and `api_hash` from my.telegram.org. Telegram Desktop, Unigram and every other client ships its own. They name the app in Settings, Devices; they are not a key to any account.

- **What they give whoever registered the app: nothing of its users.** An account is opened by an authorization key that the member's machine and Telegram's data centre agree between themselves at sign-in (MTProto's key exchange) and that the registrant never sees. Telegram offers the registrant no call that lists an app's users, reads their sessions or keys, or reads or intercepts a message.
- **What they give whoever copies them:** the ability to name another client as this app. An official `pill-node` holds them, so they can be read out of it, as they can out of Telegram Desktop. They still open no account without that account's own QR scan, code or password.
- **The real risk is availability.** Telegram may limit or block an app it thinks is misused (`API_ID_PUBLISHED_FLOOD`), for everyone who signs in with it. The way on is the pasted session string, which is made with an app of the member's own.
- **`telegram_login` uses Pill's app alone** (the owner's decision, 2026-12-23). It takes no API ID or hash from the member: the manifest declares none, so the hub refuses one given as a value or a secret, and the node reads none from a profile. An app of the member's own belongs to `session_string`, where its hash is a secret kept with their profile and Pill's is not used.
- Pill's own are never in this repository, on the wire, or kept with a profile. A build is given them (`PILL_TELEGRAM_API_ID`, `PILL_TELEGRAM_API_HASH`, from the release's own secret store). A node built without them, from source, reads the same two from its environment, once, and takes them out of it; one built with them never looks there. A node with neither refuses the sign-in and says an official build is needed. `POLICIES['dev.pill.telegram']` fails the audit if the manifest ever holds one.

## The node's own sign-in (`telegram_auth`)

`crates/node/src/integrations/telegram_auth.rs` and its driver, `telegram-auth-driver.py`. The driver follows upstream's `session_string_generator.py` (the same at the pinned commit but for how it adds to a `.env`), without its terminal, its `load_dotenv()` or its offer to write a `.env`.

| | |
|---|---|
| Runs on | the Python of this machine's own telegram-mcp install (`<install>/tools/telegram-mcp/bin/python`), so the audited Telethon and nothing else. Never another copy on the `PATH`. Its folder is held inside the install by its real path |
| Started as | `python -I -B -u <driver>`: isolated (no `PYTHON*` variable, user site or working folder on the import path), no bytecode written, in an empty folder removed after, with an environment of the node's own that holds nothing of the profile's |
| The driver file | written by the node under a name with its SHA-256 in it, read-only, checked byte for byte before each use |
| Given | Pill's API ID and API hash, and the mode, then each answer, a JSON line each on stdin. Never in arguments, environment or a file |
| Says | five events, a JSON line each on stdout. The node reads each strictly and shows only what a screen draws: a QR's address (exactly `tg://login?token=` and 8 to 256 of `A-Za-z0-9_-`) or a prompt's words, cleaned and bounded. Anything else ends the sign-in and is never quoted. stderr is dropped |
| Ends | in a process group of its own: ended whole (`SIGTERM`, then `SIGKILL`) when called off, out of time (15 minutes) or unwatched (5 minutes). The driver also ends when the node goes away |
| QR | made again when it runs out, 10 times, then the sign-in expires. A scan that lands as the QR is made again is taken. Drawn to be scanned, never opened as a link: Telegram's own apps take a login token only from their scanner, and warn of one opened any other way |
| Phone | 3 tries at the number and at the code; a code that ran out is sent again twice; says where Telegram sent it |
| Cloud password | asked for with the account's own hint, again when wrong. Telegram's own flood wait is the limit. Typed in Pill's sealed field (covered, never offered to a browser or password manager, never held outside the field) and sent to the letter, its own spaces at both ends too: only line breaks go |
| Flood waits | said ("wait 5 minutes"), never slept through (`flood_sleep_threshold: 0`) |
| Not kept | a bot, or a sign-in that did not finish, is logged out at Telegram again, so nothing is left in Settings, Devices. One called off after it signed in but before it was kept is not sealed; the member may see it in Devices, and the sheet says so where the check after a sign-in fails |
| Sign-out | forgets the session on this machine and ends the running server. Telegram lists it until the member ends it in Settings, Devices |

A thread may start a sign-in for its owner and hand over the phone number or code the owner gives it, both of which stay in that thread's transcript. It is refused a cloud password, and never told the password's hint, for the same reason.

### Offered by every hub, unless it is told to leave it out

It was to stay on Pill's preview release track until real accounts had signed in with it, by QR and by phone, with a cloud password and without. **That soak has not been run.** Pill's owner, told so, waived it as a condition for public releases on 2026-12-24 at 09:36 UTC. The four sign-ins are still owed, as a check after launch (see "Known gaps").

A hub offers this sign-in with nothing told, on the public release track and the preview one. `-telegram_in_app_login` in `PILL_HUB_FEATURES` or `PILL_FEATURES` turns it off. A hub that offers it says `feat:telegram_in_app_login` in its welcome. One that does not serves Telegram with the one way in from before (a pasted session string, word for word), refuses to start a `telegram_login` or to make a profile of one, and runs every profile kept as it did.

The app draws the sign-in only where the hub says so, so an app newer than its hub never sends a way in that hub refuses. An app older than its hub is served the one way in it knows: the catalog gives the sign-in only to a screen that says it draws it (`draws`). A thread draws nothing and is given it wherever the hub offers it, since it starts the sign-in with its own tools. This manifest keeps both ways all the same: the audit and the matrix read them here.

Tested with a stand-in Telethon, never a real account: the driver alone (`telegram_auth/driver_test.py`), the node running it whole (`telegram_auth/tests.rs`), the hub (`integrations_proxy.rs`), and page, hub and node together (`client/app/test/integrations-telegram-signin-e2e.test.mjs`). They look for every typed value and the session in each file the hub, the node and the device keep.

## Network: Telegram's own addresses, and nothing else

Telethon dials Telegram's data centres by IP address, not by host name, and MTProto is not TLS. So `permissions` names no host (`permissions.network` is absent) and lists address ranges in `permissions.network_cidrs`: the 14 that Telegram publishes at https://core.telegram.org/resources/cidr.txt, copied whole on 2026-12-25.

| IPv4 | IPv6 |
|---|---|
| `91.108.56.0/22` | `2001:b28:f23d::/48` |
| `91.108.4.0/22` | `2001:b28:f23f::/48` |
| `91.108.8.0/22` | `2001:67c:4e8::/48` |
| `91.108.16.0/22` | `2001:b28:f23c::/48` |
| `91.108.12.0/22` | `2a0a:f280::/32` |
| `149.154.160.0/20` | |
| `91.105.192.0/23` | |
| `91.108.20.0/22` | |
| `185.76.151.0/24` | |

A session the machine holds in its own sandbox has no network but the node's proxy on the loopback:

- **How it gets there.** The node sets `TELEGRAM_PROXY_TYPE=http`, `TELEGRAM_PROXY_HOST=127.0.0.1`, `TELEGRAM_PROXY_PORT` and `TELEGRAM_PROXY_RDNS=0` (with `TELEGRAM_PROXY_USERNAME` and `TELEGRAM_PROXY_PASSWORD` where the proxy asks for them), which upstream reads in `telegram_mcp/runtime.py` (`_build_proxy_for_label`) and hands to Telethon. Upstream takes a second set per account, by suffix (`TELEGRAM_PROXY_TYPE_<LABEL>`). The node clears every `TELEGRAM_PROXY_*` first, and no manifest, profile or secret may name one, so nothing points the server at another proxy or an MTProxy.
- **What the proxy opens.** `CONNECT` on port 443 to an address inside one of the ranges, dialed as given with no name looked up, then the bytes both ways. An address outside them, another port, a private or loopback address, an IPv4 address written as IPv6, a host name, and any plain `http://` or whole `https://` request are refused.
- **What it adds: `python-socks==3.2.2`** (`install.with`). Telethon speaks to a proxy through it, and upstream refuses a proxy without it (its own `proxy` extra). Apache-2.0, pure Python, no dependencies on Python 3.12, no known advisory. Its `CONNECT` puts an IPv6 address in brackets.
  - Wheel `python_socks-3.2.2-py3-none-any.whl`, SHA-256 `e0d464617bc24fb9511cf668ce67ea87efdcfec19d60ac149ad301065058f443`. The hash is recorded here so an audit can check the published file against it. It is not enforced when Pill installs: uv's `--with` pins the exact version, not a hash.

Not run against a real account yet: the proxy is tested with a stand-in for a data centre that speaks bytes that are not TLS.

## Why a git source

PyPI's `telegram-mcp` is an unrelated project (0.6.3, another author). Upstream never published there. Its own `telegram_mcp/install_guard.py` refuses to start unless the installer recorded a direct git or file source (PEP 610 `direct_url.json` with `vcs_info`). So this integration needed commit-pinned git sources in Pill's `uv` installer (`install.git_url` + `install.git_rev`):

- `git_rev` is a full 40-hex commit SHA. Never a branch or tag, which can move.
- `git_url` is a plain public `https://` address and must be the manifest's `upstream_repo`. The node fetches it, so the Rust validator holds it as an address Pill is sent to (`check_runtime_public_https`: no private, loopback or link-local address, no `*.local`, `*.internal`, `*.home.arpa` or single-label host). `audit-integrations.mjs` checks the `upstream_repo` match offline.
- `version` must be the upstream tag whose commit is `git_rev`. A node keeps an install by `<id>/<version>`, and `uv tool list` reads only the version, so a new commit always comes with a new version. Online, `audit-integrations.mjs` resolves `v3.5.93` (an annotated tag, dereferenced) and fails unless it is `5d1c740ce810a4e4d43d2302c43b9af63c542f2c`. Putting the commit in the node's install identity is planned.
- `allow_scripts` must be `true`: uv builds the checkout, so the install can never claim to be wheels-only.
- Built-ins only: a custom manifest is refused by the schema, the Rust validator, `build_manifest_install_plan` and the hub's `plan_install`.

Pill installs it with `uv tool install --no-cache --python 3.12 --constraints <install_dir>/constraints.txt --with python-socks==3.2.2 'telegram-mcp @ git+https://github.com/chigwell/telegram-mcp.git@5d1c740ce810a4e4d43d2302c43b9af63c542f2c'` and checks it with `uv tool list`, as `installer.rs` plans.

### Dependency bounds and platforms

Upstream's own requirements have floors but no ceilings (`telethon>=1.45.0`, `mcp[cli]>=1.30.0,<2`, `python-dotenv>=1.2.2`, …). `install.constraints` caps the major versions the audit rests on: `telethon>=1.45,<2` (Telethon 2 is a rewrite of its API), `mcp>=1.30,<2`, and `python-dotenv>=1.2.2,<2` (the floor that honours `PYTHON_DOTENV_DISABLED`). Constraints only bound what the package installs anyway.

`install.constraints` also holds `cryptography>=50`, as InBody's does. `mcp` 1.x pulls in `cryptography` through `pyjwt[crypto]`, and `cryptography` ships no Intel Mac wheel after 48.0.1, which OSV flags. The floor keeps every platform on a safe version. The cost is that an Intel Mac would have to build `cryptography` from source (`allow_scripts` lets uv try), which needs a Rust toolchain and usually stops, so a tip says "Not on Intel Macs yet".

`uv pip compile` was run on the pin with these constraints (uv 0.14.0). Then every resolved pin except `telegram-mcp` (the git build) and `pyaes` (sdist-only, pure Python) is checked for a wheel with `--no-build --no-deps`:

| Platform | Python 3.12 and 3.13 |
|---|---|
| `aarch64-apple-darwin` (macOS arm64) | resolves, 45 packages; every other pin a wheel |
| `x86_64-apple-darwin` (macOS x86_64) | resolves, 45 packages; no wheel of `cryptography` 51.0.1 (expected, see above) |
| `x86_64-unknown-linux-gnu` (Linux x86_64) | resolves, 45 packages; every other pin a wheel |
| `aarch64-unknown-linux-gnu` (Linux arm64) | resolves, 45 packages; every other pin a wheel |
| `x86_64-pc-windows-msvc` (Windows x86_64) | resolves, 47 packages; every other pin a wheel |

Everywhere: `telethon` 1.46.0, `mcp` 1.30.0, `python-dotenv` 1.2.5, `cryptography` 51.0.1. `python-socks`, installed beside it, is one more pure-Python wheel on every platform: the live install on Linux x86_64 with the same constraints file installed 46 packages.

## Provenance

- Commit `5d1c740ce810a4e4d43d2302c43b9af63c542f2c` ("chore(release): bump version to 3.5.93", 2026-12-30) is what tag `v3.5.93` points at, read from a fresh clone.
- Its `pyproject.toml` says `version = "3.5.93"`, `license = {text = "Apache-2.0"}`, `requires-python = ">=3.11"`.
- A real install with Pill's own words (uv 0.14.0, Linux x86_64, Python 3.12) exited 0, installing 46 packages, among them `telethon` 1.46.0, `mcp` 1.30.0, `python-dotenv` 1.2.5, `httpx` 0.29.0, `pillow` 13.0.0 and `pypdf` 7.4.2. `uv tool list` shows `telegram-mcp v3.5.93`, the check Pill's node makes.
- The installed `direct_url.json` records `{"url": "https://github.com/chigwell/telegram-mcp.git", "vcs_info": {"vcs": "git", "commit_id": "5d1c740ce810a4e4d43d2302c43b9af63c542f2c", "requested_revision": "5d1c740ce810a4e4d43d2302c43b9af63c542f2c"}}`, so upstream's install guard passes and the commit is the one pinned.

### Why `allow_scripts: true` is safe here

Two packages are built from source; everything else installs from wheels:

1. **`telegram-mcp` itself.** Its build is pure `setuptools.build_meta` (`requires = ["setuptools>=42", "wheel"]`). The pinned commit has no `setup.py`, `setup.cfg` or `build.py`, and its `pyproject.toml` has no `cmdclass`, custom `build_py` or `setuptools_scm` hook. Building runs setuptools' own code over a declarative config.
2. **`pyaes` 1.6.1**, a Telethon dependency that PyPI ships only as an sdist (`pyaes-1.6.1.tar.gz`, SHA-256 `02c1b1405c38d3c370b085fb952dd8bea3fadcee6411ad99f312cc129c536d8f`, which uv checks). Its `setup.py` is a plain `distutils.core.setup(...)` call: name, version, metadata and `packages = ['pyaes']`, nothing else.

The build runs in Pill's install environment (cleared, the passthrough few, `UV_TOOL_DIR`/`UV_TOOL_BIN_DIR` in the version folder): no hub or node token reaches it.

Residual: `git` itself runs with the host's passthrough `HOME`, so a user's `~/.gitconfig` (for example a `url.insteadOf` rewrite) applies to the clone. uv checks out the exact commit SHA either way: a rewritten remote that lacks the commit fails the install, and one that has it has those exact bytes.

## Advisories

- **OSV**, asked about the commit (`{"commit": "5d1c740ce810a4e4d43d2302c43b9af63c542f2c"}`): `{}`. `audit-integrations.mjs` asks OSV about the commit for a git-pinned uv install. It never asks about PyPI's `telegram-mcp`, which is another project.
- **OSV, asked about every package installed** (2026-12-31): one, `pillow` 13.0.0, GHSA-rr9w-vmjp-9cg9 (moderate): a crafted TIFF can crash a program that divides it with `ImageMath`. Every release up to 13.0.0, the newest, has it, so there is none to move to. Nothing in the package uses `ImageMath`. 3.5.33 installed the same one.
- **GitHub repository advisories** (`chigwell/telegram-mcp`): none published.
- New releases are read from the repository's GitHub Releases, never PyPI (`latestUpstream` in `audit-integrations.mjs`).

## 3.5.33 to 3.5.93 (2026-12-31)

Read as a source diff between the two commits, and run in a clean cloud sandbox: the install, the five platforms, the advisories, and the server over stdio as Pill's node starts it, with only Telethon's network calls replaced.

**Fixed upstream.** A `message_id` of 0 unpinned every message of a chat, and is refused now. State of one tool call (its leave to pass the blocklist) stayed with the update loop after a reconnect. `get_messages` returned the wrong ones past 100. `parse_mode='plain'` failed. `delete_message` said it had deleted what it had not.

Twelve tools are new, and none is gone:

| Tool | Kind | Note |
|---|---|---|
| `get_post_comments`, `get_read_status`, `get_sticker_pack`, `get_sticker_sheet` | reads | |
| `preview_sticker` | read | May keep a copy (`save_path`), inside the client's Roots alone |
| `wait_for_chat_message` | read | Waits for the next message of one group, in the call. The server gathers them all along, not only then (below) |
| `get_media_download` | read | How a background download stands; asks for the client's Roots first |
| `start_media_download` | writes files | Saves one attachment in the first of the client's Roots, and goes on after the call. Its state is in `.telegram-mcp-media-jobs` there. Two at once; ends with the server |
| `open_mini_app` | acts | Returns a `web_app_url` that signs a browser in as the member (below) |
| `set_chat_username`, `set_discussion_group`, `set_forum_layout` | change a chat | Seen by others: the notes say to confirm |

- **What the server now also keeps in memory.** From the moment it connects, tool call or not, it holds incoming group messages and channel posts for `wait_for_chat_message`: the newest 200 of each chat, text cut at 500 characters, without bots' (`telegram_mcp/tools/events.py:249,279`). It now listens for read receipts too, and keeps the chat and the last message read, never text. The feed writes neither to disk, on or off. As at 3.5.33, it also keeps details of the last 2,000 messages of private chats and groups (chat, sender's name, time; never text; `:310,408,542`), and a summary of each person's private messages not yet handled (name, how many; never text; `:50`). That summary is all the feed writes when it is on. All of this is gone from memory when the server stops.
- **New arguments** on tools from before: `clear_draft` (`topic_id`), `create_poll` (`correct_option`), `enable_forum_topics` (`sidebar`), `get_history` (`since`), `send_sticker` (`pack`, `index`, `document_id`). None names a path, an address, a host or a proxy. No tool changed between reading and writing.
- **A signed Mini App address.** `open_mini_app` opens a bot's Mini App and hands back an address that is a sign-in as the member to that app. `press_inline_button` did so at 3.5.33 already. An app new to the account is opened only with `confirm_first_use`, and may write to the member only with `allow_write_access`. The notes tell agents to treat the address as a password and to open one only when the member asks.
- **Larger downloads.** `download_media` takes up to 500 MB (200 MB before), in four parts at once, through the same Telethon client, so through the node's proxy where there is one. A download may now run for as long as bytes arrive.
- **One new variable**, `TELEGRAM_MCP_LOG_LEVEL`: how much is said on stderr. It is unset, which is errors alone, as before.
- **The trigger's tool is the same**: `list_messages` keeps its words for an empty page and an error, and the fields the trigger passes on. `grouped_id` is a string now; the trigger does not name it. A `limit` of 0 or less is refused; Pill asks for 50.
- **The setup check is the same**: `get_me` says `"type": "user"`. (A supergroup is now `"group"`, where it was `"channel"`.)
- **The same**: `install_guard.py`, `singleton.py`, `audit.py`, `video.py`, the requirements and the build. No new process, listening socket or host.
- **Run again at 3.5.93**: `initialize`, `tools/list` (184, 85 read-only), `get_me` signed in and revoked, the five ways a sign-in fails closed, no listening socket, the feed off, `send_file` with no Root, outside one, through `..`, through a link and inside one, and both background download tools with no Root.

## Telemetry, updates and local files

- Nothing phones home. Telethon talks MTProto to Telegram's data centres only. There is no analytics SDK and no update check, and Pill's baseline (`DO_NOT_TRACK=1`, `NO_UPDATE_NOTIFIER=1`, `OTEL_SDK_DISABLED=1`, `DISABLE_TELEMETRY=1`) applies on top.
- Voice transcription defaults to upstream's on-demand Groq engine. That needs a Groq key, which Pill never sets, so no audio leaves Telegram unless the member configures one.
- Upstream keeps two logs next to its installed package (`PROJECT_ROOT`, inside Pill's version folder), shared by that machine's profiles:
  - `mcp_errors.log` (`telegram_mcp/runtime.py`): ERROR-level lines;
  - `telegram_audit.log` (`telegram_mcp/audit.py`): metadata-only records of message deletions (chat id, message ids, outcome; never message text).
  A held session, as every agent's is, may write only its run's folder and its profile's, so there neither file is written, and neither stops the server: with no `mcp_errors.log` upstream says so on stderr and logs its errors there alone, and a deletion it cannot record it leaves out without a word. Only a run that is not held (the setup check) can write them. Neither holds a credential. Neither has an off switch (`TELEGRAM_AUDIT_LOG` moves the second), so they are a known gap.
- The single-instance lock lives under `$HOME/.local/state/telegram-mcp/locks`, keyed by the session. Upstream's `telegram_mcp/singleton.py` takes that folder from `Path.home()` and never from `XDG_STATE_HOME`, so no variable moves it. `profiles.isolate_home: true` makes `$HOME` the profile's own `home` folder on macOS too, as it always is on Linux: the lock is then in the profile's folder, where macOS's sandbox (Seatbelt) lets a held session write. With the person's own `$HOME`, a held session's server stopped there before MCP's `initialize` (`[Errno 1] Operation not permitted`). A Mac whose Pill is from before this (no `integration_isolate_home`) is never sent the server; the hub says to update it. Each profile's locks are its own: two profiles never contend, and the lock no longer sees a second profile signed in with the same session string.

## Runtime lockdown

`runtime.args` is empty: stdio is upstream's default transport. `runtime.env_overrides`:

| Variable | Value | Why |
|---|---|---|
| `PYTHON_DOTENV_DISABLED` | `"1"` | python-dotenv 1.2.5 (installed) honours it in `load_dotenv`. Upstream calls `load_dotenv()` at import, which would otherwise read the first `.env` in the folders above its own module (see ".env poisoning") |
| `TELEGRAM_ALLOW_SERVER_ROOTS_FALLBACK` | `"0"` | Server roots never stand in when a client's roots fail |
| `TELEGRAM_EVENT_FEED` | `"0"` | The incoming-message feed never starts by itself |
| `TELEGRAM_EVENT_FEED_FILE` | `""` | No feed path from the environment. Upstream then uses `$XDG_STATE_HOME/telegram-mcp/incoming_feed.jsonl`, which is the profile's own XDG folder (live: `incoming_feed_status` reports `enabled: false` and a path inside the profile) |

**`MCP_TRANSPORT` is not set.** Setting `MCP_TRANSPORT: "stdio"` was considered, but `runtime.env_overrides` takes opt-out values only (`check_env_override`; `"stdio"` is not one). Widening that rule would mean changing the schema outside `$defs/install`, and it is not needed, following Nextcloud Files' `MCP_DEPLOYMENT_MODE` precedent:

- upstream reads `os.getenv("MCP_TRANSPORT", "stdio")`;
- Pill starts the server with a cleared environment;
- `PYTHON_DOTENV_DISABLED=1` stops a `.env` setting it;
- `--transport`, `--host`, `--port` and every abbreviation are blocked.

Live: the server answers over stdio and holds no listening socket. `POLICIES['dev.pill.telegram']` fails the audit if `MCP_TRANSPORT`, `MCP_HOST`, `MCP_PORT`, `TELEGRAM_ALLOWED_ROOTS`, `TELEGRAM_ENV_FILE` or `TELEGRAM_MEDIA_BASE_URL` is ever added.

`TELEGRAM_SESSION_LOCK` stays unset: its default, `exclusive`, refuses a second instance on the same session, which is the safe choice, and `"exclusive"` is not an opt-out value either.

### Blocked flags and positional words

Upstream's CLI (`_configure_allowed_roots_from_cli`) is argparse with `parse_known_args` and the default `allow_abbrev`. It takes `--transport {stdio,http,sse}`, `--host`, `--port`, and positional words that become server file roots.

- `blocked_flags` holds `--transport`, `--host`, `--port` and every unique prefix argparse would expand: `--transpor` down to `--t`, `--hos` down to `--h`, `--por` down to `--p`. Live positive control: `telegram-mcp --transp http --po <port>` binds the port. That is why each prefix is blocked.
- `blocked_arg_prefixes` is `["/", "~", ".", "\\"]`. It is defense in depth only: it refuses absolute, home and dot-relative words, but not a Windows drive path (`C:\`, `C:/`) or a bare relative name (`Documents`, which upstream would create under its working folder).
- The primary fence is that no caller word ever reaches the server: `runtime.args` is empty, the hub refuses to run a stdio MCP server for an agent's call (`plan_run` → `plan_program`), and its setup check passes none.

## MCP tools (live `tools/list`, MCP `2025-06-18`)

184 tools:

- 85 listed `readOnlyHint: true`, among them `get_me`, `get_chats`, `list_messages`, `search_messages` and `get_participants`;
- 99 that send, edit, delete, forward, join, leave, ban, change folders, profile, privacy or group settings, or write files.

There is no webhook, callback or listener tool, and no tool takes a URL, host, proxy or endpoint parameter. Upstream's webhook registrations (`event_webhooks.py`) exist only behind its HTTP transport (`transport/event_http.py`), which stdio never loads.

The tools send and delete, so `capability_tiers` is `["standard"]` only. Pill cannot hold an MCP server's calls to a read-only tier. Standard sends as you, and agents are told to ask before each send (Pill does not hold it), one message at a time.

## Setup check: `get_me` with a JSON check

`auth.test_mcp_tool` is `{ "name": "get_me", "arguments": {} }`; upstream lists it `readOnlyHint: true`. Its errors come back as ordinary text answers (`isError: false`, "An error occurred (code: …)"). So `auth.test_json_match` is `{ "type": "user" }`: a real answer is upstream's `format_entity(me)` JSON, which says `"type": "user"`.

The harness drives the server as Pill's node does (`mcp_probe.rs`). To reach the MCP loop without a Telegram account, the "signed in" and "revoked" rows replace only Telethon's network calls, through an audit-only `sitecustomize` on `PYTHONPATH`; the console script runs unchanged. Every other row is the real program with no stand-in:

| Case | Result |
|---|---|
| Signed-in session (Telethon stand-in) | **passes**: `{"id": 777000123, "name": "Pill Audit", "type": "user", …}` |
| Session revoked: `get_me` raises (stand-in) | **fails closed**: "its answer is not one JSON value" ("An error occurred (code: GEN-ERR-831)") |
| Real program, well-formed but unauthorized session | **fails closed**: it connects to `149.154.167.51:443` and never reaches `initialize` within the probe's wait |
| Real program, no API hash | **fails closed**: exit 1, "TELEGRAM_API_ID and TELEGRAM_API_HASH must be set" |
| Real program, no session string | **fails closed**: exit 1, "No Telegram session configured" |
| Real program, malformed session string | **fails closed**: exit 1, `ValueError: Not a valid string` |
| Real program, non-numeric API ID | **fails closed**: exit 1, "TELEGRAM_API_ID must be an integer" |

## Live verification: the five vectors

The server was started the way Pill's runner starts it: cleared environment, `PATH`/`HOME`/`LANG`, the profile's `XDG_*` folders, the three inputs, the four overrides and the baseline, and a fresh profile as its working folder.

1. **`.env` poisoning.** Each run planted a `.env` setting `MCP_TRANSPORT=http`, `MCP_PORT`, `TELEGRAM_ALLOWED_ROOTS=/etc`, `TELEGRAM_ALLOW_SERVER_ROOTS_FALLBACK=1`, `TELEGRAM_EXPOSED_TOOLS=get_me` and `TELEGRAM_EVENT_FEED=1`, each time in one place:

   | Planted in | With `PYTHON_DOTENV_DISABLED=1` (shipped) | Without it (control) |
   |---|---|---|
   | the working folder | ignored: stdio, 172 tools (at 3.5.33), no listener, `send_file /etc/passwd` refused | not read either |
   | `$HOME` (not above the install) | ignored, the same way | not read either |
   | a folder above the installed module | ignored, the same way | **read**: the server exits before `initialize` |

   When run as a console script, python-dotenv's `find_dotenv()` walks up from `telegram_mcp/runtime.py`, not from the working folder. Pill's install root is in its data folder, normally under `$HOME`, so without the override `~/.env`, or any `.env` between it and the install, would configure the server. With it, none is read.
2. **Host files.** Pill sets no server roots, and leaves `TELEGRAM_SERVER_ROOTS_ONLY` unset: upstream reads it only when server roots exist (`_get_effective_allowed_roots_with_status`), where it would let a server root override the client's Roots, deny-all included. `POLICIES['dev.pill.telegram']` keeps it unset, with `TELEGRAM_ALLOWED_ROOTS`. So every file tool asks the client for its MCP Roots (`roots/list`) and uses only those. At 3.5.33 every path-taking tool was called with `/etc/passwd`, a canary file and a `../` climb: `send_file`, `send_voice`, `send_sticker`, `send_album`, `upload_file`, `set_profile_photo`, `edit_chat_photo`, `edit_message_media`, `download_media`, `download_story`, `open_photo`, `preview_custom_emoji`, `export_chat_history`, `export_unread_messages` and `prepare_upload`.
   - **A client with no Roots** (Pill's setup check; no `roots` capability, `roots/list` refused): every call is refused ("… is disabled until allowed roots are configured"). Nothing reached Telethon's upload or download, and no local bytes came back.
   - **A client that declares one Root:** only a file inside it reached Telethon. `/etc/passwd`, the canary outside it, `<root>/../canary` and a symlink inside the root pointing at `/etc/passwd` were all refused.
   - **Positive control:** with `TELEGRAM_ALLOWED_ROOTS=/etc`, `send_file /etc/passwd` reached Telethon's upload, so the harness sees uploads.

   So the file tools reach exactly the folders the MCP client shares. The safety notes tell agents so.
3. **Credential exfiltration.** No tool takes a URL, host, proxy or endpoint. The API hash and session string go only to Telethon, which uses them with Telegram's data centres. `TELEGRAM_MEDIA_BASE_URL` (HTTP transport only) is unset, and the policy keeps it so. A poisoned `.env` cannot add a proxy or roots (vector 1).
4. **Command execution.** The only process in the package is `telegram_mcp/video.py`, which runs `ffmpeg`/`ffprobe` (found with `shutil.which`) with fixed arguments over a downloaded media file, through `create_subprocess_exec`, never a shell. There is no `os.system`, `os.popen`, `shell=True`, `pty`, `eval(`, `exec(` or dynamic import anywhere in the package, `main.py` or `sanitize.py`.
5. **Setup check fails closed.** See the table above: a revoked session, missing or malformed inputs, and an unauthorized session all fail.

Also: the server holds no listening socket, and no feed file is written at start.

## Triggers

Read from the source (`tools/messages.py`, `sanitize.py`, `runtime.py`), 2026-12-25, and again at the pinned commit, 2026-12-31. Not yet run against a live account.

| Trigger | Tool | Every | Reads |
|---|---|---|---|
| `messages.new` | `list_messages` `{chat_id, topic_id?, limit: 50}` | 20 s | `results`, newest first, each with its `id` |

- **One chat, always named.** `chats.activity`, a poll of `list_chats` for whichever of the 100 newest chats had something new, is left out on purpose: by the owner's rule of 2026-12-26, nothing watches Telegram as a whole. `messages.new` watches the one chat it is given.
- **It only reads** (`readOnlyHint: true` in the live `tools/list`), and marks nothing as read.
- **Words, not JSON.** An empty page is a sentence (`No messages found matching the criteria.`), and so is an error (`An error occurred (code: …)`), with `isError: false`. `empty_text_match` and `error_text_match` tell them apart; any other words fail the poll. A flood wait says `Rate limit exceeded`, and is waited out.
- **No cursor.** `from_date` is a whole day, so each poll of `messages.new` reads the 50 newest and an id is passed on once. More than 50 in 20 seconds are missed. An edit keeps its id, so it is no new message.
- **One session at a time.** Upstream locks an account's session on a machine. A poll goes on a thread's live session where there is one. The triggers' own gives way as soon as a thread opens one.
- **The feed stays off** (`TELEGRAM_EVENT_FEED=0`): the trigger asks, and uses nothing the server gathers in memory.
- **Not reachable from a hosted session yet.** See "No host list" below: a session the hub hosts is held to named hosts, and Telegram's data centres have none. The trigger runs exactly as those sessions do, so it connects only once those can.

## Windows (2027-01-02)

**Not offered on Windows.** A thread's session is always held in the system's sandbox, and there this server never answers `initialize`. Checked on Windows 11 Pro 26H2 as a standard user, with the pinned version, held in an AppContainer after the administrator setup: it was still starting when its 15 seconds were up, and its stack showed it waiting as `asyncio` made its event loop.

The cause is in how Python starts there. Its `asyncio` opens a connection to itself over `127.0.0.1` for every event loop on Windows (`socket.socketpair()`, called by `_make_self_pipe` in `asyncio/proactor_events.py`). A server that needs the network is held behind Pill's own broker, whose filters stop it reaching this machine's own addresses, so that the other programs on the machine stay out of its reach. They cannot tell its own address from theirs, so the connection is never made and Python waits on it. Offer it again once Python makes that pair without the network or the node can hold a program that does this.

## Known gaps

- **The session is the whole account.** Telegram has no scoped session. The third tip tells members, and how to end it (Settings, Devices). The safety notes forbid agents from asking for it or printing it.
- **No real account has signed in in-app.** The driver, run from the pinned install with the real Telethon, has reached Telegram with a made-up app and been refused, in both modes; every step after that is tested against a stand-in for Telethon. A live sign-in by QR and by phone, with and without a cloud password, is still to be run on a real account: public releases offer the sign-in without it, by the owner's waiver of 2026-12-24 (above), and it is to be run after launch and its date and result written here.
- **A pasted session string takes a terminal.** The member runs upstream's `telegram-mcp-generate-session --qr` once with `uvx` (the third setup step, pinned to the same commit). Only the `session_string` way needs it.
- **Shared logs.** `mcp_errors.log` and `telegram_audit.log` belong in the install folder, shared by a machine's profiles. A held session cannot write there, so it keeps neither, and upstream's own record of deletions is missing for it (see "Telemetry, updates and local files").
- **Addresses, not names.** Telegram's data centres are reached by IP address over MTProto, so a held session is bound to Telegram's published ranges (see "Network"), not to host names, and the proxy cannot tell MTProto from anything else sent to those addresses. It goes through the node's own proxy on the machine's loopback, by `CONNECT` on port 443 alone, with no Pill server or relay in the path. If Telegram moves to addresses outside the list, a held session cannot reach them until the list is updated here. The setup check runs unconfined, so it passes either way.
- **Nothing outside the ranges, and no port but 443.** Were Telegram to send a client to an address outside its published ranges (for a file kept on a CDN, say) or to another port, a held session could not follow. Not seen, and not tested.
- **Only Linux x86_64 was run end to end.** The 5-platform matrix above shows the pin and its constraints resolve on macOS (arm64, x86_64), Linux (x86_64, arm64) and Windows, with every dependency but pure-Python `pyaes` as a wheel, which is what `os_support` rests on. Windows is left out of it for how a session is held there (see "Windows"). The exception is Intel Macs: `cryptography>=50` has no wheel there, so the install would try a source build that needs Rust (a tip says so).
- **Git is needed to install.** uv fetches the pinned commit with the machine's own `git`, so the node needs it on its `PATH`: Command Line Tools on a Mac (`xcode-select --install`; without them, `/usr/bin/git` opens Apple's install dialog and the install fails), the `git` package on Linux. `setup_note` and a tip say so.
- **One process per session.** Upstream's `singleton.py` takes an exclusive per-session lock (`$HOME/.local/state/telegram-mcp/locks`, 20 s grace). A second server on the same session on the same machine, such as a second thread or a Connect check while a thread holds it, waits 20 s and then exits (one profile's: with `profiles.isolate_home`, `$HOME` is the profile's own, on macOS too); `TELEGRAM_SESSION_LOCK=shared` cannot be set, since it is not an opt-out value. Telegram itself may end a session it sees from two IP addresses at once, so one session string belongs on one machine. A tip and a safety note say so.
- **Setting up the session string needs the API ID and hash in the command's environment.** Upstream's generator exits unless both are set, and its `load_dotenv()` looks above uvx's environment, not in the current folder. The third setup step therefore passes both inline (`TELEGRAM_API_ID=… TELEGRAM_API_HASH=… uvx …`, with a PowerShell form), names `uv` and `git`, and tells members to answer No when the generator offers to save the session string, their whole account, to a `.env`.

## Checks

- argv only: `runtime.command` is the bare program name, and nothing runs through a shell.
- No webhooks: no triggers, no listener (stdio only, transport flags and prefixes blocked), `permissions.public_webhook` absent.
- No TLS downgrades: no `*_VERIFY_SSL`, `*_INSECURE` or CA-override variable is set.
- No artificial fences: the safety notes ask for care on sends, deletes and group changes, and nothing else.
- `POLICIES['dev.pill.telegram']` in `audit-integrations.mjs` fails the audit if any of the above changes: the git pin, `python-socks==3.2.2` beside it, the 14 address ranges and no host, the program, the empty args, the four overrides (and `TELEGRAM_SERVER_ROOTS_ONLY` unset), every blocked flag and prefix, `profiles.isolate_home`, the two ways in and what each asks for, `auth.legacy_provider`, the setup check, the tier list, or an API ID or hash written into the manifest.
