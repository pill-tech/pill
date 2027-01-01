# Third-party licenses

What pill.dev carries, links and bundles, and under which licenses. pill.dev's own code is under
the MIT License (`LICENSE`). Attribution for the Zeron engine, libkrun, `pill-vm-net` and the guest
image is in `NOTICE`, and for the data the engine crates carry in `THIRD_PARTY_NOTICES.md`.

Last audited on 2026-12-07 against the lock files below; the counts and license summaries are that
audit's. `libheif-js` was added on 2026-12-15 and is described below; nothing else was re-audited
then. The license texts of libgit2, LibXDiff, LMDB and Inter were added to `THIRD_PARTY_NOTICES.md`
on 2026-12-21. `zstd`, with the Zstandard it bundles, was added to `pill-hub` and `pill-node` on
2027-01-01 and is described below; nothing else was re-audited then, and the counts do not hold its
crates. Re-check this page when a lock file gains a crate or package under a license not listed here.

## Lock files

| Lock file | What it builds | Third-party entries |
| --- | --- | --- |
| `Cargo.lock` | The engine crates under `crates/` | 612 crates |
| `pill/Cargo.lock` | Hub, record, gateway, sync, plugins, CLI | 307 crates |
| `pill/crates/node/Cargo.lock` | `pill-node` (links the engine) | 648 crates |
| `pill/crates/node/vm/krun/Cargo.lock` | `pill-vm-krun` | 12 crates |
| `pill/crates/pdf-wasm/Cargo.lock` | `pill-pdf-wasm`, the web client's PDF engine (WebAssembly) | 149 crates linked into the WebAssembly (188 for the native tests) (audited 2026-12-18, below) |
| `pill/desktop/Cargo.lock` | The desktop app (Tauri) | 444 crates |
| `pill/client/app/package-lock.json` | The web client | 136 packages, 65 shipped (2026-12-07), + `libheif-js` (2026-12-15), + `qr` (2026-12-27) |
| `pill/client/sync/package-lock.json` | The client's sync engine (tests only) | 4 packages, all dev-only |
| `pill/crates/node/vm/net/go.sum` | `pill-vm-net` | 18 Go modules linked, plus the standard library |

Every pill.dev crate declares `license = "MIT"`.

## Rust crates

Most crates are under MIT, Apache-2.0 or both. Others are under BSD-2-Clause, BSD-3-Clause, ISC,
Zlib, 0BSD, CC0-1.0, BSL-1.0 (`ryu`, `xxhash-rust`), Unicode-3.0 (the ICU4X crates), bzip2-1.0.6
(`libbz2-rs-sys`) and CDLA-Permissive-2.0 (`webpki-roots`, the Mozilla CA list). Every crate
declares a license.

The ones that need a note:

| Crate | Declared license | Reached through | Note |
| --- | --- | --- | --- |
| `libgit2-sys` 0.18.8+1.9.7 | MIT OR Apache-2.0 (the bindings) | `crates/engine` → `fff-search` 0.12.1 → `git2` 0.21 with `vendored-libgit2`, so in the engine workspace and every `pill-node` | Compiles the bundled **libgit2 1.9.7** into the binary. libgit2 is under **GPL-2.0-only with the libgit2 linking exception**, which lets it be linked into a program under any license, MIT included. Its `deps/xdiff` (**LibXDiff**) is always compiled in and is under **LGPL-2.1-or-later**. It also bundles PCRE2 (BSD-3-Clause), SHA1DC (MIT) and llhttp (MIT). The crate's own license field covers none of this, so license tools need a clarification for it. libgit2's whole `COPYING` (the GPL-2.0 text, the linking exception, the LGPL-2.1 text and the licenses of the rest) is in `THIRD_PARTY_NOTICES.md`. |
| `imbl` 7.1.0, `imbl-sized-chunks` 0.2.0 | MPL-2.0-or-later | `loro` → `zeron-doc` (engine, node) | Unmodified |
| `option-ext` 0.2.0 | MPL-2.0 | `dirs` → `fff-search` (engine, node); also the desktop app | Unmodified |
| `cssparser` 0.38.0, `cssparser-macros` 0.7.1, `selectors` 0.41.0, `dtoa-short` 0.3.5 | MPL-2.0 | `tauri-utils` (desktop app) | Unmodified |
| `r-efi` 5.3.0, 6.0.0 | MIT OR Apache-2.0 OR LGPL-2.1-or-later | `getrandom` | Used under MIT or Apache-2.0 |
| `ring` 0.17.14 | Apache-2.0 AND ISC | TLS | Carries ISC and OpenSSL-derived notices |
| `lmdb-master-sys` 0.2.6 | Apache-2.0 (the bindings) | `heed` (engine, node) | Bundles LMDB, under the OpenLDAP Public License 2.8. LMDB's `COPYRIGHT` and `LICENSE` are in `THIRD_PARTY_NOTICES.md` |
| `zstd-sys` 2.2.1+zstd.1.6.0 | BSD-3-Clause AND BSD-2-Clause | `zstd` 0.13.6 (`pill-hub`, `pill-node`) | Bundles **Zstandard 1.6.0**, offered under BSD-3-Clause or GPL-2.0-only and used under **BSD-3-Clause**. Its `LICENSE` is in `THIRD_PARTY_NOTICES.md` |

