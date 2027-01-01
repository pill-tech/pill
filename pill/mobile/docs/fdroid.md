# Pill on F-Droid and other stores without Google services

`scripts/build-android.sh --flavor foss` builds the app these stores take. There are two places for it, and only
the first has it so far:

- **Phase 1, our own F-Droid repository: live.** `https://fdroid.pill.dev/repo` serves signed foss releases of `dev.pill.app`,
  beginning with 1.0.0 (2) and 1.0.1 (10001900). People add it to their F-Droid app from <https://fdroid.pill.dev/>. What it offers now is on
  that page and in [`index-v2.json`](https://fdroid.pill.dev/repo/index-v2.json).
- **Phase 2, F-Droid's main repository: not submitted.** Pill is not in the catalog the F-Droid app comes with. That one is
  F-Droid's own (`fdroiddata`), which builds and reviews each app itself. `dev.pill.app.yml` here is the draft of the recipe, and
  [what is left to do](#before-phase-2-can-be-submitted) is at the end.

## What the foss flavor is

The same app as `play` with no Firebase or Google Play services code, so no push: new messages arrive while Pill runs.

- `scripts/check-foss-apk.sh` reads the built file and fails the build when a dex names a class of Firebase, ML Kit,
  Play services, Google Play's own libraries or Google's data transport. It also fails when any of these is in the file: one
  of those libraries' `.properties` files, the open-source notices `play` gathers from inside them, the dependency list, or
  the Git commit. `build-android.sh` runs it on every foss build. It can only tell that the dependency list is off in a
  signed APK: an unsigned one has no signing block to hold it. It goes by the names left after R8, which drops and renames
  classes.
- F-Droid's source scanner reads Gradle files a line at a time and does not notice the `play` flavor's Firebase lines, as they
  start with `"playImplementation"` and `if (googleServices)`. A quiet scan therefore says nothing about Google code. The
  check of the built file is the proof.
- Tink (`com.google.crypto.tink`) and ZXing (`com.google.zxing`) stay: both are Apache-2.0.

## Versions

A release tag `mobile-vX.Y.Z` gives the name and code (`scripts/android-version.sh`), and `X.Y.Z` is
`X * 10000000 + Y * 100000 + Z * 1000 + 900`. Google Play and our own repository both have such codes already (1.0.2 is 10002900 in
each), and no store goes back to a lower one, so every later build needs its tag's code too.

Each release needs `fastlane/metadata/android/en-US/changelogs/<version code>.txt`, at most 500 characters. Another language can have
its own in its folder; where it has none, F-Droid shows the `en-US` one.
`2.txt` belongs to 1.0.0 (2), which had no tag code.

## Store texts and pictures

F-Droid reads every language's folder in `fastlane/metadata/android/` at the root of the repository: `en-US`, `zh-CN` and `zh-TW` so
far. Each has the three texts, in UTF-8:

| File | At most |
|---|---|
| `title.txt` | 50 characters, and `Pill` alone |
| `short_description.txt` | 80 characters, with none of `.`, `!` and `?` at the end, which `fdroid lint` refuses |
| `full_description.txt` | 4000 characters |

To add a language, add its folder, named as `pt-BR` is, with all three. `publish-fdroid-repo.sh` takes every folder there, and stops at
one that lacks a text or is not named as a language is.

Pictures and changelogs are needed in `en-US` alone, which F-Droid falls back on. The pictures are still to come from Pill Marketing,
with no other company's logo in them (gate `V1-03`):

| File | Size |
|---|---|
| `images/icon.png` | 512 x 512 |
| `images/featureGraphic.png` | 1024 x 500 |
| `images/phoneScreenshots/1.png`, `2.png`, ... | as taken |
| `images/sevenInchScreenshots/`, `images/tenInchScreenshots/` | as taken |

Give each screenshot in a folder a name of its own before the extension: `1.png` and `2.jpg`, never `1.png` and `1.jpg`. The script
adds a hash after that name, so two that share it are put in order by their hashes.

## Phase 1: our own repository

`https://fdroid.pill.dev/repo`, static files in the Cloudflare R2 bucket `fdroid-pill-dev` (Western Europe) behind that domain. Not
Cloudflare Pages: it takes no file over 25 MiB, and the APK is about 70. Both the bucket and the domain are live.

### Three keys

| Key | Signs | If it is lost or changed |
|---|---|---|
| `pill-foss-release` | `Pill-foss.apk`, here and in every store that takes the foss build | installed apps take no update |
| `pill-fdroid-repo` | the repository's index alone | everyone who added the repository has to add it again |
| `pill-upload` | uploads to Google Play, which signs what it delivers itself | Google replaces it |

The first two are RSA 4096 and are kept in the Keychain, never in this repository or its CI. The script stops if they are one key.

Both are made with `-validity 10000`, some 27 years. It has to be written out: without it `keytool` makes a certificate of 90 days.

```sh
keytool -genkeypair -keystore /path/pill-fdroid-repo.p12 -storetype PKCS12 -alias pill-fdroid-repo \
  -keyalg RSA -keysize 4096 -validity 10000   # asks for the password and the name
keytool -list -v -keystore /path/pill-fdroid-repo.p12 -alias pill-fdroid-repo   # "Valid from: ... until: ..."
```

`pill-foss-release` is made the same way, under its own alias and in its own file. The script refuses a repository key that expires
within six months. It does not read the dates of the APK's.

### Build it, then publish it

```sh
read -rs PILL_FDROID_REPO_KEYSTORE_PASS && export PILL_FDROID_REPO_KEYSTORE_PASS   # typed, so not in the shell's history
scripts/publish-fdroid-repo.sh --apk build/android/Pill-foss.apk --repo-keystore /path/pill-fdroid-repo.p12 \
  --expected-apk-sha256 <the foss certificate> --existing-repo /tmp/live/repo --out /tmp/site
```

`PILL_FDROID_REPO_KEY_PASS` is read the same way when the key's own password differs.

That is a dry run: it builds the whole site in `--out`, checks it and uploads nothing. `python3 -m http.server -d /tmp/site` shows
it. The same with `--publish`, a new `--out`, and `R2_ENDPOINT`, `AWS_ACCESS_KEY_ID` and `AWS_SECRET_ACCESS_KEY` set uploads it. The script's
header lists every option.

- **The APK.** Refused unless it is signed, by one key, with a v2 or v3 signature that verifies; is `dev.pill.app` and not
  debuggable; and passes `check-foss-apk.sh`, `check-elf-alignment.sh` and `check-release-dex.sh`. `--publish` also needs `--expected-apk-sha256`, which
  keeps a debug or test key out as long as the right one is given.
- **The versions already there.** `--existing-repo` is a copy of the live `repo/`: its APKs and its `index-v2.json`, which holds the day
  each was added. Each is checked again, but for its native libraries and dex. `--publish` reads the live index first and stops if a
  version in it would go missing or become another file, if the new index is not newer, or if the repository's address or key is not
  the one people have added.
- **A bucket with an `index-v2.json` and no `entry.jar`** also stops it. If the very first upload was cut short, delete
  `repo/index-v2.json` and publish again. If the repository was live before, put its `entry.jar` back.
- **The index.** fdroidserver 2.4.6 makes it, in F-Droid's `buildserver-trixie` image, both pinned by SHA-256. The image holds what
  fdroidserver needs, not fdroidserver itself, so the release is fetched from PyPI. The container is given the key and no network.
  `--local-fdroid` runs the `fdroid` on this machine instead, for a dry run alone. The app's fields come from `dev.pill.app.yml` and
  its texts, in every language, from `fastlane/`.
- **The check.** Every APK is in the index with its SHA-256, version and signer; every language's texts are there whole; every file the
  index names is there; `entry.jar` names this index; and it and `index-v1.jar`, which older clients read, each hold the file beside
  them and are signed with this key. `jarsigner -verify -strict` answers 4 for that, not 0: no authority vouches for the key. It answers 0 for a jar that is not signed,
  and 4 again for a certificate that has expired, is not valid yet or expires within six months, each of which the script refuses by
  its words.

### The order of the upload

1. APKs, icons and pictures.
2. `index-v2.json`, `index-v1.json` and `index-v1.jar`, then `entry.json`.
3. `entry.jar`, which clients read first. It is then read back and compared, and so is `index-v2.json`.
4. The landing page: `index.html`, `repo-qr.svg`, `icon.png`, `robots.txt`.

A file whose name no other bytes will ever have is cached for a year (`immutable`): an APK, its icons, and pictures named by their
own hash. `entry.jar` is asked for again each time (`no-cache`): Cloudflare caches a `.jar` by itself but not a `.json`, and an old
one beside a new index does not match it. Everything else is cached for five minutes. `diff/` is among the latter, as fdroidserver
writes `diff/<older index>.json` again for each new index. So are screenshots, though the script adds a hash to their names
(`1.png` goes up as `1.<hash>.png`, still in the order of the names): another picture is another file, and an index still in a
cache keeps the one it names. The script makes no diffs: with one app the whole index is a few kilobytes.

### The live setup

The one-time setup is done, and has to stay as it is:

- The SHA-256 of `pill-foss-release` is registered with Google (gate `F-04`) and is in
  [`pill.link/.well-known/assetlinks.json`](https://pill.link/.well-known/assetlinks.json), so pairing links open this build by
  themselves.
- The landing page is made from `../fdroid/index.html.tmpl` and goes up with every publish.
- The domain is connected to the bucket. R2 serves no `index.html` for a folder, so the domain has two rules in Cloudflare:

  | Rule | When the path is | Then |
  |---|---|---|
  | Transform Rule, rewrite | exactly `/` | `/index.html` |
  | Redirect Rule, 302, without the query | exactly `/repo` or `/repo/` | `https://fdroid.pill.dev/` |

  The second is for a phone's own camera, which opens the QR code's address in the browser, and for anyone who pastes the
  repository's address there. It has to be a redirect: with a rewrite, the page's links would point into `/repo/repo/`. F-Droid
  asks only for files below `/repo/`, which neither rule touches.

### Every publish from now on

Give `--existing-repo` a fresh copy of the live `repo/` each time. It keeps the earlier APKs and the day each was added; without
it `--publish` stops, as those versions would go missing.

Afterwards, and after any change to the domain or its rules, check that all three paths reach the page and that the repository's
files still answer. The first three lines must each end in `200 https://fdroid.pill.dev/`, the last in `200` and its own address:

```sh
for page in / /repo /repo/ /repo/entry.jar; do
  curl -sL -o /dev/null -w '%{http_code} %{url_effective}\n' "https://fdroid.pill.dev$page"
done
```

If the page's template, the repository's address or key, or the code that draws the QR code (`pill/client/app/src/qr.ts`) changed,
scan the code twice, with the camera and with F-Droid, and tap **Add to F-Droid** on a phone that has it. A new version alone
changes the page, but not the QR code.

## F-Droid's build machine

Read from `registry.gitlab.com/fdroid/fdroidserver:buildserver-trixie` (`sha256:dee12d53...`) on 25 December 2026, with the
scanner of fdroidserver 2.4.6:

| Part | There | What the recipe does |
|---|---|---|
| Java | OpenJDK 21 | nothing |
| Gradle | its launcher fetches the wrapper's 9.8.2, against F-Droid's own list of checksums | nothing |
| Node | none; Debian has 20, the app needs 22.4 or newer | installs 22.24.0, checked by SHA-256 |
| Android SDK | licenses accepted; no platform and no build tools | nothing yet: not tried with API 37 |
| Rust | none; Debian has rustup | nothing yet: needed to build the two modules below |

`gradleprops` is passed on as written, with no `$$VERSION$$` filled in, so the recipe adds the version to `gradle.properties`
in `prebuild`.

## Prebuilt binaries: what phase 2 has to settle

The scanner refuses every `.wasm` it finds. In this repository it stops at 11 files. Eight are in folders the app is not built
from, which the recipe removes. Three are not (sizes at tag `v1.0.4`; the two modules change with each rebuild):

| File | Bytes | Built from |
|---|---|---|
| `pill/client/app/src/deliverables/office/wasm/pill_office_wasm_bg.wasm` | 2,242,240 | `pill/crates/office-wasm`, by its `scripts/sync-client-wasm.sh` |
| `pill/client/app/src/deliverables/pdf/wasm/pill_pdf_wasm_bg.wasm` | 17,032,696 | `pill/crates/pdf-wasm` and Darkline, by its `scripts/sync-client-wasm.sh` |
| `pill/crates/pdf-wasm/assets/standard-fonts.bin` | 264,801 | fourteen PDFium fonts, packed by `pill/crates/pdf-wasm/scripts/pack-assets.py`; data, not code |

The app ships more, from npm, seen in the assets of our signed foss APK 1.0.4 (version code 10004900, SHA-256
`7a341785a272750a231e750ea190aeef1aac27decfd323b9c211c50029e6fa2a`). Each npm module in it is the same bytes as the one in its
package. Only `@pierre/patches` holds the source of its module (`dist/patch.wat`, joined into one file). Every file below also has
a `.br` copy beside it.

| In `assets/public/assets/` | Bytes | From | License | Used for |
|---|---|---|---|---|
| `pill_pdf_wasm_bg-*.wasm` | 17,032,696 | this repository | MIT | editing and comparing PDFs |
| `f_office_wasm_bg-*.wasm` | 12,029,226 | `@f-office/core` 0.14.0 | MIT | laying out Word files as pages |
| `wasm_bg-*.wasm` | 2,546,925 | `@ironcalc/wasm-xlsx` 0.9.1 | MIT or Apache-2.0 | spreadsheet formulas |
| `pill_office_wasm_bg-*.wasm` | 2,242,240 | this repository | MIT | editing Office files |
| `libheif-bundle-*.js` (two) | 2,031,158 and 2,030,701 | `libheif-js` 1.23.7 | LGPL-3.0 | HEIC photos |
| `dist-V1uX8nHZ.js` | 577,546 | `@pierre/diffs` 1.7.3, with the 5,753-byte module of `@pierre/patches` 0.0.1 in it | Apache-2.0 | the module, nothing: see below |
| `dist-DBqgD2v-.js` | 572,399 | `@pierre/highlights` 0.7.0 | Apache-2.0 | code colors |
| `wasm-Qg7ALq3X.js` | 212,004 | `@shikijs/engine-oniguruma` 4.6.0, through `@pierre/diffs` | MIT | nothing: see below |
| `html-yatL0RYY.js` | 128,949 | `@pierre/words` 0.3.0 | Apache-2.0 | Markdown |

- The scripts, from `libheif-bundle-*.js` down, hold their module as base64 text, and Oniguruma's is gzipped first. The scanner
  goes by file name and will not see them, so the merge request has to name them. The last four are named in full because other
  files begin the same way; the part after the dash changes with the content.
- Oniguruma belongs to the Shiki highlighter that `@pierre/diffs` can use instead of `@pierre/highlights`. The app always asks for
  `highlights` (`codeOptions` in `pill/client/app/src/md/pierre.ts`), so it ships this module and never loads it.
- `@pierre/patches` is one of two libraries `@pierre/diffs` can compare text with. It uses the other, `diff` (jsdiff, plain
  JavaScript), unless `preferredDiffLib` says otherwise, and the app never sets that. So the app ships this module and never runs
  it. The rest of the file is `@pierre/diffs`, which the app needs.
- `@p10node/office-engine` has no WebAssembly that we found; its worker is one prebuilt script of 2.2 MB. `pdfjs-dist` and
  `three` have `.wasm` files in their packages that the app does not ship.
- `@pierre/highlights`, `@pierre/patches` and `@pierre/words` name no source repository in their packages. It is
  [`pierrecomputer/pierre`](https://github.com/pierrecomputer/pierre) (Apache-2.0), in `packages/` under the same names.
  They are written as WebAssembly text. Highlights and words are built with `packages/wat-tools`, patches with its own
  `scripts/build.ts`; all three use wabt (which `wat2wasm` is part of) and Binaryen. Built from these commits, all three modules
  came out the same bytes as in the APK:

  | Package | Commit |
  |---|---|
  | `@pierre/highlights` 0.7.0 | `993f0b4a46795e9ea5c4604ae202ca9dcfb14f09` (tag `highlights-v0.7.0`) |
  | `@pierre/patches` 0.0.1 | `9dcc41400d7c101cffeb6b6fae5bdf250d087ab6` (no tag) |
  | `@pierre/words` 0.3.0 | `4100176d8a3fe58f7c8e5fddf27dde64dc688ea1` (tag `words-v0.3.0`) |

  Use the Node.js and Bun versions in that repository's `.prototools`. `@pierre/words` takes its Unicode tables from the Node.js
  that builds it: 24.11.0 (Unicode 16) gives the same bytes, 26.15.1 (Unicode 17) does not.
- The licenses of `libheif-js` (LGPL-3.0, section 4) and the `@pierre/*` packages (Apache-2.0) are covered already, in
  `THIRD_PARTY_NOTICES.md`, `NOTICE` and `pill/docs/licenses.md`; the first two and the license texts are in the app itself,
  in its web client's `licenses/`. Still missing are the texts of other npm packages, Shiki's among them, and of the Rust crates
  inside the WebAssembly: "Still to do", item 2, in [`licenses.md`](../../docs/licenses.md).

For each module there are two ways: build it from its source in the recipe, or leave its feature out of a foss web build. PDF
and Office editing, formulas, page layout and HEIC are each loaded only when used, so they can be left out one at a time. Code
colors and Markdown are part of every thread, so those two have to be built from source. The modules of Oniguruma and
`@pierre/patches` can be left out at no loss. `@pierre/diffs` imports `@pierre/patches` by name (`dist/utils/diffLibs.js`), so a
build without it needs a stand-in; we have not tried one. Nothing is decided.

## Same source, same file

Two signed foss builds made one after the other on one machine, the second after `gradlew clean`, were the same bytes. That
covers the Android half alone: both used one web build. Not tried: building the web client twice, another machine, and
F-Droid's own image. Our two modules are known not to come out the same on different hosts (`sync-client-wasm.sh` in
`pill/crates/office-wasm`), which `Binaries:` in the recipe needs, so phase 2 has to solve that too or let F-Droid sign its own build.

## Before phase 2 can be submitted

1. Decide on each module above.
2. Put the SHA-256 of `pill-foss-release` in `AllowedAPKSigningKeys` in `dev.pill.app.yml`, in lower case and without colons. The key
   is already registered with Google (gate `F-04`) and in `pill.link/.well-known/assetlinks.json`.
3. Check the license notices once the modules are decided. The app carries them in `licenses/` and shows them offline, under Settings,
   General, About, Open Source Licenses. A module built another way or left out may change them: edit the originals, then run
   `node pill/scripts/client-licenses.mjs`. The texts of some npm packages and of the Rust crates in the WebAssembly are still
   missing ("Still to do" in `pill/docs/licenses.md`).
4. Make a `mobile-v` release tag, with `Pill-foss.apk` attached to its GitHub release, and fill in the recipe's commit.
   Publish that release as **not the latest** (`gh release create --latest=false`): the Linux downloads in `README.md` go to
   `releases/latest`. `.github/workflows/deploy-app-pages.yml` starts on every published release and skips a `mobile-v` one;
   run by hand, it still refuses its tag, as `mirror.yml`, which is only ever run by hand, does.
5. Run the recipe with `fdroid build` on F-Droid's image. It has only been read so far, never run.
