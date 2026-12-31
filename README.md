<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="assets/brand/pill-dev-lockup-on-dark.svg" />
    <source media="(prefers-color-scheme: light)" srcset="assets/brand/pill-dev-lockup-on-light.svg" />
    <img alt="pill.dev" src="assets/brand/pill-dev-lockup-on-dark.svg" width="280" />
  </picture>
</p>

<div align="center">

[简体中文](README.zh-CN.md) | [繁體中文](README.zh-TW.md) | **English**

</div>

<p align="center">
  <strong>Take the pill. Let go of control.</strong><br />
  An open-source, self-hosted workspace where every project is its own hive mind. Talk to it across a
  hundred threads at once, and it builds, ships, markets and runs the project end to end.
</p>

<p align="center">
  <a href="#install"><strong>Install</strong></a> &nbsp;·&nbsp;
  <a href="#macos"><strong>macOS</strong></a> &nbsp;·&nbsp;
  <a href="#linux"><strong>Linux</strong></a> &nbsp;·&nbsp;
  <a href="#scripts--servers"><strong>Scripts &amp; Servers</strong></a> &nbsp;·&nbsp;
  <a href="#build-from-source"><strong>Build from Source</strong></a> &nbsp;·&nbsp;
  <a href="https://github.com/pill-tech/pill/releases/latest"><strong>Releases</strong></a> &nbsp;·&nbsp;
  <a href="https://pill.dev"><strong>pill.dev</strong></a> &nbsp;·&nbsp;
  <a href="https://pill.dev/discord"><strong>Discord</strong></a>
</p>

<p align="center">
  <a href="#why-pill">Why</a> &nbsp;|&nbsp;
  <a href="#one-hive-mind-per-project">Hive mind</a> &nbsp;|&nbsp;
  <a href="#what-it-looks-like">What it looks like</a> &nbsp;|&nbsp;
  <a href="#deliverables-and-files">Deliverables</a> &nbsp;|&nbsp;
  <a href="#integrations-and-plugins">Integrations</a> &nbsp;|&nbsp;
  <a href="#how-it-is-built">How it is built</a> &nbsp;|&nbsp;
  <a href="#security-and-privacy">Security</a> &nbsp;|&nbsp;
  <a href="#run-it-yourself">Run it yourself</a> &nbsp;|&nbsp;
  <a href="#community">Community</a> &nbsp;|&nbsp;
  <a href="#license">License</a>
</p>

---

## Install

One line, on macOS or Linux:

```bash
curl --proto '=https' --tlsv1.2 -fsSL https://pill.dev/install.sh | bash
```

It asks what to install, and nothing downloaded runs until the release's signature and checksums
check out:

1. **Desktop app:** Pill in its own window on this computer.
2. **Server:** an always-on hub for a server, a VM or a Mac with no screen, opened from your phone or
   browser.
3. **Join an existing hub:** lets a hub you already run use this machine for its agents.

Or install the desktop app by hand:

### macOS

