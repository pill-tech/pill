# pill-hub's integration tests

Each folder here with a `main.rs` is one test binary: a group of files, each a module of it, with
`common/` built once for them all. Every file beside the folders is a binary of its own. A binary
links the whole hub, so a new test file goes in a group.

## Running them

From `pill/`:

```sh
cargo test -p pill-hub --test channels                        # a group
cargo test -p pill-hub --test channels channel_steer::        # one file of it
cargo nextest run -p pill-hub --test channels channel_steer:: # the same, each test in its own process
cargo nextest run -p pill-hub -E 'test(/^channel_steer::/)'   # a file, whatever its group (builds them all)
sh scripts/boat-hub-tests.sh                                  # everything, on a build sandbox
bash scripts/ci/real-node-tests.sh                            # those that need the real node, built first (as CI runs them)
```

A test's name starts with its file's: `channel_steer::<test>`.

## Adding a file

1. Put it in the group it belongs to, with `use crate::common;` where a binary of its own would say
   `mod common;`.
2. Add `mod <file>;` to that group's `main.rs`. `test_inventory.rs` fails when a file is in no list, and
   when a new one is put beside the folders instead: a binary of its own is named there and below.
3. Read a file of the repository through `CARGO_MANIFEST_DIR`; `include_str!` is relative to the
   file, one folder deeper than the binaries beside it.

`cargo test` runs a binary's tests in one process, `cargo nextest` each in its own. Both must pass, so
what a group's tests change must be harmless to one another:

- A `Scratch` folder is named by its test and the process: give it a name no other file of the group uses.
- An environment variable is the whole process's. Set one only when every hub in the group may see it;
  otherwise the file is a binary of its own.
- `vault_password` and `vault_sync` each put password managers of their own in the hub's one registry,
  and `recall_m5` sets the planner's deadline that `recall_v2` runs under: each pair is kept apart.

## Groups

| Group | What it covers |
| --- | --- |
| `asks` | Asks and notices: raised, shown, answered and settled |
| `assistant` | The owner's assistant, routines, and what they may do for the owner |
| `channels` | Channels: what comes in, what goes out, and the plugins that carry it |
| `consults` | Threads asking, helping and waking one another |
| `deliverables` | Deliverables and the office documents they hold |
| `duplicate_work` | Work done twice: collisions told, duplicates folded, calls admitted once, claims handed on whole |
| `files` | Files: read, written, attached, and walled |
| `fleet` | Releases rolled out over the fleet, and what a hub says it is as it looks for them |
| `hive` | The Hive and its projects: jobs, check-ins, the board and the ledger |
| `integrations` | Integrations: called, suggested and watched |
| `limits` | Limits met, waited out and lifted, and the leases and claims kept meanwhile |
| `link` | The link between hub, nodes and clients, and what is asked over it |
| `media` | Dictation, transcription and read aloud |
| `memory` | What memory keeps: the wiki, pages, decisions and guides, and the planner that finds them |
| `models` | Models, harnesses and the accounts and providers that serve them |
| `nodes` | Nodes: their places, jobs, Git and desktops, stand-in and real |
| `plugins` | MCP servers, skills and plugins, their sign-ins and their password managers |
| `recall` | Memory asked and searched, within its budget and its reader's sight |
| `restarts` | A hub or node that stops, crashes or hangs, and what is picked up after |
| `resumes` | A turn that failed, tried again or resumed |
| `sandbox_links` | A sandbox's link and life: found again after a restart, put to sleep and woken, reaped, and what stays walled in it |
| `sandboxes` | Cloud sandboxes: the threads and jobs that run in them |
| `sessions` | A thread's session: compacted, rotated, handed to another harness, signed in again |
| `stale_work` | Threads told that what they work from has changed |
| `threads` | Threads: found, read, forked, rewound and woken |
| `tools` | The tools the hub serves, their size, and what it says of itself |
| `vault` | The vault, its password, and cards |
| `views` | Views and sidebar pages, and what whole pages of rows hold |
| `walls` | Walls: what a sealed project, a contact or an owner's reader never sees |

## Binaries of their own

| File | Why |
| --- | --- |
| `gateway`, `upgrade`, `upgrade_rollback_live_state` | CI runs them by name (`.github/workflows/`), with programs or features of their own |
| `sidebar_page_smoke` | `.config/nextest.toml` holds its browsers to two at a time |
| `integration_mcp_triggers`, `integration_static_headers`, `integration_subscriptions`, `integration_triggers`, `oauth_broker_cli`, `oauth_pkce_cli`, `retention_e2e` | Each names a catalog of its own (`PILL_HUB_PLUGINS`), which a process reads once |
| `idle_catalog` | Holds that its process never keeps the integrations catalog, which any other test does |
| `oauth_capture`, `oauth_flows` | Names a token host (`PILL_HUB_TOKEN_HOSTS`), read once, and a sign-in of its own in the process's providers |
| `approved_hub_settings`, `fleet_check`, `release_check_default`, `sandbox_node_follows_fleet` | Each points every hub of its process at releases of its own (`PILL_RELEASE_URL`) |
| `sandbox_screens` | Puts a stand-in sandbox plugin on the whole process's `PATH` |
| `agent_managed_nodes` | Puts stand-ins in place of `ssh` for the whole process |
| `test_inventory` | Checks the groups' lists, so is in none |
