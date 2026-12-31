# Audit: Jupyter (`dev.pill.jupyter`)

Audited 2026-12-18. Every check ran in a clean cloud sandbox (Linux x86_64, Python 3.12, uv 0.12.0).

## Upstream

| | |
|---|---|
| Repository | https://github.com/jupyter/nbconvert |
| License (SPDX) | `BSD-3-Clause` |
| Program | `jupyter-nbconvert` |
| Pinned version | `7.18.0` (latest on PyPI at audit) |
| Install | `uv`, wheels only: `uv tool install --no-cache --no-build nbconvert==7.18.0` |

All 29 installed distributions report permissive licenses (BSD, MIT, Apache-2.0, PSF); none is GPL or AGPL.

## One program per integration

The Jupyter command-line tools are separate packages, each with its own programs: `nbconvert` (`jupyter-nbconvert`, `jupyter-dejavu`), `papermill==2.7.0` (`papermill`), `jupytext==1.19.8` (`jupytext`, `jupytext-config`) and `nbdime==4.0.4` (`nbdiff`, `nbmerge`, `nbshow`, `nbdime`, git and hg drivers), each read from a real install. A uv install exposes only its own package's programs, so one integration runs one of them. `nbconvert` is pinned: it both re-runs a notebook top to bottom and exports it. Parameterised runs (papermill), text pairing (jupytext) and notebook diffs (nbdime) are left for integrations of their own.

## Live run on a generated fixture

A fixture notebook (`nbformat` 4, one Markdown cell, two code cells, kernel `fixture-py`) was written, and an `ipykernel` kernel was set up under a shared `share/jupyter/kernels` folder:

| Command | Result |
|---|---|
| `--to html`, `--to script`, `--to markdown`, `--to slides` | written (`analysis.html` 278,697 bytes, `analysis.txt`, `analysis.md`, `analysis.slides.html`) |
| `--to latex` | fails without Pandoc on the machine (it converts Markdown cells); a safety note says LaTeX and PDF need Pandoc and TeX |
| `--clear-output --to notebook --output clean.ipynb` | written, outputs cleared |
| `--to notebook --execute --output ran.ipynb` | ran both cells: `3.875` and `[1, 1, 2, 3, 4, 5, 6, 9]` |

## What a run can execute

nbconvert is a code-running tool even when it only exports. Read at 7.18.0:

- **The working folder is first on Python's path.** `nbconvertapp.py` (lines 370, 378-380) inserts the working folder at `sys.path[0]`.
- **Exporters and highlighters are imported by name.** `--to` takes a dotted import path and imports it (`nbconvertapp.py` 343-349, 591; `exporters/base.py` 112-115). The script exporter also imports what the notebook's own `language_info.nbconvert_exporter` names (`exporters/script.py` 51-58). The HTML highlighter lazily imports `IPython.lib.lexers` (`filters/highlight.py` 175, 183). IPython is not installed with nbconvert, so an `IPython/` folder in the working folder would be imported on a plain `--to html`.
- **Templates are Python.** Templates render in a plain, unsandboxed `jinja2.Environment` (`exporters/templateexporter.py` 519). `--template-file` takes any file, a template's `conf.json` can register preprocessors (`ExecutePreprocessor` among them, lines 538-553), and template folders are looked up in the working folder first (`extra_template_basedirs`, lines 263-268).
- **Writing back.** `--inplace`, `--clear-output` (without `--output`) and `--to notebook --output <the source's name>` overwrite the source notebook (`nbconvertapp.py` 109-119, 526).

**Probe** (clean cloud sandbox, 2026-12-19): a notebook whose one cell writes a marker file. `--to script --output-dir . --output nbcode nb.ipynb` wrote `nbcode.py`, then `--to nbcode.X nb.ipynb` imported it and the marker appeared, with no `--execute` anywhere.

So the integration is offered at **Standard only** (`capability_tiers: ["standard"]`), as marimo and Quarto are, and its tips and safety notes say plainly to convert only notebooks and folders the member trusts. No flag list could make a Read-only level that runs no code.

## Config files and flags

- **`JUPYTER_NO_CONFIG=1`.** `jupyter_core.paths.jupyter_config_path()` then returns one fresh empty folder (`paths.py` 151-152, 384-386), so no user, system or environment config is read. A `jupyter_nbconvert_config.py` planted in the working folder that would write a marker file did not run. `JUPYTER_PLATFORM_DIRS=1` takes the platform's own folders and silences the migration warning; on macOS that puts user data under `~/Library/Application Support/jupyter` (under HOME, not the profile's XDG folders).
- **Spellings.** traitlets' catch-all claims option names without a dash, so a dash-free prefix is refused by nbconvert itself: `-execute`, `--exec`, `--Execute` and `--execute=True` each exited 2. Dashed names go through argparse, which takes any unambiguous prefix (`--allow-c` for `--allow-chromium-download`), so each blocked dashed flag is listed with every prefix from its first unambiguous one. Checked against the pinned build: `--generate-config` is taken from `--generate-`, `--allow-chromium-download` from `--allow-c`, `--disable-chromium-sandbox` from `--disable-`, `--show-config-json` from `--show-config-` (and `--show-config` is a flag of its own); every one of these is blocked.
- **Blocked at every call:** `--config` (loads a Python config file), `--generate-config`, `--post` (`--post serve` starts a web server), `--writer`, `--allow-chromium-download` and `--disable-chromium-sandbox` (the webpdf exporter), `--debug`, `--show-config`, `--show-config-json`, the dashed prefixes above, and every dotted `--Class.option=...` setting (`block_dotted_flags`).

## Kernels

Execution needs the kernel the notebook names. Pill gives each profile its own XDG folders, so on Linux a kernel installed for one user under `~/.local/share/jupyter` is not seen; a kernel set up for all users (`/usr/local/share/jupyter/kernels`, `/usr/share/jupyter/kernels`) is. On macOS (`JUPYTER_PLATFORM_DIRS=1`) the user's `~/Library/Application Support/jupyter` kernels are seen too. A tip says so.

## Runtime

- argv: `jupyter-nbconvert <caller arguments>`, no shell, `any_node`, macOS, Linux and Windows.
- A call from another machine or a sandbox gets empty folders of its own in place of the profile's, gone with the run: nbconvert loads code from its data folder, and this machine's own runs use the profile's. The first start of a node that does this clears the profile's folder once, for what earlier calls could have left there; what will not be deleted is moved to `integrations/left-behind`, where no run looks.
- No telemetry and no update check in nbconvert 7.18.0. `permissions.network` is empty: exporting reaches nothing; executed code reaches only what the notebook itself does.