**[Download Pill for macOS](https://pill.dev/dl/mac?utm_source=readme)** (`.dmg`, Apple Silicon & Intel)

Or with Homebrew:

```bash
brew install --cask pill-tech/tap/pill
```

### Linux

**[Download Pill for Linux](https://github.com/pill-tech/pill/releases/latest)** from the latest release,
for `x86_64` and `ARM64`. In the folder you downloaded it to, set `v` to its version (for example
`v=1.0.4`), then:

| Package | Install the downloaded file |
| --- | --- |
| Ubuntu / Debian (`.deb`) | `sudo apt install ./Pill-v$v-linux-$(uname -m).deb` |
| Fedora / RHEL (`.rpm`) | `sudo dnf install ./Pill-v$v-linux-$(uname -m).rpm` |
| Any distribution (`.AppImage`) | `chmod +x ./Pill-v$v-linux-$(uname -m).AppImage && ./Pill-v$v-linux-$(uname -m).AppImage` |

### Scripts & Servers

Say what to install and it asks nothing. An always-on hub, as a service (systemd on Linux, launchd
on macOS):

```bash
curl --proto '=https' --tlsv1.2 -fsSL https://pill.dev/install.sh | bash -s -- --hub
```

`--desktop`, `--hub-only`, `--node`, `--cli-only` and upgrades: [Install a release](#install-a-release). Building it
yourself: [Build from source](#build-from-source).

### iPhone, iPad and Android

**[Get Pill on the App Store](https://pill.dev/dl/ios)** for iPhone and iPad.

**[Get Pill on Google Play](https://pill.dev/dl/android)** for Android.

**[Get Pill on F-Droid](https://fdroid.pill.dev/)** from Pill's own repository, or download the APK
from the same page. The F-Droid build has no push notifications.

Both are companion apps: they pair with your hub on a Mac or Linux machine.

---

## Why Pill

Getting one agent to do one piece of work well is no longer the hard part. The hard part is a whole
project, where a feature, a fix, a launch and the docs for all three move at the same time. Each
of the usual ways to stretch agents across that much work breaks somewhere:

1. **Everything goes through one thread.** Five initiatives that could run side by side wait in
   line for one context, and that context fills up long before the work is done. The usual fix is
   to give the thread sub-coordinators, but that is middle management: a human answer to a human
   problem. People need org charts because people want things besides the work, and somebody has
   to reconcile those wants. Agents want nothing besides the work, so a manager placed between
   them has nothing to reconcile and only spends tokens deciding things that needed no decision.
2. **Ten threads that know nothing of each other.** Skip the hierarchy, give each initiative a
   thread of its own, and the work does run in parallel. But nothing connects those threads except
   you. You copy context from one into the next, you notice when a change in one has made another
   stale, and you open the next tab when it is time. The middle manager is gone only because you
   took the job: you are now the scheduler and the release manager.
3. **A bot per department.** Dividing the work by department looks more organized, with an
   engineering bot, a design bot and a marketing bot. But each one knows only its own corner, so
   the work breaks at every handoff between them. Shipping a feature and announcing it are two
   halves of one job, and they belong in the same project.

All three fail for the same reason. The project lives nowhere that every agent can reach, so it
ends up squeezed into one context, carried in your head, or divided between bots.

## One hive mind per project

Agents already share model weights and a filesystem. What they have lacked is the project itself:
a shared memory of it, and a live view of what is happening in it right now. Pill keeps both, per
project, on one self-hosted **hub**. Two parts hold the memory, and two show the live view:

- **Recall** holds what was said: the project's conversations and decisions, including sessions
  imported from the agent CLIs you already use. It searches the words themselves, never a summary
  of them, so it can't drift.
- **A project wiki** holds what was settled: Wiki docs for specs, decisions, brand notes and
  runbooks, kept current by the agents that change them.
- **Live state** shows what exists right now, across the project's workspaces, git worktrees,
  branches, Deliverables and files.
- **An agent board** shows who is doing what: every active task, its lease, its dependencies and
  its results.

Every thread in a project works from these four, and that is what turns many agents into one mind.
Open five threads, twenty or a hundred, ask each for something different, and every one knows what
the others are doing. In effect you are talking to the same mind in a hundred places at once.

That shared knowledge is what lets the work coordinate itself. A thread in flight notices a related
change, waits until the pieces that belong together are ready, and updates the docs, visuals and
release notes when something upstream moves. None of it needs a manager, because each thread can
read for itself what a manager would have had to tell it. Each project does have a **Hive**, but
it is a thin liaison between you and the work, not a boss over the agents doing it. Those workers
ask each other directly instead of queuing on the Hive.

**Decisions are kept, not just made.** Each project has a **Decisions** ledger: the choices,
constraints and reversals you settle in a Discussion are recorded with the message they came from.
A project's Hive can also ask another open project's Hive directly for status or a handoff, while a
sealed compartment stays walled off in both directions.

**Roles follow model strengths, not job titles.** A project with no org chart still has roles, for
a different reason: models are good at different things. One suits implementation and review,
another coordination and copy, another driving a browser. For each role you pick the model, the
harness (the agent CLI that runs it) and the effort.

**Skills live on the hub.** A skill is a folder of instructions and scripts, kept once in
**Settings → Skills** and scoped to the projects (and, if you choose, your assistant and Home
threads) and to the machines, Sandboxes or VMs where it may run. Before each turn, the thread's own
working folder gets exactly the skills that apply to it, where its harness looks for them, on all
seven harnesses. They are kept out of Git, so the project's repository never changes, and a skill
taken away is gone by the next turn.

**Outcomes and Tasks, not cards.** Roles settle who does the work, and Outcomes settle what gets
done first. An Outcome is a result you want, and its Tasks are the work that gets you there. Work
is ranked by the Outcome it serves, so your limited usage goes to what matters most. And nobody
drags an Outcome to done: it is done when nothing is left to do for it, and the hub holds you to
that by refusing to close one (`outcome.close`) while a Task is still owed.

**Projects stay apart.** A hive mind covers one project. There is no single brain for everything
you do: each project has its own Recall, board, wiki, Outcomes and roles, and its agents work
inside it. Where the separation has to be strict, a sealed compartment walls its projects off from
every project outside it.

Two things live outside every project. **Home threads** talk straight to a model. A **personal
messaging assistant** handles your own life on its own channels: messages on iMessage (through
Sendblue, Linq or Photon), WhatsApp and Telegram reach it, gated by each contact's trust tier
(Owner, Trusted, Read-only, Fine-tuned, Blocked). It keeps Recall apart per contact, and anything
going to another person can wait as a draft in **Inbox**. Each contact can also have a wiki of
lasting facts about them, and each of their turns opens with its index. Group chats keep a list of
their members and note who wrote each message. A group has no wiki of its own: a trusted group
writes only to its members' wikis and can also read those of other contacts who are not blocked or
sealed, and a read-only group can only read those of its read-only members. A blocked contact, or
one sealed into a compartment, gets no contact wiki at all.

## What it looks like

With the coordination handled underneath, there is little left for you to manage. You spend your
time in two places:

1. **Discussions** are the threads you open yourself, where you set direction, ask how things are
   going and change course. Open as many as you like in a project, since they all share its mind.
   The workers' own threads stay out of the way in **Agent Activity**. When a thread asks another
   model for a second opinion, the consult runs inline as a card you can follow live, keeps its
   session warm for follow-up turns, folds its earlier turns away, and can be paused or stopped in
   place. On a desktop or an iPad held sideways, two threads can sit side by side in split panes,
   and `Cmd+K` (`Ctrl+K`) opens a command palette that goes anywhere and runs actions in place.
2. **Inbox** is where the work comes back to you: **Asks** for what needs your call (releases to
   approve, visuals to review, outbound drafts to send, access to grant, a key to paste) and
   **Notices** for finished Deliverables and release notes. You choose how much reaches you, from
   every engineering decision to almost nothing. What does reach you can also arrive as a browser
   or desktop notification, held to your quiet hours and to each project's own setting. **Quick
   review** steps through the Asks that wait one at a time from the keyboard: a number picks an
   option, `Enter` answers and `S` opens Snooze.

That is what letting go of control means here: you keep as many of the decisions as you want, and
hand over the coordination.

Here is one request followed through one project, a chat app:

- **Ship it.** You ask for end-to-end encryption. The hive mind splits that Outcome into Tasks,
  runs workers in their own worktrees or Sandboxes, reviews and tests the result, and brings the
  release to **Inbox** if you asked to approve releases. You state the release policy once
  ("critical fixes right away, the rest every 48 hours"), and every release after that follows it.
- **Market it from the same project.** The hive mind already knows what shipped and has your brand
  notes in the wiki, so it drafts the posts and graphics from what was actually built. You leave a
  note on the spot you want changed and approve. If the feature changes before launch, the drafts
  change with it.

## Deliverables and files

What the hive mind hands back is more than chat. A **Deliverable** is real work output that people
and agents edit together: a spreadsheet, a document, a deck, a report, release notes, a picture, a
3D model, a recording. Each one opens in the side panel, then **Expanded** or **Full screen**, and
each one comes with the same three things:

- **Anchored notes.** Pin a note to the exact cell, paragraph, slide, region, line, 3D point or
  moment on a timeline, and an agent answers it in place.
- **Revisions and Compare.** Every save by a person or an agent is a revision, and **Compare** puts
  revisions side by side.
- **A viewer for its kind of file:** Office files (`.xlsx`, `.docx`, `.pptx`), PDFs, images, 3D
  models (glTF, GLB, STL, OBJ and PLY), audio and video on one scrubbable timeline, CSV and data
  grids, and code, Markdown, diffs, Mermaid and HTML.

**Pill Office** is built in: there is no office server, container or Docker to install. A workbook,
a document or a deck opens instantly in the browser, on desktop, iPad and phone, and you edit it
right there. At the center of it is Pill's own Rust crate ([`pill/crates/office`](pill/crates/office)),
compiled to WebAssembly for the editors ([`pill/crates/office-wasm`](pill/crates/office-wasm)), which
keeps the original file as the source of truth so that a person and an agent change a real document
the same way without damaging it. The crate checks every package for zip bombs, path traversal and
XXE before reading it, inspects sheets, paragraphs and slides by stable ids, takes edits as typed,
checked operations that rewrite only the XML they target while copying everything else (charts,
macros, masters, media) byte for byte, and computes a semantic diff between revisions.
Anything it does not edit is shown read-only and kept as it was, never silently changed. In Word
(`.docx`) documents, people and agents can both accept and reject native tracked changes, make
tracked edits of their own, and add, reply to, resolve and delete margin comments. In the editor,
tracked changes show as All, Simple or Clean markup, filter by author, and undo like any other edit.

**Files** ([`pill/crates/files`](pill/crates/files)) takes the same care with everything else on
disk. It is one view of every folder on every machine you connect:

- **Quick Go-To** finds any file or folder from a few letters of its name, across home folders,
  external and removable volumes, cloud drive folders and project folders.
- **Safe saves.** A save is staged beside the file, journaled, and committed by one rename, and
  only if the file is still the version the editor last saw. A save another program made in the
  meantime is a conflict, never an overwrite, and every replaced version is kept and can be
  restored.
- **Confined reads.** An agent reads only inside the places it is given, with `..` and links
  resolved first. Whatever the place, it never reads keys, cloud logins, keychains or Pill's own
  state.
- **Streaming.** Video, audio, large PDFs and downloads stream over HTTP `Range` with short-lived
  tickets, so no device token ever goes in a URL.

**Views** put tools of your own in the sidebar. Ask an agent for a dashboard, a tracker or a form,
and it builds one and publishes it to a project's sidebar, or to Home's. Each View runs in an
isolated frame, keeps its state per member, and reaches only what a thread of its project could.
Sign-ins a View uses are sealed in `keys.db` and opened only for the member running it. Any
Deliverable can be pinned to the sidebar too, one click away.

Four more pieces ship today:

- **Dictation** through the hub, for every screen and every channel's voice notes, with local
  Whisper or Parakeet models that the hub downloads and checks, and cleanup afterwards.
- **Computer use** on [Cua Driver](#computer-use-by-cua-driver), bundled with release builds and
  the desktop app.
- **Project Capsules:** a distinctive Capsule icon for every new project, with matching visuals
  during first sync and when a project ships an Outcome.
- **Desktop app** ([`pill/desktop`](pill/desktop)): a Tauri v2 shell that starts the hub and
  `pill-node` on loopback, with no bundled browser.

## Integrations and plugins

A project's tools live outside Pill: its repository, its tracker, its storefront, its mailbox. To
reach them, Pill ships an audited, opt-in catalog of **247 built-in integrations**
([`pill/plugins/integrations`](pill/plugins/integrations)). Nothing installs, runs or connects until
you turn one on, and each one is granted per project.

| Category | Built-in examples |
| --- | --- |
| Everyday & Personal | Google Workspace, Email, Calendar & Contacts, Apple Calendar, Slack, iMessage, WhatsApp |
| Files, Notes & Documents | Notion, Apple Notes, Dropbox, Box, Nextcloud Files, Document Converter, Searchable PDFs |
| Web, Media & Design | Web Browser, Your Browser, Figma, Blender (through Baku), FreeCAD, Audio & Video Converter |
| Projects & Tasks | Asana, ClickUp, Trello, Airtable, Apple Reminders, Productboard, Canny, Dovetail, Zoho Projects |
| Business, Finance & Sales | Shopify, Xero, PayPal, HubSpot, Zendesk, Mercury |
| Security & Privacy | Bitwarden, OpenBao, Tailscale, Trivy |
| Research & Data | Local Data & CSV Queries, Hugging Face, marimo, Quarto, Typst |
| Software & Cloud | GitHub, GitLab, AWS, Azure, Google Cloud, Cloudflare, Vercel, Docker, Better Stack |

Audited is meant literally: every integration has an `AUDIT.md` beside its manifest and records
its upstream source and license. Of the 247, 121 are open-source CLIs, 25 are open-source local
MCP servers and 101 are services' official hosted MCP servers. Where a hosted MCP server asks you
to sign in, you do it in your browser, and the hub runs that sign-in itself and keeps the token, so
no program runs on a machine for it. Local installs pin an exact version and check every downloaded
release archive against its SHA-256. Upstream telemetry opt-outs are set, and self-update commands
are blocked.

Turning one on is only the first gate. Who may use it, where it runs and how its events arrive are
each settled separately:

- **Profiles and project access.** An integration holds named profiles (a work GitHub and a
  personal one, say), and a project reaches a profile only through a grant with a capability tier
  (`read_only`, `standard` or `admin`). A thread that needs more asks in **Inbox**.
- **Run it anywhere, keep the keys home.** A thread on another machine or in a cloud Sandbox can
  use remote MCP integrations, which the hub calls directly, and every connected local integration,
  through the hub (`integration_exec`, `pill-tool` on the Sandbox's `PATH`, or the hub's MCP
  bridge). That reach is on by default; turn "Other machines and sandboxes" off for a connection in
  **Settings → Integrations** to keep it on its own machine. The hub checks the grant first, then
  forwards the call to the machine that hosts it, which sends back only scrubbed output, never a key
  or token. A CLI runs there in the OS's own sandbox (`sandbox-exec` on macOS, Landlock on Linux),
  as do most local MCP servers; a few that are the machine's own, such as Dia, run with that
  machine's own access.
- **Events without webhooks.** Nothing calls in. An integration can declare `stream` or `poll`
  triggers instead: an outbound connection or a timed check, deduplicated, that wakes a routine. A
  filter script can drop what doesn't matter before any agent wakes, so no tokens are spent on it.

**Your own plugins use the same format.** Every built-in is a folder with a `pill-plugin.json` and
an icon, described by the same open JSON Schema as a plugin you or an agent writes. How much of
that you can use today depends on the kind. Messaging channels (`kind: "channel"`) and sandbox
providers (`kind: "sandbox"`) can be attached now (`plugin.attach`): the hub checks them first,
then runs them like the built-in ones. Integrations (`kind: "integration"`) are added in
**Settings → Integrations → Add custom plugin**, from a `pill-plugin.json` on one of your machines
or by asking an agent to write one. The hub checks it against the schema and keeps it in test, out
of every agent's reach, until you approve it on its page. The starter package and spec below show
how to write one. The shared `kind: "place"` form is documented and loads once its host ships. You
don't have to write any of these yourself, either: an agent in Pill can write a plugin for you from a
built-in brief, test it, and ask in **Inbox** before a channel or sandbox plugin is attached.

- [Integration plugins](pill/docs/plugins/integration.md), with a
  [starter package](pill/plugins/template-integration/README.md)
- [Channel plugins](pill/docs/plugins/channel.md), with a [template](pill/plugins/template-channel)
- [Place plugins](pill/docs/plugins/place.md) and the
  [sandbox provider protocol](pill/docs/pill-sandbox-plugin-spec.md)
- [`pill-plugin.schema.json`](pill/docs/plugins/pill-plugin.schema.json), the schema every manifest
  is checked against

To check a plugin:

- `pill plugin test <path>` runs a channel package against a stand-in hub.
- `pill-hub plugin test <path>` runs a sandbox provider.
- `check-jsonschema --schemafile pill/docs/plugins/pill-plugin.schema.json <path>/pill-plugin.json`
  checks one manifest against the schema.
- `cargo test -p pill-plugin --test schema_validation`, run inside `pill/`, checks every manifest
  under `pill/plugins/`.

---

## How it is built

Underneath, Pill is written in Rust, with a SolidJS client, and it is built around one split:
**where state lives** is kept apart from **where work runs**. The hub holds the state, and a node
on each machine you connect does the work.

| Part | Path | What it does |
| --- | --- | --- |
| **Hub** (`pill-hub`) | [`pill/crates/hub`](pill/crates/hub) | The source of truth: the record, Recall, the board and wiki, Deliverables, accounts and sign-ins, integrations, usage. Serves the web client. |
| **Record** (`pill-record`) | [`pill/crates/record`](pill/crates/record) | A SQLite state machine with deterministic reducers, actor permissions, sealed compartments and an event history. |
| **Protocol** (`pill-proto`) | [`pill/crates/proto`](pill/crates/proto) | The types every part shares: ids, rows, commands and events. |
| **Gateway** (`pill-gateway`) | [`pill/crates/gateway`](pill/crates/gateway) | A separate process for API-provider model requests: swaps a thread's token for the provider key and counts usage. Its streams survive a hub restart. |
| **Dictation worker** (`pill-dictation-worker`) | [`pill/crates/dictation-worker`](pill/crates/dictation-worker) | Keeps a local Parakeet model loaded between recordings, in a small process apart from the hub that holds no keys or data. |
| **Node** (`pill-node`) | [`pill/crates/node`](pill/crates/node) | Runs on every machine you connect and dials out to the hub. Drives Claude Code, Codex, Codex Security, Antigravity, OpenCode, Pi and Muse Code in their own worktrees, in an isolated microVM, or in a cloud Sandbox. |
| **Sync** (`pill-sync`, `@pill/sync`) | [`pill/crates/sync`](pill/crates/sync), [`pill/client/sync`](pill/client/sync) | One typed WebSocket feed that keeps each screen's local copy current. Moving between screens doesn't wait on the network. |
| **Client** | [`pill/client/app`](pill/client/app) | The SolidJS app for desktop and mobile browsers, in dark mode and light mode. |
| **Desktop and mobile shells** | [`pill/desktop`](pill/desktop), [`pill/mobile`](pill/mobile) | Tauri v2 for macOS and Linux; Capacitor for iOS and Android. Both show the same web client in the system's own web view. |
| **Files** (`pill-files`) | [`pill/crates/files`](pill/crates/files) | Listing, reading, searching and crash-safe saving of files on a machine, confined to the places given; Quick Go-To. |
| **Office** (`pill-office`) | [`pill/crates/office`](pill/crates/office) | The built-in Office engine: safe, semantic `.xlsx`, `.docx` and `.pptx` validation, inspection, patching and diffing in pure Rust. |
| **Office in the browser** (`pill-office-wasm`) | [`pill/crates/office-wasm`](pill/crates/office-wasm) | The Office engine as single-threaded WebAssembly, for the editors in the web client: no server, no container, no Docker. |
| **PDF in the browser** (`pill-pdf-wasm`) | [`pill/crates/pdf-wasm`](pill/crates/pdf-wasm) | The PDF engine (Darkline's pure-Rust `reader-ops`) as single-threaded WebAssembly for the web client. A Cargo workspace of its own, kept out of `pill/Cargo.toml`. |
| **Plugins and CLI** (`pill-plugin`) | [`pill/crates/plugin`](pill/crates/plugin), [`pill/plugins`](pill/plugins) | The plugin runtime and conformance test, the `pill` CLI, the 247 built-in integrations, and the built-in channels (iMessage through Sendblue, Linq or Photon, WhatsApp, Telegram) with templates for channels and integrations. |
| **Sandbox SDK** (`pill-sandbox-sdk`) | [`pill/crates/sandbox-sdk`](pill/crates/sandbox-sdk) | The Pill Sandbox Plugin API (v1 to v1.3) as types and helpers: what a provider's plugin is built on. v1.2 adds sizes and GPUs; v1.3 adds Apple Silicon macOS Sandboxes. |
| **Sandboxes** (`pill-sandbox-*`) | [`pill/crates/sandbox-boat`](pill/crates/sandbox-boat) and the other `pill/crates/sandbox-*` | The nine built-in sandbox providers ([boat.dev](https://boat.dev), [instabox.sh](https://instabox.sh), [daytona.io](https://daytona.io), [e2b.dev](https://e2b.dev), [boxd.sh](https://boxd.sh), [sprites.dev](https://sprites.dev), [modal.com](https://modal.com), [blaxel.ai](https://blaxel.ai), [morph.so](https://morph.so)), each a plugin on the same protocol as a custom one. instabox.sh and daytona.io also run macOS Sandboxes. |
| **Git confine** (`pill-git-confine`) | [`pill/crates/git-confine`](pill/crates/git-confine) | Runs Git in a folder someone else may write without reading that repository's own config. |
| **Git handoff** (`pill-git-handoff`) | [`pill/crates/git-handoff`](pill/crates/git-handoff) | Hands a thread's branch to another place as a checked Git bundle, through the hub. |
| **Trigger engine** (`pill-trigger-engine`) | [`pill/crates/trigger-engine`](pill/crates/trigger-engine) | What an integration's polled trigger keeps and passes on: each event once, each change of state, the same on a node and in the hub. |
| **Releases** (`pill-release`, `pill-watchdog`) | [`pill/crates/release`](pill/crates/release), [`pill/crates/watchdog`](pill/crates/watchdog) | Signed release manifests checked before a byte runs, What's New, and hub updates that snapshot first and roll back when the new hub doesn't come up. |
| **Supervisors** (`pill-shim`, `pill-coalition`) | [`pill/crates/shim`](pill/crates/shim), [`pill/crates/coalition`](pill/crates/coalition) | Keep long-running processes alive across a node restart, and give a node's children on macOS CPU of their own. |

Four properties shape everything built on that split:

- **Every capability is a command.** Whatever the app can do, an agent can do through MCP tools
  and a person can do from the command line.
- **One account or one API provider per harness.** The hub keeps every sign-in and API key, and
  what reaches a machine depends on the harness. Six of the seven harnesses sign in once at the hub
  on their own accounts: Claude Code, Codex, Codex Security (on Codex's own sign-in), Antigravity,
  OpenCode (its console sign-in) and Muse Code (its Meta sign-in). Claude Code, Codex, Codex
  Security and OpenCode get a short-lived access token for the turn they are running, never the
  refresh token. Muse Code gets only an API key the hub mints from its sign-in, so Meta's token
  never leaves the hub. Antigravity's client renews its token mid-turn, so its node also gets the
  refresh token and the OAuth client it needs, unless the hub leases Antigravity accounts from a
  grant broker, in which case the node gets only the leased token. Pi runs only on an API provider.
  A harness on an API provider sends its requests through the gateway, which holds the key.
- **Run work anywhere.** Connect laptops, build servers or cloud Sandboxes: nine built-in
  providers (boat.dev, instabox.sh, daytona.io, e2b.dev, boxd.sh, sprites.dev, modal.com, blaxel.ai
  and morph.so), or your own through the
  [sandbox plugin API](pill/docs/pill-sandbox-plugin-spec.md). Its v1.2 adds sizes and GPUs; its
  v1.3 adds Apple Silicon macOS Sandboxes on instabox.sh and daytona.io. Commands can run in a
  per-machine microVM ([libkrun](https://github.com/libkrun/libkrun)). A thread can also start
  threads and run commands on another of your machines its project reaches, unless you turn off
  **Remote commands** there (Settings → Places → Remote commands, on by default). Each command is
  asked in **Inbox** unless a standing approval for its project covers it; answering **Always**
  adds one, which you can revoke on that same page. Agents never read your keys and logins on any
  machine.
- **Move the hub, keep the work.** `workspace.move_hub` snapshots every database, checks it with
  SHA-256 and demotes the old hub so it can never take over again.

More detail lives in [`pill/docs/`](pill/docs): [architecture](pill/docs/architecture.md),
[reproducible builds](pill/docs/reproducible-builds.md) and [plugins](pill/docs/plugins/integration.md).

---

## Security and privacy

A workspace that remembers everything about your projects has to be one you control, so Pill is
built to run on your machines and to answer only to you:

- **No telemetry.** No analytics, no crash reporting. By default Pill checks for updates to itself
  and to the agent CLIs you have installed, and downloads the runtimes it needs: the Isolated VM
  image, the agent CLIs that run in it, and `pill-node` for a cloud sandbox that lacks it. Every
  other outbound connection belongs to something you set up. All of them are listed in
  [`SECURITY.md`](SECURITY.md), and a call that isn't on that list is a bug.
- **Self-hosted state.** Your record, transcripts and imported sessions stay on your hub.
  Credentials are sealed in `keys.db` with a master key from the environment, a key file or the
  OS key store (macOS Keychain, the Linux Secret Service, Windows Credential Manager), and are
  never shown back through a tool.
- **Secrets stay out of the conversation.** When an agent needs an API key or a password, it asks
  in **Inbox**. The value you paste goes straight to `keys.db`, never to a chat or a transcript,
  and the agent learns only its name. A job or routine that needs it gets it by name, only where
  its work may reach, and anything it prints of a secret is redacted from its output. The Vault
  keeps each secret as what it is: an API key, a login, a one-time-code (TOTP) key, a payment card,
  or a form with fields of your own. While the `pill.link` relay is on, a secret can also come in
  through a single-use link to an end-to-end encrypted form at `secrets.pill.link`, so whoever
  holds it types it there, never into a chat.
- **Cards are used only as you allow.** Each card has its own policy, for each project and for your
  assistant: every use is asked in **Inbox** as a spend (the default), or granted outright, with an
  optional cap on each use. The agent never sees the card's number. The node on one of your own
  machines, never a cloud Sandbox, types each field into the agent's own browser tab on a secure
  page, and says back only whether it took.
- **No inbound webhooks.** Integrations and channels connect outward (SSE, WebSocket, long-poll)
  and backfill by polling, so the hub needs no public port.
- **Reach it your way.** You reach the hub over Tailscale, or over your own address behind your
  own TLS. It can also dial out to a [pill.link](https://github.com/pill-tech/pill-link) relay,
  which carries end-to-end encrypted traffic between your devices and your hub that it can't read.
  That connection is off until you turn it on; it then dials `https://pill.link`, or a relay you run
  yourself from the same open source (vendored in [`pill/vendor/pill-link`](pill/vendor/pill-link)).
  Temporary file download links, made only when you or an agent asks for one, are not end-to-end
  encrypted: the file streams over HTTPS through the relay (`dl.pillusercontent.com` on the hosted
  one), which could read it. See [`SECURITY.md`](SECURITY.md).
- **Agents can't approve themselves.** Thread state comes from the harnesses' structured events,
  never from parsing agent text, and text an agent reads can't approve anything.

Found a vulnerability? Email **security@pill.dev**, not a public issue. See [`SECURITY.md`](SECURITY.md).

---

## Run it yourself

### Install a release

The quick start is under [Install](#install). The rest of this section is the detail behind it.

At a terminal, the one line asks what to install. With one of these options after `| bash -s --`, it
asks nothing:

| Option | Installs |
| --- | --- |
| `--desktop` | The desktop app: `Pill.app` on macOS; the `.deb`, `.rpm` or `.AppImage` that fits on Linux |
| `--hub` | The programs, then a hub and a node beside it, as a service |
| `--hub-only` | The same with no node on this machine. Other machines can join it once it has an address they can reach: [Add a machine](#add-a-machine) |
| `--node` | The programs, then this machine as a node of a hub elsewhere, as a service |
| `--cli-only` | The programs alone: the `pill` CLI, the hub, the node and the rest |

The programs go into `~/.local/bin` (`/usr/local/bin` for root with a service). With no terminal (CI,
cloud-init), or with `--non-interactive` or `PILL_NONINTERACTIVE=1`, it never asks: the programs alone,
unless an option says more. Whatever it installs is checked first against the release's signed
manifest, by size and SHA-256.

`--hub` runs a hub as a service: a systemd unit on Linux, and on macOS a launchd agent
(a LaunchDaemon as root). It makes a workspace on the first run, waits until the hub says it is
healthy, and prints a pairing link.

```bash
curl --proto '=https' --tlsv1.2 -fsSL https://pill.dev/install.sh | bash -s -- --hub
```

On a headless server, run it as root with `--service-user <user>`. The service then runs as that
user, with its data in `/var/lib/pill-hub` (on macOS, `/Library/Application Support/Pill/hub`):

```bash
curl --proto '=https' --tlsv1.2 -fsSL https://pill.dev/install.sh | sudo bash -s -- --hub --service-user <user>
```

To stop and remove the service (add `sudo` if you set it up as root):

```bash
curl --proto '=https' --tlsv1.2 -fsSL https://pill.dev/install.sh | bash -s -- --uninstall-hub
```

To run this machine as a node of a hub elsewhere, put the join token the hub gives you in a file only
you can read, and give its address (as root, add `--service-user <user>`):

```bash
curl --proto '=https' --tlsv1.2 -fsSL https://pill.dev/install.sh | bash -s -- --node --hub-url ws://<address>:<port> --join-file <file>
```

It joins first, then runs as a service that holds no token: the node's key stays in its data folder
(`~/.pill/node`; for root, `/var/lib/pill-node`, or on macOS
`/Library/Application Support/Pill/node`). Run it again with `--node` alone to upgrade.
`--uninstall-node` stops and removes the service, and keeps the data.

- **Options:** `--data <dir>` sets where the data goes and `--clients <host:port>` sets where the hub
  listens (`127.0.0.1:7420` by default). `--help` lists the rest.
- **Upgrading:** run the same line again. The hub keeps its data folder, address and user, and whether
  it has a node beside it (`--hub-only` or `--with-node` changes that), and where it takes other
  machines (`PILL_HUB_NODES`, `PILL_HUB_NODES_URL`), and reloads onto the new programs. Once it runs, Settings → Updates also updates the hub and every
  machine you connected from the app, and can do it by itself (**Auto-update**: off by default,
  non-interrupting updates only, or all).
- **Removing:** `--uninstall-hub` never deletes the data folder, and on Linux it leaves
  `pill-hub.service.d/` drop-ins in place.

Every `--hub` run rewrites the whole unit or plist, so other edits made in the file itself don't
survive. On Linux, put your changes in a drop-in instead (`systemctl edit pill-hub.service`, with
`--user` for a user's own hub); launchd has no drop-ins. Change the data folder and address only
with `--data` and `--clients`, never in a drop-in: a later `--hub` refuses a drop-in that sets
`PILL_HUB_DATA` or `PILL_HUB_CLIENTS`, sets a `PILL_HUB_LOCAL_NODE` other than the one asked for, clears `Environment=`, has an `UnsetEnvironment=` or reads
an `EnvironmentFile=`, even when `--data` and `--clients` are given or the unit was removed. A
drop-in's `User=` is read back and kept when the unit sets none (or the same user), but a later
`--hub` refuses one that names another user than the unit's `User=` or `--service-user`. To stop
running a `--service-user` hub as that user, run `--uninstall-hub` first, then install again with
the same `--data` if you set one: a bare `--hub` keeps the `User=` it was set up with.

Each release also carries the desktop app: a `.dmg` for macOS (or
`brew install --cask pill-tech/tap/pill`), and a `.deb`, `.rpm` and `.AppImage` for Linux. The
iPhone, iPad and Android app in [`pill/mobile`](pill/mobile) only connects to a hub. It runs no
node or agents of its own. The iPhone and iPad build is on the
[App Store](https://pill.dev/dl/ios), and the Android build is on
[Google Play](https://pill.dev/dl/android) and in
[Pill's F-Droid repository](https://fdroid.pill.dev/).

### Build from source

All of this builds from one repository. You need rustup (`rust-toolchain.toml` pins the Rust
release) and Node.js 22.4 or newer, on a machine with room to spare, because the build is large.
Run every command from the repository root. The Cargo builds step into `pill/` so that they pick
up `pill/.cargo/config.toml`, as release builds do.

```bash
git clone https://github.com/pill-tech/pill.git
cd pill

# The hub, its gateway, and the pill CLI with the built-in channels
(cd pill && cargo build --release --locked -p pill-hub -p pill-gateway -p pill-plugin)

# The node (a workspace of its own, because it links the engine)
(cd pill && cargo build --release --locked --manifest-path crates/node/Cargo.toml)

# The web client (it builds @pill/sync from source: install sync's dependencies first)
(cd pill/client/sync && npm ci)
(cd pill/client/app && npm ci && npm run build)
```

Verifying a signed release, and reproducing its binaries from source, is covered in
[`pill/docs/reproducible-builds.md`](pill/docs/reproducible-builds.md).

### Start a hub

```bash
export PILL_HUB_DATA="$HOME/.local/share/pill-hub"
./pill/target/release/pill-hub init --workspace "My hive" --owner "You"

PILL_HUB_CLIENTS=127.0.0.1:7420 \
PILL_HUB_APP="$PWD/pill/client/app/dist" \
PILL_HUB_LOCAL_NODE="$PWD/pill/crates/node/target/release/pill-node" \
./pill/target/release/pill-hub run
```

That last command brings up the rest. The hub starts the `pill-gateway` binary that sits next to
its own, starts and pairs a node on this machine from `PILL_HUB_LOCAL_NODE`, and serves the web
client from `PILL_HUB_APP` on the clients' address. It looks for its master key in
`PILL_MASTER_KEY_HEX`, `PILL_KEY_FILE`, `$PILL_HUB_DATA/master.key` and the OS key store, in that
order, and a new hub that finds none makes its own. Back that key up: without it, `keys.db` can't
be opened.

### Open the app

In a second terminal with the same `PILL_HUB_DATA`, ask for a pairing link and open it:

```bash
./pill/target/release/pill-hub cmd device.pair_link '{}'
```

Each link pairs one screen, once. The hub's own terminal can pair another at any time: run this
again, or `pill pair`, which also shows the link as a code to scan and lets you approve the screen that
opens it (`pill` alone opens the same from its home screen). Or make links in Pill under Settings,
Devices. If you lose every paired device, pair a new one this way and revoke the lost ones from it, or
stop the hub and run `pill-hub reset-devices`, which signs them all out. To reach the
hub from a phone or an iPad, use Tailscale, an address of your own, or a pill.link relay.

### Add a machine

Restart the hub with `PILL_HUB_NODES=<address>:<port>` on an address the other machine can reach (for a
hub set up with `--hub` on Linux, `Environment=PILL_HUB_NODES=<address>:<port>` in a drop-in). Then make a
join token in Pill under Settings, Places, Add machine, and use it on the other machine:

```bash
printf '%s' '<token>' | pill-node join --join-stdin --hub ws://<address>:<port>
```

Before any device is paired, `pill-hub cmd node.join_token '{}'` makes one too.

### Move the hub

The hub is not tied to the machine it started on. Start the move in Pill under Settings, Places, Move
hub: choose New machine, then Hub + machine. It gives you a token and the commands to run, which move
the hub to the new machine and start a node for it there:

```bash
./pill/target/release/pill-hub snapshot export ./hub-snapshot
# copy ./hub-snapshot to the new machine; carry the master key separately
./pill/target/release/pill-hub move-in ./hub-snapshot --token <hm_...> --with-node --data ~/.local/share/pill-hub
```

Before any device is paired, `pill-hub cmd workspace.move_hub '{"dest":{"kind":"new","mode":"with_node"}}'`
starts the move too.

---

## Community

Join the [Pill Discord](https://pill.dev/discord) for setup help, multi-agent workflows, plugins and
integrations, or to share what you are building with Pill.

- Setup questions and troubleshooting: `#support`
- Plugins, CLIs, MCP servers and sandboxes: `#integrations`
- Projects and workflows built with Pill: `#show-and-tell`
- Reproducible bugs and feature requests: [GitHub Issues](https://github.com/pill-tech/pill/issues)
- Security vulnerabilities: `security@pill.dev` (see [`SECURITY.md`](SECURITY.md))

## Contributing

Bug reports, fixes, docs and new integration, channel or sandbox plugins are welcome. Read
[`CONTRIBUTING.md`](CONTRIBUTING.md) for the layout, the test suites and the rules every change
follows. The short version:

- Pill is a general product. Nothing is built for one person's setup; that belongs in their own
  rules, roles, routines and integrations.
- No telemetry, and no undocumented network calls. Apart from the default update checks and runtime
  downloads listed in [`SECURITY.md`](SECURITY.md), Pill connects only to what the person running it
  set up.
- Never commit secrets or real personal data. Fixtures use made-up names, `example.com` addresses
  and `555-01xx` phone numbers.
- Conventional Commits, one change per pull request, with the tests that prove it.

## Built on Zeron

`pill-node` builds on [Zeron](https://github.com/zeronsh/zeron)'s MIT-licensed Rust thread engine by
Wing, which handles driving agent CLIs, normalizing their streams, MCP bridging and session
lifecycle. The engine crates live under `crates/`, and Pill keeps its changes to them few, each with
its reason. Everything above the engine (hub, record, gateway, hive, board, wiki, Recall, sync,
client, Deliverables, files, integrations, channels, sandboxes) is Pill's own. Thank you to the
Zeron team for open-sourcing such a clean foundation.

## Computer use by Cua Driver

Pill's built-in computer use runs on [Cua Driver](https://github.com/trycua/cua)
(`cua-driver`, from [trycua/cua](https://github.com/trycua/cua)), MIT-licensed, Copyright (c) 2025
Cua AI, Inc. Release builds and the desktop app ship the upstream release pinned in
[`pill/packaging/cua-driver.json`](pill/packaging/cua-driver.json), unmodified and checked against
its SHA-256. It goes in a folder of Pill's own (`share/pill/cua/` for the CLI, `Contents/Helpers`
in `Pill.app`, `/usr/lib/pill` in the Linux packages), so it never replaces a `cua-driver` you
installed yourself, and `pill/scripts/sync-cua-driver.sh` keeps the pin current. Thank you to the
Cua team for open-sourcing a driver this good.

## Deliverables, Office & PDF

Pill opens, edits and compares the files your agents make right in the page, with no server
round trip and no container, because of these open-source projects:

- **[Darkline](https://github.com/anomalyco/darkline)** by the Darkline authors (`anomalyco` on
  GitHub, `MIT OR Apache-2.0`), pinned at v1.7.9 (`735171a1`). Its pure-Rust PDF engine (`reader-ops`,
  `reader-core` and its hardened `hayro` crates) is what `pill/crates/pdf-wasm` compiles to
  WebAssembly: marking up, filling forms, signing, rearranging pages, true redaction and comparing
  revisions. Darkline's editor was also the inspiration for how PDF editing feels in Pill.
- **[IronCalc](https://github.com/ironcalc/IronCalc)** (`@ironcalc/wasm-xlsx`, `MIT OR Apache-2.0`)
  recalculates spreadsheet formulas.
- **[F-Office](https://github.com/osolmaz/f-office)** (`@f-office/core`, MIT) lays out `.docx`
  pages as Word prints them, with the metric-compatible Carlito, Caladea, Liberation Mono, Arimo
  CF and Tinos CF fonts (SIL Open Font License 1.1).
- **office-engine** (`@p10node/office-engine`, MIT) draws spreadsheets, presentation
  slides and a document's text as it is edited.
- **[PDF.js](https://github.com/mozilla/pdf.js)** by Mozilla (`pdfjs-dist`, Apache-2.0) draws
  every PDF page and its selectable text, a part at a time.
- **[textglide](https://github.com/exezbcz/textglide)** by Ondřej Pulc (MIT) selects words on a PDF
  page with a mouse or a trackpad, column by column.
- **Pierre** (`@pierre/diffs`, `@pierre/highlights`,
  `@pierre/theming`, `@pierre/trees`, `@pierre/words`, Apache-2.0) highlights code and draws
  diffs and file trees.
- **[three.js](https://github.com/mrdoob/three.js)** (MIT) shows 3D models,
  **[Video.js](https://github.com/videojs/video.js)** (Apache-2.0) plays video, and
  **[Mermaid](https://github.com/mermaid-js/mermaid)** (MIT) draws diagrams.

Thank you to everyone behind them. Their licenses and notices are in
[`THIRD_PARTY_NOTICES.md`](THIRD_PARTY_NOTICES.md) and
[`pill/docs/licenses.md`](pill/docs/licenses.md).

## License

Pill is released under the [MIT License](LICENSE). The engine crates under `crates/` keep Wing's
copyright, which the same file carries. Third-party code, data and assets keep their own licenses;
see [`NOTICE`](NOTICE), [`pill/docs/licenses.md`](pill/docs/licenses.md) and
[`THIRD_PARTY_NOTICES.md`](THIRD_PARTY_NOTICES.md).
