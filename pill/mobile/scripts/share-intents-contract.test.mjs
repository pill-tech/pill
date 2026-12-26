// Wave N6 (waves/active #38379): sharing into Pill (iOS share extension, Android share target) and iOS App Intents
// (Ask Pill, Dictate to Pill, Open Inbox), kept in step across iOS, Android and the web client, read from the files:
//
//   - The `PillNative` methods the web calls (`getPendingShare`, `shareFileReadChunk`, `shareFileRelease`,
//     `syncShareTargets`, `getPendingIntent`) exist on both platforms, under the same names, and the README lists them.
//   - The caps (10 files, 50 MiB each, 100 MiB a share, 512 KiB a piece, 200 places, 120-character names) and the
//     staging folder (`pill-share-inbox`) are the same numbers on all three sides.
//   - The native-only keys (`share.pending`, `share.targets`, `share.intent`) never reach the web's vault.
//   - iOS: a declarative activation rule (never TRUEPREDICATE), Safari's preprocessing kept, no `openURL` (or any way of
//     opening Pill) from the extension, App Intents for iOS 16 with `\(.applicationName)` phrases, no Speech.
//   - Android: `ShareTargetActivity` takes SEND and SEND_MULTIPLE of the four kinds, `MainActivity` no longer does, R8
//     keeps it, and it applies the orientation lock.
//   - `pill://intent/*` and `pill://share` are never notification links, on any side.
//
// Swift and Kotlin are read with comments and string text blanked out (`swiftCode`) where code is checked, so a
// commented-out line never passes; constants are read from the raw source.

import { test } from "node:test";
import assert from "node:assert/strict";
import { existsSync, readFileSync, readdirSync } from "node:fs";
import { join, resolve } from "node:path";
import { swiftCode } from "./swift-source.mjs";
import { ICONS, MARKS, glyphs, plan } from "./gen-share-assets.mjs";

const MOBILE = resolve(import.meta.dirname, "..");
const APP = resolve(MOBILE, "../client/app/src");
const read = (rel) => readFileSync(join(MOBILE, rel), "utf8");
const readApp = (rel) => readFileSync(join(APP, rel), "utf8");
const KOTLIN = "android/app/src/main/java/dev/pill/app";
const METHODS = ["getPendingShare", "shareFileReadChunk", "shareFileRelease", "syncShareTargets", "getPendingIntent"];
const MiB = 1024 * 1024;
/** As `assert.match`, without printing a whole source file when it fails. */
const match = (src, re, what) => assert.ok(re.test(src), `${what ?? "expected"}: ${re}`);
const noMatch = (src, re, what) => assert.ok(!re.test(src), `${what ?? "unexpected"}: ${re}`);

/** Every `.swift` file under a folder of the mobile tree, joined. */
function swiftUnder(rel) {
  const dir = join(MOBILE, rel);
  if (!existsSync(dir)) return "";
  return readdirSync(dir)
    .filter((f) => f.endsWith(".swift"))
    .map((f) => readFileSync(join(dir, f), "utf8"))
    .join("\n");
}

test("the web calls each share and Shortcut method the apps register, under the same names", () => {
  const native = readApp("platform/native.ts");
  const swift = swiftCode(read("ios/PillNativePlugin/PillNativePlugin.swift"));
  const kotlin = swiftCode(read(`${KOTLIN}/PillNativePlugin.kt`));
  const readme = read("README.md");
  for (const m of METHODS) {
    match(native, new RegExp(`"${m}"`), `native.ts calls ${m}`);
    match(read("ios/PillNativePlugin/PillNativePlugin.swift"), new RegExp(`CAPPluginMethod\\(name: "${m}", returnType: CAPPluginReturnPromise\\)`), `iOS registers ${m}`);
    match(swift, new RegExp(`@objc\\s+func\\s+${m}\\s*\\(\\s*_\\s+call\\s*:\\s*CAPPluginCall\\s*\\)`), `iOS implements ${m}`);
    match(kotlin, new RegExp(`@PluginMethod\\s+fun\\s+${m}\\s*\\(\\s*call\\s*:\\s*PluginCall\\s*\\)`), `Android implements ${m}`);
    match(readme, new RegExp(`\\| \`${m}\` \\|`), `README lists ${m}`);
  }
  // The batch is always let go of, whatever came of the reads.
  match(native, /\} finally \{[^}]*if \(batchId\) await call\("shareFileRelease", \{ batchId \}\);/, "released in finally");
});

test("the caps and the staging folder are the same on iOS, Android and the web", () => {
  const web = readApp("platform/native.ts");
  match(web, /export const SHARE_FILES_MOST = 10;/);
  match(web, /export const SHARE_FILE_MOST = 50 \* 1024 \* 1024;/);
  match(web, /export const SHARE_BATCH_MOST = 100 \* 1024 \* 1024;/);
  match(web, /export const SHARE_CHUNK = 512 \* 1024;/);
  match(web, /export const SHARE_TARGETS_MOST = 200;/);
  match(web, /export const SHARE_TARGET_NAME_MOST = 120;/);
  const ios = swiftUnder("ios/PillCore/Sources/PillCore") + read("ios/PillNativePlugin/PillNativePlugin.swift");
  const android = readdirSync(join(MOBILE, KOTLIN, "share")).map((f) => read(`${KOTLIN}/share/${f}`)).join("\n") + read(`${KOTLIN}/PillNativePlugin.kt`);
  for (const [side, src] of [["iOS", ios], ["Android", android]]) {
    match(src, /pill-share-inbox/, `${side} stages under pill-share-inbox`);
    // The numbers themselves, however each language spells them.
    const nums = numbersIn(src);
    for (const [what, n] of [["10 files", 10], ["50 MiB a file", 50 * MiB], ["100 MiB a share", 100 * MiB], ["512 KiB a piece", 512 * 1024], ["64 KiB copies", 64 * 1024], ["200 places", 200], ["120-character names", 120], ["an hour's sweep", 3600]]) {
      assert.ok(nums.has(n) || (n === 3600 && (nums.has(3_600_000) || /60\s*\*\s*60/.test(src))), `${side}: ${what} (${n})`);
    }
  }
});

