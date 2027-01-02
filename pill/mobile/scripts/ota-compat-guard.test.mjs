// The guard over the native bridge and the oldest app an update is offered to (`pill/scripts/check-mobile-ota-compat.mjs`):
// it passes on this checkout, and each way the apps, the web client and the two registries can come apart fails, naming
// what did. Each case changes a copy of the real files.

import { test } from "node:test";
import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { createHash } from "node:crypto";
import { cpSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join, resolve } from "node:path";
import { COMPAT, CONTRACT, SHELLS, androidBridge, check, compareVersions, iosBridge, shipsProblems, webBridge } from "../../scripts/check-mobile-ota-compat.mjs";
import { kotlinCode } from "./kotlin-source.mjs";

const ROOT = resolve(import.meta.dirname, "../../..");
const TOOL = join(ROOT, "pill/scripts/check-mobile-ota-compat.mjs");
const SWIFT = "pill/mobile/ios/PillNativePlugin/PillNativePlugin.swift";
const KOTLIN = "pill/mobile/android/app/src/main/java/dev/pill/app/PillNativePlugin.kt";
const NATIVE = "pill/client/app/src/platform/native.ts";
const CONFIG = "pill/mobile/capacitor.config.ts";
const PACKAGE = "pill/mobile/package.json";

/** The files the guard reads the bridge from, copied; each of `edits` (by path) then changed: text to text, or a whole file. */
function tree(t, edits = {}) {
  const root = mkdtempSync(join(tmpdir(), "pill-ota-compat-"));
  t.after(() => rmSync(root, { recursive: true, force: true }));
  for (const path of [COMPAT, CONTRACT, SHELLS, SWIFT, KOTLIN, NATIVE, "pill/client/app/src/files/relayStream.ts", CONFIG, PACKAGE]) {
    mkdirSync(dirname(join(root, path)), { recursive: true });
    cpSync(join(ROOT, path), join(root, path));
  }
  for (const [path, edit] of Object.entries(edits)) {
    mkdirSync(dirname(join(root, path)), { recursive: true });
    const was = typeof edit === "function" ? readFileSync(join(root, path), "utf8") : null;
    const now = typeof edit === "function" ? edit(was) : edit;
    assert.notEqual(now, was, `${path}: the edit changed nothing`);
    writeFileSync(join(root, path), now);
  }
  return root;
}
const problems = (t, edits) => check(tree(t, edits)).problems;
/** An edit of a JSON file, by a function that changes it in place. */
const json = (change) => (text) => {
  const v = JSON.parse(text);
  change(v);
  return JSON.stringify(v);
};
const one = (from, to) => (text) => {
  assert.equal(text.split(from).length, 2, `${from} is there once`);
  return text.replace(from, () => to);
};
/** The method `name`, added to an app's plugin. */
const inSwift = (name) => (s) => one("    ]\n", `        CAPPluginMethod(name: "${name}", returnType: CAPPluginReturnPromise),\n    ]\n`)(s).replace("    @objc func vaultGet(", `    @objc func ${name}(_ call: CAPPluginCall) { call.resolve([:]) }\n\n    @objc func vaultGet(`);
const inKotlin = (name) => one("    @PluginMethod\n    fun vaultGet(", `    @PluginMethod\n    fun ${name}(call: PluginCall) = call.resolve()\n\n    @PluginMethod\n    fun vaultGet(`);
const inWeb = (code) => one("    async otaConfirmBoot() {", `    ${code}\n    async otaConfirmBoot() {`);

test("this checkout passes, by hand and as the release scripts ask it", () => {
  assert.deepEqual(check(ROOT).problems, []);
  const said = spawnSync(process.execPath, [TOOL], { encoding: "utf8" });
  assert.deepEqual([said.status, said.stderr], [0, ""]);
  assert.match(said.stdout, /^mobile OTA: \d+ native methods and \d+ events /);
  const floor = spawnSync(process.execPath, [TOOL, "--print-min-native-version"], { encoding: "utf8" });
  assert.deepEqual([floor.status, floor.stdout], [0, `${JSON.parse(readFileSync(join(ROOT, COMPAT), "utf8")).min_native_version}\n`]);
  const now = JSON.parse(readFileSync(join(ROOT, COMPAT), "utf8")).current_native_version;
  const ships = spawnSync(process.execPath, [TOOL, "--ships", now], { encoding: "utf8" });
  // A version begun is written down before it ships, and none ships before.
  if (Object.hasOwn(JSON.parse(readFileSync(join(ROOT, SHELLS), "utf8")).shells, now)) {
    assert.deepEqual([ships.status, ships.stderr], [0, ""]);
    assert.ok(ships.stdout.startsWith(`mobile app ${now}: `));
  } else {
    assert.deepEqual([ships.status, ships.stdout], [1, ""]);
    assert.equal(ships.stderr.trim().split("\n").length, 1, ships.stderr);
    assert.ok(ships.stderr.includes(`native-shells.json: no ${now}, the app being built: add its bridge`), ships.stderr);
  }
  for (const args of [["--rot"], ["--ships"], ["--ships", ""], ["--ships", now, "--print-min-native-version"]]) assert.equal(spawnSync(process.execPath, [TOOL, ...args]).status, 2, args.join(" "));
});

test("the copy the cases below change passes unchanged", (t) => {
  assert.deepEqual(problems(t), []);
});

test("a problem fails the command, and no version is printed", (t) => {
  const root = tree(t, { [SWIFT]: inSwift("newThing") });
  for (const args of [[], ["--print-min-native-version"]]) {
    const r = spawnSync(process.execPath, [TOOL, "--root", root, ...args], { encoding: "utf8" });
    assert.deepEqual([r.status, r.stdout], [1, ""]);
    assert.match(r.stderr, /no method newThing, which .*PillNativePlugin\.swift has/);
  }
});

