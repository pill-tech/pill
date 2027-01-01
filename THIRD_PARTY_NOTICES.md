# Third-party notices

pill.dev's own source code is licensed under the terms in `LICENSE`. The engine
crates under `crates/` are derived from [Zeron](https://github.com/zeronsh/zeron)
(MIT). The notices below cover third-party code and data those crates carry.
Rust dependencies, with their exact versions and sources, are pinned in
`Cargo.lock` and `pill/crates/node/Cargo.lock`; each keeps its own license.

The web, desktop, iOS and Android apps carry this file, `NOTICE` and the license
texts named below in their `licenses/` folder (`/licenses/` in the web app),
copied from `pill/client/app/public/licenses/`. The full text of the Apache
License 2.0 is there as `LICENSE-Apache-2.0.txt`. Not every npm, Rust or Android
library has its license text there: `pill/docs/licenses.md` and the lock files are
the inventory of those.

## Bundled theme palette adaptations

The engine's theme crate (`crates/theme`, from Zeron) includes manually curated
palette adaptations derived from the projects below. The source repository and exact audited revision are also embedded in
each resolved theme variant. These projects are not affiliated with or endorsed
by Zeron or pill.dev. Their names identify the corresponding palette adaptations.

| Theme project | Audited revision | License and upstream notice |
| --- | --- | --- |
| Visual Studio Code Dark+/Light+ | `e33d147d4c0fa65ce17cb73ec9d798f064b4bf1f` | [MIT](https://github.com/microsoft/vscode/blob/e33d147d4c0fa65ce17cb73ec9d798f064b4bf1f/LICENSE.txt) |
| Catppuccin for VS Code | `befc9e6fc41980f4241408f7049755d47c06ff45` | [MIT](https://github.com/catppuccin/vscode/blob/befc9e6fc41980f4241408f7049755d47c06ff45/LICENSE) |
| Tokyo Night VS Code Theme | `7c0f11eaef322f293621ca7befe462214b7ea468` | [MIT](https://github.com/tokyo-night/tokyo-night-vscode-theme/blob/7c0f11eaef322f293621ca7befe462214b7ea468/LICENSE.txt) |
| Dracula for Visual Studio Code | `1b9ecf4d7e0c8cc2e2e890a7a41ad1db5fff1e6c` | [MIT](https://github.com/dracula/visual-studio-code/blob/1b9ecf4d7e0c8cc2e2e890a7a41ad1db5fff1e6c/LICENSE) |
| GitHub VS Code Theme | `cd78e5e4e7bcf132a6f428ae0f32264bb1b729cf` | [MIT](https://github.com/primer/github-vscode-theme/blob/cd78e5e4e7bcf132a6f428ae0f32264bb1b729cf/LICENSE) |
| Ayu for VS Code | `444ef92911cb75c3933c8003e3a7c79b6b6c914f` | [MIT](https://github.com/ayu-theme/vscode-ayu/blob/444ef92911cb75c3933c8003e3a7c79b6b6c914f/LICENSE) |
| Gruvbox Theme | `ca3b8ad203e84a884ca33fb84b5795cf43032709` | [MIT](https://github.com/jdinhify/vscode-theme-gruvbox/blob/ca3b8ad203e84a884ca33fb84b5795cf43032709/LICENSE) |
| Rosé Pine for VS Code | `d8f5ebe8e096fa833e997c07eb7685ee1677a4ba` | [MIT](https://github.com/rose-pine/vscode/blob/d8f5ebe8e096fa833e997c07eb7685ee1677a4ba/LICENSE) |
| Nord Visual Studio Code | `8ead09822c02d0d49d0f764104505e5a34d3689f` | [MIT](https://github.com/nordtheme/visual-studio-code/blob/8ead09822c02d0d49d0f764104505e5a34d3689f/license) |
| One Dark Pro | `e6ccf638d5b69aa38cd1005edb0ee7ba7ef6fedc` | [MIT](https://github.com/Binaryify/OneDark-Pro/blob/e6ccf638d5b69aa38cd1005edb0ee7ba7ef6fedc/LICENSE.txt) |
| Atom One Dark Theme | `a8be970644982221f9b61fb1c4b3da74b4beab79` | [MIT](https://github.com/akamud/vscode-theme-onedark/blob/a8be970644982221f9b61fb1c4b3da74b4beab79/LICENSE) |
| Night Owl | `cc291eba7976b20d7c66bde6883c27b902196b07` | [MIT](https://github.com/sdras/night-owl-vscode-theme/blob/cc291eba7976b20d7c66bde6883c27b902196b07/LICENSE.md) |
| Winter is Coming | `260547834cb6ac37dd5b8bb5842cc1c8d3164946` | [MIT](https://github.com/johnpapa/vscode-winteriscoming/blob/260547834cb6ac37dd5b8bb5842cc1c8d3164946/LICENSE.md) |
| Palenight Theme | `6291efaace90855abe3d79025327ca41b9a3138c` | [MIT](https://github.com/whizkydee/vscode-palenight-theme/blob/6291efaace90855abe3d79025327ca41b9a3138c/license.md) |
| SynthWave '84 | `ecfa2fe1279f7233663fa3f98a96e6756000567b` | [MIT](https://github.com/robb0wen/synthwave-vscode/blob/ecfa2fe1279f7233663fa3f98a96e6756000567b/LICENSE) |
| Shades of Purple | `e8eb49f33e5db05ceba6677367b33ddb27ad821c` | [MIT text with an additional “With condition” section](https://github.com/ahmadawais/shades-of-purple-vscode/blob/e8eb49f33e5db05ceba6677367b33ddb27ad821c/LICENSE.md); pill.dev and Zeron are MIT-licensed, satisfying the stated condition |
| Cobalt2 | `c4e9574372b85afad1682ed0fdd1ac0411c62512` | [MIT](https://github.com/wesbos/cobalt2-vscode/blob/c4e9574372b85afad1682ed0fdd1ac0411c62512/LICENSE) |
| Andromeda | `d1abb48c69493000aa0133a32d594eb25e523d4f` | [MIT](https://github.com/EliverLara/Andromeda/blob/d1abb48c69493000aa0133a32d594eb25e523d4f/LICENSE.md) |

The palette values are adapted under the corresponding upstream license. The
linked license pages contain each project's copyright and permission notice and
are pinned to the same revision as the adapted source.

Copyright notices retained from those pinned upstream licenses:

- Copyright (c) 2015 - present Microsoft Corporation
- Copyright (c) 2021 Catppuccin
- Copyright (c) 2018-present Enkia
- Copyright (c) 2016 Dracula Theme
- Copyright (c) 2020 Primer
- Copyright (c) 2016 Ike Kurghinyan
- Copyright © 2017 JD
- Copyright (c) 2021 Rosé Pine
- Copyright (c) 2016-present Sven Greb <development@svengreb.de> (https://www.svengreb.de)
- Copyright (c) 2013-2022 Binaryify
- Copyright (c) 2015 Mahmoud Ali
- Copyright (c) 2018 Sarah Drasner
- Copyright (c) 2015-2017 JohnPapa.net, LLC
- Copyright (c) 2017-present Olaolu Olawuyi
- Copyright (c) 2019 Robb Owen
- Copyright (c) 2015-∞ Ahmad Awais
- Copyright (c) 2018 Wes Bos, Roberto Achar
- Copyright (c) 2017 <eliverlara@gmail.com>

The common MIT permission notice for the adaptations above follows:

> Permission is hereby granted, free of charge, to any person obtaining a copy
> of this software and associated documentation files (the “Software”), to deal
> in the Software without restriction, including without limitation the rights
> to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
> copies of the Software, and to permit persons to whom the Software is
> furnished to do so, subject to the following conditions:
>
> The above copyright notice and this permission notice shall be included in
> all copies or substantial portions of the Software.
>
> THE SOFTWARE IS PROVIDED “AS IS”, WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
> IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
> FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
> AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
> LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
> OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
> SOFTWARE.

The pinned Shades of Purple license additionally says that anything built with
it should also be MIT licensed. pill.dev, including these crates, is distributed
under MIT terms.

## Bezel thinking orbs

`crates/orb/` was extracted (by Zeron) from Bezel
(https://github.com/clearloop/bezel), revision
`6141af9c16f7353cdf36003f7404e0a94566a163`, `crates/agent/src/orbs/`.
Bezel is not a dependency. The upstream module is a port of
gpui-thinking-orbs (https://github.com/FrancoEscob/gpui-thinking-orbs), itself
a port of Jakub Antalik's thinking-orbs
(https://github.com/Jakubantalik/thinking-orbs); the orb algorithms and
per-state tunings originate there. All three are MIT-licensed. Original
attribution comments are retained.

```text
MIT License

Copyright (c) 2026 clearloop
Copyright (c) 2026 Wing (portions extracted from zeronsh/comet)
Copyright (c) 2026 gpui-thinking-orbs contributors
Copyright (c) 2026 Jakub Antalik

Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
SOFTWARE.
```

## Git logo

The Git plugin test fixture's icon (`crates/engine/tests/fixtures/plugins/git/icon.svg`,
moved by pill.dev from Zeron's `apps/zgx/plugins-builtin/git/icon.svg`) is the Git logo
by Jason Long, licensed under the Creative Commons Attribution 3.0 Unported License
(https://creativecommons.org/licenses/by/3.0/); see https://git-scm.com/downloads/logos.

## Simple Icons (built-in integration icons)

Many built-in integration icons (`pill/plugins/integrations/*/icon.svg`) reuse path
geometry and brand colours from [Simple Icons](https://github.com/simple-icons/simple-icons)
`16.41.0`, rescaled and recoloured by pill.dev. The Simple Icons collection is released
under CC0 1.0 Universal (https://creativecommons.org/publicdomain/zero/1.0/), but some
icons in it carry their own upstream licenses (its `data/simple-icons.json` `license`
field). Only icons for which Simple Icons records no separate licence are used; those
with their own license (among them Forgejo, OpenBao and Pandoc under CC BY-SA 4.0, and
Sanity under MIT) were left out, and pill.dev draws its own icons for them. The brand
names and logos shown are trademarks of their respective owners. Their use identifies
the service an integration connects to and implies no affiliation with or endorsement
of pill.dev.

The password managers' marks in Settings, Vault (`pill/client/app/src/settings/vaultMarks.tsx`:
1Password, Apple, Bitwarden, Dashlane, KeePassXC, Keeper and Proton) reuse path geometry from
the same version, in one colour, under the same terms.

The marks of brands no integration carries, which a View may wear as its icon
(`pill/client/app/brand-icons/*.svg`: Anthropic, Apple, Discord, Gmail, Google, Instagram,
Kubernetes, npm, PostgreSQL, Python, Reddit, Redis, TikTok, WhatsApp, X and YouTube), reuse
path geometry and brand colours from the same version, under the same terms. LinkedIn,
Rust and Twilio there are drawn by pill.dev (Simple Icons `16.41.0` holds no LinkedIn or
Twilio, and its Rust icon is under CC BY-SA 4.0), and OpenAI's is the mark the app already
draws for Codex.

## Codex native voice protocol

The bounded helper control protocol and native runtime environment in
`crates/voice-media/src/lib.rs` are adapted from OpenAI Codex
`rust-v0.159.0` (`377f7f557a6bdea0f3a2d26d4d899c66db4789d0`),
`codex-rs/realtime-webrtc/src/{protocol,client,linux_alsa}.rs`.
Copyright 2025 OpenAI. Licensed under the Apache License, Version 2.0.
Upstream NOTICE: "OpenAI Codex. Copyright 2025 OpenAI."
The engine runs the helper of the user's separately installed standalone Codex,
on every platform; pill.dev does not contain or redistribute Codex binaries or
its native audio runtime. This adaptation uses asynchronous bounded pipes and
the engine's owner leases.

Voice sessions use OpenAI's service under the user's own ChatGPT-authenticated
Codex account and OpenAI's terms; this license covers the adapted code only.
OpenAI, ChatGPT and Codex are trademarks of OpenAI. Neither Zeron nor
pill.dev is affiliated with or endorsed by OpenAI. The license text follows.

```text
                                 Apache License
                           Version 2.0, January 2004
                        http://www.apache.org/licenses/

TERMS AND CONDITIONS FOR USE, REPRODUCTION, AND DISTRIBUTION

1.  Definitions.

    "License" shall mean the terms and conditions for use, reproduction,
    and distribution as defined by Sections 1 through 9 of this document.

    "Licensor" shall mean the copyright owner or entity authorized by
    the copyright owner that is granting the License.

    "Legal Entity" shall mean the union of the acting entity and all
    other entities that control, are controlled by, or are under common
    control with that entity. For the purposes of this definition,
    "control" means (i) the power, direct or indirect, to cause the
    direction or management of such entity, whether by contract or
    otherwise, or (ii) ownership of fifty percent (50%) or more of the
    outstanding shares, or (iii) beneficial ownership of such entity.

    "You" (or "Your") shall mean an individual or Legal Entity
    exercising permissions granted by this License.

    "Source" form shall mean the preferred form for making modifications,
    including but not limited to software source code, documentation
    source, and configuration files.

    "Object" form shall mean any form resulting from mechanical
    transformation or translation of a Source form, including but
    not limited to compiled object code, generated documentation,
    and conversions to other media types.

    "Work" shall mean the work of authorship, whether in Source or
    Object form, made available under the License, as indicated by a
    copyright notice that is included in or attached to the work
    (an example is provided in the Appendix below).

    "Derivative Works" shall mean any work, whether in Source or Object
    form, that is based on (or derived from) the Work and for which the
    editorial revisions, annotations, elaborations, or other modifications
    represent, as a whole, an original work of authorship. For the purposes
    of this License, Derivative Works shall not include works that remain
    separable from, or merely link (or bind by name) to the interfaces of,
    the Work and Derivative Works thereof.

    "Contribution" shall mean any work of authorship, including
    the original version of the Work and any modifications or additions
    to that Work or Derivative Works thereof, that is intentionally
    submitted to Licensor for inclusion in the Work by the copyright owner
    or by an individual or Legal Entity authorized to submit on behalf of
    the copyright owner. For the purposes of this definition, "submitted"
    means any form of electronic, verbal, or written communication sent
    to the Licensor or its representatives, including but not limited to
    communication on electronic mailing lists, source code control systems,
    and issue tracking systems that are managed by, or on behalf of, the
    Licensor for the purpose of discussing and improving the Work, but
    excluding communication that is conspicuously marked or otherwise
    designated in writing by the copyright owner as "Not a Contribution."

    "Contributor" shall mean Licensor and any individual or Legal Entity
    on behalf of whom a Contribution has been received by Licensor and
    subsequently incorporated within the Work.

2.  Grant of Copyright License. Subject to the terms and conditions of
    this License, each Contributor hereby grants to You a perpetual,
    worldwide, non-exclusive, no-charge, royalty-free, irrevocable
    copyright license to reproduce, prepare Derivative Works of,
    publicly display, publicly perform, sublicense, and distribute the
    Work and such Derivative Works in Source or Object form.

3.  Grant of Patent License. Subject to the terms and conditions of
    this License, each Contributor hereby grants to You a perpetual,
    worldwide, non-exclusive, no-charge, royalty-free, irrevocable
    (except as stated in this section) patent license to make, have made,
    use, offer to sell, sell, import, and otherwise transfer the Work,
    where such license applies only to those patent claims licensable
    by such Contributor that are necessarily infringed by their
    Contribution(s) alone or by combination of their Contribution(s)
    with the Work to which such Contribution(s) was submitted. If You
    institute patent litigation against any entity (including a
    cross-claim or counterclaim in a lawsuit) alleging that the Work
    or a Contribution incorporated within the Work constitutes direct
    or contributory patent infringement, then any patent licenses
    granted to You under this License for that Work shall terminate
    as of the date such litigation is filed.

4.  Redistribution. You may reproduce and distribute copies of the
    Work or Derivative Works thereof in any medium, with or without
    modifications, and in Source or Object form, provided that You
    meet the following conditions:

    (a) You must give any other recipients of the Work or
    Derivative Works a copy of this License; and

    (b) You must cause any modified files to carry prominent notices
    stating that You changed the files; and

    (c) You must retain, in the Source form of any Derivative Works
    that You distribute, all copyright, patent, trademark, and
    attribution notices from the Source form of the Work,
    excluding those notices that do not pertain to any part of
    the Derivative Works; and

    (d) If the Work includes a "NOTICE" text file as part of its
    distribution, then any Derivative Works that You distribute must
    include a readable copy of the attribution notices contained
    within such NOTICE file, excluding those notices that do not
    pertain to any part of the Derivative Works, in at least one
    of the following places: within a NOTICE text file distributed
    as part of the Derivative Works; within the Source form or
    documentation, if provided along with the Derivative Works; or,
    within a display generated by the Derivative Works, if and
    wherever such third-party notices normally appear. The contents
    of the NOTICE file are for informational purposes only and
    do not modify the License. You may add Your own attribution
    notices within Derivative Works that You distribute, alongside
    or as an addendum to the NOTICE text from the Work, provided
    that such additional attribution notices cannot be construed
    as modifying the License.

    You may add Your own copyright statement to Your modifications and
    may provide additional or different license terms and conditions
    for use, reproduction, or distribution of Your modifications, or
    for any such Derivative Works as a whole, provided Your use,
    reproduction, and distribution of the Work otherwise complies with
    the conditions stated in this License.

5.  Submission of Contributions. Unless You explicitly state otherwise,
    any Contribution intentionally submitted for inclusion in the Work
    by You to the Licensor shall be under the terms and conditions of
    this License, without any additional terms or conditions.
    Notwithstanding the above, nothing herein shall supersede or modify
    the terms of any separate license agreement you may have executed
    with Licensor regarding such Contributions.

6.  Trademarks. This License does not grant permission to use the trade
    names, trademarks, service marks, or product names of the Licensor,
    except as required for reasonable and customary use in describing the
    origin of the Work and reproducing the content of the NOTICE file.

7.  Disclaimer of Warranty. Unless required by applicable law or
    agreed to in writing, Licensor provides the Work (and each
    Contributor provides its Contributions) on an "AS IS" BASIS,
    WITHOUT WARRANTIES OR CONDITIONS OF ANY KIND, either express or
    implied, including, without limitation, any warranties or conditions
    of TITLE, NON-INFRINGEMENT, MERCHANTABILITY, or FITNESS FOR A
    PARTICULAR PURPOSE. You are solely responsible for determining the
    appropriateness of using or redistributing the Work and assume any
    risks associated with Your exercise of permissions under this License.

8.  Limitation of Liability. In no event and under no legal theory,
    whether in tort (including negligence), contract, or otherwise,
    unless required by applicable law (such as deliberate and grossly
    negligent acts) or agreed to in writing, shall any Contributor be
    liable to You for damages, including any direct, indirect, special,
    incidental, or consequential damages of any character arising as a
    result of this License or out of the use or inability to use the
    Work (including but not limited to damages for loss of goodwill,
    work stoppage, computer failure or malfunction, or any and all
    other commercial damages or losses), even if such Contributor
    has been advised of the possibility of such damages.

9.  Accepting Warranty or Additional Liability. While redistributing
    the Work or Derivative Works thereof, You may choose to offer,
    and charge a fee for, acceptance of support, warranty, indemnity,
    or other liability obligations and/or rights consistent with this
    License. However, in accepting such obligations, You may act only
    on Your own behalf and on Your sole responsibility, not on behalf
    of any other Contributor, and only if You agree to indemnify,
    defend, and hold each Contributor harmless for any liability
    incurred by, or claims asserted against, such Contributor by reason
    of your accepting any such warranty or additional liability.

END OF TERMS AND CONDITIONS

APPENDIX: How to apply the Apache License to your work.

      To apply the Apache License to your work, attach the following
      boilerplate notice, with the fields enclosed by brackets "[]"
      replaced with your own identifying information. (Don't include
      the brackets!)  The text should be enclosed in the appropriate
      comment syntax for the file format. We also recommend that a
      file or class name and description of purpose be included on the
      same "printed page" as the copyright notice for easier
      identification within third-party archives.

Copyright 2025 OpenAI

Licensed under the Apache License, Version 2.0 (the "License");
you may not use this file except in compliance with the License.
You may obtain a copy of the License at

       http://www.apache.org/licenses/LICENSE-2.0

Unless required by applicable law or agreed to in writing, software
distributed under the License is distributed on an "AS IS" BASIS,
WITHOUT WARRANTIES OR CONDITIONS OF ANY KIND, either express or implied.
See the License for the specific language governing permissions and
limitations under the License.
```

## fflate in the pill.dev web client

The sync client (`pill/client/sync`, bundled into the pill.dev web client and the
mobile app) uses [fflate](https://github.com/101arrowz/fflate) 0.8.2, pinned in
`pill/client/sync/package-lock.json`, unmodified, to inflate the hub's raw
DEFLATE frames. fflate is MIT licensed (Copyright (c) 2023 Arjun Barrett); its
license is carried in the published package (`fflate/LICENSE`).

## three.js in the pill.dev web client

The pill.dev web client (`pill/client/app`) vendors an unmodified build of
[three.js](https://github.com/mrdoob/three.js) r187 (`three.core.js`,
`three.module.js`) to draw the Pill Pal avatars. three.js is MIT licensed; its
license and copyright notice are retained at
`pill/client/app/src/board/pillPal/vendor/LICENSE`.

## Mermaid in the pill.dev web client

The pill.dev web client (`pill/client/app`) bundles [Mermaid](https://github.com/mermaid-js/mermaid)
13.0.0 (MIT), pinned in `pill/client/app/package-lock.json`,
to draw ```` ```mermaid ```` diagrams on wiki pages and in documents. Mermaid's
own standalone bundle (`mermaid/dist/mermaid.min.js`), unmodified, is carried
as text in one chunk of its own, loaded from the app's own files only when a page has a
diagram, and run only inside a hidden sandboxed frame with
`sandbox="allow-scripts"` and no same-origin, so it has an opaque origin and no
reach into the app, and with a Content-Security-Policy of its own that allows
nothing but its own two inline scripts (by a nonce of each frame's own), inline
style and `data:` pictures (`pill/client/app/src/wiki/diagramFrame.ts`).
Mermaid 13 writes a diagram as SVG text and fetches nothing itself; were
anything in that frame to try, the browser blocks the request before it leaves
the device. As defence in depth, a diagram whose text plainly reaches
elsewhere is not drawn (its source is shown), pictures in labels are off, the
settings a diagram could change for itself are locked, and the SVG the frame
sends back is cleaned and shown as an `<img>` from a `data:` address
(`pill/client/app/src/wiki/diagram.ts`, `pill/client/app/src/wiki/Mermaid.tsx`).

Mermaid 13 has no third-party runtime dependency: its npm packages are all its
own (`@mermaid-js/*`, MIT). Some of its code is ported from or modelled on
other projects: d3-sankey, d3-array, d3-shape and fmin (BSD-3-Clause),
d3-hierarchy and d3-format (ISC), and venn.js, ZenUML Core,
@braintree/sanitize-url and mermaid-ascii (MIT). Their copyright notices and
license texts are at the start of the bundle, as Mermaid publishes it, and the
app's Mermaid chunk keeps them.

## libheif in the pill.dev web client

The pill.dev web client (`pill/client/app`) bundles
[libheif-js](https://github.com/catdad-experiments/libheif-js) 1.23.7 (tag `1.23.7`, commit
`58e82602`), pinned exactly in `pill/client/app/package-lock.json`
(`https://registry.npmjs.org/libheif-js/-/libheif-js-1.23.7.tgz`), to show a
phone's HEIC or HEIF photo in a browser that cannot draw one itself, where no
machine made a JPEG preview of it. It is decoded in a worker of its own
(`pill/client/app/src/files/heicDecode.ts`, `heic.worker.ts`, `heicCore.ts`).
It is an unmodified Emscripten build of [libheif](https://github.com/strukturag/libheif)
1.23.7 with the [libde265](https://github.com/strukturag/libde265) 1.0.15 HEVC
decoder, both licensed under the **GNU Lesser General Public License v3.0**
(LGPL-3.0). No AV1 decoder (such as dav1d) and no JPEG 2000 decoder (such as
OpenJPEG) is built in. The package's own JavaScript is LGPL-3.0 as well.

Its Corresponding Source is, at these exact commits:

- [catdad-experiments/libheif-emscripten](https://github.com/catdad-experiments/libheif-emscripten)
  release `v1.23.7` (commit `6feffc96`, its `libheif` submodule at `12a259a5`),
  which built the WebAssembly with `scripts/run-ci.sh` and
  `build-emscripten.sh` (`USE_WASM=1 USE_UNSAFE_EVAL=0 USE_TYPESCRIPT=1`) on
  Emscripten 3.1.61;
- [strukturag/libheif](https://github.com/strukturag/libheif) tag `v1.23.7`
  (commit `12a259a5`);
- [strukturag/libde265](https://github.com/strukturag/libde265) tag `v1.0.15`
  (commit `17bb8d9f`);
- [catdad-experiments/libheif-js](https://github.com/catdad-experiments/libheif-js)
  tag `1.23.7` (commit `58e82602`), which packages the build.

Its self-contained module (`libheif-wasm/libheif-bundle.mjs`) is used
unmodified, bundled by the app's build into a chunk of its own; the WebAssembly
in it is byte-identical to the published package's. The app loads that chunk
from its own files, inside the decode worker, only when a photo needs
decoding; nothing else in the app links into it, and it can be replaced with
another build of the same interface by swapping that one chunk. The full
LGPL-3.0 and GPL-3.0 texts ship with the app as
`licenses/LICENSE-LGPL-3.0.txt` and `licenses/LICENSE-GPL-3.0.txt`; they and the
libraries' copyright notices are also in the published package's
`libheif-wasm/LICENSE`. Under LGPL-3.0 §4(d)(0), the
Minimal Corresponding Source is the upstream source above, at those commits,
and the Corresponding Application Code is the app's own source (MIT) in this
repository.

## noVNC in the pill.dev web client

The pill.dev web client (`pill/client/app`) bundles, unmodified,
[noVNC](https://github.com/novnc/noVNC) 1.7.0 (`@novnc/novnc`), pinned exactly in
`pill/client/app/package-lock.json`
(`https://registry.npmjs.org/@novnc/novnc/-/novnc-1.7.0.tgz`), to draw a cloud
sandbox's screen live and to drive it (`pill/client/app/src/thread/vnc/screen.ts`).
The app loads it from its own files, in a chunk of its own, only once such a screen
is shown. Copyright (C) The noVNC authors; licensed under the **Mozilla Public
License 2.0**, whose full text ships with the app as `licenses/LICENSE-MPL-2.0.txt`.
Its Source Code Form is the published package above, and the tag `v1.7.0` of its
repository.

It holds [pako](https://github.com/nodeca/pako) (`vendor/pako`):

~~~~text
(The MIT License)

Copyright (C) 2014-2016 by Vitaly Puzrin

Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in
all copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN
THE SOFTWARE.
~~~~

and, in `core/crypto/des.js`:

~~~~text
Ported from Flashlight VNC ActionScript implementation:
    http://www.wizhelp.com/flashlight-vnc/

Full attribution follows:

-------------------------------------------------------------------------

This DES class has been extracted from package Acme.Crypto for use in VNC.
The unnecessary odd parity code has been removed.

These changes are:
 Copyright (C) 1999 AT&T Laboratories Cambridge.  All Rights Reserved.

This software is distributed in the hope that it will be useful,
but WITHOUT ANY WARRANTY; without even the implied warranty of
MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE.


DesCipher - the DES encryption method

The meat of this code is by Dave Zimmerman <dzimm@widget.com>, and is:

Copyright (c) 1996 Widget Workshop, Inc. All Rights Reserved.

Permission to use, copy, modify, and distribute this software
and its documentation for NON-COMMERCIAL or COMMERCIAL purposes and
without fee is hereby granted, provided that this copyright notice is kept
intact.

WIDGET WORKSHOP MAKES NO REPRESENTATIONS OR WARRANTIES ABOUT THE SUITABILITY
OF THE SOFTWARE, EITHER EXPRESS OR IMPLIED, INCLUDING BUT NOT LIMITED
TO THE IMPLIED WARRANTIES OF MERCHANTABILITY, FITNESS FOR A
PARTICULAR PURPOSE, OR NON-INFRINGEMENT. WIDGET WORKSHOP SHALL NOT BE LIABLE
FOR ANY DAMAGES SUFFERED BY LICENSEE AS A RESULT OF USING, MODIFYING OR
DISTRIBUTING THIS SOFTWARE OR ITS DERIVATIVES.

THIS SOFTWARE IS NOT DESIGNED OR INTENDED FOR USE OR RESALE AS ON-LINE
CONTROL EQUIPMENT IN HAZARDOUS ENVIRONMENTS REQUIRING FAIL-SAFE
PERFORMANCE, SUCH AS IN THE OPERATION OF NUCLEAR FACILITIES, AIRCRAFT
NAVIGATION OR COMMUNICATION SYSTEMS, AIR TRAFFIC CONTROL, DIRECT LIFE
SUPPORT MACHINES, OR WEAPONS SYSTEMS, IN WHICH THE FAILURE OF THE
SOFTWARE COULD LEAD DIRECTLY TO DEATH, PERSONAL INJURY, OR SEVERE
PHYSICAL OR ENVIRONMENTAL DAMAGE ("HIGH RISK ACTIVITIES").  WIDGET WORKSHOP
SPECIFICALLY DISCLAIMS ANY EXPRESS OR IMPLIED WARRANTY OF FITNESS FOR
HIGH RISK ACTIVITIES.


The rest is:

Copyright (C) 1996 by Jef Poskanzer <jef@acme.com>.  All rights reserved.

Redistribution and use in source and binary forms, with or without
modification, are permitted provided that the following conditions
are met:
1. Redistributions of source code must retain the above copyright
   notice, this list of conditions and the following disclaimer.
2. Redistributions in binary form must reproduce the above copyright
   notice, this list of conditions and the following disclaimer in the
   documentation and/or other materials provided with the distribution.

THIS SOFTWARE IS PROVIDED BY THE AUTHOR AND CONTRIBUTORS ``AS IS'' AND
ANY EXPRESS OR IMPLIED WARRANTIES, INCLUDING, BUT NOT LIMITED TO, THE
IMPLIED WARRANTIES OF MERCHANTABILITY AND FITNESS FOR A PARTICULAR PURPOSE
ARE DISCLAIMED.  IN NO EVENT SHALL THE AUTHOR OR CONTRIBUTORS BE LIABLE
FOR ANY DIRECT, INDIRECT, INCIDENTAL, SPECIAL, EXEMPLARY, OR CONSEQUENTIAL
DAMAGES (INCLUDING, BUT NOT LIMITED TO, PROCUREMENT OF SUBSTITUTE GOODS
OR SERVICES; LOSS OF USE, DATA, OR PROFITS; OR BUSINESS INTERRUPTION)
HOWEVER CAUSED AND ON ANY THEORY OF LIABILITY, WHETHER IN CONTRACT, STRICT
LIABILITY, OR TORT (INCLUDING NEGLIGENCE OR OTHERWISE) ARISING IN ANY WAY
OUT OF THE USE OF THIS SOFTWARE, EVEN IF ADVISED OF THE POSSIBILITY OF
SUCH DAMAGE.

Visit the ACME Labs Java page for up-to-date versions of this and other
fine Java utilities: http://www.acme.com/java/
~~~~

## Pierre's packages in the pill.dev web client

The pill.dev web client (`pill/client/app`) bundles, unmodified and pinned
exactly in `pill/client/app/package-lock.json`, these packages of
[pierrecomputer/pierre](https://github.com/pierrecomputer/pierre): `@pierre/diffs`
1.7.3, `@pierre/highlights` 0.7.0, `@pierre/patches` 0.0.1, `@pierre/theme` 2.1.0,
`@pierre/theming` 1.0.2, `@pierre/trees` 1.5.0 and `@pierre/words` 0.3.0. They are
Copyright 2025 Pierre Computer Company and licensed under the Apache License,
Version 2.0 (`licenses/LICENSE-Apache-2.0.txt` in the app). Five of them carry a
`NOTICE.md`, given here in full as that license's section 4(d) asks.

### `@pierre/highlights` 0.7.0

~~~~text
# Bundled theme licenses

Community themes are pruned copies of pinned Zed theme files or conversions of
the pinned Shiki TextMate files listed below. Theme names and appearances are
normalized to Shiki's catalog.

## Sources

Terminal palettes use the same pinned sources as the themes below. Exceptions:

- Horizon's original repository is unavailable. Its palette comes from the
  [Zed Horizon 0.0.1 archive](https://api.zed.dev/extensions/horizon/0.0.1/download).
- Andromeeda's two null black entries and both Horizon themes' four null black
  and white entries use their inherited
  [Zed defaults at `ce48461`](https://github.com/zed-industries/zed/blob/ce48461eaadd16c65c31f835511ab96bd3b6e746/crates/theme/src/default_colors.rs).
- LaserWave leaves ten terminal colors undefined; Slack Dark leaves all 16
  undefined. These entries use the dark palette in
  [VS Code at `3623f17`](https://github.com/microsoft/vscode/blob/3623f170559712f7ee16f59dfbd87c885b6a2b31/src/vs/workbench/contrib/terminal/common/terminalColorRegistry.ts).
- Pierre's palettes come from
  [its Zed theme](https://github.com/pierrecomputer/pierre/blob/861ce3c61e1cfeaf283d83e95a3767479e75bfee/packages/theme/zed/themes/pierre.json).
  The vibrant variants preserve the Display P3 values in
  [Pierre Dark Vibrant](https://github.com/pierrecomputer/pierre/blob/861ce3c61e1cfeaf283d83e95a3767479e75bfee/packages/theme/themes/pierre-dark-vibrant.json)
  and
  [Pierre Light Vibrant](https://github.com/pierrecomputer/pierre/blob/861ce3c61e1cfeaf283d83e95a3767479e75bfee/packages/theme/themes/pierre-light-vibrant.json).

Dracula's `ffffffff` bright white value is normalized to `#ffffffff`.

The Zed version is the extension version published in the
[Zed registry](https://github.com/zed-industries/extensions) at
`ab756766c27fca3de3d275149f6937105f464dec`. "Built in" means the theme ships
with Zed itself. GitHub-only sources have no marketplace version.

| Highlights themes                                                                      | Pinned source                                                                                                                                                                                 | Zed version                    |
| -------------------------------------------------------------------------------------- | --------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | ------------------------------ |
| `andromeeda`                                                                           | [ChocolateNao/andromeda-zed `23f6768`](https://github.com/ChocolateNao/andromeda-zed/blob/23f67684252059f46b508ae71964ad6085df552a/themes/andromeda.json)                                     | `andromeda` 0.1.2              |
| `aurora-x`                                                                             | [iamrajjoshi/aurora `83477d4`](https://github.com/iamrajjoshi/aurora/blob/83477d4b4abc4aeca9465d9b1b56409e2cd6da97/themes/aurora.json)                                                        | `aurora-theme` 0.0.1           |
| `ayu-dark`, `ayu-light`, `ayu-mirage`                                                  | [Zed Ayu `ce48461`](https://github.com/zed-industries/zed/blob/ce48461eaadd16c65c31f835511ab96bd3b6e746/assets/themes/ayu/ayu.json)                                                           | Built in                       |
| `catppuccin-*`                                                                         | [catppuccin/zed `b54cb81`](https://github.com/catppuccin/zed/blob/b54cb81708d06912d50e6bb9fd2fd2103b9dda25/themes/catppuccin-mauve.json)                                                      | `catppuccin` 0.2.25            |
| `dark-plus`, `light-plus`, `monokai`, `red`, `solarized-*`                             | [alanisme/vscode-themes-for-zed `ea65e4d`](https://github.com/alanisme/vscode-themes-for-zed/tree/ea65e4df055035888b6bd0b0c68c6986c3ce4699/themes)                                            | `vscode-classic-themes` 0.4.1  |
| `dracula`                                                                              | [dracula/zed `92f4605`](https://github.com/dracula/zed/blob/92f46057151693648bd3acac1e0c138696f34433/themes/dracula.json)                                                                     | `dracula` 1.1.2                |
| `everforest-dark`, `everforest-light`                                                  | [albertsko/zed-everforest `1f1c84e`](https://github.com/albertsko/zed-everforest/blob/1f1c84e081f6dcaaac7105812032086608ca7a44/themes/everforest-regular.json)                                | `everforest` 0.2.0             |
| `github-dark`, `github-light`                                                          | [meocoder31099/Github-Classic-Theme-Zed `751146a`](https://github.com/meocoder31099/Github-Classic-Theme-Zed/blob/751146a4387066dd4e2fb7ee4ff91ab089d7c7dd/themes/github-classic.json)        | `github-classic` 0.0.3         |
| `github-dark-default`                                                                  | [MordFustang21/zed-github-dark `dbbd661`](https://github.com/MordFustang21/zed-github-dark/blob/dbbd66167753686ff3ff627208e15f7e27a9b1f9/themes/dark-default.json)                            | `github-dark-default` 1.0.10   |
| `github-dark-dimmed`, `github-light-default`, and both `github-*-high-contrast` themes | [PyaeSoneAungRgn/github-zed-theme `89ae5f9`](https://github.com/PyaeSoneAungRgn/github-zed-theme/blob/89ae5f92ca0bc5b96b721b69e41db83aa482cfd6/themes/github_theme.json)                      | `github-theme` 0.1.8           |
| `gruvbox-*`                                                                            | [Zed Gruvbox `ce48461`](https://github.com/zed-industries/zed/blob/ce48461eaadd16c65c31f835511ab96bd3b6e746/assets/themes/gruvbox/gruvbox.json)                                               | Built in                       |
| `horizon`, `horizon-bright`                                                            | [ayn2op/zed-horizon `b3cf502`](https://github.com/ayn2op/zed-horizon/blob/b3cf5022a583455f2e815c4c58996ce6dc3082f5/themes/horizon.json)                                                       | `horizon` 0.0.1                |
| `houston`                                                                              | [rudolfjs/houston-zed `2830d5c`](https://github.com/rudolfjs/houston-zed/blob/2830d5c55d80b2c2bce44b184f2370f814509f1f/themes/houston.json)                                                   | GitHub only; manifest 0.2.0    |
| `kanagawa-*`                                                                           | [ethangilmore/zed-kanagawa `45b4295`](https://github.com/ethangilmore/zed-kanagawa/blob/45b4295e708a5720d75514013a20a00917d50cc5/themes/Kanagawa.json)                                        | `kanagawa-themes` 0.1.2        |
| `material-theme*`                                                                      | [Codextor/zed-material-theme `e4145b6`](https://github.com/Codextor/zed-material-theme/blob/e4145b69351b773ba8c9c8b0c44e7d89faacbfee/themes/material-theme.json)                              | `material-theme` 0.0.1         |
| `min-dark`, `min-light`                                                                | [phibr0/zed-min-theme `0efe9ac`](https://github.com/phibr0/zed-min-theme/blob/0efe9ac439bd27ceb19d6506ed4986d9f348e216/themes/min-theme.json)                                                 | `min-theme` 0.2.2              |
| `night-owl`, `night-owl-light`                                                         | [elGusto/night-owlz `29b5fed`](https://github.com/elGusto/night-owlz/blob/29b5fedfee923b2598d97520962215d26d51d67d/themes/NightOwl.json)                                                      | `night-owlz` 0.0.5             |
| `nord`                                                                                 | [mikasius/zed-nord-theme `d0b459c`](https://github.com/mikasius/zed-nord-theme/blob/d0b459c49797aec598622bed992537e4a83688da/themes/nord.json)                                                | `nord` 0.1.7                   |
| `one-dark-pro`                                                                         | [hadez8877/one-dark-pro-enhanced `0411a00`](https://github.com/hadez8877/one-dark-pro-enhanced/blob/0411a00f702b609746a29c49e2796d6993e9f461/themes/oneDark-Pro.json)                         | `one-dark-pro-enhanced` 0.0.12 |
| `one-light`                                                                            | [Stelath/zed-atom-one-theme `ed0513f`](https://github.com/Stelath/zed-atom-one-theme/blob/ed0513f0655ec72ffcfd33e87e31fb0a06c28948/themes/one-light.json)                                     | `atom-one-theme` 0.1.0         |
| `plastic`                                                                              | [ibnuh/zed-plastic-theme `98c34dc`](https://github.com/ibnuh/zed-plastic-theme/blob/98c34dc4b59c65d64a9410aa25e4f66be0918cf8/themes/plastic.json)                                             | `plastic-theme` 1.0.0          |
| `rose-pine*`                                                                           | [rose-pine/zed `2c7b4ee`](https://github.com/rose-pine/zed/tree/2c7b4ee61c78334f8f1e9960d1d9e44d447ee9ef/themes)                                                                              | `rose-pine-theme` 1.5.0        |
| `snazzy-light`                                                                         | [seyhajin/zed-snazzy-light `1d54608`](https://github.com/seyhajin/zed-snazzy-light/blob/1d54608af795053e47d4151612c56b49aff6ed9b/themes/snazzy-light.json)                                    | `snazzy-light` 0.1.0           |
| `synthwave-84`                                                                         | [hydepwns/synthwave84-zed `332a002`](https://github.com/hydepwns/synthwave84-zed/blob/332a002eb64bece661585607fd59d3f9b4250acf/themes/synthwave84.json)                                       | `synthwave84` 0.2.0            |
| `tokyo-night`                                                                          | [ssaunderss/zed-tokyo-night `6d731d0`](https://github.com/ssaunderss/zed-tokyo-night/blob/6d731d0724a6fa487f9031cbb4f8db0b80769568/themes/tokyo-night.json)                                   | `tokyo-night` 0.8.0            |
| `vesper`                                                                               | [bdsqqq/vesper-zed `4ae700c`](https://github.com/bdsqqq/vesper-zed/blob/4ae700c4a2a279c722bdd6c63409a701b4a3236e/themes/vesper-dark.json)                                                     | `vesper` 0.0.2                 |
| `vitesse-black`, `vitesse-dark`, `vitesse-light`                                       | [colinlienard/zed-vitesse-theme-refined `a2b193e`](https://github.com/colinlienard/zed-vitesse-theme-refined/blob/a2b193ec9e5d36a05de4385b127c94597b025b46/themes/vitesse-theme-refined.json) | `vitesse-theme-refined` 0.5.0  |

No suitable licensed Zed port was available for `dracula-soft`, `laserwave`,
`poimandres`, `slack-dark`, or `slack-ochin`. Those files use the corresponding
sources from
[`tm-themes@1.12.10`](https://github.com/shikijs/textmate-grammars-themes/blob/950dad95387e73a8b2ae36aed2ef19b8a4419f10/packages/tm-themes/index.js),
converted with
[Zed's scope mapping](https://github.com/zed-industries/zed/blob/ce48461eaadd16c65c31f835511ab96bd3b6e746/crates/theme_importer/src/vscode/syntax.rs).

Missing syntax captures in the other community ports are supplemented from their
corresponding TextMate themes at the same `tm-themes@1.12.10` pin. Existing Zed
palette choices are retained. Pierre and the Aurora substitute use colors from
their own palettes for missing captures.

The Zed registry's `aurora-theme` is an MIT-licensed substitute, not an Aurora X
port. The original Aurora X source is GPL-3.0-only; bundling it would require
GPL-3.0 distribution terms, contrary to this package's Apache-2.0-only policy.

## MIT themes

Copyright notices retained from the sources:

- Andromeda: Copyright (c) 2017 <eliverlara@gmail.com>; Zed port Copyright (c)
  2025 Andrey L.
- Aurora: Copyright (c) 2026 Raj Joshi
- Ayu: Copyright (c) 2016 Ike Ku
- Catppuccin: Copyright (c) 2021 Catppuccin
- Dracula: Copyright (c) 2016 Dracula Theme; Zed port Copyright (c) 2023 Dracula
  Theme
- Everforest: Copyright (c) 2020 sainnhe; Zed port Copyright (c) 2025 Albert
  Skonieczny
- GitHub Classic: Copyright (c) 2020 Primer; Zed port Copyright (c) 2021
  Catppuccin
- GitHub Theme: Copyright (c) 2020 Primer; Zed port Copyright (c) 2025 Pyae Sone
  Aung
- Gruvbox: the original palette is by Pavel Pertsev. Zed's theme-local MIT
  license contains the unfilled line `Copyright (c) <YEAR> <COPYRIGHT HOLDER>`
- Horizon: Copyright (c) 2018 Jonathan Olaleye; Zed port Copyright (c) 2024
  Ayyan
- Houston: Copyright (c) 2022 The Astro Technology Company; Copyright (c) 2026
  github.com/rudolfjs
- Kanagawa: Copyright (c) 2021 Tommaso Laurenzi; Zed port Copyright (c) 2024
  Ethan Gilmore
- LaserWave: Copyright (c) 2019 Jared Jones
- Min: Copyright (c) 2018-2021 Miguel Solorio; Zed port Copyright (c) 2024
  Phillip
- Night Owl: Copyright (c) 2018 Sarah Drasner
- Nord: Copyright (c) 2016-present Sven Greb <development@svengreb.de>
  (https://www.svengreb.de); Zed port Copyright (c) 2025 Sergei Metlenkin
- One Dark Pro: Copyright (c) 2013-2022 Binaryify; Zed port Copyright (c) 2025
  /devs/hadez
- One Light: Copyright (c) 2015 Mahmoud Ali; Zed port Copyright (c) 2026 Alex
- Plastic: Copyright (c) 2017-present, Will Stone; Zed port Copyright (c) 2026
  Ibnuh
- Poimandres: Copyright (c) 2023 drcmda
- Rosé Pine: Copyright (c) Rosé Pine
- Slack: Copyright (c) 2017 Felipe Mendes
- Snazzy Light: Copyright (c) 2020 Florian Reuschel; Zed port Copyright (c) 2026
  Christophe TES
- Synthwave84: Copyright (c) 2019 Robb Owen; Zed port Copyright (c) 2025 DROO
- TextMate theme collection: Copyright (c) 2021 Pine Wu; Copyright (c) 2023
  Anthony Fu
- Tokyo Night: Copyright (c) 2018-present Enkia; Zed port Copyright (c) 2024
  Austin Saunders
- Vesper: Copyright (c) 2023 Rauno Freiberg; Zed port Copyright (c) 2024 Igor
  Bedesqui
- Vitesse: Copyright (c) 2020 Primer; Copyright (c) 2021 Anthony Fu; Zed port
  Copyright (c) 2024 Colin Lienard
- VS Code Classics: Copyright (c) 2015 - present Microsoft Corporation; Zed port
  Copyright (c) 2026 alanisme

```text
Permission is hereby granted, free of charge, to any person obtaining a copy of
this software and associated documentation files (the "Software"), to deal in
the Software without restriction, including without limitation the rights to
use, copy, modify, merge, publish, distribute, sublicense, and/or sell copies of
the Software, and to permit persons to whom the Software is furnished to do so,
subject to the following conditions:

The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY, FITNESS
FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE AUTHORS OR
COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER LIABILITY, WHETHER
IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM, OUT OF OR IN
CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE SOFTWARE.
```

## Apache-2.0 themes

`github-dark-default` and the Material themes are Apache-2.0. The Material
themes retain Copyright 2017 Mattia Astorino. `github-dark-default` also derives
from the MIT-licensed GitHub/Primer theme credited above. Highlights extracts
individual themes and prunes unused Zed style properties. The full Apache-2.0
text is included in the package's [`LICENSE.md`](./LICENSE.md).
~~~~

### `@pierre/patches` 0.0.1

~~~~text
This project includes code ported from
[jsdiff](https://github.com/kpdecker/jsdiff). The Myers diff, the tokenizers,
and the patch format in `src/` follow jsdiff's logic, so that the results match
it.

Original license for `jsdiff`:

```
BSD 3-Clause License

Copyright (c) 2009-2015, Kevin Decker <kpdecker@gmail.com>
All rights reserved.

Redistribution and use in source and binary forms, with or without
modification, are permitted provided that the following conditions are met:

1. Redistributions of source code must retain the above copyright notice, this
   list of conditions and the following disclaimer.

2. Redistributions in binary form must reproduce the above copyright notice,
   this list of conditions and the following disclaimer in the documentation
   and/or other materials provided with the distribution.

3. Neither the name of the copyright holder nor the names of its
   contributors may be used to endorse or promote products derived from
   this software without specific prior written permission.

THIS SOFTWARE IS PROVIDED BY THE COPYRIGHT HOLDERS AND CONTRIBUTORS "AS IS"
AND ANY EXPRESS OR IMPLIED WARRANTIES, INCLUDING, BUT NOT LIMITED TO, THE
IMPLIED WARRANTIES OF MERCHANTABILITY AND FITNESS FOR A PARTICULAR PURPOSE ARE
DISCLAIMED. IN NO EVENT SHALL THE COPYRIGHT HOLDER OR CONTRIBUTORS BE LIABLE
FOR ANY DIRECT, INDIRECT, INCIDENTAL, SPECIAL, EXEMPLARY, OR CONSEQUENTIAL
DAMAGES (INCLUDING, BUT NOT LIMITED TO, PROCUREMENT OF SUBSTITUTE GOODS OR
SERVICES; LOSS OF USE, DATA, OR PROFITS; OR BUSINESS INTERRUPTION) HOWEVER
CAUSED AND ON ANY THEORY OF LIABILITY, WHETHER IN CONTRACT, STRICT LIABILITY,
OR TORT (INCLUDING NEGLIGENCE OR OTHERWISE) ARISING IN ANY WAY OUT OF THE USE
OF THIS SOFTWARE, EVEN IF ADVISED OF THE POSSIBILITY OF SUCH DAMAGE.
```
~~~~

### `@pierre/theme` 2.1.0

~~~~text
This theme was built on top of
[GitHub's Visual Studio Code Theme](https://github.com/primer/github-vscode-theme),
reusing its technique and build tooling, which we have since iterated on for
more specific language tokens.

`@pierre/theme` is licensed under Apache-2.0 (see `LICENSE`). The original MIT
license for `primer/github-vscode-theme` is included below for attribution.

Original license for `primer/github-vscode-theme`:

```
MIT License

Copyright (c) 2020 Primer

Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY, FITNESS
FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE AUTHORS OR
COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER LIABILITY, WHETHER
IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM, OUT OF OR IN
CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE SOFTWARE.
```
~~~~

### `@pierre/trees` 1.5.0

~~~~text
This project includes some code derived from
[@headless-tree/core](https://github.com/lukasbach/headless-tree).

The initial version of this project used `headless-tree` as the underlying tree
implementation. We have since written our own core at `packages/path-store`, but
many of the best ideas from `headless-tree` made their way to `path-store` and
`trees`. It's hard to identify exactly which code this is at this point, but
definitely things like the drag and drop implementation and the general list
approach to rendering and I'm sure more. The work that `@lukasbach` has
contributed to this space is greatly appreciated. `<3`

Original license for `headless-tree/core`:

```
MIT License

Copyright (c) 2023 Lukas Bach

Permission is hereby granted, free of charge, to any person obtaining a copy of
this software and associated documentation files (the "Software"), to deal in
the Software without restriction, including without limitation the rights to
use, copy, modify, merge, publish, distribute, sublicense, and/or sell copies of
the Software, and to permit persons to whom the Software is furnished to do so,
subject to the following conditions:

The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY, FITNESS
FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE AUTHORS OR
COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER LIABILITY, WHETHER
IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM, OUT OF OR IN
CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE SOFTWARE.
```

The built-in file artwork comes from
[Pierre VS Code Icons](https://github.com/pierrecomputer/vscode-icons).

MIT License

Copyright (c) 2026 The Pierre Computer Company

Permission is hereby granted, free of charge, to any person obtaining a copy of
this software and associated documentation files (the "Software"), to deal in
the Software without restriction, including without limitation the rights to
use, copy, modify, merge, publish, distribute, sublicense, and/or sell copies of
the Software, and to permit persons to whom the Software is furnished to do so,
subject to the following conditions:

The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY, FITNESS
FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE AUTHORS OR
COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER LIABILITY, WHETHER
IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM, OUT OF OR IN
CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE SOFTWARE.
~~~~

### `@pierre/words` 0.3.0

~~~~text
# Third-party notices

`@pierre/words` is licensed under Apache 2.0. The material below keeps its
original license.

## Inline directive parsing

The directive name scanner and allowlist lookup in `src/inline.wat` are adapted
from T3’s Apache-2.0-licensed
[Words fork](https://github.com/pingdotgg/pierre/commit/387b15e5089906479786c99ae193b5739135b8c6).

## Data in the published package

| Data                             | Location                                                     | Source                                                                         | License                                                   |
| -------------------------------- | ------------------------------------------------------------ | ------------------------------------------------------------------------------ | --------------------------------------------------------- |
| HTML named character references  | `tables/entities.txt`, `dist/words.wasm`                     | [WHATWG HTML `entities.json`](https://html.spec.whatwg.org/entities.json)      | [CC BY 4.0](https://creativecommons.org/licenses/by/4.0/) |
| East Asian Width ranges          | `scripts/build.ts`, `dist/words.wasm`                        | [Unicode `EastAsianWidth.txt`](https://www.unicode.org/Public/UCD/latest/ucd/) | [Unicode License v3](https://www.unicode.org/license.txt) |
| Math glyph metrics and constants | `tables/math-metrics.txt`, `src/math.wat`, `dist/words.wasm` | [STIX Two Math](https://github.com/stipub/stixfonts)                           | [SIL Open Font License 1.1](https://openfontlicense.org)  |

## Test and benchmark files, not published

| File                             | Source                                                                                                                          | License                                                         |
| -------------------------------- | ------------------------------------------------------------------------------------------------------------------------------- | --------------------------------------------------------------- |
| `test/spec/commonmark-spec.json` | [CommonMark Spec 0.31.2](https://spec.commonmark.org/0.31.2/) by John MacFarlane                                                | [CC BY-SA 4.0](https://creativecommons.org/licenses/by-sa/4.0/) |
| `test/spec/gfm-spec.json`        | [GitHub Flavored Markdown Spec 0.29](https://github.com/github/cmark-gfm/blob/0.29.0.gfm.13/test/spec.txt), based on CommonMark | [CC BY-SA 4.0](https://creativecommons.org/licenses/by-sa/4.0/) |
| `benchmark/fixtures/gfm-spec.md` | The same GitHub Flavored Markdown Spec, without its front matter                                                                | [CC BY-SA 4.0](https://creativecommons.org/licenses/by-sa/4.0/) |
| `benchmark/fixtures/simd.md`     | [WebAssembly SIMD proposal](https://github.com/WebAssembly/simd/blob/master/proposals/simd/SIMD.md)                             | See below                                                       |

The
[WebAssembly SIMD repository notice](https://github.com/WebAssembly/simd/blob/master/LICENSE)
lists a license for each of its top-level directories, and it does not list
`proposals/`. `simd.md` is used only as benchmark input.
~~~~

## Video.js in the pill.dev web client

The pill.dev web client (`pill/client/app`) bundles [Video.js](https://github.com/videojs/video.js)
10.9.0 (`@videojs/html` and its `@videojs/core`, `@videojs/element`, `@videojs/media`,
`@videojs/native-hls-video`, `@videojs/spf`, `@videojs/store` and `@videojs/utils`
packages), pinned exactly in `pill/client/app/package-lock.json`, to play video
deliverables (`pill/client/app/src/deliverables/adapters/MediaAdapter.tsx`). It is
loaded, unmodified, in a chunk of its own the first time a video is shown outside a
card. Video.js is Copyright 2025-present Video.js contributors and licensed under the
Apache License, Version 2.0; its license is in each package's `LICENSE` and at
<http://www.apache.org/licenses/LICENSE-2.0>. It depends on `@lit/context`,
`@lit/reactive-element` and `@lit-labs/ssr-dom-shim` (BSD-3-Clause, Copyright Google
LLC), `@svta/cml-error-codes` and `@svta/cml-utils` (Apache-2.0) and `signal-polyfill`
(Apache-2.0), whose licenses ship in their packages. The `NOTICE.md` of
`@svta/cml-error-codes` 0.1.2 reads:

~~~~text
Streaming Video Technology Alliance Common Media Library Copyright (c) 2026
Streaming Video Technology Alliance
~~~~

## Appearance palettes and typefaces in the pill.dev web client

The web client's Appearance choices (`pill/client/app/src/appearance/palettes.ts`)
include nine palettes adapted from the projects below. Each keeps its project's
hues; many values were moved in lightness, and the values a project does not
publish were added, so that every pair of colors the app draws meets WCAG AA.
They are changed adaptations, not the projects' own themes. The projects are not
affiliated with or endorsed by pill.dev; their names say which palette each one
is adapted from. The licenses were read at the revisions named.

| Palette | Project and revision read | License |
| --- | --- | --- |
| Catppuccin (Mocha, Latte) | [catppuccin/palette](https://github.com/catppuccin/palette) `07d02aa110ef9eb7e7427afca5c73ba9cf7f8ebd` | MIT, Copyright (c) 2021 Catppuccin |
| Tokyo Night (Night) | [tokyo-night/tokyo-night-vscode-theme](https://github.com/tokyo-night/tokyo-night-vscode-theme) `7c0f11eaef322f293621ca7befe462214b7ea468` | MIT, Copyright (c) 2018-present Enkia |
| Tokyo Night (Night, Day) | [folke/tokyonight.nvim](https://github.com/folke/tokyonight.nvim) `590951094a8f0b422b17c45788500fd719de86aa` | Apache License 2.0; the values were changed as said above |
| Gruvbox | [morhetz/gruvbox](https://github.com/morhetz/gruvbox) `ef8864bb42bf244f0295d1c5a403b27e3d139695` | MIT/X11 (its README and `package.json`), by Pavel Pertsev |
| Nord | [nordtheme/nord](https://github.com/nordtheme/nord) `1cef71605416a222e57225b544540ce0fcec18d4` | MIT, Copyright (c) 2016-present Sven Greb <development@svengreb.de> (https://www.svengreb.de) |
| Rosé Pine (Main, Dawn) | [rose-pine/palette](https://github.com/rose-pine/palette) `92af52b465ab6e47437aca223c9b8d3009a2023b` | MIT, Copyright (c) mvllow |
| Dracula (Classic, Alucard) | [dracula/dracula-theme](https://github.com/dracula/dracula-theme) `f7dd2bb6a8a35637a398e8a8a3a0bab5174aa18d` | MIT, Copyright (c) 2023 Dracula Theme |
| Solarized | [altercation/solarized](https://github.com/altercation/solarized) `62f656a02f93c5190a8753159e34b385588d5ff3` | MIT, Copyright (c) 2011 Ethan Schoonover |
| GitHub | [primer/primitives](https://github.com/primer/primitives) `4f2d11ba644b004bd463d0f0db61ce404d13d91c` | MIT, Copyright (c) 2018 GitHub Inc. |
| One (Dark Pro) | [Binaryify/OneDark-Pro](https://github.com/Binaryify/OneDark-Pro) `c2f18e25bd971c25dbbdb15df153d5fefd62b5cf` | MIT, Copyright (c) 2013-2022 Binaryify |
| One (Light) | [akamud/vscode-theme-onelight](https://github.com/akamud/vscode-theme-onelight) `5866e900db932d580e978a58db42f65cde07998b` | MIT, Copyright (c) 2015 Mahmoud Ali |

The MIT permission notice above (under "Bundled theme palette adaptations")
applies to each of the MIT projects; the text of the Apache License 2.0 is in this
file as well, and at <https://www.apache.org/licenses/LICENSE-2.0>.

The typefaces offered beside Instrument Sans and JetBrains Mono are files of the
app itself, in `pill/client/app/public/fonts/`, never fetched from anywhere else.
Each is under the **SIL Open Font License 1.1**, whose full text ships beside it
(`/fonts/OFL-*.txt`):

- Inter (`OFL-Inter.txt`), Copyright 2020 The Inter Project Authors; the Latin
  file of `@fontsource-variable/inter` 6.0.0, unchanged.
- Instrument Sans's companion (`InstrumentSans-companion.woff2`), 38 signs
  Instrument Sans has not drawn (`²`, `½`, `₹` and the like), a modified Inter:
  Inter 4.1 (`InterVariable.ttf` of [rsms/inter](https://github.com/rsms/inter)'s
  `v4.1` release), Copyright 2016 The Inter Project Authors, under the same
  license (`OFL-Inter.txt`), which reserves no font name. It was cut to those
  signs, sized, weighed and spaced to stand beside Instrument Sans's figures and
  renamed "Pill Instrument Companion" by
  `pill/client/app/tools/fonts/instrument-companion.py`, which makes the same
  file again from the same input.
- The signs a View types where an icon would stand, for its words
  (`InstrumentSans-view-signs.woff2`): `→ ← ↔ ↗` of Instrument Sans 1.000
  (`ofl/instrumentsans/InstrumentSans[wdth,wght].ttf` of
  [google/fonts](https://github.com/google/fonts)), Copyright 2022 The Instrument
  Sans Project Authors, with six of Pill's own icons (`▾ ▴ ▸ ◂ ⋯ ⋮`), renamed
  "Pill View Signs". The whole file, Pill's icons in it too, is under the SIL Open
  Font License 1.1 (`OFL-InstrumentSans.txt`), which reserves no font name.
- The same signs for a View's code (`JetBrainsMono-view-signs.woff2`):
  `→ ← ↔ ↗` of JetBrains Mono (`ofl/jetbrainsmono/JetBrainsMono[wght].ttf` of
  [google/fonts](https://github.com/google/fonts)), Copyright 2020 The JetBrains
  Mono Project Authors, with the same six icons drawn one character wide, renamed
  "Pill View Signs Mono". The whole file, Pill's icons in it too, is under the SIL
  Open Font License 1.1 (`OFL-JetBrainsMono.txt`), which reserves no font name.
  `pill/client/app/tools/fonts/instrument-view-signs.py` makes both files again
  from the same inputs.
- Atkinson Hyperlegible Next (`OFL-AtkinsonHyperlegibleNext.txt`), Copyright
  2020-2024 The Atkinson Hyperlegible Next Project Authors; the Latin file of
  `@fontsource-variable/atkinson-hyperlegible-next` 6.0.0, unchanged.
- Newsreader, upright and italic (`OFL-Newsreader.txt`), Copyright 2020 The
  Newsreader Project Authors; the Latin files of
  `@fontsource-variable/newsreader` 6.0.0, their vertical metrics changed by
  `pill/client/app/tools/fonts/newsreader-metrics.py`. Its license reserves no
  font name.
- Fira Code (`OFL-FiraCode.txt`), Copyright 2014-2020 The Fira Code Project
  Authors; the Latin file of `@fontsource-variable/fira-code` 6.0.0, unchanged.
- IBM Plex Mono Regular, Medium and SemiBold (`OFL-IBMPlexMono.txt`), Copyright
  2017 IBM Corp. with Reserved Font Name "Plex"; IBM's own Latin1 files from
  `@ibm/plex-mono` 2.5.0, byte for byte, as that name requires.

## F-Office and the Office page fonts in the pill.dev web client

The pill.dev web client (`pill/client/app`) bundles [F-Office](https://github.com/f-hq/f-office)
`@f-office/core` 0.14.0, pinned exactly in `pill/client/app/package-lock.json`
(`https://registry.npmjs.org/@f-office/core/-/core-0.14.0.tgz`), to lay a `.docx`
out as Microsoft Word prints it and paint its pages (the document view's Pages,
`pill/client/app/src/deliverables/office/foffice.worker.ts`). It is loaded,
unmodified, in a worker and chunk of its own, with its WebAssembly, only when
Pages is chosen. F-Office is Copyright (c) 2026 Onur Solmaz and F-Office
Contributors and licensed under the MIT License; its license and notice
(DrawingML preset shapes from ECMA-376, symbol-font and code-page tables from
the Unicode Consortium and `dingbat-to-unicode` (BSD-2-Clause), TeX `hyph-utf8`
hyphenation patterns, and its permissively licensed Rust dependencies) are in
the published package's `LICENSE` and `NOTICE`. Among those dependencies are the
ICU4X crates (`icu_segmenter`, `icu_casemap`, `icu_collections` and `icu_provider`
2.4.0, and `zerovec` 0.11.9), Copyright © 2020-2024 Unicode, Inc., under the
Unicode License v3 (`licenses/LICENSE-Unicode-3.0.txt` in the app). Portions of
ICU4X may have been adapted from ICU4C and/or ICU4J: ICU 1.8.1 to ICU 57.1 © 1995-2016
International Business Machines Corporation and others. F-Office's default font source (the
Compatifont CDN) is never used: the app gives it only its own font files, below.

Those fonts are built into the app's own content-hashed files from
`pill/client/app/src/deliverables/office/fonts/` (sources, checksums and how
each file was made in `SOURCES.txt` and `SHA256SUMS` there), each under the
**SIL Open Font License 1.1**, whose full text sits beside them and also ships
in the built web app at `/licenses/OFL-*.txt` (`dist/licenses/`, copied from
`pill/client/app/public/licenses/`); a document fetches only the ones it asks
for:

- Carlito Regular (`OFL-Carlito.txt`), Copyright 2013 The Carlito Project
  Authors, with Reserved Font Name "Carlito";
  from [google/fonts](https://github.com/google/fonts/tree/main/ofl/carlito).
- Celeborn CF Regular and Bold 6.27.1 (`OFL-CelebornCF.txt`): Copyright 2026
  The Celeborn CF Project Authors, Copyright 2013 The Carlito Project Authors,
  Copyright (c) 2011-2015 by tyPoland Lukasz Dziedzic with Reserved Font Name
  "Lato" (not used by Celeborn CF), Copyright 2022 The Noto Project Authors,
  Copyright 2020 The Arimo Project Authors, Copyright 2015 The Mirza Project
  Authors.
- Caladea Regular and Bold (`OFL-Caladea.txt`), Copyright 2012 The Caladea
  Project Authors; from [google/fonts](https://github.com/google/fonts/tree/main/ofl/caladea).
- Liberation Mono Regular 2.1.5 (`OFL-Liberation.txt`), Digitized data
  copyright (c) 2010 Google Corporation, Copyright (c) 2012 Red Hat, Inc., with
  Reserved Font Name Liberation; from
  [liberationfonts/liberation-fonts](https://github.com/liberationfonts/liberation-fonts) release 2.1.5.
- Arimo CF Regular 7.06.1 (`OFL-ArimoCF.txt`): Copyright 2026 The Arimo CF
  Project Authors, Copyright 2026 The Arimo Project Authors, Copyright 2015 The
  Mirza Project Authors, Copyright (c) 2016 The Inter Project Authors, Copyright
  2022 The Noto Project Authors (Noto Sans, Noto Sans Armenian, Noto Sans Hebrew
  and Noto Sans Arabic); the font's own copyright string reads "Copyright 2020
  The Arimo Project Authors".
- Tinos CF Regular 7.12.1 (`OFL-TinosCF.txt`): Copyright 2026 The Tinos CF
  Project Authors, Copyright 2026 The Tinos Project Authors, Copyright 2015 The
  Mirza Project Authors, Copyright 2022 The Noto Project Authors (Noto Serif,
  Noto Serif Armenian, Noto Sans Symbols and Noto Sans Arabic), and, for number
  forms from DejaVu Sans, Copyright (c) 2003 by Bitstream, Inc. (Bitstream Vera
  is a trademark of Bitstream, Inc.) and Copyright (c) 2006 by Tavmjong Bah
  (Arev); DejaVu changes are in the public domain. The Bitstream Vera and Arev
  licences are in that file, after the OFL.
- Intos CF Regular and Bold 2.01.1 (`OFL-IntosCF.txt`) and Intos Display CF
  Regular 2.01.1 (`OFL-IntosDisplayCF.txt`): Copyright 2026 The Intos CF
  Project Authors (Intos Display CF: The Intos Display CF Project Authors),
  Copyright 2013 The Intos Project Authors, Copyright 2016-2024 The Inter
  Project Authors (Intos modifications Copyright 2026 The Intos Project
  Authors), Copyright 2022 The Noto Project Authors (Noto Sans, Noto Sans
  Symbols and Symbols 2, Noto Sans Math), Copyright 2022 Google LLC, Copyright
  2015 The Mirza Project Authors, and the other fonts their licence files
  name (Arimo, and the Noto Sans fonts of other scripts their currency signs
  come from).
- Noto Symbols CF Regular 1.00.1 (`OFL-NotoSymbolsCF.txt`), also what the
  document view's Edit draws Word's symbols with: Copyright 2026 The Noto Symbols
  CF Project Authors, Copyright 2022 The Noto Project Authors (Noto Sans Math,
  Noto Sans Symbols, Noto Sans Symbols 2 and Noto Sans), Copyright 2022 Google
  LLC.
- The CF fonts are from [compatifont/compatifont](https://github.com/compatifont/compatifont)
  (`fonts/celeborn-cf/files`, `fonts/arimo-cf/files`, `fonts/tinos-cf/files`,
  `fonts/intos-cf/files`, `fonts/intos-display-cf/files`,
  `fonts/noto-symbols-cf/files`), the files F-Office names for Calibri, Arial,
  Times New Roman, Aptos, Aptos Display and the symbol fonts (Arimo CF, Tinos CF
  and Noto Symbols CF from its release v0.3.1), and ship unmodified. Carlito, Caladea and
  Liberation Mono ship as lossless WOFF2 repackagings of the published TTFs (no
  font data or names changed).

## dingbat-to-unicode's symbol tables in the pill.dev web client

The Unicode characters of the codes of Symbol, Webdings, Wingdings, Wingdings 2
and Wingdings 3 in `pill/client/app/src/deliverables/office/symbolFonts.ts` are
the table of [dingbat-to-unicode](https://github.com/mwilliamson/dingbat-to-unicode)
1.0.2, with three of Symbol's codes changed (said in that file), under the
BSD 2-Clause License:

```text
Copyright (c) 2021, Michael Williamson
All rights reserved.

Redistribution and use in source and binary forms, with or without
modification, are permitted provided that the following conditions are met:

1. Redistributions of source code must retain the above copyright notice, this
   list of conditions and the following disclaimer.
2. Redistributions in binary form must reproduce the above copyright notice,
   this list of conditions and the following disclaimer in the documentation
   and/or other materials provided with the distribution.

THIS SOFTWARE IS PROVIDED BY THE COPYRIGHT HOLDERS AND CONTRIBUTORS "AS IS" AND
ANY EXPRESS OR IMPLIED WARRANTIES, INCLUDING, BUT NOT LIMITED TO, THE IMPLIED
WARRANTIES OF MERCHANTABILITY AND FITNESS FOR A PARTICULAR PURPOSE ARE
DISCLAIMED. IN NO EVENT SHALL THE COPYRIGHT OWNER OR CONTRIBUTORS BE LIABLE FOR
ANY DIRECT, INDIRECT, INCIDENTAL, SPECIAL, EXEMPLARY, OR CONSEQUENTIAL DAMAGES
(INCLUDING, BUT NOT LIMITED TO, PROCUREMENT OF SUBSTITUTE GOODS OR SERVICES;
LOSS OF USE, DATA, OR PROFITS; OR BUSINESS INTERRUPTION) HOWEVER CAUSED AND
ON ANY THEORY OF LIABILITY, WHETHER IN CONTRACT, STRICT LIABILITY, OR TORT
(INCLUDING NEGLIGENCE OR OTHERWISE) ARISING IN ANY WAY OUT OF THE USE OF THIS
SOFTWARE, EVEN IF ADVISED OF THE POSSIBILITY OF SUCH DAMAGE.
```

## Darkline's PDF engine in `pill-pdf-wasm` (the pill.dev web client's PDF editor)

`pill/crates/pdf-wasm` (`pill-pdf-wasm`) links, unmodified, the `reader-ops` and
`reader-core` crates of [Darkline](https://github.com/anomalyco/darkline), and
through them `reader-3d`, at commit `735171a1166b1afcaf605198f13c81bdb2358478`,
pinned as a git dependency in `pill/crates/pdf-wasm/Cargo.toml` and
`pill/crates/pdf-wasm/Cargo.lock`. Darkline declares the license
`MIT OR Apache-2.0` for all of its crates (its workspace `Cargo.toml`); Pill uses
them under the MIT License, whose text (its `LICENSE-MIT`) is below. Nothing of Darkline's desktop app, its `rune` UI
toolkit or its GPU renderer (`vello`, `wgpu`) is built in.

The crates are built for WebAssembly into
`pill/client/app/src/deliverables/pdf/wasm/` (checksums in `SHA256SUMS` there),
which the web client loads in a worker of its own only when someone edits a PDF
or compares two revisions of one.

Darkline patches these crates.io crates (its `vendor/*.patch`, each fix commented
where it is made) and `pill-pdf-wasm` builds with its patched copies from the
same commit, through `[patch.crates-io]`:
`hayro-syntax`, `hayro-interpret`, `hayro-font`, `hayro-cmap`, `hayro-jpeg2000`
and `hayro-jbig2` ([LaurenzV/hayro](https://github.com/LaurenzV/hayro),
Copyright (c) The Hayro Authors, `MIT OR Apache-2.0`), `zune-jpeg`
([etemesi254/zune-image](https://github.com/etemesi254/zune-image),
`MIT OR Apache-2.0 OR Zlib`), and `vello_common` and `vello_cpu`
([linebender/vello](https://github.com/linebender/vello), Vello's CPU renderer,
Copyright the Vello Authors, `Apache-2.0 OR MIT`). `pill-pdf-wasm` builds `hayro-font` and
`hayro-cmap` with their data compiled in, so the WebAssembly carries:

- the fourteen standard PDF fonts' substitutes, Foxit's Type 1 fonts as PDFium
  ships them (`FoxitSans*`, `FoxitSerif*`, `FoxitFixed*`, `FoxitSymbol`,
  `FoxitDingbats`; original code Copyright 2014 Foxit Software Inc.), under
  PDFium's BSD-3-Clause license below;
- Adobe's CMap resources, under Adobe's BSD-3-Clause license below;
- the faces a form field's words are drawn in where the form's own font lacks
  them, a subset of which goes into the saved PDF: Liberation Sans Regular
  2.1.5, as below, and Vazirmatn Regular 33.003 (Copyright 2015 The Vazirmatn
  Project Authors,
  [rastikerdar/vazirmatn](https://github.com/rastikerdar/vazirmatn)). Each is
  the upstream TTF, unmodified but zlib-compressed, under the **SIL Open Font
  License 1.1**, whose texts are in `pill/crates/pdf-wasm/assets/`
  (`LICENSE-Liberation.txt`, `LICENSE-Vazirmatn.txt`) and ship in the app's
  `licenses/` under the same names.

The transitive crates linked into the WebAssembly, with their licenses, are
listed in `pill/docs/licenses.md`; none is under the GPL, the AGPL or the LGPL.
Stamps are drawn in twenty faces (Regular, Bold, Italic and Bold Italic of five
families), which the client keeps in
`pill/client/app/src/deliverables/pdf/wasm/fonts/` and fetches only the first
time a stamp is placed. Each is the upstream TTF, unmodified (no subsetting,
hinting and names intact) but zlib-compressed, under the **SIL Open Font License
1.1**; `pill/crates/pdf-wasm/assets/SOURCES.txt` has where each came from and
`pill/crates/pdf-wasm/scripts/pack-assets.py` its sha256. The licence texts sit
beside them and ship in the app's `licenses/`, and their notices read:

- Liberation Sans, Serif and Mono 2.1.5 (`LICENSE-Liberation.txt`), from
  [liberationfonts/liberation-fonts](https://github.com/liberationfonts/liberation-fonts):

  ```text
  Digitized data copyright (c) 2010 Google Corporation
  	with Reserved Font Arimo, Tinos and Cousine.
  Copyright (c) 2012 Red Hat, Inc.
  	with Reserved Font Name Liberation.
  ```

- Carlito (`LICENSE-Carlito.txt`), from
  [google/fonts](https://github.com/google/fonts/tree/main/ofl/carlito):

  ```text
  Copyright 2013 The Carlito Project Authors (https://github.com/googlefonts/carlito), with Reserved Font Name "Carlito"
  ```

- Caladea (`LICENSE-Caladea.txt`), which reserves no font name, from
  [google/fonts](https://github.com/google/fonts/tree/main/ofl/caladea):

  ```text
  Copyright 2012 The Caladea Project Authors (https://github.com/huertatipografica/Caladea)
  ```

Darkline's `LICENSE-MIT`:

```text
MIT License

Copyright (c) 2026 Anomaly

Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
SOFTWARE.
```

```text
Copyright 2014 PDFium Authors. All rights reserved.

Redistribution and use in source and binary forms, with or without
modification, are permitted provided that the following conditions are
met:

   * Redistributions of source code must retain the above copyright
notice, this list of conditions and the following disclaimer.
   * Redistributions in binary form must reproduce the above
copyright notice, this list of conditions and the following disclaimer
in the documentation and/or other materials provided with the
distribution.
   * Neither the name of Google Inc. nor the names of its
contributors may be used to endorse or promote products derived from
this software without specific prior written permission.

THIS SOFTWARE IS PROVIDED BY THE COPYRIGHT HOLDERS AND CONTRIBUTORS
"AS IS" AND ANY EXPRESS OR IMPLIED WARRANTIES, INCLUDING, BUT NOT
LIMITED TO, THE IMPLIED WARRANTIES OF MERCHANTABILITY AND FITNESS FOR
A PARTICULAR PURPOSE ARE DISCLAIMED. IN NO EVENT SHALL THE COPYRIGHT
OWNER OR CONTRIBUTORS BE LIABLE FOR ANY DIRECT, INDIRECT, INCIDENTAL,
SPECIAL, EXEMPLARY, OR CONSEQUENTIAL DAMAGES (INCLUDING, BUT NOT
LIMITED TO, PROCUREMENT OF SUBSTITUTE GOODS OR SERVICES; LOSS OF USE,
DATA, OR PROFITS; OR BUSINESS INTERRUPTION) HOWEVER CAUSED AND ON ANY
THEORY OF LIABILITY, WHETHER IN CONTRACT, STRICT LIABILITY, OR TORT
(INCLUDING NEGLIGENCE OR OTHERWISE) ARISING IN ANY WAY OUT OF THE USE
OF THIS SOFTWARE, EVEN IF ADVISED OF THE POSSIBILITY OF SUCH DAMAGE.
```

```text
Copyright 1990-2023 Adobe. All rights reserved.

Redistribution and use in source and binary forms, with or without
modification, are permitted provided that the following conditions are
met:

Redistributions of source code must retain the above copyright notice,
this list of conditions and the following disclaimer.

Redistributions in binary form must reproduce the above copyright
notice, this list of conditions and the following disclaimer in the
documentation and/or other materials provided with the distribution.

Neither the name of Adobe nor the names of its contributors may be
used to endorse or promote products derived from this software without
specific prior written permission.

THIS SOFTWARE IS PROVIDED BY THE COPYRIGHT HOLDERS AND CONTRIBUTORS
"AS IS" AND ANY EXPRESS OR IMPLIED WARRANTIES, INCLUDING, BUT NOT
LIMITED TO, THE IMPLIED WARRANTIES OF MERCHANTABILITY AND FITNESS FOR
A PARTICULAR PURPOSE ARE DISCLAIMED. IN NO EVENT SHALL THE COPYRIGHT
HOLDER OR CONTRIBUTORS BE LIABLE FOR ANY DIRECT, INDIRECT, INCIDENTAL,
SPECIAL, EXEMPLARY, OR CONSEQUENTIAL DAMAGES (INCLUDING, BUT NOT
LIMITED TO, PROCUREMENT OF SUBSTITUTE GOODS OR SERVICES; LOSS OF USE,
DATA, OR PROFITS; OR BUSINESS INTERRUPTION) HOWEVER CAUSED AND ON ANY
THEORY OF LIABILITY, WHETHER IN CONTRACT, STRICT LIABILITY, OR TORT
(INCLUDING NEGLIGENCE OR OTHERWISE) ARISING IN ANY WAY OUT OF THE USE
OF THIS SOFTWARE, EVEN IF ADVISED OF THE POSSIBILITY OF SUCH DAMAGE.
```

## PDF.js in the pill.dev web client

The pill.dev web client (`pill/client/app`) bundles
[PDF.js](https://github.com/mozilla/pdf.js) (`pdfjs-dist` 6.5.438, pinned exactly
in `pill/client/app/package-lock.json`) to draw PDF pages and their selectable
text (`pill/client/app/src/deliverables/adapters/PdfAdapter.tsx`), with its
worker built into the app's own files. It is used unmodified. PDF.js is
Copyright Mozilla Foundation and licensed under the Apache License, Version
2.0; its license is in the package's `LICENSE` and at
<http://www.apache.org/licenses/LICENSE-2.0>.

## d3-shape, NumberFlow and esm-env in the pill.dev web client

The pill.dev web client (`pill/client/app`) bundles three small libraries, unmodified
and pinned exactly in `pill/client/app/package-lock.json`, to draw structured cards
(`pill/client/app/src/cards2`). The same ones, but for d3-shape's rings, are in the card kit
built into `pill-hub` (`pill/crates/hub/src/cards/kit/kit.js`), which goes into a
mini-app's page made with it:

- [d3-shape](https://github.com/d3/d3-shape) (`d3-shape` 3.2.1, ISC) and the
  [d3-path](https://github.com/d3/d3-path) it needs (`d3-path` 3.1.1, ISC), for the
  lines, areas and rings of a card's plots.
- [NumberFlow](https://github.com/barvian/number-flow) (`number-flow` 0.6.2, MIT), for
  a card's figures, and the [esm-env](https://github.com/benmccann/esm-env) it needs
  (`esm-env` 1.2.2, MIT).

d3-shape is Copyright 2010-2026 Mike Bostock; d3-path is Copyright 2015-2026 Mike Bostock. The license
of both:

```
Permission to use, copy, modify, and/or distribute this software for any purpose
with or without fee is hereby granted, provided that the above copyright notice
and this permission notice appear in all copies.

THE SOFTWARE IS PROVIDED "AS IS" AND THE AUTHOR DISCLAIMS ALL WARRANTIES WITH
REGARD TO THIS SOFTWARE INCLUDING ALL IMPLIED WARRANTIES OF MERCHANTABILITY AND
FITNESS. IN NO EVENT SHALL THE AUTHOR BE LIABLE FOR ANY SPECIAL, DIRECT,
INDIRECT, OR CONSEQUENTIAL DAMAGES OR ANY DAMAGES WHATSOEVER RESULTING FROM LOSS
OF USE, DATA OR PROFITS, WHETHER IN AN ACTION OF CONTRACT, NEGLIGENCE OR OTHER
TORTIOUS ACTION, ARISING OUT OF OR IN CONNECTION WITH THE USE OR PERFORMANCE OF
THIS SOFTWARE.
```

NumberFlow's license:

```
MIT License

Copyright (c) 2024 Maxwell Barvian

Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
SOFTWARE.
```

esm-env's license:

```
Copyright 2022 Benjamin McCann

Permission is hereby granted, free of charge, to any person obtaining a copy of this software and associated documentation files (the “Software”), to deal in the Software without restriction, including without limitation the rights to use, copy, modify, merge, publish, distribute, sublicense, and/or sell copies of the Software, and to permit persons to whom the Software is furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED “AS IS”, WITHOUT WARRANTY OF ANY KIND, EXPRESS OR IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY, FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM, OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE SOFTWARE.
```

## textglide in the pill.dev web client

The pill.dev web client bundles [textglide](https://github.com/exezbcz/textglide)
(`textglide` 0.1.1, MIT, pinned exactly in `pill/client/app/package-lock.json`),
unmodified, to choose words on a PDF page with a mouse or a trackpad
(`pill/client/app/src/deliverables/adapters/pdfWords.ts`), loaded only when a PDF
opens where one is present. Its license:

```
MIT License

Copyright (c) 2026 Ondřej Pulc

Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
SOFTWARE.
```

## qr in the pill.dev web client

The pill.dev web client bundles [qr](https://github.com/paulmillr/qr) (`qr` 0.7.2,
`MIT OR Apache-2.0`, used under MIT, pinned exactly in
`pill/client/app/package-lock.json`), unmodified, to read a pairing code from the
camera's picture on the sign-in page of a browser with no reader of its own
(`pill/client/app/src/home/qrDecode.ts`). Only its decoder ships, loaded only when
a scan is started. Its license:

```
The MIT License (MIT)

Copyright (c) 2023 Paul Miller (https://paulmillr.com)

Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the “Software”), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in
all copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED “AS IS”, WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN
THE SOFTWARE.
```

## IronCalc and office-engine in the pill.dev web client

The pill.dev web client bundles [IronCalc](https://github.com/ironcalc/IronCalc)
(`@ironcalc/wasm-xlsx` 0.9.1, `MIT OR Apache-2.0`, used under MIT) to recalculate
spreadsheet formulas, and office-engine (`@p10node/office-engine` 0.23.1, MIT) to
draw spreadsheets, presentation slides and a document's text as it is edited, both
pinned exactly in `pill/client/app/package-lock.json`, unmodified, each loaded in a worker of
its own only when an Office file needs it. Their licenses are in the published
packages, as are the notices of IronCalc's Rust dependencies
(`THIRD-PARTY-NOTICES.md`). IronCalc's WebAssembly carries locale data derived from
the Unicode Common Locale Data Repository (`cldr-json` 48.2.0) under the Unicode
License v3 (also `licenses/LICENSE-Unicode-3.0.txt` in the app), whose notice, as
IronCalc gives it, reads:

~~~~text
UNICODE LICENSE V3

COPYRIGHT AND PERMISSION NOTICE

Copyright © 2015-2024 Unicode, Inc.

NOTICE TO USER: Carefully read the following legal agreement. BY
DOWNLOADING, INSTALLING, COPYING OR OTHERWISE USING DATA FILES, AND/OR
SOFTWARE, YOU UNEQUIVOCALLY ACCEPT, AND AGREE TO BE BOUND BY, ALL OF THE
TERMS AND CONDITIONS OF THIS AGREEMENT. IF YOU DO NOT AGREE, DO NOT
DOWNLOAD, INSTALL, COPY, DISTRIBUTE OR USE THE DATA FILES OR SOFTWARE.

Permission is hereby granted, free of charge, to any person obtaining a
copy of data files and any associated documentation (the "Data Files") or
software and any associated documentation (the "Software") to deal in the
Data Files or Software without restriction, including without limitation
the rights to use, copy, modify, merge, publish, distribute, and/or sell
copies of the Data Files or Software, and to permit persons to whom the
Data Files or Software are furnished to do so, provided that either (a)
this copyright and permission notice appear with all copies of the Data
Files or Software, or (b) this copyright and permission notice appear in
associated Documentation.

THE DATA FILES AND SOFTWARE ARE PROVIDED "AS IS", WITHOUT WARRANTY OF ANY
KIND, EXPRESS OR IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF
MERCHANTABILITY, FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT OF
THIRD PARTY RIGHTS.

IN NO EVENT SHALL THE COPYRIGHT HOLDER OR HOLDERS INCLUDED IN THIS NOTICE
BE LIABLE FOR ANY CLAIM, OR ANY SPECIAL INDIRECT OR CONSEQUENTIAL DAMAGES,
OR ANY DAMAGES WHATSOEVER RESULTING FROM LOSS OF USE, DATA OR PROFITS,
WHETHER IN AN ACTION OF CONTRACT, NEGLIGENCE OR OTHER TORTIOUS ACTION,
ARISING OUT OF OR IN CONNECTION WITH THE USE OR PERFORMANCE OF THE DATA
FILES OR SOFTWARE.

Except as contained in this notice, the name of a copyright holder shall
not be used in advertising or otherwise to promote the sale, use or other
dealings in these Data Files or Software without prior written
authorization of the copyright holder.

SPDX-License-Identifier: Unicode-3.0
~~~~

## Capacitor in the pill.dev iOS and Android apps

The iOS and Android apps (`pill/mobile`) are built on
[Capacitor](https://github.com/ionic-team/capacitor): the iOS app bundles
`@capacitor/ios` 9.2.1, and the Android app (both its `play` and `foss` builds)
`@capacitor/android` 9.2.1, unmodified, as pinned in
`pill/mobile/package-lock.json`. The Apache Cordova sources in those packages are
not built into either app.
Capacitor is licensed under the MIT License:

~~~~text
MIT License

Copyright (c) 2017-present Drifty Co.

Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
SOFTWARE.
~~~~

Three files of `@capacitor/android` say they come from elsewhere:

- `UriMatcher.java`, Copyright (C) 2006 The Android Open Source Project, and
  `WebViewLocalServer.java`, Copyright 2015 Google Inc., both licensed under the
  Apache License, Version 2.0 (`licenses/LICENSE-Apache-2.0.txt` in the app);
- `AndroidProtocolHandler.java`, Copyright 2012 The Chromium Authors, under
  Chromium's BSD 3-Clause License:

~~~~text
Copyright 2015 The Chromium Authors

Redistribution and use in source and binary forms, with or without
modification, are permitted provided that the following conditions are
met:

   * Redistributions of source code must retain the above copyright
notice, this list of conditions and the following disclaimer.
   * Redistributions in binary form must reproduce the above
copyright notice, this list of conditions and the following disclaimer
in the documentation and/or other materials provided with the
distribution.
   * Neither the name of Google LLC nor the names of its
contributors may be used to endorse or promote products derived from
this software without specific prior written permission.

THIS SOFTWARE IS PROVIDED BY THE COPYRIGHT HOLDERS AND CONTRIBUTORS
"AS IS" AND ANY EXPRESS OR IMPLIED WARRANTIES, INCLUDING, BUT NOT
LIMITED TO, THE IMPLIED WARRANTIES OF MERCHANTABILITY AND FITNESS FOR
A PARTICULAR PURPOSE ARE DISCLAIMED. IN NO EVENT SHALL THE COPYRIGHT
OWNER OR CONTRIBUTORS BE LIABLE FOR ANY DIRECT, INDIRECT, INCIDENTAL,
SPECIAL, EXEMPLARY, OR CONSEQUENTIAL DAMAGES (INCLUDING, BUT NOT
LIMITED TO, PROCUREMENT OF SUBSTITUTE GOODS OR SERVICES; LOSS OF USE,
DATA, OR PROFITS; OR BUSINESS INTERRUPTION) HOWEVER CAUSED AND ON ANY
THEORY OF LIABILITY, WHETHER IN CONTRACT, STRICT LIABILITY, OR TORT
(INCLUDING NEGLIGENCE OR OTHERWISE) ARISING IN ANY WAY OUT OF THE USE
OF THIS SOFTWARE, EVEN IF ADVISED OF THE POSSIBILITY OF SUCH DAMAGE.
~~~~

Its `FileUtils.java` has portions of
[react-native-image-crop-picker](https://github.com/ivpusic/react-native-image-crop-picker),
under the MIT License:

~~~~text
Portions adopted from react-native-image-crop-picker

MIT License

Copyright (c) 2017 Ivan Pusic

Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
SOFTWARE.
~~~~

## AndroidX in the pill.dev Android app

The Android app (`pill/mobile/android`, both its `play` and `foss` builds)
bundles these [AndroidX](https://developer.android.com/jetpack/androidx)
libraries, unmodified, each pinned in `pill/mobile/android/variables.gradle` or
`pill/mobile/android/app/build.gradle.kts`:

- `androidx.activity:activity` 1.13.0, `androidx.appcompat:appcompat` 1.8.0,
  `androidx.coordinatorlayout:coordinatorlayout` 1.3.0,
  `androidx.core:core` 1.19.1, `androidx.core:core-splashscreen` 1.2.0 and
  `androidx.fragment:fragment` 1.9.1, for the app's own window and screens;
- `androidx.webkit:webkit` 1.17.1, `androidx.window:window` 1.5.1 and
  `androidx.window:window-java` 1.5.1, which Capacitor uses;
- `androidx.biometric:biometric` 1.4.0, to ask for a fingerprint or face;
- `androidx.browser:browser` 1.10.0, to open a sign-in page in a Custom Tab;
- CameraX (`androidx.camera:camera-camera2` 1.7.0,
  `androidx.camera:camera-lifecycle` 1.7.0 and `androidx.camera:camera-view`
  1.7.0), to scan a QR code;
- `androidx.work:work-runtime-ktx` 2.10.1, to catch up in the background;
- Glance (`androidx.glance:glance-appwidget` 1.2.0), for the home screen
  widgets.

They, and the other AndroidX libraries they bring in, are Copyright The Android
Open Source Project
([source](https://android.googlesource.com/platform/frameworks/support)) and
licensed under the Apache License, Version 2.0
(`licenses/LICENSE-Apache-2.0.txt` in the app), but for the two parts below.
None carries a `NOTICE` file.

CameraX's `androidx.camera:camera-core` has
[libyuv](https://chromium.googlesource.com/libyuv/libyuv/) compiled in, under the
BSD 3-Clause License:

~~~~text
Copyright 2011 The LibYuv Project Authors. All rights reserved.

Redistribution and use in source and binary forms, with or without
modification, are permitted provided that the following conditions are
met:

  * Redistributions of source code must retain the above copyright
    notice, this list of conditions and the following disclaimer.

  * Redistributions in binary form must reproduce the above copyright
    notice, this list of conditions and the following disclaimer in
    the documentation and/or other materials provided with the
    distribution.

  * Neither the name of Google nor the names of its contributors may
    be used to endorse or promote products derived from this software
    without specific prior written permission.

THIS SOFTWARE IS PROVIDED BY THE COPYRIGHT HOLDERS AND CONTRIBUTORS
"AS IS" AND ANY EXPRESS OR IMPLIED WARRANTIES, INCLUDING, BUT NOT
LIMITED TO, THE IMPLIED WARRANTIES OF MERCHANTABILITY AND FITNESS FOR
A PARTICULAR PURPOSE ARE DISCLAIMED. IN NO EVENT SHALL THE COPYRIGHT
HOLDER OR CONTRIBUTORS BE LIABLE FOR ANY DIRECT, INDIRECT, INCIDENTAL,
SPECIAL, EXEMPLARY, OR CONSEQUENTIAL DAMAGES (INCLUDING, BUT NOT
LIMITED TO, PROCUREMENT OF SUBSTITUTE GOODS OR SERVICES; LOSS OF USE,
DATA, OR PROFITS; OR BUSINESS INTERRUPTION) HOWEVER CAUSED AND ON ANY
THEORY OF LIABILITY, WHETHER IN CONTRACT, STRICT LIABILITY, OR TORT
(INCLUDING NEGLIGENCE OR OTHERWISE) ARISING IN ANY WAY OUT OF THE USE
OF THIS SOFTWARE, EVEN IF ADVISED OF THE POSSIBILITY OF SUCH DAMAGE.
~~~~

Glance, and the DataStore library it brings in, each hold a copy of
[Protocol Buffers](https://github.com/protocolbuffers/protobuf)' Java runtime
under a package name of their own, under the BSD 3-Clause License:

~~~~text
Copyright 2008 Google Inc.  All rights reserved.

Redistribution and use in source and binary forms, with or without
modification, are permitted provided that the following conditions are
met:

    * Redistributions of source code must retain the above copyright
notice, this list of conditions and the following disclaimer.
    * Redistributions in binary form must reproduce the above
copyright notice, this list of conditions and the following disclaimer
in the documentation and/or other materials provided with the
distribution.
    * Neither the name of Google Inc. nor the names of its
contributors may be used to endorse or promote products derived from
this software without specific prior written permission.

THIS SOFTWARE IS PROVIDED BY THE COPYRIGHT HOLDERS AND CONTRIBUTORS
"AS IS" AND ANY EXPRESS OR IMPLIED WARRANTIES, INCLUDING, BUT NOT
LIMITED TO, THE IMPLIED WARRANTIES OF MERCHANTABILITY AND FITNESS FOR
A PARTICULAR PURPOSE ARE DISCLAIMED. IN NO EVENT SHALL THE COPYRIGHT
OWNER OR CONTRIBUTORS BE LIABLE FOR ANY DIRECT, INDIRECT, INCIDENTAL,
SPECIAL, EXEMPLARY, OR CONSEQUENTIAL DAMAGES (INCLUDING, BUT NOT
LIMITED TO, PROCUREMENT OF SUBSTITUTE GOODS OR SERVICES; LOSS OF USE,
DATA, OR PROFITS; OR BUSINESS INTERRUPTION) HOWEVER CAUSED AND ON ANY
THEORY OF LIABILITY, WHETHER IN CONTRACT, STRICT LIABILITY, OR TORT
(INCLUDING NEGLIGENCE OR OTHERWISE) ARISING IN ANY WAY OUT OF THE USE
OF THIS SOFTWARE, EVEN IF ADVISED OF THE POSSIBILITY OF SUCH DAMAGE.

Code generated by the Protocol Buffer compiler is owned by the owner
of the input file used when generating it.  This code is not
standalone and requires a support library to be linked with it.  This
support library is itself covered by the above license.
~~~~

## ZXing in the pill.dev Android app

The Android app (both its `play` and `foss` builds) bundles, unmodified,
[ZXing](https://github.com/zxing/zxing) `com.google.zxing:core` 3.5.4, pinned in
`pill/mobile/android/variables.gradle`, to read a QR code on the device. It is
Copyright the ZXing authors and licensed under the Apache License, Version 2.0
(`licenses/LICENSE-Apache-2.0.txt` in the app). The published library carries no
`NOTICE` file; the one in ZXing's repository at the tag `zxing-3.5.4` reads:

~~~~text
--------------------------------------------------------------------------------
NOTICES FOR BARCODE4J
--------------------------------------------------------------------------------

Barcode4J
Copyright 2002-2010 Jeremias Märki
Copyright 2005-2006 Dietmar Bürkle

Portions of this software were contributed under section 5 of the
Apache License. Contributors are listed under:
http://barcode4j.sourceforge.net/contributors.html

--------------------------------------------------------------------------------
NOTICES FOR JCOMMANDER
--------------------------------------------------------------------------------

Copyright 2010 Cedric Beust cedric@beust.com
~~~~

## Tink in the pill.dev Android app

The Android app (both its `play` and `foss` builds) bundles, unmodified,
[Tink](https://github.com/tink-crypto/tink-java)
`com.google.crypto.tink:tink-android` 1.24.0, pinned in
`pill/mobile/android/variables.gradle`, to open sealed push messages and, in the
`play` build, to check a release's signature. It is Copyright Google LLC and
licensed under the Apache License, Version 2.0 (`licenses/LICENSE-Apache-2.0.txt`
in the app). Neither the library nor its repository has a `NOTICE` file.

Tink holds a copy of Protocol Buffers' Java runtime under a package name of its
own (`com.google.crypto.tink.shaded.protobuf`), under the BSD 3-Clause License
given in full under "AndroidX in the pill.dev Android app" above.

## Kotlin and its libraries in the pill.dev Android app

The Android app (both its `play` and `foss` builds) bundles, unmodified,
[kotlinx.coroutines](https://github.com/Kotlin/kotlinx.coroutines)
`org.jetbrains.kotlinx:kotlinx-coroutines-android` 1.11.0, pinned in
`pill/mobile/android/variables.gradle`, with the coroutines core, and Kotlin's
[standard library](https://github.com/JetBrains/kotlin). AndroidX brings in
[kotlinx.serialization](https://github.com/Kotlin/kotlinx.serialization)'s core
and [atomicfu](https://github.com/Kotlin/kotlinx.atomicfu), and the standard
library [JetBrains' annotations](https://github.com/JetBrains/java-annotations).
The `play` build also has `org.jetbrains.kotlinx:kotlinx-coroutines-play-services`
and Kotlin's Parcelize and Android extensions runtimes.

All are Copyright JetBrains s.r.o. and contributors and licensed under the Apache
License, Version 2.0 (`licenses/LICENSE-Apache-2.0.txt` in the app). The published
libraries carry no `NOTICE` file; those in the repositories of four of them read,
for kotlinx.coroutines at the tag `1.11.0`:

~~~~text
=========================================================================
==  NOTICE file corresponding to the section 4 d of                    ==
==  the Apache License, Version 2.0,                                   ==
==  in this case for the kotlinx.coroutines library.                   ==
=========================================================================

kotlinx.coroutines library.
Copyright 2016-2025 JetBrains s.r.o and contributors
~~~~

for Kotlin at the tag `v2.2.21`:

~~~~text
   =========================================================================
   ==  NOTICE file corresponding to the section 4 d of                    ==
   ==  the Apache License, Version 2.0,                                   ==
   ==  in this case for the Kotlin Compiler distribution.                 ==
   =========================================================================

   Kotlin Compiler
   Copyright 2010-2024 JetBrains s.r.o and respective authors and developers
~~~~

for kotlinx.serialization at the tag `v1.7.3`:

~~~~text
   =========================================================================
   ==  NOTICE file corresponding to the section 4 d of                    ==
   ==  the Apache License, Version 2.0,                                   ==
   ==  in this case for the kotlix.serialization library.                 ==
   =========================================================================

   kotlinx.serialization library.
   Copyright 2017-2019 JetBrains s.r.o and respective authors and developers
~~~~

and for atomicfu at the tag `0.28.0`:

~~~~text
   =========================================================================
   ==  NOTICE file corresponding to the section 4 d of                    ==
   ==  the Apache License, Version 2.0,                                   ==
   ==  in this case for the kotlix.atomicfu library.                      ==
   =========================================================================

   kotlinx.atoimcfu library.
   Copyright 2017 JetBrains s.r.o and respective authors and developers
~~~~

## OkHttp in the pill.dev Android app

The Android app's `play` build bundles, unmodified,
[OkHttp](https://github.com/lysine-dev/okhttp) `com.squareup.okhttp3:okhttp`
5.5.1, pinned in `pill/mobile/android/variables.gradle`, to fetch in-app updates,
and [Okio](https://github.com/lysine-dev/okio), which OkHttp and AndroidX's
DataStore use. The `foss` build has neither. Both are licensed under the Apache
License, Version 2.0 (`licenses/LICENSE-Apache-2.0.txt` in the app), and neither
library carries a `NOTICE` file.

OkHttp's `PublicSuffixDatabase.list` is compiled from the
[Public Suffix List](https://publicsuffix.org/), licensed under the
[Mozilla Public License, version 2.0](https://mozilla.org/MPL/2.0/). Its source
form is available at <https://publicsuffix.org/list/public_suffix_list.dat>.

## Firebase and Google Play services in the pill.dev Android app

The Android app's `play` build bundles, unmodified, Firebase Cloud Messaging, for
push: `com.google.firebase:firebase-messaging` at the version
`com.google.firebase:firebase-bom` 35.3.0 gives, which is pinned in
`pill/mobile/android/variables.gradle`. The `foss` build has none of what this
section names.

- The [Firebase Android SDK](https://github.com/firebase/firebase-android-sdk)'s
  libraries that Messaging brings in (`com.google.firebase:firebase-*`), but for
  the two below, and Google's data transport
  (`com.google.android.datatransport:transport-*`) are Copyright Google LLC and
  licensed under the Apache License, Version 2.0
  (`licenses/LICENSE-Apache-2.0.txt` in the app). None carries a `NOTICE` file.
- Google Play services' client libraries
  (`com.google.android.gms:play-services-base`, `play-services-basement`,
  `play-services-cloud-messaging`, `play-services-stats` and
  `play-services-tasks`), `com.google.firebase:firebase-iid-interop` and
  `com.google.firebase:firebase-measurement-connector` are Google's, not open
  source, under the
  [Android Software Development Kit License](https://developer.android.com/studio/terms.html).
- Google Play's in-app review library, for Google Play's own rating sheet:
  `com.google.android.play:review` 2.0.2, pinned in
  `pill/mobile/android/variables.gradle`, and `com.google.android.play:core-common`
  2.0.4, which it brings in. They are Google's, not open source, under the
  [Play Core Software Development Kit Terms of Service](https://developer.android.com/guide/playcore/license).

The libraries of those last two groups name the open source in them in a
`third_party_licenses.txt` of their own, inside each library as
[Google's Maven repository](https://maven.google.com/) has it. Most of it is
under the Apache License, Version 2.0. Protocol Buffers is under the BSD
3-Clause License given in full under "AndroidX in the pill.dev Android app"
above, and the Checker Framework's annotations under the MIT License given in
full in the next section. The entries for Kotlin and J2ObjC also hold the
licenses of what those projects carry. Animal Sniffer is under the MIT License:

~~~~text
The MIT License

Copyright (c) 2008 Kohsuke Kawaguchi and codehaus.org.

Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in
all copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN
THE SOFTWARE.
~~~~

and JSR 305's annotations under the BSD 3-Clause License:

~~~~text
Copyright (c) 2007-2009, JSR305 expert group
All rights reserved.

http://www.opensource.org/licenses/bsd-license.php

Redistribution and use in source and binary forms, with or without
modification, are permitted provided that the following conditions are met:

    * Redistributions of source code must retain the above copyright notice,
      this list of conditions and the following disclaimer.
    * Redistributions in binary form must reproduce the above copyright notice,
      this list of conditions and the following disclaimer in the documentation
      and/or other materials provided with the distribution.
    * Neither the name of the JSR305 expert group nor the names of its
      contributors may be used to endorse or promote products derived from
      this software without specific prior written permission.

THIS SOFTWARE IS PROVIDED BY THE COPYRIGHT HOLDERS AND CONTRIBUTORS "AS IS"
AND ANY EXPRESS OR IMPLIED WARRANTIES, INCLUDING, BUT NOT LIMITED TO,
THE IMPLIED WARRANTIES OF MERCHANTABILITY AND FITNESS FOR A PARTICULAR PURPOSE
ARE DISCLAIMED. IN NO EVENT SHALL THE COPYRIGHT OWNER OR CONTRIBUTORS BE
LIABLE FOR ANY DIRECT, INDIRECT, INCIDENTAL, SPECIAL, EXEMPLARY, OR
CONSEQUENTIAL DAMAGES (INCLUDING, BUT NOT LIMITED TO, PROCUREMENT OF
SUBSTITUTE GOODS OR SERVICES; LOSS OF USE, DATA, OR PROFITS; OR BUSINESS
INTERRUPTION) HOWEVER CAUSED AND ON ANY THEORY OF LIABILITY, WHETHER IN
CONTRACT, STRICT LIABILITY, OR TORT (INCLUDING NEGLIGENCE OR OTHERWISE)
ARISING IN ANY WAY OUT OF THE USE OF THIS SOFTWARE, EVEN IF ADVISED OF THE
POSSIBILITY OF SUCH DAMAGE.
~~~~

## Other libraries in the pill.dev Android app

The libraries above bring these into the Android app (both its `play` and `foss`
builds), unmodified:

- [Gson](https://github.com/google/gson) (`com.google.code.gson:gson`), for Tink;
- [Guava](https://github.com/google/guava) (`com.google.guava:guava`, with
  `failureaccess` and `listenablefuture`), for CameraX;
- [Dagger](https://github.com/google/dagger) (`com.google.dagger:dagger`), with
  `javax.inject:javax.inject` and `jakarta.inject:jakarta.inject-api`, for
  CameraX;
- annotations alone: `com.google.auto.value:auto-value-annotations`,
  `com.google.code.findbugs:jsr305`,
  `com.google.errorprone:error_prone_annotations`,
  `com.google.j2objc:j2objc-annotations`, `org.jspecify:jspecify` and
  `org.checkerframework:checker-qual`.

All but the last are licensed under the Apache License, Version 2.0
(`licenses/LICENSE-Apache-2.0.txt` in the app). Guava also holds data compiled
from the [Public Suffix List](https://publicsuffix.org/), licensed under the
[Mozilla Public License, version 2.0](https://mozilla.org/MPL/2.0/); its source
form is available at <https://publicsuffix.org/list/public_suffix_list.dat>.

`jakarta.inject:jakarta.inject-api` alone carries a `NOTICE` file:

~~~~text
# Notices for Eclipse Jakarta Dependency Injection

This content is produced and maintained by the Eclipse Jakarta Dependency Injection project.

* Project home: https://projects.eclipse.org/projects/cdi.batch

## Trademarks

Jakarta Dependency Injection is a trademark of the Eclipse Foundation.

## Copyright

All content is the property of the respective authors or their employers. For
more information regarding authorship of content, please consult the listed
source code repository logs.

## Declared Project Licenses

This program and the accompanying materials are made available under the terms
of the Apache License, Version 2.0 which is available at
https://www.apache.org/licenses/LICENSE-2.0.

SPDX-License-Identifier: Apache-2.0

## Source Code

The project maintains the following source code repositories:

https://github.com/eclipse-ee4j/injection-api
https://github.com/eclipse-ee4j/injection-spec
https://github.com/eclipse-ee4j/injection-tck

## Third-party Content

This project leverages the following third party content.

None

## Cryptography

None
~~~~

`org.checkerframework:checker-qual` is under the MIT License:

~~~~text
Checker Framework qualifiers
Copyright 2004-present by the Checker Framework developers

MIT License:

Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in
all copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN
THE SOFTWARE.
~~~~

## libkrun and the Isolated VM's guest image

The Isolated VM's helper `pill-vm-krun` (`pill/crates/node/vm/krun`) links
[libkrun](https://github.com/libkrun/libkrun), Apache-2.0, at the version and
commit pinned in `pill/crates/node/vm/krun/libkrun.lock`, modified by the
patches in `pill/crates/node/vm/krun/patches` (`libkrun.sh` applies them; each
says what it changes and why) and built with block and network devices.
Release tarballs and the desktop app ship it as `lib/libkrun.so.1` /
`libkrun.1.dylib` with `LICENSE-libkrun` and `NOTICE-libkrun` (which names the
modification) beside it. On Windows it is libkrun 2.0.0
(`pill/crates/node/vm/krun/libkrun-windows.lock`), modified by patch 0002 and
those in `patches/windows` and built by `build-windows.sh`, shipped as
`krun.dll` with the same two files. The `libkrunfw.dll` beside it is Pill's own
code (`pill/crates/node/vm/krun/krunfw`, MIT), not libkrunfw: it holds no
kernel, and reads the guest image's when a VM starts.

Each VM's network process `pill-vm-net` (`pill/crates/node/vm/net`) is built
from [gvisor-tap-vsock](https://github.com/containers/gvisor-tap-vsock) and
[gVisor](https://gvisor.dev) (Apache-2.0), linked unmodified, with the modules
pinned in `pill/crates/node/vm/net/go.sum` (Apache-2.0, BSD-3-Clause, MIT).
Its gateway's DHCP and DNS servers, network stack setup and the stack's
Windows clock (read from QueryPerformanceCounter)
(`pill/crates/node/vm/net/internal/vnet`) are adapted from gvisor-tap-vsock
(Apache-2.0), with modifications; each adapted file says so and what it
changed. Every module linked into it, with its license text, is in
`LICENSES-pill-vm-net.txt`, shipped beside it.

The guest image (`pill-vm-image-v<version>-linux-<arch>.tar.gz`) is not part
of pill's programs; the VMs boot it. It holds a Linux kernel (GPL-2.0-only,
the kernel.org release pinned in `pill/crates/node/vm/image/kernel/kernel.lock`,
unpatched, built with `config-<arch>`, which started from
[libkrunfw](https://github.com/libkrun/libkrunfw)'s config), Debian packages
(unmodified, each under its own license, kept in the image as
`/usr/share/doc/<package>/copyright`; versions pinned in
`pill/crates/node/vm/image/packages.lock.<arch>`) and
[Node.js](https://nodejs.org) (MIT, and the licenses of what it bundles, kept
in the image as `/usr/share/doc/nodejs/LICENSE`; its makers' build, pinned in
`pill/crates/node/vm/image/debian.lock`). Each release publishes
`pill-vm-source-v<version>-linux-<arch>.json`, naming the exact sources, and
the image carries `kernel-source.json` and `rootfs-source.json`.

## Cua Driver (built-in computer use)

Release tarballs and the desktop app ship [Cua Driver](https://github.com/trycua/cua)
(`cua-driver`), the `cua-driver-rs` release of
[trycua/cua](https://github.com/trycua/cua) pinned in
`pill/packaging/cua-driver.json` (version, asset, size and SHA-256 for each
target, checked before a byte ships by `pill/scripts/sync-cua-driver.sh`).
The binary is upstream's, unmodified; on macOS it is re-signed with
pill.dev's Developer ID (`pill/scripts/macos-sign.sh`). It is a separate
program that `pill-node` runs, not linked into pill.dev.

Cua Driver is licensed under the [MIT License](https://github.com/trycua/cua/blob/main/LICENSE.md):

> Copyright (c) 2025 Cua AI, Inc.

Its license is kept at `pill/packaging/cua-driver.LICENSE` and shipped as
`LICENSE-cua-driver` (`cua/` in tarballs, installed to `share/pill/cua/`;
`Pill.app/Contents/Resources`; `/usr/share/doc/pill` in the Linux packages).
The program itself goes in a folder of pill.dev's own (`share/pill/cua/`,
`Pill.app/Contents/Helpers`, `/usr/lib/pill`), never on `PATH`.

Upstream's third-party notice is kept verbatim at
`pill/packaging/cua-driver.THIRD_PARTY_NOTICES.md` and shipped beside the
license as `THIRD_PARTY_NOTICES-cua-driver.md`. It covers what upstream's
binaries contain besides Cua Driver's own code, each under its own license,
with its license text or where to find it:

| Component | License | In |
| --- | --- | --- |
| Code from trope-cua, Interface-Agent, yabai, T3 Code | MIT | per target (see upstream notice) |
| [Inter](https://github.com/rsms/inter) typeface 4.001 (the agent cursor's session badge) | OFL-1.1 | all targets |
| Wayland client bindings from `virtual-keyboard-unstable-v1` | MIT | Linux |
| Wayland client bindings from [`hyprland-toplevel-export-v1`](https://github.com/hyprwm/hyprland-protocols) | BSD-3-Clause | Linux |
| Wayland client bindings from KDE [plasma-wayland-protocols](https://invent.kde.org/libraries/plasma-wayland-protocols)' `keystate.xml` (`org_kde_kwin_keystate`) | LGPL-2.1-or-later | Linux |
| `uniffi`, `uniffi_core`, `uniffi_pipeline` 0.31.0, unmodified, statically linked | MPL-2.0 | all targets |
| `option-ext` 0.2.0, unmodified, statically linked | MPL-2.0 | Linux |

The protocol definitions are vendored unmodified upstream. The MPL-2.0
crates' source is on crates.io at the versions listed
([uniffi](https://crates.io/crates/uniffi/0.31.0),
[uniffi_core](https://crates.io/crates/uniffi_core/0.31.0),
[uniffi_pipeline](https://crates.io/crates/uniffi_pipeline/0.31.0),
[option-ext](https://crates.io/crates/option-ext/0.2.0)) and upstream
([mozilla/uniffi-rs](https://github.com/mozilla/uniffi-rs),
[soc/option-ext](https://github.com/soc/option-ext)).
The complete source of each pinned release, the vendored protocol
definitions included, is the matching `cua-driver-rs-v<version>` tag of
[trycua/cua](https://github.com/trycua/cua) (`libs/cua-driver/rust`).

Upstream's release archives also hold `cua_driver_node_runtime.node`, a
Node.js runtime under the MPL-2.0 that includes libffi (MIT). pill.dev does
not extract or ship it: only `cua-driver` is taken from the archive.

`pill/scripts/sync-cua-driver.sh --update` fails when upstream's licence or
notices change at a new release, until a person has read the change
(`--accept-license-change`).

Cua Driver's optional Cua Perception extension, which includes an
AGPL-3.0-only detector model, is a separate upstream download and is not
shipped by pill.dev.

## libgit2 and LibXDiff (compiled into the engine and `pill-node`)

The engine (`crates/engine`) and every `pill-node` compile in
[libgit2](https://libgit2.org) 1.9.7, reached through `fff-search` 0.12.1 →
`git2` 0.21 (feature `vendored-libgit2`) → `libgit2-sys` 0.18.8+1.9.7. It is
statically linked, unmodified, into `pill-node` in every release tarball and in
the desktop app.

- **libgit2** is licensed under the GNU General Public License, version 2 only,
  with the libgit2 linking exception, which allows linking the compiled
  library into a program under any license.
- **LibXDiff** (`deps/xdiff`, the diff engine libgit2 always compiles in) is
  licensed under the GNU Lesser General Public License, version 2.1 or later.
- libgit2 also bundles code under other licenses (PCRE2, BSD-3-Clause; the
  SHA-1 collision detection code, MIT; llhttp, MIT; and others listed below).
  Which of them a build compiles depends on the target. Its `deps/winhttp`
  (LGPL-2.1-or-later) is in none, Windows' included: only its HTTPS transport
  takes it, which pill builds without.

The source is exactly libgit2 1.9.7 as vendored by
[`libgit2-sys` 0.18.8+1.9.7](https://crates.io/crates/libgit2-sys/0.18.8+1.9.7)
on crates.io (the crate's `libgit2/` folder; its SHA-256,
`7f7c568b25d7489bc3fb2988ed69ab111d2944d2f5fec3d5c987fe545ea97b50`, is pinned
in `Cargo.lock` and `pill/crates/node/Cargo.lock`), and upstream at
[libgit2 v1.9.7](https://github.com/libgit2/libgit2/tree/v1.9.7). Pill
Technologies OÜ will also provide it on request at `legal@pill.dev` (see the
Three-Year Written Offer below and `notices/WRITTEN_OFFER.txt`). What is made
for Windows also carries a written offer of source (`notices/WRITTEN_OFFER.txt`
in the desktop app, `WRITTEN_OFFER.txt` in the release tarball).

libgit2's `COPYING`, reproduced in full below, holds the GPL-2.0 text, the
linking exception, the LGPL-2.1 text that covers LibXDiff and the licenses of
everything else it bundles:

```text
 libgit2 is Copyright (C) the libgit2 contributors,
 unless otherwise stated. See the AUTHORS file for details.

 Note that the only valid version of the GPL as far as this project
 is concerned is _this_ particular version of the license (ie v2, not
 v2.2 or v3.x or whatever), unless explicitly otherwise stated.

----------------------------------------------------------------------

			LINKING EXCEPTION

 In addition to the permissions in the GNU General Public License,
 the authors give you unlimited permission to link the compiled
 version of this library into combinations with other programs,
 and to distribute those combinations without any restriction
 coming from the use of this file.  (The General Public License
 restrictions do apply in other respects; for example, they cover
 modification of the file, and distribution when not linked into
 a combined executable.)

----------------------------------------------------------------------

		    GNU GENERAL PUBLIC LICENSE
		       Version 2, June 1991

 Copyright (C) 1989, 1991 Free Software Foundation, Inc.
                       59 Temple Place, Suite 330, Boston, MA  02111-1307  USA
 Everyone is permitted to copy and distribute verbatim copies
 of this license document, but changing it is not allowed.

			    Preamble

  The licenses for most software are designed to take away your
freedom to share and change it.  By contrast, the GNU General Public
License is intended to guarantee your freedom to share and change free
software--to make sure the software is free for all its users.  This
General Public License applies to most of the Free Software
Foundation's software and to any other program whose authors commit to
using it.  (Some other Free Software Foundation software is covered by
the GNU Library General Public License instead.)  You can apply it to
your programs, too.

  When we speak of free software, we are referring to freedom, not
price.  Our General Public Licenses are designed to make sure that you
have the freedom to distribute copies of free software (and charge for
this service if you wish), that you receive source code or can get it
if you want it, that you can change the software or use pieces of it
in new free programs; and that you know you can do these things.

  To protect your rights, we need to make restrictions that forbid
anyone to deny you these rights or to ask you to surrender the rights.
These restrictions translate to certain responsibilities for you if you
distribute copies of the software, or if you modify it.

  For example, if you distribute copies of such a program, whether
gratis or for a fee, you must give the recipients all the rights that
you have.  You must make sure that they, too, receive or can get the
source code.  And you must show them these terms so they know their
rights.

  We protect your rights with two steps: (1) copyright the software, and
(2) offer you this license which gives you legal permission to copy,
distribute and/or modify the software.

  Also, for each author's protection and ours, we want to make certain
that everyone understands that there is no warranty for this free
software.  If the software is modified by someone else and passed on, we
want its recipients to know that what they have is not the original, so
that any problems introduced by others will not reflect on the original
authors' reputations.

  Finally, any free program is threatened constantly by software
patents.  We wish to avoid the danger that redistributors of a free
program will individually obtain patent licenses, in effect making the
program proprietary.  To prevent this, we have made it clear that any
patent must be licensed for everyone's free use or not licensed at all.

  The precise terms and conditions for copying, distribution and
modification follow.

		    GNU GENERAL PUBLIC LICENSE
   TERMS AND CONDITIONS FOR COPYING, DISTRIBUTION AND MODIFICATION

  0. This License applies to any program or other work which contains
a notice placed by the copyright holder saying it may be distributed
under the terms of this General Public License.  The "Program", below,
refers to any such program or work, and a "work based on the Program"
means either the Program or any derivative work under copyright law:
that is to say, a work containing the Program or a portion of it,
either verbatim or with modifications and/or translated into another
language.  (Hereinafter, translation is included without limitation in
the term "modification".)  Each licensee is addressed as "you".

Activities other than copying, distribution and modification are not
covered by this License; they are outside its scope.  The act of
running the Program is not restricted, and the output from the Program
is covered only if its contents constitute a work based on the
Program (independent of having been made by running the Program).
Whether that is true depends on what the Program does.

  1. You may copy and distribute verbatim copies of the Program's
source code as you receive it, in any medium, provided that you
conspicuously and appropriately publish on each copy an appropriate
copyright notice and disclaimer of warranty; keep intact all the
notices that refer to this License and to the absence of any warranty;
and give any other recipients of the Program a copy of this License
along with the Program.

You may charge a fee for the physical act of transferring a copy, and
you may at your option offer warranty protection in exchange for a fee.

  2. You may modify your copy or copies of the Program or any portion
of it, thus forming a work based on the Program, and copy and
distribute such modifications or work under the terms of Section 1
above, provided that you also meet all of these conditions:

    a) You must cause the modified files to carry prominent notices
    stating that you changed the files and the date of any change.

    b) You must cause any work that you distribute or publish, that in
    whole or in part contains or is derived from the Program or any
    part thereof, to be licensed as a whole at no charge to all third
    parties under the terms of this License.

    c) If the modified program normally reads commands interactively
    when run, you must cause it, when started running for such
    interactive use in the most ordinary way, to print or display an
    announcement including an appropriate copyright notice and a
    notice that there is no warranty (or else, saying that you provide
    a warranty) and that users may redistribute the program under
    these conditions, and telling the user how to view a copy of this
    License.  (Exception: if the Program itself is interactive but
    does not normally print such an announcement, your work based on
    the Program is not required to print an announcement.)

These requirements apply to the modified work as a whole.  If
identifiable sections of that work are not derived from the Program,
and can be reasonably considered independent and separate works in
themselves, then this License, and its terms, do not apply to those
sections when you distribute them as separate works.  But when you
distribute the same sections as part of a whole which is a work based
on the Program, the distribution of the whole must be on the terms of
this License, whose permissions for other licensees extend to the
entire whole, and thus to each and every part regardless of who wrote it.

Thus, it is not the intent of this section to claim rights or contest
your rights to work written entirely by you; rather, the intent is to
exercise the right to control the distribution of derivative or
collective works based on the Program.

In addition, mere aggregation of another work not based on the Program
with the Program (or with a work based on the Program) on a volume of
a storage or distribution medium does not bring the other work under
the scope of this License.

  3. You may copy and distribute the Program (or a work based on it,
under Section 2) in object code or executable form under the terms of
Sections 1 and 2 above provided that you also do one of the following:

    a) Accompany it with the complete corresponding machine-readable
    source code, which must be distributed under the terms of Sections
    1 and 2 above on a medium customarily used for software interchange; or,

    b) Accompany it with a written offer, valid for at least three
    years, to give any third party, for a charge no more than your
    cost of physically performing source distribution, a complete
    machine-readable copy of the corresponding source code, to be
    distributed under the terms of Sections 1 and 2 above on a medium
    customarily used for software interchange; or,

    c) Accompany it with the information you received as to the offer
    to distribute corresponding source code.  (This alternative is
    allowed only for noncommercial distribution and only if you
    received the program in object code or executable form with such
    an offer, in accord with Subsection b above.)

The source code for a work means the preferred form of the work for
making modifications to it.  For an executable work, complete source
code means all the source code for all modules it contains, plus any
associated interface definition files, plus the scripts used to
control compilation and installation of the executable.  However, as a
special exception, the source code distributed need not include
anything that is normally distributed (in either source or binary
form) with the major components (compiler, kernel, and so on) of the
operating system on which the executable runs, unless that component
itself accompanies the executable.

If distribution of executable or object code is made by offering
access to copy from a designated place, then offering equivalent
access to copy the source code from the same place counts as
distribution of the source code, even though third parties are not
compelled to copy the source along with the object code.

  4. You may not copy, modify, sublicense, or distribute the Program
except as expressly provided under this License.  Any attempt
otherwise to copy, modify, sublicense or distribute the Program is
void, and will automatically terminate your rights under this License.
However, parties who have received copies, or rights, from you under
this License will not have their licenses terminated so long as such
parties remain in full compliance.

  5. You are not required to accept this License, since you have not
signed it.  However, nothing else grants you permission to modify or
distribute the Program or its derivative works.  These actions are
prohibited by law if you do not accept this License.  Therefore, by
modifying or distributing the Program (or any work based on the
Program), you indicate your acceptance of this License to do so, and
all its terms and conditions for copying, distributing or modifying
the Program or works based on it.

  6. Each time you redistribute the Program (or any work based on the
Program), the recipient automatically receives a license from the
original licensor to copy, distribute or modify the Program subject to
these terms and conditions.  You may not impose any further
restrictions on the recipients' exercise of the rights granted herein.
You are not responsible for enforcing compliance by third parties to
this License.

  7. If, as a consequence of a court judgment or allegation of patent
infringement or for any other reason (not limited to patent issues),
conditions are imposed on you (whether by court order, agreement or
otherwise) that contradict the conditions of this License, they do not
excuse you from the conditions of this License.  If you cannot
distribute so as to satisfy simultaneously your obligations under this
License and any other pertinent obligations, then as a consequence you
may not distribute the Program at all.  For example, if a patent
license would not permit royalty-free redistribution of the Program by
all those who receive copies directly or indirectly through you, then
the only way you could satisfy both it and this License would be to
refrain entirely from distribution of the Program.

If any portion of this section is held invalid or unenforceable under
any particular circumstance, the balance of the section is intended to
apply and the section as a whole is intended to apply in other
circumstances.

It is not the purpose of this section to induce you to infringe any
patents or other property right claims or to contest validity of any
such claims; this section has the sole purpose of protecting the
integrity of the free software distribution system, which is
implemented by public license practices.  Many people have made
generous contributions to the wide range of software distributed
through that system in reliance on consistent application of that
system; it is up to the author/donor to decide if he or she is willing
to distribute software through any other system and a licensee cannot
impose that choice.

This section is intended to make thoroughly clear what is believed to
be a consequence of the rest of this License.

  8. If the distribution and/or use of the Program is restricted in
certain countries either by patents or by copyrighted interfaces, the
original copyright holder who places the Program under this License
may add an explicit geographical distribution limitation excluding
those countries, so that distribution is permitted only in or among
countries not thus excluded.  In such case, this License incorporates
the limitation as if written in the body of this License.

  9. The Free Software Foundation may publish revised and/or new versions
of the General Public License from time to time.  Such new versions will
be similar in spirit to the present version, but may differ in detail to
address new problems or concerns.

Each version is given a distinguishing version number.  If the Program
specifies a version number of this License which applies to it and "any
later version", you have the option of following the terms and conditions
either of that version or of any later version published by the Free
Software Foundation.  If the Program does not specify a version number of
this License, you may choose any version ever published by the Free Software
Foundation.

  10. If you wish to incorporate parts of the Program into other free
programs whose distribution conditions are different, write to the author
to ask for permission.  For software which is copyrighted by the Free
Software Foundation, write to the Free Software Foundation; we sometimes
make exceptions for this.  Our decision will be guided by the two goals
of preserving the free status of all derivatives of our free software and
of promoting the sharing and reuse of software generally.

			    NO WARRANTY

  11. BECAUSE THE PROGRAM IS LICENSED FREE OF CHARGE, THERE IS NO WARRANTY
FOR THE PROGRAM, TO THE EXTENT PERMITTED BY APPLICABLE LAW.  EXCEPT WHEN
OTHERWISE STATED IN WRITING THE COPYRIGHT HOLDERS AND/OR OTHER PARTIES
PROVIDE THE PROGRAM "AS IS" WITHOUT WARRANTY OF ANY KIND, EITHER EXPRESSED
OR IMPLIED, INCLUDING, BUT NOT LIMITED TO, THE IMPLIED WARRANTIES OF
MERCHANTABILITY AND FITNESS FOR A PARTICULAR PURPOSE.  THE ENTIRE RISK AS
TO THE QUALITY AND PERFORMANCE OF THE PROGRAM IS WITH YOU.  SHOULD THE
PROGRAM PROVE DEFECTIVE, YOU ASSUME THE COST OF ALL NECESSARY SERVICING,
REPAIR OR CORRECTION.

  12. IN NO EVENT UNLESS REQUIRED BY APPLICABLE LAW OR AGREED TO IN WRITING
WILL ANY COPYRIGHT HOLDER, OR ANY OTHER PARTY WHO MAY MODIFY AND/OR
REDISTRIBUTE THE PROGRAM AS PERMITTED ABOVE, BE LIABLE TO YOU FOR DAMAGES,
INCLUDING ANY GENERAL, SPECIAL, INCIDENTAL OR CONSEQUENTIAL DAMAGES ARISING
OUT OF THE USE OR INABILITY TO USE THE PROGRAM (INCLUDING BUT NOT LIMITED
TO LOSS OF DATA OR DATA BEING RENDERED INACCURATE OR LOSSES SUSTAINED BY
YOU OR THIRD PARTIES OR A FAILURE OF THE PROGRAM TO OPERATE WITH ANY OTHER
PROGRAMS), EVEN IF SUCH HOLDER OR OTHER PARTY HAS BEEN ADVISED OF THE
POSSIBILITY OF SUCH DAMAGES.

		     END OF TERMS AND CONDITIONS

	    How to Apply These Terms to Your New Programs

  If you develop a new program, and you want it to be of the greatest
possible use to the public, the best way to achieve this is to make it
free software which everyone can redistribute and change under these terms.

  To do so, attach the following notices to the program.  It is safest
to attach them to the start of each source file to most effectively
convey the exclusion of warranty; and each file should have at least
the "copyright" line and a pointer to where the full notice is found.

    <one line to give the program's name and a brief idea of what it does.>
    Copyright (C) <year>  <name of author>

    This program is free software; you can redistribute it and/or modify
    it under the terms of the GNU General Public License as published by
    the Free Software Foundation; either version 2 of the License, or
    (at your option) any later version.

    This program is distributed in the hope that it will be useful,
    but WITHOUT ANY WARRANTY; without even the implied warranty of
    MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE.  See the
    GNU General Public License for more details.

    You should have received a copy of the GNU General Public License
    along with this program; if not, write to the Free Software
    Foundation, Inc., 59 Temple Place, Suite 330, Boston, MA  02111-1307  USA


Also add information on how to contact you by electronic and paper mail.

If the program is interactive, make it output a short notice like this
when it starts in an interactive mode:

    Gnomovision version 69, Copyright (C) year name of author
    Gnomovision comes with ABSOLUTELY NO WARRANTY; for details type `show w'.
    This is free software, and you are welcome to redistribute it
    under certain conditions; type `show c' for details.

The hypothetical commands `show w' and `show c' should show the appropriate
parts of the General Public License.  Of course, the commands you use may
be called something other than `show w' and `show c'; they could even be
mouse-clicks or menu items--whatever suits your program.

You should also get your employer (if you work as a programmer) or your
school, if any, to sign a "copyright disclaimer" for the program, if
necessary.  Here is a sample; alter the names:

  Yoyodyne, Inc., hereby disclaims all copyright interest in the program
  `Gnomovision' (which makes passes at compilers) written by James Hacker.

  <signature of Ty Coon>, 1 April 1989
  Ty Coon, President of Vice

This General Public License does not permit incorporating your program into
proprietary programs.  If your program is a subroutine library, you may
consider it more useful to permit linking proprietary applications with the
library.  If this is what you want to do, use the GNU Library General
Public License instead of this License.

----------------------------------------------------------------------

The bundled ZLib code is licensed under the ZLib license:

 (C) 1995-2022 Jean-loup Gailly and Mark Adler

  This software is provided 'as-is', without any express or implied
  warranty.  In no event will the authors be held liable for any damages
  arising from the use of this software.

  Permission is granted to anyone to use this software for any purpose,
  including commercial applications, and to alter it and redistribute it
  freely, subject to the following restrictions:

  1. The origin of this software must not be misrepresented; you must not
     claim that you wrote the original software. If you use this software
     in a product, an acknowledgment in the product documentation would be
     appreciated but is not required.
  2. Altered source versions must be plainly marked as such, and must not be
     misrepresented as being the original software.
  3. This notice may not be removed or altered from any source distribution.

  Jean-loup Gailly        Mark Adler
  jloup@gzip.org          madler@alumni.caltech.edu

----------------------------------------------------------------------

The Clar framework is licensed under the ISC license:

Copyright (c) 2011-2015 Vicent Marti

Permission to use, copy, modify, and/or distribute this software for any
purpose with or without fee is hereby granted, provided that the above
copyright notice and this permission notice appear in all copies.

THE SOFTWARE IS PROVIDED "AS IS" AND THE AUTHOR DISCLAIMS ALL WARRANTIES
WITH REGARD TO THIS SOFTWARE INCLUDING ALL IMPLIED WARRANTIES OF
MERCHANTABILITY AND FITNESS. IN NO EVENT SHALL THE AUTHOR BE LIABLE FOR
ANY SPECIAL, DIRECT, INDIRECT, OR CONSEQUENTIAL DAMAGES OR ANY DAMAGES
WHATSOEVER RESULTING FROM LOSS OF USE, DATA OR PROFITS, WHETHER IN AN
ACTION OF CONTRACT, NEGLIGENCE OR OTHER TORTIOUS ACTION, ARISING OUT OF
OR IN CONNECTION WITH THE USE OR PERFORMANCE OF THIS SOFTWARE.

----------------------------------------------------------------------

The bundled PCRE implementation (deps/pcre2/) is licensed under the
PCRE2 Licence.

PCRE2 is a library of functions to support regular expressions whose syntax
and semantics are as close as possible to those of the Perl 5 language.

Releases 10.00 and above of PCRE2 are distributed under the terms of the "BSD"
licence, as specified below, with one exemption for certain binary
redistributions. The documentation for PCRE2, supplied in the "doc" directory,
is distributed under the same terms as the software itself. The data in the
testdata directory is not copyrighted and is in the public domain.

The basic library functions are written in C and are freestanding. Also
included in the distribution is a just-in-time compiler that can be used to
optimize pattern matching. This is an optional feature that can be omitted when
the library is built. The just-in-time compiler is separately licensed under the
"2-clause BSD" licence.


COPYRIGHT
---------

### The basic library functions

    Written by:       Philip Hazel
    Email local part: Philip.Hazel
    Email domain:     gmail.com

    Retired from University of Cambridge Computing Service,
    Cambridge, England.

    Copyright (c) 1997-2007 University of Cambridge
    Copyright (c) 2007-2024 Philip Hazel
    All rights reserved.

### PCRE2 Just-In-Time compilation support

    Written by:       Zoltan Herczeg
    Email local part: hzmester
    Email domain:     freemail.hu

    Copyright (c) 2010-2024 Zoltan Herczeg
    All rights reserved.

### Stack-less Just-In-Time compiler

    Written by:       Zoltan Herczeg
    Email local part: hzmester
    Email domain:     freemail.hu

    Copyright (c) 2009-2024 Zoltan Herczeg
    All rights reserved.

The code in the `deps/sljit` directory has its own LICENSE file.

### All other contributions

Many other contributors have participated in the authorship of PCRE2. As PCRE2
has never required a Contributor Licensing Agreement, or other copyright
assignment agreement, all contributions have copyright retained by each
original contributor or their employer.


THE "BSD" LICENCE
-----------------

Redistribution and use in source and binary forms, with or without
modification, are permitted provided that the following conditions are met:

* Redistributions of source code must retain the above copyright notices,
  this list of conditions and the following disclaimer.

* Redistributions in binary form must reproduce the above copyright
  notices, this list of conditions and the following disclaimer in the
  documentation and/or other materials provided with the distribution.

* Neither the name of the University of Cambridge nor the names of any
  contributors may be used to endorse or promote products derived from this
  software without specific prior written permission.

THIS SOFTWARE IS PROVIDED BY THE COPYRIGHT HOLDERS AND CONTRIBUTORS "AS IS"
AND ANY EXPRESS OR IMPLIED WARRANTIES, INCLUDING, BUT NOT LIMITED TO, THE
IMPLIED WARRANTIES OF MERCHANTABILITY AND FITNESS FOR A PARTICULAR PURPOSE
ARE DISCLAIMED. IN NO EVENT SHALL THE COPYRIGHT OWNER OR CONTRIBUTORS BE
LIABLE FOR ANY DIRECT, INDIRECT, INCIDENTAL, SPECIAL, EXEMPLARY, OR
CONSEQUENTIAL DAMAGES (INCLUDING, BUT NOT LIMITED TO, PROCUREMENT OF
SUBSTITUTE GOODS OR SERVICES; LOSS OF USE, DATA, OR PROFITS; OR BUSINESS
INTERRUPTION) HOWEVER CAUSED AND ON ANY THEORY OF LIABILITY, WHETHER IN
CONTRACT, STRICT LIABILITY, OR TORT (INCLUDING NEGLIGENCE OR OTHERWISE)
ARISING IN ANY WAY OUT OF THE USE OF THIS SOFTWARE, EVEN IF ADVISED OF THE
POSSIBILITY OF SUCH DAMAGE.


EXEMPTION FOR BINARY LIBRARY-LIKE PACKAGES
------------------------------------------

The second condition in the BSD licence (covering binary redistributions) does
not apply all the way down a chain of software. If binary package A includes
PCRE2, it must respect the condition, but if package B is software that
includes package A, the condition is not imposed on package B unless it uses
PCRE2 independently.

----------------------------------------------------------------------

The bundled winhttp definition files (deps/winhttp/) are licensed under
the GNU LGPL (available at the end of this file).

Copyright (C) 2007 Francois Gouget

This library is free software; you can redistribute it and/or
modify it under the terms of the GNU Lesser General Public
License as published by the Free Software Foundation; either
version 2.1 of the License, or (at your option) any later version.

This library is distributed in the hope that it will be useful,
but WITHOUT ANY WARRANTY; without even the implied warranty of
MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE.  See the GNU
Lesser General Public License for more details.

You should have received a copy of the GNU Lesser General Public
License along with this library; if not, write to the Free Software
Foundation, Inc., 51 Franklin St, Fifth Floor, Boston, MA 02110-1301, USA

----------------------------------------------------------------------

                  GNU LESSER GENERAL PUBLIC LICENSE
                       Version 2.1, February 1999

 Copyright (C) 1991, 1999 Free Software Foundation, Inc.
 51 Franklin Street, Fifth Floor, Boston, MA  02110-1301  USA
 Everyone is permitted to copy and distribute verbatim copies
 of this license document, but changing it is not allowed.

[This is the first released version of the Lesser GPL.  It also counts
 as the successor of the GNU Library Public License, version 2, hence
 the version number 2.1.]

                            Preamble

  The licenses for most software are designed to take away your
freedom to share and change it.  By contrast, the GNU General Public
Licenses are intended to guarantee your freedom to share and change
free software--to make sure the software is free for all its users.

  This license, the Lesser General Public License, applies to some
specially designated software packages--typically libraries--of the
Free Software Foundation and other authors who decide to use it.  You
can use it too, but we suggest you first think carefully about whether
this license or the ordinary General Public License is the better
strategy to use in any particular case, based on the explanations below.

  When we speak of free software, we are referring to freedom of use,
not price.  Our General Public Licenses are designed to make sure that
you have the freedom to distribute copies of free software (and charge
for this service if you wish); that you receive source code or can get
it if you want it; that you can change the software and use pieces of
it in new free programs; and that you are informed that you can do
these things.

  To protect your rights, we need to make restrictions that forbid
distributors to deny you these rights or to ask you to surrender these
rights.  These restrictions translate to certain responsibilities for
you if you distribute copies of the library or if you modify it.

  For example, if you distribute copies of the library, whether gratis
or for a fee, you must give the recipients all the rights that we gave
you.  You must make sure that they, too, receive or can get the source
code.  If you link other code with the library, you must provide
complete object files to the recipients, so that they can relink them
with the library after making changes to the library and recompiling
it.  And you must show them these terms so they know their rights.

  We protect your rights with a two-step method: (1) we copyright the
library, and (2) we offer you this license, which gives you legal
permission to copy, distribute and/or modify the library.

  To protect each distributor, we want to make it very clear that
there is no warranty for the free library.  Also, if the library is
modified by someone else and passed on, the recipients should know
that what they have is not the original version, so that the original
author's reputation will not be affected by problems that might be
introduced by others.

  Finally, software patents pose a constant threat to the existence of
any free program.  We wish to make sure that a company cannot
effectively restrict the users of a free program by obtaining a
restrictive license from a patent holder.  Therefore, we insist that
any patent license obtained for a version of the library must be
consistent with the full freedom of use specified in this license.

  Most GNU software, including some libraries, is covered by the
ordinary GNU General Public License.  This license, the GNU Lesser
General Public License, applies to certain designated libraries, and
is quite different from the ordinary General Public License.  We use
this license for certain libraries in order to permit linking those
libraries into non-free programs.

  When a program is linked with a library, whether statically or using
a shared library, the combination of the two is legally speaking a
combined work, a derivative of the original library.  The ordinary
General Public License therefore permits such linking only if the
entire combination fits its criteria of freedom.  The Lesser General
Public License permits more lax criteria for linking other code with
the library.

  We call this license the "Lesser" General Public License because it
does Less to protect the user's freedom than the ordinary General
Public License.  It also provides other free software developers Less
of an advantage over competing non-free programs.  These disadvantages
are the reason we use the ordinary General Public License for many
libraries.  However, the Lesser license provides advantages in certain
special circumstances.

  For example, on rare occasions, there may be a special need to
encourage the widest possible use of a certain library, so that it becomes
a de-facto standard.  To achieve this, non-free programs must be
allowed to use the library.  A more frequent case is that a free
library does the same job as widely used non-free libraries.  In this
case, there is little to gain by limiting the free library to free
software only, so we use the Lesser General Public License.

  In other cases, permission to use a particular library in non-free
programs enables a greater number of people to use a large body of
free software.  For example, permission to use the GNU C Library in
non-free programs enables many more people to use the whole GNU
operating system, as well as its variant, the GNU/Linux operating
system.

  Although the Lesser General Public License is Less protective of the
users' freedom, it does ensure that the user of a program that is
linked with the Library has the freedom and the wherewithal to run
that program using a modified version of the Library.

  The precise terms and conditions for copying, distribution and
modification follow.  Pay close attention to the difference between a
"work based on the library" and a "work that uses the library".  The
former contains code derived from the library, whereas the latter must
be combined with the library in order to run.

                  GNU LESSER GENERAL PUBLIC LICENSE
   TERMS AND CONDITIONS FOR COPYING, DISTRIBUTION AND MODIFICATION

  0. This License Agreement applies to any software library or other
program which contains a notice placed by the copyright holder or
other authorized party saying it may be distributed under the terms of
this Lesser General Public License (also called "this License").
Each licensee is addressed as "you".

  A "library" means a collection of software functions and/or data
prepared so as to be conveniently linked with application programs
(which use some of those functions and data) to form executables.

  The "Library", below, refers to any such software library or work
which has been distributed under these terms.  A "work based on the
Library" means either the Library or any derivative work under
copyright law: that is to say, a work containing the Library or a
portion of it, either verbatim or with modifications and/or translated
straightforwardly into another language.  (Hereinafter, translation is
included without limitation in the term "modification".)

  "Source code" for a work means the preferred form of the work for
making modifications to it.  For a library, complete source code means
all the source code for all modules it contains, plus any associated
interface definition files, plus the scripts used to control compilation
and installation of the library.

  Activities other than copying, distribution and modification are not
covered by this License; they are outside its scope.  The act of
running a program using the Library is not restricted, and output from
such a program is covered only if its contents constitute a work based
on the Library (independent of the use of the Library in a tool for
writing it).  Whether that is true depends on what the Library does
and what the program that uses the Library does.

  1. You may copy and distribute verbatim copies of the Library's
complete source code as you receive it, in any medium, provided that
you conspicuously and appropriately publish on each copy an
appropriate copyright notice and disclaimer of warranty; keep intact
all the notices that refer to this License and to the absence of any
warranty; and distribute a copy of this License along with the
Library.

  You may charge a fee for the physical act of transferring a copy,
and you may at your option offer warranty protection in exchange for a
fee.

  2. You may modify your copy or copies of the Library or any portion
of it, thus forming a work based on the Library, and copy and
distribute such modifications or work under the terms of Section 1
above, provided that you also meet all of these conditions:

    a) The modified work must itself be a software library.

    b) You must cause the files modified to carry prominent notices
    stating that you changed the files and the date of any change.

    c) You must cause the whole of the work to be licensed at no
    charge to all third parties under the terms of this License.

    d) If a facility in the modified Library refers to a function or a
    table of data to be supplied by an application program that uses
    the facility, other than as an argument passed when the facility
    is invoked, then you must make a good faith effort to ensure that,
    in the event an application does not supply such function or
    table, the facility still operates, and performs whatever part of
    its purpose remains meaningful.

    (For example, a function in a library to compute square roots has
    a purpose that is entirely well-defined independent of the
    application.  Therefore, Subsection 2d requires that any
    application-supplied function or table used by this function must
    be optional: if the application does not supply it, the square
    root function must still compute square roots.)

These requirements apply to the modified work as a whole.  If
identifiable sections of that work are not derived from the Library,
and can be reasonably considered independent and separate works in
themselves, then this License, and its terms, do not apply to those
sections when you distribute them as separate works.  But when you
distribute the same sections as part of a whole which is a work based
on the Library, the distribution of the whole must be on the terms of
this License, whose permissions for other licensees extend to the
entire whole, and thus to each and every part regardless of who wrote
it.

Thus, it is not the intent of this section to claim rights or contest
your rights to work written entirely by you; rather, the intent is to
exercise the right to control the distribution of derivative or
collective works based on the Library.

In addition, mere aggregation of another work not based on the Library
with the Library (or with a work based on the Library) on a volume of
a storage or distribution medium does not bring the other work under
the scope of this License.

  3. You may opt to apply the terms of the ordinary GNU General Public
License instead of this License to a given copy of the Library.  To do
this, you must alter all the notices that refer to this License, so
that they refer to the ordinary GNU General Public License, version 2,
instead of to this License.  (If a newer version than version 2 of the
ordinary GNU General Public License has appeared, then you can specify
that version instead if you wish.)  Do not make any other change in
these notices.

  Once this change is made in a given copy, it is irreversible for
that copy, so the ordinary GNU General Public License applies to all
subsequent copies and derivative works made from that copy.

  This option is useful when you wish to copy part of the code of
the Library into a program that is not a library.

  4. You may copy and distribute the Library (or a portion or
derivative of it, under Section 2) in object code or executable form
under the terms of Sections 1 and 2 above provided that you accompany
it with the complete corresponding machine-readable source code, which
must be distributed under the terms of Sections 1 and 2 above on a
medium customarily used for software interchange.

  If distribution of object code is made by offering access to copy
from a designated place, then offering equivalent access to copy the
source code from the same place satisfies the requirement to
distribute the source code, even though third parties are not
compelled to copy the source along with the object code.

  5. A program that contains no derivative of any portion of the
Library, but is designed to work with the Library by being compiled or
linked with it, is called a "work that uses the Library".  Such a
work, in isolation, is not a derivative work of the Library, and
therefore falls outside the scope of this License.

  However, linking a "work that uses the Library" with the Library
creates an executable that is a derivative of the Library (because it
contains portions of the Library), rather than a "work that uses the
library".  The executable is therefore covered by this License.
Section 6 states terms for distribution of such executables.

  When a "work that uses the Library" uses material from a header file
that is part of the Library, the object code for the work may be a
derivative work of the Library even though the source code is not.
Whether this is true is especially significant if the work can be
linked without the Library, or if the work is itself a library.  The
threshold for this to be true is not precisely defined by law.

  If such an object file uses only numerical parameters, data
structure layouts and accessors, and small macros and small inline
functions (ten lines or less in length), then the use of the object
file is unrestricted, regardless of whether it is legally a derivative
work.  (Executables containing this object code plus portions of the
Library will still fall under Section 6.)

  Otherwise, if the work is a derivative of the Library, you may
distribute the object code for the work under the terms of Section 6.
Any executables containing that work also fall under Section 6,
whether or not they are linked directly with the Library itself.

  6. As an exception to the Sections above, you may also combine or
link a "work that uses the Library" with the Library to produce a
work containing portions of the Library, and distribute that work
under terms of your choice, provided that the terms permit
modification of the work for the customer's own use and reverse
engineering for debugging such modifications.

  You must give prominent notice with each copy of the work that the
Library is used in it and that the Library and its use are covered by
this License.  You must supply a copy of this License.  If the work
during execution displays copyright notices, you must include the
copyright notice for the Library among them, as well as a reference
directing the user to the copy of this License.  Also, you must do one
of these things:

    a) Accompany the work with the complete corresponding
    machine-readable source code for the Library including whatever
    changes were used in the work (which must be distributed under
    Sections 1 and 2 above); and, if the work is an executable linked
    with the Library, with the complete machine-readable "work that
    uses the Library", as object code and/or source code, so that the
    user can modify the Library and then relink to produce a modified
    executable containing the modified Library.  (It is understood
    that the user who changes the contents of definitions files in the
    Library will not necessarily be able to recompile the application
    to use the modified definitions.)

    b) Use a suitable shared library mechanism for linking with the
    Library.  A suitable mechanism is one that (1) uses at run time a
    copy of the library already present on the user's computer system,
    rather than copying library functions into the executable, and (2)
    will operate properly with a modified version of the library, if
    the user installs one, as long as the modified version is
    interface-compatible with the version that the work was made with.

    c) Accompany the work with a written offer, valid for at
    least three years, to give the same user the materials
    specified in Subsection 6a, above, for a charge no more
    than the cost of performing this distribution.

    d) If distribution of the work is made by offering access to copy
    from a designated place, offer equivalent access to copy the above
    specified materials from the same place.

    e) Verify that the user has already received a copy of these
    materials or that you have already sent this user a copy.

  For an executable, the required form of the "work that uses the
Library" must include any data and utility programs needed for
reproducing the executable from it.  However, as a special exception,
the materials to be distributed need not include anything that is
normally distributed (in either source or binary form) with the major
components (compiler, kernel, and so on) of the operating system on
which the executable runs, unless that component itself accompanies
the executable.

  It may happen that this requirement contradicts the license
restrictions of other proprietary libraries that do not normally
accompany the operating system.  Such a contradiction means you cannot
use both them and the Library together in an executable that you
distribute.

  7. You may place library facilities that are a work based on the
Library side-by-side in a single library together with other library
facilities not covered by this License, and distribute such a combined
library, provided that the separate distribution of the work based on
the Library and of the other library facilities is otherwise
permitted, and provided that you do these two things:

    a) Accompany the combined library with a copy of the same work
    based on the Library, uncombined with any other library
    facilities.  This must be distributed under the terms of the
    Sections above.

    b) Give prominent notice with the combined library of the fact
    that part of it is a work based on the Library, and explaining
    where to find the accompanying uncombined form of the same work.

  8. You may not copy, modify, sublicense, link with, or distribute
the Library except as expressly provided under this License.  Any
attempt otherwise to copy, modify, sublicense, link with, or
distribute the Library is void, and will automatically terminate your
rights under this License.  However, parties who have received copies,
or rights, from you under this License will not have their licenses
terminated so long as such parties remain in full compliance.

  9. You are not required to accept this License, since you have not
signed it.  However, nothing else grants you permission to modify or
distribute the Library or its derivative works.  These actions are
prohibited by law if you do not accept this License.  Therefore, by
modifying or distributing the Library (or any work based on the
Library), you indicate your acceptance of this License to do so, and
all its terms and conditions for copying, distributing or modifying
the Library or works based on it.

  10. Each time you redistribute the Library (or any work based on the
Library), the recipient automatically receives a license from the
original licensor to copy, distribute, link with or modify the Library
subject to these terms and conditions.  You may not impose any further
restrictions on the recipients' exercise of the rights granted herein.
You are not responsible for enforcing compliance by third parties with
this License.

  11. If, as a consequence of a court judgment or allegation of patent
infringement or for any other reason (not limited to patent issues),
conditions are imposed on you (whether by court order, agreement or
otherwise) that contradict the conditions of this License, they do not
excuse you from the conditions of this License.  If you cannot
distribute so as to satisfy simultaneously your obligations under this
License and any other pertinent obligations, then as a consequence you
may not distribute the Library at all.  For example, if a patent
license would not permit royalty-free redistribution of the Library by
all those who receive copies directly or indirectly through you, then
the only way you could satisfy both it and this License would be to
refrain entirely from distribution of the Library.

If any portion of this section is held invalid or unenforceable under any
particular circumstance, the balance of the section is intended to apply,
and the section as a whole is intended to apply in other circumstances.

It is not the purpose of this section to induce you to infringe any
patents or other property right claims or to contest validity of any
such claims; this section has the sole purpose of protecting the
integrity of the free software distribution system which is
implemented by public license practices.  Many people have made
generous contributions to the wide range of software distributed
through that system in reliance on consistent application of that
system; it is up to the author/donor to decide if he or she is willing
to distribute software through any other system and a licensee cannot
impose that choice.

This section is intended to make thoroughly clear what is believed to
be a consequence of the rest of this License.

  12. If the distribution and/or use of the Library is restricted in
certain countries either by patents or by copyrighted interfaces, the
original copyright holder who places the Library under this License may add
an explicit geographical distribution limitation excluding those countries,
so that distribution is permitted only in or among countries not thus
excluded.  In such case, this License incorporates the limitation as if
written in the body of this License.

  13. The Free Software Foundation may publish revised and/or new
versions of the Lesser General Public License from time to time.
Such new versions will be similar in spirit to the present version,
but may differ in detail to address new problems or concerns.

Each version is given a distinguishing version number.  If the Library
specifies a version number of this License which applies to it and
"any later version", you have the option of following the terms and
conditions either of that version or of any later version published by
the Free Software Foundation.  If the Library does not specify a
license version number, you may choose any version ever published by
the Free Software Foundation.

  14. If you wish to incorporate parts of the Library into other free
programs whose distribution conditions are incompatible with these,
write to the author to ask for permission.  For software which is
copyrighted by the Free Software Foundation, write to the Free
Software Foundation; we sometimes make exceptions for this.  Our
decision will be guided by the two goals of preserving the free status
of all derivatives of our free software and of promoting the sharing
and reuse of software generally.

                            NO WARRANTY

  15. BECAUSE THE LIBRARY IS LICENSED FREE OF CHARGE, THERE IS NO
WARRANTY FOR THE LIBRARY, TO THE EXTENT PERMITTED BY APPLICABLE LAW.
EXCEPT WHEN OTHERWISE STATED IN WRITING THE COPYRIGHT HOLDERS AND/OR
OTHER PARTIES PROVIDE THE LIBRARY "AS IS" WITHOUT WARRANTY OF ANY
KIND, EITHER EXPRESSED OR IMPLIED, INCLUDING, BUT NOT LIMITED TO, THE
IMPLIED WARRANTIES OF MERCHANTABILITY AND FITNESS FOR A PARTICULAR
PURPOSE.  THE ENTIRE RISK AS TO THE QUALITY AND PERFORMANCE OF THE
LIBRARY IS WITH YOU.  SHOULD THE LIBRARY PROVE DEFECTIVE, YOU ASSUME
THE COST OF ALL NECESSARY SERVICING, REPAIR OR CORRECTION.

  16. IN NO EVENT UNLESS REQUIRED BY APPLICABLE LAW OR AGREED TO IN
WRITING WILL ANY COPYRIGHT HOLDER, OR ANY OTHER PARTY WHO MAY MODIFY
AND/OR REDISTRIBUTE THE LIBRARY AS PERMITTED ABOVE, BE LIABLE TO YOU
FOR DAMAGES, INCLUDING ANY GENERAL, SPECIAL, INCIDENTAL OR
CONSEQUENTIAL DAMAGES ARISING OUT OF THE USE OR INABILITY TO USE THE
LIBRARY (INCLUDING BUT NOT LIMITED TO LOSS OF DATA OR DATA BEING
RENDERED INACCURATE OR LOSSES SUSTAINED BY YOU OR THIRD PARTIES OR A
FAILURE OF THE LIBRARY TO OPERATE WITH ANY OTHER SOFTWARE), EVEN IF
SUCH HOLDER OR OTHER PARTY HAS BEEN ADVISED OF THE POSSIBILITY OF SUCH
DAMAGES.

                     END OF TERMS AND CONDITIONS

           How to Apply These Terms to Your New Libraries

  If you develop a new library, and you want it to be of the greatest
possible use to the public, we recommend making it free software that
everyone can redistribute and change.  You can do so by permitting
redistribution under these terms (or, alternatively, under the terms of the
ordinary General Public License).

  To apply these terms, attach the following notices to the library.  It is
safest to attach them to the start of each source file to most effectively
convey the exclusion of warranty; and each file should have at least the
"copyright" line and a pointer to where the full notice is found.

    <one line to give the library's name and a brief idea of what it does.>
    Copyright (C) <year>  <name of author>

    This library is free software; you can redistribute it and/or
    modify it under the terms of the GNU Lesser General Public
    License as published by the Free Software Foundation; either
    version 2.1 of the License, or (at your option) any later version.

    This library is distributed in the hope that it will be useful,
    but WITHOUT ANY WARRANTY; without even the implied warranty of
    MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE.  See the GNU
    Lesser General Public License for more details.

    You should have received a copy of the GNU Lesser General Public
    License along with this library; if not, write to the Free Software
    Foundation, Inc., 51 Franklin Street, Fifth Floor, Boston, MA  02110-1301  USA

Also add information on how to contact you by electronic and paper mail.

You should also get your employer (if you work as a programmer) or your
school, if any, to sign a "copyright disclaimer" for the library, if
necessary.  Here is a sample; alter the names:

  Yoyodyne, Inc., hereby disclaims all copyright interest in the
  library `Frob' (a library for tweaking knobs) written by James Random Hacker.

  <signature of Ty Coon>, 1 April 1990
  Ty Coon, President of Vice

That's all there is to it!

----------------------------------------------------------------------

The bundled SHA1 collision detection code is licensed under the MIT license:

MIT License

Copyright (c) 2017:
    Marc Stevens
    Cryptology Group
    Centrum Wiskunde & Informatica
    P.O. Box 94079, 1090 GB Amsterdam, Netherlands
    marc@marc-stevens.nl

    Dan Shumow
    Microsoft Research
    danshu@microsoft.com

Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
SOFTWARE.

----------------------------------------------------------------------

The bundled wildmatch code is licensed under the BSD license:

Copyright Rich Salz.
All rights reserved.

Redistribution and use in any form are permitted provided that the
following restrictions are are met:

1.  Source distributions must retain this entire copyright notice
    and comment.
2.  Binary distributions must include the acknowledgement ``This
    product includes software developed by Rich Salz'' in the
    documentation or other materials provided with the
    distribution.  This must not be represented as an endorsement
   or promotion without specific prior written permission.
3.  The origin of this software must not be misrepresented, either
    by explicit claim or by omission.  Credits must appear in the
    source and documentation.
4.  Altered versions must be plainly marked as such in the source
    and documentation and must not be misrepresented as being the
    original software.

THIS SOFTWARE IS PROVIDED ``AS IS'' AND WITHOUT ANY EXPRESS OR IMPLIED
WARRANTIES, INCLUDING, WITHOUT LIMITATION, THE IMPLIED WARRANTIES OF
MERCHANTABILITY AND FITNESS FOR A PARTICULAR PURPOSE.

----------------------------------------------------------------------

Portions of the OpenSSL headers are included under the OpenSSL license:

Copyright (C) 1995-1998 Eric Young (eay@cryptsoft.com)
All rights reserved.

This package is an SSL implementation written
by Eric Young (eay@cryptsoft.com).
The implementation was written so as to conform with Netscapes SSL.

This library is free for commercial and non-commercial use as long as
the following conditions are aheared to.  The following conditions
apply to all code found in this distribution, be it the RC4, RSA,
lhash, DES, etc., code; not just the SSL code.  The SSL documentation
included with this distribution is covered by the same copyright terms
except that the holder is Tim Hudson (tjh@cryptsoft.com).

Copyright remains Eric Young's, and as such any Copyright notices in
the code are not to be removed.
If this package is used in a product, Eric Young should be given attribution
as the author of the parts of the library used.
This can be in the form of a textual message at program startup or
in documentation (online or textual) provided with the package.

Redistribution and use in source and binary forms, with or without
modification, are permitted provided that the following conditions
are met:
1. Redistributions of source code must retain the copyright
   notice, this list of conditions and the following disclaimer.
2. Redistributions in binary form must reproduce the above copyright
   notice, this list of conditions and the following disclaimer in the
   documentation and/or other materials provided with the distribution.
3. All advertising materials mentioning features or use of this software
   must display the following acknowledgement:
   "This product includes cryptographic software written by
    Eric Young (eay@cryptsoft.com)"
   The word 'cryptographic' can be left out if the rouines from the library
   being used are not cryptographic related :-).
4. If you include any Windows specific code (or a derivative thereof) from
   the apps directory (application code) you must include an acknowledgement:
   "This product includes software written by Tim Hudson (tjh@cryptsoft.com)"

THIS SOFTWARE IS PROVIDED BY ERIC YOUNG ``AS IS'' AND
ANY EXPRESS OR IMPLIED WARRANTIES, INCLUDING, BUT NOT LIMITED TO, THE
IMPLIED WARRANTIES OF MERCHANTABILITY AND FITNESS FOR A PARTICULAR PURPOSE
ARE DISCLAIMED.  IN NO EVENT SHALL THE AUTHOR OR CONTRIBUTORS BE LIABLE
FOR ANY DIRECT, INDIRECT, INCIDENTAL, SPECIAL, EXEMPLARY, OR CONSEQUENTIAL
DAMAGES (INCLUDING, BUT NOT LIMITED TO, PROCUREMENT OF SUBSTITUTE GOODS
OR SERVICES; LOSS OF USE, DATA, OR PROFITS; OR BUSINESS INTERRUPTION)
HOWEVER CAUSED AND ON ANY THEORY OF LIABILITY, WHETHER IN CONTRACT, STRICT
LIABILITY, OR TORT (INCLUDING NEGLIGENCE OR OTHERWISE) ARISING IN ANY WAY
OUT OF THE USE OF THIS SOFTWARE, EVEN IF ADVISED OF THE POSSIBILITY OF
SUCH DAMAGE.

The licence and distribution terms for any publically available version or
derivative of this code cannot be changed.  i.e. this code cannot simply be
copied and put under another distribution licence
[including the GNU Public Licence.]

====================================================================
Copyright (c) 1998-2007 The OpenSSL Project.  All rights reserved.

Redistribution and use in source and binary forms, with or without
modification, are permitted provided that the following conditions
are met:

1. Redistributions of source code must retain the above copyright
   notice, this list of conditions and the following disclaimer.

2. Redistributions in binary form must reproduce the above copyright
   notice, this list of conditions and the following disclaimer in
   the documentation and/or other materials provided with the
   distribution.

3. All advertising materials mentioning features or use of this
   software must display the following acknowledgment:
   "This product includes software developed by the OpenSSL Project
   for use in the OpenSSL Toolkit. (http://www.openssl.org/)"

4. The names "OpenSSL Toolkit" and "OpenSSL Project" must not be used to
   endorse or promote products derived from this software without
   prior written permission. For written permission, please contact
   openssl-core@openssl.org.

5. Products derived from this software may not be called "OpenSSL"
   nor may "OpenSSL" appear in their names without prior written
   permission of the OpenSSL Project.

6. Redistributions of any form whatsoever must retain the following
   acknowledgment:
   "This product includes software developed by the OpenSSL Project
   for use in the OpenSSL Toolkit (http://www.openssl.org/)"

THIS SOFTWARE IS PROVIDED BY THE OpenSSL PROJECT ``AS IS'' AND ANY
EXPRESSED OR IMPLIED WARRANTIES, INCLUDING, BUT NOT LIMITED TO, THE
IMPLIED WARRANTIES OF MERCHANTABILITY AND FITNESS FOR A PARTICULAR
PURPOSE ARE DISCLAIMED.  IN NO EVENT SHALL THE OpenSSL PROJECT OR
ITS CONTRIBUTORS BE LIABLE FOR ANY DIRECT, INDIRECT, INCIDENTAL,
SPECIAL, EXEMPLARY, OR CONSEQUENTIAL DAMAGES (INCLUDING, BUT
NOT LIMITED TO, PROCUREMENT OF SUBSTITUTE GOODS OR SERVICES;
LOSS OF USE, DATA, OR PROFITS; OR BUSINESS INTERRUPTION)
HOWEVER CAUSED AND ON ANY THEORY OF LIABILITY, WHETHER IN CONTRACT,
STRICT LIABILITY, OR TORT (INCLUDING NEGLIGENCE OR OTHERWISE)
ARISING IN ANY WAY OUT OF THE USE OF THIS SOFTWARE, EVEN IF ADVISED
OF THE POSSIBILITY OF SUCH DAMAGE.

----------------------------------------------------------------------

The xoroshiro256** implementation is licensed in the public domain:

Written in 2018 by David Blackman and Sebastiano Vigna (vigna@acm.org)

To the extent possible under law, the author has dedicated all copyright
and related and neighboring rights to this software to the public domain
worldwide. This software is distributed without any warranty.

See <http://creativecommons.org/publicdomain/zero/1.0/>.

----------------------------------------------------------------------

The built-in SHA256 support (src/hash/rfc6234) is taken from RFC 6234
under the following license:

Copyright (c) 2011 IETF Trust and the persons identified as
authors of the code.  All rights reserved.

Redistribution and use in source and binary forms, with or
without modification, are permitted provided that the following
conditions are met:

- Redistributions of source code must retain the above
  copyright notice, this list of conditions and
  the following disclaimer.

- Redistributions in binary form must reproduce the above
  copyright notice, this list of conditions and the following
  disclaimer in the documentation and/or other materials provided
  with the distribution.

- Neither the name of Internet Society, IETF or IETF Trust, nor
  the names of specific contributors, may be used to endorse or
  promote products derived from this software without specific
  prior written permission.

THIS SOFTWARE IS PROVIDED BY THE COPYRIGHT HOLDERS AND
CONTRIBUTORS "AS IS" AND ANY EXPRESS OR IMPLIED WARRANTIES,
INCLUDING, BUT NOT LIMITED TO, THE IMPLIED WARRANTIES OF
MERCHANTABILITY AND FITNESS FOR A PARTICULAR PURPOSE ARE
DISCLAIMED.  IN NO EVENT SHALL THE COPYRIGHT OWNER OR
CONTRIBUTORS BE LIABLE FOR ANY DIRECT, INDIRECT, INCIDENTAL,
SPECIAL, EXEMPLARY, OR CONSEQUENTIAL DAMAGES (INCLUDING, BUT
NOT LIMITED TO, PROCUREMENT OF SUBSTITUTE GOODS OR SERVICES;
LOSS OF USE, DATA, OR PROFITS; OR BUSINESS INTERRUPTION)
HOWEVER CAUSED AND ON ANY THEORY OF LIABILITY, WHETHER IN
CONTRACT, STRICT LIABILITY, OR TORT (INCLUDING NEGLIGENCE OR
OTHERWISE) ARISING IN ANY WAY OUT OF THE USE OF THIS SOFTWARE,
EVEN IF ADVISED OF THE POSSIBILITY OF SUCH DAMAGE.

----------------------------------------------------------------------

The built-in git_fs_path_basename_r() function is based on the
Android implementation, BSD licensed:

Copyright (C) 2008 The Android Open Source Project
All rights reserved.

Redistribution and use in source and binary forms, with or without
modification, are permitted provided that the following conditions
are met:
* Redistributions of source code must retain the above copyright
  notice, this list of conditions and the following disclaimer.
* Redistributions in binary form must reproduce the above copyright
  notice, this list of conditions and the following disclaimer in
  the documentation and/or other materials provided with the
  distribution.

THIS SOFTWARE IS PROVIDED BY THE COPYRIGHT HOLDERS AND CONTRIBUTORS
AS IS AND ANY EXPRESS OR IMPLIED WARRANTIES, INCLUDING, BUT NOT
LIMITED TO, THE IMPLIED WARRANTIES OF MERCHANTABILITY AND FITNESS
FOR A PARTICULAR PURPOSE ARE DISCLAIMED. IN NO EVENT SHALL THE
COPYRIGHT OWNER OR CONTRIBUTORS BE LIABLE FOR ANY DIRECT, INDIRECT,
INCIDENTAL, SPECIAL, EXEMPLARY, OR CONSEQUENTIAL DAMAGES (INCLUDING,
BUT NOT LIMITED TO, PROCUREMENT OF SUBSTITUTE GOODS OR SERVICES; LOSS
OF USE, DATA, OR PROFITS; OR BUSINESS INTERRUPTION) HOWEVER CAUSED
AND ON ANY THEORY OF LIABILITY, WHETHER IN CONTRACT, STRICT LIABILITY,
OR TORT (INCLUDING NEGLIGENCE OR OTHERWISE) ARISING IN ANY WAY OUT
OF THE USE OF THIS SOFTWARE, EVEN IF ADVISED OF THE POSSIBILITY OF
SUCH DAMAGE.

----------------------------------------------------------------------

The bundled ntlmclient code is licensed under the MIT license:

Copyright (c) Edward Thomson.  All rights reserved.

Permission is hereby granted, free of charge, to any person obtaining a
copy of this software and associated documentation files (the "Software"),
to deal in the Software without restriction, including without limitation
the rights to use, copy, modify, merge, publish, distribute, sublicense,
and/or sell copies of the Software, and to permit persons to whom the
Software is furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included
in all copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS
OR IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL
THE AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING
FROM, OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER
DEALINGS IN THE SOFTWARE.

----------------------------------------------------------------------

Portions of this software derived from Team Explorer Everywhere:

Copyright (c) Microsoft Corporation

All rights reserved.

Permission is hereby granted, free of charge, to any person obtaining a
copy of this software and associated documentation files (the "Software"),
to deal in the Software without restriction, including without limitation
the rights to use, copy, modify, merge, publish, distribute, sublicense,
and/or sell copies of the Software, and to permit persons to whom the
Software is furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included
in all copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED *AS IS*, WITHOUT WARRANTY OF ANY KIND, EXPRESS
OR IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL
THE AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR
OTHER LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE,
ARISING FROM, OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR
OTHER DEALINGS IN THE SOFTWARE.

---------------------------------------------------------------------------

Portions of this software derived from the LLVM Compiler Infrastructure:

Copyright (c) 2003-2016 University of Illinois at Urbana-Champaign.
All rights reserved.

Developed by:

    LLVM Team

    University of Illinois at Urbana-Champaign

    http://llvm.org

Permission is hereby granted, free of charge, to any person obtaining a copy of
this software and associated documentation files (the "Software"), to deal with
the Software without restriction, including without limitation the rights to
use, copy, modify, merge, publish, distribute, sublicense, and/or sell copies
of the Software, and to permit persons to whom the Software is furnished to do
so, subject to the following conditions:

    * Redistributions of source code must retain the above copyright notice,
      this list of conditions and the following disclaimers.

    * Redistributions in binary form must reproduce the above copyright notice,
      this list of conditions and the following disclaimers in the
      documentation and/or other materials provided with the distribution.

    * Neither the names of the LLVM Team, University of Illinois at
      Urbana-Champaign, nor the names of its contributors may be used to
      endorse or promote products derived from this Software without specific
      prior written permission.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY, FITNESS
FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT.  IN NO EVENT SHALL THE
CONTRIBUTORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS WITH THE
SOFTWARE.

---------------------------------------------------------------------------

Portions of this software derived from Unicode, Inc:

Copyright 2001-2004 Unicode, Inc.

Disclaimer

This source code is provided as is by Unicode, Inc. No claims are
made as to fitness for any particular purpose. No warranties of any
kind are expressed or implied. The recipient agrees to determine
applicability of information provided. If this file has been
purchased on magnetic or optical media from Unicode, Inc., the
sole remedy for any claim will be exchange of defective media
within 90 days of receipt.

Limitations on Rights to Redistribute This Code

Unicode, Inc. hereby grants the right to freely use the information
supplied in this file in the creation of products supporting the
Unicode Standard, and to make copies of this file in any form
for internal or external distribution as long as this notice
remains attached.

---------------------------------------------------------------------------

Portions of this software derived from sheredom/utf8.h:

This is free and unencumbered software released into the public domain.

Anyone is free to copy, modify, publish, use, compile, sell, or
distribute this software, either in source code form or as a compiled
binary, for any purpose, commercial or non-commercial, and by any
means.

In jurisdictions that recognize copyright laws, the author or authors
of this software dedicate any and all copyright interest in the
software to the public domain. We make this dedication for the benefit
of the public at large and to the detriment of our heirs and
successors. We intend this dedication to be an overt act of
relinquishment in perpetuity of all present and future rights to this
software under copyright law.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND,
EXPRESS OR IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF
MERCHANTABILITY, FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT.
IN NO EVENT SHALL THE AUTHORS BE LIABLE FOR ANY CLAIM, DAMAGES OR
OTHER LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE,
ARISING FROM, OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR
OTHER DEALINGS IN THE SOFTWARE.

For more information, please refer to <http://unlicense.org/>

---------------------------------------------------------------------------

Portions of this software derived from RFC 1320:

Copyright (C) 1990-2, RSA Data Security, Inc. All rights reserved.

License to copy and use this software is granted provided that it
is identified as the "RSA Data Security, Inc. MD4 Message-Digest
Algorithm" in all material mentioning or referencing this software
or this function.

License is also granted to make and use derivative works provided
that such works are identified as "derived from the RSA Data
Security, Inc. MD4 Message-Digest Algorithm" in all material
mentioning or referencing the derived work.

RSA Data Security, Inc. makes no representations concerning either
the merchantability of this software or the suitability of this
software for any particular purpose. It is provided "as is"
without express or implied warranty of any kind.

These notices must be retained in any copies of any part of this
documentation and/or software.

----------------------------------------------------------------------

The bundled llhttp dependency is licensed under the MIT license:

Copyright Fedor Indutny, 2018.

Permission is hereby granted, free of charge, to any person obtaining a
copy of this software and associated documentation files (the
"Software"), to deal in the Software without restriction, including
without limitation the rights to use, copy, modify, merge, publish,
distribute, sublicense, and/or sell copies of the Software, and to permit
persons to whom the Software is furnished to do so, subject to the
following conditions:

The above copyright notice and this permission notice shall be included
in all copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS
OR IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF
MERCHANTABILITY, FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN
NO EVENT SHALL THE AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM,
DAMAGES OR OTHER LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR
OTHERWISE, ARISING FROM, OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE
USE OR OTHER DEALINGS IN THE SOFTWARE.
```

## Zstandard (compiled into `pill-hub` and `pill-node`)

`pill-hub` and every `pill-node` compile in
[Zstandard](https://github.com/facebook/zstd) 1.6.0, through `zstd` 0.13.6 →
`zstd-safe` → `zstd-sys` 2.2.1+zstd.1.6.0, which bundles its C source
(`zstd/lib`). It is statically linked, unmodified. Zstandard is offered under
the BSD License or the GPL-2.0; it is used here under the BSD License. Its
source is in
[`zstd-sys` 2.2.1+zstd.1.6.0](https://crates.io/crates/zstd-sys/2.2.1+zstd.1.6.0)
on crates.io (SHA-256
`f2942abde77c8e89708627091e1001f664c8f50e4979ca99d0d30a4ee5f40127`, pinned in
`pill/Cargo.lock` and `pill/crates/node/Cargo.lock`).

Zstandard's `LICENSE`:

```text
BSD License

For Zstandard software

Copyright (c) Meta Platforms, Inc. and affiliates. All rights reserved.

Redistribution and use in source and binary forms, with or without modification,
are permitted provided that the following conditions are met:

 * Redistributions of source code must retain the above copyright notice, this
   list of conditions and the following disclaimer.

 * Redistributions in binary form must reproduce the above copyright notice,
   this list of conditions and the following disclaimer in the documentation
   and/or other materials provided with the distribution.

 * Neither the name Facebook, nor Meta, nor the names of its contributors may
   be used to endorse or promote products derived from this software without
   specific prior written permission.

THIS SOFTWARE IS PROVIDED BY THE COPYRIGHT HOLDERS AND CONTRIBUTORS "AS IS" AND
ANY EXPRESS OR IMPLIED WARRANTIES, INCLUDING, BUT NOT LIMITED TO, THE IMPLIED
WARRANTIES OF MERCHANTABILITY AND FITNESS FOR A PARTICULAR PURPOSE ARE
DISCLAIMED. IN NO EVENT SHALL THE COPYRIGHT HOLDER OR CONTRIBUTORS BE LIABLE FOR
ANY DIRECT, INDIRECT, INCIDENTAL, SPECIAL, EXEMPLARY, OR CONSEQUENTIAL DAMAGES
(INCLUDING, BUT NOT LIMITED TO, PROCUREMENT OF SUBSTITUTE GOODS OR SERVICES;
LOSS OF USE, DATA, OR PROFITS; OR BUSINESS INTERRUPTION) HOWEVER CAUSED AND ON
ANY THEORY OF LIABILITY, WHETHER IN CONTRACT, STRICT LIABILITY, OR TORT
(INCLUDING NEGLIGENCE OR OTHERWISE) ARISING IN ANY WAY OUT OF THE USE OF THIS
SOFTWARE, EVEN IF ADVISED OF THE POSSIBILITY OF SUCH DAMAGE.
```

## LMDB (compiled into the engine and `pill-node`)

The engine and every `pill-node` compile in [LMDB](https://www.symas.com/lmdb),
through `heed` → `lmdb-master-sys` 0.2.6, which bundles LMDB's C source
(`lmdb/libraries/liblmdb`). It is statically linked, unmodified. The crate's
own license field (Apache-2.0) covers only the Rust bindings; LMDB itself is
under the OpenLDAP Public License, version 2.8. Its source is in
[`lmdb-master-sys` 0.2.6](https://crates.io/crates/lmdb-master-sys/0.2.6) on
crates.io (SHA-256
`aaeb9bd22e73bd1babffff614994b341e9b2008de7bb73bf1f7e9154f1978f8b`, pinned in
`Cargo.lock` and `pill/crates/node/Cargo.lock`).

LMDB's `COPYRIGHT`:

```text
Copyright 2011-2021 Howard Chu, Symas Corp.
All rights reserved.

Redistribution and use in source and binary forms, with or without
modification, are permitted only as authorized by the OpenLDAP
Public License.

A copy of this license is available in the file LICENSE in the
top-level directory of the distribution or, alternatively, at
<http://www.OpenLDAP.org/license.html>.

OpenLDAP is a registered trademark of the OpenLDAP Foundation.

Individual files and/or contributed packages may be copyright by
other parties and/or subject to additional restrictions.

This work also contains materials derived from public sources.

Additional information about OpenLDAP can be obtained at
<http://www.openldap.org/>.
```

LMDB's `LICENSE`:

```text
The OpenLDAP Public License
  Version 2.8, 17 August 2003

Redistribution and use of this software and associated documentation
("Software"), with or without modification, are permitted provided
that the following conditions are met:

1. Redistributions in source form must retain copyright statements
   and notices,

2. Redistributions in binary form must reproduce applicable copyright
   statements and notices, this list of conditions, and the following
   disclaimer in the documentation and/or other materials provided
   with the distribution, and

3. Redistributions must contain a verbatim copy of this document.

The OpenLDAP Foundation may revise this license from time to time.
Each revision is distinguished by a version number.  You may use
this Software under terms of this license revision or under the
terms of any subsequent revision of the license.

THIS SOFTWARE IS PROVIDED BY THE OPENLDAP FOUNDATION AND ITS
CONTRIBUTORS ``AS IS'' AND ANY EXPRESSED OR IMPLIED WARRANTIES,
INCLUDING, BUT NOT LIMITED TO, THE IMPLIED WARRANTIES OF MERCHANTABILITY
AND FITNESS FOR A PARTICULAR PURPOSE ARE DISCLAIMED.  IN NO EVENT
SHALL THE OPENLDAP FOUNDATION, ITS CONTRIBUTORS, OR THE AUTHOR(S)
OR OWNER(S) OF THE SOFTWARE BE LIABLE FOR ANY DIRECT, INDIRECT,
INCIDENTAL, SPECIAL, EXEMPLARY, OR CONSEQUENTIAL DAMAGES (INCLUDING,
BUT NOT LIMITED TO, PROCUREMENT OF SUBSTITUTE GOODS OR SERVICES;
LOSS OF USE, DATA, OR PROFITS; OR BUSINESS INTERRUPTION) HOWEVER
CAUSED AND ON ANY THEORY OF LIABILITY, WHETHER IN CONTRACT, STRICT
LIABILITY, OR TORT (INCLUDING NEGLIGENCE OR OTHERWISE) ARISING IN
ANY WAY OUT OF THE USE OF THIS SOFTWARE, EVEN IF ADVISED OF THE
POSSIBILITY OF SUCH DAMAGE.

The names of the authors and copyright holders must not be used in
advertising or otherwise to promote the sale, use or other dealing
in this Software without specific, written prior permission.  Title
to copyright in this Software shall at all times remain with copyright
holders.

OpenLDAP is a registered trademark of the OpenLDAP Foundation.

Copyright 1999-2003 The OpenLDAP Foundation, Redwood City,
California, USA.  All Rights Reserved.  Permission to copy and
distribute verbatim copies of this document is granted.
```

## Public Suffix List (compiled into `pill-hub` and `pill-node`)

`pill-vault-sync` (linked by `pill-hub` and `pill-node`) compiles in the
[Public Suffix List](https://publicsuffix.org/), ICANN and PRIVATE sections,
through the [`psl`](https://crates.io/crates/psl) crate (MIT or Apache-2.0;
its exact version is pinned in `pill/Cargo.lock` and
`pill/crates/node/Cargo.lock`). It tells where a login's registrable domain
ends, so one kept to some sites is never filled on another's. The list's data is
licensed under the [Mozilla Public License, version 2.0](https://mozilla.org/MPL/2.0/);
its source form is available at
<https://github.com/publicsuffix/list/blob/main/public_suffix_list.dat>.

## keepass-rs (compiled into `pill-hub` and `pill-node`)

`pill-vault-sync` (linked by `pill-hub` and `pill-node`) reads and writes
KeePassXC databases (`.kdbx` v3 and v4) with the
[`keepass`](https://crates.io/crates/keepass) crate
([sseemayer/keepass-rs](https://github.com/sseemayer/keepass-rs)), licensed
under the MIT License. It is built from the copy in `pill/vendor/keepass/`:
version 0.18.9 with the fix `pill/vendor/keepass/PILL.md` tells of, its license
text beside it (`LICENSE`).

## agent-browser's guides (compiled into `pill-node`)

`pill-node` carries the `skill-data` folder of
[agent-browser](https://github.com/vercel-labs/agent-browser) 0.45.0,
unmodified, in `pill/crates/node/src/integrations/agent_browser_skills/`: the
guides its `skills` command prints, which its release binaries leave out. They
are Copyright 2025 Vercel Inc. and licensed under the Apache License, Version 2.0
(`licenses/LICENSE-Apache-2.0.txt` in the apps).

## Inter typeface (embedded in `pill-hub`)

`pill-hub` embeds the [Inter](https://github.com/rsms/inter) typeface,
version 4.001 (`Inter-Regular.ttf` and `Inter-SemiBold.ttf`, unmodified), to
draw the pictures its `render_image` tool makes. The font files and their
license are in `pill/crates/hub/assets/fonts/`. Inter is licensed under the
SIL Open Font License, version 1.1, reproduced in full below:

```text
Copyright 2016 The Inter Project Authors (https://github.com/rsms/inter)

This Font Software is licensed under the SIL Open Font License, Version 1.1.
This license is copied below, and is also available with a FAQ at:
https://scripts.sil.org/OFL


-----------------------------------------------------------
SIL OPEN FONT LICENSE Version 1.1 - 26 February 2007
-----------------------------------------------------------

PREAMBLE
The goals of the Open Font License (OFL) are to stimulate worldwide
development of collaborative font projects, to support the font creation
efforts of academic and linguistic communities, and to provide a free and
open framework in which fonts may be shared and improved in partnership
with others.

The OFL allows the licensed fonts to be used, studied, modified and
redistributed freely as long as they are not sold by themselves. The
fonts, including any derivative works, can be bundled, embedded,
redistributed and/or sold with any software provided that any reserved
names are not used by derivative works. The fonts and derivatives,
however, cannot be released under any other type of license. The
requirement for fonts to remain under this license does not apply
to any document created using the fonts or their derivatives.

DEFINITIONS
"Font Software" refers to the set of files released by the Copyright
Holder(s) under this license and clearly marked as such. This may
include source files, build scripts and documentation.

"Reserved Font Name" refers to any names specified as such after the
copyright statement(s).

"Original Version" refers to the collection of Font Software components as
distributed by the Copyright Holder(s).

"Modified Version" refers to any derivative made by adding to, deleting,
or substituting -- in part or in whole -- any of the components of the
Original Version, by changing formats or by porting the Font Software to a
new environment.

"Author" refers to any designer, engineer, programmer, technical
writer or other person who contributed to the Font Software.

PERMISSION & CONDITIONS
Permission is hereby granted, free of charge, to any person obtaining
a copy of the Font Software, to use, study, copy, merge, embed, modify,
redistribute, and sell modified and unmodified copies of the Font
Software, subject to the following conditions:

1) Neither the Font Software nor any of its individual components,
in Original or Modified Versions, may be sold by itself.

2) Original or Modified Versions of the Font Software may be bundled,
redistributed and/or sold with any software, provided that each copy
contains the above copyright notice and this license. These can be
included either as stand-alone text files, human-readable headers or
in the appropriate machine-readable metadata fields within text or
binary files as long as those fields can be easily viewed by the user.

3) No Modified Version of the Font Software may use the Reserved Font
Name(s) unless explicit written permission is granted by the corresponding
Copyright Holder. This restriction only applies to the primary font name as
presented to the users.

4) The name(s) of the Copyright Holder(s) or the Author(s) of the Font
Software shall not be used to promote, endorse or advertise any
Modified Version, except to acknowledge the contribution(s) of the
Copyright Holder(s) and the Author(s) or with their explicit written
permission.

5) The Font Software, modified or unmodified, in part or in whole,
must be distributed entirely under this license, and must not be
distributed under any other license. The requirement for fonts to
remain under this license does not apply to any document created
using the Font Software.

TERMINATION
This license becomes null and void if any of the above conditions are
not met.

DISCLAIMER
THE FONT SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND,
EXPRESS OR IMPLIED, INCLUDING BUT NOT LIMITED TO ANY WARRANTIES OF
MERCHANTABILITY, FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT
OF COPYRIGHT, PATENT, TRADEMARK, OR OTHER RIGHT. IN NO EVENT SHALL THE
COPYRIGHT HOLDER BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER LIABILITY,
INCLUDING ANY GENERAL, SPECIAL, INDIRECT, INCIDENTAL, OR CONSEQUENTIAL
DAMAGES, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING
FROM, OUT OF THE USE OR INABILITY TO USE THE FONT SOFTWARE OR FROM
OTHER DEALINGS IN THE FONT SOFTWARE.
```

## Windows desktop runtime, installers, and source offer

### Microsoft Edge WebView2 Runtime (Windows)

Pill Desktop for Windows uses Microsoft Edge WebView2 Runtime software provided
by Microsoft Corporation under the Microsoft Software License Terms for
Microsoft Edge WebView2 Runtime.

- **Microsoft data collection and Microsoft Defender SmartScreen notice:**
  Pill Desktop for Windows includes Microsoft Edge WebView2 Runtime software
  provided by Microsoft, and Microsoft Defender SmartScreen is enabled by
  default in WebView2. The Microsoft Edge WebView2 Runtime software may collect
  information about the end user's use of the software and send that
  information to Microsoft to provide services and SmartScreen protection, as
  disclosed in Microsoft's Privacy Statement (<https://aka.ms/privacy>) and the
  Microsoft Edge Privacy Whitepaper
  (<https://learn.microsoft.com/en-us/microsoft-edge/privacy-whitepaper#smartscreen>).
- **Non-endorsement:** Microsoft, Windows, Microsoft Edge, and Microsoft
  Defender SmartScreen are trademarks of the Microsoft group of companies. Pill
  Technologies OÜ is not affiliated with or endorsed by Microsoft.

### NSIS installer runtime and `nsis_tauri_utils.dll` (Windows `.exe` installer)

The Windows NSIS installer (`pill-desktop-v<version>-windows-x86_64.exe`) embeds:

1. **NSIS (Nullsoft Scriptable Install System)** core runtime stub
   (<https://nsis.sourceforge.io/>), licensed under the zlib/libpng license.
2. **NSIS LZMA compression module** (when built with Tauri's default `lzma`
   compression), licensed under the Common Public License Version 1.0 (CPL-1.0,
   <https://opensource.org/license/cpl-1-0>) with the NSIS Special Exception for
   linking compiled code. In accordance with CPL-1.0 Section 3:
   - Contributors disclaim all express and implied warranties and exclude
     liability for indirect, incidental, special, exemplary, or consequential
     damages; any additional provisions in Pill's terms are offered solely by
     Pill Technologies OÜ and not by any NSIS/LZMA contributor.
   - Complete source code for the NSIS LZMA module is publicly available from
     the upstream NSIS source archive at
     <https://sourceforge.net/projects/nsis/files/> (and on request via
     `legal@pill.dev`).
   *(If a release is built with `"compression": "zlib"`, no CPL-1.0 LZMA stub
   is embedded and the entire NSIS decompression stub is under zlib/libpng.)*
3. **`nsis_tauri_utils.dll`** (<https://github.com/tauri-apps/nsis-tauri-utils>),
   Copyright (c) 2019 - present The Tauri Programme within The Commons
   Conservancy, dual-licensed under the MIT License or Apache License, Version
   2.0 (elected under the MIT License reproduced above).

### WiX Toolset v3.14 MSI runtime extensions (Windows `.msi` installer)

The Windows MSI installer (`pill-desktop-v<version>-windows-x86_64.msi`) is generated with
WiX Toolset v3 (`WixUIExtension` and `WixUtilExtension`) and embeds the
precompiled WiX custom action runtime libraries (`uica.dll`, `wixca.dll`).

- **Copyright:** Copyright (c) .NET Foundation and contributors. All rights
  reserved.
- **License:** Microsoft Reciprocal License (`MS-RL`), reproduced verbatim
  below.
- **Source Code Availability (`MS-RL` § 3(A)):** Complete source code for the
  embedded WiX Toolset v3.14 runtime files (`uica.dll`, `wixca.dll`) is
  publicly available at <https://github.com/wixtoolset/wix3/releases> (matching
  the WiX v3.14 release tag used by `tauri-bundler`) and upon request from
  `legal@pill.dev`. Pill's own application files are independent works licensed
  under MIT and are not subject to `MS-RL`.

```text
Microsoft Reciprocal License (Ms-RL)

This license governs use of the accompanying software. If you use the software, you accept this license. If you do not accept the license, do not use the software.

1.  Definitions
The terms "reproduce," "reproduction," "derivative works," and "distribution" have the same meaning here as under U.S. copyright law.

A "contribution" is the original software, or any additions or changes to the software.

A "contributor" is any person that distributes its contribution under this license.

"Licensed patents" are a contributor's patent claims that read directly on its contribution.

2.  Grant of Rights
     (A) Copyright Grant- Subject to the terms of this license, including the license conditions and limitations in section 3, each contributor grants you a non-exclusive, worldwide, royalty-free copyright license to reproduce its contribution, prepare derivative works of its contribution, and distribute its contribution or any derivative works that you create.

     (B) Patent Grant- Subject to the terms of this license, including the license conditions and limitations in section 3, each contributor grants you a non-exclusive, worldwide, royalty-free license under its licensed patents to make, have made, use, sell, offer for sale, import, and/or otherwise dispose of its contribution in the software or derivative works of the contribution in the software.

3.  Conditions and Limitations
     (A) Reciprocal Grants- For any file you distribute that contains code from the software (in source code or binary format), you must provide recipients the source code to that file along with a copy of this license, which license will govern that file. You may license other files that are entirely your own work and do not contain code from the software under any terms you choose.

     (B) No Trademark License- This license does not grant you rights to use any contributors' name, logo, or trademarks.

     (C) If you bring a patent claim against any contributor over patents that you claim are infringed by the software, your patent license from such contributor to the software ends automatically.

     (D) If you distribute any portion of the software, you must retain all copyright, patent, trademark, and attribution notices that are present in the software.

     (E) If you distribute any portion of the software in source code form, you may do so only under this license by including a complete copy of this license with your distribution. If you distribute any portion of the software in compiled or object code form, you may only do so under a license that complies with this license.

     (F) The software is licensed "as-is." You bear the risk of using it. The contributors give no express warranties, guarantees, or conditions. You may have additional consumer rights under your local laws which this license cannot change. To the extent permitted under your local laws, the contributors exclude the implied warranties of merchantability, fitness for a particular purpose and non-infringement.
```

### Host-fetched third-party agent CLIs (not redistributed)

Third-party agent CLIs such as Claude Code (published by Anthropic) and Codex
(published by OpenAI) are not bundled, hosted, mirrored, or redistributed in
Pill installers or VM images. When you enable a harness, `pill-node` downloads
the official, unmodified release package directly from its publisher onto your
machine, verifies its SHA-256 digest, unpacks it verbatim (preserving upstream
license and notice files), and mounts it read-only into your local VM under
that publisher's own terms and licenses. Pill is an independent product by Pill
Technologies OÜ and is not built by, affiliated with, sponsored by, or endorsed
by Anthropic or OpenAI.

### Three-year written offer for GPL-2.0 / LGPL-2.1 Corresponding Source

For any component licensed under GPL-2.0 or LGPL-2.1 distributed with a Pill
release — including statically linked `libgit2` 1.9.7 / `LibXDiff`
(`deps/xdiff`) in `pill-node` and the Linux kernel / GPL-2.0 packages inside
`pill-vm-image-*.tar.gz` — Pill Technologies OÜ hereby offers, valid for at
least three (3) years from the date of our last distribution of that release,
to provide any third party with a complete machine-readable copy of the
Corresponding Source code (including exact kernel configurations, vendored
sources, patches, and build scripts) at no charge via electronic download, or
on a physical medium for a charge no more than our reasonable cost of
physically performing source distribution.

To request Corresponding Source, contact:

```text
Pill Technologies OÜ (Estonian Registry Code 17658519)
Attn: Open Source Compliance / Legal
Harju maakond, Tallinn, Kesklinna linnaosa, Ahtri tn 12, 15551, Estonia
Email: legal@pill.dev
Subject: OSS Source Request — Pill (<RELEASE_VERSION>)
```

The standalone written offer file (`notices/WRITTEN_OFFER.txt` in the Windows
desktop installer, `WRITTEN_OFFER.txt` in release tarballs) accompanies each
Windows release.
