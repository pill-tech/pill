# FFmpeg — integration audit

Audit record for the built-in `dev.pill.ffmpeg` manifest ([pill-plugin.json](pill-plugin.json)), 2026-12-13.

## Upstream

|  |  |
|---|---|
| Repository | https://github.com/FFmpeg/FFmpeg |
| License (SPDX) | `GPL-3.0-or-later` — the Homebrew build Pill installs is configured with `--enable-gpl --enable-version3` (x264, x265) and the formula declares `GPL-3.0-or-later`, so that is the license of the program that runs. Upstream FFmpeg's own core is LGPL-2.1-or-later. Pill only runs it as an external program. |
| Program | `ffmpeg` |
| Pinned version | `9.1` |
| Why this version | Latest stable FFmpeg release (tag `n9.1`) and the version Homebrew's `ffmpeg` formula ships today. |

## Provenance and checksums

Strategy `brew_fallback`: FFmpeg publishes source code only (no official binaries on GitHub or ffmpeg.org), so there is no upstream binary to pin by checksum. Homebrew's `ffmpeg` formula (version 9.1, revision 0) is the fallback the guide allows where nothing else ships the tool. Platforms: Apple silicon Macs get a bottle; Linux nodes need Homebrew (Linuxbrew) installed, and get the x86_64 or arm64 Linux bottle; Intel Macs have no bottle, so Homebrew builds from source there.

| Artifact | SHA-256 |
|---|---|
| ffmpeg-9.1.tar.xz (upstream source, ffmpeg.org) | `1a4d394ae63d190a526cd052eb4415c156b5c5e2df37efab41a7de0b8fde2433` |
| bottle arm64_golden_gate | `5262c83b123fd0651fd8912f11e1105c9504f73ae26552f77e7de79fdb7c0884` |
| bottle arm64_tahoe | `a4b1830a5c173d21b3185d885fffdf337857d3eea621d165f3a7e742f8bb6eab` |
| bottle arm64_sequoia | `2dfce42f6d657f67f4375e9d3c53acd1f05081728a656956d35557d5e68b2059` |
| bottle x86_64_linux | `e447f7eab5637b868f10391a0de1d06b84deab26501d2c436b3940442d6b993c` |
| bottle arm64_linux | `eba2638248d8a508d1d583c97e854da272220f0463ede6f3f07bb26384247985` |

- Source tarball and bottle sums are from Homebrew's formula API (`formulae.brew.sh/api/formula/ffmpeg.json`), read in two separate clean cloud sandboxes; the source tarball was downloaded again and its sum recomputed in a third (match).
- Pill refuses the install unless the `ffmpeg` that runs is in a Homebrew keg (`<prefix>/Cellar/ffmpeg/<version>`) at the pinned version or a later release: homebrew-core installs its formula's current release, so the pin is the oldest taken. There is no Pill-side checksum pin for brew; the bottle sums are recorded here for comparison.

## Runtime