/** The integer constants a Swift or Kotlin source spells (`50 * 1024 * 1024`, `52_428_800`, `1 shl 20`, `512L * 1024`). */
function numbersIn(src) {
  const out = new Set();
  for (const m of src.matchAll(/\b(\d[\d_]*)L?(?:\s*\*\s*(\d[\d_]*)L?)?(?:\s*\*\s*(\d[\d_]*)L?)?(?:\s*\*\s*(\d[\d_]*)L?)?/g)) {
    const parts = m.slice(1).filter(Boolean).map((p) => Number(p.replaceAll("_", "")));
    out.add(parts.reduce((a, b) => a * b, 1));
    for (const p of parts) out.add(p);
  }
  for (const m of src.matchAll(/\b(\d+)L?\s+shl\s+(\d+)/g)) out.add(Number(m[1]) * 2 ** Number(m[2]));
  for (const m of src.matchAll(/\b(\d+)\s*<<\s*(\d+)/g)) out.add(Number(m[1]) * 2 ** Number(m[2]));
  return out;
}

test("the share keys are native-only on every side", () => {
  match(readApp("platform/native.ts"), /export const NATIVE_ONLY_KEYS = \/\^\(push\|qa\|share\)\\\.\/;/);
  const keychain = read("ios/PillCore/Sources/PillCore/AppGroupKeychain.swift");
  match(keychain, /static let nativePrefixes = \["push\.", "qa\.", "share\."\]/);
  for (const key of ["share.pending", "share.targets", "share.intent"]) match(keychain, new RegExp(`"${key.replace(".", "\\.")}"`), `iOS names ${key}`);
  const vault = read(`${KOTLIN}/KeystoreVault.kt`);
  match(vault, /"share\.targets"/);
  match(vault, /"share\."/, "Android's native-only prefixes hold share.");
});

