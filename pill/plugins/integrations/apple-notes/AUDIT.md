# Audit: Apple Notes (`dev.pill.apple-notes`)

Audited 2026-12-18.

## Upstream and provenance

| | |
|---|---|
| Program | `memo` (Python, Click; drives Notes through AppleScript with `osascript`) |
| Repository | https://github.com/antoniorodr/memo |
| Pinned version | `0.7.1`, built from commit `81ef6dde3299a6371bd65d93f0b648c375edeaaf` of `https://github.com/antoniorodr/memo.git` (tag `v0.7.1`, "chore(release): bump version to 0.7.1", 2026-11-26) |
| License | `Apache-2.0` (its `LICENSE` and `pyproject.toml`) |
| Install | `uv` from the pinned commit (`install.git_url` + `install.git_rev`), `allow_scripts: true`, `no_auto_update: true` |

### Why a git source

PyPI's `memo` is an unrelated project (another author, version 0.2.4). Upstream publishes its wheel and sdist only as GitHub release assets (`memo-0.7.1-py3-none-any.whl`, SHA-256 `4b0f4797f09a952f830c86de7c30887ba1ef2bf609fbbc715d502f372bd18282`; `memo-0.7.1.tar.gz`, SHA-256 `87ce0c73177917f7a89da5e1cf87a39f64ea40d9dae3eb914534f3d2b215db2d`). So the install builds the tagged commit with uv: `memo @ git+https://github.com/antoniorodr/memo.git@81ef6dde3299a6371bd65d93f0b648c375edeaaf`. `git_rev` is the full SHA that tag `v0.7.1` points at, read with `git ls-remote`.

- The build backend is `hatchling` with a declarative `pyproject.toml`: no `setup.py`, no custom build hooks. That is why `allow_scripts` is safe here.
- It needs Python 3.13 or newer (`requires-python = ">=3.13"`). uv provides that interpreter if the Mac has none.
- Upstream's dependencies have floors only: `click>=8.3.2`, `html2text>=2025.4.15`, `mistune>=3.3.3`, `chardet>=7.4.3`, `urllib3>=2.8.0`. `install.constraints` caps each major version the review rests on: `click<9`, `mistune<4`, `chardet<8`, `urllib3<3`. Constraints only bound what the package installs anyway.

## Placement: macOS node only

- `execution_locality: macos_node_only`, `os_support: ["macos"]`, `per_machine: true`: it scripts the Notes app of the Mac it runs on.
- `auth.flow: local_permission`, `os_permissions: ["automation"]`: every read is an AppleScript call to Notes, which macOS gates under Automation. `test_args` (`notes --flist`) lists folders, the smallest read.
- `multi_profile: false`: one Notes library per macOS user.

## Runtime review

- **Network.** None of its own: Notes syncs through iCloud. `urllib3` is only used to decode note bodies, never to fetch. `permissions.network` is empty.
- **Telemetry and updates.** None found.
- **Files.** It caches the list of note ids and titles (not their bodies) for five minutes in `~/.cache/memo/notes_cache.json`. `--no-cache` skips it.
- **Recently Deleted** folders (in 27 languages) are left out of every listing.
- **A refusal looks like an empty library.** `get_note()` ignores a failed `osascript` and `notes_folders()` swallows its error, so `notes --flist` exits 0 even with Automation denied, and setup's check can't tell. The empty result is also cached for five minutes. A tip and the agent notes say what to do: allow Automation for Notes, then list again with `--no-cache`.

## Access level: read-only only

`capability_tiers: ["read_only"]`, and `runtime.tier_subcommands` lets callers run only `memo notes`. That covers listing all notes, `--folder` to filter, `--flist` for the folder tree, and `--view N` to print one note as Markdown.

Upstream's writing options can't run without a person at a terminal. `--add` and `--edit` open `$EDITOR` (vim when unset). `--delete`, `--move`, `--remove` and `--export` ask questions through Click prompts. `--search` starts `fzf` through a shell. Runs have no terminal, so these would hang or abort. They are all refused at every level (`blocked_flags`: `--add`/`-a`, `--edit`/`-e`, `--delete`/`-d`, `--move`/`-m`, `--remove`/`-r`, `--search`/`-s`, `--export`, whose short spelling `-ex` is caught through `-e`). No editor can start on a missed path either: Pill runs the tool in a clean environment that never passes `EDITOR` or `VISUAL` through, and no manifest may set them. Writing to Apple Notes needs an upstream that takes note text as arguments. The tips say plainly that this integration is read-only.

`memo rem` (upstream's Apple Reminders commands, also prompt-driven) is blocked. Apple Reminders has its own integration.

Locked notes: Notes doesn't return the body of a password-protected note to AppleScript, so their text is out of reach.

## Triggers

None yet. A poll of `memo notes` for new and changed notes is held back.

- **It prints no JSON.** `memo` 0.7.1 has no option for it: a listing is numbered lines of text (`1. Folder - Title`), and `--view N` is Markdown. A poll reads JSON alone.
- **Nothing in it tells notes apart or says one changed.** The number is a note's place in the listing, which moves as notes come and go, and there is no id and no date.
- **A refusal would read as every note deleted**, since a denied Automation permission prints an empty library and exits 0 (Runtime review).
- It waits for an upstream that prints each note's id and modification date as JSON.
