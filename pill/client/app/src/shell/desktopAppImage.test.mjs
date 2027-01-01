// Pill's AppImage in the applications menu as the page sees it (`src/shell/desktopAppImage.ts`): who has the bridge,
// what a shell said read whole or not at all, how a path is shown, the words (each code of the shell's,
// `pill/desktop/src/appimage.rs`, among them), and when the card comes up and Pill restarts by itself.
import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { load } from "../../test/ts.mjs";

const here = dirname(fileURLToPath(import.meta.url));
const A = await load("shell/desktopAppImage");
const desktop = (name) => readFileSync(resolve(here, "../../../../desktop/src", name), "utf8");
const source = (name) => readFileSync(resolve(here, "..", name), "utf8");
const rust = desktop("appimage.rs");

const METHODS = ["getState", "add", "restart", "remove", "undoRemove", "dismiss", "ackNotice", "onState"];
const api = (over = {}) => ({ version: 1, ...Object.fromEntries(METHODS.map((m) => [m, () => {}])), ...over });
const HOME = "/home/maya";
const state = (over = {}) => ({
  state: "not_added", move_mode: "move", home: HOME, running_from: `${HOME}/Downloads/Pill-v1.0.1-linux-x86_64.AppImage`, canonical_path: `${HOME}/.local/bin/Pill.AppImage`,
  current_version: "1.0.1", other_copy: false, copy_there: false, other_version: null, can_replace: false, external_entry: null, bytes_done: null, bytes_total: null, bytes_needed: null, bytes_free: null,
  error_code: null, error_folder: null, prompt: true, busy: false, just_added: false, original_kept: null, ...over,
});

test("the bridge is the shell's alone: none on the web, in an older shell, or stood in outside a test", () => {
  for (const g of [{}, null, { __PILL_DESKTOP__: {} }, { __PILL_DESKTOP__: { appimage: null } }]) assert.equal(A.appImageApi(g), null);
  const own = api();
  assert.equal(A.appImageApi({ __PILL_DESKTOP__: { appimage: own } }), own);
  for (const m of METHODS) assert.equal(A.appImageApi({ __PILL_DESKTOP__: { appimage: api({ [m]: undefined }) } }), null, `without ${m}`);
  const stand = api();
  assert.equal(A.appImageApi({ __PILL_TEST_APPIMAGE__: stand }), null, "a shipped page never reads the stand-in");
  assert.equal(A.appImageApi({ __PILL_TEST__: "true", __PILL_TEST_APPIMAGE__: stand }), null);
  assert.equal(A.appImageApi({ __PILL_TEST__: true, __PILL_TEST_APPIMAGE__: stand }), stand);
  assert.equal(A.appImageApi({ get __PILL_DESKTOP__() { throw new Error("no"); } }), null);
  // The methods are the shell's own.
  const bridge = desktop("script.rs").match(/var appimage = Object\.freeze\(\{([\s\S]*?)\n {2}\}\);/)[1];
  assert.deepEqual([...bridge.matchAll(/^ {4}(\w+): function/gm)].map((m) => m[1]), METHODS);
});

test("what the shell says is read whole, or not at all", () => {
  assert.deepEqual(A.readAppImage(state()), state());
  for (const bad of [null, "added", {}, state({ state: "gone" }), state({ move_mode: "link" }), state({ canonical_path: "" }), state({ running_from: 3 })]) assert.equal(A.readAppImage(bad), null);
  const odd = A.readAppImage(state({ prompt: "yes", busy: 1, bytes_done: -1, bytes_total: "9", other_version: 7, extra: "x" }));
  assert.deepEqual([odd.prompt, odd.busy, odd.bytes_done, odd.bytes_total, odd.other_version, "extra" in odd], [false, false, null, null, null, false]);
  // Each field is one the shell says.
  const fields = rust.match(/pub struct AppImageState \{([\s\S]*?)\n\}/)[1];
  assert.deepEqual([...fields.matchAll(/^ {4}pub (\w+):/gm)].map((m) => m[1]).sort(), Object.keys(state()).sort());
  const standings = rust.match(/pub enum Standing \{([\s\S]*?)\n\}/)[1];
  for (const [, name] of standings.matchAll(/^ {4}(\w+),/gm)) assert.ok(A.readAppImage(state({ state: name.replace(/(?<!^)[A-Z]/g, "_$&").toLowerCase() })), name);
});

