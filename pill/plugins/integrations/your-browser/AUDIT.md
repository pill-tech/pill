# Your Browser (BrowserSkill) — integration audit

Audit record for the built-in `dev.pill.your-browser` manifest ([pill-plugin.json](pill-plugin.json)), 2026-12-14. With this integration, agents work inside the member's own logged-in Chrome or Edge through Tencent's BrowserSkill extension and its local helper `bsk`. It sits beside **Web Browser** (Agent Browser, the agent's own separate browser) on the Web shelf.

## Upstream

|  |  |
|---|---|
| Repository | https://github.com/Tencent/BrowserSkill |
| License (SPDX) | `MIT` (repository LICENSE; GitHub's license API agrees) |
| Program | `bsk` |
| Pinned version | `0.6.0` (tag `cli-v0.6.0`, published 2026-11-30) |
| Extension | BrowserSkill, Chrome Web Store [`hhcmgoofomhgciiibhipgmgkgnoenaoi`](https://chromewebstore.google.com/detail/hhcmgoofomhgciiibhipgmgkgnoenaoi) and Edge Add-ons [`emacgiaaaiojkkpkddmmdfhmokgmnikg`](https://microsoftedge.microsoft.com/addons/detail/browserskill/emacgiaaaiojkkpkddmmdfhmokgmnikg), the two links upstream's README gives. Both pages answered 200 on 2026-12-14. Chromium 125 or later. |

## Provenance and checksums

Strategy `github_release`: Pill downloads the platform's archive over HTTPS and refuses it unless its SHA-256 matches.

| Platform | Artifact | SHA-256 |
|---|---|---|
| darwin_arm64 | [bsk-v0.6.0-aarch64-apple-darwin.tar.gz](https://github.com/Tencent/BrowserSkill/releases/download/cli-v0.6.0/bsk-v0.6.0-aarch64-apple-darwin.tar.gz) | `e79ccbf61ba91bc430418938435026d6c18a27386b202d717a42084ddd5d8828` |
| darwin_x86_64 | [bsk-v0.6.0-x86_64-apple-darwin.tar.gz](https://github.com/Tencent/BrowserSkill/releases/download/cli-v0.6.0/bsk-v0.6.0-x86_64-apple-darwin.tar.gz) | `ffc4b1108a81048d8779900b7915e1235b495366babf2fe73c100eebd5b3201d` |
| linux_x86_64 | [bsk-v0.6.0-x86_64-unknown-linux-musl.tar.gz](https://github.com/Tencent/BrowserSkill/releases/download/cli-v0.6.0/bsk-v0.6.0-x86_64-unknown-linux-musl.tar.gz) | `59a4ead3ef8ec6e9239a71dd2afc5dd8c8f6a455e08881d78f28778be3ecedb7` |
| linux_arm64 | [bsk-v0.6.0-aarch64-unknown-linux-musl.tar.gz](https://github.com/Tencent/BrowserSkill/releases/download/cli-v0.6.0/bsk-v0.6.0-aarch64-unknown-linux-musl.tar.gz) | `4466b7f663fcb68309422d3f3b401e6e615108a2893558eb3b1deefb0435029d` |
| windows_x86_64 | [bsk-v0.6.0-x86_64-pc-windows-msvc.zip](https://github.com/Tencent/BrowserSkill/releases/download/cli-v0.6.0/bsk-v0.6.0-x86_64-pc-windows-msvc.zip) | `0eced2d87fc33a9abb072544eb983d5155f6ab3a81bcd78c10f3ad07bf0d4541` |

- **Where each sum came from:** the release's `version.json` (https://github.com/Tencent/BrowserSkill/releases/download/cli-v0.6.0/version.json), which upstream's installer reads. Every sum also matches the SHA-256 digest GitHub reports for the asset.
- **Recomputed, not copied:** all five archives were downloaded on 2026-12-14 and hashed with `shasum -a 256`; all matched. Nothing in them was run.
- **Program inside the archive:** `bsk` at the archive's root in the four `.tar.gz` builds (listed with `tar -tzf`), `bsk.exe` in the Windows `.zip` (listed with `unzip -l`).
- **`asset_pattern`:** left out, since the program's name differs on Windows (`bsk.exe`) and the install contract takes one pattern for all platforms. A per-platform `asset_pattern` is a tracked follow-up, as for Blender.
- Upstream publishes no signature for `cli-v0.6.0`; the pins above are the integrity check.

## Runtime

- argv: `bsk <caller arguments>` — no shell. `execution_locality: local_host_only`, `per_machine: true`: the browser is one machine's, so each machine has its own profile and pairing, and every call runs on that machine. Like every connected integration, other nodes and sandboxes reach it through the hub by default once their project has an access grant; the owner turns that off with the "Other machines and sandboxes" switch in Settings.
- `profiles.config_dir_env` is `BSK_HOME`, with `config_dir_scope: "per_machine"` and `multi_profile: true`: one `BSK_HOME`, so one `bsk` service, per machine, and each profile is one browser paired with it, addressed by `{browser_id}` ("Pair another browser", "Chrome 2"). A service per profile would not work: every one listens on port 52800 (`DEFAULT_WS_PORT` in `crates/bsk-cli/src/cli/daemon.rs`; another needs `daemon start --port`, which is blocked), and `revoke_one_args` and `pair_replace_args` name a browser within one service. Each `BSK_HOME` has its own daemon identity, so the machine's pairings stay out of the member's own `~/.bsk` (upstream `docs/local-pairing.md`).
- `env_overrides`: `BSK_AUTO_UPDATE=off` and `BSK_UPDATE_MANIFEST_URL=""`.
  - **Upstream's daemon updates itself by default** every 30 minutes (README, "Update"); `crates/bsk-cli/src/cli/update.rs` at this tag turns that off only for the value `off` (`auto_update_enabled_from`).
  - **With it off, the daemon still fetches the update manifest** every 30 minutes for its update hint (`spawn_update_check_task` in `crates/bsk-cli/src/daemon/start.rs`: `tokio::time::interval(UPDATE_CHECK_INTERVAL)`, 1800 s). Upstream's sources (`crates/bsk-cli/src/cli/update/sources.rs`) are, in order: `https://mmsprxiaoweicos-1258344707.cos.ap-shanghai.myqcloud.com/chatbot/deepsearch/downloads/browserskill/stable/version.json` (Tencent Cloud COS, Shanghai), then `https://github.com/Tencent/BrowserSkill/releases/latest/download/version.json`, with archives from the COS bucket and `github.com/Tencent/BrowserSkill/releases/download/`.
  - **`BSK_UPDATE_MANIFEST_URL=""` stops that call.** Verified in the pinned source, 2026-12-14: `fetch_update_manifest` reads `std::env::var("BSK_UPDATE_MANIFEST_URL").ok()`, and any set value, empty included, is the only source tried (`Sources::fetch_manifest`: `if let Some(url) = override_url { return try_sources(..., [("custom", url)], ...) }`), so neither built-in host is contacted. With `""`, `fetch_bytes_with_client` calls `reqwest`'s `client.get("")`, whose URL fails to parse inside the request builder, so `.send()` returns that error before any DNS lookup or connection. The daemon's task logs it once per 30-minute tick (`warn!("periodic update check failed")`, `MissedTickBehavior::Delay`) and writes no cache: no retry loop, no log storm. The only other caller is `bsk update` (`update.rs:249`), which is blocked; `bsk doctor` and the CLI's hint read the cache only.
  - The daemon started by setup inherits this environment, as every `bsk` call the runner makes does.
- **The detached service's working folder (accepted).** Every `bsk` call runs in a fresh, empty `0700` `runs/<id>` folder of its own, removed when the call ends (`prepare()` in `crates/node/src/integrations.rs`). Your Browser declares no `daemon_args`, so the node never starts or tracks a `bsk` service itself, and no `bsk` service keeps its working folder: every one is auto-started by `bsk` from an ordinary call (`doctor --json`, or `daemon pair` run with `keep_group`), outlives that call, and has its working folder deleted from under it while it keeps running. Accepted as harmless on Linux and macOS: at `cli-v0.6.0` `bsk` keeps all its state under `BSK_HOME` (above), and neither `crates/bsk-cli/src/daemon/` nor `crates/bsk-cli/src/cli/` calls `current_dir` or `set_current_dir`, so the service never reads or writes relative to its working folder; a process whose working folder was removed keeps running, and any relative path it used would fail rather than land elsewhere.
- `blocked_subcommands`:
  - `update`: replaces the program with a newer release (unpinned code).
  - `install-skill`: writes skill files into other agent harnesses' folders.
  - `daemon start`, `daemon restart`: take `--mode server --listen <address> --port <port>`, which opens a listener for remote browsers (upstream `docs/remote-extension-connection.md`). Normal commands start the local daemon on their own, so agents never need these.
  - `daemon trust-local`: turns off pairing verification on the daemon's side. Upstream: "Agents must not enable skipping or trust-local as an automatic response to an authentication failure."
  - `daemon pair`, `daemon revoke`, `daemon rotate`: pairing, unpairing and re-keying are setup's alone. Through an agent's call, `daemon pair` would print the one-use link into its transcript, and `daemon revoke --all` would unpair the member. The `extension_pair` lists that name them (`pair_args`, `pair_replace_args`, `revoke_args`, `revoke_one_args`) are setup-only: the hosting machine's setup runs them, and they are not checked against this list. The runner also scrubs anything `pair_link_regex` matches from every `bsk` output.
  - `session list` and `mcp`: `session list` has no `--browser` filter at `cli-v0.6.0`, so it would list every profile's sessions on the machine's one service; `mcp` serves a stdio JSON-RPC server whose tools take their own browser and session, past the CLI's `--browser` binding and block.
  - Not blocked: `daemon devices`, `daemon stop` (setup's own `stop_args` runs it for a cancelled setup), and the browser commands.
- `tier_subcommands.read_only` (reading and inspecting are Read-only; navigating, clicking, typing, filling, running script and replaying a request are Standard). Read-only runs only these, each checked in `crates/bsk-cli/src/cli/` at `cli-v0.6.0`: `status`, `doctor`, `browsers`; `session start`, `session stop` (a background Agent Window of its own, and its end; `session list` is blocked); `tab list`; `snapshot` (the accessibility tree), `read` (text, attributes and values: "No JavaScript"), `get-html`, `extract` (tables and lists already loaded), `screenshot`; `console`, `network` (their buffered lists); `wait-for-element`, `wait-for-navigation`, `wait-ms`; `logs`; `ledger status`. Standard runs everything not blocked. Left out of Read-only on purpose: `observe` (its `--probe-hover` "touches the live page", and a level cannot filter flags), `view` (reads a saved file from disk), `mcp` (would reach every tool), `cooperate`, `step`, `plan`, `recipe`, and every tab command but `list` (create, close, select, borrow, return). `screenshot --full-page` scrolls the page and puts the scroll back; `get-html --out`, `extract --out` and `screenshot --out` write a file on the machine where the caller says, which the runner's path confinement limits. The hub enforces levels.

## Sessions across profiles

One `bsk` service serves every profile on a machine (`BSK_HOME` per machine, above), and each profile is one paired browser. What keeps one profile's agents in its own browser:

- **Each profile keeps its browser.** Once paired, the profile keeps the helper's id for that browser (`browser_id`, an id `arg_id_check` passes: letters, digits, `.`, `_`, `:` and `-`), and its application and name, in its own non-secret `fields`. Nothing new is kept on disk by Pill, and no secret.
- **Every command that picks a browser picks the profile's.** At `cli-v0.6.0` four commands take `--browser` (checked in `crates/bsk-cli/src/cli/{session,lifecycle,record,recipe}.rs`): `session start`, `open`, `record start` and `recipe run`. `profiles.arg_bindings` binds `--browser <browser_id>` to each: on an agent's call the hub resolves the profile's value and the hosting node puts `--browser <id>` right after the subcommand, so a call never falls to `bsk`'s own choice among several online browsers (`MultipleBrowsersOnline`) and never lands in another profile's browser. `open`, `record start` and `recipe run` also take `--session`, which names a session already opened in a browser (`recipe run` refuses both: `conflicts_with = "session"`), so they are bound only when the caller names no session (`unless_flag: "--session"`).
- **A caller may not choose one.** `runtime.blocked_flags` refuses a caller's own `--browser` on every command (checked by the hub and again on the node), so profile A's agent cannot pass profile B's id. Setup's own lists (the smoke test above) are the host's and may name it.
- **No call reaches every browser's sessions.** `session list` (no `--browser` filter) and `mcp` are blocked, and so is `session stop --all` (`blocked_flags`), which stops every session on the service. An agent stops its own session by its id.
- **Later commands follow the session.** They name the session `session start` returned, which was opened in the profile's own browser. The per-profile grant (the hub's access check) is what keeps a place's agents to the profiles it was given; the bound `--browser` keeps each profile's new sessions in its own browser.
- **A profile with no browser bound yet** (one paired before profiles were bound to a browser, or not paired) never runs a command that picks a browser: the hub refuses the call (and the node again), asking the owner to pair or bind its browser in Settings, Integrations, rather than letting `bsk` pick whichever browser is online. Commands that pick none (`tab list`, a `--session` one) run as before.

## Sign-in: `extension_pair`

- `stores`: the two store links above.
- `pair_args` `["daemon", "pair"]` prints a one-use local link, `ws://127.0.0.1:<port>/#bsk-local.v1.<secret>` (upstream `docs/local-pairing.md`), found with `pair_link_regex`. Unused links expire after five minutes (`pair_ttl_secs: 300`). It is shown to the member only, never logged or kept.
- `pair_optional` is left out (`false`): upstream keeps an unpaired connection usable ("Connected · Unpaired") with an identity warning, but Pill pairs before it connects, since a browser that acts as the member is the last thing to leave open to another program on the machine.
- `pair_replace_args` `["daemon", "pair", "--replace", "{browser_id}"]` makes the link for "Pair again" (upstream: "An ordinary link cannot replace an existing pairing for the same browser instance"). Once that pairing is gone (revoked), `--replace` answers "local device not found": the node reads `devices_args` first and makes an ordinary link instead (seen with 0.6.0).
- `verify_args` `["doctor", "--json"]` and `browsers_args` `["browsers", "--json"]`, polled every 2 s; `--json` is a global flag of the CLI (`GlobalFlags.json`). `doctor` prints a list of checks (`{name, ok, status, detail, hint}`) and exits 1 when one fails, no browser connected included; `browsers` lists the ones connected (`instance_id`, `browser_name`, `label`), never whether one is paired.
- `devices_args` `["daemon", "devices", "--json"]`: the pairings kept, the only place that says which browser is paired (`status` `active`, `browser_id` the browser's `instance_id`; also seen: `unactivated`, `revoked`). No key is printed (upstream help: "no credentials are displayed"). Read in the same poll. What each prints was captured from the released 0.6.0 and 0.7.1 (`crates/proto/tests/fixtures/bsk/`).
- `smoke_test_args` `["session", "start", "--browser", "{browser_id}", "--no-focus", "--json"]` then `smoke_cleanup_args` `["session", "stop", "{session_id}"]`: a background Agent Window opened and closed in the one browser the profile is paired with: the setup names it, or the hub fills in the profile's own `browser_id`; a test with neither is refused as naming no browser, never run against whichever is online.
- `stop_args` `["daemon", "stop"]`: a cancelled setup stops the machine's `bsk` service, unless another profile on the machine still uses it (the hub's say). With none, only a service the node started itself could be stopped, and `bsk` starts its own.
- `revoke_args` `["daemon", "revoke", "--all"]`: revokes local and remote pairings and unused links. `revoke_one_args` `["daemon", "revoke", "{browser_id}"]` revokes one (upstream: "`revoke` accepts a local device ID or its bound browser ID").
- The sheet's words are the manifest's (`stores[].name`, `enable_instructions`, `pair_note`, `test_note`, and `trust_disclosure` as two paragraphs naming `{browser}` and `{machine}`), copied from Pill's sign-in catalog.

## Telemetry, network and listeners

- Upstream README: "BrowserSkill does not operate a mandatory cloud service or collect product telemetry." The operation audit is off by default; task video is opt-in.
- No network use is left on: the update-manifest fetch is stopped (above), and `permissions.network` is empty. Automation goes between the local daemon and the extension over loopback.
- No inbound listener reachable from outside the machine: the local daemon is loopback-only, and server mode is blocked. No webhook, no tunnel, no `triggers`.
- No TLS-weakening variable is set.

## Catalog

- Named by its job, **Your Browser** (`display_name`), since people want their own browser driven, not a tool by name. `name` stays `BrowserSkill`, said under What runs.
- Summary "Lets agents use your Chrome or Edge, signed in as you" (53 characters). Web Browser's reads "Gives agents their own browser, separate from yours". Each names the other in `instead`, and says what sets it apart in `about`.
- Aliases `My Browser`, `Google Chrome`, `Microsoft Edge`, `browser extension` (from Pill's catalog): what people call their own browser, the two it works with, and what it installs. `bsk` and `browserskill` are in `tags`, so search still finds the tool's own names.
