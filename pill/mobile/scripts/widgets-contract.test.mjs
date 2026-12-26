// Static checks for the Home Screen and Lock Screen widgets (Wave N7b, wiki `ux/widgets`), read from the files
// themselves, as `store-hardening.test.mjs` reads the store rules:
//
//   - One link grammar in three places: the vectors file is read by the web client's, iOS's and Android's tests, and
//     the web client never knows the native DEBUG preview's link.
//   - The DEBUG preview gallery is DEBUG only: compiled out of an iOS Release (`#if DEBUG`), a no-op in an Android
//     release (`BuildConfig.DEBUG`), never exported.
//   - Nothing the wave must not bring: no speech framework or its usage string, no responder-chain `openURL`, no
//     advertising id, no foreground service, no exact alarms; no edit to the composer (its mic is pressed from outside).
//   - The targets and declarations: the iOS widget extension (App Group, bundled Instrument Sans, privacy manifest,
//     extension-only API) embedded in the app; the three Android widgets, their configuration screen, the minute
//     refresh's receiver, pinned Glance.
//   - The look's own rules where code could break them: no mid-dot, no status dot, no orange outside the mark's files.
//   - The marks and glyphs are what `gen-widget-assets.mjs` writes from the official files, never drawn by hand, and
//     each iOS image is kept well under the pixel limits reported for WidgetKit archives.
//
//   node --test scripts/widgets-contract.test.mjs      (in pill/mobile)

import { test } from "node:test";
import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { existsSync, readdirSync, readFileSync, statSync } from "node:fs";
import { join, relative, resolve } from "node:path";
import { MARKS, WIDGET_IMAGE_MAX_PX } from "./gen-widget-assets.mjs";
import { swiftCode } from "./swift-source.mjs";

const MOBILE = resolve(import.meta.dirname, "..");
const PILL = resolve(MOBILE, "..");
const read = (rel) => readFileSync(join(MOBILE, rel), "utf8");
const readPill = (rel) => readFileSync(join(PILL, rel), "utf8");
const VECTORS = JSON.parse(read("test-vectors/widget-vectors.json"));

/** Every file under `dir` (relative to pill/mobile) whose name passes `keep`. */
function files(dir, keep = () => true) {
  const root = join(MOBILE, dir);
  if (!existsSync(root)) return [];
  const out = [];
  const walk = (d) => {
    for (const name of readdirSync(d)) {
      // Never into build output (SwiftPM's `.build`, Gradle's `build`) or installed packages.
      if (name.startsWith(".") || name === "build" || name === "node_modules") continue;
      const p = join(d, name);
      if (statSync(p).isDirectory()) walk(p);
      else if (keep(name)) out.push(relative(MOBILE, p));
    }
  };
  walk(root);
  return out.sort();
}

const IOS_WIDGETS = "ios/PillWidgets";
const ANDROID_WIDGETS = "android/app/src/main/java/dev/pill/app/widgets";
const swiftFiles = () => files(IOS_WIDGETS, (n) => n.endsWith(".swift"));
const kotlinFiles = () => files(ANDROID_WIDGETS, (n) => n.endsWith(".kt"));

/**
 * The whole points each `view(label: …)` in Swift `src` is drawn at. Every use of the view but its own declaration must
 * give a plain whole number there: a size worked out (`150 * grow`), a fraction (`150.9`) or a name is one these checks
 * cannot read, so it throws rather than pass unread.
 */
export function drawnPoints(src, view, label) {
  const code = swiftCode(src);
  const out = [];
  for (const m of code.matchAll(new RegExp(String.raw`(?<!\w)${view}(?!\w)`, "g"))) {
    if (/\bstruct\s+$/.test(code.slice(0, m.index))) continue;
    const n = new RegExp(String.raw`^${view}\(\s*${label}:\s*(\d+)\s*[,)]`).exec(code.slice(m.index));
    if (!n) throw new Error(`${view}'s ${label} is no whole number: ${src.slice(m.index).split("\n", 1)[0].trim()}`);
    out.push(Number(n[1]));
  }
  return out;
}

/**
 * Every place Swift `src` names a mark's image, as `view: use`: a string literal (`Image("BuddyFull")`, any call that
 * takes the name), one finished by an interpolation (`Image("Buddy\(cut)")`), or an asset symbol, bare or by its type
 * (`.buddyFull`, `ImageResource.buddyFull`, `UIImage.buddyFull`), with the top-level type it stands in. Comments are left
 * out. A name whose literal does not start with the mark's (`Image("\(mark)Full")`) is not seen.
 */
