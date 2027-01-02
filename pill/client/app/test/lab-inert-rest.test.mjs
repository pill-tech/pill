// What a lab's stand-in module is filled in with (test/lab-inert-rest.mjs): each value the real module exports that the
// stand-in does not, once, whatever form either writes its exports in. The filled module is loaded as the page loads
// it: a name exported twice, or one left out, is an error there and not a word in a string.

import { test, after } from "node:test";
import assert from "node:assert/strict";
import { mkdirSync, mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join } from "node:path";
import { inspect } from "node:util";
import { labStubs as asksStubs } from "./asks-interactive-lab.mjs";
import { inertRest, valueExports } from "./lab-inert-rest.mjs";
import { labStubs as mediaStubs } from "./media-render-lab.mjs";

const src = mkdtempSync(join(tmpdir(), "pill-inert-rest-"));
after(() => rmSync(src, { recursive: true, force: true }));
const real = (key, text) => {
  mkdirSync(dirname(join(src, key)), { recursive: true });
  writeFileSync(join(src, key), text);
};
const loaded = (text) => import(`data:text/javascript,${encodeURIComponent(text)}`);
/** A value in words: a function by its text, anything else as node prints it. */
const said = (v) => (typeof v === "function" ? String(v) : inspect(v));
const filled = (key, stub) => loaded(stub + inertRest(src, key, stub));

real(
  "kit/forms.ts",
  `import { z } from "./z";
// What this file says of itself: export const spokenOf = 1;
export const a = 1;
export let b = 2;
export function c() {}
export async function d() {}
export class E {}
export function* f() {}
const g = 1, h = 2, k = 3;
export { g, h as i, type Shape, k as default };
export {
  // the ones of z
  j,
  l as m,
} from "./z";
export * as n from "./n";
export const [o, setO] = createSignal<string | null>(null, { ownedWrite: true });
export const [
  , // none for the first
  p = 1,
  ...q
]: number[] = [1, 2, 3];
export type { Gone } from "./z";
export type Alias = string;
export interface Face {}
export default k;
`,
);
const ALL = ["E", "a", "b", "c", "d", "f", "g", "i", "j", "m", "n", "o", "p", "q", "setO"];

test("every value the real module exports is filled in, in each form, and no type, comment or default", async () => {
  const mod = await filled("kit/forms", "");
  assert.deepEqual(Object.keys(mod).sort(), ALL);
  for (const name of ALL) assert.equal(mod[name](), undefined, name);
});

// Each form a stand-in may export `d` in: kept as the stand-in has it, never exported a second time.
const FORMS = {
  "export const": `export const d = () => "own";`,
  "export let": `export let d = () => "own";`,
  "export var": `export var d = () => "own";`,
  "export function": `export function d() { return "own"; }`,
  "export async function": `export async function d() { return "own"; }`,
  "export function*": `export function* d() { yield "own"; }`,
  "export async function*": `export async function *d() { yield "own"; }`,
  "export class": `export class d { static own = "own"; }`,
  "export const [ … ]": `export const [a, d] = [1, () => "own"];`,
  "export { … }": `const d = () => "own"; export { d };`,
  "export { … as … }": `const own = () => "own"; export { own as d };`,
  "export { … } over lines": `const d = () => "own"; const a = 1;\nexport {\n  a, // the first\n  d,\n};`,
  "export { … } from": `export { join as d } from "node:path";`,
  "export * as": `export * as d from "node:path";`,
  "several on one line": `export const a = 1; export async function d() { return "own"; } export class E {}`,
};
for (const [form, stub] of Object.entries(FORMS))
  test(`a stand-in's own export is left to it: ${form}`, async () => {
    const own = await loaded(stub);
    const mod = await filled("kit/forms", stub);
    assert.deepEqual(Object.keys(mod).sort(), ALL);
    // Each load is a module of its own: what it says, not that it is the same value.
    assert.equal(said(mod.d), said(own.d));
    assert.doesNotMatch(inertRest(src, "kit/forms", stub), /\bd\b/);
  });

test("a name that only reads like an export is not one; nothing missing, or no such module, adds nothing", () => {
  assert.deepEqual([...valueExports(`const reexport = 1; x.export; const exports = { a }; export { type T, type U as V };`)], []);
  real("whole.tsx", "export const a = 1;\nexport class B {}\n");
  assert.equal(inertRest(src, "whole", "export class B {} const a = 1; export { a };"), "");
  assert.equal(inertRest(src, "nowhere", ""), "");
});

for (const [lab, stubs, prefix] of [["asks-interactive", asksStubs, "\0aki:"], ["media-render", mediaStubs, "\0mrl:"]])
  test(`${lab}: the stand-in for @pill/sync exports what the package does, its own kept`, async () => {
    const mod = await loaded(stubs().load(`${prefix}@pill/sync`));
    assert.equal(mod.rowId("ask_"), "ask_01TEST");
    assert.deepEqual(mod.allTargets(), []);
    // One listed on a line with others, one from a list over several lines, and one of its classes.
    for (const name of ["isFavoriteModel", "KIND_NAMES", "Pill"]) assert.equal(typeof mod[name], "function", name);
    for (const type of ["MemberUiPrefs", "VaultEntry"]) assert.ok(!(type in mod), type);
  });
