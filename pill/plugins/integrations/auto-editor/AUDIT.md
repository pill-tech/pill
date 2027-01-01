# Auto-Editor — integration audit

Audit record for the built-in `dev.pill.auto-editor` manifest ([pill-plugin.json](pill-plugin.json)), 2026-12-18.

## Upstream

|  |  |
|---|---|
| Repository | https://github.com/WyattBlue/auto-editor |
| License (SPDX) | `GPL-2.0-or-later`: the release binaries Pill installs statically link libx264 and libx265 (`ae.nimble`), both GPL-2.0-or-later, so that is the license of the program that runs. Auto-Editor's own source is `Unlicense` (public domain dedication; repository `LICENSE`, and Homebrew's formula says the same). Pill only runs it as an external program. |
| Program | `auto-editor` (a single native binary, written in Nim, with FFmpeg's libraries and whisper.cpp built in) |
| Pinned version | `31.12.0` (release 2026-12-07) |
| Why this version | Latest Auto-Editor release. `auto-editor --version` prints `31.12.0`. |

## Provenance and checksums

Strategy `github_release`: each release asset is the program itself (no archive), downloaded over HTTPS and refused unless its SHA-256 matches.

| Platform | Artifact | SHA-256 |
|---|---|---|
| darwin_arm64 | [auto-editor-macos-arm64](https://github.com/WyattBlue/auto-editor/releases/download/31.12.0/auto-editor-macos-arm64) | `371bb3877fc4c72551f36c4e7f839d0575176d152ee54971cf9802af25f41ff6` |
| linux_x86_64 | [auto-editor-linux-x86_64](https://github.com/WyattBlue/auto-editor/releases/download/31.12.0/auto-editor-linux-x86_64) | `4f90c8ab7da20a536de45dd6b813d07465317a85bf751aeeb477da445b088ce8` |
| linux_arm64 | [auto-editor-linux-aarch64](https://github.com/WyattBlue/auto-editor/releases/download/31.12.0/auto-editor-linux-aarch64) | `98f5b8c6729786eb8d15ef3c6ddd079a4bc0d60f55360161ed010a567533f611` |
| windows_x86_64 | [auto-editor-windows-x86_64.exe](https://github.com/WyattBlue/auto-editor/releases/download/31.12.0/auto-editor-windows-x86_64.exe) | `f4f63ff26b92b4d725195d333478dfdc3d76ea82eec8ec888ff3902cef9bb174` |

- Every asset was downloaded in a clean cloud sandbox and its SHA-256 recomputed with `sha256sum`; each matches GitHub's own asset digest. `file` reports a Linux ELF, a Mach-O arm64 and a Windows PE32+ executable as expected. The Linux x86_64 binary was downloaded again in a second sandbox and matched.
- No Intel Mac build is published, so `darwin_x86_64` is not offered.

## Live run

On Linux x86_64 in a clean cloud sandbox, against a 10.8 s 320 x 240, 24 fps H.264/AAC test clip whose soundtrack is a 2 s tone, 3 s of silence and 5.8 s of synthesized speech:

- `auto-editor info clip.mp4 --json`: codec, 24 fps, 320 x 240, Rec. 709 color tags, 16 kHz mono AAC.
- `auto-editor levels tone_gap.wav`: per-frame loudness, `0.125` over the tone and `0.0` over the silence.
- `auto-editor clip.mp4 --edit audio:threshold=0.04 --no-open -o clip_cut.mp4`: exit 0; output 8.0 s (input 10.8 s), the silence cut.
- `--export premiere` wrote an `xmeml` version 5 sequence (Final Cut Pro 7 XML, 24 timebase); `--export final-cut-pro` wrote `fcpxml` 1.11 with a Rec. 709 format.
- `auto-editor whisper speech16.wav ggml-tiny.en.bin --split-words -f json`: word-level JSON cues (`Hello` 262 to 392 ms, `from` 392 to 682 ms, ... `line.` 5332 to 5792 ms) from its built-in whisper.cpp. The model is a file the caller passes; nothing is downloaded.

## License keys and free limits

Auto-Editor is public domain, and some features ask for a license key, checked offline against an ML-DSA-65 (v2) or Ed25519 (v1) signature in `src/license.nim`; no network call is made:

- Without a key, a render larger than 3200 x 1800 is scaled down to fit (with a warning); one with more than one source is held to 720 x 576 (`src/render/format.nim`).
- Exporting a timeline with more than one source and the `add` action need a key.

The key comes from `-k`/`--license-key`, a hidden alias `--licence-key` (`src/cli.nim`), or the `AE_PRIVATE_LK` variable (`@path` reads a license file); a flag wins over the variable (`src/license.nim`). Pill passes it only as an optional secret (`auth.secrets`, `required: false`) in `AE_PRIVATE_LK`, never in an argument, so all three flag spellings are blocked. `setup_note` and `safety_notes` say what the free limits are.

## Runtime

- argv: `auto-editor <caller arguments>`; no shell; `execution_locality: any_node`; `os_support`: macos, linux, windows.
- `tier_subcommands`: at `read_only`, only `info`, `levels`, `subdump` and `desc`, which read media and print.
- `env_overrides`: none needed; Pill's baseline applies.
- `blocked_subcommands`: none; `cache clean|clear` only removes its own analysis cache.

## Blocked flags and inputs

Auto-Editor's parser matches option names exactly (`isKnownOption` in `src/main.nim`), so no abbreviations need listing.

- `--yt-dlp-location PATH` (global): runs any program by that path (`execProcess` in `src/main.nim`).
- `--yt-dlp-extras CMD` (global): adds arbitrary options to that program's command line.
- `--open` (global): opens the output in the desktop's default app.
- `--license-key`, `--licence-key`, `-k` (global): see License keys. `-k` is a one-letter rule, so it also refuses the `-exk` shorthand of `--export-to-kdenlive`; the long form runs.
- `runtime.blocked_arg_prefixes`: `http://` and `https://` (a URL input runs `yt-dlp` from `PATH` to download it, an unpinned program outside this install) and `:mic` (records from the microphone).

## Coder paths from another machine (`runtime.block_coder_paths`)

auto-editor opens its inputs through FFmpeg's own libraries built into its binary (libavformat). In the pinned `31.12.0` no name reaches another of FFmpeg's protocols (next section), so this is a second layer, held for a later version or build: `concat:a.mp4|/etc/passwd`, `subfile,,start,0,end,100,:/etc/passwd`, `cache:/etc/passwd`, `crypto:/x`, `file:` and URLs. `blocked_arg_prefixes` refuses `http://` and `https://` at a word's start; the manifest now also sets `"block_coder_paths": true`, so a call from another machine or a sandbox is refused any single-colon protocol aimed at a host path, any `:` or quote before one, and any `scheme://` address anywhere in a word, on the hub before it is sent and on the node again.

Its own syntax still passes: `--edit audio:threshold=0.04`, `audio:0.03`, `(or audio:0.04 motion:0.06)`, `--margin 0.2s`, `0.2s,0.3sec` and timecodes (`00:00:05`). A run on the member's own machine is not held to it. The manifest declares no `triggers`.

### FFmpeg's own syntax is left off (`runtime.block_ffmpeg_paths`, 2027-01-01)

`block_coder_paths` alone does not read a `|` after `tee:`, so `-o 'tee:a.mp4|/x'` passes it. That names one file here, not two outputs, so the switch FFmpeg's own manifest sets beside it is left off:

- Every input and output is opened as `file:` and its name (`fileUrl` in `src/av.nim`, called by `openFormatCtx`, `openWrite` and `src/wavutil.nim`), which is the one protocol FFmpeg then reads.
- The build has no other: `--disable-protocols --enable-protocol=file`, and its list of muxers has no `tee`, `segment`, `hls` or `fifo`, its demuxers no `concat` or `hls` (`ae.nimble`). `pattern_type` is set to `none`, so a name is never a pattern.
- No argument is a filtergraph. The few filters it builds in read and write no file (no `movie`, `metadata`, `sendcmd` or `subtitles`).
- Run on the pinned Linux x86_64 binary: `-o` with `tee:a.wav|../out/b.wav`, the same with a full path, and `[f=wav]../out/b.wav` each ended in `Could not open output file` and made no file (`-o o.wav` beside them did), and `info` read `concat:x.wav|../secret.wav` and `tee:x.wav` as `Invalid`, with both sound files there.

The switch would cost text: a `:` and a blank before a path, or a `|` before one, is refused under it. Look again when the pin moves: a build with more protocols, or a name passed to FFmpeg without `file:`, needs the switch.

## Telemetry, self-updates and listeners

- No telemetry, analytics or update check in the source of this tag; the only process it starts is `yt-dlp`, refused above.
- No TLS-weakening variable is set anywhere in the manifest.
- No webhook or tunnel: no `triggers`, and `permissions.public_webhook` is absent.

## Network, sign-in and profiles

- `permissions.network`: none.
- `auth.flow: none`, with one optional secret (the license key).
- Profiles: `xdg_env`, `multi_profile: false`.

## Known gaps

- Without `--no-open`, a finished render is not opened (the default leaves it), but `safety_notes` still asks agents to pass `--no-open` so a later default change cannot open windows on the member's screen.