- argv: `ffmpeg -hide_banner -nostdin <caller arguments>` — no shell, `execution_locality: any_node`, `os_support`: macos, linux.
- Fixed `runtime.args`: `-hide_banner` drops the build banner from every run; `-nostdin` stops ffmpeg waiting on the terminal (it would otherwise read keystrokes such as `q`).
- `env_overrides` (on top of Pill's baseline `DO_NOT_TRACK=1`, `NO_UPDATE_NOTIFIER=1`, `OTEL_SDK_DISABLED=1`, `DISABLE_TELEMETRY=1`):
  - `AV_LOG_FORCE_NOCOLOR=1`: plain log output with no colour codes in captured stderr.
- `blocked_subcommands`: none. ffmpeg has no subcommands and no self-update or update check.

## Protocol paths from another machine (`runtime.block_coder_paths`)

FFmpeg opens a protocol named before a single `:` as well as after `://`: `file:/etc/passwd`, `cache:/etc/passwd`, `async:/etc/passwd`, `crypto:/etc/passwd`, `concat:a.ts|/etc/passwd` (every `|` item), `subfile,,start,0,end,100,:/etc/passwd` (and its option lists with other separators), nested `cache:crypto:/x`, the same with `//` paths (`cache://etc/passwd`), and a filter's quoted or escaped path (`movie=filename='/etc/passwd'`, `movie=cache\:/etc/passwd`). A call from another machine or a sandbox is already refused any word naming a host path (`/x`, `../x`, `~/x`, `$HOME/x`, `C:\x`); the manifest also sets `"block_coder_paths": true`, so such a call is refused any single-colon scheme or coder aimed at one, and with it any `scheme://` address (the manifest names no network host, so a URL input never worked from there), on the hub before it is sent and on the node again. Stream specifiers (`-c:v`, `-c:a:0`, `-map 0:v:0`), timestamps (`00:00:05`) and `concat:a.ts|b.ts` pass. A run on the member's own machine is not held to it.

A filtergraph takes quotes and backslashes out of a value before it opens it, twice over, so the check reads past them (2026-12-31, each opened a file above the run's folder on 9.1 built from the pinned source): a `..` they split (`amovie=.\./x`, `.\\./x`, `.''./x`, `'.'./x`, `'..'/x`, `sub/.\./.\./x`), and a `concat` they split before a list naming a host path (`amovie=concat\\:a.wav|/etc/passwd`, `conc'at'\\:a.wav|/etc/passwd`, `conc\'at:a.wav|/etc/passwd\'`). `-i` takes out neither, so `-i .\./x` names a file of that name and is refused all the same. The parent folder itself is refused where a value or a path's last part is `..`, quoted or not, up to the end of the word or to the `:`, `,`, `;` or `[` that ends the value, any blanks and quoting before that end passed over (`fontsdir='..'`, `./'..'`, `fontsdir=..,null`, `'..'[v]`, `.. '`).

What this costs, each refused although it names no folder: the caption `drawtext=text='..'`, and text with escaped dots before a slash, a backslash or the end of a value (`drawtext=text='Loading\.\.\.'`, a pattern such as `s/\.\./-/`). Unescaped, `Loading...` passes; `textfile=` takes any text.

## Paths only FFmpeg reads, from another machine (`runtime.block_ffmpeg_paths`)

Package `0.2.3`, 2027-01-01. The other programs under `block_coder_paths` read `note: /x` as plain text; FFmpeg does not. `"block_ffmpeg_paths": true` is set here alone and adds FFmpeg's own argument syntax to the check, on the hub and again on the node. Each of these got past the check and wrote or opened a file above the run's folder on 9.1, built from the pinned source (the `strftime` row on Homebrew's 9.1 on macOS):

| What FFmpeg does | Reached a host path | Now refused |
|---|---|---|
| Drops the blanks after a `:` | `metadata=print:k:hello:same_str:1: ../x`, `signature=off:1: ../x`, `curves=` by its seventh option | a host path after a `:`, blanks and quoting passed over |
| Starts a `tee` output's next file at a `\|`, and its name after a `]` | `-f tee "a.wav\|/x"`, `"[f=wav]../x"`, `"[f=tee] [f=wav]../x"`, `tee:a.wav\|/x`, `-fifo_format tee` | a host path after either, and the `tee` format and protocol themselves |
| Matches an image name as a pattern | `-pattern_type glob -i '.?/x.bmp'`, `'.[.]/x.bmp'`, `'.{.,a}/x.bmp'`, `'{/x.bmp,a}'`, and `movie=.?/x.bmp:image2:-1:0:v:1:0:0:pattern_type\\=glob` | the option `pattern_type`, named or by place |
| Takes another filter's option from a command | `sendcmd=c='0 curves plot ../x',curves=...` (`arnndn`'s `model` and `lut1d`'s `file` are set the same way) | a host path after any blank in a word naming `sendcmd` or `asendcmd` |
| Reads `sendcmd`'s commands from a file (package `0.2.4`) | `sendcmd=f=c.txt,curves=...` with the line `0 curves plot ../plot.gp;` in `c.txt`, which a call may write first; `filename=`, another option before it (`threads=1:f=`), an instance name (`sendcmd@x=f=`) and split by quoting too | a `sendcmd` or `asendcmd` whose first option has a name other than `c` or `commands`, or that has an instance name |
| Writes an HLS variant's name for `%v` | `-hls_segment_filename '.%v/s%d.ts'` with the name `.`, `'%v/s%d.ts'` with `v:0,name:.. v:1,name:b` | a folder of dots and `%v` alone, and a `..` before a blank |
| Takes any text but a comma, a space or a tab as that name | `v:0,name:./x` with `'.%v_%d.ts'` (`../x_0.ts`), `name:./pl` with the playlist `'.%v.m3u8'`, `name:./` with `'.%v.%vother/s%d.ts'` (`../../other/s0.ts`, its folder made), `name:./.` with `'%v%v_%d.ts'` | a variant's name that holds a `/` or is dots alone |
| Takes an empty name too, or one that holds a `:` | `v:0,a:0,name:` with `'%v/<full path>/s_%d.ts'` (`/<full path>/s_0.ts`, over a file already there, with no `-y`) or the playlist `'%v/<full path>/p.m3u8'`; `name:e:` with `'fil%v/<full path>/s_%d.ts'` (`file:/…`), `name:le:` with `'fi%v/…'`, `name:md5:` with `'%v/…'` | a variant's name that is empty or holds a `:`, and one that holds a `\`, which FFmpeg keeps and Windows reads as a separator (not run: the package is for macOS and Linux) |
| Passes an output's name through the system's `strftime` (`-strftime 1`, for images, `segment` and HLS) | on macOS, which writes a conversion it does not know as its bare character: `'%/<full path>/x_%S.bmp'`, `'.%./x_%S.bmp'`, `'.%E./x_%S.bmp'` | the option `strftime` (and `strftime_mkdir`) |

- The image reader's default `pattern_type` is `sequence` on 9.1, which reads `%d` alone: `.?/x.bmp`, `.%?/x.bmp` and `{/x.bmp,a}` opened nothing without the option, so a glob is asked for by name or not at all.
- With empty names, names of dots and names with a `/` or a `:` refused, and folders of dots and `%v` alone, no name and template make a `..`, a full path or a scheme between them. Names that pass stayed in the run's folder on 9.1 (`low`, `..x`, `a.`, `%v`, `.%d`), `sname:`, which names no file, among them.
- Only the first option of a `sendcmd` is read: FFmpeg takes commands or a file, never both, and a first option with no name is the commands. So `highpass=f=200` beside `sendcmd=c='...'` passes, and the forms that mix the two (`sendcmd=c=...:f=c.txt`, `sendcmd=:f=c.txt`) pass the check and fail in FFmpeg (run on 9.1, nothing written).
- A filter's option named with a `/` takes its value from a file (`movie=/filename=p.txt`, `metadata=mode=print:/file=p.txt`, `sendcmd=/c=c.txt`), as `-/option` does for a flag. No rule was added: a `/` after an `=`, a `:` or a quote is a host path to `block_coder_paths` already (to `block_ffmpeg_paths` where a blank follows the `:`), so a call from elsewhere was refused each, and tests now hold that. On the member's own machine the forms run, as `textfile=` does. On 9.1 all three worked in `-vf` and `-filter_complex` (the last two wrote above the run's folder), and `-f lavfi -i movie=/filename=p.txt` did not.
- On Linux, glibc's `strftime` keeps those conversions as written, and the two such names tried there opened nothing. The option is refused for both systems, as the hub's check is one rule.
- `~` is not refused after a blank, a `|` or a `]`: FFmpeg never expands it (`~/x.ts` is a file in a folder named `~`). Right after a `:` or at a word's start it still is, as for every program.
- A call on the member's own machine is not held to any of it: it may name every path already, so `-pattern_type glob -i '*.jpg'`, `-f tee` and `-strftime 1` run there.
- **What this costs a call from elsewhere:** `sendcmd` and `asendcmd` command files and instance names (write the commands in the word: `sendcmd=c='...'`), `tee` and glob inputs altogether (write each output as its own, and number the images or list them in a `concat` list), file names stamped with the time (`-strftime 1`; put the time in the name itself), HLS variant names that are empty or hold a `/`, a `:` or a `\`, and text that holds a path after a `:`, a `|` or a `]` (`title=Live: /x`), a word `tee:` or `strftime`, or a `name:` after a blank or a comma where a variant's name would be refused (`title=Hits, name:AC/DC`, `title=Hits, name: AC`). Frame folders such as `%5d/x.png` pass: `%5d` is also an encoded `]`, which FFmpeg does not decode in a file's name. `title=AC / DC`, `title=Tee`, `title=Name:`, `title=Approx: ~5 min`, `pan=stereo|c0=c0|c1=c1` and `[0:v][1:v]overlay=10:10` pass.

**What the OS sandbox alone did with these forms** (measured 2027-01-01 with `block_ffmpeg_paths` off, for a call from another machine, FFmpeg 9.1). The switch is the first layer and this is the second:

| Form | Linux, Landlock (kernel 7.0, through the node's own runner) | macOS 27.0.1, Seatbelt (Homebrew `9.1_1`, the node's profile for the same run, without its `mach-lookup` lines) |
|---|---|---|
| Writes: `tee` (`/x`, `../x`), blank after `:`, `sendcmd`, HLS `%v` | refused by the kernel | refused by the kernel |
| Glob into the run folder's parent (`.?/x`, and through `movie=`) | refused | refused |
| Glob of a full path in Pill's data or a temporary folder | refused | refused by the same profile lines (read from them, not run) |
| Glob of a full path anywhere else (`{/x,y}`) | `/etc` and the folders programs load libraries from can be read | **read**: anything outside the home folder, `/Volumes`, temporary folders, Keychains and Pill's data, such as `/Users/Shared` |

So no write got out on either system, and the one gap the sandbox leaves is reading, widest on macOS: `block_ffmpeg_paths` is what closes the glob there.

## Telemetry, self-updates and listeners

- FFmpeg has no telemetry and no update check.
- **Listeners are not closed by this manifest.** `listen` is a protocol option on http, rtmp, rtsp, sctp, tcp and unix, for inputs as well as outputs. It can be given as a flag (`-listen 1`) or inside a URL (`tcp://0.0.0.0:9000?listen=1`). `runtime.blocked_flags` now refuses the flag forms (`-listen`, and `-rtmp_listen`, which sets the same field), but listeners opened without those flags are still not caught: a URL's `?listen=1`, RTSP `-rtsp_flags listen`, SRT `-mode listener`, RTMP `-timeout N` and UDP/RTP inputs. `safety_notes` tells agents never to use it; fixed args cannot close it: `-protocol_whitelist file,pipe` there holds the first input alone (checked on 9.1).
- FFmpeg 9.1 verifies TLS certificates by default, and the bottle has no libzmq (both checked during this audit).
- Scope: the pinned upstream source tarball was checksum-verified in the sandbox; the Homebrew build was not run there. The telemetry findings rest on the upstream source and documentation for this release.
- No TLS-weakening variable (`NODE_TLS_REJECT_UNAUTHORIZED`, `PYTHONHTTPSVERIFY`, `*_INSECURE`, `*_CA_BUNDLE`, proxies) is set anywhere in the manifest.
- No webhook or tunnel is declared: the manifest has no `triggers`, and `permissions.public_webhook` is absent. Listener subcommands are blocked where the tool has them (see Runtime).

## Network, sign-in and profiles

- `permissions.network`: none. Local files only by intent. ffmpeg reads `http(s)://`, `rtmp://` and other URL inputs and outputs if an agent passes one; no host is granted for that.
- `auth.flow: none`. Nothing to sign in to.
- Profiles: `xdg_env`, `multi_profile: false`. One profile; FFmpeg keeps no config.

## Validation

Run in a clean cloud sandbox on a `git archive` of the commit that carries this file:
- JSON Schema (python-jsonschema 4.23.0, Draft 2020-12): 0 errors against the branch's manifest schema and against the updated schema at `288b34b56`.
- `IntegrationManifest::from_json` + `check(None, allow_built_in = true)` (`pill-plugin` crate): pass.
- Runner `check_blocked_subcommands`: no blocked entries; a normal call runs.

## Known gaps and follow-ups

- `brew_fallback` has no Pill-side checksum. Pill checks that the keg `ffmpeg` runs from is `9.1` or later (a rebuilt bottle, revision `9.1_1`, counts as `9.1`), so the check holds the version to a floor, not the bytes. The bottle sums above are recorded for comparison. If a pinned static build from an audited source is approved later, switch to `github_release`.
- `listen` (see Telemetry) stays open: FFmpeg has no allowlist that one fixed argument sets for every input, output and filter.

## Blocked flags (`runtime.blocked_flags`)

The runner refuses these flags when a caller passes them, before anything starts: a one-letter flag inside any short-flag cluster (case-sensitive), a longer flag by its exact name before `=` in any ASCII case, and a scoped flag wherever its subcommand runs, also behind leading flags and after `--`. Pinned `runtime.args` and the runner's profile flag are never refused. A CLI's own aliases, abbreviated long flags, camelCase spellings and `@file` response files are matched only where they are listed here by name. `test_args`, `login_args` and triggers pass (`crates/plugin/tests/builtin_blocked_flags.rs`).

- `-listen` (global)
- `-rtmp_listen` (global)
- `-filter_script` (global)
- `-filter_complex_script` (global)
- `-safe` (global)
- `-graph_file` (global)
- `-allowed_extensions` (global)
- `-allowed_segment_extensions` (global)
- `-extension_picky` (global)
- `-fpre` (global)
- `-enable_drefs` (global)
- `-use_absolute_path` (global)

`-rtmp_listen` sets the same field as `-listen` (`libavformat/rtmpproto.c`), so both are blocked. Residual, not flags this list can name: a URL's `?listen=1`, RTSP `-rtsp_flags listen` (`rtsp.c`), SRT `-mode listener` (`libsrt.c`), RTMP `-timeout N`, which implies listen (`rtmpproto.c`), and UDP/RTP inputs, which bind by design. `safety_notes` still covers listeners. `-filter_script`, `-filter_complex_script`, `-safe`, `-graph_file` and `-fpre` are blocked for what they read from a file, stdin or a `data:` URI, the two `extensions` flags and `-extension_picky` for what they let a local playlist open, and the last two for what they let a local MOV open (see "Option values, graphs and inputs read from a file, stdin or a `data:` URI" below).

## Levels (`runtime.capability_tiers`)

Standard alone. FFmpeg names its outputs positionally (every non-option word after the inputs is a file it writes), and filters write too (`metadata=mode=print:file=`, `psnr=stats_file=`, `signature=filename=`), as do `-report`, `-vstats_file`, `-passlogfile`, `-sdp_file` and `-dump_attachment`. No flag block makes a call write-free, so there is no Read-only level; read media facts with the MediaInfo built-in instead.

## Working folder (`runtime.run_folder`: `thread`)

A call on the thread's own machine starts in the thread's folder, so relative names in the examples work and what the tool writes is kept. It is not confined there, as before: it could always be given any full path. What is new is what it finds where it starts. Traced on 2026-12-26 (`strace -f -e trace=%file`, Linux x86_64, in a folder of its own): `ffmpeg -i in.mp4 -c:v libx264 -c:a aac out.mp4` opened `in.mp4` and `out.mp4`, nothing else there.

## Option values, graphs and inputs read from a file, stdin or a `data:` URI (2026-12-22)

Package `0.2.1`. The words a call passes are checked before FFmpeg starts, but FFmpeg can read more of a call from elsewhere, where no check sees it. Checked on a static FFmpeg 7.0.2 and on the pinned release line (9.1) in clean cloud sandboxes:

- **Any standard input** is refused (`runtime.deny_stdin`): on the hub and again on the node. A call can pipe only text, which FFmpeg reads only as a list, a playlist or a graph, never as media, so nothing is lost; `-nostdin` already stops it reading keys.
- **`-/option file`** (FFmpeg 7.0 and newer) reads the option's value from a file, `pipe:0` being stdin; `-/filter_complex pipe:0` with `amovie=/etc/hostname` on stdin made FFmpeg open that file. Every word holding `-/` is refused (`runtime.blocked_arg_substrings`; a value prefix may not start with `-`). The value goes on the command line instead (`-af volume=2`).
- **`-graph_file`** (the lavfi input device) reads a filtergraph from a file, from stdin, or from a `data:` URI, whose base64 hides any path from the call's words: `-graph_file pipe:0` with `amovie=/x` on stdin copied a host file out on 9.1. Blocked as a flag, and any word holding `graph_file` is refused, so the `movie` filter's nested `format_opts=graph_file=` form is caught too.
- **`-filter_script` and `-filter_complex_script`** read a filtergraph from a file the same way on older builds (`-filter_complex_script pipe:0` ran on 7.0.2). The pinned 9.1 no longer lists them (`-h full`); they stay blocked for builds that still take them.
- **`-safe 0`** lets the concat demuxer's list name absolute and `..` paths; without it a list naming an absolute path failed with `Operation not permitted`. `-safe` is blocked.
- **`data:` inputs** carry their content in the URI: an HLS playlist given as `-i "data:application/vnd.apple.mpegurl;base64,..."` whose segment is `file:/x` read that host file on 9.1, from the call's words alone. Every `data:` URI is refused, whatever its media type and options (`runtime.blocked_unquoted_names`): a word holding `data:` where no letter stands before it, its quotes and backslashes passed over, in exact case (FFmpeg's scheme match is). So `-metadata:s:a:0` and `-metadata "title=Data: Q3"` run, and lower-case text such as `title=raw data: Q3` is refused: write `Data:`.
  - Matching `;base64,` alone is not enough. FFmpeg's `data_open` (`libavformat/data_uri.c`) compares each option to `base64` over the option's own length, so `;b,`, an empty `;;,` and `;base64;x,` decode base64 too. All three decoded on 9.1, built from the pinned source (2026-12-31); `data:;b,` did not (`Invalid content-type`), and is refused all the same.
  - A filtergraph takes out its own quoting before it opens a name: `amovie=d\ata\:...` and `amovie=da''ta\:...` opened the same URI on 9.1.
  - The older rules stay beside it: `;base64,`, `data:,`, `data\:`, `'data:` and `"data:`. They match in any ASCII case, so a filter text with an escaped colon right after the word (`drawtext=text='Data\: 5'`) is still refused, as before: put the text in a file and use `textfile=`.
- **`format_opts`** (the `movie` and `amovie` filters) hands options to the file they open, so `amovie=<list>:format_name=concat:format_opts=safe=0` turned off the check `-safe` is blocked for. Refused by the same rule, quoted or not (`form\at_opts` worked on 9.1), as is a quoted `graph_file`. The cost: the `fifo` muxer's `-format_opts` is refused too.
- **`format_opts` by place** (package `0.2.2`, 2026-12-31). The `movie` filters also take their options unnamed, in order, and `format_opts` is the ninth: `amovie=<list>:concat:-1:0:a:1:0:0:safe\\=0` turned the same check off on 9.1 with the word nowhere in it. So `safe=` is refused too, its quotes, its backslashes and any blanks before the `=` passed over (`safe \\= 0` worked on 9.1). The cost: lower-case text holding `safe=` is refused. Residual: any other option of the opened file can still be passed by place. `graph_file` is refused by name, `data:` by its own rule and, from elsewhere, `pattern_type` by `block_ffmpeg_paths`; `listen` is open, as said under Telemetry.
- **What a playlist may open** (package `0.2.3`, 2027-01-01). The HLS reader opens only known media extensions. `allowed_extensions=ALL`, `allowed_segment_extensions=ALL` and `extension_picky=0` turn that off: with all three, a local playlist opened a host file named `.dat` on 9.1, refused without them. Each is refused as a flag and as a name, by place too, on the member's own machine as well, since the playlist may be someone else's. The cost: a playlist whose segments have unusual extensions does not play through Pill, and DASH's option of the same name is refused.
- **`-fpre file`** (package `0.2.4`, 2027-01-01) reads options from a file, any of them (`opt_preset`, `fftools/ffmpeg_opt.c`): the line `vf=metadata=add:k:v,metadata=print:file=../w.txt` wrote above the run's folder on 9.1. Blocked as a flag, on the member's own machine as well, as `-filter_script` is: write the options in the call.
  - `-vpre`, `-apre`, `-spre` and `-pre` stay. They take a name, not a path, and look for it in `$FFMPEG_DATADIR` (`$AVCONV_DATADIR`), the home folder's `.ffmpeg` (`.avconv`) and the build's own data folder alone. Pill sets neither variable, and `HOME` is never the folder a call from elsewhere works in:
    - On Linux it is the profile's own folder for a run on the member's own machine, and an empty one made for that run alone for a call from elsewhere (`ffmpeg` is in the node's `KEPT_APART`), so such a call cannot leave a preset where a later run finds it. The member's own `~/.ffmpeg` is not read there.
    - On macOS it stays the member's own, so blocking these flags would take their saved presets away.
    - A name that climbs out of those folders (`../x`) is refused a call from elsewhere, so none reaches a file in its run folder by them: none of the four found a preset there on 9.1.
- **The files a MOV names** (package `0.2.4`, 2027-01-01). A MOV may keep a track in another file. FFmpeg skips such a track unless `enable_drefs` is on, and opens one named by its full path only with `use_absolute_path` as well (`libavformat/mov.c`): with both, a local MOV played a host file's sound on 9.1, as flags and by place (`amovie=ref.mov:mov:-1:0:a:1:0:0:enable_drefs\\=1\\:use_absolute_path\\=1`); with one or neither, nothing was opened. Each is refused as a flag and as a name, on the member's own machine as well, since the movie may be someone else's. The cost: a reference movie's external tracks do not play through Pill, and text holding either word is refused.
- **`concatf:`** (package `0.2.2`, 2026-12-31) opens every line of a list file as an address, with no `safe` check at all: `-i concatf:abs.txt` and `amovie=concatf\\:abs.txt` opened the host file the list named on 9.1. Refused by the same rule, split by quoting or not (`conc\'atf:abs.txt\'`). `concat:a.ts|b.ts`, whose items stand in the call's own words, still runs.
- **Paths inside a file are held by the sandbox alone.** A local `.m3u8` playlist naming an absolute path opened it on 9.1. No rule on a call's words can see that, so for a call from another machine the boundary is the OS sandbox the run is held in.
- **A protocol allowlist does not replace these rules.** `-protocol_whitelist file,pipe` in `runtime.args` is an input option: on 9.1 it held the first input alone, and a second `-i data:...` and an `amovie=` source were still opened.
- HLS read from stdin was never a way in, since FFmpeg's pipe input only lets a playlist open `crypto` and `data` segments (`Error when loading first segment`), and no call can pipe one now.
- Regression tests: `crates/plugin/tests/response_file_expansion.rs`; the stdin refusal in `pill-hub` (`a_cli_that_denies_stdin_takes_none_at_any_level`).
