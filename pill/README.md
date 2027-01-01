# Pill

Pill is an open-source, self-hosted workspace where every project is its own hive mind. One person,
and later a small team, directs AI agents across many projects at once, while Pill keeps a record
of everything still owed and comes to a person only for decisions, in **Inbox**.

This directory holds everything that is Pill's own. The rest of the repository (`../crates`) is the
[Zeron](https://github.com/zeronsh/zeron) thread engine Pill builds on, kept as upstream ships it.
The repository's [README](../README.md) makes the case for Pill and shows how to run it. This page
is for working on it, so it has the map, the docs and the rules.

One convention before the map: write **Pill** in prose, keep `pill.dev` for the wordmark, the
domain, URLs and email addresses, and use `pill` for the command.

## The map

| Path | What is there |
| --- | --- |
| `crates/hub` | `pill-hub`: the record, Recall, the board and wiki, Deliverables, sign-ins, integrations, usage, and the web client it serves. |
| `crates/record` | The SQLite state machine the hub owns: deterministic reducers, actor permissions, sealed compartments, the event history. |
| `crates/proto` | The types every part shares: ids, rows, commands and events. |
| `crates/platform` | `pill-platform`: the OS contracts Pill runs on (private files, process trees, sealed folders, local transport, terminals, execution, confinement, desktop, VMs, lifecycle) and what each can do on this machine. |
| `crates/dictation-worker` | `pill-dictation-worker`: keeps a local Parakeet model loaded between recordings, apart from the hub and with none of its keys or data. |
| `crates/gateway` | `pill-gateway`: every API-provider model request, with the provider key swapped in and usage counted. |
| `crates/node` | `pill-node`, a Cargo workspace of its own because it links the engine: runs threads on a machine in worktrees, microVMs or cloud Sandboxes. |
| `crates/sync`, `client/sync` | The typed WebSocket feed that keeps a screen's own copy current, hub side and client side. |
| `crates/files` | Files on a machine: listed, read, searched, saved crash-safe, confined to the places given; Quick Go-To. |
| `crates/office` | The engine behind built-in Office. Safe, semantic `.xlsx`, `.docx` and `.pptx` in pure Rust: a bounded package validator, inspectors, a non-destructive patcher and a semantic diff. |
| `crates/office-wasm` | `crates/office` as single-threaded WebAssembly for the web client's built-in Pill Office editors (spreadsheets, documents, decks): no server, no container, no Docker. |
| `crates/pdf-wasm` | The PDF engine (Darkline's pure-Rust `reader-ops`) as single-threaded WebAssembly for the web client. A Cargo workspace of its own, so its patched `hayro` crates stay out of the hub's lock; excluded from `Cargo.toml`. |
| `crates/macpkg` | Reads a macOS installer package (`.pkg`) without installing it: the XAR archive's one cpio payload, streamed entry by entry to the installer that writes or refuses each one. Never runs or reads the package's scripts. |
| `crates/plugin` | The plugin runtime, the conformance test, the `pill` CLI, and the built-in channels' programs. |
| `crates/sandbox-sdk` | The Pill Sandbox Plugin API (v1 to v1.3: sizes and GPUs, then Apple Silicon macOS Sandboxes) as types and helpers: what a provider's plugin is built on. |
| `crates/sandbox-boat`, `crates/sandbox-*` | The nine integrated sandbox providers (boat.dev, instabox.sh, daytona.io, e2b.dev, boxd.sh, sprites.dev, modal.com, blaxel.ai, morph.so), each a plugin on the same protocol a custom one uses. |
| `crates/git-confine` | Git run in a folder someone else may write, without reading that repository's own config. |
| `crates/git-handoff` | A thread's branch handed to another place as a checked Git bundle, through the hub. |
| `crates/trigger-engine` | Integrations' polled triggers: cursors, seen items and last states kept, what is new or changed told apart, and polls backed off and parked. Shared by the node and the hub. |
| `crates/tui` | `pill-tui`: what `pill` shows at a terminal (setup, connection, pairing with a code to scan, joining a hub, the dashboard, the service), pure Rust; empty on Windows. Its design is in the wiki (`design/headless-tui`); `scripts/tui-screenshots.sh` takes a picture of each screen |
| `crates/vault-sync` | `pill-vault-sync`: the password manager sync adapter contract, an adapter for each of seven managers, the provider registry, item fingerprints, domain normalization and namespaced vault keys, shared by the hub and the node. |
| `crates/release`, `crates/watchdog` | Signed release manifests and their checks; the supervisor that swaps in a new hub and rolls back when it doesn't come up. |
| `crates/stdio-log` | The node's, the hub's and the watchdog's own output files (launchd's logs) moved to `.old` and `.old.2` past a limit, so they stay bounded. |
| `crates/shim`, `crates/coalition` | Long-running processes kept alive across a node restart (`pill-shim`, also `pill-tool`); spawn workers that give a node's children on macOS CPU of their own. |
| `crates/workspace-hack` | No code: the one set of dependency features every test build shares, so `-p` runs stop compiling the same crates twice. Generated by `cargo hakari` (`.config/hakari.toml` says how); in no shipped program. |
| `client/app` | The SolidJS web client, in dark mode and light mode. |
| `desktop`, `mobile` | The Tauri v2 desktop app (macOS, Linux) and the Capacitor shells (iOS, Android): the same web client in the system's own web view. |
| `plugins` | The built-in channels (iMessage through Sendblue, Linq or Photon, WhatsApp, Telegram), a template for channels and one for integrations. |
| `plugins/integrations` | The 247 built-in integrations, each a `pill-plugin.json`, an icon and an `AUDIT.md`. |
| `forges` | Each forge's own CLI (`gh`, `glab`, `fj`) as data: how it is found, how it says who is signed in, and how it is asked about a pull request. A hub can be given a folder of its own (`PILL_HUB_FORGES`). |
| `harnesses`, `providers` | What each agent CLI (Claude Code, Codex, Codex Security, Antigravity, OpenCode, Pi, Muse Code) and each sign-in provider is, as data. |
| `vendor/pill-link` | The [pill.link](https://github.com/pill-tech/pill-link) relay's crates, vendored at a pinned commit until they are published. |
| `changelog` | The What's New feed for each release channel. |
| `packaging`, `scripts` | Release packaging (the pinned Cua Driver, Homebrew, the macOS node app) and the build, release and `wip/*` branch scripts. |
| `e2e` | The end-to-end lanes. |

## The docs

- [`docs/architecture.md`](docs/architecture.md): the three parts (clients, hub, nodes) and how they scale.
- [`docs/plugins/integration.md`](docs/plugins/integration.md),
  [`docs/plugins/channel.md`](docs/plugins/channel.md),
  [`docs/plugins/place.md`](docs/plugins/place.md) and
  [`docs/plugins/pill-plugin.schema.json`](docs/plugins/pill-plugin.schema.json): writing a plugin of
  each kind, and the one schema every manifest is checked against.
- [`docs/pill-sandbox-plugin-spec.md`](docs/pill-sandbox-plugin-spec.md): the sandbox provider protocol.
- [`docs/reproducible-builds.md`](docs/reproducible-builds.md): verifying a signed release and reproducing its binaries from source.
- [`docs/sessions-format.md`](docs/sessions-format.md): the open session format, for bringing past work with an agent into Pill from any tool.
- [`docs/licenses.md`](docs/licenses.md): what Pill carries, links and bundles, and under which licenses.

`client/sync` builds and tests on its own: `npm ci && npm test` (Node 22.4 or later, and cargo for
the stand-in hub it dials). `npm run scale` runs a scale and latency simulation against a release
build of the real hub, with this client's own engine as its clients (`bench/scale.ts`). That hub
comes from `npm run stand-in`, so it also has test features that a shipped one does not
(`.config/hakari.toml`).

## Rules of the project

These are not preferences. A change that breaks one is wrong, however useful it looks.

1. **Pill is a general product.** Nothing built into it is tuned to one person, one kind of work or
   one tool. Before adding or changing anything, ask whether it would make sense to someone
   running a product launch or a legal matter. If it only helps one person's setup, it does not go
   into Pill. It goes into that person's own rules, roles, routines, integrations or skills, which
   are what Pill exists to hold.

   So a fault that shows up only because of how one person uses a channel, a tool or a machine is
   not fixed in Pill. For the same reason, no fixed label or default may name a tool or a kind of
   work, and no feature may depend on one integration. The external tools that agents use on a
   member's behalf come into Pill as plugins instead. Even the built-in integrations are an opt-in
   catalog in the same `pill-plugin.json` format as a plugin a member writes, and none is on until
   a member turns it on.

2. **Everything is a command.** Whatever the interface can do, an agent can do through MCP and a
   person can do from the command line, because all three are generated from one list. That also
   means a feature that exists only in the interface cannot be written.

3. **Nothing is built into the app for moving in from another tool.** A move is work like any
   other, so agents do it through the same commands.

4. **No undocumented network calls, and no telemetry.** Apart from the default update checks and
   runtime downloads listed in [`SECURITY.md`](../SECURITY.md), Pill makes only the outbound
   connections the owner configured. No inbound webhooks either: integrations and channels connect
   outward and backfill by polling.

5. **One web client in thin shells over the system's own web view.** No bundled browser.

6. **Upstream's files stay as upstream ships them.** Pill's code lives here, and any change to an
   upstream file is kept as small as possible and recorded with its reason.