export function markSites(src) {
  const code = swiftCode(src);
  const out = [];
  const name = String.raw`"(?:Buddy|Capsule)\w*(?:"|\\#*\()`;
  const symbol = String.raw`(?:\w+(?:\s*\.\s*\w+)*\s*)?\.\s*(?:buddy(?:Small|Full|Mono)|capsuleMono)\w*`;
  for (const m of src.matchAll(new RegExp(String.raw`(?:\w+\(\s*(?:\w+:\s*)?)?(?:${name}|${symbol})`, "g"))) {
    // In a comment every character is blank; a string's quotes and a symbol's dot are code.
    const at = m.index + m[0].search(/"|\.\s*(?:buddy|capsule)/);
    if (code[at] === " ") continue;
    const owner = [...code.slice(0, m.index).matchAll(/^(?:\w+ )*(?:struct|class|enum|extension|func) (\w+)/gm)].at(-1)?.[1] ?? "top level";
    out.push(`${owner}: ${m[0]}`);
  }
  return out;
}

/** The body of top-level `struct name` in Swift `src`, comments and string text blanked. */
function structBody(src, name) {
  const m = new RegExp(String.raw`^struct ${name}\b[^{]*\{([\s\S]*?)^\}`, "m").exec(swiftCode(src));
  assert.ok(m, `struct ${name}`);
  return m[1];
}

/** Whether every `needle` in Swift `text` lies inside an `#if DEBUG … #endif` (nested `#if`s counted). */
export function onlyInDebug(text, needle) {
  const lines = text.split("\n");
  const stack = [];
  for (const line of lines) {
    const t = line.trim();
    if (/^#if\b/.test(t)) stack.push(/^#if\s+DEBUG\b/.test(t));
    else if (/^#endif\b/.test(t)) stack.pop();
    if (line.includes(needle) && !/^(#|\/\/|\/\*|\*)/.test(t) && !stack.includes(true)) return false;
  }
  return true;
}

// ------------------------------------------------------------------------------------------------- links

test("the link vectors are read by all three: the web client's, iOS's and Android's tests", () => {
  assert.ok(VECTORS.links.length >= 40 && VECTORS.shortAgo.length >= 20 && VECTORS.sizeClass.length >= 10 && VECTORS.snapshots.length >= 4);
  assert.match(readPill("client/app/src/platform/platform.test.mjs"), /widget-vectors\.json/);
  const swiftTests = files("ios/PillCore/Tests", (n) => n.endsWith(".swift")).map(read).join("\n");
  assert.match(swiftTests, /widget-vectors/);
  const kotlinTests = files("android/app/src/test", (n) => n.endsWith(".kt")).map(read).join("\n");
  assert.match(kotlinTests, /widget-vectors\.json/);
  // A notification can never carry a widget's own link (the hub's allow-list, the natives' `isNotificationLink`).
  for (const v of VECTORS.links) if (v.notification) assert.match(v.raw, /^pill:\/\/((inbox|thread|discussion|task)\/[^/?#]+|settings\/updates\/?$)/i, v.raw);
});

test("the web client never knows the native DEBUG preview's link", () => {
  const web = readPill("client/app/src/platform/deepLink.ts");
  assert.doesNotMatch(web, /debug-widgets-preview/);
  assert.ok(VECTORS.links.some((v) => v.raw.startsWith("pill://debug-widgets-preview") && v.target === null), "the vectors hold it refused");
});

// ------------------------------------------------------------------------------------------------- DEBUG only

test("iOS: the preview gallery is compiled into DEBUG builds only", () => {
  const all = [...swiftFiles(), "ios/PillNativePlugin/PillNativePlugin.swift"];
  let seen = 0;
  for (const f of all) {
    const text = read(f);
    for (const needle of ["debug-widgets-preview", "WidgetDebugPreview"]) {
      if (!text.includes(needle)) continue;
      seen++;
      assert.ok(onlyInDebug(text, needle), `${f}: ${needle} outside #if DEBUG`);
    }
  }
  assert.ok(seen >= 2, "the preview and the plugin's hook are both there");
});

test("Android: the preview gallery does nothing in a release and is never exported", () => {
  const sources = [...kotlinFiles(), "android/app/src/main/java/dev/pill/app/PillNativePlugin.kt"].map((f) => [f, read(f)]);
  const withPreview = sources.filter(([, t]) => t.includes("debug-widgets-preview") || /WidgetDebugPreview/.test(t));
  assert.ok(withPreview.length >= 1);
  for (const [f, t] of withPreview) assert.match(t, /BuildConfig\.DEBUG/, `${f} gates on BuildConfig.DEBUG`);
  const manifest = read("android/app/src/main/AndroidManifest.xml");
  const preview = /<activity\b[^>]*WidgetDebugPreview[^>]*>/s.exec(manifest);
  if (preview) assert.match(preview[0], /android:exported="false"/);
});

// ------------------------------------------------------------------------------------------------- never

test("nothing the wave must not bring: speech, responder openURL, advertising id, foreground service, exact alarms", () => {
  const swift = [...swiftFiles(), "ios/PillNativePlugin/PillNativePlugin.swift"].map((f) => [f, swiftCode(read(f))]);
  for (const [f, code] of swift) {
    assert.doesNotMatch(code, /\bimport\s+Speech\b|\bSFSpeech\w*/, f);
    assert.doesNotMatch(code, /openURL[^\n]*responder|responder[^\n]*openURL|perform\(\s*#selector\(\s*openURL/i, f);
  }
  for (const plist of files("ios", (n) => n === "Info.plist")) assert.doesNotMatch(read(plist), /NSSpeechRecognitionUsageDescription/, plist);
  const manifest = read("android/app/src/main/AndroidManifest.xml");
  // Asked for, that is: the merged-in foreground service permission stays removed (`tools:node="remove"`).
  for (const m of manifest.matchAll(/<uses-permission\b[^>]*>/g)) {
    if (/FOREGROUND_SERVICE|SCHEDULE_EXACT_ALARM|USE_EXACT_ALARM/.test(m[0])) assert.match(m[0], /tools:node="remove"/, m[0]);
  }
  assert.match(manifest, /android:name="android\.permission\.FOREGROUND_SERVICE"\s+tools:node="remove"/);
  assert.doesNotMatch(manifest, /<uses-permission\s+android:name="com\.google\.android\.gms\.permission\.AD_ID"\s*\/>/);
  for (const f of kotlinFiles()) assert.doesNotMatch(read(f), /setExact\w*\(|startForeground|FOREGROUND_SERVICE/, f);
});

test("the composer is left alone, and no link presses its mic: Dictate is a trusted native handoff", () => {
  const composer = readPill("client/app/src/thread/Composer.tsx");
  assert.doesNotMatch(composer, /widgetLaunch|widgetSync|pill:\/\/dictate|startDictationWhenReady/);
  // No bare `pill://dictate` and no DOM-polling mic clicker, anywhere in the web client's sources.
  for (const f of ["shell/BridgeRuntime.tsx", "shell/widgetLaunch.ts", "platform/deepLink.ts", "platform/types.ts", "platform/bridgeRuntime.ts"]) {
    const src = readPill(`client/app/src/${f}`).replace(/\/\/[^\n]*|\/\*[\s\S]*?\*\//g, "");
    assert.doesNotMatch(src, /pill:\/\/dictate|startDictationWhenReady|COMPOSER_MIC|DICTATE_WAIT_MS|DictateWait|kind: "dictate"/, f);
  }
  // Nor in either app's widget code or link builders: no `dictate` widget link to build or accept.
  for (const f of [...swiftFiles(), ...kotlinFiles(), "ios/PillCore/Sources/PillCore/WidgetLink.swift", "android/app/src/main/java/dev/pill/app/DeepLink.kt"]) {
    const code = swiftCode(read(f));
    assert.doesNotMatch(code, /WidgetLink\.dictate\b|\bdictateLink\b|"new",\s*"dictate"/, f);
    assert.doesNotMatch(read(f), /"pill:\/\/dictate\b/, f);
  }
  const vectors = VECTORS.links.filter((l) => /^pill:\/\/dictate\b/i.test(l.raw));
  assert.ok(vectors.length >= 2);
  for (const l of vectors) assert.deepEqual([l.target, l.hash, l.notification, l.widget], [null, null, false, false], l.raw);
});

test("iOS: Dictate is PillWidgetDictateIntent everywhere (Home Screen half, Lock Screen circle and row), never a URL", () => {
  const data = read("ios/PillWidgets/Shared/WidgetData.swift");
  const code = swiftCode(data);
  assert.match(code, /@available\(iOS 17\.0, \*\)\s*struct\s+PillWidgetDictateIntent\s*:\s*AppIntent\b/);
  const intent = code.slice(code.indexOf("struct PillWidgetDictateIntent"));
  assert.match(intent, /static\s+var\s+openAppWhenRun\s*:\s*Bool\s*=\s*true/);
  assert.match(intent, /static\s+var\s+isDiscoverable\s*:\s*Bool\s*=\s*false/);
  assert.match(intent, /var\s+projectId\s*:\s*String\?/);
  assert.match(intent, /IntentHandoff\(action:\s*\.dictate,\s*destination:\s*destination,\s*createdAt:\s*IntentHandoff\.nowMs\(\)\)/);
  assert.match(intent, /handoff\.save\(to:\s*AppGroupKeychain\.shared\)/);
  assert.match(intent, /WidgetPendingLink\.store\(handoff\.link\)/);
  assert.match(intent, /SafeId\.isValid/);
  // No project: no destination (Home's new thread), never the Assistant; signed out: nothing kept.
  assert.match(intent, /let\s+destination\s*:\s*ShareDestination\?\s*=\s*projectId\.flatMap/);
  assert.doesNotMatch(intent, /\?\?\s*\.assistant/);
  assert.match(intent, /guard\s+WidgetStore\.paired\s+else\s*\{\s*return\s+\.result\(\)\s*\}/);
  // The pending link takes a widget link or exactly a Dictate handoff's, never another Shortcut's.
  assert.match(code, /DeepLink\.isWidgetLink\(link\)\s*\|\|\s*IntentHandoff\.isDictateLink\(link\)/);
  assert.equal((code.match(/accepts\(link\)/g) ?? []).length, 2, "store and take both check it");
  const views = swiftCode(read("ios/PillWidgets/Shared/WidgetViews.swift"));
  assert.match(views, /intent:\s*PillWidgetDictateIntent\(projectId:\s*project\)/, "the capsule's Dictate half");
  const circular = views.slice(views.indexOf("struct CaptureCircular"), views.indexOf("struct CaptureRectangular"));
  const rectangular = views.slice(views.indexOf("struct CaptureRectangular"));
  for (const [name, body] of [["CaptureCircular", circular], ["CaptureRectangular", rectangular.slice(0, rectangular.indexOf("\n}\n") + 3)]]) {
    assert.match(body, /Button\(intent:\s*PillWidgetDictateIntent\(projectId:/, name);
    assert.match(body, /\.buttonStyle\(\.plain\)/, name);
    assert.doesNotMatch(body, /widgetURL/, name);
  }
  const rawViews = read("ios/PillWidgets/Shared/WidgetViews.swift");
  assert.match(rawViews.slice(rawViews.indexOf("struct CaptureCircular"), rawViews.indexOf("struct CaptureRectangular")), /\.accessibilityLabel\("Dictate"\)/);
});

test("Android: Dictate starts the non-exported WidgetDictateActivity, which keeps share.intent and opens pill://intent/dictate", () => {
  const manifest = read("android/app/src/main/AndroidManifest.xml").replace(/<!--[\s\S]*?-->/g, "");
  const activity = /<activity\b[^>]*android:name="\.widgets\.WidgetDictateActivity"[^>]*>/.exec(manifest)?.[0] ?? "";
  assert.ok(activity, "WidgetDictateActivity is declared");
  for (const attr of ['android:exported="false"', 'android:excludeFromRecents="true"', 'android:noHistory="true"', 'android:taskAffinity=""', 'android:theme="@android:style/Theme.Translucent.NoTitleBar"']) {
    assert.ok(activity.includes(attr), attr);
  }
  assert.doesNotMatch(activity, /\/>\s*<intent-filter/);
  const rules = read("android/app/proguard-rules.pro").split("\n").filter((l) => !l.trim().startsWith("#")).join("\n");
  assert.match(rules, /-keep class dev\.pill\.app\.widgets\.WidgetDictateActivity\b/);
  const code = swiftCode(read(`${ANDROID_WIDGETS}/WidgetDictateActivity.kt`));
  assert.match(code, /DeepLink\.isSafeId\(it\)/);
  assert.match(code, /IntentHandoff\.dictate\(project,\s*System\.currentTimeMillis\(\)\)/);
  assert.match(code, /handoff\.save\(KeystoreVault\.get\(this\)\)/);
  assert.match(code, /if\s*\(\s*!paired\(\)\s*\)\s*\{[\s\S]{0,300}?finish\(\)\s*return\s*\}[\s\S]*IntentHandoff\.dictate/, "signed out: nothing kept");
  assert.match(code, /WidgetStore\.read\(this\)\?\.paired == true/);
  assert.match(read("scripts/check-release-dex.sh"), /"Ldev\/pill\/app\/widgets\/WidgetDictateActivity;": \["\(\)V"\]/, "R8 keeps it, checked in the release dex");
  assert.match(code, /Intent\(Intent\.ACTION_VIEW,\s*Uri\.parse\(handoff\.link\(\)\)\)\s*\.setClass\(this,\s*MainActivity::class\.java\)/);
  for (const flag of ["FLAG_ACTIVITY_NEW_TASK", "FLAG_ACTIVITY_SINGLE_TOP", "FLAG_ACTIVITY_CLEAR_TOP"]) assert.match(code, new RegExp(flag));
  assert.match(code, /\bfinish\(\)/);
  assert.match(swiftCode(read(`${ANDROID_WIDGETS}/WidgetUi.kt`)), /fun\s+openDictate\(context:\s*Context,\s*projectId:\s*String\?\):\s*Action\s*=\s*actionStartActivity\(WidgetDictateActivity\.intent\(context,\s*projectId\)\)/);
  assert.match(swiftCode(read(`${ANDROID_WIDGETS}/QuickCaptureGlanceWidget.kt`)), /\.clickable\(openDictate\(context,\s*target\.projectId\)\)/);
  // Pure: the JVM tests read it with no android.* at all.
  assert.doesNotMatch(read("android/app/src/main/java/dev/pill/app/IntentHandoff.kt"), /^import android\./m);
});

test("no widget approves anything: taps only open", () => {
  for (const f of [...swiftFiles(), ...kotlinFiles()]) {
    const t = read(f);
    assert.doesNotMatch(t, /ask\.answer|quickApprove|QuickApprove|approveAsk/, f);
  }
});

// ------------------------------------------------------------------------------------------------- targets

test("iOS: the widget extension is its own target, embedded, with the App Group, the font and a privacy manifest", () => {
  const yml = read("ios/project.yml");
  const target = /\n  PillWidgets:\n([\s\S]*?)(?=\n  [A-Za-z]|\n?$)/.exec(yml)?.[1] ?? "";
  assert.match(target, /type: app-extension/);
  assert.match(target, /PRODUCT_BUNDLE_IDENTIFIER: \$\(PILL_BUNDLE_ID\)\.widgets/);
  assert.match(target, /APPLICATION_EXTENSION_API_ONLY: YES/);
  assert.match(target, /package: PillCore/);
  assert.match(yml, /- target: PillWidgets/, "the app embeds it");
  const plist = read(`${IOS_WIDGETS}/Info.plist`);
  assert.match(plist, /com\.apple\.widgetkit-extension/);
  assert.match(plist, /<key>PillAppGroup<\/key>\s*<string>\$\(PILL_APP_GROUP\)<\/string>/);
  assert.match(plist, /<key>UIAppFonts<\/key>[\s\S]*InstrumentSans-Variable\.ttf/);
  assert.match(read(`${IOS_WIDGETS}/PillWidgets.entitlements`), /com\.apple\.security\.application-groups[\s\S]*\$\(PILL_APP_GROUP\)/);
  assert.ok(existsSync(join(MOBILE, IOS_WIDGETS, "PrivacyInfo.xcprivacy")));
  assert.ok(existsSync(join(MOBILE, IOS_WIDGETS, "Fonts/InstrumentSans-Variable.ttf")) && existsSync(join(MOBILE, IOS_WIDGETS, "Fonts/OFL-InstrumentSans.txt")), "the font and its licence");
});

test("iOS: the snapshot is written for the widgets only, protected, never backed up, and wiped on sign-out", () => {
  const raw = read("ios/PillNativePlugin/PillNativePlugin.swift");
  assert.match(raw, /CAPPluginMethod\(name: "widgetsSync"/);
  assert.match(raw, /CAPPluginMethod\(name: "widgetsClear"/);
  const plugin = swiftCode(raw);
  const all = [plugin, ...swiftFiles().map((f) => swiftCode(read(f))), ...files("ios/PillCore/Sources", (n) => n.endsWith(".swift")).map((f) => swiftCode(read(f)))].join("\n");
  assert.match(all, /completeFileProtectionUntilFirstUserAuthentication|completeUntilFirstUserAuthentication/);
  assert.match(all, /isExcludedFromBackup\s*=\s*true/);
  assert.match(all, /reloadAllTimelines\(\)/);
  assert.match(readPill("client/app/src/shell/link.ts"), /widgets\?\.clear\(\)/, "sign-out clears the widgets");
});

test("iOS: both privacy manifests give the App Group defaults' reason (1C8F.1); the app keeps its own (CA92.1)", () => {
  const reasons = (f) => {
    const x = read(f);
    const at = x.indexOf("NSPrivacyAccessedAPICategoryUserDefaults");
    assert.ok(at >= 0, `${f}: UserDefaults declared`);
    return x.slice(at, x.indexOf("</dict>", at));
  };
  assert.match(reasons(`${IOS_WIDGETS}/PrivacyInfo.xcprivacy`), /<string>1C8F\.1<\/string>/);
  const app = reasons("ios/App/App/PrivacyInfo.xcprivacy");
  assert.match(app, /<string>1C8F\.1<\/string>/);
  assert.match(app, /<string>CA92\.1<\/string>/);
});

test("Android: release builds keep the widgets and WorkManager's merger, and the boat check builds one", () => {
  const rules = read("android/app/proguard-rules.pro").split("\n").filter((l) => !l.trim().startsWith("#")).join("\n");
  assert.match(rules, /-keep class \* extends androidx\.glance\.appwidget\.GlanceAppWidget/);
  assert.match(rules, /-keep class \* extends androidx\.work\.InputMerger\s*\{\s*public <init>\(\);\s*\}/);
  // R8 full mode keeps no reflective constructor on its own: Room's generated database (WorkDatabase_Impl, whose loss
  // crashed a release build at launch), App Startup's initializers, WorkManager's workers and Glance's callbacks.
  assert.match(rules, /-keep class \* extends androidx\.room\.RoomDatabase\s*\{\s*<init>\(\);\s*\}/);
  assert.match(rules, /-keep class \* implements androidx\.startup\.Initializer\s*\{\s*<init>\(\);\s*\}/);
  assert.match(rules, /-keep class \* extends androidx\.work\.ListenableWorker\s*\{\s*public <init>\(android\.content\.Context, androidx\.work\.WorkerParameters\);\s*\}/);
  assert.match(rules, /-keep class \* implements androidx\.glance\.appwidget\.action\.ActionCallback\s*\{\s*<init>\(\);\s*\}/);
  assert.match(rules, /-keep class \* extends androidx\.glance\.appwidget\.GlanceAppWidgetReceiver\s*\{\s*<init>\(\);\s*\}/);
  assert.match(read("scripts/check-release-dex.sh"), /WorkDatabase_Impl/);
  assert.match(read("scripts/boat-mobile-check.sh"), /check-release-dex\.sh/, "every boat release build has its dex checked");
  assert.match(read("scripts/boat-mobile-check.sh"), /for flavor in Play Foss; do\n.*"test\$\{flavor\}ReleaseUnitTest" "assemble\$\{flavor\}Debug" "assemble\$\{flavor\}Release"\)\n/);
});

test("Android: Pill's Dark and Light only (no wallpaper colors); only Quick capture has a settings screen", () => {
  for (const w of ["inbox", "running"]) {
    const x = read(`android/app/src/main/res/xml/widget_${w}_info.xml`);
    assert.doesNotMatch(x, /android:configure=|widgetFeatures/, w);
    assert.ok(!existsSync(join(MOBILE, `android/app/src/main/res/xml-v31/widget_${w}_info.xml`)), `${w}: no Android 12 settings screen either`);
  }
  const capture = read("android/app/src/main/res/xml/widget_capture_info.xml");
  assert.match(capture, /android:configure="dev\.pill\.app\.widgets\.WidgetConfigActivity"/);
  assert.match(capture, /reconfigurable/);
  assert.match(capture, /configuration_optional/);
  // Owner, 21 Dec 2026: "keep white and black". No Material You roles, no color style setting or preview mode.
  for (const f of kotlinFiles()) {
    const t = read(f);
    assert.doesNotMatch(t, /GlanceTheme|dynamicThemeColorProviders|ColorStyle|MATERIAL\b|colorScheme/, f);
  }
  assert.doesNotMatch(read("android/app/src/main/res/values/widget_strings.xml"), /Wallpaper|Color style/);
  assert.doesNotMatch(read("android/app/build.gradle.kts"), /glance-material3/, "no Material 3 palette library");
});

test("with the App lock on, the widgets show counts only: the web app blanks every title and name", () => {
  const sync = readPill("client/app/src/shell/widgetSync.ts");
  assert.match(sync, /appLockOn\(/);
  const redacted = VECTORS.snapshots.find((x) => x.name.startsWith("redacted"));
  const s = JSON.parse(redacted.json);
  assert.equal(s.redacted, true);
  for (const a of s.inbox.asks) assert.ok(a.title === "" && !a.projectName && !a.roleName);
  for (const t of s.running.threads) assert.ok(t.title === "" && !t.projectName && !t.roleName);
  for (const l of s.running.byProject) assert.equal(l.projectName, "");
  for (const p of s.capture.projects) assert.equal(p.name, "");
});

test("Android: three widgets, their configuration screen and the refresh receiver, declared; Glance pinned", () => {
  const manifest = read("android/app/src/main/AndroidManifest.xml");
  const receivers = [...manifest.matchAll(/<receiver\b[\s\S]*?<\/receiver>/g)].map((m) => m[0]).filter((r) => r.includes("APPWIDGET_UPDATE"));
  assert.equal(receivers.length, 3, "Inbox, Running threads, Quick capture");
  for (const r of receivers) {
    assert.match(r, /android:exported="true"/);
    assert.match(r, /android:name="android\.appwidget\.provider"/);
  }
  assert.match(manifest, /android\.appwidget\.action\.APPWIDGET_CONFIGURE/);
  const infos = files("android/app/src/main/res/xml", (n) => n.startsWith("widget_") && n.endsWith(".xml"));
  assert.equal(infos.length, 3);
  for (const f of infos) {
    // Their settings (android:configure) are checked apart, by API level, below.
    assert.match(read(f), /android:resizeMode="horizontal\|vertical"/, f);
  }
  const vars = read("android/variables.gradle");
  assert.match(vars, /glanceVersion\s*=\s*'\d+\.\d+\.\d+'/, "pinned exactly");
  assert.doesNotMatch(read("android/app/build.gradle.kts"), /glance[^\n]*\+/);
});

// ------------------------------------------------------------------------------------------------- the look

test("white and black only: no blue anywhere in the widgets or their previews (owner, 21 Dec 2026)", () => {
  // Every color literal in the widgets' own code is one of Pill's neutrals (or white/black), never a tinted one.
  const NEUTRAL = new Set(["121311", "F4F4F1", "9FA197", "5A5C54", "2A2B27", "1D1E1B", "E7E7E2", "EDEDEA", "1C1D1A", "FFFFFF", "000000", "33342F", "D4D4CE", "7E8079"]);
  for (const f of [...swiftFiles(), ...kotlinFiles()]) {
    const t = read(f);
    assert.doesNotMatch(t, /Color\.(blue|indigo|cyan|teal|mint|purple)\b|systemBlue|accentColor/, `${f}: a blue`);
    for (const m of t.matchAll(/(?:pillHex:\s*0x|0xFF|Color\(0x(?:FF)?)([0-9A-Fa-f]{6})\b/g)) assert.ok(NEUTRAL.has(m[1].toUpperCase()), `${f}: color ${m[1]} is not one of Pill's neutrals`);
  }
});

test("no mid-dot, no status dot and no orange in the widgets' own code (only inside the mark's files)", () => {
  const ORANGE = /#?(FF5A33|F23A13|FF7A55|FF4019|D2300B|FF6A55)\b/i;
  for (const f of [...swiftFiles(), ...kotlinFiles(), ...files("android/app/src/main/res/values", (n) => n.startsWith("widget"))]) {
    const t = read(f);
    assert.doesNotMatch(t, /\u00b7|&middot;|\\u00b7/i, `${f}: a mid-dot`);
    assert.doesNotMatch(t, ORANGE, `${f}: orange outside the mark`);
    assert.doesNotMatch(t, /statusDot|status_dot|StatusDot/, `${f}: a status dot`);
  }
});

test("the marks and glyphs are what the generator writes from the official files", () => {
  const out = execFileSync(process.execPath, [join(MOBILE, "scripts/gen-widget-assets.mjs"), "--check"], { encoding: "utf8" });
  assert.match(out, /widget assets current \(89 files\)/);
  // The Lock Screen's inline capsule is a bitmap already at its size (the inline family ignores frames): 19 pt.
  const inline = JSON.parse(read("ios/PillWidgets/Assets.xcassets/CapsuleMonoInline.imageset/Contents.json"));
  assert.deepEqual(inline.images.map((i) => i.scale), ["1x", "2x", "3x"]);
  for (const [k, px] of [[1, 19], [2, 38], [3, 57]]) {
    const png = readFileSync(join(MOBILE, `ios/PillWidgets/Assets.xcassets/CapsuleMonoInline.imageset/capsule_mono_inline@${k}x.png`));
    assert.equal(png.readUInt32BE(16), px);
    assert.equal(png.readUInt32BE(20), px);
  }
  // The brand kit's files, kept verbatim: the small cut is the web app's own.
  assert.equal(read("widgets-brand/pill-dev-mascot-small.svg"), readPill("client/app/src/design/pill-dev-mascot-small.svg"));
});

test("every iOS widget image is small enough for WidgetKit to archive, and each mark is as tall as it is drawn", () => {
  // WidgetKit refuses to archive an image with too many pixels, counted at its own size (3x) and not its frame's.
  const svgs = files(`${IOS_WIDGETS}/Assets.xcassets`, (n) => n.endsWith(".svg"));
  assert.equal(svgs.length, 28);
  const size = (rel) => {
    const m = /viewBox="[-\d.]+ [-\d.]+ ([\d.]+) ([\d.]+)" width="([\d.]+)" height="([\d.]+)"/.exec(read(rel));
    assert.ok(m, `${rel}: no viewBox, width and height`);
    const [boxW, boxH, w, h] = m.slice(1).map(Number);
    return { boxW, boxH, w, h };
  };
  for (const rel of svgs) {
    const { boxW, boxH, w, h } = size(rel);
    const px = Math.ceil(w * 3) * Math.ceil(h * 3);
    assert.ok(px <= WIDGET_IMAGE_MAX_PX, `${rel}: ${px} px at 3x`);
    assert.ok(Math.abs(w / h - boxW / boxH) < 0.001, `${rel}: stretched`);
  }

  // A mark's own size is the tallest the views draw it, so it is never scaled up from fewer pixels. The marks alone: a
  // glyph is a 24 pt drawing whatever it is drawn at (`GlyphMic` at 22 to 30 pt).
  const swift = swiftFiles().map(read);
  const tallest = (view, label) => Math.max(...swift.flatMap((t) => drawnPoints(t, view, label)));
  const cornerMark = /cornerMark = CGSize\(width: [\d.]+, height: (\d+)\)/.exec(swiftCode(read(`${IOS_WIDGETS}/Shared/WidgetTheme.swift`)));
  assert.ok(cornerMark, "PillMetrics.cornerMark's height is a whole number");
  const corner = Number(cornerMark[1]);
  const buddy = tallest("FullBuddy", "height");
  const drawn = { buddy_small: corner, buddy_full: buddy, buddy_mono: Math.max(corner, buddy), capsule_mono: tallest("CapsuleMark", "size") };
  assert.deepEqual(Object.fromEntries(MARKS.map((m) => [m.name, m.points])), drawn);
  for (const m of MARKS) assert.equal(size(svgs.find((f) => f.endsWith(`/${m.name}.svg`))).h, drawn[m.name], m.name);
});

test("a mark's image is drawn only by its own view, at the height that view is given", () => {
  const sites = swiftFiles().flatMap((f) => markSites(read(f)).map((s) => `${f.slice(IOS_WIDGETS.length + 1)} ${s}`));
  assert.deepEqual(sites, [
    'Shared/WidgetViews.swift CornerMark: Image("BuddySmall"',
    'Shared/WidgetViews.swift CornerMark: Image("BuddyMono"',
    'Shared/WidgetViews.swift FullBuddy: Image("BuddyFull"',
    'Shared/WidgetViews.swift FullBuddy: Image("BuddyMono"',
    'Shared/WidgetViews.swift CapsuleMark: Image("CapsuleMono"',
    // The inline family's own bitmap, made at its size.
    'Shared/WidgetViews.swift InboxInline: Image("CapsuleMonoInline"',
  ]);
  const views = read(`${IOS_WIDGETS}/Shared/WidgetViews.swift`);
  for (const [name, frame] of [
    ["CornerMark", ".frame(width: PillMetrics.cornerMark.width, height: PillMetrics.cornerMark.height)"],
    ["FullBuddy", ".frame(width: height * 330 / 466, height: height)"],
    ["CapsuleMark", ".frame(width: size, height: size)"],
  ]) {
    const body = structBody(views, name);
    assert.ok(body.includes(frame), `${name} is ${frame}`);
    assert.equal(body.match(/\.(?:frame|scaleEffect)\(/g).length, 1, `${name} sets its size once`);
  }
});

test("the checks above read Swift strictly: a height they cannot read, or a mark drawn elsewhere, fails", () => {
  const points = (src) => drawnPoints(src, "FullBuddy", "height");
  assert.deepEqual(points("struct FullBuddy: View {}\nFullBuddy(height: 68, rendering: r)\nFullBuddy(height: 150)\n// FullBuddy(height: h)"), [68, 150]);
  for (const call of ["(height: 150 * grow, rendering: r)", "(height: 150.9, rendering: r)", "(height: 150 + 1)", "(height: h, rendering: r)", "(height: big ? 300 : 150)", ".init(height: 150)", "(rendering: r)"])
    assert.throws(() => points(`FullBuddy(height: 150)\nFullBuddy${call}`), /is no whole number/, call);

  const view = (body) => `struct Other: View {\n    var body: some View {\n        ${body}\n    }\n}`;
  assert.deepEqual(markSites(view('Image("BuddyFull").resizable().frame(height: 300)')), ['Other: Image("BuddyFull"']);
  assert.deepEqual(markSites(view('Image("CapsuleMono")')), ['Other: Image("CapsuleMono"']);
  assert.deepEqual(markSites(view('Image(uiImage: UIImage(named: "BuddyMono")!)')), ['Other: UIImage(named: "BuddyMono"']);
  assert.deepEqual(markSites(view("Image(.buddyFull)")), ["Other: Image(.buddyFull"]);
  for (const [body, use] of [
    ["Image(ImageResource.buddyFull)", "Image(ImageResource.buddyFull"],
    ["Image(uiImage: UIImage.buddyMono)", "Image(uiImage: UIImage.buddyMono"],
    ["let mark = UIImage.buddyFull", "UIImage.buddyFull"],
    ["Image(uiImage: UIImage(resource: .capsuleMonoInline))", "UIImage(resource: .capsuleMonoInline"],
    ["let mark: ImageResource = .buddySmall", ".buddySmall"],
    ['Image("Buddy\\(cut)")', 'Image("Buddy\\('],
    ['Image("Buddy\\(big ? "Full" : "Mono")", bundle: nil)', 'Image("Buddy\\('],
    ['Image(#"Capsule\\#(cut)"#)', '"Capsule\\#('],
  ])
    assert.deepEqual(markSites(view(body)), [`Other: ${use}`], body);
  assert.deepEqual(markSites(view("let mark = ImageResource\n            .buddyFull")), ["Other: ImageResource\n            .buddyFull"]);
  for (const body of ["// Image(ImageResource.buddyFull)", '/* Image("Buddy\\(cut)") */', 'Text("say .buddyFull")', 'Text("Buddy is \\(state)")', "buddyFullHeight(150)", "Image(ImageResource.glyphMic)"])
    assert.deepEqual(markSites(view(body)), [], body);
  assert.deepEqual(markSites(view('let name = "BuddyFull"')), ['Other: "BuddyFull"']);
  assert.deepEqual(markSites(view('Image("GlyphMic") // Image("BuddyFull")')), []);
});
