# Blender (Baku) — integration audit

Audit record for the built-in `dev.pill.blender` manifest ([pill-plugin.json](pill-plugin.json)), 2026-12-14; re-audited for `0.7.5` on 2026-12-31 (see "What 0.7 adds"). The integration keeps its id and is still read as **Blender**; what runs behind it moves from stock headless Blender to **Baku** (`ba`, the manifest's `name`), which drives an in-process Blender 5.3 for agents.

## Upstream

|  |  |
|---|---|
| Repository | https://github.com/anomalyco/baku |
| License (SPDX) | `GPL-3.0-or-later` — the repository's LICENSE: "Baku links directly against Blender 5.3 in-process via libbaku.so. In accordance with Blender's licensing terms, the entire Baku codebase is licensed under the GNU General Public License, version 3 or (at your option) any later version." GitHub's license API reports `NOASSERTION` because of that preamble; the text is the GPL-3.0 with the "or later" grant. Pill runs it only as an external subprocess. |
| Program | `ba` (with `ba-daemon` beside it in the archive) |
| Pinned version | `0.7.5` (tag `v0.7.5`, published 2026-12-18) |
| Platforms | `darwin_arm64` (macOS on Apple silicon) and `linux_x86_64`. The release also carries `baku-0.7.5-windows-x64.zip` (signed in the same `SHA256SUMS`), but upstream's README and installer support Linux x64 and macOS on Apple silicon only and call Windows a source build (`tools/windows.md`), so Windows is not offered here. |

## Provenance and checksums

Strategy `github_release`: Pill downloads the platform's archive over HTTPS and refuses it unless its SHA-256 matches.

| Platform | Artifact | SHA-256 |
|---|---|---|
| darwin_arm64 | [baku-0.7.5-darwin-arm64.tar.xz](https://github.com/anomalyco/baku/releases/download/v0.7.5/baku-0.7.5-darwin-arm64.tar.xz) | `6d278515793cb5ca39c594d6fa61fb11cb85b132c10b142ef58158d70b4552af` |
| linux_x86_64 | [baku-0.7.5-linux-x64.tar.zst](https://github.com/anomalyco/baku/releases/download/v0.7.5/baku-0.7.5-linux-x64.tar.zst) | `6fb277ebde27c2454645a63e68ce93a7a7e7de82766e4c98cf35bc5a19a32ac5` |

- **Where each sum came from:** the release's own `SHA256SUMS` (https://github.com/anomalyco/baku/releases/download/v0.7.5/SHA256SUMS). Both lines match the SHA-256 digests GitHub reports for the two assets, and both archives were downloaded and their sums recomputed on 2026-12-31: all match.
- **Signature (ed25519), checked:** `SHA256SUMS` carries the release key's ed25519 signature twice, and both were verified on 2026-12-31 against the key in upstream's `.github/release/signing.pub` at this tag, the same key as for 0.6.0:
  - `SHA256SUMS.sig` with OpenSSL 3.0 (`pkeyutl -verify -pubin -rawin`), public key `MCowBQYDK2VwAyEAAt8jJobLcHiZpA1WliDab0u/OZu5Zi4y8ojh+4AwpPs=`: "Signature Verified Successfully".
  - `SHA256SUMS.sshsig` with `ssh-keygen -Y verify`, namespace `anomaly.baku`, key `ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIALfIyaGy3B4maQNVpYg2m9LvzmbuWYuMvKI4fuAMKT7` (fingerprint `SHA256:Sh1b2FbriGdSYMJXQEqsMVbqM7fLtYanLb/KH1/jgxQ`): "Good "anomaly.baku" signature".
  The signature is checked here, at audit time, because the installer has no signature step: the SHA-256 pins above are what Pill enforces at install, and they are the signed sums.
- **Program inside the archive:** `baku-0.7.5-<platform>/bin/ba`, with `bin/ba-daemon`, `lib/` (the Blender library) and `skills/baku` beside it (upstream `install.sh` checks for exactly these). The archives are 194 MiB (`.tar.xz`) and 327 MiB (`.tar.zst`).
- **`asset_pattern`:** left out. The program sits under a per-platform folder (`baku-0.7.5-darwin-arm64/bin/ba`, `baku-0.7.5-linux-x64/bin/ba`); with no pattern pinned, the node takes the one file named `ba` in the unpacked archive, and each archive holds exactly one. Per-platform `asset_patterns` could pin each path instead.
- **Unpacking:** the node unpacks both `.tar.xz` and `.tar.zst` itself. Measured on 2026-12-31: 797 MiB in 1,845 entries (macOS) and 993 MiB in 1,976 (Linux), the largest file 225 MiB. The node's cap is 1 GiB in all, so Linux has 31 MiB to spare: measure the next version, and set `install.max_unpacked_bytes` if it needs more.

## Runtime

- argv: `ba <caller arguments>` — no shell, `execution_locality: any_node`, `os_support`: macos, linux.
- **`BAKU_RUNTIME_DIR` hygiene:** `profiles.config_dir_env` is `BAKU_RUNTIME_DIR`, so each profile's sessions, sockets and daemon state live in the profile's own folder, never in the member's `~/.baku`. Upstream documents the variable for exactly this ("In a sandbox where `~/.baku` isn't writable, run `ba` with `BAKU_RUNTIME_DIR=/tmp/baku`"). XDG isolation applies too. One path stays outside it: the GPU slot locks, `~/.baku/gpu-slot-<n>.lock`, which upstream keeps in the user's home "whatever BAKU_RUNTIME_DIR says, because the GPU belongs to the machine" (`default_gpu_slot_prefix` in `crates/ba-supervisor/src/paths.rs`). They are shared by every Baku daemon of that user. A lock file names who last held the slot (the session's name, a process id and a time), and a folder beside them, `~/.baku/gpu-slot-queue/`, keeps the order of those waiting. No scene, file or key is in them.
- `blocked_subcommands`: `update`, `worker`, `gpu run`, and `install` and `fetch` of `extension` and its alias `ext`, all new since 0.6.0 (see "What 0.7 adds"). `ba daemon` takes only `start`, `stop`, `status`, `restart` and `list` with `--all` or `--kill`: no address, port or listen flag, and its state lives under the runtime directory.
- **Files a script can reach.** `script.run` runs a confined JavaScript program (no network, process or timer access; the one exception is a file an installed extension declares, see "Extensions that still run"), but its `fs` reads and writes files under a `root` the caller names, any absolute directory, and a `path` without a root may be any readable file (`crates/ba-spec/src/specs/script.rs`). Through Pill, an agent with Standard can therefore read and write the hosting machine's files where the program may, as with the file paths FFmpeg or Pandoc take. What actually confines it is the runner's path confinement, not this manifest.
- `ba mcp --session <name>` is upstream's MCP server over stdio. Pill runs `ba` as a CLI; the MCP form is noted for agents in the skill.
- **Post-install check:** `auth.test_args` is `ba --session pill-setup session.ping`, and `auth.test_cleanup_args` is `ba --session pill-setup session.shutdown`: upstream's own pair (README step 4, "Check it: ba --session setup session.ping, then ba --session setup session.shutdown"). Setup runs the cleanup right after the ping, passed or not, so no warm Blender is left running; agents never run it. Both the hub's probe plan (`plan_probe`) and the node's probe run it.
- **Deferred:** registering the bundled Psychoscript skill (`skills/baku`) and wiring `ba mcp` are follow-up runtime work.
- **Bundled skill:** the archive ships the Psychoscript skill at `skills/baku`. The manifest contract has no key that registers a skill from an install, so registering it is a follow-up for the centralized skills work; `agent_hints` points agents at `ba guide` and `ba describe`, which answer from the same registry.

## Telemetry, self-updates and listeners

- No telemetry: the README and the CLI's entry point name none, and nothing reports use. The program's own code opens a network connection in three places only: the updater (`crates/ba-cli/src/update.rs`), an extension's declared files (`crates/ba-ext/src/transport.rs`) and the render farm (`crates/ba-farm`).
- **Self-updater, new in 0.7 and blocked:** `ba update` fetches the newest build from `https://anoma.ly`, checks its signature and swaps the installed version. `update` is refused at every level, `--check` included, so the SHA-256 pins above decide what runs (`no_auto_update`). Nothing else in the program checks for an update.
- No listener, no webhook, no tunnel: the manifest has no `triggers`, and `permissions.public_webhook` is absent. The render farm can listen, and only `ba worker` starts it; that is blocked. `permissions.network` is empty: Baku renders locally.
- **Run on 2026-12-31** (0.7.5, Linux x86_64, no GPU, SHA-256 checked): `session.ping`, a `script.run`, a 1920x1080 `render.frame` and `session.shutdown` each exited 0. No TCP or UDP socket was open during any of them (`ss`; the daemon has a Unix socket in the runtime directory), and no daemon was left. `ba gpu run -- /bin/echo x` ran `echo`, and `ba update --check` reached the release service, as did `ba -- update --check`.
- No TLS-weakening variable is set anywhere in the manifest.

## What 0.7 adds

Read in the source at `v0.7.5` against `v0.6.0` (`crates/ba-cli/src/args.rs`, `main.rs`, and the files named below).

Refused at every level, before anything starts:

| Command | What it does | Why it is blocked |
|---|---|---|
| `ba update` | Replaces the installed Baku with the newest one (`update.rs`) | Pill pins the version and its checksums |
| `ba worker join`, `host`, `revoke` | Pairs this machine with another as a render farm (`worker.rs`): starts a broker that listens for peers over QUIC (`iroh`), keeps an identity key, and installs a service that starts at sign-in (a systemd user unit, or a file in `~/Library/LaunchAgents`: `crates/ba-supervisor/src/farm/service.rs`) | A listener, and a program left running outside the profile |
| `ba gpu run -- PROGRAM` | Starts any program once the GPU is free (`gpu_cmd.rs`) | Runs any program from the call's own words |
| `ba extension install`, `fetch` (and `ba ext ...`) | Adds an extension package, and downloads the files it names from any public HTTPS address (`extension_cmd.rs`, `crates/ba-ext/src/transport.rs`) | Installs code and downloads |

- **The farm needs `ba worker`.** An ordinary session daemon never opens the endpoint; only the broker does (`crates/ba-daemon/src/farm.rs`). The config key `farm` starts nothing without a pairing. `--peer` and a render's `worker` name a paired machine, so they need no block of their own.
- **The identity key.** On macOS, 0.7.2 moved it from the login Keychain to a file, `identity.key` (mode `0600`), in Baku's config folder, so no Keychain prompt appears. That folder is under `XDG_CONFIG_HOME`, the profile's own here, and the key is made only by the farm, so through Pill there is none.
- **Extensions that still run.** One ships in the archive (`baku.blood-motion`: camera, render and edit helpers, no download). `ba ext list`, `describe`, `verify`, `remove`, `enable` and `disable` work on what is there. An extension project that already holds an installed package is still read once it is named, and a `script.run` that uses such a package can then fetch a file the package declares: over HTTPS, from a public address, checked against its hash (`crates/ba-ext/src/runtime.rs`, `assets.rs`). A project is named by `ba mcp --extensions DIR`, or by `extensions.json` in Baku's config folder, which Baku looks for by itself (`env_extensions_project` in `crates/ba-ext/src/lib.rs`). That folder is the profile's own here, but a script can write there. Upstream's `BAKU_EXTENSIONS` variables name one too; Pill never passes them on. Read in the source, not run.
- **Local work, left open at Standard:** physics on the GPU (`bake.physics` for cloth, soft and rigid bodies, `ba fluid`), `bake.maps`, `ba lint`, `ba image`, `ba texture`, new `mesh.*` and `spatial.*` commands, and `ba edit` with `ba edit export`, which cuts and mixes a film project. They read and write the files a call names, as `script.run` already could.
- `ba session watch` and `preview` read a running session. `ba changelog` prints notes built into the program.

## Network, sign-in and profiles

- Nothing to sign in to (`auth.flow: none`).
- One profile per node (`multi_profile: false`), kept apart by XDG and `BAKU_RUNTIME_DIR`.
- **Called from another machine or a sandbox** (since 2027-01-02): such a call has empty folders of its own in place of the profile's, gone with the run. It never reached a session kept open here, nor started one: a call from elsewhere on Linux may make no Unix socket, which is how `ba` speaks to its daemon (tested with the pinned version). What needs no session still works from there (`guide`, `describe`, `commands`, `version`). Before, such a call could turn extensions off in Baku's config folder for the machine's own runs (tested), or name an extension project there. The node's first start that does this moves what it finds in the profile, Baku's settings and sessions among it, to `integrations/set-aside/blender-<id>` in its data, and never deletes it; a folder with no file in it is deleted instead. A session open at that moment is no longer found by later runs.
- Linux needs the X11 and OpenGL client libraries stock Blender needs (`libX11`, `libXext`, `libSM`, `libICE`, `libGL`), even headless. Its `.tar.zst` is decompressed by the node itself (`ruzstd`), so no external `zstd` is needed. GPU rendering needs the NVIDIA driver on Linux, Metal on macOS.

## Catalog

- Read as **Blender** (`display_name`), the product people know; `name` is **Baku**, the tool that runs, so "What runs" says Baku (`ba`), as Your Browser's says BrowserSkill. Category `web_media_design`, shelf `design_3d`.
- Summary "Builds and renders 3D scenes without opening the app" (52 characters).
- Aliases `Psychoscript` and `3D` (from the integration catalog). Baku's own name and its program are in `tags` (`baku`, `ba`), so search finds them too.

## Blocked flags (`runtime.blocked_flags`)

The runner refuses these flags when a caller passes them, before anything starts: a one-letter flag inside any short-flag cluster (case-sensitive), a longer flag by its exact name before `=` in any ASCII case, and a scoped flag wherever its subcommand runs, also behind leading flags and after `--`. Pinned `runtime.args` and the runner's profile flag are never refused. A CLI's own aliases, abbreviated long flags, camelCase spellings and `@file` response files are matched only where they are listed here by name. `test_args`, `login_args` and triggers pass (`crates/plugin/tests/builtin_blocked_flags.rs`).

- `--runtime-dir` (global)
- `--socket` (global)
- `--token` (global)

0.7 adds two global flags, `--disable-extension ID` and `--no-default-extensions`. Both only turn extensions off, so neither is blocked. Pill's hub reads past Baku's global flags to find a direct `render.*` call and hold it to the render tools: its list (`BLENDER_VALUED` and `BLENDER_SWITCHES` in `crates/hub/src/integrations/media_render.rs`) has to match `args.rs` at each new version.

Verified against baku `ba` 0.7.5 (`crates/ba-cli/src/args.rs`, `main.rs`): global flags are exact `--name v` or `--name=v`, case-sensitive, with no short forms for these three. `--runtime-dir` overrides the profile's `BAKU_RUNTIME_DIR` (and `ba mcp` re-exports it, `main.rs`), `--socket` points at any daemon and skips the protocol check and auto-start, and `--token` would put the daemon's token in argv: all three are blocked. `--session` and `--json` are untouched, so `test_args` (`--session pill-setup session.ping`) runs.

## No Read-only level (2026-12-27)

`runtime.capability_tiers` is Standard alone; Read-only is gone. Before this, a profile kept at Read-only ran `script.run`, which reads and writes files anywhere the machine's user can. Every command 0.6.0 lists was looked at in its source (`crates/ba-cli/src/args.rs`, `main.rs`, `session.rs`, `crates/ba-spec/src/specs`), and most of those below were run (Linux x86_64, SHA-256 checked). That machine lacks what Blender needs, so its daemon was started and ended at once, and no scene was looked at:

- **Looking at a scene starts Blender.** Every command that reads a session (`session.ping`, `session.info`, `scene.inspect`, `config.get`, `schema.search`) starts its daemon where there is none (`Start::for_command`), and keeps it running. `--no-start` stops that, but a caller has to pass it, and then there is a scene only if someone at Standard left one open.
- **Baku's own "not mutating" mark is about the scene, not the disk.** `asset.export` and `image.save` carry it and write files.
- **The setup check needs a session.** `auth.test_args` is `session.ping`. `--session` may stand after the command as well as before it, so its place is not what rules this out.
- **What neither starts Blender nor writes is too little to call a level**: the manual (`guide`, `describe`, `commands`, `search`, `version`), the names and state of sessions (`session.list`, `daemon list`, `daemon status`), and the progress of renders someone else started (`job.list`, `job.status`, `job.wait`).

`ba mcp` offers the same commands over stdio and opens no port. It takes `--session`, `--no-output-schema`, and since 0.7 `--edit DIR` (one film project to edit) and `--extensions DIR`; `--runtime-dir`, `--socket` and `--token` are blocked there as everywhere.

The commands 0.7 adds change none of this: they start Blender, write files, or say too little (`changelog`, `ext list`, `gpu status`, and the `presets` lists).

A profile kept at Read-only from before is refused every call until its owner raises it: **Raise to Standard** on the profile's page. A project granted Read-only needs its access set to Standard.
