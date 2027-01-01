# KiCad: audit

Audit record for the built-in `dev.pill.kicad` manifest ([pill-plugin.json](pill-plugin.json)), 2026-12-18. The live checks below ran against KiCad 10.0.9 from the KiCad project's own Ubuntu packages (`ppa:kicad/kicad-10.0-releases`, `10.0.9~ubuntu24.04.1`) in a clean Ubuntu 24.04 cloud sandbox, on the `pic_programmer` demo project KiCad ships.

| | |
|---|---|
| Upstream | https://gitlab.com/kicad/code/kicad (release tag `10.0.9`, commit `dbb37d93a26b6d60541c95be4c5ef2bf992c1ab3`) |
| License | `GPL-3.0-or-later` (KiCad's license and source headers: GNU GPL "version 3 of the License, or (at your option) any later version") |
| Program | `kicad-cli`, the command-line program every KiCad 7 and later install carries |
| Install | `system_binary`: the member's own, unmodified KiCad install. Pill bundles, patches and downloads nothing; it looks for `kicad-cli` on the PATH and runs it as a separate program |
| Auth | `none` |
| Catalog | `web_media_design` / `design_3d` |

## Why at arm's length

KiCad is a large desktop suite (the Linux packages above took ten minutes to install with their libraries) that people install and update themselves, on macOS as an app bundle and on Windows with an installer, and it is GPL-licensed. So, as with Blender, Pill never ships or forks it: the manifest finds the member's `kicad-cli` and starts it with an argument list, no shell. Nothing of KiCad is linked into Pill.

- **Finding it.** Pill looks on the PATH. Linux packages and the Windows installer put `kicad-cli` there; on macOS it lives inside the app at `/Applications/KiCad/KiCad.app/Contents/MacOS/kicad-cli`, so `setup_steps` gives the one `ln -s` that puts it on the PATH (KiCad's own documentation names that path).
- **Versions.** `setup_steps` asks for KiCad 9 or newer: the commands and flags below are those of 9.0 and 10.0 (`kicad-cli pcb render`, `jobset` and `--save-board` arrived in 9.0). The live checks used 10.0.9.

## Hard rules

### `pcb drc --save-board` is blocked

`kicad-cli pcb drc --help` (10.0.9): `--save-board  Save the board after DRC, must be used with --refill-zones`. It is the one flag of the checking and exporting commands that writes the design file itself (`ARG_SAVE_BOARD` in `kicad/cli/command_pcb_drc.cpp`). It is in `runtime.blocked_flags` for every call at every level, so `--refill-zones` still runs (zones refill in memory for the check) but the board on disk is never rewritten. KiCad's own parser (`argparse`) takes long flags only by their full name, so there is no shorter spelling to block.

### `jobset run` is blocked

`kicad-cli jobset run <project>` runs a `.kicad_jobset` file. A jobset can hold KiCad's "Special: Execute Command" job (`common/jobs/job_special_execute.cpp`, a `command` parameter run as a program), so running a jobset could start any program a project file names. `[["jobset", "run"]]` is in `runtime.blocked_subcommands`, refused at every level (and, since `run` is `jobset`'s only subcommand, all of `jobset` is closed). Every job a jobset could hold is also a direct `kicad-cli` command an agent can run on its own.

### No crash reporting

KiCad 10 reports crashes through Sentry only in builds made with `KICAD_USE_SENTRY` (KiCad's official desktop builds can be), and even there only when the member opted in. The Linux run above created no Sentry files at all. From `common/app_monitor.cpp` at `10.0.9`:

- `SENTRY::sentryInit()` reads two files from `PATHS::GetUserCachePath()`: `sentry-opt-in` and `sentry-uid`.
- `isConfiguredOptedIn()` returns the administrator's policy (`POLICY_KEY_DATACOLLECTION`) when one is set, and otherwise whether `sentry-opt-in` exists. Only then does it call `sentry_init`.
- The opt-in file is created only when the member turns data collection on in the desktop app's consent setting (the same code removes it when turned off); `kicad-cli` has no such setting.
- `PATHS::GetUserCachePath()` (`common/paths.cpp`) is `KICAD_CACHE_HOME` when that variable is set.

The manifest sets `KICAD_CACHE_HOME` to a folder of the profile's own (`profiles.extra_dir_envs`), so the opt-in file Pill's runs see is never the member's and never exists: `kicad-cli` started by Pill does not report crashes even where the member opted in for their own desktop use. An administrator policy that forces data collection on (a managed Mac or Windows machine) still wins, as it does for every KiCad program on that machine.

KiCad's update check (`KICAD_UPDATE_CHECK`) belongs to the desktop project manager; `kicad-cli` has none.

## Runtime

- argv: `kicad-cli <caller arguments>`. No shell.
- **Settings of its own.** `profiles.isolation` is `xdg_env`, `config_dir_env` is `KICAD_CONFIG_HOME`, and `extra_dir_envs` points `KICAD_CACHE_HOME` and `KICAD_DOCUMENTS_HOME` at the profile. On Linux, `kicad-cli` with a fresh home wrote only `~/.local/share/kicad/10.0` and `~/.cache/kicad/10.0/3d`; with these variables, those and its settings stay in the profile on every platform, and nothing is created in the member's Documents folder (`common/paths.cpp` otherwise creates KiCad's default projects, symbols, footprints and 3D model folders there). The cost: library tables the member added in KiCad's preferences are not read, so a board or schematic that does not embed its parts can export with missing models. The safety notes say so. Since 2027-01-01 a call from another machine or a sandbox gets empty folders of its own in place of the profile's, gone with the run, laid out the same: settings or a library table it left would be read by a later run on the machine itself. (Checked with 10.0.9 on Linux: `pcb drc`, `sch erc`, `pcb export svg` and `sch export netlist` read the profile's settings, `pcb drc` and `pcb export svg` look for its library tables, and none ran the Python files put in the profile's scripting folder.) The node's first start that does this moves the profiles' folder, where any file is in it, to `integrations/set-aside/kicad-<id>` in its data, and never deletes that; one with nothing in it but empty folders is deleted: take back only settings you know you made. Removing the profile deletes its part of it too.
- **Levels.**
  - `read_only` may run `version`, `pcb drc`, `sch erc`, `pcb export …`, `sch export …`, `pcb render`, `fp export` and `sym export` (`runtime.tier_subcommands.read_only`). These read design files and write only the report, image or export file `-o` names; the design is never changed.
  - `standard` adds the commands that rewrite or create design files: `pcb upgrade`, `sch upgrade`, `fp upgrade`, `sym upgrade` (each resaves in place, `--force` even when the format is current) and `pcb import` (converts another tool's board to a new KiCad board).
- **Post-install check:** `test_args` is `version` (prints `10.0.9`).

## Telemetry, self-updates and listeners

- No telemetry from `kicad-cli` started by Pill (see "No crash reporting").
- No self-updater in `kicad-cli`; KiCad updates are the member's.
- No listener: `kicad-cli` serves nothing (KiCad's IPC API server belongs to the desktop editors). No webhook, no `triggers`; `permissions.network` is empty.
- No TLS-weakening variable is set.

## Checks run

KiCad 10.0.9, `/usr/share/kicad/demos/pic_programmer` copied to a work folder, the board's SHA-256 recorded first:

| Command | Result |
|---|---|
| `kicad-cli version` | `10.0.9` |
| `kicad-cli pcb drc --format json --severity-all -o drc.json pic_programmer.kicad_pcb` | "Found 58 violations, Found 0 unconnected items", exit 0; JSON report (`$schema` `https://schemas.kicad.org/drc.v1.json`, `kicad_version` `10.0.9`) |
| `kicad-cli sch erc --format json -o erc.json pic_programmer.kicad_sch` | "Found 61 violations", exit 0; JSON report (`erc.v1.json`), 2 sheets |
| `kicad-cli sch export bom -o bom.csv pic_programmer.kicad_sch` | CSV with `Refs, Value, Footprint, Qty, DNP` |
| `kicad-cli pcb export gerbers -o gerbers/ pic_programmer.kicad_pcb` | 20 Gerber layers (copper, mask, paste, silkscreen, edge cuts, fab, courtyard) |
| `kicad-cli pcb export drill -o gerbers/ pic_programmer.kicad_pcb` | `pic_programmer.drl` |
| `kicad-cli pcb export step -o board.step pic_programmer.kicad_pcb` | 393 KB STEP in 1.2 s |
| `kicad-cli pcb render --side top -o top.png pic_programmer.kicad_pcb` | 1600 × 900 PNG in 0.3 s, headless |
| Board SHA-256 after all of the above | unchanged |

The same commands ran a second time with the profile variables this manifest sets (`XDG_*`, `KICAD_CONFIG_HOME`, `KICAD_CACHE_HOME`, `KICAD_DOCUMENTS_HOME`) and a fresh, empty home folder: every command passed, the board was unchanged, the home folder stayed empty, and KiCad's `10.0` settings, cache and documents folders appeared only under the profile, with no `sentry-opt-in` or `sentry-uid` file anywhere. STEP export logged `Could not add 3D model for C1.` there and still wrote the file: the test machine had no KiCad 3D model package installed, which is the library gap the safety notes describe.

The command tree was read from `kicad-cli --help` and each subcommand's `--help` (`fp`, `jobset`, `pcb`, `sch`, `sym`, `version`; `pcb export` lists `3dpdf`, `brep`, `drill`, `dxf`, `gencad`, `gerbers`, `glb`, `hpgl`, `ipc2581`, `ipcd356`, `odb`, `pdf`, `ply`, `pos`, `ps`, `stats`, `step`, `stl`, `stpz`, `svg`, `u3d`, `vrml`, `xao`).

## Known gaps

- The member's own library tables and preferences are not used (above).
- KiCad is the member's install, at whatever version the machine has.
- An administrator policy that forces KiCad's data collection on is honored, as everywhere on that machine.