test("each code of the shell's has its words, and none of its own reach the page", () => {
  const codes = [...rust.match(/pub fn code\(self\) -> &'static str \{([\s\S]*?)\n {4}\}/)[1].matchAll(/=> "(\w+)"/g)].map((m) => m[1]);
  assert.deepEqual(codes.sort(), Object.keys(A.REASONS).sort());
  const say = (error_code, over) => A.reasonWords(state({ error_code, ...over }));
  assert.equal(say("no_space"), "Not enough free disk space");
  assert.equal(say("not_writable"), "Can't write to ~/.local/bin");
  assert.equal(say("not_writable", { error_folder: `${HOME}/.local/share/applications` }), "Can't write to ~/.local/share/applications");
  assert.equal(say("source_gone"), "The AppImage was moved or deleted");
  assert.equal(say("copy_failed"), "The copy didn't match");
  assert.equal(say("start_failed"), "Pill couldn't open from ~/.local/bin");
  for (const other of ["other", "toString", null, "EIO: /home/maya"]) assert.equal(say(other), "Something went wrong");
});

test("a path: home is ~, and what is cut first is the folder, last the name's end", () => {
  assert.equal(A.tilde(`${HOME}/Downloads/a`, HOME), "~/Downloads/a");
  assert.equal(A.tilde(`${HOME}/Downloads/a`, `${HOME}/`), "~/Downloads/a");
  assert.equal(A.tilde(HOME, HOME), "~");
  assert.equal(A.tilde(`${HOME}-2/a`, HOME), `${HOME}-2/a`, "another home that begins the same");
  assert.equal(A.tilde("/opt/a", ""), "/opt/a");
  assert.equal(A.folderOf("/a/b/c"), "/a/b");
  assert.equal(A.folderOf("/a"), "/");
  for (const path of ["~/.local/bin/Pill.AppImage", "~/Downloads/Pill-v1.0.1-linux-aarch64.AppImage", "/a/b/", "Pill", `/x/${"é".repeat(80)}.AppImage`]) {
    const p = A.pathParts(path);
    assert.equal(p.folder + p.name + p.end, path);
  }
  assert.deepEqual(A.pathParts("~/.local/bin/Pill.AppImage"), { folder: "~/.local/bin", name: "", end: "/Pill.AppImage" }, "a short name is never cut");
  assert.ok(A.pathParts("~/Downloads/Pill-v1.0.1-linux-aarch64.AppImage").end.endsWith(".AppImage"));
});

test("the prompt says what becomes of the file and the window, where something does", () => {
  const line = (move_mode, interrupts = false) => A.promptLine(state({ move_mode }), interrupts);
  assert.equal(line("move"), "Moves to ~/.local/bin and restarts Pill");
  assert.equal(line("copy"), "Copies to ~/.local/bin and restarts Pill");
  assert.equal(line("move", true), "Moves to ~/.local/bin", "the restart waits for the threads that run");
  assert.equal(line("copy", true), "Copies to ~/.local/bin");
  assert.equal(line("in_place"), "");
  assert.deepEqual(["not_added", "adding", "restart_pending", "restarting", "error"].map(A.cardTitle), ["Pill isn't in Applications", "Adding to Applications", "Added to Applications", "Restarting Pill", "Not added to Applications"]);
  assert.deepEqual(A.addedToast(state()), { text: "Added to Applications" });
  assert.deepEqual(A.addedToast(state({ original_kept: `${HOME}/Downloads` })), { text: "Added to Applications", subtitle: "Original still in ~/Downloads" });
  assert.deepEqual([[42, 100], [100, 100], [0, 100], [null, null]].map(([bytes_done, bytes_total]) => A.addingPct({ bytes_done, bytes_total })), [42, 99, 0, null]);
});

test("the card comes up for an AppImage in no menu alone, until it is turned off", () => {
  assert.ok(A.promptable(state()));
  assert.ok(A.promptable(state({ state: "error", error_code: "start_failed" })), "after a copy that did not open");
  for (const not of [null, state({ prompt: false }), state({ busy: true }), state({ copy_there: true }), state({ state: "error", copy_there: true }), state({ state: "error", other_copy: true }), ...["adding", "restart_pending", "restarting", "added", "other_copy", "external"].map((s) => state({ state: s }))]) {
    assert.equal(A.promptable(not), false, JSON.stringify(not?.state));
  }
  // Up, it stays through the add; and goes once there is nothing left to say.
  for (const s of ["not_added", "adding", "restart_pending", "restarting", "error"]) assert.ok(A.cardStands(state({ state: s })), s);
  for (const s of ["added", "other_copy", "external"]) assert.equal(A.cardStands(state({ state: s })), false, s);
  assert.equal(A.cardStands(state({ prompt: false })), false, "turned off in Settings");
  assert.equal(A.cardStands(state({ copy_there: true })), false, "a copy came to be there");
  assert.ok(A.cardStands(state({ state: "adding", prompt: false })));
  assert.deepEqual(["adding", "restarting", "added"].map((s) => A.appImageMoving(state({ state: s }))), [true, true, false]);
  assert.equal(A.appImageMoving(null), false);
});

test("Pill restarts by itself only where that interrupts nothing", () => {
  assert.equal(A.restartsAlone({ interrupts: false, held: null }), true);
  assert.equal(A.restartsAlone({ interrupts: true, held: null }), false);
  for (const held of ["unsaved", "recording", "modal", "editing", "waiting", "unreachable"]) assert.equal(A.restartsAlone({ interrupts: false, held }), false, held);
});

test("one at a time: the updater's buttons wait for an add, and an update begins by itself neither beside one nor before its restart", () => {
  const updates = source("settings/Updates.tsx");
  assert.match(updates, /const adding = \(\) => appImageMoving\(appImage\(\)\);/);
  assert.match(updates, /busy=\{ownBusy\(\) \|\| adding\(\) \|\| callingOff\(\)\}/, "the section's, which waits for a countdown being called off too");
  assert.equal(updates.match(/busy=\{ownBusy\(\) \|\| adding\(\)\}/g)?.length, 1, "the confirm's");
  const update = source("shell/Update.tsx");
  assert.match(update, /!appImageMoving\(appImage\(\)\) && !restartSoon\(\) && d\.phase === "available"/);
  assert.match(source("shell/AppImagePrompt.tsx"), /stops=\{restartStops\([^\n]*, running\.loaded\(\)\)\}/, "nothing said of threads not read yet");
  assert.match(update, /disabled: x\.at === "here" && untrack\(held\), run: \(\) => restart\(x\.at\)/);
  // And what the shell says of itself holds nothing of the updater's, which would stay said after it ended.
  assert.doesNotMatch(rust.match(/\n    fn said\([\s\S]*?\n    \}\n/)[0], /updater/);
});

test("where it is drawn: behind the hub's word, in the main window's page, and found by Settings' search only there", async () => {
  assert.match(source("shell/appImage.ts"), /hasFeature\("linux_appimage_integration"\) \? state\(\) : null/);
  const app = source("App.tsx");
  assert.match(app, /<GettingStarted \/>\s*<AppImageCard \/>\s*<div class="gl ht-gl">/);
  assert.match(app, /<GettingStarted compact \/>\s*<AppImageCard compact \/>/);
  // The card and its sheet are no part of the first screen: fetched in the AppImage alone, once the first sync has
  // settled, and drawn only under a "Set up Pill" that is whole, its machines' harnesses read, or known not to come.
  const home = source("shell/appImageHome.tsx");
  assert.match(home, /\(\) => !!appImage\(\) && steady\(\)/);
  assert.match(home, /<Show when=\{wanted\(\) && firstStepsStand\(\)\}>\s*<AppImagePrompt /);
  assert.match(source("home/GettingStarted.tsx"), /\(\) => \(none\(\) && whole\(\)\) \|\| !!anyThread\(\)\?\.length/);
  assert.match(source("home/GettingStarted.tsx"), /GettingStartedCard\.preload\(\)\.catch\(\(\) => setWhole\(true\)\)/, "steps that never came hold nothing back");
  assert.match(source("home/GettingStartedCard.tsx"), /\.read<Row>\("memory\.detect", \{\}\)[\s\S]{0,160}\.finally\(\(\) => whole\?\.\(\)\);/);
  assert.match(source("design/late.ts"), /^import "\.\/appimage\.css";$/m);
  assert.doesNotMatch(source("main.tsx"), /appimage\.css/);
  assert.match(source("settings/Settings.tsx"), /<DesktopIntegrationSection \/>\s*\{\/\*[^*]*\*\/\}\s*<DesktopCompanionSection \/>/);
  const F = await load("settings/findSettings");
  const names = (o) => F.generalFinds([], o).map((f) => f.name);
  assert.equal(names({}).includes("Applications"), false);
  const areas = [{ tab: "System", area: "general", entries: F.generalFinds([], { appimage: true }) }];
  for (const words of ["applications", "apps menu", "launcher", "desktop entry", "appimage", "install", "uninstall"]) {
    assert.ok(F.findSettings(words, false, [], true, areas).some((f) => f.words === "Applications"), words);
  }
});
