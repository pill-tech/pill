# Pandoc — integration audit

Audit record for the built-in `dev.pill.pandoc` manifest ([pill-plugin.json](pill-plugin.json)), 2026-12-13; PDF engine pin added 2026-12-21 (see "PDF engine"); GHC runtime options closed 2026-12-21 (see "GHC runtime options"); no-dot Lua writer and `-D/--print-default-template` closed 2026-12-21 (see "Read-only level"); files a document names probed 2026-12-23, and `openin_any=p` found to break PDF output (see "Files a document names"); re-audited for `3.15` 2026-12-31 (see "What 3.15 changes").

## Upstream

|  |  |
|---|---|
| Repository | https://github.com/jgm/pandoc |
| License (SPDX) | `GPL-2.0-or-later` |
| Program | `pandoc` |
| Pinned version | `3.15` (upstream release 2026-12-17) |
| Why this version | Latest pandoc release (`3.15`). Pandoc uses two-part versions for some releases; `3.15` is one exact release, allowed for `github_release`. |

## Provenance and checksums

Strategy `github_release`: Pill downloads the platform's file over HTTPS and refuses it unless its SHA-256 matches.

| Platform | Artifact | SHA-256 |
|---|---|---|
| darwin_arm64 | [pandoc-3.15-arm64-macOS.zip](https://github.com/jgm/pandoc/releases/download/3.15/pandoc-3.15-arm64-macOS.zip) | `71b87dae3a842e217588afcc2a263562eed7e97c262b15793721d7a687f17903` |
| darwin_x86_64 | [pandoc-3.15-x86_64-macOS.zip](https://github.com/jgm/pandoc/releases/download/3.15/pandoc-3.15-x86_64-macOS.zip) | `90e0c66d00fb4dd2333c11d26498f57093548a68e58a1d0f5ffe874dd8624ca8` |
| linux_x86_64 | [pandoc-3.15-linux-amd64.tar.gz](https://github.com/jgm/pandoc/releases/download/3.15/pandoc-3.15-linux-amd64.tar.gz) | `b1b952cf00581713d9141f571b1855bc40fc766061ea97e51bba6f48efa0ddac` |
| linux_arm64 | [pandoc-3.15-linux-arm64.tar.gz](https://github.com/jgm/pandoc/releases/download/3.15/pandoc-3.15-linux-arm64.tar.gz) | `715e5137b7594c243c4f5462ebae6d62d9d3f5bfa826f4ae833ade5e40a07052` |
| windows_x86_64 | [pandoc-3.15-windows-x86_64.zip](https://github.com/jgm/pandoc/releases/download/3.15/pandoc-3.15-windows-x86_64.zip) | `e2a4ef90759932b574f4e4afcf624b7f8b9b14cbba8744e86266a9096d351247` |

- **Where each sum came from:** the release's own asset digest as GitHub publishes it (`digest: sha256:…` on each release asset of the upstream repository).
- **Recomputed, not copied:** every artifact above was downloaded again in a clean cloud sandbox and its SHA-256 recomputed with `sha256sum`; all matched.
- **Program inside the archive** (listed in the same sandbox):
  - `darwin_arm64`: `pandoc-3.15-arm64/bin/pandoc`
  - `darwin_x86_64`: `pandoc-3.15-x86_64/bin/pandoc`
  - `linux_x86_64`: `pandoc-3.15/bin/pandoc`
  - `linux_arm64`: `pandoc-3.15/bin/pandoc`
  - `windows_x86_64`: `pandoc-3.15/pandoc.exe`
- **`asset_pattern`:** left out. The program sits at a different path on each platform (see above); with no pattern pinned, the node takes the shallowest file named `pandoc` (`pandoc.exe` on Windows) in the unpacked archive, and refuses the release if two are equally shallow. Per-platform `asset_patterns` could pin each path instead.

## Runtime

- argv: `pandoc --RTS --pdf-engine=pdflatex <caller arguments>` — `runtime.args` first ends GHC runtime options (see "GHC runtime options"), then pins the PDF engine (see "PDF engine"), no shell, `execution_locality: any_node`, `os_support`: macos, linux, windows.
- `env_overrides`: none needed (see Telemetry); Pill's baseline still applies.
- `blocked_subcommands`:
  - `server`: `pandoc server` starts an HTTP server (it takes `--port`, confirmed on the pinned build): an inbound listener.
  - `lua`: `pandoc lua` is a Lua interpreter: `pandoc lua -e "os.execute(...)"` runs code straight from argv (verified during the audit).

## Telemetry, self-updates and listeners

- Pandoc has no telemetry, no update check and no self-update.
- Scope: the pinned build was checksum-verified and its `--help`/`--version` run in the sandbox. Its source was not re-audited line by line, so the telemetry findings rest on the upstream source and documentation for this release.
- No TLS-weakening variable (`NODE_TLS_REJECT_UNAUTHORIZED`, `PYTHONHTTPSVERIFY`, `*_INSECURE`, `*_CA_BUNDLE`, proxies) is set anywhere in the manifest.
- No webhook or tunnel is declared: the manifest has no `triggers`, and `permissions.public_webhook` is absent. Listener subcommands are blocked where the tool has them (see Runtime).

## Network, sign-in and profiles

- `permissions.network`: none. Local files by default. `--embed-resources`, remote images and `--citeproc` with remote CSL can fetch URLs named in the input; no host is granted for that.
- `auth.flow: none`. Nothing to sign in to.
- Profiles: `xdg_env`, `multi_profile: false`. One profile. Pandoc's data folder (templates, filters, `init.lua`) is the profile's `$XDG_DATA_HOME/pandoc` **only if that folder exists**. Otherwise pandoc falls back to the host's `~/.pandoc`, and its `init.lua` runs (verified during the audit). Until the hub creates an empty `$XDG_DATA_HOME/pandoc` for each profile, a host `~/.pandoc` reaches every call. The profile's folder is for this machine's own runs: a call from another machine or a sandbox gets empty folders of its own in place of it, gone with the run.

## Coder paths from another machine (`runtime.block_coder_paths`)

pandoc reads an input that is a URL (`https://example.com/a.md`, a `file:` address) and searches `--resource-path`, a list split at `:` (`;` on Windows), for images and other resources: `--resource-path=.:/etc` named a host folder past the word check, which reads only the value's start. The manifest now sets `"block_coder_paths": true`, so a call from another machine or a sandbox is refused any `:` or quote before a host path (`--resource-path=.:/etc`, `--resource-path=a:~/x`, `--metadata=link:/etc/x`), any single-colon scheme aimed at one, and any `scheme://` address (the manifest names no network host), on the hub before it is sent and on the node again.

Pandoc also percent-decodes the name of a resource before it opens it: `-H`, `-A`, `--template` and `--css` (with `--embed-resources`) given `%2Ftmp%2Fsec.txt`, `%2E%2E/sec.txt` or `..%2Fsec.txt` put that file's text in the output, and `--csl` reads it too (checked 2026-12-31 on the sha256-verified 3.14 and 3.15 linux-amd64 binaries). It decodes once (`%252Ftmp` opens nothing), and an input file's own name is not decoded. So under the same switch every word is also read percent-decoded, once and until no escape is left, and refused if that names a host path (`--template=%2Fetc%2Fx`, `-H%2Fetc%2Fx`, `file%3A%2Fx`). No other program that sets the switch decodes a file's name: FFmpeg, auto-editor, ImageMagick, hledger, Beancount, samtools and MediaInfo, given the same spellings, look for a file of that literal name (run the same day at the pinned releases, but FFmpeg 6.1.1, samtools 1.19.2 and MediaInfoLib 24.01 as Ubuntu packages them). `report%201.md`, `styles%2Fmain.css` and `%Y/%m/%d` still pass. This is the word check alone; what the OS sandbox holds is unchanged.

**Accepted: an HTML entity spells a path past the word check.** With `--embed-resources`, Pandoc reads the stylesheet's address out of the page it has made, where an entity is a character: `--css=&#47;tmp&#47;sec.txt`, and the same with `&#x2F;`, `&sol;` or `&#46;&#46;&#47;`, or as `-V css=…`, put that file's text in the output. `-M css=…`, `-H` and `--template` did not, nor did `--css` without `--embed-resources` (checked 2026-12-31 on the sha256-verified 3.14 linux-amd64 binary and 2027-01-01 on the 3.15 one, run with no OS sandbox). The word check reads no entities, and is not meant to: a document on standard input holding `<img src="/tmp/sec.txt">` reads the same file with no path in any word. At Read-only, where a call from elsewhere gives no standard input, the entity does reach world-readable system files that stdin does not offer: `--embed-resources -s --css=&#47;etc&#47;passwd`, with no input file and empty stdin, put `/etc/passwd` in the output (3.14, run with no OS sandbox). The OS sandbox is what holds both, as far as "Files a document names" says it does: a file in the member's home is refused, a world-readable one in `/etc` is not. Pandoc's own `--sandbox` closed both too.

Its own syntax still passes: a relative `--resource-path=.:images`, `-V geometry:margin=1in`, `-M title=Report`, `date:2026-12-22`, `--citeproc --bibliography refs.bib`. A run on the member's own machine is not held to it. The manifest declares no `triggers`.

## Validation

Run in a sandbox on a `git archive` of the commit that carries this file:
- JSON Schema (python-jsonschema 4.23.0, Draft 2020-12): 0 errors against the branch schema and against the manifest schema at `288b34b56`.
- `IntegrationManifest::from_json` + `check(None, allow_built_in = true)` (`pill-plugin` crate): pass.
- Runner `check_blocked_subcommands`: each of the 2 blocked entries refuses a matching call (also after a flag), and a normal call runs.

## Known gaps and follow-ups

- `-L/--lua-filter` and `-F/--filter` run code from a file the caller names. They stay in `safety_notes` and are refused by `runtime.blocked_flags` (see "Blocked flags" below).
- Custom Lua readers and writers are refused at every level: `.lua` anywhere in a word, any writer value ending in `lua`, and `-D/--print-default-template`, which loads its value as a Lua writer whatever it is named (see "Read-only level"). These are pandoc 3.15's three command-line ways into a custom Lua reader or writer (`engineLoadCustom`).
- PDF output runs pdflatex alone, at every level (see "PDF engine"). Typst PDFs go through the Typst integration (`pandoc -t typst -o out.typ`, then `typst compile`).
- Profile data folder: the hub should create `$XDG_DATA_HOME/pandoc` per profile so the host `~/.pandoc` fallback never applies.

## Blocked flags (`runtime.blocked_flags`)

The runner refuses these flags when a caller passes them, before anything starts: a one-letter flag inside any short-flag cluster (case-sensitive), a longer flag by its exact name before `=` in any ASCII case, and a scoped flag wherever its subcommand runs, also behind leading flags and after `--`. Pinned `runtime.args` and the runner's profile flag are never refused. A CLI's own aliases, abbreviated long flags, camelCase spellings and `@file` response files are matched only where they are listed here by name. `test_args`, `login_args` and triggers pass (`crates/plugin/tests/builtin_blocked_flags.rs`).

- `-L` (global)
- `--lua-filter` (global)
- `--lu` (global)
- `--lua` (global)
- `--lua-` (global)
- `--lua-f` (global)
- `--lua-fi` (global)
- `--lua-fil` (global)
- `--lua-filt` (global)
- `--lua-filte` (global)
- `-F` (global)
- `--filter` (global)
- `--filt` (global)
- `--filte` (global)
- `-d` (global)
- `--defaults` (global)
- `--pdf-engine` (global)
- `--pdf-engine-` (global)
- `--pdf-engine-o` (global)
- `--pdf-engine-op` (global)
- `--pdf-engine-opt` (global)
- `-D` (global)
- `--print-default-t` … `--print-default-template` (global, 8 spellings)

Pandoc parses options with GetOpt's `getOpt'` (`CommandLineOptions.hs`), which takes any unique prefix of a long option: the audit ran a Lua filter through `--lua=`, `--lu=` and `--lua-filt=`, and an external filter through `--filt=`. So `--lu` through `--lua-filte` and `--filt`, `--filte` are blocked (`--fil` is ambiguous with `--file-scope`). A `-d/--defaults` file can name filters, a Lua writer, a PDF engine and its options too, so `-d` and `--defaults` are refused at every level (see "PDF engine"). `-D/--print-default-template FORMAT` prints a template, but a `FORMAT` with any extension (`notes.md`, `x.txt`) is split off with `splitExtension` and loaded as a custom Lua writer (`CommandLineOptions.hs:155-162`, `engineLoadCustom`), so it ran any readable file's Lua at every level: `-D` and `--print-default-t` … `--print-default-template` are refused at every level (`--p` … `--print-default-` are ambiguous with `--preserve-tabs` and `--print-default-data-file`, exit 6). A built-in template is read with `--print-default-data-file=templates/default.<format>` instead. One-letter `-L`/`-F`/`-d`/`-D` match case-sensitively, so `-f` (from) and `-l` are unaffected, but an attached value holding `L`, `F`, `d` or `D` (`-VmainFont=...`, `-Vdocumentclass=...`, `-VDate=...`) is refused: write `-V mainfont=...`, `-V documentclass=...`, `-V date=...`.

## Read-only level

Pandoc writes to stdout unless told otherwise, so its Read-only level is held by `tier: "read_only"` entries for every switch that writes a file or names one, in every spelling GetOpt takes (the 114 long options of 3.15's `CommandLineOptions.hs`, the same as 3.14's):

- `-o`, `--o` … `--output` (no other long option starts with `o`)
- `--ex` … `--extract-media` (`--e` is ambiguous)
- `--log` (`--lo` is ambiguous with `--lof`/`--lot`)
- `--da` … `--data-dir` (`--d` is ambiguous; only `--data-dir` starts with `da`): a data folder supplies `custom/` writers, `defaults/`, `filters/` and templates. Fencing it keeps a Read-only call to the default data folder and the working folder.

One-letter `-o` matches inside clusters, so at Read-only an attached value holding `o` (`-Vfontsize=...`) is refused: write `-V fontsize=...`.

Every level: `runtime.blocked_arg_substrings: [".lua"]`. A custom reader or writer (`-t writer.lua`, `--from=reader.lua`) is Lua with `io` and `os`, exactly what `-L/--lua-filter` is blocked for, reached by another switch. The rule stops the dotted spelling only:
- Readers need `.lua` (`App.hs`), so every Lua reader is refused.
- Pandoc runs a writer as Lua whenever the writer name ends in `lua`, with or without the dot (`"lua" \`T.isSuffixOf\` format`, `OutputSettings.hs:129`), case aside (`./WLUA` ran too), before a `+`/`-` extension list as well. **Closed** by `runtime.blocked_flag_value_suffixes`: every writer spelling pandoc 3.15 takes refuses a value ending in `lua`, alone or before any `+` or `-` in it, at every level, before anything starts. The spellings are `-t`, `-w`, `--to` and `--write`'s unique GetOpt prefixes `--wri`, `--writ` and `--write` (`--t`, `--w` and `--wr` are ambiguous and fail, exit 6; `--writer` is unknown). A long spelling is matched in any ASCII case, by its next word or its `=` value; a short one by its next word or its attached value, wherever its letter sits in a single-dash cluster.
  - Reach before the rule: any readable file named by path (`./wlua`, `/tmp/dir/wlua`, `w.mylua`), or one sitting in a data folder's `custom/` (`findFileWithDataFallback "custom"`, `pandoc-lua-engine/src/Text/Pandoc/Lua/Custom.hs:39`): the profile's, or the host's `~/.pandoc` until the data-folder follow-up above. Fencing `--data-dir` at Read-only only dropped the extra data-folder lookup; a path still reached a file.
  - The script's top-level code runs as soon as the writer is chosen, before pandoc checks anything else: `-st ./wlua` and `-sw./wlua` (no template) and `wlua+smart`, `wlua-smart` and `/tmp/mydir/wlua+smart-raw_html` (unsupported extensions) each ran it and then failed (exit 87 and 23). A path holding a `-` before the name (`./my-wlua`, `/tmp/my-dir/wlua`) is read as a format and its extensions (`./my`), so it never reached a writer; the rule refuses it anyway.
  - The third way in, `-D/--print-default-template`, loads any value with an extension as a writer (see "Blocked flags"), so it is refused as a flag rather than by its value.
  - Fail-safe: a single-dash cluster holding `t` or `w` is read as that flag, so `-Vtitle=wlua` is refused: write `-V title=wlua`. `-- -t ./wlua` is refused too, though pandoc reads a word after `--` as a file.
  - Still allowed: `-t gfm`, `-t html5+smart`, `-t markdown-smart+tex_math_dollars`, `-t pdf`, `-t latex`, `-t commonmark_x`, `-V title=wlua`, `-M author=alua` and file names such as `evaluation.md` and `lualatex.tex`.
- False positives (fail-safe): the substring matches inside any word, so `https://www.lua.org/manual/…`, `notes.lua.md` or `*.luau` is refused at every level.

Checked against the sha256-verified pandoc 3.14 linux-amd64 release binary, and the main spellings again on 3.15, with a Lua writer that writes a marker file from its top level: `-t ./wlua`, `-t wlua`, `-twlua`, `-w ./wlua`, `--to ./wlua`, `--to=w.mylua`, `--write=./wlua`, `--wri ./wlua`, `-t /tmp/mydir/wlua` and `-t ./WLUA` each ran the writer (exit 0); the cases above that fail after choosing it each ran its top level; `-f ./rlua` and `--from=rlua` fail as unknown formats (exit 21), as readers need `.lua`; `--t`, `--w` and `--wr` fail as ambiguous and `--writer` as unknown (exit 6). With the same marker file as the value: `-D notes.md`, `-Dx.txt`, `-sDx.txt`, `-Dnotes.md`, `--print-default-template notes.md`, `--print-default-t x.md` and `--print-default-t=` … `--print-default-template=` each ran its top level (exit 87, no template), `--p=` … `--print-default-=` fail as ambiguous (exit 6), and `-D html` and `--print-default-data-file=templates/default.latex` print a built-in template without running Lua (exit 0).

Checked against the pandoc 3.14 and 3.15 linux-amd64 release binaries: every prefix of `--output`, `--extract-media`, `--log`, `--defaults` and `--pdf-engine-opt` was run, and the spellings it accepts are exactly the blocked ones (the rest fail as ambiguous or unknown); `--o=`, `-so` and a `-t writer.lua` custom writer each wrote a file.

The `--da` … `--data-dir` set is from 3.15's `CommandLineOptions.hs` (114 long options; `data-dir`, `defaults`, `default-image-extension`, `dpi` and `dump-args` start with `d`) and was run against the same release binaries: `--da=` … `--data-dir=` each read templates from the named folder, and `--d=` failed as ambiguous.

TeX defaults: `openout_any=p` and `shell_escape=p` are TeX Live's defaults (and MacTeX's and Debian's). The manifest also offers Windows, where MiKTeX keeps its own policy; that was not checked. Nor was Windows' program lookup: `CreateProcess` searches the working folder before `PATH`, so at Standard a `pdflatex.exe` written there first (`--extract-media=.` saves a document's embedded files into it) could be what a PDF run starts.

## PDF engine

`runtime.args` pins `--pdf-engine=pdflatex`, and every level refuses the switches that would move it: `--pdf-engine` (exact: `--p` … `--pdf-engin` are ambiguous with `--pdf-engine-opt`), `--pdf-engine-` … `--pdf-engine-opt` (all four spellings GetOpt reads as `--pdf-engine-opt`), `-d` and `--defaults` (exact: `--d` … `--default` are ambiguous with `--default-image-extension`). The pin is the manifest's own word, so it is never refused; a caller's own spelling of any of these is, before anything starts, wherever the call runs.

Why every level, not Read-only alone: Standard keeps `-o`, and `-o x.pdf` picks an engine from the output format when none is named (`CommandLineOptions.hs:209-221`): `-t html`/`html5` an HTML engine (WeasyPrint by default, or wkhtmltopdf, pagedjs-cli or Prince), `-t ms` groff or pdfroff, `-t context` ConTeXt, `-t typst` Typst, and `-t latex`/`beamer` a LaTeX engine; `-t revealjs` has no PDF engine at all. Every engine but pdflatex writes or runs commands from the caller's argv (checked against the 3.14 release binary, whose `PDF.hs` 3.15 keeps unchanged, with groff 1.23, latexmk 4.83 and TeX Live 2023):
- `groff`: pandoc turns on groff's unsafe `-U` whenever the source holds `.PDFPIC`, and `.sy` then runs a shell command (from `-V header-includes=…` or a raw `{=ms}` block).
- `lualatex`: `\directlua{io.open(…)}` writes anywhere; LuaTeX's Lua `io` ignores `openout_any`.
- `latexmk`: runs a `./latexmkrc` (Perl) from the working folder, and a `latexmkrc` that turns on `-shell-escape` lets a raw `\write18` run a command.
- An engine path (`--pdf-engine=./bin/pdflatex`) runs that file: pandoc checks only the base name.
- `--pdf-engine-opt`: `-shell-escape` or `--enable-write18` lets pdflatex run commands, and `-output-directory` moves its writes.
- A defaults file (`-d x.yaml`) read after the pinned `--pdf-engine=pdflatex` overrides it (to `groff`, to `lualatex`), passes `pdf-engine-opts: [-shell-escape]`, and names `filters:` and a Lua `writer:`.

pdflatex starts in the run's working folder, told `-output-directory <temp>` (pandoc's temp folder, also `TEXMFOUTPUT`) (`PDF.hs:426-428`; `PDF.hs:447` starts it with no folder of its own), under TeX Live's defaults `openout_any=p` and `shell_escape=p`. `openout_any=p` refuses an absolute or `..` `\openout`, so a write stays in the run's working folder or pandoc's temp folder, which pandoc removes after the run. `shell_escape=p` is restricted mode, not off: `\write18` runs only the commands on `shell_escape_commands` (TeX Live 2023 `texmf.cnf:616` sets `shell_escape = p`, `627-637` lists the commands, `668` sets `openout_any = p`), which include `repstopdf`, run on any EPS image a document includes. `repstopdf` runs Ghostscript with `-dSAFER`, so the host's Ghostscript, and its patch level, is part of what a PDF run reaches.
- `openin_any=p` is not to be pinned: it breaks every PDF under Pill's own data folder (see "Files a document names"). Pinning `openout_any=p` and `shell_escape=f` on every run would need `runtime.env_overrides` to take them, which `check_env_override` (`crates/plugin/src/integration.rs:161-191`) refuses today. A pinned `--pdf-engine-opt=-no-shell-escape` in `runtime.args` would turn restricted mode off on TeX Live (MiKTeX spells it `--disable-write18`), at the cost of EPS images, which would no longer convert on their own.

Checked against the sha256-verified pandoc 3.14 linux-amd64 release binary, with `--pdf-engine=pdflatex` first on every call (3.15: see "What 3.15 changes"):
- Every conversion that is not PDF runs as before (exit 0): `--version`, `--list-input-formats`, `-t html`, `-o out.docx`, `-o out.epub`, `-t ms -o out.ms`, `-t context -o out.tex`, `-t typst -o out.typ`.
- LaTeX and Beamer PDFs (`-o x.pdf`, `-t beamer -o x.pdf`, `-t pdf` to stdout) run only `pdflatex -halt-on-error -interaction nonstopmode -output-directory <temp> <temp>/input.tex`.
- An implicit engine fails closed in pandoc itself (exit 4, `pdf-engine pdflatex is not compatible with output format …`): `-t ms`, `-t context`, `-t html`, `-t html5`, `-t revealjs` and `-t typst`, each with `-o out.pdf`.
- YAML metadata `pdf-engine: groff` and `pdf-engine-opts: [-shell-escape]` in the input is ignored (pdflatex runs, cleanly); an `init.lua` in a data folder does not run on a conversion; the old `--latex-engine` and `--latex-engine-opt` are gone in 3.14 (exit 6).

Typst PDFs: the Typst integration typesets them (`pandoc -t typst -o out.typ`, then `typst compile out.typ`).

## Files a document names

No rule on a call's words sees what a document itself names. Probed 2026-12-23 on the sha256-verified pandoc 3.14 linux-amd64 release binary with TeX Live 2023, and again through the node's own runner, a call from elsewhere held by Landlock.

**What a document reaches.** Given on standard input, each of these put a host file's text or bytes in the output (DOCX and EPUB output take a document's local images in too: see the table below): `![](/path)` and a raw `<img src="/path">` with `--embed-resources`, LaTeX `\input{/path}` read with `-f latex`, RST `.. include::` and `csv-table`'s `:file:`, Org `#+INCLUDE`, and raw TeX `\input{/path}` or `\openin` in a PDF run. The reader does not look at what the file is: `![](/etc/hosts)` was taken as an image too (exit 0, no warning). A file TeX cannot typeset (`\input{/etc/hosts}`, which holds `#`) fails the run (exit 43).

**What already holds:**
- **Read-only takes no standard input** (`runtime.allow_read_only_stdin` is not set), so a call there reads only documents that are files already.
- **From another machine or a sandbox,** the OS sandbox holds the run. On Linux a file in the member's home was refused in every form tried (`permission denied`, or pandoc's "Could not load include file"). The system's own folders stay readable, `/etc` and `/opt` among them, so a world-readable file there (`/etc/passwd`) can still be included. pdflatex does not start at all (`posix_spawnp: permission denied`: a confined run starts its own program alone, and this manifest names no `exec_helpers`), so TeX's `\input` in a PDF run only happens on the member's own machine. macOS is held by the same list of programs and by its denied folders; that was not run live.
- **On the member's own machine** nothing holds a document but the person's own rights, as with any program they run.

**`--sandbox`** (pandoc's own: readers and writers get only the files the call names) closed every one of those reads but TeX's, which pdflatex makes, not pandoc. It is **not pinned**, since it breaks everyday work:

| Call | With `--sandbox` |
|---|---|
| `notes.md -o notes.docx`, `report.docx -t gfm -o report.md` (`--extract-media` too), `paper.md --citeproc --bibliography refs.bib -o paper.html`, a bibliography named in the document, `--template`, `-H`, `--reference-doc`, several inputs, PDF and Beamer (an image too) | as before |
| An image in a DOCX, an EPUB or an `--embed-resources` page; `--css` with `--embed-resources` | left out, with a warning (exit 0) |
| A LaTeX `\input` or an RST `include` of a file beside the document | left out, with a warning (exit 0) |

Nor is it pinned at Read-only (`runtime.tier_runtime`). A flag pinned at one level is refused from callers at every level (`implicit_blocked_flags`), so Standard, the one level that takes standard input, could no longer ask for it. A caller may pass it at both levels today, and a safety note says when. A pin would also need its other spellings (`--sa` to `--sandbo`) blocked, since a later `--sandbox=false` turns it off.

**TeX's own guard.** `openin_any=p` refuses an absolute or `..` path to `\input` and `\openin`; TeX Live's default is `a`, any file. Set in the environment, or as `--pdf-engine-opt=-cnf-line=openin_any=p`, it closed both on TeX Live 2023, and with a temporary folder on a path with no dot folder, plain documents, images (beside the document, absolute and in `..`) and an `\input` of a file beside the document typeset as before. It is **not applied, and should not be**:
- **It breaks every PDF where Pill lives.** `p`, and `r` too, refuse any path with a folder whose name starts with a dot (`kpathsea_in_name_ok`, whose check is the internal `kpathsea_name_ok`: `texk/kpathsea/tex-file.c:1211-1226` in TeX Live 2023), before `TEXMFOUTPUT` is looked at. pdflatex is given its input by its full path in the profile's temporary folder, and the node's data folder is `~/.pill/node` unless it is moved. Run on TeX Live 2023 with pandoc 3.14: under `…/.pill/node/…/tmp` a one-line document failed with `p` and with `r` (exit 43, `Not reading from …/input.tex (openin_any = p)`) and typeset with neither set; under the same folders without the dot it typeset with all three.
- **TeX Live 2026 ignores it.** Upstream made it do nothing (`kpathsea_in_name_ok` returns true for any read), saying in `texmf.cnf` that ordinary runs fail with anything but `a` and that it "gave a false sense of security".
- `runtime.env_overrides` takes upper-case names and opt-out values alone (`check_env_override`), so it can hold neither `openin_any` nor `p`, and need not.
- `-cnf-line` is TeX Live's. MiKTeX 23.10's pdfTeX refuses it (exit 1), which would break every PDF on Windows machines that use MiKTeX, and TeX Live 2019 ignores it with a warning.
- `shell_escape=f`, or `-no-shell-escape`, closes none of these reads, and EPS images would no longer convert (see "PDF engine").

## GHC runtime options

`runtime.args` starts with `--RTS`, ahead of the PDF engine pin and of every word a caller passes.

Pandoc is a Haskell program, and pandoc 3.15's `pandoc-cli` links it with GHC's `-rtsopts` (`pandoc-cli.cabal:61-63`; line 63 is `-rtsopts "-with-rtsopts=-A8m -O64m"`), so the GHC runtime reads any `+RTS … -RTS` block on the command line before pandoc sees it. Three of those options write a statistics file wherever their argument points (GHC 9.10.3, which pandoc 3.15's release is built with, `rts/RtsFlags.c:1403-1428`): `+RTS -S<file>`, `-s<file>` and `-t<file>`. `runtime.blocked_flags` cannot fence them: `-s` and `-t` are everyday pandoc flags (`-s/--standalone`, `-t/--to`), and GHC reads those letters as runtime options only inside a `+RTS` block, before pandoc sees its argv, so a block on the letters would refuse everyday conversions and still not say which words the runtime takes. They work at Read-only, which only fences pandoc's own output switches.

`--RTS` tells the runtime to stop reading runtime options (GHC 9.10.3 `rts/RtsFlags.c:776-781`): every later word, `+RTS` included, goes to pandoc unread. Pandoc takes a bare `+RTS` as an input file name, and the words after it (`-S<file>`, `-RTS`) as unknown pandoc options, which it refuses (exit 6) before reading or writing anything. Because the pin is the first word, a caller's words always land behind it. The runtime also reads options from a `GHCRTS` environment variable; the runner clears the environment before each run and no override sets it, so it never reaches pandoc, and `GHCRTS` is in `DANGEROUS_ENV`, so no manifest override, secret or profile variable may ever name it.

Checked against the sha256-verified pandoc 3.14 linux-amd64 release binary, and again on 3.15:
- Without `--RTS`, `+RTS -S<file>`, `+RTS -s<file>` and `+RTS -t<file>` each wrote the named file and pandoc exited 0.
- With `--RTS` first, all three fail (exit 6, or 20 where the file name makes the words read as a `-t` value) and write nothing, including behind a repeated `--RTS +RTS …`.
- Maintenance: re-probe `--RTS` on every pandoc version bump (last done for 3.15). If upstream moves to `-rtsopts=ignore` or `ignoreAll`, GHC leaves `--RTS` in argv, where pandoc would refuse it as an unknown option on every call.
- With `--RTS` first, everyday conversions still run (exit 0), an implicit PDF engine still fails closed (exit 4, see "PDF engine"), and `pandoc lua` and `pandoc server` are still refused by `runtime.blocked_subcommands` before anything starts.

## Working folder (`runtime.run_folder`: `thread`)

A call on the thread's own machine starts in the thread's folder, so relative names in the examples work and what the tool writes is kept. It is not confined there, as before: it could always be given any full path. What is new is what it finds where it starts. Traced on 2026-12-26 (`strace -f -e trace=%file`, Linux x86_64, in a folder of its own): `pandoc notes.md -o notes.docx` opened `notes.md` and `notes.docx`, nothing else there. For a PDF, `pdflatex` looks for its classes and its format (`./article.cls`, `./pdflatex.fmt`) there first: TeX that a document could hold itself, under the same `shell_escape=p` and `openout_any=p`. A custom writer there still needs `-t` to name it, which stays refused.

## What 3.15 changes

Read in the source at `3.15` against `3.14`, and run on the sha256-verified 3.15 linux-amd64 release binary (GHC 9.10.3) with TeX Live, on 2026-12-31.

- **The command line is the same.** No option was added, removed or renamed (`CommandLineOptions.hs`), so every blocked spelling above is still the whole set: each prefix of `--output`, `--extract-media`, `--log`, `--data-dir`, `--defaults`, `--pdf-engine`, `--pdf-engine-opt`, `--lua-filter`, `--filter`, `--print-default-template` and `--write` was run again, and 3.15 accepts exactly the blocked ones. `PDF.hs` and the custom writer loader (`Lua/Custom.hs`) did not change.
- **The pins still hold.** `--RTS` first stops all three statistics files, which are written without it. With `--pdf-engine=pdflatex`, a LaTeX PDF is made, `-t ms`, `context`, `html`, `html5`, `revealjs` and `typst` to a PDF exit 4, and `pdf-engine` in a document's metadata is ignored. (A Beamer PDF stopped at a LaTeX package that machine did not have, inside pdflatex.) HTML, DOCX, EPUB, ms, ConTeXt and Typst output exit 0.
- **`PANDOC_USER_DATA_DIR` (new)** names the data folder, and an empty value means none. The runner clears the environment, so a host's value never reaches pandoc. Set to empty, it stopped the fallback to the host's `~/.pandoc` ("Network, sign-in and profiles") in a run here; the manifest does not set it yet, so that follow-up stands.
- **`file:` addresses are now percent-decoded** (`uriPathToPath`), so `file:%2Fetc%2Fhosts` can name a host file where 3.14 looked for one of that literal name. A call from another machine is refused any word or value that starts with `file:`, whatever follows, so nothing new passes.
- **`--sandbox`** now lets `--epub-cover-image` through, as the call names that file. It still left out an RST `include` and a LaTeX `\input` of a file outside.
- **Output that differs:** metadata fields keep the order the document gives them (before: alphabetical), and conversions are faster.
