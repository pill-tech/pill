# ImageMagick — integration audit

Audit record for the built-in `dev.pill.imagemagick` manifest ([pill-plugin.json](pill-plugin.json)), 2026-12-13.

## Upstream

|  |  |
|---|---|
| Repository | https://github.com/ImageMagick/ImageMagick |
| License (SPDX) | `ImageMagick` — the ImageMagick License (an Apache-2.0-style permissive license), SPDX id `ImageMagick`. |
| Program | `magick` |
| Pinned version | `7.1.2-39` (upstream release 2026-12-25) |
| Why this version | Latest ImageMagick 7 release, the first line that ships official portable macOS arm64 and Linux builds on GitHub. The Q16-HDRI variant is ImageMagick's default build configuration. |

## Provenance and checksums

Strategy `github_release`: Pill downloads the platform's file over HTTPS and refuses it unless its SHA-256 matches.

| Platform | Artifact | SHA-256 |
|---|---|---|
| darwin_arm64 | [ImageMagick-7.1.2-39-portable-Q16-HDRI-macos-arm64.tar.xz](https://github.com/ImageMagick/ImageMagick/releases/download/7.1.2-39/ImageMagick-7.1.2-39-portable-Q16-HDRI-macos-arm64.tar.xz) | `b5d011dbcde9e60d087e384bfe6b2bce37d8a65740739348eff4fafd0298f2ba` |
| linux_x86_64 | [ImageMagick-7.1.2-39-portable-Q16-HDRI-linux-x64.tar.xz](https://github.com/ImageMagick/ImageMagick/releases/download/7.1.2-39/ImageMagick-7.1.2-39-portable-Q16-HDRI-linux-x64.tar.xz) | `4fd22d684da51434fa0933cc1efdacd6304395723eb51c2521a867476e50d97e` |
| linux_arm64 | [ImageMagick-7.1.2-39-portable-Q16-HDRI-linux-arm64.tar.xz](https://github.com/ImageMagick/ImageMagick/releases/download/7.1.2-39/ImageMagick-7.1.2-39-portable-Q16-HDRI-linux-arm64.tar.xz) | `871d7937fd7741c75ccec700079cdfb22a88d3e5b2db5fa2e68f9a582f475119` |

- **Where each sum came from:** the release's own asset digest as GitHub publishes it (`digest: sha256:…` on each release asset of the upstream repository).
- **Recomputed, not copied:** every artifact above was downloaded again in a clean cloud sandbox and its SHA-256 recomputed with `sha256sum`; all matched.
- **Program inside the archive** (listed in the same sandbox):
  - `darwin_arm64`: `ImageMagick-7.1.2-39-portable-Q16-HDRI-macos-arm64/bin/magick`
  - `linux_x86_64`: `ImageMagick-7.1.2-39-portable-Q16-HDRI-linux-x64/bin/magick`
  - `linux_arm64`: `ImageMagick-7.1.2-39-portable-Q16-HDRI-linux-arm64/bin/magick`
- **`asset_pattern`:** left out. The program sits at a different path on each platform (see above); with no pattern pinned, the node takes the shallowest file named `magick` in the unpacked archive, and refuses the release if two are equally shallow. Per-platform `asset_patterns` could pin each path instead.
- **macOS links nothing outside the system.** `bin/magick` in the macOS archive loads `/usr/lib/libc++.1.dylib`, `libresolv.9.dylib`, `libiconv.2.dylib` and `libSystem.B.dylib` alone (its Mach-O load commands, read 2026-12-27). 7.1.2-37 also loaded `/opt/homebrew/opt/libomp/lib/libomp.dylib`, so on a Mac without Homebrew's `libomp` every run ended at once (`dyld: Library not loaded`). From 7.1.2-39 OpenMP is linked in. Read the load commands again on every version bump: a path under `/opt/homebrew` or `/usr/local` is a broken pin.

## Runtime

- argv: `magick <caller arguments>` — no shell, `execution_locality: any_node`, `os_support`: macos, linux.
- `env_overrides`: none needed (see Telemetry); Pill's baseline still applies.
- `blocked_subcommands`:
  - `display`: opens an X11 window; there is no screen on a headless node.
  - `animate`: opens an X11 window, as `display`.
  - `import`: captures the screen of an X server, which an agent should never do through this integration.
- `blocked_flags`:
  - `-script`: `magick -script <file>` (or `-script -`, read from stdin) runs every line of a file as ImageMagick arguments, out of sight of every word check Pill makes. Refused in any case (`-SCRIPT`, `-Script`), with a value attached (`-script=x`, `-script:x`), anywhere in a call and after `--`, by the plugin runner, the hub and the node, whoever calls.

## Telemetry, self-updates and listeners

- ImageMagick has no telemetry and no update check, and no server mode.
- **Security policy: open.** The portable build ships an open `policy.xml` (`Policy: Undefined, rights: None`). Every coder is on, including PS, EPS, PDF, XPS (Ghostscript), MSL (`msl:` and `magick conjure`, ImageMagick's scripting language), MVG, MSVG, TEXT (`text:/path` renders any readable file into an image, verified in the security review), and HTTP(S) and FTP (fetched through `curl -s -L`, which keeps TLS checks on).
- **Delegates.** When the programs exist on the node, ImageMagick calls `gs`, `libreoffice` (through a shell command line), `lpr`, `curl`, `ffmpeg` and `rsvg-convert` to read and write formats it does not decode itself.
- `safety_notes` names the open policy, `text:`, `msl:`/`conjure`, URL inputs and the Ghostscript and LibreOffice delegates, and that a call from another machine or a sandbox runs under Pill's strict policy instead (see below). Replacing the archive's own open `etc/` policy for local runs too is left to the whole-archive installer follow-up.
- Scope: the pinned build was checksum-verified and its `--help`/`--version` run in the sandbox. Its source was not re-audited line by line, so the telemetry findings rest on the upstream source and documentation for this release.
- No TLS-weakening variable (`NODE_TLS_REJECT_UNAUTHORIZED`, `PYTHONHTTPSVERIFY`, `*_INSECURE`, `*_CA_BUNDLE`, proxies) is set anywhere in the manifest.
- No webhook or tunnel is declared: the manifest has no `triggers`, and `permissions.public_webhook` is absent. Listener subcommands are blocked where the tool has them (see Runtime).

## Coder paths from another machine (`runtime.block_coder_paths`)

ImageMagick reads a coder named before a single `:`: `text:/etc/passwd` renders the file, `msl:/x` runs a script, `8BIM:/x` and other digit-led coders too, and `text://etc/passwd` reaches the same file. A call from another machine or a sandbox is already refused any word naming a host path (`/x`, `../x`, `~/x`, `$HOME/x`, `C:\x`); the manifest also sets `"block_coder_paths": true`, so such a call is refused any single-colon scheme or coder aimed at one, and with it any `scheme://` address (`url:`, `http(s):` inputs: the manifest names no network host), on the hub before it is sent and on the node again. Channel formats (`R:out.raw`) and geometry pass. A run on the member's own machine is not held to it. The word check never sees a coder chain a file read inside the run names (an MSL or MVG script, an SVG's `href`): the strict Pill-owned `policy.xml` below covers that.

## Strict `policy.xml` for a call from another machine

Every proxied run of ImageMagick (this manifest's id, or a program whose name, in the manifest or once links are followed, is `magick`, `convert`, `mogrify`, `identify`, `composite`, `montage`, `conjure`, `compare`, `stream` or `magick-script`, any case, `.exe` left off, a Debian `-im6`/`-im7` suffix too: `convert-im6.q16`; a custom manifest's `im` that links to `magick` is one) reads a strict policy the node ships (`crates/node/src/integrations/imagemagick-policy.xml`):

- **What it denies:** `@file` paths (`domain="path" pattern="@*"`: `label:@/etc/passwd`, and `-write info:l.txt` then `@l.txt`); the coders `TEXT`, `MSL`, `EPHEMERAL`, `8BIM*`, `URL`, `HTTP`, `HTTPS`, `FTP`, `MVG`, `MSVG`, `VID`, `SHOW`, `WIN` and `X`; and every delegate (`domain="delegate" pattern="*"`: `gs`, `libreoffice`, `curl`, `lpr`, `ffmpeg`, `rsvg-convert`). Built-in raster coders (PNG, JPEG, WebP, HEIC to read, GIF, TIFF, BMP, AVIF, INFO, LABEL, CAPTION, XC) keep working.
- **What one run may take** (`domain="resource"`, modeled on upstream's `policy-websafe.xml` and `policy-limited.xml`, sized up for photos): `width` and `height` `32KP`, `list-length` `1024`, `area` `128MP`, `memory` `2GiB`, `map` `4GiB`, `disk` `4GiB`, `time` `570` seconds; and `domain="system"` `max-memory-request` `2GiB`. An image past a side or the frame count is refused; one past `area`, or that `memory` has no room for, is kept in a temporary file, and is refused once a run's files would pass `disk`. A caller's `-limit`, or a `MAGICK_*_LIMIT` variable, only lowers them (`SetMagickResourceLimit` takes the smaller).
  - `memory` counts pixels alone. `max-memory-request` bounds any one other allocation, such as a `-morphology` kernel, whose size is the caller's word. It bounds each one, not their sum: many small ones are not stopped by it.
  - `time` is for each image, counted from when it is made (`image->ttl`, `MagickCore/image.c:196-198`), not for the run: a run of many images may take longer. The node's own time limit for the call is what ends a run.
- **Where its temporary files go:** the run's own folder (`<data>/integrations/runs/<id>`), never the profile's `tmp`. The node sets `MAGICK_TEMPORARY_PATH`, which ImageMagick reads first, and `TMPDIR` (on Windows `TMP` and `TEMP` too) after every other variable. A run stopped by the node's time limit is killed and cannot tidy up, so the node removes that folder however a run ends, and sweeps what a crash left as it starts. A proxied run with no folder of its own does not start. The policy pins it too (`domain="resource" name="temporary-path" value="."`, the folder a run starts in, its own): ImageMagick reads a call's `registry:temporary-path` before the variables, and the policy's after both (`MagickCore/utility.c:1713-1738`), so `-set registry:temporary-path '.%[zz]./…'`, which the word check does not see as `..`, moves nothing. It does not hold where ordinary output goes: `-set filename:d …` with `'%[filename:d].png'` can still name a file in the run's own profile.
- **Checked live:** see "Resource limits, checked live".
- **No program named `…script`:** ImageMagick reads the first word of a program whose name ends in `script`, any case, as a script to run (`MagickWand/magick-cli.c:1329-1336`), so `magick-script -` runs its standard input as arguments with no `-script` for `blocked_flags` to see. This manifest runs `magick`, but a custom one could name another. A proxied ImageMagick run whose program's file name ends so (`.exe` left off, and a Debian `-im6`/`-im7` suffix too: `magick-script-im7.q16`) is refused before anything is written or started, and so is one whose program links to such a file. A helper program's name (`runtime.exec_helpers`: `ghostscript`) is not looked at: it is not ImageMagick. A run on the member's own machine is left as it is.
- **Where it lives:** written once per version to `<data>/integrations/runtime/imagemagick-policy-<sha>/policy.xml`: `0700` folders that are no links, the file `0444`, this user's, one link, exactly the shipped bytes, written beside and renamed into place; anything else found in that folder (a `delegates.xml`) is removed, since ImageMagick reads every configure file it finds there. A run whose policy cannot be kept as shipped does not start.
- **How the run reads it:** `MAGICK_CONFIGURE_PATH` names that folder alone, set by the node after every other variable; only that folder (never the runtime folder above it) is added to what the run's OS sandbox reads, and never to what it writes. `MAGICK_CONFIGURE_PATH`, `MAGICK_CODER_MODULE_PATH`, `MAGICK_CODER_FILTER_PATH` and `MAGICK_HOME` (the install folder ImageMagick reads its configuration and coders from) are reserved (`DANGEROUS_ENV`): no manifest, profile or secret may set them.
- **Where else ImageMagick looks:** ImageMagick 7 reads `policy.xml` from every configure folder it finds and applies their rules in that order, a later one able to grant what an earlier one denied, or to raise a limit (for a value the last match wins, `GetPolicyInfo` in `MagickCore/policy.c`). The order on the portable build (`GetConfigurePaths`, `MagickCore/configure.c`): `MAGICK_CONFIGURE_PATH` (this policy, first); the install's own folders (`$MAGICK_HOME/etc/ImageMagick-7`, and the folder beside its program, `<install>/etc/ImageMagick-7`: the archive's open policy, which grants nothing and sets no limit); the current folder (`:952`); then the user's (`:960-983`): `$XDG_CONFIG_HOME/ImageMagick` and `$HOME/.config/ImageMagick`. `$HOME/.magick` was ImageMagick 6's; 7.1.2 does not read it. Checked live on the pinned build: `-list policy` shows this policy first, then the archive's, then the built-in one.
  - **The user's folders:** a proxied run's `XDG_CONFIG_HOME`, and its `HOME` where the node moves it, are empty folders of that run's own (since 2027-01-01; its profile's before, where a `delegates.xml` it left would have named commands for a later run on the machine itself). Before it starts, the node looks for `$XDG_CONFIG_HOME/ImageMagick`, `$HOME/.config/ImageMagick` and, for a build of ImageMagick 6, `$HOME/.magick` wherever that `HOME` or `XDG_CONFIG_HOME` is inside a folder the run writes, and refuses to start if any is there (a folder, a file or a link, a dangling one too), saying which to remove. A `HOME` the node leaves as the member's own (never moved on macOS) is outside every folder the run writes, so what is there is the member's own configuration and never a reason to refuse.
  - **On Windows** (this manifest does not offer it; a custom one could) ImageMagick falls back, where `XDG_CONFIG_HOME` is not set, to `ImageMagick` in the first of `%LOCALAPPDATA%`, `%APPDATA%` and `%USERPROFILE%` that is (`configure.c:961-974`). The node looks in all three, and in `%USERPROFILE%`'s `.config\ImageMagick` and `.magick`, whatever else is set, under the same rule: only where the folder is inside one the run writes, compared in any case and with either separator. One the run does not set counts as its `HOME`, which is what the confined program is given for it.
  - **The current folder:** a proxied run starts in an empty folder made for it alone, so nothing a caller left there before is read.
- **Not covered:** a run on the member's own machine keeps the policy its ImageMagick has. A rule granting rights in the install's own configure folder, or in the member's own `HOME` where it is not moved, could win on ImageMagick's order; both sit outside every folder a proxied run may write (its run's own), so a caller cannot plant one there, and the OS sandbox stays the backstop.
- **What the policy does not close, and what does:** an MVG primitive in a word, `-draw "image over 0,0 40,40 '/host/x.png'"`, names a host file for ImageMagick to read, and the policy denies no path. From elsewhere it is refused by the word check: under `block_coder_paths` any quote before a host path is (`'/host/x.png'`), and ImageMagick reads an unquoted `/` as the end of the primitive's token. The same primitives read from a file are closed by `-script` being blocked and by the policy's `MVG` and `MSVG` coders. A relative path (`'x.png'`) names a file in the run's own folder, which the run may read. The OS sandbox is the backstop: Linux's Landlock reads only the folders it is given (the run's own, its program's, the policy's and the system's), and macOS's Seatbelt reads everything but what it is denied (the member's home, other volumes, temporary folders, the Keychains and Pill's own data).

### Resource limits, checked live

Run 2026-12-23 on the pinned 7.1.2-37 linux-x64 build (SHA-256 checked) with the shipped policy file, in a clean cloud sandbox (16 CPUs, 32 GB), its temporary folder watched throughout.

- **Before:** `-size 200000x200000 xc:black null:` set out a 480 GB pixel file and had written 24 to 43 GB of it when stopped after 40 seconds. `-list resource` said `Disk: unlimited`.
- **Refused with no pixel file, in under 0.1 seconds (exit 1):** the same call, a 32001-pixel side, 31000x31000 and 20000x20000, `-resize 200000x200000!`, a 117 KB PNG that opens to 31000x31000, a PNG of 100000x100000, and a GIF of 5000 frames. Raising the limits with `-limit` or `MAGICK_*_LIMIT` variables changed nothing.
- **Refused once the room was used:** 40 changed frames of 6000x6000, after 3.8 GB of temporary files, all removed as it ended.
- **Still works:** a 4000x3000 image resized and converted to and from JPEG, WebP, TIFF, GIF, BMP and AVIF, `identify` on each, `label:` and `caption:`; 8K to 4K; a 50 MP photo resized, turned and blurred, and saved as AVIF; 108 MP and 200 MP photos resized; a 30000x4000 panorama; GIFs of 300 and 1000 frames; `mogrify` over 120 photos of 12 MP; a contact sheet of 30.
- **Temporary files:** none up to a 108 MP resize; 2.3 GB for a 200 MP photo, which is past `area`; 4 GiB at most in one run, removed as ImageMagick ends.
- **A run killed part way** (a blur over 15000x15000 pixels, SIGKILL after 5 seconds) left two pixel files, 1.7 GB, wherever its temporary folder was: the profile's `tmp` with `TMPDIR` alone, the run's own folder with `MAGICK_TEMPORARY_PATH` set. Through the node's runner, held by Landlock, two such calls stopped by a 6-second limit each set out 3.4 GiB in the run's folder and none in the profile's `tmp`, and nothing was left in either.
- **One large allocation:** `-size 1x1 xc:red -morphology Convolve Square:9000 null:` took 6.2 GB of memory and 34 seconds without `max-memory-request`. With it the call is refused in 0.01 seconds (exit 1). Everyday work is unchanged: 8K and 50 MP photos resized, turned and blurred, WebP, AVIF, TIFF, `label:` and `caption:`. A 50 MP turn and blur still peaks at 2.5 GB and a 200 MP resize at 3 GB, since `memory` and `map` hold pixels beside it.
- **`-despeckle` on a 200 MP photo** is refused: its second copy passes `disk`.
- **What no longer fits from elsewhere:** a contact sheet that reads 120 photos of 12 MP whole (17 GB of pixels). Read at size, it works and writes no temporary file: `magick montage 'a.jpg[128x128]' 'b.jpg[128x128]' … sheet.png`.
- **HEIC:** read only. This build lists it `r--` and has no encoder, whatever the policy: `out.heic` warns, holds a PNG and exits 0, so the manifest offers opening HEIC and never writing it. A 4000x3000 HEIC resized to JPEG, PNG and WebP under this policy.
- **`temporary-path`:** without it, both `-define registry:temporary-path=../../profile/tmp` and the `%[zz]` form put a killed run's 1.1 GB pixel file in the profile's `tmp`, though `MAGICK_TEMPORARY_PATH` named the run's folder. With it, both stayed in the run's folder. Resizes to JPEG, PNG, WebP, AVIF and TIFF, and of a 210 MP image, still worked.
- **Maintenance:** for a limit the last policy ImageMagick reads wins, and the archive's own `etc/ImageMagick-7/policy.xml` is read after this one. At 7.1.2-37 and 7.1.2-39 it sets none. Check `-list resource` again on every version bump.
- **Checked again at 7.1.2-39** (2026-12-27, linux-x64, SHA-256 checked, the shipped policy file, beside 7.1.2-37 on the same machine): the same limits listed; PNG converted to and from JPEG, WebP, TIFF, GIF, BMP and AVIF, `info:`, `xc:` and `mogrify` work; `text:`, `@file`, `msl:`, `mvg:`, `msvg:`, `url:`, `https:`, `8BIM:`, PS and PDF inputs, a 32001-pixel side, 200000x200000, and 31000x31000 with raised `-limit`s are refused on both. `delegates.xml` is the same file; the archive's `policy.xml` differs in comments alone. `label:` and `caption:` were not compared: that machine has no fonts.
- **Through the node's runner:** a call from elsewhere, held by Landlock, listed these limits and was refused the 200000x200000 and 31000x31000 images; a 4000x3000 resize ran.
- **`…script`:** `magick-script -`, `MAGICK-SCRIPT -`, `foo-script -` and `x.script -` each ran a script from standard input. `magick-script-im7.q16` and `magick-script.exe` did not on Linux, and are refused all the same. The file a program links to is checked too, since the node starts that one.

## Network, sign-in and profiles

- `permissions.network`: none. Local files by intent. URL inputs (`url:`, `http(s):`, `ftp:`) fetch through `curl` if an agent passes one; no host is granted.
- `auth.flow: none`. Nothing to sign in to.
- Profiles: `xdg_env`, `multi_profile: false`. One profile. **Profile isolation does not cover ImageMagick's own config:** a host `~/.config/ImageMagick/policy.xml` was applied even with the profile's `XDG_CONFIG_HOME` pointing elsewhere (checked live in the security review). A stricter host policy only tightens things; the hardened bundled policy is the follow-up above.

## Validation

Run in a clean cloud sandbox on a `git archive` of the commit that carries this file:
- JSON Schema (python-jsonschema 4.23.0, Draft 2020-12): 0 errors against the branch schema and against the updated schema at `288b34b56`.
- `IntegrationManifest::from_json` + `check(None, allow_built_in = true)` (`pill-plugin` crate): pass.
- Runner `check_blocked_subcommands`: each of the 3 blocked entries refuses a matching call (also after a flag), and a normal call runs.

## Known gaps and follow-ups

- No macOS x86_64 or Windows build is pinned: upstream ships no macOS x86_64 portable build, and its Windows builds are `.7z` archives. Those platforms are not offered.
- Portable builds bundle their delegate libraries; the program needs the rest of its archive beside it at run time (libraries, data files). The node's install unpacks the whole verified archive into the version's own folder and runs the program from there, so they stay beside it.
- `conjure` (MSL) is documented, not blocked, by design. On a call from another machine the strict policy above denies the MSL coder, which closes `conjure` and `msl:` together; on the member's own machine both still run.

## Levels (`runtime.capability_tiers`)

Standard alone. `magick` names its outputs positionally, and `mogrify` edits in place. `magick identify` takes no output option (its own parser refuses `-write`), but under the bundled open `policy.xml` reading can still write or delete: an `msl:` script or `.msl` file runs `<write>`, `ephemeral:` deletes the file it reads, and an SVG or MVG input can name either from inside the file, out of sight of any argv check. So there is no Read-only level until a restrictive policy can be pinned per level.

## File names, drawing commands and scripts read from a file or stdin (2026-12-22)

Package `0.2.1`. Checked in clean cloud sandboxes against portable `7.1.2-37`, and again on 2026-12-31 against the pinned `7.1.2-39` (linux-x64, SHA-256 checked, no policy file but the archive's own): the same on both, except where said. ImageMagick reads far more than the call's words show:

- A word starting with `@` is a file holding more file names (`magick @list.txt out.pdf`), and `@-` reads them from stdin; `-draw @file`, `-fx @file` and `-annotate ... @file` read their text the same way. `magick @- info:` with an image's path on stdin read that image, and `-draw @-` with `image over 0,0 0,0 '<path>'` on stdin drew it in.
- `mvg:-` and `mvg:fd:0` read drawing commands from stdin (an `image over` primitive drew a host image on 7.1.2-37; 7.1.2-39 refuses it there, `not authorized by the security policy`, though not from `-draw @-`), `msl:-` reads an MSL script (`<read>` and `<write>` read and wrote host files), and `-script -`, `-script fd:0` or `-script <file>` run a script of options (`-read /x`, `-write /y`).

What Pill now refuses, for every caller, before ImageMagick starts:

- **Any standard input** (`runtime.deny_stdin`): the hub refuses a call that pipes any, and the node refuses it again. A call can pipe only text, so no image use is lost, and every stdin reader above is closed at once.
- **`-script`** (`runtime.blocked_flags`).
- **A word, or a value after `=`, starting with `@` or `fd:`** (`runtime.blocked_arg_prefixes: ["@", "fd:"]`). One behind a coder (`mvg:fd:0`, `label:@file`) is not matched by this rule: the first reads an empty stdin, and from another machine the strict policy refuses both. Geometry with a trailing `@` (`-resize 10000@`) and text holding one (`a@b`) still run; a file whose name starts with `@` is named `./@name`.

From another machine, the strict `policy.xml` above closes the `@`, `mvg:` and `msl:` readers a second way: it denies `@file` paths and the `MSL`, `MVG`, `MSVG` and `TEXT` coders. A drawing primitive written on the command line (`-draw "image over 0,0 40,40 '/x/y.png'"`) is refused there by the word check, which reads a host path behind a quote under `block_coder_paths` (see "What the policy does not close, and what does"). On the member's own machine both still run, as any other path does.

- Regression tests: `crates/plugin/tests/response_file_expansion.rs`; the stdin refusal in `pill-hub` (`a_cli_that_denies_stdin_takes_none_at_any_level`).