test("pill://intent/* and pill://share never ride on a notification, on any side", () => {
  // The web: the reader itself is tested in platform.test.mjs; here, that only the four path kinds and Settings' Updates are let through
  // (an allow-list, so neither kind, nor a widget's or a pairing link, can be).
  const web = readApp("platform/deepLink.ts");
  match(web, /return !!t && \(NOTIFICATION_KINDS as readonly string\[\]\)\.includes\(t\.kind\);/);
  match(web, /const NOTIFICATION_KINDS = \["inbox", "thread", "discussion", "task", "updates"\] as const;/);
  match(web, /if \(head === "settings"\) \{[\s\S]*?asciiLower\(parts\[1\]!\) === "updates" && !query && !hash \? \{ kind: "updates" \} : null;/, "no other page of Settings has a link");
  // iOS and Android accept only the four path kinds, and `settings/updates` exactly.
  match(read("ios/PillCore/Sources/PillCore/DeepLink.swift"), /static let pathKinds: Set<String> = \["inbox", "thread", "discussion", "task"\]/);
  match(read("ios/PillCore/Sources/PillCore/DeepLink.swift"), /return parts\.count == 2 && asciiLower\(parts\[1\]\)\.utf8\.elementsEqual\("updates"\.utf8\) && query\.isEmpty/);
  const kotlin = read(`${KOTLIN}/DeepLink.kt`);
  match(kotlin, /return parts\.size == 2 && asciiLower\(parts\[1\]\) == "updates" && query\.isEmpty\(\) && !hasHash/);
  noMatch(kotlin, /"intent"|"share"/, "Android's notification links name neither");
});

test("iOS: the share extension's activation rule is declarative and its sheet never opens Pill", () => {
  const plist = read("ios/PillShareExtension/Info.plist");
  noMatch(plist, /TRUEPREDICATE/);
  const rule = /<key>NSExtensionActivationRule<\/key>\s*<dict>([\s\S]*?)<\/dict>/.exec(plist)?.[1] ?? "";
  const want = { NSExtensionActivationSupportsText: "<true/>", NSExtensionActivationSupportsWebURLWithMaxCount: "5", NSExtensionActivationSupportsWebPageWithMaxCount: "1", NSExtensionActivationSupportsImageWithMaxCount: "10", NSExtensionActivationSupportsFileWithMaxCount: "10" };
  for (const [key, value] of Object.entries(want)) {
    const got = new RegExp(`<key>${key}</key>\\s*(<true/>|<integer>(\\d+)</integer>)`).exec(rule);
    assert.ok(got, `${key} declared`);
    assert.equal(got[2] ?? got[1], value, key);
  }
  match(plist, /<key>NSExtensionJavaScriptPreprocessingFile<\/key>\s*<string>SharePreprocessing<\/string>/);
  for (const f of readdirSync(join(MOBILE, "ios/PillShareExtension")).filter((f) => f.endsWith(".swift"))) {
    const code = swiftCode(read(`ios/PillShareExtension/${f}`));
    noMatch(code, /\bunsafeBitCast\b/, f);
    noMatch(code, /openURL|NSSelectorFromString|\.open\s*\(/, f);
    noMatch(code, /\bimport\s+Speech\b/, f);
  }
  assert.ok(existsSync(join(MOBILE, "ios/PillShareExtension/ShareSheetView.swift")), "the SwiftUI sheet");
  const sheet = read("ios/PillShareExtension/ShareSheetView.swift");
  match(sheet, /\bimport\s+SwiftUI\b/);
  noMatch(sheet, /FF4019/i, "no orange in the sheet");
  // Pill's tones (section 4), and no border tone any more: round 2 has no borders at all.
  const design = read("ios/PillShareExtension/ShareDesign.swift");
  for (const token of ["121311", "1D1E1B", "2A2B27", "F4F4F1", "9FA197", "5A5C54", "E7E7E2", "FFFFFF"]) match(design, new RegExp(`0x${token}`, "i"), `token #${token}`);
  noMatch(sheet + design, /D8D8D1/i, "no border tone");
});

test("iOS: App Intents for iOS 16, opened in the app, with phrases naming the app; no Speech anywhere", () => {
  const dir = "ios/App/App/AppIntents";
  assert.ok(existsSync(join(MOBILE, dir)), dir);
  const src = swiftUnder(dir);
  const code = swiftCode(src);
  for (const name of ["AskPillIntent", "DictateToPillIntent", "OpenInboxIntent"]) {
    match(code, new RegExp(`struct\\s+${name}\\s*:\\s*AppIntent\\b`), name);
  }
  match(code, /struct\s+PillDestinationEntity\s*:\s*AppEntity\b/);
  match(code, /struct\s+PillDestinationQuery\s*:\s*EntityStringQuery\b/);
  match(code, /struct\s+PillAppShortcuts\s*:\s*AppShortcutsProvider\b/);
  assert.equal((code.match(/static\s+(var|let)\s+openAppWhenRun\s*(:\s*Bool\s*)?=\s*true/g) ?? []).length, 3, "all three open the app");
  // Every phrase names the app (`\(.applicationName)`), read from the raw source: phrases are string text.
  const phrases = [...src.matchAll(/"([^"\n]*\\\([^"\n]*)"/g)].map((m) => m[1]).filter((p) => /applicationName|\\\(\\\.\$/.test(p));
  assert.ok(phrases.length >= 3, "phrases");
  for (const p of phrases) match(p, /\\\(\.applicationName\)/, p);
  // iOS 17-only API only behind #available (or not at all), and the prompt never in a link.
  if (/shortcutTileColor/.test(code)) match(code, /#available\s*\(\s*iOS\s+17/);
  noMatch(src, /intent\/ask\?[^"]*prompt=/);
  match(code, /\bIntentHandoff\b/);
  // No speech recognition: not in the app's sources, not in its Info.plist.
  for (const f of [dir, "ios/App/App", "ios/PillNativePlugin", "ios/PillShareExtension"]) noMatch(swiftCode(swiftUnder(f)), /\bimport\s+Speech\b|\bSFSpeech\w*/, f);
  noMatch(read("ios/App/App/Info.plist"), /NSSpeechRecognitionUsageDescription/);
  // The app target compiles everything under App/App, App Intents included (no exclude of them).
  noMatch(read("ios/project.yml"), /AppIntents/, "no exclude or separate target for App Intents");
});

test("Android: ShareTargetActivity alone takes shares, is kept by R8 and applies the orientation lock", () => {
  const manifest = read("android/app/src/main/AndroidManifest.xml").replace(/<!--[\s\S]*?-->/g, "");
  const activity = (name) => {
    const m = new RegExp(`<activity\\b[^>]*android:name="${name.replaceAll(".", "\\.")}"[^>]*>([\\s\\S]*?)</activity>`).exec(manifest);
    return m ? m[0] : "";
  };
  const main = activity(".MainActivity");
  assert.ok(main, "MainActivity");
  noMatch(main, /android\.intent\.action\.SEND\b/, "MainActivity no longer takes shares (no duplicate entry)");
  const share = activity(".share.ShareTargetActivity") || activity("dev.pill.app.share.ShareTargetActivity");
  assert.ok(share, "ShareTargetActivity declared");
  match(share, /android:exported="true"/);
  noMatch(share, /android:screenOrientation/);
  for (const action of ["android.intent.action.SEND", "android.intent.action.SEND_MULTIPLE"]) match(share, new RegExp(`<action android:name="${action.replaceAll(".", "\\.")}"`), action);
  for (const mime of ["text/plain", "image/*", "application/pdf", "audio/*"]) match(share, new RegExp(`android:mimeType="${mime.replace("*", "\\*").replace("/", "\\/")}"`), mime);
  const rules = read("android/app/proguard-rules.pro").split("\n").filter((l) => !l.trim().startsWith("#")).join("\n");
  match(rules, /-keep[^\n]*\bdev\.pill\.app\.share\.ShareTargetActivity\b/);
  const code = swiftCode(read(`${KOTLIN}/share/ShareTargetActivity.kt`));
  match(code, /\boverride\s+fun\s+onCreate\s*\([^)]*\)\s*\{[\s\S]*?\bapplyOrientationLock\s*\(\s*\)/);
  // After super, on fresh resources; skipped on Android 8.0 alone, which refuses an orientation from a translucent window.
  match(code, /\boverride\s+fun\s+onConfigurationChanged\s*\(\s*\w+\s*:\s*Configuration\s*\)\s*\{\s*super\s*\.\s*onConfigurationChanged\s*\([^)]*\)\s*(if\s*\(\s*Build\s*\.\s*VERSION\s*\.\s*SDK_INT\s*!=\s*Build\s*\.\s*VERSION_CODES\s*\.\s*O\s*\)\s*)?applyOrientationLock\s*\(\s*\)/);
  match(read(`${KOTLIN}/share/ShareTargetActivity.kt`), /"pill:\/\/share"/, "opens Pill on pill://share");
  match(code, /FLAG_ACTIVITY_NEW_TASK/);
  noMatch(read(`${KOTLIN}/share/ShareTargetActivity.kt`), /FF4019/i, "no orange in the sheet");
});

test("the web client hands a share or Shortcut over through shareHandoff, never through Composer.tsx", () => {
  const handoff = readApp("platform/shareHandoff.ts");
  for (const fn of ["queueSharedFiles", "consumeSharedFiles", "queueInAppDraft", "consumeInAppDraft", "queueDictationStart", "consumeDictationStart"]) match(handoff, new RegExp(`export function ${fn}\\(`), fn);
  match(readApp("thread/RichEditor.tsx"), /consumeSharedFiles\(at\.project \?\? null\)/);
  match(readApp("chat/InAppChat.tsx"), /consumeInAppDraft\(\)/);
  const mic = readApp("dictation/VoiceButton.tsx");
  match(mic, /import \{ appLocked \} from "\.\.\/shell\/appLockState";/);
  noMatch(mic, /shell\/BridgeRuntime/, "the mic never imports the shell's runtime (an import cycle through Settings stopped the bundle booting)");
  match(mic, /return !appLocked\(\) && phase\(\) === "idle"/, "never starts behind the App lock");
  match(mic, /if \(appLocked\(\) \|\| phase\(\) !== "idle" \|\| !consumeDictationStart\(where\)\) return;/, "checked again as it starts");
  noMatch(readApp("thread/Composer.tsx"), /shareHandoff|consumeSharedFiles|consumeDictationStart/, "Composer.tsx is not this wave's");
  // A dictation starts only from a request the app kept, the App lock open: a bare link opens the composer alone.
  match(handoff, /if \(intent\.action === "dictate" && trusted && mayStart\(\)\) queueDictationStart\(to\);/);
  match(readApp("shell/BridgeRuntime.tsx"), /placeIntent\(intent, trusted, isLocked, destinationReads, /);
});

test("App lock drops a dictation: never queued behind it, and one queued is dropped as it engages", () => {
  const handoff = readApp("platform/shareHandoff.ts");
  match(handoff, /export function clearDictationStart\(\): void \{\s*dictation = null;\s*lockEpoch\+\+;\s*\}/, "drops the dictation alone (files and words stay) and outdates one on its way");
  match(handoff, /const epoch = lockEpoch;\s*const lockedAtArrival = isLocked\(\);\s*return \(\) => !lockedAtArrival && epoch === lockEpoch && !isLocked\(\);/, "read as it comes, and again as its place is known");
  match(handoff, /const mayStart = dictationLease\(isLocked\);\s*placeWhenKnown\(/, "the lease is taken before the place is known");
  const shell = readApp("shell/BridgeRuntime.tsx");
  match(shell, /function openIntent\(intent: PendingAppIntent, trusted: boolean, isLocked: \(\) => boolean\): void \{/);
  match(shell, /openIntent: \(intent, trusted\) => openIntent\(intent, trusted, \(\) => lock\.state\(\)\.locked\)/, "the lock's own state");
  match(shell, /if \(s\.locked\) clearDictationStart\(\);/, "dropped as the lock engages");
  const runtime = readApp("platform/bridgeRuntime.ts");
  match(runtime, /const lockedAtArrival = locked\(\);\s*void intentFor\(t\)/, "the runtime reads the lock as the link comes");
  match(runtime, /got\.trusted && !\(got\.intent\.action === "dictate" && \(lockedAtArrival \|\| locked\(\)\)\)/);
  match(readApp("dictation/VoiceButton.tsx"), /clearDictationStart/, "the mic's comment names the drop");
});

test("Android: getPendingIntent takes the widget's Dictate handoff (share.intent), forgotten on sign-out", () => {
  const vault = read(`${KOTLIN}/KeystoreVault.kt`);
  match(vault, /const val SHARE_INTENT = "share\.intent"/);
  match(vault, /NATIVE_PREFIXES = listOf\("push\.", "qa\.", "share\."\)/);
  const plugin = swiftCode(read(`${KOTLIN}/PillNativePlugin.kt`));
  match(plugin, /@PluginMethod\s+fun\s+getPendingIntent\s*\(\s*call\s*:\s*PluginCall\s*\)\s*\{[\s\S]{0,200}IntentHandoff\.take\(vault\)/);
  const raw = read(`${KOTLIN}/PillNativePlugin.kt`);
  match(raw, /if \(key == HUB_TOKEN_KEY\) \{[\s\S]{0,400}vault\.delete\(KeystoreVault\.SHARE_INTENT\)/, "signed out");
  match(raw, /getBoolean\("clear", false\) == true\) \{[\s\S]{0,300}vault\.delete\(KeystoreVault\.SHARE_INTENT\)/, "share targets cleared");
  const handoff = read(`${KOTLIN}/IntentHandoff.kt`);
  noMatch(handoff, /^import android\./m, "pure Kotlin");
  match(handoff, /const val TTL_MS = 5 \* 60 \* 1000L/);
  match(handoff, /const val FUTURE_SKEW_MS = -60_000L/);
  // Read and deleted under one lock, deleted whatever came of the read.
  match(handoff, /synchronized\(LOCK\) \{\s*try \{\s*store\.get\(KeystoreVault\.SHARE_INTENT\)\s*\} finally \{\s*runCatching \{ store\.delete\(KeystoreVault\.SHARE_INTENT\) \}/);
  match(read("ios/PillCore/Sources/PillCore/IntentHandoff.swift"), /\} catch \{\s*try\? store\.delete\(PillKeys\.shareIntent\)\s*throw error\s*\}/, "iOS deletes on a failed read too");
  match(raw, /call\.reject\("The pending intent could not be read", "KEYCHAIN", e\)/);
  // A Shortcut with no destination names the Assistant; a widget's Dictate with no project names none (Home).
  const intents = read("ios/App/App/AppIntents/PillIntents.swift");
  match(intents, /IntentLauncher\.launch\(\.ask, prompt: prompt, destination: destination\?\.destination \?\? \.assistant\)/);
  match(intents, /IntentLauncher\.launch\(\.dictate, destination: destination\?\.destination \?\? \.assistant\)/);
  noMatch(handoff.slice(handoff.indexOf("fun dictate(")), /Destination\.Assistant/, "Android widget Dictate: no Assistant default");
  match(read("README.md"), /\| `getPendingIntent` \|[^\n]*WidgetDictateActivity/, "the README says Android takes it too");
  match(read("ios/PillCore/Sources/PillCore/IntentHandoff.swift"), /public static let ttlMs: Int64 = 5 \* 60 \* 1000/, "the same five minutes as iOS");
  assert.ok(existsSync(join(MOBILE, "android/app/src/test/kotlin/dev/pill/app/IntentHandoffTest.kt")), "IntentHandoffTest.kt");
});

// ------------------------------------------------------------------------------------ Step 4: the visual preview

test("the share sheet's visual preview exists only in debug builds, and the page's link list never has it", () => {
  // iOS: every reference sits inside `#if DEBUG` (and the sheet's views compile in the app only then).
  const blankComments = (src) => src.replace(/\/\*[\s\S]*?\*\//g, "").replace(/\/\/[^\n]*/g, "");
  const outsideDebug = (src) => blankComments(src).replace(/#if DEBUG\b[\s\S]*?#endif/g, "");
  for (const f of ["ios/App/App/App.swift", "ios/App/App/SceneDelegate.swift", "ios/App/App/AppDelegate.swift", "ios/PillNativePlugin/PillNativePlugin.swift"]) {
    noMatch(outsideDebug(read(f)), /debug-share-preview|DebugSharePreview/, `${f}: outside #if DEBUG`);
  }
  match(read("ios/App/App/SceneDelegate.swift"), /#if DEBUG[\s\S]*static let host = "debug-share-preview"[\s\S]*#endif/);
  match(read("ios/App/App/App.swift"), /#if DEBUG\s*\n\s*\/\/[^\n]*\n\s*if DebugSharePreview\.handle\(url\) \{ return \}\s*\n\s*#endif\s*\n\s*SceneDelegateProxy\.shared\.handle\(openURL: url\)/, "taken before any link goes on");
  const sheet = read("ios/PillShareExtension/ShareSheetView.swift");
  match(sheet, /^((\/\/[^\n]*)?\n)*#if DEBUG \|\| PILL_SHARE_EXTENSION\n[\s\S]*\n#endif\n$/, "the whole sheet file is DEBUG or extension only");
  const project = read("ios/project.yml");
  match(project, /- path: \.\.\/PillShareExtension\/ShareSheetView\.swift/);
  match(project, /SWIFT_ACTIVE_COMPILATION_CONDITIONS: "\$\(inherited\) PILL_SHARE_EXTENSION"/);
  match(project, /Release:\s*\n\s*SWIFT_ACTIVE_COMPILATION_CONDITIONS: ""/, "the app's Release defines no DEBUG");
  // Android: every reference behind `BuildConfig.DEBUG`.
  for (const f of ["MainActivity.kt", "share/ShareTargetActivity.kt"]) {
    const code = swiftCode(read(`${KOTLIN}/${f}`));
    for (const m of code.matchAll(/\b(openDebugSharePreview|openDebugPreview|debugSharePreviewTheme|debugPreviewTheme)\s*\(/g)) {
      const before = code.slice(Math.max(0, m.index - 140), m.index);
      const isDecl = /\bfun\s+$/.test(before);
      if (isDecl) {
        const body = code.slice(m.index, m.index + 400);
        match(body, /\{\s*if \(!BuildConfig\.DEBUG\) return\b/, `${f}: ${m[1]} returns at once outside debug`);
      } else {
        match(before, /BuildConfig\.DEBUG/, `${f}: ${m[1]} called behind BuildConfig.DEBUG`);
      }
    }
  }
  match(read("android/app/build.gradle.kts"), /buildFeatures\s*\{[^}]*buildConfig\s*=\s*true/);
  // The web never knows it: not in the deep-link allow-list, nor anywhere in the client.
  noMatch(readApp("platform/deepLink.ts"), /debug-share-preview|debug/i, "deepLink.ts allow-list unchanged");
  noMatch(readApp("shell/BridgeRuntime.tsx") + readApp("platform/bridgeRuntime.ts") + readApp("platform/native.ts"), /debug-share-preview/);
});

test("Step 4: Composer.tsx stays untouched, and a share's words reach a drawn composer through RichEditor", () => {
  const composer = readApp("thread/Composer.tsx");
  noMatch(composer, /shareHandoff|takeSharedWordsHere|giveSharedWords|placeWhenKnown|handoff=/, "Composer.tsx is not this wave's");
  match(readApp("thread/RichEditor.tsx"), /takeSharedWordsHere\(sharedWordsAt, takeSharedWords\)/);
  match(readApp("shell/BridgeRuntime.tsx"), /placeWhenKnown\(s\.destination, destinationReads,/);
});

test("Step 4: the waiting share's batch is kept by the sweep on both sides, and sign-out lets it go", () => {
  const ios = read("ios/PillCore/Sources/PillCore/ShareFileStore.swift");
  match(ios, /public static let keptStaleAfter: TimeInterval = 24 \* 60 \* 60/);
  match(ios, /public func sweep\(now: Date = Date\(\), keeping: Set<String> = \[\]\)/);
  match(ios, /public static let maxNameBytes = 180/);
  match(read("ios/PillShareExtension/ShareViewController.swift"), /fileStore\.newBatch\(keeping: PendingShare\.waitingBatch\(in: store\)\)/);
  const iosPlugin = read("ios/PillNativePlugin/PillNativePlugin.swift");
  match(iosPlugin, /shareFiles\?\.sweep\(keeping: PendingShare\.waitingBatch\(in: store\)\)/);
  match(iosPlugin, /PendingShare\.discard\(from: store, files: shareFiles\)/);
  const android = read(`${KOTLIN}/share/SharePayloadStore.kt`);
  match(android, /const val KEPT_STALE_MS = 24L \* 60 \* 60 \* 1000/);
  match(android, /fun sweep\(root: File, nowMs: Long, keeping: Set<String> = emptySet\(\)\)/);
  match(android, /const val MAX_NAME_BYTES = 180/);
  const plugin = read(`${KOTLIN}/PillNativePlugin.kt`);
  match(plugin, /SharePayloadStore\.sweep\(shareInbox, System\.currentTimeMillis\(\), waiting\)/);
  match(plugin, /if \(key == HUB_TOKEN_KEY\) \{[\s\S]{0,200}forgetPendingShare\(\)/);
  match(read(`${KOTLIN}/share/ShareTargetActivity.kt`), /SharePayloadStore\.isOwnAuthority\(raw, packageName\)/);
  match(read("ios/PillShareExtension/PrivacyInfo.xcprivacy"), /<string>C617\.1<\/string>\s*<string>3B52\.1<\/string>/);
  match(read("ios/App/App/AppDelegate.swift"), /PillAppShortcuts\.updateAppShortcutParameters\(\)/);
});

// ------------------------------------------------------------------------------------------------- round 2 (#41744)

const SHEET_SWIFT = ["ShareSheetView.swift", "ShareDesign.swift", "ShareGlyphs.swift", "ShareViewController.swift"].map((f) => `ios/PillShareExtension/${f}`);
const SHEET_KOTLIN = [`${KOTLIN}/share/ShareTargetActivity.kt`, `${KOTLIN}/share/SharePayloadStore.kt`];
/** The DEBUG preview's part of SceneDelegate.swift. */
const previewSwift = () => read("ios/App/App/SceneDelegate.swift").split("#if DEBUG").slice(1).join("#if DEBUG");

test("round 2: the drawings are generated from the official files and are current", () => {
  const files = plan();
  for (const [path, text] of files) {
    assert.ok(existsSync(path), `written: ${path}`);
    assert.equal(readFileSync(path, "utf8"), text, `current: ${path} (run node scripts/gen-share-assets.mjs)`);
  }
  assert.deepEqual(MARKS.map((m) => m.crop), [[76, 6, 360, 500], [91, 25, 330, 466]], "Glossy Buddy's view boxes");
  assert.deepEqual(ICONS.map((i) => `${i.symbol}@${i.stroke}`), ["i-x", "i-doc", "i-mic", "i-link", "i-words", "i-img", "i-bubble", "i-search", "i-back", "i-x"].map((i) => `${i}@2`), "the icon system's one line");
  assert.equal(glyphs().length, 22);
  // N6's own paths only: Wave N7b's widget assets are never written here.
  for (const path of files.keys()) noMatch(path, /PillWidgets|widget_|widgets-brand/, `${path}: an N7b path`);
  for (const path of files.keys()) {
    if (!path.endsWith(".xml") || !/share_(icon|glyph)_/.test(path)) continue;
    const xml = readFileSync(path, "utf8");
    match(xml, /android:viewportWidth="(24|48)"\s+android:viewportHeight="\1"/, path);
    // Each path is a line with round ends, a solid part, or both (`sprite-glyph.test.mjs` draws them).
    for (const p of xml.match(/<path\s[^>]*\/>/g)) match(p, /strokeLineCap="round"\s+android:strokeLineJoin="round"|fillColor="#FF000000"/, path);
  }
  // AGP 8's R ids are not final: a `const val` of one is not a constant (it crashed at runtime: no getBUDDY_SMALL()).
  noMatch(read(`${KOTLIN}/share/ShareGlyphs.kt`), /const\s+val\s+\w+\s*=\s*R\./, "ShareGlyphs: no const val on an R id");
  // The full Buddy is the brand kit's file as supplied.
  match(read("share-brand/pill-dev-mascot.svg"), /viewBox="0 0 512 512"[\s\S]*radialGradient id="gbc"/);
});

test("round 2: one glyph list on every side, and a glyph never carries a hue", () => {
  const names = glyphs().map((g) => g.name).sort();
  const web = /export const SHARE_GLYPHS[^=]*=\s*\[([\s\S]*?)\];/.exec(readApp("platform/native.ts"))?.[1] ?? "";
  const swift = /public static let glyphs: Set<String> = \[([\s\S]*?)\]/.exec(read("ios/PillCore/Sources/PillCore/ShareTargets.swift"))?.[1] ?? "";
  const kotlin = /val GLYPHS: Set<String> = setOf\(([\s\S]*?)\)/.exec(read(`${KOTLIN}/share/SharePayloadStore.kt`))?.[1] ?? "";
  for (const [side, list] of [["web", web], ["iOS", swift], ["Android", kotlin]]) {
    assert.deepEqual([...list.matchAll(/"([a-z]+)"/g)].map((m) => m[1]).sort(), names, `${side}: the 22 glyphs`);
  }
  noMatch(readApp("platform/types.ts").match(/export interface ShareTargets \{[\s\S]*?\n\}/)?.[0] ?? "", /hue/, "no hue in share.targets");
  match(read("ios/PillNativePlugin/PillNativePlugin.swift"), /ShareTargets\.Project\(id: id, name: name, glyph: o\["glyph"\] as\? String\)/);
});

test("round 2: no SF Symbols, Material icons, borders, mid-dots, capitals for kinds or orange in the sheet", () => {
  const sources = [...SHEET_SWIFT, ...SHEET_KOTLIN, "ios/PillCore/Sources/PillCore/ShareInbox.swift"].map((f) => [f, read(f)]);
  sources.push(["SceneDelegate.swift (preview)", previewSwift()]);
  for (const [f, src] of sources) {
    const code = swiftCode(src);
    noMatch(code, /systemName\s*:|Image\(systemName/, `${f}: an SF Symbol`);
    noMatch(src, /android\.R\.drawable|R\.drawable\.ic_|Icons\.(Filled|Outlined|Rounded)|material-icons/, `${f}: a Material icon`);
    noMatch(code, /\.stroke\(|\.strokeBorder\(|\.border\(|setStroke\(/, `${f}: a border`);
    noMatch(src, /\u00B7/, `${f}: a mid-dot`);
    noMatch(src, /"(IMAGE|PDF|AUDIO|FILE|URL|TEXT)"/, `${f}: a kind in capitals`);
    noMatch(src, /FF4019|FF5A33|F23A13|FF7A55|D2300B/i, `${f}: orange outside Glossy Buddy`);
    noMatch(code, /UnevenRoundedRectangle/, `${f}: not on iOS 16.0`);
    noMatch(src, /✓/, `${f}: a tick`);
  }
});

test("round 2: the words: Save draft in, Draft saved in, and a line under each message, on both sides", () => {
  const ios = read("ios/PillCore/Sources/PillCore/ShareInbox.swift") + SHEET_SWIFT.map(read).join("\n");
  const android = SHEET_KOTLIN.map(read).join("\n");
  for (const [side, src] of [["iOS", ios], ["Android", android]]) {
    noMatch(src, /"Save to |"Saved to |Save to \$|Saved to \$/, `${side}: retired words`);
    for (const words of ["Share to Pill", "Add a note", "Save draft", "Pair Pill first", "Sign in to Pill, then share again.", "Nothing to share", "Pill takes photos, files, audio, links and text.", "Files unavailable", "Share a link or text instead.", "Close", "Where to save", "Skipped"]) {
      assert.ok(src.includes(words), `${side}: ${words}`);
    }
  }
  assert.ok(ios.includes("Draft saved") && ios.includes("Couldn't save") && ios.includes("Share it again."), "iOS: the Saved pill and a failed save");
  assert.ok(android.includes("Couldn't save") && android.includes('"Saving"'), "Android: Saving while it copies, and a failed save as a token");
  // iPhone: Save keeps its look while the sheet slides off (`Saving` is Android's), and the content is one scroll view.
  const sheet = swiftCode(read("ios/PillShareExtension/ShareSheetView.swift"));
  noMatch(read("ios/PillShareExtension/ShareSheetView.swift"), /"Saving"/, "iOS: no Saving state");
  noMatch(sheet, /ViewThatFits/, "iOS: one scroll view, never a second note field");
  match(sheet, /\.frame\(maxHeight: contentHeight\)/);
  match(sheet, /DragGesture\(minimumDistance: 8, coordinateSpace: \.global\)/);
  match(ios, /" in \\\(place\)"/, "iOS: the place half");
  match(android, /"\$lead in \$place"/, "Android: the place half");
});

test("round 2: Instrument Sans in the extension, read by the app's preview from the extension (no second copy)", () => {
  assert.ok(existsSync(join(MOBILE, "ios/PillShareExtension/Fonts/InstrumentSans-Variable.ttf")), "the font");
  assert.ok(existsSync(join(MOBILE, "ios/PillShareExtension/Fonts/OFL-InstrumentSans.txt")), "its licence");
  match(read("ios/PillShareExtension/Info.plist"), /<key>UIAppFonts<\/key>\s*<array>\s*<string>InstrumentSans-Variable\.ttf<\/string>/);
  const project = read("ios/project.yml");
  const app = project.slice(project.indexOf("\n  App:"), project.indexOf("\n  PillNotificationService:"));
  for (const f of ["ShareSheetView.swift", "ShareDesign.swift", "ShareGlyphs.swift"]) match(app, new RegExp(`- path: \\.\\./PillShareExtension/${f.replace(".", "\\.")}`), `the app's Debug preview compiles ${f}`);
  // A second InstrumentSans-Variable.ttf in the app would clash with Wave N7b's ("Multiple commands produce").
  noMatch(app, /PillShareExtension\/(Fonts|Assets\.xcassets)/, "the app bundles none of the extension's resources");
  match(read("ios/PillShareExtension/ShareDesign.swift"), /builtInPlugInsURL\?\.appendingPathComponent\("PillShareExtension\.appex"\)/);
  for (const f of ["ShareSheetView.swift", "ShareDesign.swift", "ShareGlyphs.swift"]) {
    match(read(`ios/PillShareExtension/${f}`), /^((\/\/[^\n]*)?\n)*#if DEBUG \|\| PILL_SHARE_EXTENSION\n[\s\S]*\n#endif\n$/, `${f}: DEBUG or extension only`);
  }
});

test("round 2: the preview states, Dark and Light, on both platforms (fifty projects replace many)", () => {
  const ios = previewSwift();
  match(ios, /case several, one, saved, message\s*\n\s*case fifty, fiftyAll = "fifty-all", fiftySearch = "fifty-search", fiftyNone = "fifty-none", fiftyChosen = "fifty-chosen"/);
  match(ios, /modalPresentationStyle = \.overFullScreen/, "over the app's own screen");
  match(ios, /struct DebugHostPage: View/, "a stand-in page behind");
  noMatch(ios, /Color\.black\.opacity/, "the stand-in page has no dim of its own: the sheet draws the scrim");
  const android = read(`${KOTLIN}/share/ShareTargetActivity.kt`);
  match(android, /DEBUG_PREVIEW_STATES = setOf\("several", "one", "saving", "message", "fifty", "fifty-all", "fifty-search", "fifty-none", "fifty-chosen"\)/);
  for (const [side, src] of [["iOS", ios], ["Android", android]]) {
    noMatch(src, /"many"|case many|== \.many/, `${side}: many is gone`);
    for (const sample of ["IMG_2041.HEIC", "Quarterly-Report.pdf", "https://pill.dev", "https://ridgeline.example/blue-hour", "Mood reference for the dark theme.", "Zebra Ops", "Observability & Incident Response", "Everything Else", '"ops"', '"zzz"']) {
      assert.ok(src.includes(sample), `${side} sample: ${sample}`);
    }
  }
  // The fifty, in the app's order, on both: names and glyphs alike.
  const iosFifty = [...ios.slice(ios.indexOf("fiftyNames"), ios.indexOf("]\n", ios.indexOf("fiftyNames"))).matchAll(/\("([^"]+)", (nil|"([a-z]+)")\)/g)].map((m) => `${m[1]}:${m[3] ?? ""}`);
  const androidFifty = [...android.slice(android.indexOf("val FIFTY"), android.indexOf("\n        )", android.indexOf("val FIFTY"))).matchAll(/"([^"]+)" to (null|"([a-z]+)")/g)].map((m) => `${m[1]}:${m[3] ?? ""}`);
  assert.equal(iosFifty.length, 50, "iOS: fifty projects");
  assert.deepEqual(androidFifty, iosFifty, "the same fifty on both");
  match(read(`${KOTLIN}/MainActivity.kt`), /ShareTargetActivity\.DEBUG_PREVIEW_STATES/, "MainActivity takes only the known states");
});

test("round 2 (#43189): at most three rows, then All projects; recents are native and go with sign-out", () => {
  // The rule on both sides.
  const core = read("ios/PillCore/Sources/PillCore/ShareRecents.swift");
  const store = read(`${KOTLIN}/share/SharePayloadStore.kt`);
  match(core, /let fits = oneColumn \? 4 : 6/);
  match(core, /let slots = oneColumn \? 2 : 4/);
  match(core, /\[picked\]\.compactMap\(\{ \$0 \}\) \+ recents \+ all\.map\(\\\.id\)/, "picked, then recents, then the app's order");
  match(store, /val fits = if \(oneColumn\) 4 else 6/);
  match(store, /val slots = if \(oneColumn\) 2 else 4/);
  match(store, /listOfNotNull\(picked\) \+ recents \+ all\.map \{ it\.id \}/);
  match(core, /public static let most = 8/);
  match(store, /const val MAX_RECENTS = 8/);
  // share.recents: native only (the `share.` prefix), named on both, written on a project save, wiped on sign-out.
  match(read("ios/PillCore/Sources/PillCore/AppGroupKeychain.swift"), /public static let shareRecents = "share\.recents"/);
  match(read(`${KOTLIN}/KeystoreVault.kt`), /const val SHARE_RECENTS = "share\.recents"/);
  match(swiftCode(read("ios/PillShareExtension/ShareViewController.swift")), /try\? ShareRecents\.record\(destination, in: AppGroupKeychain\.shared\)/);
  match(swiftCode(read(`${KOTLIN}/share/ShareTargetActivity.kt`)), /if \(chosen is SharePayloadStore\.Destination\.Project\) \{\s*runCatching \{ vault\.set\(KeystoreVault\.SHARE_RECENTS/);
  match(swiftCode(read("ios/PillNativePlugin/PillNativePlugin.swift")), /ShareTargets\.clear\(from: store\)\s*try\? ShareRecents\.clear\(from: store\)/, "iOS sign-out");
  const plugin = swiftCode(read(`${KOTLIN}/PillNativePlugin.kt`));
  assert.equal((plugin.match(/vault\.delete\(KeystoreVault\.SHARE_RECENTS\)/g) ?? []).length, 2, "Android: both sign-out paths");
  noMatch(readApp("platform/native.ts") + readApp("shell/BridgeRuntime.tsx"), /share\.recents|recents/i, "the web never touches recents");
  // The glyph lists and drawings it needs.
  for (const name of ["search", "back", "clear"]) {
    assert.ok(existsSync(join(MOBILE, `android/app/src/main/res/drawable/share_icon_${name}.xml`)), `Android share_icon_${name}`);
    assert.ok(existsSync(join(MOBILE, `ios/PillShareExtension/Assets.xcassets/ShareIcon${name[0].toUpperCase() + name.slice(1)}.imageset`)), `iOS ShareIcon ${name}`);
  }
});

test("round 2 (#43189): the All projects cell and the list, with the same words on both", () => {
  const ios = SHEET_SWIFT.map(read).join("\n");
  const android = read(`${KOTLIN}/share/ShareTargetActivity.kt`);
  for (const [side, src] of [["iOS", ios], ["Android", android]]) {
    for (const words of ["All projects", "Search projects", "No matches", "Back", "Clear"]) assert.ok(src.includes(`"${words}"`), `${side}: ${words}`);
    match(src, /Search \\?\(?\$?\{?[a-zA-Z.]*count\)?\}? projects/, `${side}: the field names the real count`);
  }
  // iOS: one flag, the items tone on All projects, localized-insensitive matching, the Search key, the list never cancels.
  const sheet = swiftCode(read("ios/PillShareExtension/ShareSheetView.swift"));
  match(sheet, /@Published var showingList = false/);
  match(read("ios/PillShareExtension/ShareSheetView.swift"), /\.fill\(ShareTone\.items\)\)[\s\S]{0,300}accessibilityLabel\("All projects"\)/, "All projects in the items tone");
  match(sheet, /\.submitLabel\(\.search\)/);
  match(sheet, /\.onTapGesture \{ model\.showingList \? closeList\(\) : model\.cancel\(\) \}/, "a tap on the scrim leaves the list, never the share");
  match(sheet, /if far, model\.showingList \{[\s\S]{0,60}closeList\(\)/, "a pull leaves the list, never the share");
  match(sheet, /LazyVStack\(spacing: 0\)/);
  noMatch(sheet, /ViewThatFits/);
  // Android: a third state, Back and the scrim return to the sheet, actionSearch.
  const code = swiftCode(android);
  match(code, /object AllProjects : Shown\(\)/);
  match(code, /handleOnBackPressed\(\) = if \(shown == Shown\.AllProjects\) closeList\(\) else cancel\(\)/);
  match(code, /setOnClickListener \{ if \(shown == Shown\.AllProjects\) closeList\(\) else cancel\(\) \}/);
  match(code, /imeOptions = EditorInfo\.IME_ACTION_SEARCH/);
  match(code, /if \(found\.size == 1\) pick\(found\[0\]\.first\) else hideIme\(\)/);
  // #43435: the morph runs together (never AutoTransition's one-after-another), the note's keyboard drops on entry, and a
  // count is announced only when it changes; iOS under Reduce Motion does not move the ground.
  match(code, /TransitionSet\(\)\.setOrdering\(TransitionSet\.ORDERING_TOGETHER\)/);
  noMatch(code, /AutoTransition/);
  match(code, /private fun openList\(\) \{\s*hideIme\(\)/);
  match(code, /if \(announce && n != announcedMatches\)/);
  match(sheet, /if reduceMotion \{ change\(\) \} else \{ withAnimation\(\.easeOut\(duration: duration\), change\) \}/);
  match(sheet, /guard n != announcedMatches else \{ return \}/);
});

test("round 2 rev 4: the iPhone sheet takes the whole screen and draws Pill's scrim; the Saved pill is Paper in Light", () => {
  const plist = read("ios/PillShareExtension/Info.plist");
  const attributes = /<key>NSExtensionAttributes<\/key>\s*<dict>([\s\S]*?)<key>NSExtensionActivationRule<\/key>/.exec(plist)?.[1] ?? "";
  match(attributes, /<key>NSExtensionShareWantsFullScreenPresentation<\/key>\s*<true\/>/, "inside NSExtensionAttributes");
  match(swiftCode(read("ios/PillShareExtension/ShareViewController.swift")), /modalPresentationStyle = \.overFullScreen/);
  const design = read("ios/PillShareExtension/ShareDesign.swift");
  match(design, /static let scrim = dynamic\(dark: 0x000000, light: 0x000000, alpha: 0\.48, lightAlpha: 0\.20\)/, "scrim 48% / 20%");
  match(design, /static let savedPill = dynamic\(dark: 0x2A2B27, light: 0xF4F4F1\)/, "Saved pill: Paper in Light");
  match(design, /static let tightShadow = dynamic\(dark: 0x000000, light: 0x121311, alpha: 0\.30, lightAlpha: 0\.10\)/);
  match(design, /shadow\(color: ShareTone\.tightShadow, radius: 3, x: 0, y: 2\)/);
  const sheet = swiftCode(read("ios/PillShareExtension/ShareSheetView.swift"));
  match(sheet, /ShareTone\.scrim\s*\.ignoresSafeArea\(\)/, "the sheet's scrim covers the whole screen");
  match(sheet, /\(outcome == \.saved \? Color\.clear : ShareTone\.scrim\)/, "a message has the scrim; the Saved pill none");
  match(sheet, /\.shareOverlayShadow\(\)\.shareTightShadow\(\)/, "the Saved pill's two shadows");
  // The sheet and scrim leave together (the scrim fades, never slides off with the hosting view).
  match(swiftCode(read("ios/PillShareExtension/ShareViewController.swift")), /withAnimation\(\.easeIn\(duration: 0\.22\)\) \{ model\.leaving = true \}/);
});

test("round 2: Android's bars, scrim and sheet as the spec draws them", () => {
  const code = swiftCode(read(`${KOTLIN}/share/ShareTargetActivity.kt`));
  const raw = read(`${KOTLIN}/share/ShareTargetActivity.kt`);
  match(raw, /0x99000000/, "Dark scrim, black 60%");
  match(raw, /0x66000000/, "Light scrim, black 40%");
  match(code, /isAppearanceLightStatusBars = false/, "status bar icons light in both themes");
  match(code, /isAppearanceLightNavigationBars = palette == Palette\.LIGHT/, "navigation bar icons by the sheet's theme");
  match(code, /if \(wide\) dp\(560\)/, "560 wide at 600 dp and wider");
  match(code, /val oneColumn = resources\.configuration\.fontScale >= 1\.3f/, "one column at a font scale of 1.3");
  match(code, /placesView\(cells, if \(oneColumn\) 1 else 2\)/);
  match(code, /cornerRadii = floatArrayOf\(r, r, r, r, 0f, 0f, 0f, 0f\)/, "top corners only");
  match(code, /ellipsize = TextUtils\.TruncateAt\.END/);
  match(code, /ForegroundColorSpan\(palette\.onStrongSecond\)/, "the place half in the second on-strong colour");
});