MPL-2.0 applies file by file. Distributing a binary that contains unmodified MPL-2.0 files is
compatible with pill.dev's MIT License, as long as recipients are told where to get those files'
source. That is crates.io, at the versions in the lock files.

No crate is under the GPL, the AGPL or the LGPL alone. The LGPL code linked in is LibXDiff,
inside libgit2.

### The PDF engine (`pill/crates/pdf-wasm`)

`pill-pdf-wasm` is a workspace of its own (excluded from `pill/Cargo.toml`), so Darkline's patched
crates never reach the hub's lock. It links Darkline's `reader-ops`, `reader-core` and `reader-3d`
at commit `735171a1166b1afcaf605198f13c81bdb2358478` (v1.7.9, `MIT OR Apache-2.0`, Copyright (c)
2026 Anomaly) and Darkline's patched `hayro-*`, `zune-jpeg`, `vello_common` and `vello_cpu`
(`[patch.crates-io]`, same commit). Built without Darkline's default features: no threads, no system
fonts, no SVG, no HTTP form submission, no JPEG encoder, and nothing of its desktop app, `rune` or the GPU
renderer. `pill/crates/pdf-wasm/scripts/license-check.sh` lists every crate it links, for the host
and for `wasm32-unknown-unknown`, and fails on any license that is the GPL, the AGPL, the LGPL or
the SSPL alone. The 2026-12-28 audit:

| Target | Crates | Result |
| --- | --- | --- |
| `wasm32-unknown-unknown` (what ships) | 147 | Every crate permissive; MIT, Apache-2.0 or both for nearly all |
| Host (native tests only) | 154 | Every crate permissive |

The ones that need a note:

| Crate | Declared license | Note |
| --- | --- | --- |
| `self_cell` 1.3.0 | Apache-2.0 OR GPL-2.0-only | Used under Apache-2.0 |
| `r-efi` 7.2.0 | MIT OR Apache-2.0 OR LGPL-2.1-or-later | Host only, never in the WebAssembly; used under MIT or Apache-2.0 |

The compiled-in data is in `THIRD_PARTY_NOTICES.md`: the standard PDF fonts from PDFium's Foxit set
and Adobe's CMaps, both BSD-3-Clause, with their license texts; and the two fonts a form field's
words are drawn in where its own font lacks them, Liberation Sans 2.1.5 and Vazirmatn 33.003, both
under the SIL Open Font License 1.1, whose texts are in `pill/crates/pdf-wasm/assets/`
(`LICENSE-Liberation.txt`, `LICENSE-Vazirmatn.txt`). Beside the WebAssembly, the client ships the
twenty faces stamps are drawn in: Liberation Sans, Serif and Mono 2.1.5, Carlito and Caladea (the
last two from google/fonts). All of these fonts are the upstream TTFs, unmodified but
zlib-compressed: section 3 of the license lets no modified version keep a Reserved Font Name
("Liberation", "Carlito"). `pill/crates/pdf-wasm/scripts/pack-assets.py` pins each by sha256, and
the build and CI fail on any other.

## npm packages

