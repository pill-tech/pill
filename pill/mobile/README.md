# Pill mobile (iOS & Android)

The Pill app for iPhone, iPad and Android: a [Capacitor](https://capacitorjs.com) shell around the same web client
every browser runs (`pill/client/app/dist`), bundled into the binary, plus a thin native layer for what a browser
cannot do (push decryption, lock-screen answers, the Keychain / Keystore, the camera, biometrics, the share sheet).

**Connect-only.** The app pairs with a hub the way a browser does (pill.link E2EE relay or a direct / Tailscale
address). It never runs `pill-node` and never runs an agent harness. The web client ships inside the binary; a newer one comes
with a store build, or as a signed in-app UI update (below).

```
mobile/
  package.json, capacitor.config.ts   Capacitor 9 (appId dev.pill.app, webDir ../client/app/dist, no server.url)
  ota-compat.json                      the oldest app a release's web UI is offered to, and the version the apps are at now
  bridge-contract.json                 every PillNative method and event: which app has it, since when, and whether the web does without it
  native-shells.json                   the bridge of each app version that is out, as it was built: added to, never edited
  scripts/sync-web.mjs                 check the web build, then `cap sync` it into both apps
  scripts/gen-push-vectors.mjs         write / check test-vectors/push-e2e-vectors.json (node:crypto)
  test-vectors/push-e2e-vectors.json   pill.push.v1 vectors every implementation must match byte for byte
  test-vectors/ota-zip-vectors.json    archives the update's unzippers take or refuse (scripts/gen-ota-zip-vectors.py)
  test-vectors/ota-page-vectors.json   pages an update's index.html may and may not be, as pack-web-ui.py and sync-web.mjs read them
  test-vectors/ota-verify-vectors.json signed manifests an in-app web UI update takes or refuses (written by pill/crates/release/tests/ota_vectors.rs)
  ios/                                 Swift: app, PillNative plugin, notification service + share extensions
  android/                             Kotlin: app, PillNative plugin, FCM service (play flavor), quick-approve receiver
  fdroid/                              our own F-Droid repository: its landing page, and what publish-fdroid-repo.sh calls
```

The web side of the bridge is `pill/client/app/src/platform/` (`getPlatform()`), which falls back to browser APIs
on the web and calls `window.__PILL_DESKTOP__` in the desktop app.

## Build

Heavy builds run on the cloud sandbox, never on a laptop:

```sh
npm ci                      # in pill/client/sync first (the app builds @pill/sync from source), then:
npm ci                      # in pill/client/app, then:
npm run build               # pill/client/app -> dist/
cd ../../mobile && npm ci
npm run sync                # checks ../client/app/dist, then `cap sync` (copies it into ios/ and android/)
npm run test:vectors        # vectors on disk match the generator
npm test                    # static checks, every scripts/*.test.mjs: sync, iOS shell and keyboard, store hardening
                            # (after npm ci; CI runs it and test:vectors on any pill/mobile change)
cd android
./gradlew testPlayReleaseUnitTest                                         # JVM tests of the play flavor
./gradlew testFossReleaseUnitTest                                         # and of foss, on its own: never with a play task
```

Android for Google Play: `scripts/build-android.sh --bundle` (or `PILL_ANDROID_FORMAT=aab`) builds `build/android/Pill.aab`
with `bundlePlayRelease` (R8-minified; signed with the `PILL_ANDROID_KEYSTORE*` variables, unsigned without them). Every
build then runs `scripts/check-elf-alignment.sh`, which fails it unless each 64-bit native library is aligned for 16 KB
pages. `PILL_ANDROID_VERSION_CODE` and `PILL_ANDROID_VERSION_NAME` set the version (default 1 and 1.0, but for a
build that ships, below);
the name is one to three numbers with an optional semver suffix, as `1.2.0` or `1.2.0-beta.1`. `--tag mobile-v1.2.0`
(or `--tag HEAD`, the tag on this commit) works both out from a release tag, always the same way
(`scripts/android-version.sh`); a variable that is set wins over it, and with no `--tag` no tag is read.

The Android app has two flavors. `play`, the default, has push over Firebase Cloud Messaging. `foss`
(`scripts/build-android.sh --flavor foss`, giving `build/android/Pill-foss.apk`) is for F-Droid and stores without Google
services: it has no Firebase or Google Play services code, so no push, and `scripts/check-foss-apk.sh` fails the build if any
gets in. `PushBridge` is what the two share, `FlavorPush` in `src/play` and `src/foss` is where they differ. Google Play's own
rating sheet is in `play` alone the same way (`ReviewBridge`, `FlavorReview`). See [`docs/fdroid.md`](docs/fdroid.md).

play also carries the open-source notices inside Google's libraries (`third_party_licenses.txt` in any `.aar`), as the
Android SDK License asks: `generatePlay*GoogleNotices` gathers them into `play-licenses/` in the app's own assets, never
under `public/`, in the repository, or in an in-app UI update, and `scripts/check-play-notices.sh` fails a play build without them.

iOS: `ios/project.yml` is the project ([XcodeGen](https://github.com/yonaskolb/XcodeGen));
`xcodegen generate --spec project.yml --project-root App --project App` in `ios/` writes `App/App.xcodeproj`
(`scripts/build-ios-ipa.sh` does it, then archives an ad-hoc `.ipa`; `scripts/build-android.sh` builds the `.apk`, or with `--bundle` the Play `.aab`). The shared Swift code (`ios/PillCore`) is a Swift package whose tests
(`swift test` in `ios/PillCore/`) check the vectors without Xcode.

iOS for App Store Connect: `scripts/build-ios-ipa.sh --app-store` exports `build/ios/Pill-AppStore.ipa` (the ad-hoc
build is `build/ios/Pill.ipa`), and `--upload` with it sends the build instead, which needs a new
`PILL_IOS_BUILD_NUMBER` each time. The script's header lists the variables for the version, an App Store Connect API
key and manual signing.

Every iOS build stops unless `App.app` and its three extensions are signed with the App Group
(`com.apple.security.application-groups`), which a wildcard provisioning profile cannot carry; the archive is checked
before any upload. `scripts/build-ios-ipa.sh --verify-ipa <path>` makes the same check of an `.ipa` already built.

## In-app UI updates

Between store builds the app can take a newer web client alone (never native code) from Pill's own release server. It
fetches the channel's release manifest and its signature from `releases.pill.dev`, takes it only when the release root in
this build signed those exact bytes, then downloads that release's `pill-web-ui-v<version>.zip`, checks its size and
SHA-256, unpacks it beside the app's data and waits. It is loaded when the person says so. If the page has not said it
runs (`otaConfirmBoot`) 30 seconds later, or the app died before it did, the app goes back to the UI before it and never
takes that one again. A newer app from the store always starts on its own UI.

- Engine: `ios/PillCore/Sources/PillCore/Ota{Verifier,Zip,Manager}.swift` and `PillOta.swift`; `Ota{Verifier,Zip,Manager}.kt`
  and `PillOta.kt` in Android's `src/play`. Both follow `pill/crates/release` and share the vectors in `test-vectors/`.
- **Channel:** a build trusts one channel and holds that channel's root alone. It is `stable`, but for a dogfood build:
  `scripts/build-ios-ipa.sh --ota-channel redpill` or `scripts/build-android.sh --ota-channel redpill`. App Store builds,
  App Bundles and foss refuse `redpill`.
- **foss** has no updater compiled in: F-Droid updates the app whole. `src/foss` answers the page that there is none, and
  `scripts/check-foss-apk.sh` fails a build that names an updater's class or address.
- Every built app is read for it: `verify_ota_channel` in `build-ios-ipa.sh` (`--verify-ipa` too), and
  `scripts/check-ota-channel.sh <apk|aab> <stable|redpill>`.
- **Versions that ship:** a build for phones is `ota-compat.json`'s `current_native_version` and refuses any other, a
  pre-release of it too. It also stops unless `native-shells.json` has that version with the bridge the checkout builds. That
  is every iOS build (dogfood, ad hoc and App Store alike: all are signed), and on Android `redpill`, an App Bundle and a
  signed `play` APK. Dogfood counts as shipped: its phones take in-app updates as any other's do. foss and local Android
  builds (debug, or `--release` with no keystore) are any version. A stable Android build refuses a
  `PILL_ANDROID_VERSION_NAME` with no code or tag beside it: its version code would be 1.
- **Dogfood build numbers:** with `--ota-channel redpill`, iOS's build number is the time in UTC and Android's version code
  the minutes since 1970, so a rebuild is always newer; neither may be 1 or less. `build-ios-ipa.sh` prints the `.ipa`'s own version and build number for the install page's
  `manifest.plist`.
- The web build must say its version (`PILL_APP_VERSION` when `pill/client/app` is built): with none the app cannot tell
  what is newer, and takes nothing. The build scripts refuse one that ships, as above, and warn for a local one.

### A web UI newer than its app

Every release's web UI runs in apps installed long before it, down to `min_native_version` in `ota-compat.json`: that is
signed into the manifest (`pill-redpill-release`, `pill-release-sign` and `pill-release sign` take it from the release's
commit and refuse a lower one), and an older app is offered nothing. `1.0.0` is the first dogfood apps that take updates, which say `1.0`.
`bridge-contract.json` lists the bridge, and
`node pill/scripts/check-mobile-ota-compat.mjs` (in `npm test` here, CI and every release) holds both apps and the web
client to it.

Adding or changing a method or an event of `PillNative`:

1. Add it on both platforms, or on one with `platforms` naming it.
2. List it in `bridge-contract.json`, with `introduced_in` the version of the app that will first have it: above every one in
   `native-shells.json`, which the check holds it to. When apps are out at `current_native_version` already, raise that in
   `ota-compat.json` first. Where one app has had it longer, give each its own: `{"ios": "1.0.3", "android": "1.0.0"}`.
3. If the web client can do without it, mark it `fallback_safe` and add its case to
   `pill/client/app/src/platform/otaCompat.test.mjs`, which runs the bridge against an app that lacks it.
4. If it cannot, raise `min_native_version` to that version. Phones on older apps then keep the UI they have until they
   update from the store.

Beginning a new app version, before its first build for phones, dogfood too, whether or not native code changed (a store
build for the web UI alone needs one as well):

1. Raise `current_native_version` in `ota-compat.json`. Leave `min_native_version`, unless the web client needs the new app.
2. Add the version to `native-shells.json`, below the others: every method and event `bridge-contract.json` gives each
   platform (the last entry's again when neither changed), and as `commit` the last commit that changed native code. It must
   be on `main`: a branch's commit is gone once it is squashed or rebased.
3. Add its hash to `kept` in `scripts/ota-compat-guard.test.mjs`, which holds each entry as it is ("the apps that are out are
   kept as they were built" prints it when it fails).
4. `node pill/scripts/check-mobile-ota-compat.mjs --ships <version>`: what the build scripts ask before they build one.

Once a version is on a phone, never edit its entry.

The check reads the web client's every use of the plugin, and one it does not understand (the plugin taken apart, kept in a
field, handed to a function elsewhere) fails it: call the plugin plainly.

An argument or an answer changed under an old name is not seen by the check: give it a new name, or raise the floor.

`node pill/scripts/classify-mobile-release.mjs --base <ref> --head <ref>` says whether what changed between two commits
needs a new app (`native_required`) or is reached by the web UI update alone (`ota_only`). A version begun with the bridge
the last one had, as the store builds of `stable` for its web UI alone are, is `ota_only`: dogfood needs no new app for it.

## `pill.push.v1`

The hub seals every notification to the device's X25519 push key; APNs / FCM and the pill.link relay
(`POST /v1/push/send`) carry only ciphertext, beside the id of the hub that sent it:

- iOS: `{"aps":{"mutable-content":1,"alert":{…},"sound":"default"},"pill":{"v":1,"ct":"<envelope>","h":"<hub_id>"}}`
  (silent: `"aps":{"content-available":1}`), opened by the notification service extension. A `dismiss` is always
  sent silent and handled by the app (`AppDelegate`): the extension cannot suppress an alert (Pill has no
  notification filtering entitlement), so should one arrive as an alert it shows the passive fallback;
- Android: data-only, `{"v":"1","ct":"<envelope>","h":"<hub_id>","c":"<collapse_id>","p":"high|normal|silent"}`,
  opened by the FCM service.

pill.link does not bind a device token to a hub, so a hub the device never paired with could still reach it. The
device checks `h` against its paired hub (`push.hub_id`) before opening anything: a missing or different `h` is
dropped silently on Android, and on iOS (where the extension must deliver something) shown as the passive,
soundless fallback with no actions, badge or thread. An envelope from the paired hub that does not open or parse
shows the fallback.

```
envelope = 0x01 || eph_pk (32) || nonce (12) || AES-256-GCM(key, nonce, aad = info, utf8(json))
           a hub seals at most 2800 bytes (APNs / FCM cap a payload at 4 KiB); a device opens up to 3072 (the wire cap)
shared   = X25519(device_sk, eph_pk)                  refuse all-zero
salt     = SHA-256(eph_pk || device_pk)
info     = "pill.push.v1\0" || hub_id || "\0" || device_id   (each id 1-128 printable ASCII, 0x21-0x7e)
key      = HKDF-SHA256(ikm = shared, salt, info, 32)
key id   = lowercase hex of SHA-256("pill.push.keyid.v1\0" || device_pk)[0..8]
```

Binary values are unpadded base64url, decoded strictly: refuse `=` padding, `+` or `/`, a length of 1 mod 4, and
non-zero leftover bits (the decoded bytes must re-encode to the same text).

The decrypted JSON is read the same way on every device (`parsePushPayload` in `platform/pushCrypto.ts` is the
reference; `payloads` in the vectors pin it). It is JSON exactly as `JSON.parse` reads it: a later duplicate key
wins, numbers are doubles (`1.0` is 1, `1e400` is infinite), `\u` escapes count in keys too. Every string kept has
its lone surrogates replaced by U+FFFD. Lengths are UTF-16 code units, and a link's scheme and kind compare ASCII
letters case-insensitively, nothing else:

| field | rule |
|---|---|
| `v` | exactly the number 1, else the payload is refused |
| `id` | string matching `^[A-Za-z0-9][A-Za-z0-9_-]{0,127}$`, else refused |
| `kind` | one of `inbox_notice`, `inbox_ask_blocking`, `inbox_ask_nonblocking`, `thread_done`, `discussion_done`, `agent_activity`, `task_done`, `agent_ping`, `in_app_assistant`, `update_available`, `dismiss`, else refused |
| `title`, `body`, `project_name` | string, else null |
| `project_id` | string matching the id pattern, else null |
| `deep_link` | a `pill://inbox|thread|discussion|task/<id>` link (optional `?project=`, task `?outcome=`) or `pill://settings/updates`, no surrounding space; anything else (pairing links included) null |
| `collapse_id` | string of 1-64 UTF-16 units, else null |
| `badge` | integer 0-99999, else null |
| `sound` | `"none"` stays `"none"`; anything else is `"default"` |
| `quick_approve` | only on `inbox_ask_*`; object whose `ask_id` matches the id pattern, else null. Labels: 1-64 units, else `Approve` / `Decline`. Values: empty or non-string default to `yes` / `no`; longer than 1024 units drops `quick_approve` |

Unknown fields are ignored. Not JSON, or not an object: refused. A refused payload, or an envelope that does not open,
shows "New Pill notification" and nothing else.

## Lock-screen answers

An ask notification with `quick_approve` carries Approve / Decline actions (category `PILL_ASK_APPROVAL`, actions
`APPROVE` / `DECLINE`), gated on device unlock (iOS `.authenticationRequired`, Android keyguard dismissal). Choosing
one:

0. reads the ask and the value from what the device decrypted, never from the notification's own fields: on iOS
   the notification service keeps them in the App Group Keychain under a random handle (`qa.pending`, at most 50,
   one use each) and the notification carries only the handle, so a push that skipped the extension (no
   `mutable-content`) cannot answer anything; on Android the receiver takes them from its own immutable intent;
1. appends `{askId, value, at}` (a value of at most 1024 units) to the device's quick-answer queue (App Group Keychain on iOS, Keystore-sealed storage
   on Android; at most 50 entries, a later answer to the same ask replacing the earlier one);
2. offers it to the background transport (`QuickApproveTransport`), which a later release provides; v1.0
   has none configured, so this step reports "not sent";
3. when sent, removes the queue entry and the notification; otherwise replaces the notification with "Open Pill to
   send your answer" deep-linked to `pill://inbox/<ask_id>`.

The web app drains the queue (`push.takeQuickAnswers()`) when it starts or comes back to the foreground and sends each
answer through its own hub connection (`ask.answer` with `through: "push"`). Before it sends one it asks the hub
whether the ask pins a file (`deliverables.pins`), and never sends on a guess. If the ask pins a file, or the hub
refuses the answer because a pin landed after that check, the answer is dropped and never sent again. A toast says
"Review the pinned file before answering.", and if the person just came back from the lock screen for it, the app
opens the ask in Inbox.

### Pinned asks and the `QuickApproveTransport` contract

An ask with pinned deliverables is a review: the person sees the files before answering, and a lock screen shows
none. The hub enforces this twice:

- it leaves `quick_approve` out of the push for an ask that pins a file when the push is sent, so no Approve /
  Decline actions are offered;
- it refuses an `ask.answer` sent with `through: "push"` on an ask that pins a file at the moment it is answered.
  It checks in the same write as the answer, so a pin added after the push went out still holds. The refusal is
  `rejected.why = "pinned_push"`, with the reason "asks with pinned deliverables cannot be answered from a push
  notification: …". Tell it by that kind alone, never by its words. A hub from before the kind says
  `rejected.why = "not_allowed"` with the same reason; there the words are the only way to tell it.

Any future native background `QuickApproveTransport` (iOS `QuickApprove.transport`, Android
`QuickApproveTransports.current`) MUST:

1. send every answer as `ask.answer` with `through: "push"`, never `app`, `web` or any other value. This marker is
   what makes the hub's pinned-ask refusal apply, so a transport that leaves it out lets a lock screen approve
   files nobody has seen;
2. treat that refusal as "not sent" (`false`): keep the queue entry and show "Open Pill to send your answer",
   linked to `pill://inbox/<ask_id>`. The web app then holds the answer back and opens the ask for review, as
   above. A transport never retries the refusal on its own, and never drops the entry without saying so.

## Replying from the lock screen

The assistant's In-app message (`in_app_assistant`) carries `quick_reply: { channel, reply_label, placeholder }`, and
the device offers a text field on it: iOS a `UNTextInputNotificationAction` (`PILL_IN_APP_REPLY`) on the category
`PILL_IN_APP_ASSISTANT`, Android a `RemoteInput` action (`QuickReplyReceiver`), both needing the device unlocked
(before Android 12 the receiver sends nothing from a locked device). iOS records the channel in the notification service
extension under a random handle (`qa.reply_pending`), as for an ask; Android keeps it in its own PendingIntent. The
reply is queued (`qa.replies`, at most 50, a week at most, words of 1-4000 UTF-16 units) under an id of its own
(`clientMsgId`, `qr` and 32 hex), the page is told (`quickReply`) and given 8 s to hand it to the hub: `channel.in_app_send`
with that `client_msg_id`, under the command id `qr_<clientMsgId>`, so a reply sent twice is kept once. Taken, the page
marks the chat read (`member.mark_in_app_read`, which takes the notification off every device) and the device lets go
of it (`quickRepliesDone`); refused, or no page in time, the notification says so and opens the chat, where the reply
goes once the app is open. Categories are static on iOS: the field reads "Message", whatever the payload's placeholder.

A reply goes only to the hub it was typed for. The paired hub (`push.hub_id`) is recorded with the iOS handle, in the
Android PendingIntent and on each queued reply. No hub paired: no reply field. A reply whose hub is not the one paired
now (a notification still on the lock screen from before pairing anew) is dropped as it is typed, and again as it is
read. `pushUnregister`, and a `pushRegister` for another hub, wipe `qa.reply_pending` and `qa.replies`. The page drops
a reply for another hub too. The hub refusing a reply for good (malformed, an unknown channel, not this member's) lets
it go and says "Reply not sent". A refusal that may pass (the store failed or is full, the channel paused) or no answer
keeps it on the device, and it is handed again within its week.

The App lock holds replies on purpose. While Pill is locked the page reads nothing from the device, so a reply typed
from the lock screen then falls back to "Open Pill to send your reply". It stays queued and goes as soon as Pill is
unlocked.

`sound: "subtle"` plays the standard sound on iOS (it has no softer one); on Android it shows a heads-up channel's message
on its quieter sibling (`assistant_quiet`, asks that block on `asks_nonblocking`).

## Dismissing across devices

A hub clears a notification it no longer needs (answered elsewhere) with a `dismiss` payload sent **silently**
(relay `priority: "silent"`): iOS handles it in the app delegate's background fetch, Android in the FCM service, both
after the paired-hub check, removing what they show under its `collapse_id`; iOS sets the badge too. One with no
`collapse_id` takes nothing off and only sets the badge, so the hub sends it to iOS alone, on one fixed relay collapse id
(a burst leaves the last). The live `notify_dismiss` frame says the same with an empty `collapse_id`. Never send
`dismiss` as an alert: iOS would show the relay's generic text, since only the notification-filtering entitlement
lets an extension show nothing.

## The `PillNative` plugin

Both apps register one Capacitor plugin, `PillNative`, with the same methods; the web side calls it through
`window.Capacitor` (`platform/native.ts`). Every method resolves with an object (never a bare value); errors reject.

| method | arguments | resolves with |
|---|---|---|
| `vaultGet` | `{ key }` | `{ value: string \| null }` |
| `vaultSet` | `{ key, value }` | `{}` (a value over 256 KiB is refused) |
| `vaultDelete` | `{ key }` | `{}` |
| `pushPermission` | `{ request: boolean }` | `{ state: "granted" \| "denied" \| "prompt" }` |
| `pushRegister` | `{ hubId, deviceId }` | `{ provider: "apns" \| "fcm", token, environment: "production" \| "sandbox" \| null, pushPub, pushKeyId }` (the relay's names) |
| `pushUnregister` | `{}` | `{}` |
| `quickAnswersTake` | `{}` | `{ answers: [{ askId, value, at }] }` |
| `quickRepliesRead` | `{}` | `{ replies: [{ clientMsgId, channel, text, at, hubId }] }` (the paired hub's alone, any other's let go of; read, not taken: each stays until `quickRepliesDone` names it) |
| `quickRepliesDone` | `{ sent: [clientMsgId], refused: [clientMsgId] }` | `{}` (off the device; the notification each was typed on is taken away, or says the reply was not sent) |
| `notifyLocal` | `{ title, body, deepLink?, tag? }` | `{ shown: boolean }` |
| `biometricsAvailable` | `{}` | `{ kind: "face" \| "touch" \| "fingerprint" \| "iris" \| "none", secure: boolean }` (`secure`: a passcode or device credential is set) |
| `biometricsAuthenticate` | `{ reason }` | `{ ok: boolean }` (passcode / device credential as the fallback, on every supported iOS and Android version) |
| `qrScan` | `{}` | `{ text: string \| null }` (null when cancelled); rejects `DENIED` (Android `PERMISSION_DENIED`), `UNAVAILABLE` or `BUSY` |
| `hapticsImpact` | `{ style: "light" \| "medium" \| "heavy" }` | `{}` |
| `hapticsNotify` | `{ type: "success" \| "warning" \| "error" }` | `{}` |
| `clipboardWrite` | `{ text, sensitive? }` | `{ ok }` (the text on the device's clipboard, past the web view's own rule that a write follows the tap at once. `sensitive`: iOS keeps it off the member's other devices, Android 13+ never shows it in its own notice of a copy. Never logged) |
| `clipboardRead` | `{}` | `{ status: "ok", text }`, `{ status: "empty" }` (no text on it: a copied picture has none, and is never opened for some) or `{ status: "blocked" }` (the device, or the member it asked, gave none). Called only for a press of the member's own; iOS asks them itself first |
| `hapticsSelection` | `{}` | `{}` (a selection tick: iOS `UISelectionFeedbackGenerator`, Android `CLOCK_TICK` on the web view. Capacitor calls plugin methods off the main thread, so the view haptics (and every iOS one) are posted to main; Android plays its `Vibrator` haptics (impacts and `warning`, API 29+) right where they are called, with no hop; iOS keeps its generators made and prepared, warmed on load and on return to the front) |
| `shareOut` | `{ title?, text?, url? }` | `{ completed: boolean }` (iOS shares `url` only when it is an `http` or `https` address; rejects with nothing to share: iOS `BAD_VALUE`; iOS also rejects `UNAVAILABLE` with no view in a window to present from, and `BUSY` while another of the app's sheets (a share, a saved file's or the scanner) is up or on its way, or when the system drops the present) |
| `getPendingShare` | `{}` | `{ share: { title?, text?, url?, destination?, batchId?, files?: [{ id, name, mime, size }] } \| null }` (the metadata taken once; `destination` `{ kind: "assistant" }` or `{ kind: "project", id, name? }`; staged files stay until `shareFileRelease`) |
| `shareFileReadChunk` | `{ batchId, id, offset, length }` | `{ data: base64, eof: boolean, size: number }` (`batchId`/`id` lowercase UUIDs, never a path, else rejects `BAD_VALUE`; `length` 1 to 512 KiB; a file not staged rejects `NOT_FOUND`) |
| `shareFileRelease` | `{ batchId }` | `{}` (deletes the staged batch; the web calls it in `finally`, whatever came of the reads) |
| `syncShareTargets` | `{ assistantName?, projects: [{ id, name, glyph?, picture? }], pictures?: { [picture]: base64 }, clear?: boolean }` | `{}` (the places the share sheet and Shortcuts offer, kept as `share.targets`: safe ids, at most 200, names trimmed to 120, `glyph` kept only when it is one of the app's 22 project glyphs or eight capsules, `picture` only as `sha256:` and 64 hex digits (else the sheet shows the project's letter); `pictures`: the small pictures the page has not sent this session, at most 64 KiB each, on disk under `pill-share-icons/` while a project names them, never in the Keychain or vault; answered once they are there; an app from before them ignores both; `clear` forgets it all; iOS also refreshes the App Shortcuts' parameters) |
| `getPendingIntent` | `{}` | `{ intent: { action: "ask" \| "dictate" \| "inbox", prompt?, destination? } \| null }` (a Shortcut's or a widget's Dictate request kept natively as `share.intent`, taken once, five minutes at most: iOS App Intents and the widget's `PillWidgetDictateIntent`, Android the widget's `WidgetDictateActivity`; a read that fails still deletes it; `destination` left out for a widget's Dictate with no project: Home's new thread) |
| `keyboardInset` | `{}` | `{ height: number, bar?: boolean }` (CSS px the keyboard covers of the web view now: iOS and Android 11+ draw it over the web view, never resizing it; Android 8-10 resizes the window above the keys, so 0 there. `bar`, iOS only: `true` when what covers the foot is the keyboard's bottom accessory alone (an iPad's Shortcuts Bar, or a hardware keyboard's), not the full keyboard; Android leaves it out) |
| `voiceRequestPermission` | `{}` | `{ state: "granted" \| "denied" \| "prompt" }` |
| `appUrlOpen` | `{}` | `{ url: string \| null }` (the launch link, taken once) |
| `widgetsSync` | `{ snapshot: string }` (the widgets' JSON, `platform/widgetSnapshot.ts`) | `{ ok: boolean }` (decoded and checked again natively, then the sanitized form written: iOS to the App Group's `pill-widgets/snapshot.json`, protected until first unlock and never backed up, Android to `noBackupFilesDir/pill-widgets/snapshot.json`; the widgets reloaded. `ok: false` for anything not a version 1 snapshot) |
| `widgetsClear` | `{}` | `{ ok: true }` (the snapshot deleted and the widgets drawn empty: sign-out, Sign in again) |
| `otaGetState` | `{}` | the update's whole state: `{ enabled, channel, nativeVersion, bundledVersion, activeVersion, usingOta, checking, staged: { version, commit, manifestSeq, headline, notes, publishedAt } \| null, lastCheckedAt, lastError, rolledBackFrom }` (times in Unix seconds; `lastError` a short code such as `network` or `bad_signature`; `enabled: false`, and nothing ever done, in foss or a build with no root) |
| `otaCheckNow` | `{}` | the same, once the check is over and a newer UI, if any, is staged (never rejects: see `lastError`) |
| `otaApplyStaged` | `{}` | `{ applied: boolean }` (then the page is loaded anew from the staged UI; `false` with none staged, or while the one in use has not said it runs) |
| `otaConfirmBoot` | `{}` | `{ confirmed: boolean }` (this page runs: call it on every load. The first in a process also lets the app check by itself, about 2 seconds later and on each return to the front 5 minutes or more after the last) |
| `otaRollbackToBundled` | `{}` | `{ rolledBack: boolean }` (then the page is loaded anew from the app's own UI) |
| `setAppearance` | `{ mode: "ink" \| "paper", followsSystem?: boolean, ground?: string, inkGround?: string, paperGround?: string }` | `{}` (status / navigation bar icons and the ground behind the web view follow the page's Dark or Light theme; `followsSystem`, the page on System: iOS leaves its interface style unpinned so the web view keeps reading the phone's scheme, Android keeps it with the mode to read the phone's scheme at the next cold launch, and draws the bars' icons as they read on the ground, a member's own theme dark for Light included; both keep the last call and wear it from the next cold launch (iOS `UserDefaults`, Android `SharedPreferences` `pill.appearance`, painted by `MainActivity` before the page loads) until the page calls again, Dark before it ever has; `ground`, the page's own now, and `inkGround` / `paperGround`, its palette's in both modes, each exactly `#RRGGBB` (anything else is read as not said): what the window, the root view and the web view are painted, kept with the mode and followed as the phone turns on System; `ground` alone colors `mode`'s and leaves the other Pill Default's; a call with none of them is Pill Default again, `#121311` / `#F4F4F1`, and forgets the ones kept; an app from before them ignores them and paints Pill Default's; rejects any other mode) |
| `setSelectionActions` | `{ cite: boolean, vocab: boolean }` | `{ supported: true }` (what the system's edit menu over the page's selected words offers beside Copy, until it is called again: Cite, and Add to vocabulary; iOS in the context edit menu only, never the menu bar, Android in the WebView's floating toolbar; both off when the page loads anew, and on iOS as the app resigns active, so the page calls again after `resume`; an app from before it rejects `UNIMPLEMENTED` and the page keeps a toolbar of its own) |
| `fileSaveFromUrl` | `{ url, name, mime?, shareMime? }` | `{ completed: boolean, destination: "downloads" \| "share" }` (`url` only the hub's `http(s)://…/files/stream/<hex ticket>`, else rejects `BAD_URL`; fetched by the app to `pill-downloads/<id>/<name>`, redirects only to the same origin's file address, kept only on a 200 with `Content-Disposition`, else rejects `FETCH`; then iOS shows the share sheet, Android 10+ writes into Downloads (`IS_PENDING` until whole), Android 8-9 or a MediaStore failure shares it through the FileProvider, as `shareMime` (the file's own type, sent when `mime` is plain bytes to keep Downloads from adding an ending; else `mime`); that sheet or chooser rejects `BUSY`, the file let go, while another of the app's is up or on its way; iOS also rejects `BUSY` when the system drops the present, and `UNAVAILABLE` with no view in a window to present from) |
| `fileSaveBegin` | `{ name, mime?, shareMime?, size }` | `{ id }` (`shareMime` as `fileSaveFromUrl`; `size` 0 to 2 GiB, else rejects `BAD_SIZE`; at most 4 saves open, else `BUSY`) |
| `fileSaveChunk` | `{ id, data }` | `{}` (`data`: base64 of at most 1 MiB, the web sends 512 KiB; written in order; past `size` rejects and drops the save) |
| `fileSaveFinish` | `{ id }` | as `fileSaveFromUrl` (rejects `SIZE` unless exactly `size` bytes were written) |
| `fileSaveAbort` | `{ id }` | `{}` (drops the save and what it wrote; resolves whether or not there was one) |
| `hubBridgeInfo` | `{}` | Android only: `{ port: number, token: string }` (the app's way to a hub over plain `http` and `ws`, `LoopbackHubBridge`: the web view and Android's own HTTP clients send nothing in the clear off the phone, so the page asks `http://127.0.0.1:<port>/h/<token>/<host>:<port>/<path>`, or `ws://…`, in place of the hub's address (`client/sync/src/plainWay.ts`), and the bridge goes only where `AllowedCleartextHosts` allows: this machine, the local network, the tailnet; bound to `127.0.0.1`, `token`: 256 bits, new each launch, `403` without it; rejects if it cannot start) |
| `buildNotices` | `{}` | Android only, from 1.0.5: `{ notices: [{ file, name, text }] }` (the licence texts this build carries beside the web client's own `licenses/`, which Open Source Licenses lists under Notices. play: the open-source notices inside Google Play services' and Firebase's libraries, gathered as the app is built and read from its own assets, so an in-app UI update shows them too. foss: none). Refused as `UNREADABLE` when its own file cannot be read |
| `requestReview` | `{}` | From 1.0.6: `{ requested: boolean }` (the store's own rating sheet over the app: iOS `AppStore.requestReview(in:)`, Android's `play` flavor Google Play's in-app review. `true` only says the store took the request: it decides whether the sheet is drawn, and tells no one that or what was said in it. `false`, never an error, with no screen in front to put it on, where the store would not, and always in `foss`, which has none of Google Play's code. When it is asked is the page's to say: `client/app/src/platform/reviewPrompt.ts`) |
| `offstageOpen` | `{ sessionId?, code, as: "drawing" \| "slide" \| "site", text, side, timeoutMs }` | From 1.0.7: `{ sessionId, drawn: boolean, title, blurb }` (opens a file's `text` in a web view that is never shown, running `code`, the app's own drawing script, and begun if there is none: on iOS a `WKWebView` with its own web process and data store, on Android one in the app's `:offstage` process, which nothing else is in. It has no address, no storage, nothing of Capacitor's and no way out but its answers, and loads nothing but `data:`; what connects without loading goes nowhere either, on iOS by a proxy that is not there, and from Android 11 as that process is denied `INTERNET` (`<processes>` in the manifest, which must then list every process the app has). With `sessionId`, in that view or none. One file at a time; `timeoutMs` is held to between 100 and 10 000, and past it the view is ended and the next file has a new one. It also ends 10 s after the last command, as the page loads anew, and as the app goes to the back. `code` is at most 2 MiB, `text` 32 MiB, and on Android 8 388 608 characters: the app's Java heap holds several copies of it on the way, at two bytes a character once one is not ASCII, so the page asks for none longer and draws such a file itself. Refused with one word as the message, its capitals as the code: `busy`, `timeout`, `died` (its process went by itself), `gone` (no such view any more), `refused` (past what may be asked), `failed` (the file does not draw), `unavailable` (no such view on this device: Android 8, whose processes share one folder of web views' files). An app from before it has no such method on the page, which then draws by itself: `client/app/src/deliverables/library/nativeStage.ts`) |
| `offstagePaint` | `{ sessionId, across, down, x, y, w, h, timeoutMs }` | From 1.0.7: `{ pngBase64 }` (what is open there, all of it `w` by `h` from `x`, `y`, as a PNG `across` by `down` points, each under 16 384 and at most 4 000 000 together; refused as `offstageOpen`) |
| `offstageClose` | `{ sessionId?, kill? }` | From 1.0.7: `{}` (takes the view down: with `kill` whatever it is at, without only when that is nothing; on Android this answers once its process has ended, or has been waited for a second) |
| `mediaProxyInfo` | `{}` | `{ port: number, token: string }` (the app's loopback media proxy, started on the first call: bound to `127.0.0.1` only, it serves the player `GET /m/<streamId>?t=<token>` with byte ranges (`206 Partial Content`) and the page answers each range over one WebSocket, `/bridge?t=<token>`, from the file it streams over pill.link; `token`: 256 bits, new each launch and kept for the app's life, required on every request, else `403`; `port` can change: a listener torn down while the app was suspended (iOS) or that died is started again on the next call, on a new port with the same token, so ask again after `resume`; rejects if the proxy cannot start) |
| `oauthCaptureStart` | `{ host: "127.0.0.1" \| "localhost", port, path, state, ttl_ms?, authorize_url? }` | `{ status: "listening", id, port }`, `{ status: "port_in_use" }` or `{ status: "error", detail }` (listens on `127.0.0.1` alone for a sign-in's return, `port` 0 for one the system picks; answered once bound, and only then is `authorize_url` (https) opened, in a Safari sheet or a Custom Tab over the app. Only a `GET` of `path` with exactly one `state`, equal to the one given, is the return: anything else gets a bare status and it goes on listening. One at a time: a newer start ends the one before it. `ttl_ms` 5 s to 15 min, 10 min when left out) |
| `oauthCaptureCancel` | `{ id }` | `{ cancelled: boolean }` (its port is free once this answers; `false` for one that ended already) |
| `oauthLinkReady` | `{}` | `{ ready: boolean }` (whether a sign-in may come back to `https://app.pill.link/oauth/callback` and be taken by this app: neither yet, until a stable release puts the two `.well-known` files at `app.pill.link`; then iOS from 17.4, Android once the system has verified the link. The app's page offers that address only then) |
| `oauthAuthSessionStart` | `{ authorize_url, callback_scheme: "pill" }` or `{ authorize_url, callback_url: "https://app.pill.link/oauth/callback" }` | `{ status: "caught", query }`, `{ status: "cancelled" }` or `{ status: "error", detail }` (for a provider that comes back to `pill://oauth-callback`, or to the app's own page: iOS `ASWebAuthenticationSession` with Safari's own sign-ins, Android a Custom Tab; no listener. `authorize_url` must carry one `state`, and only a return with it is caught. A return to the app's own page that no sign-in here waits for was begun in the browser, and is opened there again, once) |

Events (`addListener`): `appUrlOpen` `{ url }`, `keyboardInset` `{ height, duration?, bar? }` (`duration`: the keyboard's own animation in ms, 0 to 1000, sent as it starts so the page slides with it: iOS from its keyboard notification, Android 11+ from `WindowInsetsAnimationCompat` `onStart`, and at its `onEnd` where the keys came to rest (`duration` 0) when that differs; left out when the keys moved without animating, such as a hardware keyboard, a resize or an animation Android cancelled before it started; `bar`, iOS only: `true` when the height is the keyboard's bottom accessory alone (an iPad's Shortcuts Bar, or a hardware keyboard's) rather than the full keyboard, and the page marks it `data-u-kb-bar="native"`; Android leaves it out), `resume` `{ fromBackground }` (`true`: the app was put away and is back; `false`: something only lay over it, such as Notification Center or the notification shade; left out by an app from before it, read as `true`), `background` `{}` (the app was put away: the page rests at once, whatever its web view says; never for something that only lies over it; an app before 1.0.4 sends none), `quickReply` `{}` (a reply was typed on a notification: read them), `oauthCapture` `{ id, kind, query?, detail? }` (how a sign-in's capture ended, once: `kind` `caught` with the return's `query` as the browser sent it, `timeout`, `cancelled` (also when the person closes the sign-in page) or `error`; none once the page that asked has been reloaded), `selectionAction` `{ action: "cite" | "vocab" }` (one of `setSelectionActions` chosen in the edit menu, for the words selected then), `otaStateChanged` (the state `otaGetState` answers, when `checking`, `staged` or `lastError` changes), `fileSaveReady` `{}` (once per save, and the page takes its "Preparing…" down: iOS once the share sheet is shown with the saved file, Android once it is in Downloads or its chooser opens; never for a save refused `BUSY`), and on Android
`pushToken` `{ token }` when FCM rotates the token (the web side registers again).

A saved file's name is cleaned the same way on all three sides (`cleanFileName` in `platform/native.ts`,
`FileSave.cleanName` on iOS, `cleanFileName` on Android): its last path part only, no control or bidi characters, `_`
for `<>:"|?*`, no leading dot, at most 180 characters (and 240 UTF-8 bytes natively) with its ending kept, `file` when
nothing is left. Its folder under `pill-downloads/` goes when the share sheet closes (iOS) or once it is in Downloads
(Android); anything left there is swept an hour later. `scripts/file-save-contract.test.mjs` keeps the methods, names,
limits and `file_paths.xml` in step.

### Sharing into Pill and Shortcuts

- **iOS share extension** (`PillShareExtension`): photos, PDFs, audio, links, Safari pages (`SharePreprocessing.js`) and
  text. A compact sheet (`ShareSheetView.swift`) picks the Assistant or an open project (`share.targets`) and takes an
  optional note; files are stream-copied into the App Group container (`pill-share-inbox/<batchId>/<fileId>-<name>`,
  kept from backups), the share kept as `share.pending`, and Pill told by its Darwin notification. The extension never
  opens Pill. Activation is a declarative `NSExtensionActivationRule` (text, 5 links, 1 page, 10 images, 10 files).
- **Android share target** (`dev.pill.app.share.ShareTargetActivity`): `SEND` and `SEND_MULTIPLE` of `text/plain`,
  `image/*`, `application/pdf` and `audio/*`, the same picker as a bottom sheet; files staged under
  `cacheDir/pill-share-inbox/`, then `MainActivity` opened on `pill://share`.
- **Project icons** in both sheets, as the app shows them: a picture (sent by the page as an 80 x 80 PNG with the places,
  kept as `pill-share-icons/<64 hex>` in the App Group container, or `noBackupFilesDir` on Android, and gone on sign-out), a
  capsule (`share_capsule_*`, the web app's art for a light page, in Dark too, copied by `scripts/gen-share-assets.mjs`) or a
  tinted glyph; else the name's first letter. Debug builds show every kind at
  `pill://debug-share-preview?theme=dark|light&state=several|fifty-all`, and one chosen at `fifty-chosen` (a picture),
  `fifty-capsule` and `fifty-capsule-all` (a capsule, in the grid and the list).
- Caps on both: 10 files, 50 MiB each, 100 MiB a share; batches left behind are swept after an hour.
- **iOS App Intents** (`App/App/AppIntents/`): Ask Pill, Dictate to Pill and Open Inbox, with `PillAppShortcuts`
  phrases for Siri, Shortcuts and the Action Button. Each keeps its request as `share.intent` (never in a link) and
  opens `pill://intent/<ask|dictate|inbox>[?project=<id>]`; the web takes it with `getPendingIntent`. With no
  destination chosen, Ask and Dictate name the Assistant (its In-app chat while that is on).
- **Widget Dictate** (Quick capture's Dictate half, and the iOS Lock Screen circle and row): the same trusted handoff,
  never a bare link (there is no `pill://dictate`). iOS `PillWidgetDictateIntent` and Android's non-exported
  `widgets.WidgetDictateActivity` keep a Dictate request as `share.intent` and open `pill://intent/dictate[?project=<id>]`;
  with no project it names no destination and lands on Home's new thread. Signed out (no paired widget snapshot),
  nothing is kept.
- A dictation starts only from a request the app kept (a bare `pill://intent/dictate` opens the composer alone), and
  never behind the App lock: one that comes while it is up, or finds its place after it engaged (even if it was opened
  again since), opens the composer without the mic, and the lock engaging drops one queued (`clearDictationStart`).
- `pill://share` and `pill://intent/*` are never notification links. `scripts/share-intents-contract.test.mjs` keeps
  the methods, caps, keys and manifests in step across iOS, Android and the web.

### Sign-ins

A sign-in's return is caught on the phone, so nobody copies an address out of a browser (`oauthCaptureStart`,
`OauthCapture.swift` / `OauthCapture.kt`; the rules, limits and page are the desktop's `oauth_capture.rs`). The page hands
the query to the hub, which alone exchanges the code.

- **iOS**: an `NWListener` on `127.0.0.1` and an `SFSafariViewController` over the app. Behind another app (an authenticator)
  it asks iOS for about 30 seconds more; suspended after that, it listens again on the same port once the app is back. The
  loopback needs no local network permission, so nothing is added to `Info.plist`.
- **Android**: a `ServerSocket` on `127.0.0.1` and a Custom Tab (`SignInTab.kt`). The tab has the browser keep Pill alive
  behind it by binding `SignInKeepAliveService`, which does nothing; with a browser that does not, what reached a frozen
  Pill's port is read once it is back. The return is answered with the same page as everywhere, and Pill brings itself
  forward over the tab, however the sign-in ended, but only a return caught brings it over anything else. A minimized tab is
  not a closed one.
- `pill://oauth-callback` and `pill://oauth-done` (kept, not sent today) stay native, never handed to the page (`OauthLink`).
- `scripts/oauth-capture-contract.test.mjs` keeps the methods, the bind, the checks and the page in step.

Vault keys match `^[a-z0-9._-]{1,64}$`. The plugin keeps its own entries apart from the web's (`push.*`, `qa.*`,
`share.*` are native-only; the web may not read or write them). `pushRegister` makes the X25519 push key on first use
(kept in the Keychain / Keystore, never exported), stores `hubId` and `deviceId` beside it for the extension, and
returns the public half.
