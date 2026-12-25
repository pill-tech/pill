// What is said while something is set up on a machine for the first time, read with no
// page: the sheet's order (the tool, then the sign-in), every kind's words held until the tool is there, the runner and
// the download of a dictation model, a harness on a machine. Drawn: integrations-setup-wait-e2e.test.mjs.

import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { load } from "./ts.mjs";

const read = (f) => readFileSync(new URL(`../src/${f}`, import.meta.url), "utf8");
const DIR = "settings/integrations";
const SHEET = read(`${DIR}/SetupSheet.tsx`);
const KINDS = read(`${DIR}/SetupKinds.tsx`);
const EXT = read(`${DIR}/ExtensionPairSetup.tsx`);
const HARNESSES = read("settings/Harnesses.tsx");
const CSS = read("design/unified.css");
const { modelView, setupSays } = await load("dictation/models");

test("a run is the tool first, then the sign-in: each part named as it begins, the slow word held 650ms", () => {
  assert.match(SHEET, /export const INSTALL_SLOW_MS = 650;/);
  const run = SHEET.slice(SHEET.indexOf("const run = async"), SHEET.indexOf("const answer = async"));
  const order = ['f.phase?.("install")', "await install()", "await connection()", 'f.phase?.("import")', 'f.phase?.("login")', "runOwnerStepStream(", 'f.phase?.("test")'].map((s) => run.indexOf(s));
  assert.ok(order.every((n, i) => n > 0 && (!i || n > order[i - 1])), String(order));
  assert.match(run, /const adds = !again && e\.tier !== "remote";/, "a profile signed in again, and a hosted server, put nothing on a machine");
  // Every end of a stage ends its install's words too, and an install overtaken has none to end.
  const stop = SHEET.slice(SHEET.indexOf("const stop = () => {"), SHEET.indexOf("const tick ="));
  assert.match(stop, /installOver\(\);/);
  assert.match(SHEET, /finally \{\s*if \(mine === installNo\) \{[^}]*if \(slow\) say\(""\);\s*installOver\(\);/, "and what was said of a slow one goes with it");
});

test("a code is waited on only once its step runs: the 45s are never counted from the press", () => {
  assert.equal((KINDS.match(/waits\.begin\(\)/g) ?? []).length, 2, "a device code's and a QR's");
  assert.equal((KINDS.match(/phase: \(p\) => p === "login" && waits\.begin\(\)/g) ?? []).length, 2, "each as the step begins");
  assert.doesNotMatch(KINDS, /Still setting up/);
});

test("a try that is over takes its long wait with it, and a hub's own sign-in is setting up from the press", () => {
  const stoppable = KINDS.slice(KINDS.indexOf("function useStoppable("), KINDS.indexOf("const siteOf ="));
  assert.match(stoppable, /createEffect\(\s*\(\) => working\(x\),\s*\(on\) => \{\s*if \(!on\) setLong\(false\);\s*\},\s*\);/);
  const remote = KINDS.slice(KINDS.indexOf("export function RemoteKind("), KINDS.indexOf("function BrowserKind("));
  assert.match(remote, /x\.to\("working"\);\s*const gen = x\.gen\(\);\s*(\/\/[^\n]*\s*)*if \(cli\) x\.settingUp\(\);\s*await back;/, "before the take-back it waits for, as the sheet's own run");
  assert.match(SHEET, /const settingUp = \(\) => \{\s*if \(e\.tier !== "remote"\) setInstalling\(true\);\s*\};/, "never for what installs nothing, which would not end it");
});

test("a wait is not drawn again as the machines, or a harness's update, are read again", () => {
  const now = EXT.slice(EXT.indexOf("const now = () => {"), EXT.indexOf("return (\n    <Show\n      when={rowsOn()}"));
  assert.ok(now.length > 200);
  assert.doesNotMatch(now, /<SettingUp|x\.hostName\(\)/);
  assert.match(EXT, /<Show when=\{adding\(\)\}>\s*<SettingUp x=\{x\} name=\{tool\} own>/);
  const row = HARNESSES.slice(HARNESSES.indexOf("function MachineRow("), HARNESSES.indexOf("function RemoveSection("));
  assert.match(row, /const kind = createMemo\(\(\) => end\(\)\.kind\);\s*const trail = \(\) => \{\s*if \(kind\(\) === "updating"\)\s*return \(/, "on the kind alone, before the rest of the answer is read");
});

test("every kind that puts a tool on a machine draws its waits through SettingUp", () => {
  const body = (name) => KINDS.slice(KINDS.indexOf(`function ${name}(`), KINDS.indexOf("\n}\n", KINDS.indexOf(`function ${name}(`)));
  for (const k of ["NoneKind", "OauthKind", "PasteKind", "DeviceKind", "KeyKind", "ImportKind", "VaultKind", "RemoteKind", "BrowserKind", "LocalKind"]) assert.match(body(k), /<SettingUp x=\{x\}/, k);
  // The two that show a QR, through the one stage they share, sized by the words themselves.
  for (const k of ["QrKind", "TelegramKind"]) assert.match(body(k), /<QrStage\s+x=\{x\}/, k);
  assert.match(body("QrStage"), /<SettingUp\s+x=\{p\.x\}/);
  assert.equal((body("QrStage").match(/\{unseen\(\)\}/g) ?? []).length, 2, "before a code its words are laid out, never shown");
  assert.match(EXT, /<SettingUp x=\{x\} name=\{tool\} own>/);
  // The companion's and the helper's installs are held to the same clock as the sheet's own.
  assert.match(body("BrowserKind"), /x\.whileInstalling\(tool\.name, \(\) => install\(tool\.id, x\.host\(\)\)\)/);
  assert.match(EXT, /x\.whileInstalling\(tool, \(\) => install\(e\.id, x\.host\(\)\)\)/);
});

test("a dictation model says what it waits on until there is a percent to say", () => {
  const model = (over) => ({ id: "m", label: "M", language: "English", note: "", runtime: "whisper_ggml", recommended: false, bytes: 1000, state: "installed", ...over });
  const says = (over, inUse = false) => {
    const m = model(over);
    return setupSays(m, modelView(m, inUse, { whisper_ggml: "path" }));
  };
  assert.equal(says({ runner: "downloading" }), "Setting up runner");
  assert.equal(says({ runner: "downloading", received: 500 }), "Setting up runner", "on the list, in words: its percent is on its page");
  assert.equal(says({ state: "downloading", received: 0 }), "Downloading");
  assert.equal(says({ state: "downloading", received: 5 }), "Downloading", "not yet a percent");
  assert.equal(says({ state: "downloading", received: 120 }), "", "12% says more");
  assert.equal(says({ state: "downloading", runner: "downloading" }), "Downloading", "one download for the member, its runner with it");
  for (const over of [{}, { state: "not_installed" }, { state: "failed" }, { runner: "failed" }, { runner: "auto_installable" }]) assert.equal(says(over), "", JSON.stringify(over));
});

test("a harness updating on a machine, or being added, says so with what to expect", () => {
  assert.match(HARNESSES, /normalizeLegacyBrand\(str\(props\.m\.wait_reason\)\.trim\(\)\) \|\| "May take a few minutes"/, "why it waits, where it says");
  assert.match(HARNESSES, /<SetupWait inline title="Updating" \/>/);
  assert.match(HARNESSES, /<Show when=\{!busy\(\)\} fallback=\{<SetupWait inline title="Setting up" \/>\}>/);
});

test("the wait is a flat step with no outline, one thing moves on it, and nothing slides under reduced motion", () => {
  const block = CSS.slice(CSS.indexOf(".u-setup {"), CSS.indexOf(".u-note {"));
  assert.doesNotMatch(block, /\bborder(?:-(?:block|inline|top|bottom|left|right))?:|box-shadow|outline/);
  assert.match(block, /background: var\(--u-step\);/);
  // The run is only where motion is welcome: the app stops every animation under reduced motion (board9a.css).
  const still = block.replace(/@media \(prefers-reduced-motion: no-preference\) \{[\s\S]*?\n\}\n/, "");
  assert.notEqual(still, block);
  assert.doesNotMatch(still, /animation: u-setup-run/);
  assert.doesNotMatch(still, /animation:/, "and nothing else moves there");
  assert.match(still, /\.u-setup-bar > i \{\s*opacity: 0\.4;/, "one soft line, as the app's other tracks are");
  assert.match(block, /\.u-setup-bar:is\(\[dir="rtl"\], \[dir="rtl"\] \*\) \{\s*scale: -1 1;/, "right to left, it runs the other way");
  assert.doesNotMatch(block, /content:/, "no mark of its own between its words");
  // Heard once: the panel's words by the sheet's own announcement, a row's by the row, never by the spinner as well.
  const STATES = read("kit/States.tsx");
  const wait = STATES.slice(STATES.indexOf("export function SetupWait("), STATES.indexOf("export function Note("));
  assert.equal((wait.match(/role="status"/g) ?? []).length, 1);
  assert.match(wait, /<span class="u-setup-in" role="status">\s*<span class="u-spin" aria-hidden="true">/);
  assert.doesNotMatch(wait, /<Spin/);
});

test("a wait slower still changes its title in place, and is heard", () => {
  const FIELDS = read(`${DIR}/SetupFields.tsx`);
  assert.match(FIELDS, /export const INSTALL_LONG_MS = 45_000;/);
  assert.match(FIELDS, /props\.x\.say\(title\(true\)\);/, "the new words, not the ones a write not yet flushed still reads");
  // Under a form taller than its sheet it is brought into view, once: never again as its words change.
  const slow = FIELDS.slice(FIELDS.indexOf("export function SlowSetup("), FIELDS.indexOf("export function SettingUp("));
  assert.match(slow, /onSettled\(\(\) => \{\s*panel\?\.scrollIntoView\(\{ block: "nearest" \}\);\s*\}\);/);
  assert.equal(FIELDS.match(/panel\?\.scrollIntoView/g).length, 1);
});