test("a method or an event in one app and not in the contract fails, and one in the contract and not in the app", (t) => {
  const gone = (text) => text.replace(/^.*CAPPluginMethod\(name: "shareOut".*\n/m, "").replace("@objc func shareOut(", "func shareOut(");
  for (const [edits, why] of [
    [{ [SWIFT]: inSwift("newThing") }, /bridge-contract\.json: no method newThing, which .*\.swift has/],
    [{ [KOTLIN]: inKotlin("newThing") }, /bridge-contract\.json: no method newThing, which .*\.kt has/],
    [{ [SWIFT]: gone }, /\.swift: no method shareOut, which .* says ios has/],
    [{ [KOTLIN]: one("    @PluginMethod\n    fun shareOut(", "    fun shareOut(") }, /\.kt: no method shareOut, which .* says android has/],
    [{ [KOTLIN]: one("    @PluginMethod\n    fun shareOut(", "    @PluginMethod\n    fun shareOff(") }, /no method shareOut[\s\S]*no method shareOff/],
    [{ [SWIFT]: one('notifyListeners("resume"', 'notifyListeners("resumed"') }, /no event resume,[\s\S]*no event resumed,/],
    [{ [KOTLIN]: one('notifyListeners("pushToken"', 'notifyListeners("pushTokens"') }, /no event pushToken,[\s\S]*no event pushTokens,/],
    // One app has it and the contract says only the other does.
    [{ [SWIFT]: inSwift("hubBridgeInfo") }, /methods\.hubBridgeInfo leaves out ios, which has it/],
    [{ [CONTRACT]: json((c) => (c.methods.hubBridgeInfo.platforms = ["ios", "android"])) }, /\.swift: no method hubBridgeInfo/],
    [{ [CONTRACT]: json((c) => (c.events.resume.platforms = ["ios"])) }, /events\.resume leaves out android/],
    [{ [CONTRACT]: json((c) => delete c.methods.vaultGet) }, /no method vaultGet, which .*\.swift has[\s\S]*no method vaultGet, which .*\.kt has[\s\S]*native\.ts: calls vaultGet, a native method/],
  ]) assert.match(problems(t, edits).join("\n"), why);
});

test("Swift's list and its functions are held to each other, and comments and strings are no code", (t) => {
  assert.match(problems(t, { [SWIFT]: one('        CAPPluginMethod(name: "shareOut", returnType: CAPPluginReturnPromise),\n', "") }).join("\n"), /`@objc func shareOut\(_: CAPPluginCall\)` is not in pluginMethods/);
  assert.match(problems(t, { [SWIFT]: one("@objc func shareOut(", "func shareOut(") }).join("\n"), /pluginMethods lists shareOut, which has no/);
  assert.match(problems(t, { [SWIFT]: one('        CAPPluginMethod(name: "shareOut", ', '        // CAPPluginMethod(name: "shareOut", ') }).join("\n"), /no method shareOut|not in pluginMethods/);
  assert.deepEqual(problems(t, {
    [SWIFT]: (s) => `${s}\n// CAPPluginMethod(name: "old", returnType: CAPPluginReturnPromise) notifyListeners("old")\n/* @objc func old(_ call: CAPPluginCall) {} */\n`,
    [KOTLIN]: (s) => `${s}\n// @PluginMethod fun old(call: PluginCall) = notifyListeners("old")\n`,
  }), []);
});

test("what cannot be read is a problem, never passed over", (t) => {
  for (const [edits, why] of [
    [{ [SWIFT]: one('notifyListeners("resume"', "notifyListeners(resumeName") }, /notifyListeners sends an event whose name is not a plain string/],
    [{ [KOTLIN]: one('notifyListeners("resume"', "notifyListeners(RESUME") }, /\.kt: notifyListeners sends an event whose name is not/],
    [{ [SWIFT]: one('CAPPluginMethod(name: "shareOut"', "CAPPluginMethod(name: shareName") }, /a CAPPluginMethod whose name is not a plain string/],
    [{ "pill/mobile/ios/App/App/Other.swift": 'class Other: CAPPlugin, CAPBridgedPlugin {}\n' }, /Other\.swift: another Capacitor plugin/],
    [{ "pill/mobile/android/app/src/play/java/dev/pill/app/Other.kt": '@CapacitorPlugin(name = "Other")\nclass Other : Plugin()\n' }, /Other\.kt: another Capacitor plugin/],
    // An event sent from beside the plugin is one of the bridge's too.
    [{ "pill/mobile/ios/App/App/Extra.swift": 'extension PillNativePlugin { func tell() { notifyListeners("extra", data: [:]) } }\n' }, /no event extra,/],
    [{ [NATIVE]: inWeb("async odd(name: string) { await call(name); },") }, /native\.ts: calls a method by `name`, which is worked out/],
    [{ [NATIVE]: inWeb("async odd() { await call(`a${kind}`); },") }, /native\.ts: calls a method by a name that is not a plain string/],
    [{ [NATIVE]: inWeb("odd: () => handOn(call),") }, /native\.ts: calls a method through `call`, which is handed on/],
    [{ [NATIVE]: one("  let widgetsCleared = false;", "  let widgetsCleared = false;\n  const { vaultGet } = plugin!;") }, /takes the plugin `plugin` apart/],
    [{ [NATIVE]: "export {};\n" }, /this check no longer reads it/],
  ]) assert.match(problems(t, edits).join("\n"), why);
});

test("every way the web app reaches the plugin is read", () => {
  const uses = (code) => {
    const { methods, events, problems: wrong } = webBridge("x.ts", code);
    return [[...methods].sort(), [...events].sort(), wrong];
  };
  assert.deepEqual(uses('const p = cap.registerPlugin?.("PillNative") as { a(): void };\nawait p.a(); p?.b?.(); p["c"](); p?.["d"]();'), [["a", "b", "c", "d"], [], []]);
  assert.deepEqual(uses('window.Capacitor.registerPlugin("PillNative")!.a(); cap.Plugins?.PillNative?.b(); pillNativeOf(cap)?.c();'), [["a", "b", "c"], [], []]);
  assert.deepEqual(uses('const p = pillNativeOf(cap); const q = p; q.a(); p.addListener("e", () => {});'), [["a"], ["e"], []]);
  assert.deepEqual(uses('(cap.registerPlugin("PillNative") as { a(): void }).a();'), [["a"], [], []]);
  // Asked whether it is there, or given to a function here that takes it.
  assert.deepEqual(uses('const p = pillNativeOf(cap); if (!p) return; if (p === null || typeof p.a !== "function") x(); p && p.b(); const y = p ? 1 : 2;'), [["a", "b"], [], []]);
  assert.deepEqual(uses('function l(plugin: PillNativePlugin | null, e: string) { plugin!.addListener(e); }\nfunction g(plugin: PillNativePlugin) { l(plugin, "ev"); }'), [[], ["ev"], []]);
  assert.deepEqual(uses('import { createNativeBridge, pillNativeOf } from "./native";\nexport const b = () => createNativeBridge("ios", pillNativeOf(cap));'), [[], [], []]);
  assert.deepEqual(uses('function f(plugin: PillNativePlugin | null) { const ask = (m: string) => plugin?.[m]?.({}); ask("a"); const both = ["b", "c"] as const; both.map((m) => plugin?.[m]); }'), [["a", "b", "c"], [], []]);
  // A name used for something else elsewhere is not the plugin.
  assert.deepEqual(uses('function f() { const p = pillNativeOf(cap); p.a(); }\nfunction g(p: Project) { return p.title; }'), [["a"], [], []]);
  assert.deepEqual(uses("// PillNative.a() is only spoken of here"), [[], [], []]);
  // A name in a list or another function is not this one's.
  assert.deepEqual(uses('function other(m: string) {} other("z"); function f(plugin: PillNativePlugin) { const ask = async (m: string, n: Record<string, unknown> = {}): Promise<{ x: 1 } | null> => { return plugin[m](n); }; ask("a"); }'), [["a"], [], []]);
  assert.match(uses('function other(m: string) {} other("z"); function f(plugin: PillNativePlugin) { return { ask(m: string) { return plugin[m](); } }; }')[2].join(), /by `m`, which is worked out/);
  assert.match(uses("give(pillNativeOf(cap));")[2].join(), /hands the plugin to `give`/);
  assert.match(uses('const o = cap.registerPlugin("Other");')[2].join(), /registers the native plugin Other/);
  assert.match(uses('const o = cap.Plugins["PillNative"]; o.a();')[2].join(), /other than by registerPlugin/);
  assert.match(uses("const o = cap.registerPlugin(PILL + NATIVE);")[2].join(), /not a plain string/);
});

test("the plugin is the `this` of its own methods alone", (t) => {
  const f = (body) => `function f(plugin: PillNativePlugin | null, m: string) { ${body} }\nf(x, "a");`;
  const uses = (code) => {
    const { methods, problems: wrong } = webBridge("x.ts", code);
    return [[...methods].sort(), wrong];
  };
  for (const code of [
    f("plugin![m].call(plugin, {});"), f("plugin?.[m]?.call(plugin, {});"), f("plugin!.a.call(plugin);"), f("(plugin!.a as () => void).call(plugin);"), f("return ((plugin?.[m])!).call(plugin);"),
    f("const fn = plugin?.[m]; if (typeof fn !== 'function') return null; return (fn as (a: Record<string, unknown>) => unknown).call(plugin, {});"),
    f("const fn = plugin?.a;\n  if (!fn) return;\n  fn.call(plugin)"), f("const fn = plugin!.a as () => void; fn!.call(plugin);"), f("const fn = plugin!.a; const go = fn; go.call(plugin);"),
    // One name, called as often as it likes, whatever is asked of it between.
    f("const fn = plugin!.a; fn.call(plugin); fn.call(plugin, {});"), f("const fn = plugin?.a; fn?.call(plugin); if (fn) { (fn as () => void).call(plugin); } return typeof fn;"),
    f("const fn = plugin!.a; const go = fn; go.call(plugin); fn!.call(plugin);"), f("const fn = plugin!.a; if (m) { fn.call(plugin); } else { fn.call(plugin, {}); }"),
  ]) assert.deepEqual(uses(code), [["a"], []], code);
  for (const code of [
    "helper.call(plugin);", "helper?.call(plugin);", "o.helper.call(plugin, {});", "o[m].call(plugin);", "this.helper.call(plugin);", "helper().call(plugin);", "(helper as any).call(plugin);", "(x ? plugin!.a : helper).call(plugin);", "(plugin!.a, helper).call(plugin);",
    "(function (this: any) { this.newThing(); }).call(plugin);", "(() => {}).call(plugin);", "Function.prototype.call.call(plugin);", "plugin!.a.bind.call(plugin);", "plugin!.a().call(plugin);", "plugin!.call(plugin);", "helper['call'](plugin);",
    // A name that was given something else, or may have been.
    "const fn = helper; fn.call(plugin);", "let fn = plugin!.a; fn = helper; fn.call(plugin);", "let fn = plugin!.a; fn.call(plugin);", "const fn = plugin!.a ?? helper; fn.call(plugin);", "const fn = plugin ? helper : plugin; fn.call(plugin);",
    "const fn = plugin!.a; run((fn) => { fn.call(plugin); });", "const fn = plugin!.a; run((fn: any, y: number) => fn.call(plugin));", "const fn = plugin!.a; { const fn = helper; fn.call(plugin); }", "const fn = plugin!.a; { const { fn } = o; fn.call(plugin); }", "const fn = plugin!.a; try { x(); } catch (fn) { fn.call(plugin); }",
    // One of two, by what is so as it runs: the first looks like all of it.
    "const fn = plugin?.a ? wrapA : fallback; fn.call(plugin);", "const fn = (plugin!.a as any) ? evil : other; fn.call(plugin);", "const fn = plugin!.a\n  ? wrapA\n  : fallback;\n  fn.call(plugin);", "const fn = plugin!.a as any ? evil : other; fn.call(plugin);",
    // Named again further down: a function and a `var` are there from the start of what they are in.
    "const fn = plugin!.a; { fn.call(plugin); function fn(this: any) { this.newThing(); } }", "const fn = plugin!.a; run(() => { fn.call(plugin); var fn = helper; });", "const fn = plugin!.a; run(() => { fn.call(plugin); var fn; });",
    "const fn = plugin!.a; run(() => { fn.call(plugin); async function* fn() {} });", "const fn = plugin!.a; { fn.call(plugin); class fn {} }", "const fn = plugin!.a; { fn.call(plugin); const { a: fn } = o; }", "const fn = plugin!.a; fn.call(plugin); { fn.call(plugin); function fn() {} }",
    // A parameter that may be left out, a default, and an arrow's one name.
    "const fn = plugin!.a; run((fn?: any) => fn.call(plugin));", "const fn = plugin!.a; run((x: any, fn?) => fn.call(plugin));", "const fn = plugin!.a; run((fn = helper) => fn.call(plugin));", "const fn = plugin!.a; const go = fn => fn.call(plugin);", "const fn = plugin!.a; run(({ fn }: any) => fn.call(plugin));", "const fn = plugin!.a; for (const fn of list) fn.call(plugin);",
    // Of a loop's own, and over with it.
    "for (const fn = plugin!.a; ; ) { break; } fn.call(plugin);",
    "fn.call(plugin); const fn = plugin!.a;", "{ const fn = plugin!.a; } fn.call(plugin);",
  ]) assert.match(uses(f(code))[1].join("\n"), /x\.ts: hands the plugin `plugin` to `call`|x\.ts: hands the plugin `plugin` to a function/, code);
  // And in the bridge itself.
  assert.match(problems(t, { [NATIVE]: one("  let widgetsCleared = false;", "  let widgetsCleared = false;\n  helper.call(plugin);") }).join("\n"), /native\.ts: hands the plugin `plugin` to `call`/);
});

const CURRENT = JSON.parse(readFileSync(join(ROOT, COMPAT), "utf8")).current_native_version;
const CURRENT_RE = CURRENT.replaceAll(".", "\\.");
const NEXT = "9.0.0";
const NEXT2 = "9.1.0";

/** A method both apps have from `NEXT`, and the web app calls. */
const newer = (safe, more = {}) => ({
  [SWIFT]: inSwift("newThing"),
  [KOTLIN]: inKotlin("newThing"),
  [NATIVE]: inWeb('async newThing() { return (await call("newThing")) !== null; },'),
  [CONTRACT]: json((c) => (c.methods.newThing = { platforms: ["ios", "android"], introduced_in: NEXT, fallback_safe: safe, required_args: [] })),
  [COMPAT]: json((c) => (c.current_native_version = NEXT)),
  ...more,
});

test("a method newer than the oldest app needs a fallback, or the oldest app raised", (t) => {
  const found = problems(t, newer(false));
  assert.equal(found.length, 1, found.join("\n"));
  assert.match(found[0], /native\.ts: calls newThing, which apps before 9\.0\.0 lack, and updates are offered from 1\.0\.0\. Either .*fallback_safe: true.* or raise min_native_version .* to 9\.0\.0/);
  assert.deepEqual(problems(t, newer(true)), []);
  const raised = json((c) => (c.min_native_version = c.current_native_version = NEXT));
  assert.deepEqual(problems(t, newer(false, { [COMPAT]: raised })), []);
  // Not called: nothing in the web app needs it.
  const { [NATIVE]: _, ...unused } = newer(false);
  assert.deepEqual(problems(t, unused), []);
  // An event is held to the same.
  const event = json((c) => Object.assign(c.events.resume, { introduced_in: NEXT, fallback_safe: false }));
  // One app's version of it alone, where they differ.
  const one_ = newer(false, { [CONTRACT]: json((c) => (c.methods.newThing = { platforms: ["ios", "android"], introduced_in: { ios: NEXT, android: NEXT2 }, fallback_safe: false, required_args: [] })) });
  assert.match(problems(t, { ...one_, [COMPAT]: json((c) => Object.assign(c, { min_native_version: NEXT, current_native_version: NEXT2 })) }).join("\n"), /calls newThing, which android apps before 9\.1\.0 lack, and updates are offered from 9\.0\.0\..* to 9\.1\.0/);
  assert.match(problems(t, { [CONTRACT]: event, [COMPAT]: json((c) => (c.current_native_version = NEXT)) }).join("\n"), /listens for resume, which apps before 9\.0\.0 lack/);
});

test("a method one app alone has needs a fallback for the other", (t) => {
  assert.match(problems(t, { [CONTRACT]: json((c) => (c.methods.hubBridgeInfo.fallback_safe = false)) }).join("\n"), /calls hubBridgeInfo, which only android has/);
});

test("a wrong registry stops it before the bridge is read", (t) => {
  for (const [change, why] of [
    [(c) => (c.schema_version = 2), /schema_version is 2, not 1/],
    [(c) => (c.min_native_version = "1.0"), /min_native_version is "1\.0", not a version/],
    [(c) => (c.min_native_version = "1.0.2-redpill.1"), /min_native_version is "1\.0\.2-redpill\.1"/],
    [(c) => (c.min_native_version = "01.0.2"), /min_native_version is "01\.0\.2"/],
    [(c) => delete c.current_native_version, /current_native_version is undefined/],
    [(c) => (c.min_native_version = "0.9.9"), /min_native_version 0\.9\.9 is below 1\.0\.0, the oldest app .*native-shells\.json lists/],
    [(c) => (c.min_native_version = "9.9.9"), new RegExp(`current_native_version ${CURRENT_RE} is below min_native_version 9\\.9\\.9`)],
    [(c) => (c.min_version = "1.0.2"), /unknown field `min_version`/],
  ]) assert.match(problems(t, { [COMPAT]: json(change) }).join("\n"), why);
  for (const [change, why] of [
    [(c) => (c.schema_version = 0), /bridge-contract\.json: schema_version is 0/],
    [(c) => (c.plugin = "Other"), /plugin is "Other"/],
    [(c) => (c.methods = {}), /methods lists none/],
    [(c) => (c.methods.vaultGet.platforms = ["ios", "web"]), /methods\.vaultGet: platforms is/],
    [(c) => (c.methods.vaultGet.platforms = []), /methods\.vaultGet: platforms is/],
    [(c) => (c.methods.vaultGet.introduced_in = NEXT), new RegExp(`introduced_in 9\\.0\\.0 is above current_native_version ${CURRENT_RE}: raise`)],
    [(c) => (c.methods.vaultGet.introduced_in = "soon"), /introduced_in is "soon"/],
    [(c) => (c.methods.vaultGet.introduced_in = { ios: "1.0.0" }), /introduced_in names ios, and platforms is \["ios","android"\]/],
    [(c) => (c.methods.hubBridgeInfo.introduced_in = { ios: "1.0.0", android: "1.0.0" }), /introduced_in names ios, android, and platforms is \["android"\]/],
    [(c) => (c.methods.vaultGet.introduced_in = { ios: "1.0.0", android: NEXT }), new RegExp(`introduced_in 9\\.0\\.0 is above current_native_version ${CURRENT_RE}`)],
    [(c) => (c.methods.vaultGet.introduced_in = { ios: "1.0.0", android: null }), /introduced_in is null, not a version/],
    [(c) => delete c.methods.vaultGet.fallback_safe, /methods\.vaultGet: fallback_safe is neither/],
    [(c) => (c.methods.vaultGet.fallback_safe = "yes"), /methods\.vaultGet: fallback_safe is neither/],
    [(c) => (c.methods.vaultGet.fallbackSafe = true), /unknown field `fallbackSafe`/],
    [(c) => delete c.methods.vaultGet.required_args, /required_args is not a list/],
    [(c) => delete c.events.resume.fallback_safe, /events\.resume: fallback_safe is neither/],
  ]) assert.match(problems(t, { [CONTRACT]: json(change) }).join("\n"), why);
  for (const [change, why] of [
    [(c) => (c.schema_version = 2), /native-shells\.json: schema_version is 2/],
    [(c) => (c.shells = {}), /shells lists none/],
    [(c) => (c.shells["1.0"] = c.shells["1.0.0"]), /1\.0 is not a version/],
    [(c) => (c.shells[NEXT] = c.shells["1.0.2"]), new RegExp(`9\\.0\\.0 is above current_native_version ${CURRENT_RE}`)],
    [(c) => (c.shells["1.0.2"].commit = "cb947829"), /1\.0\.2: commit is not a whole commit/],
    [(c) => delete c.shells["1.0.2"].ios, /1\.0\.2\.ios\.methods is not a list[\s\S]*1\.0\.2\.ios\.events is not a list/],
    [(c) => (c.shells["1.0.2"].android.events = []), /1\.0\.2\.android\.events is not a list/],
    [(c) => c.shells["1.0.2"].ios.methods.push("vaultGet"), /1\.0\.2\.ios\.methods is not a list/],
    [(c) => (c.shells["1.0.2"].web = {}), /unknown field `web`/],
  ]) assert.match(problems(t, { [SHELLS]: json(change) }).join("\n"), why);
  assert.match(problems(t, { [COMPAT]: "{" }).join("\n"), /ota-compat\.json: not JSON/);
  const root = tree(t);
  rmSync(join(root, CONTRACT));
  assert.match(check(root).problems.join("\n"), /bridge-contract\.json: not there/);
  const other = tree(t);
  rmSync(join(other, SHELLS));
  assert.match(check(other).problems.join("\n"), /native-shells\.json: not there/);
});

test("nothing new is said to be in an app that is out", (t) => {
  const entry = (more) => ({ platforms: ["ios", "android"], introduced_in: NEXT, fallback_safe: false, required_args: [], ...more });
  const added = (more) => newer(false, { [CONTRACT]: json((c) => (c.methods.newThing = entry(more))) });
  // In both apps, in the contract and called: only the version is made up, and every check of the bridge passes on it.
  for (const since of ["1.0.0", "1.0.1", "1.0.2", "1.0.3", "1.0.4", "1.0.5", "1.0.6", "1.0.7"]) {
    for (const [COMPAT_, edit] of [[COMPAT, json((c) => (c.current_native_version = NEXT))], [COMPAT, null]]) {
      const edits = added({ introduced_in: since });
      if (edit) edits[COMPAT_] = edit;
      else delete edits[COMPAT_];
      const found = problems(t, edits).join("\n");
      for (const platform of ["ios", "android"]) assert.match(found, new RegExp(`methods\\.newThing says introduced_in ${since.replaceAll(".", "\\.")} on ${platform}, but the ${platform} app 1\\.0\\.[0234567] went out without it .*it is new in a version above 1\\.0\\.7`));
    }
  }
  assert.match(problems(t, { [SWIFT]: (s) => s.replace("    @objc func vaultGet(", '    func tell() { notifyListeners("newEvent", data: [:]) }\n\n    @objc func vaultGet('), [CONTRACT]: json((c) => (c.events.newEvent = { platforms: ["ios"], introduced_in: "1.0.0", fallback_safe: true })) }).join("\n"), /events\.newEvent says introduced_in 1\.0\.0 on ios/);

  // A method one app has had from the start, and the other gets now.
  const both = (introduced_in) => ({
    [SWIFT]: inSwift("hubBridgeInfo"),
    [CONTRACT]: json((c) => Object.assign(c.methods.hubBridgeInfo, { platforms: ["ios", "android"], introduced_in })),
    [COMPAT]: json((c) => (c.current_native_version = NEXT)),
  });
  assert.match(problems(t, both("1.0.0")).join("\n"), /methods\.hubBridgeInfo says introduced_in 1\.0\.0 on ios, but the ios app 1\.0\.0 went out without it/);
  assert.doesNotMatch(problems(t, both("1.0.0")).join("\n"), /on android/);
  assert.deepEqual(problems(t, both({ ios: NEXT, android: "1.0.0" })), []);
  assert.deepEqual(problems(t, both(NEXT)), [], "later than it was is no danger");
});

test("an app ships only at the current version, its bridge written down as it is built", (t) => {
  const [now, next] = [JSON.parse(readFileSync(join(ROOT, COMPAT), "utf8")).current_native_version, "8.0.0"];
  // The bridge the contract gives each app: an entry as it is to be written, whether this checkout's version has one yet or not.
  const built = () => {
    const contract = JSON.parse(readFileSync(join(ROOT, CONTRACT), "utf8"));
    const names = (kind, platform) => Object.keys(contract[kind]).filter((n) => contract[kind][n].platforms.includes(platform));
    return { commit: "ab".repeat(20), ...Object.fromEntries(["ios", "android"].map((p) => [p, { methods: names("methods", p), events: names("events", p) }])) };
  };
  const ships = (version, edits = {}) => {
    const root = tree(t, edits);
    const shells = JSON.parse(readFileSync(join(root, SHELLS), "utf8"));
    if (!edits[SHELLS]) writeFileSync(join(root, SHELLS), JSON.stringify({ ...shells, shells: { ...shells.shells, [now]: shells.shells[now] ?? built() } }));
    return check(root, { ships: version }).problems;
  };
  assert.deepEqual(ships(now), []);
  for (const v of ["1.0", next, "0.9.9", `${now}-rc.1`, "constructor"]) assert.ok(ships(v).join("\n").includes(`ota-compat.json: current_native_version is ${now}, and the app being built is `), v);
  // The next one, begun with a method both apps have, and written down as `entry` says.
  const begun = (entry) => ({
    [SWIFT]: inSwift("newThing"),
    [KOTLIN]: inKotlin("newThing"),
    [CONTRACT]: json((c) => (c.methods.newThing = { platforms: ["ios", "android"], introduced_in: next, fallback_safe: true, required_args: [] })),
    [COMPAT]: json((c) => (c.current_native_version = next)),
    ...(entry && { [SHELLS]: json((c) => entry((c.shells[next] = built()))) }),
  });
  const withNew = (s) => [s.ios, s.android].forEach((p) => p.methods.push("newThing"));
  assert.deepEqual(ships(next, begun(withNew)), []);
  assert.match(ships(next, begun(null)).join("\n"), /native-shells\.json: no 8\.0\.0, the app being built: add its bridge/);
  assert.ok(ships(now, begun(withNew)).join("\n").includes(`current_native_version is ${next}, and the app being built is ${now}`));
  // What the last one had, copied, without what is new; and more than the app has.
  assert.match(ships(next, begun(() => {}))[0], /^pill\/mobile\/native-shells\.json: 8\.0\.0\.ios\.methods lacks newThing, which the app being built has/);
  assert.match(ships(next, begun(() => {})).join("\n"), /newThing says introduced_in 8\.0\.0 on ios, but the ios app 8\.0\.0 went out without it/);
  assert.match(ships(next, begun((s) => (withNew(s), s.android.events.push("old")))).join("\n"), /8\.0\.0\.android\.events has old, which the app being built does not/);
  assert.match(ships(next, begun((s) => (withNew(s), s.ios.methods.push("hubBridgeInfo")))).join("\n"), /8\.0\.0\.ios\.methods has hubBridgeInfo/);
  // One the contract says is newer than the entry that lacks it is no app of this version.
  assert.match(shipsProblems("1.0.2", { shells: { "1.0.2": { ios: { methods: ["a"], events: ["e"] }, android: { methods: ["a"], events: ["e"] } } } }, { methods: { a: { platforms: ["ios", "android"] }, b: { platforms: ["android"] } }, events: { e: { platforms: ["ios", "android"] } } }, { current_native_version: "1.0.2" }).join("\n"), /^pill\/mobile\/native-shells\.json: 1\.0\.2\.android\.methods lacks b, which the app being built has \(pill\/mobile\/bridge-contract\.json\)$/);
  // The apps themselves are read too, and a wrong registry stops it.
  assert.match(ships(now, { [SWIFT]: inSwift("newThing") }).join("\n"), /no method newThing, which .*\.swift has/);
  assert.match(ships(now, { [KOTLIN]: inKotlin("newThing") }).join("\n"), /no method newThing, which .*\.kt has/);
  assert.match(ships(now, { [SHELLS]: json((c) => (c.shells = {})) }).join("\n"), /shells lists none/);
  // So is the shell around them: where it loads the web client from, and what else is built in.
  assert.match(ships(now, { [CONFIG]: one('hostname: "localhost"', 'hostname: "localhost",\n    url: "https://example.com"') }).join("\n"), /server\.url loads the web client from elsewhere/);
  assert.match(ships(now, { [PACKAGE]: json((p) => (p.dependencies["@capacitor/camera"] = "9.0.0")) }).join("\n"), /@capacitor\/camera is a native dependency/);
  // By hand: 1, and nothing said to be good.
  const r = spawnSync(process.execPath, [TOOL, "--root", tree(t, begun(null)), "--ships", next], { encoding: "utf8" });
  assert.deepEqual([r.status, r.stdout], [1, ""]);
});

test("the apps that are out are kept as they were built", () => {
  // Never edited: an app on a phone does not change. A new version is a line more here.
  const kept = { "1.0.0": "9f559fc9643732cc", "1.0.2": "f456ab6f2f94d6c2", "1.0.3": "24e5362d2259cbff", "1.0.4": "d620759ac09e1d6d", "1.0.5": "9cfb831e1f39cf1c", "1.0.6": "7fce88c6d4a7c875", "1.0.7": "f1993a717fee6c21" };
  const { shells } = JSON.parse(readFileSync(join(ROOT, SHELLS), "utf8"));
  assert.deepEqual(Object.fromEntries(Object.entries(shells).map(([v, s]) => [v, createHash("sha256").update(JSON.stringify(s)).digest("hex").slice(0, 16)])), kept);
  // Read again from the commit it names, where this checkout has it.
  const git = (...args) => spawnSync("git", ["-C", ROOT, ...args], { encoding: "utf8", maxBuffer: 1 << 28 });
  for (const [version, shell] of Object.entries(shells)) {
    if (git("cat-file", "-e", `${shell.commit}^{commit}`).status !== 0) continue;
    const names = git("ls-tree", "-r", "--name-only", shell.commit, "pill/mobile/ios", "pill/mobile/android/app/src").stdout.split("\n");
    const sources = (first, re, not) => [first, ...names.filter((n) => re.test(n) && !not.test(n) && n !== first)].map((n) => [n, git("show", `${shell.commit}:${n}`).stdout]);
    const built = { ios: iosBridge(sources(SWIFT, /\.swift$/, /\/Tests\//)), android: androidBridge(sources(KOTLIN, /\.(?:kt|java)$/, /\/src\/(?:test|androidTest)/)) };
    for (const [platform, b] of Object.entries(built)) {
      for (const kind of ["methods", "events"]) assert.deepEqual([...b[kind]].sort(), [...shell[platform][kind]].sort(), `${version} ${platform} ${kind}`);
    }
  }
});

test("Kotlin is read as Kotlin", (t) => {
  const code = (s) => kotlinCode(s).replace(/ +/g, " ");
  for (const [src, want] of [
    [`val q = '"'; f("x")`, `val q = ' '; f(" ")`],
    [`val q = '\\''; f("x")`, `val q = ' '; f(" ")`],
    [`val q = '\\\\'; f("x")`, `val q = ' '; f(" ")`],
    [`val q = '\\u0022'; f("x")`, `val q = ' '; f(" ")`],
    // A raw string's backslash is text, and quotes may come before its last three.
    [`val r = """C:\\"""; f("x")`, `val r = """ """; f(" ")`],
    [`val r = """a""""; f("x")`, `val r = """ """; f(" ")`],
    ['val s = "a${if (b) "}" else g("y")}c"; f("x")', 'val s = " ${if (b) " " else g(" ")} "; f(" ")'],
    ['val s = "\\${"; f("x")', 'val s = " "; f(" ")'],
    ['/* a /* b */ f("x") */ g()', " g()"],
    ["fun `it's \"a\"`() = f(\"x\")", "fun `it's \"a\"`() = f(\" \")"],
    ["// it's\nf()", " \nf()"],
  ]) {
    assert.equal(code(src), want, src);
    assert.equal(kotlinCode(src).length, src.length);
  }
  // An event sent after a quote in a character literal, which Swift's rules would read as text.
  for (const quote of [`'"'`, `'\\"'`, `"""\\"""`]) {
    assert.match(problems(t, { [KOTLIN]: (s) => `${s}\nfun x() { val q = ${quote}; notifyListeners("hiddenEvent", JSObject()) }\n` }).join("\n"), /no event hiddenEvent, which .*\.kt has/, quote);
  }
  assert.match(problems(t, { [KOTLIN]: (s) => `${s}\nval send = plugin::notifyListeners\n` }).join("\n"), /\.kt: hands notifyListeners on/);
});

test("no way round the reader of the web app: each is read, or is a problem", (t) => {
  const p = "const p = pillNativeOf(cap);\n";
  const caught = (code) => {
    const { methods, events, problems: wrong } = webBridge("x.ts", code);
    return methods.has("newThing") || events.has("newEvent") || wrong.length > 0;
  };
  for (const code of [
    // Taken apart.
    `${p}const { newThing } = p\nnewThing();`, `${p}({ newThing } = p);`, `${p}let newThing;\n({ newThing } = p)`, `${p}const { newThing }: any = p;`, `${p}const { newThing } = p as any;`, `${p}const { newThing } = p ?? {};`, `${p}const { newThing } = (p);`,
    "function f({ newThing }: PillNativePlugin) { newThing(); }", "function f({ plugin }: { plugin: PillNativePlugin }) { plugin.newThing(); }",
    // Under another name.
    `${p}const q = p\nq.newThing()`, `${p}const q = p as any\nq.newThing()`, `${p}const q = p as any; q.newThing();`, `${p}const q = p ?? null; q.newThing();`, `${p}const q = p || null\nq?.newThing()`, `${p}const q: any = p\nq.newThing()`, `${p}const q = x && p; q.newThing();`,
    `${p}const q = x ? p : null; q.newThing();`, `${p}const a = 1, q = p; q.newThing();`, `${p}let q; q = p; q.newThing();`, `${p}{ var q = p; }\nq.newThing();`, `${p}const q = (p as any)!\nq.newThing()`, `${p}function g(q = p) { q.newThing(); }`,
    // Cast, or kept in a field.
    "function f(plugin: PillNativePlugin) { (plugin as any).newThing(); }", "function f(plugin: PillNativePlugin) { (plugin as unknown as { newThing(): void }).newThing(); }", "function f(plugin: PillNativePlugin) { (<any>plugin).newThing(); }",
    "class A { constructor(private plugin: PillNativePlugin) {} f() { this.plugin.newThing(); } }", "class A { plugin: PillNativePlugin | null = null; f() { this.plugin!.newThing(); } }", `${p}this.plugin = p; this.plugin.newThing();`,
    // From Capacitor's own objects.
    "const { PillNative } = cap.Plugins;\nPillNative.newThing();", "const { PillNative: q } = cap.Plugins\nq.newThing();", "const { Plugins: { PillNative } } = cap;", "const { Plugins } = cap; const q = Plugins; q[x].newThing();", "cap.Plugins?.PillNative.newThing()", "const q = cap.Plugins?.PillNative\nq.newThing()",
    "const all = cap.Plugins; all[name].newThing();", "cap.Plugins[name].newThing()", "cap.Plugins?.['PillNative'].newThing()", "cap['Plugins'][x].newThing()", "Capacitor['registerPlugin'](x).newThing()", "const f = cap.registerPlugin; f(x).newThing();", "const { registerPlugin: r } = Capacitor; r(x).newThing();",
    "import { registerPlugin as r } from '@capacitor/core'; r(x).newThing();", "cap.nativePromise('PillNative', 'newThing')", "Capacitor.Plugins.Camera.getPhoto()",
    // Handed on.
    `${p}Reflect.get(p, "newThing")();`, `${p}Object.entries(p);`, `${p}helper(p);`, `${p}helper(1, p as any);`, `${p}helper?.(p);`, `${p}helper<T>(p);`, `${p}o.helper(p);`, `${p}new Helper(p);`, `${p}[p][0].newThing();`, `${p}const o = { native: p }; o.native.newThing();`, `${p}const o = { p }; o.p.newThing();`, `${p}const o = { ...p };`,
    `${p}export { p };`, `${p}export default p;`, `export ${p}`, `${p}const g = () => p; g().newThing();`, "function g() { return pillNativeOf(cap); }\ng().newThing();", "const take = pillNativeOf; take(cap).newThing();", "import { pillNativeOf as t } from './native'; t(cap).newThing();", `${p}for (const k in p) p[k]();`,
    "function createNativeBridge(kind, q) { q.newThing(); }\ncreateNativeBridge('ios', pillNativeOf(cap));",
    `${p}const add = p.addListener; add("newEvent");`, `${p}p["addListener"]("newEvent");`, `${p}p.addListener.call(p, "newEvent");`,
    // Under another type.
    "type P = PillNativePlugin;\nfunction f(q: P) { q.newThing(); }", "type P = null | PillNativePlugin\nfunction f(q: P) { q!.newThing(); }", "function f(q: null | PillNativePlugin) { q!.newThing(); }", "interface P extends PillNativePlugin {}\nconst f = (q: P) => q.newThing();", "import type { PillNativePlugin as P } from './native';\nconst f = (q: P) => q.newThing();",
    "type P = Partial<PillNativePlugin>; function f(q: P) { q.newThing(); }", "type P = { x: 1 } & PillNativePlugin; function f(q: P) { q.newThing(); }", "const q = window.x as PillNativePlugin; q.newThing();", "function f(q: PillNativePlugin[]) { q[0].newThing(); }", "function f(q: ReturnType<typeof pillNativeOf>) { q!.newThing(); }", "const m = new Map<string, PillNativePlugin>();",
  ]) assert.ok(caught(code), code);
  // And in the bridge itself, by the whole check.
  for (const code of ["const { newThing } = plugin!\n  void newThing;", "const q = plugin as any\n  q.newThing();", "Reflect.get(plugin!, \"newThing\");"]) {
    assert.notDeepEqual(problems(t, { [NATIVE]: one("  let widgetsCleared = false;", `  let widgetsCleared = false;\n  ${code}`) }), [], code);
  }
});

test("an argument a method needs is one both apps read", (t) => {
  assert.match(problems(t, { [CONTRACT]: json((c) => c.methods.vaultGet.required_args.push("realm")) }).join("\n"), /\.swift: reads no "realm", which .* vaultGet needs[\s\S]*\.kt: reads no "realm"/);
});

test("the shell loads the bundled client from its own origin, with no other native plugin", (t) => {
  for (const [edits, why] of [
    [{ [CONFIG]: one('androidScheme: "https"', 'androidScheme: "http"') }, /androidScheme is "http", not "https"/],
    [{ [CONFIG]: one('    iosScheme: "capacitor",\n', "") }, /iosScheme is not said/],
    [{ [CONFIG]: one('hostname: "localhost"', 'hostname: "localhost",\n    url: "https://example.com"') }, /server\.url loads the web client from elsewhere/],
    [{ [CONFIG]: one('hostname: "localhost"', 'hostname: "localhost",\n    "url": "https://example.com"') }, /server\.url loads the web client from elsewhere/],
    [{ [CONFIG]: one('hostname: "localhost"', 'hostname: "localhost",\n    ["url"]: "https://example.com"') }, /server\.url loads/],
    [{ [CONFIG]: one('hostname: "localhost"', 'hostname: "localhost",\n    url') }, /server\.url loads/],
    [{ [CONFIG]: one("export default config;", 'config.server!.url = "https://example.com";\nexport default config;') }, /server\.url loads/],
    [{ [CONFIG]: one('hostname: "localhost"', 'hostname: "localhost",\n    ...more') }, /takes settings from elsewhere/],
    [{ [CONFIG]: one('  loggingBehavior: "none",', "  loggingBehavior: \"none\",\n  'plugins': { SplashScreen: {} },") }, /sets up a native plugin/],
    [{ [PACKAGE]: json((p) => (p.optionalDependencies = { "@capacitor/camera": "9.0.0" })) }, /@capacitor\/camera is a native dependency/],
    [{ [PACKAGE]: json((p) => (p.peerDependencies = { "@capacitor/camera": "9.0.0" })) }, /@capacitor\/camera is a native dependency/],
    [{ [PACKAGE]: json((p) => (p.devDependencies["@capacitor/camera"] = "9.0.0")) }, /@capacitor\/camera is a native dependency/],
    [{ [CONFIG]: one('webDir: "../client/app/dist"', 'webDir: "www"') }, /webDir is "www"/],
    [{ [CONFIG]: one('  loggingBehavior: "none",', '  loggingBehavior: "none",\n  plugins: { SplashScreen: {} },') }, /sets up a native plugin/],
    [{ [PACKAGE]: json((p) => (p.dependencies["@capacitor/camera"] = "9.0.0")) }, /@capacitor\/camera is a native dependency/],
    [{ [PACKAGE]: json((p) => (p.dependencies["@capacitor/ios"] = "9.2.0")) }, /are not one version/],
  ]) assert.match(problems(t, edits).join("\n"), why);
});

test("versions compare as numbers", () => {
  for (const [a, b, want] of [["1.0.2", "1.0.10", -1], ["1.0.2", "1.0.2", 0], ["2.0.0", "1.99.99", 1], ["1.1.0", "1.0.9", 1]]) assert.equal(compareVersions(a, b), want, `${a} ${b}`);
});

test("the guard runs wherever a change can break the bridge", () => {
  const read = (path) => readFileSync(join(ROOT, path), "utf8");
  const run = "node pill/scripts/check-mobile-ota-compat.mjs";
  assert.ok(read(".github/workflows/ci.yml").includes(run));
  assert.ok(read(".github/workflows/release.yml").includes(run));
  assert.match(read("pill/mobile/scripts/boat-mobile-check.sh"), /^  node "\$PILL\/scripts\/check-mobile-ota-compat\.mjs"$/m);
  assert.match(read("pill/scripts/pill-redpill-release"), /check-mobile-ota-compat\.mjs/);
  assert.match(read("pill/scripts/pill-merge-train.mjs"), /check-mobile-ota-compat\.mjs/);
  // Its older-app half has nothing left out.
  assert.match(read("pill/mobile/scripts/boat-mobile-check.sh"), /src\/platform\/otaCompat\.test\.mjs/);
  assert.ok(read(".github/workflows/ci.yml").includes("src/platform/otaCompat.test.mjs"));
});