- **`pill/client/app`.** At the 2026-12-07 audit it shipped 65 packages in the built client, under
  MIT, ISC, BSD-3-Clause or Apache-2.0. Since then `libheif-js` (LGPL-3.0, below) and
  `qr` 0.7.2 (`MIT OR Apache-2.0`, used under MIT) were added. That
  audit did not name `mermaid`'s dependency `elkjs` (`EPL-2.0 OR GPL-3.0-or-later`), built into the
  Mermaid 12 bundle the client then shipped; Mermaid 13 has no third-party dependency, so `elkjs` and
  the EPL-2.0 text that went with it are gone.
  Nor did it name the Unicode-3.0 parts of two WebAssembly packages: the ICU4X crates in
  `@f-office/core`, and the CLDR locale data in `@ironcalc/wasm-xlsx`. That text ships as
  `licenses/LICENSE-Unicode-3.0.txt`, and IronCalc's own copy of the notice is in
  `THIRD_PARTY_NOTICES.md`.
  - The Apache-2.0 packages are `@pierre/diffs`, `@pierre/highlights`, `@pierre/patches`, `@pierre/theme`,
    `@pierre/theming`, `@pierre/trees`, `@pierre/words`, `@ui-sdk/core` and `@ui-sdk/solid`.
  - `@pierre/highlights`, `@pierre/patches`, `@pierre/theme`, `@pierre/trees` and `@pierre/words` include a
    `NOTICE.md`, and so does `@svta/cml-error-codes` (through Video.js). Apache-2.0 §4(d) asks that
    its contents travel with the built client: `THIRD_PARTY_NOTICES.md` has each in full, and
    `pill/client/app/test/licenses.test.mjs` fails when an installed Apache-2.0 package's is not there.
  - `lightningcss` (MPL-2.0) is a build tool only and is not shipped.
  - `libheif-js` 1.23.7 (**LGPL-3.0**; [catdad-experiments/libheif-js](https://github.com/catdad-experiments/libheif-js),
    tag `1.23.7`, commit `58e82602`; `https://registry.npmjs.org/libheif-js/-/libheif-js-1.23.7.tgz`),
    added 2026-12-15 and pinned exactly. It decodes a HEIC or HEIF photo in a browser that cannot
    draw one, where no machine made a JPEG preview, inside a worker of its own
    (`pill/client/app/src/files/heicDecode.ts`, `heic.worker.ts`, `heicCore.ts`).
    - What it is: an unmodified Emscripten build of [libheif](https://github.com/strukturag/libheif)
      1.23.7 with the [libde265](https://github.com/strukturag/libde265) 1.0.15 HEVC decoder, both
      LGPL-3.0. No AV1 decoder (such as dav1d) and no JPEG 2000 decoder (such as OpenJPEG) is
      built in.
    - Its Corresponding Source, at these exact commits:
      [catdad-experiments/libheif-emscripten](https://github.com/catdad-experiments/libheif-emscripten)
      release `v1.23.7` (commit `6feffc96`, its `libheif` submodule at `12a259a5`), which built the
      WebAssembly with `scripts/run-ci.sh` and `build-emscripten.sh` (`USE_WASM=1 USE_UNSAFE_EVAL=0
      USE_TYPESCRIPT=1`) on Emscripten 3.1.61; `strukturag/libheif` tag `v1.23.7` (`12a259a5`);
      `strukturag/libde265` tag `v1.0.15` (`17bb8d9f`); and `catdad-experiments/libheif-js` tag
      `1.23.7` (`58e82602`), which packages it.
    - How it ships: its self-contained module (`libheif-wasm/libheif-bundle.mjs`) is used
      unmodified, bundled by the client's build into a chunk of its own under the client's assets;
      the WebAssembly in it is byte-identical to the published package's. It is loaded by dynamic
      `import()` inside the decode worker, only when a photo needs decoding. Nothing else in the
      client is linked into it, and that chunk can be replaced with another build of the same
      interface.
    - What LGPL-3.0 asks, and how it is met: §4(a) and §4(b), the notice that the library is used
      under the LGPL and the GPL-3.0 and LGPL-3.0 texts beside it (`NOTICE`,
      `THIRD_PARTY_NOTICES.md`, `LICENSE-GPL-3.0.txt` and `LICENSE-LGPL-3.0.txt`, all in the built
      client's `licenses/`); and §4(d)(0), the
      Minimal Corresponding Source (the upstream sources above, at those commits) and the
      Corresponding Application Code (the client's own source, MIT, in this repository), from
      which the client can be rebuilt against a modified libheif.
- **Office, PDF and Deliverables engines in `pill/client/app`** (credited in `README.md`'s
  "Deliverables, Office & PDF"): `pdfjs-dist` 6.5.438 (Apache-2.0), `textglide` 0.1.1 (MIT), `@ironcalc/wasm-xlsx` 0.9.1
  (`MIT OR Apache-2.0`), `@f-office/core` 0.14.0 (MIT) with the OFL-1.1 Office page fonts,
  `@p10node/office-engine` 0.23.1 (MIT), the `@pierre/*` packages above (Apache-2.0), `three`
  0.187.0 (MIT), `@videojs/html` 10.9.0 (Apache-2.0) and `mermaid` 13.0.0 (MIT). The prebuilt
  `pill-pdf-wasm` files in `src/deliverables/pdf/wasm/` are the crate above (MIT, with the notices
  of what it links).
- **`pill/client/sync`.** It has 4 dev-only packages (MIT, Apache-2.0) and ships nothing.

## Go modules (`pill-vm-net`)

`pill-vm-net` links 18 Go modules plus the Go standard library, all under Apache-2.0,
BSD-3-Clause or MIT. They include gvisor-tap-vsock, gVisor, miekg/dns and golang.org/x. Its build
(`pill/crates/node/vm/net/build.sh`) writes `LICENSES-pill-vm-net.txt` with every module, version
and license text, and releases ship that file beside the binary.

## Vendored code, fonts and data

| What | Where | License |
| --- | --- | --- |
| three.js (Pill Pal avatars) | `pill/client/app/src/board/pillPal/vendor/` | MIT, `LICENSE` beside it |
| Instrument Sans, JetBrains Mono | `pill/client/app/public/fonts/` | SIL Open Font License 1.1, texts beside them |
| Inter 4.001 Regular and SemiBold (the hub's `render_image` pictures, embedded in `pill-hub`) | `pill/crates/hub/assets/fonts/` | SIL Open Font License 1.1, `OFL.txt` beside them and in `THIRD_PARTY_NOTICES.md` |
| Liberation Sans 2.1.5 and Vazirmatn 33.003 Regular, unmodified (form fields' words, embedded in `pill-pdf-wasm`) | `pill/crates/pdf-wasm/assets/` | SIL Open Font License 1.1, `LICENSE-Liberation.txt` and `LICENSE-Vazirmatn.txt` beside them |
| Liberation Sans, Serif and Mono 2.1.5, Carlito and Caladea, unmodified (the PDF editor's stamps) | `pill/crates/pdf-wasm/assets/stamp-fonts/`, copied to `pill/client/app/src/deliverables/pdf/wasm/fonts/` | SIL Open Font License 1.1, `LICENSE-Liberation.txt`, `LICENSE-Carlito.txt` and `LICENSE-Caladea.txt` beside them |
| `keepass` 0.18.9 (KeePassXC databases) | `pill/vendor/keepass/`, with one fix of ours (`PILL.md` there) | MIT, `LICENSE` beside it |
| pill.link relay crates | `pill/vendor/pill-link/` (at `1d2ac40`, without its MCP parts; see its `README.md`) | MIT, pill.dev's own |
| Most built-in integration icons (rescaled and recoloured from Simple Icons `16.41.0`); the rest, among them every icon Simple Icons licenses separately, are pill.dev's own | `pill/plugins/integrations/*/icon.svg` | CC0 1.0 Universal for the Simple Icons ones, MIT (pill.dev's own) for the rest; see `THIRD_PARTY_NOTICES.md` |
| Brand marks for a View's icon (rescaled from Simple Icons `16.41.0`); LinkedIn, Rust and Twilio are pill.dev's own, and OpenAI's is the app's own copy of its mark | `pill/client/app/brand-icons/*.svg` | CC0 1.0 Universal for the Simple Icons ones, MIT (pill.dev's own) for the rest; see `THIRD_PARTY_NOTICES.md` |
| Theme palettes and other engine data | `crates/` | See `THIRD_PARTY_NOTICES.md` |
| libkrun (modified) | built by `pill/crates/node/vm/krun/libkrun.sh` | Apache-2.0, shipped with `LICENSE-libkrun` and `NOTICE-libkrun` |
| Guest kernel, Debian packages and Node.js | the Isolated VM's image | Separate programs, never linked. Kernel GPL-2.0-only; source pointers published with each image |

## Binary releases

What ships with each release:

| Where | Licences and notices |
| --- | --- |
| Release tarballs | `LICENSE`; `LICENSES-pill-vm-net.txt`; `lib/LICENSE-libkrun` and `lib/NOTICE-libkrun` where libkrun ships; Cua Driver's in `cua/`; `WRITTEN_OFFER.txt`, the offer of source for the GPL and LGPL parts, in the Windows one |
| The macOS app (`Pill.app/Contents/Resources`) | `LICENSE`, `NOTICE`, `THIRD_PARTY_NOTICES.md`, `LICENSES-pill-vm-net.txt`, `LICENSE-libkrun`, `NOTICE-libkrun`, `LICENSE-cua-driver`, `THIRD_PARTY_NOTICES-cua-driver.md` |
| The Linux packages (`/usr/share/doc/pill`, in the .deb, .rpm and .AppImage) | The same files as the macOS app |
| The Windows installer (`notices\` beside `Pill.exe`; Redpill releases alone, never the public stable) | The same files as the macOS app, and `WRITTEN_OFFER.txt` |

Every client (the web app, the desktop app, and the iOS and Android apps, `play` and `foss`) also
carries `licenses/`, from `pill/client/app/public/licenses/`: `THIRD_PARTY_NOTICES.md`, `NOTICE`
(also as `NOTICE.txt`, since Capacitor serves no path without an extension), the license text of
every font and of the PDF engine's data files, and the Apache-2.0, GPL-3.0, LGPL-3.0 and
Unicode-3.0 texts. They are copies: change the original, then run `node pill/scripts/client-licenses.mjs`. Its `--check` runs in
CI and fails on a copy that is missing, empty, changed or of no known source.
Settings, General, About, Open Source Licenses lists every text in that folder and opens each in the
app, from its own files; a text added there is listed at the next build. A font's text is listed by where
the app uses the font (App, Office or PDF), which `pill/client/app/src/settings/licenses/catalog.ts` says.

The Android app's `play` build also carries, whole, the open-source notices inside Google's libraries
(`third_party_licenses.txt` in an `.aar`). The Google Play services ones are proprietary, and the Android SDK License (3.5 and
3.8) leaves the notices in them in force; so are Google Play's in-app review ones (`com.google.android.play`), under the Play Core SDK
Terms of Service; Firebase and what it brings in (`com.google.android.datatransport`) are Apache-2.0.
`GoogleNotices` in `pill/mobile/android/app/build.gradle.kts` looks in every library the build resolved, by no list of names,
and gathers each text once under every name that has it, into the app's own assets
(`play-licenses/THIRD_PARTY_NOTICES-google-play-services.txt`). The app reads that out to the page (`buildNotices`, from app
1.0.5), so Open Source Licenses lists it under Notices whether the screens are the app's own or an in-app UI update's. It is
in no other build and never in the repository: not `foss` (`pill/mobile/scripts/check-foss-apk.sh` refuses it), iOS, the
desktop app, the web app or a UI update's bundle. `pill/mobile/scripts/check-play-notices.sh` fails a `play` build without it.

The desktop app's files are listed in `pill/desktop/tauri.macos.conf.json` and
`pill/desktop/tauri.linux.conf.json`. `pill/e2e/test/desktop-licenses.test.mjs` checks that every
file they name is in the repository or staged by the release workflow. `LICENSES-pill-vm-net.txt`
reaches the desktop app through `lib/`, where `pill/scripts/build-release.sh` copies it beside
libkrun's. `THIRD_PARTY_NOTICES.md` holds the full license texts of the C code compiled into the
engine, `pill-hub` and `pill-node` (libgit2 with LibXDiff, LMDB and Zstandard) and of the Inter font in `pill-hub`.

Still to do:

1. A generated third-party license file per binary (`pill-hub`, `pill-node`, `pill-gateway`,
   `pill`, the desktop app), listing every Rust crate it links with its license text (for example
   `cargo about generate`), with clarifications for `libgit2-sys` and `lmdb-master-sys`, whose
   license fields don't name the C code they bundle.
2. The license texts of the web client's other npm packages (MIT, ISC and BSD-3-Clause ones not in
   `THIRD_PARTY_NOTICES.md`), and of the Rust crates in the WebAssembly it bundles (IronCalc's are in its
   package's `THIRD-PARTY-NOTICES.md`), among its bundled licenses.
3. `cargo deny check licenses` in CI, so a crate under an unlisted license fails the build.
