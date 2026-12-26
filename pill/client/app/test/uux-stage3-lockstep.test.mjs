// Stage 3 lockstep: the seams between the eight Stage 3 waves, Stage 2 and what main already holds (U5-C, U6-W1).
// Each wave's own suite reads its half; this file reads where two halves meet.
import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync, readdirSync, statSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";

const SRC = resolve(dirname(fileURLToPath(import.meta.url)), "../src");
const read = (f) => readFileSync(resolve(SRC, f), "utf8");
const code = (s) => s.replace(/\/\*[\s\S]*?\*\//g, "").replace(/(^|[^:"'`])\/\/[^\n]*/g, "$1");

function walk(dir, out = []) {
  for (const name of readdirSync(dir)) {
    const p = join(dir, name);
    if (statSync(p).isDirectory()) walk(p, out);
    else if (/\.(ts|tsx)$/.test(name)) out.push(p);
  }
  return out;
}

test("U4-F + U1-B1: Go to file is mounted once, beside the search palette", () => {
  const app = code(read("App.tsx"));
  assert.match(app, /import \{ GoTo \} from "\.\/files\/GoTo";/);
  assert.match(app, /<Search \/>\s*<GoTo \/>/);
  assert.equal(app.match(/<GoTo \/>/g)?.length, 1);
});

test("U6-T: main.tsx no longer loads the emptied hive-activity sheet", () => {
  assert.doesNotMatch(read("main.tsx"), /hive-activity\.css/);
});

test("U1-B1 + U5-C: Settings mounts U5-C's areas in its slots, and a legacy item opens at its address", () => {
  const s = code(read("settings/Settings.tsx"));
  assert.match(s, /import \{ placesArea \} from "\.\/Places";/);
  assert.match(s, /import \{ integrationsArea, legacyItem \} from "\.\/Integrations";/);
  assert.match(s, /import \{ skillsArea \} from "\.\/Skills";/);
  assert.doesNotMatch(s, /McpServers|mcpArea/, "MCP servers live in Integrations: no area of their own");
  assert.match(s, /import \{ updatesArea \} from "\.\/Updates";/);
  const open = s.slice(s.indexOf("export function openSystem("), s.indexOf("onDictationSetup("));
  assert.match(open, /const item = legacyItem\(account\);\s*if \(item\) return go\(settingsAt\("integrations", \.\.\.item\.slice\(1\)\)\);/);
  // The price of one model: its editor opens on it (Usage's "Set prices").
  const h = code(read("settings/Harnesses.tsx"));
  assert.match(h, /if \(kind === "prices"\) \{\s*if \(b\) priceFor\(b\);\s*return <ModelPricesPart \/>;/);
});

test("U5-C + U1-B1: Cloud sandboxes' provider names come from a subscription the shell owns (P1-1), capNote kept", () => {
  const s = code(read("settings/Sandboxes.tsx"));
  assert.match(s, /const providerRows = shared\(\(\) => \{/);
  assert.match(s, /useRowsLoaded\("workspace", \(\) => \(\{ kind: "workspace" \}\)\)/);
  assert.match(s, /export function sandboxesTitle\(path: string\[\]\): string \{\s*providerRows\(\);/);
  assert.match(s, /export function sandboxesIndex\(\)[^\n]*\{\s*providerRows\(\);/);
  assert.match(s, /export const capNote = /);
});

test("P1-1 sweep: every createRoot made inside a computation is owned by no one", () => {
  // A root made at a module's load, or behind an await, has no owner already; one made on a first call from a screen
  // (a lazy store, a shared read) must be detached, or it dies with the screen that first asked.
  const lazy = [];
  for (const f of walk(SRC)) {
    const s = code(readFileSync(f, "utf8"));
    const lines = s.split("\n");
    lines.forEach((line, i) => {
      if (!/\bcreateRoot\(/.test(line) || /^import /.test(line)) return;
      const near = lines.slice(Math.max(0, i - 2), i + 1).join("\n");
      const lazyMade = /\?\?=|if \(!\w+\)/.test(near);
      if (lazyMade && !/runWithOwner\(null,/.test(near)) lazy.push(`${f.slice(SRC.length + 1)}:${i + 1}`);
    });
  }
  assert.deepEqual(lazy, []);
});

test("U4-A + U1-B1: the phone's dock steps aside on every step of the channel wizard, and a foot still counts", () => {
  const d = code(read("shell/dock.ts"));
  assert.match(d, /\/\^\(add\[-:\]\|setup\[\/:\]\)\/\.test\(s\.sel \?\? ""\)/);
  assert.match(d, /s\.add \|\|/);
  // The rule is one leaf's (`shell/dockOn.ts`); the dock reads it and hands it on to the app.
  assert.match(code(read("shell/dockOn.ts")), /dockSettled = \(\): boolean => phone\(\) && !isPopoutWindow\(\) && dockState\(place\(\), phone\(\) && drawer\(\)\)\.shown && footsUp\(\) === 0;/);
  const dock = code(read("shell/Dock.tsx"));
  assert.match(dock, /import \{ dockOn \} from "\.\/dockOn";/);
  assert.match(dock, /export \{ dockOn \};/);
});

test("Search's field is made inside <Command>: never JSX kept in a constant, which halts the app as it starts", () => {
  // Chrome on the lockstep: "<CommandInput> must be used inside <Command>" ([REACTIVITY_HALTED]) before the first frame.
  const s = code(read("search/Search.tsx"));
  assert.match(s, /const SearchField = \(\) => \(\s*<>\s*<CommandInput /);
  assert.equal(s.match(/<SearchField \/>/g)?.length, 2, "the desktop row and the phone's header");
  assert.doesNotMatch(s, /const field = \(|\{field\}/);
  // Nowhere else: a ui-sdk part that reads its parent's context is never built in a component's body ahead of it.
  const parts = /<(Command\w+|Menu(Item|Content|Trigger)\w*|Dialog(Content|Title|Backdrop|Close)\w*|SegmentedControlItem|SelectItem|Popover(Content|Trigger)|Combobox\w+)\b/;
  const eager = [];
  for (const f of walk(SRC).filter((f) => f.endsWith(".tsx"))) {
    const lines = readFileSync(f, "utf8").split("\n");
    lines.forEach((l, i) => {
      if (/^\s+const [a-z]\w* = (\(\s*$|<)/.test(l) && parts.test(lines.slice(i, i + 12).join("\n"))) eager.push(`${f.slice(SRC.length + 1)}:${i + 1}`);
    });
  }
  assert.deepEqual(eager, []);
});

test("no effect hands Solid a setter's value as its cleanup (the lockstep's post-navigation halt)", () => {
  // An effect's return is its cleanup (Solid 2.0): production calls it before the next run, so a value (a setter returns
  // what it set; an `on*` prop is often a setter) throws "a is not a function" and halts every computation. Chrome on the
  // lockstep: the Sidebar's `onShown={setOutcomesHere}` froze the app on its first move into a project.
  const handsValue = (lines, i) => {
    const l = lines[i];
    const at = lines.slice(Math.max(0, i - 3), i + 1).join("\n");
    if (!/\bcreate(Render)?Effect\(/.test(at)) return false;
    // The effect's own callback: an arrow with a parameter (the compute before it takes none), never a timer's,
    // a cleanup's or a microtask's.
    if (/setTimeout|setInterval|onCleanup|queueMicrotask|requestAnimationFrame/.test(l)) return false;
    // A function named by `const`/`let` is no effect's callback (that is an argument): `const pick = (r) => setPicked(r)`
    // just under an effect's closed block is a handler, unless that line builds an effect itself.
    if (/^\s*(?:const|let)\s+\w+\s*=\s*(?:async\s*)?(?:\([^()]*(?:\([^()]*\)[^()]*)*\)|\w+)\s*(?::[^=]+)?=>/.test(l) && !/\bcreate(Render)?Effect\(/.test(l)) return false;
    return /(?:\([^()]+\)|\b\w+)\s*=>\s*(props\.on\w+\??\.?\(|set[A-Z]\w*\()/.test(l);
  };
  const flags = (src) => src.split("\n").map((_, i, lines) => handsValue(lines, i)).some(Boolean);
  assert.equal(flags("  createEffect(a, () => 1);\n  const pick = (r) => setPicked(r);"), false, "a handler under an effect");
  assert.equal(flags("  const watch = (s) => createEffect(s, (v) => setX(v));"), true, "an effect built inline by a const arrow");
  assert.equal(flags("  const watch = (s) => createRenderEffect(s, (v) => props.onShown(v));"), true, "the same, render effect");
  const bad = [];
  for (const f of walk(SRC)) {
    const lines = code(readFileSync(f, "utf8")).split("\n");
    lines.forEach((l, i) => {
      if (handsValue(lines, i)) bad.push(`${f.slice(SRC.length + 1)}:${i + 1}: ${l.trim()}`);
    });
  }
  assert.deepEqual(bad, []);
  assert.match(read("shell/Sidebar.tsx"), /createEffect\(here, \(v\) => void props\.onShown\?\.\(v\)\);/);
});

test("a sheet reads `open` through a memo it owns, never a caller's getter from an effect's callback (U6-W2 Pages sheet)", () => {
  // Chrome under Solid's development runtime: leaving the wiki halted the app ([PRIMITIVE_IN_EFFECT_CALLBACK]): the Pages
  // sheet's `open={narrow() && pagesOpen()}` compiles to a getter that makes a memo, read by onAddressChange's callback.
  const s = code(read("kit/Sheet.tsx"));
  assert.equal(s.match(/const isOpen = createMemo\(\(\) => !!props\.open\);/g)?.length, 2, "Sheet and Confirm");
  // A sheet whose leaving means more than Close (a write kept waiting on Inbox) says so by `onAway`; else `onClose`.
  assert.match(s, /onAddressChange\(\(\) => isOpen\(\) && \(props\.onAway \?\? props\.onClose\)\(\)\);/);
  assert.match(s, /onAddressChange\(\(\) => isOpen\(\) && props\.onCancel\(\)\);/);
  // No callback handed to onAddressChange (run from an effect's callback) reads a component's props.
  const bad = [];
  for (const f of walk(SRC)) {
    for (const m of code(readFileSync(f, "utf8")).matchAll(/onAddressChange\(\(\) => ([^;]*)\);/g)) if (/props\.(?!on[A-Z])\w+/.test(m[1])) bad.push(`${f.slice(SRC.length + 1)}: ${m[1]}`);
  }
  assert.deepEqual(bad, []);
});
