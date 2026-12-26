// Your Browser's access sheet with Dia under it (`AccessSheet`'s `companions`, itm_01MAED3K0PSNSPX3CSVN31BF3R Review 1
// P2-4): "Every profile" and its level written to both backends, and one refused after the other went through putting
// that one back as it was (`accessWrite.ts`); "Every profile" given to Your Browser before Dia was connected, read as
// each browser at what it gives (`asNamed`); and a Dia connected before profiles were kept, as one row (`bareWrite`).

import { test } from "node:test";
import assert from "node:assert/strict";
import { mkdtempSync, readFileSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath, pathToFileURL } from "node:url";
import ts from "typescript";
import { load } from "./ts.mjs";

const SRC = resolve(dirname(fileURLToPath(import.meta.url)), "../src");
const DIR = "settings/integrations";
const source = (rel) => readFileSync(resolve(SRC, rel), "utf8");

const stub = new Proxy(function () {}, {
  get: (_, k) => (k === Symbol.iterator ? function* () { yield stub; yield stub; } : k === Symbol.toPrimitive ? () => "" : stub),
  apply: () => stub,
  construct: () => stub,
});

/** Imports `src/<rel>.tsx` with no page: its JSX draws nothing, every import stood in for but those named in `real`. */
async function loadTsx(rel, real = {}) {
  const js = ts.transpileModule(source(`${rel}.tsx`), {
    compilerOptions: { target: ts.ScriptTarget.ES2022, module: ts.ModuleKind.ESNext, jsx: ts.JsxEmit.React, jsxFactory: "__h", jsxFragmentFactory: "__F" },
  }).outputText;
  const deps = `__yba_${Math.random().toString(36).slice(2)}`;
  globalThis[deps] = { real, stub };
  const body = js
    .replace(/^import\s+["'][^"']+["'];?\s*$/gm, "")
    .replace(/^import\s+\{([^}]*)\}\s+from\s+["']([^"']+)["'];?\s*$/gm, (_, names, spec) => {
      const list = names.split(",").map((n) => n.trim()).filter(Boolean).map((n) => n.replace(/\s+as\s+/, ": "));
      return `const { ${list.join(", ")} } = new Proxy(globalThis.${deps}.real[${JSON.stringify(spec)}] ?? {}, { get: (t, k) => (k in t ? t[k] : globalThis.${deps}.stub) });`;
    });
  assert.doesNotMatch(body, /^import\s/m, `an import of ${rel} was not stood in for`);
  const out = join(mkdtempSync(join(tmpdir(), "pill-yba-")), `${rel.replaceAll("/", "__")}.mjs`);
  writeFileSync(out, `const __h = () => null; const __F = () => null;\n${body}`);
  return import(pathToFileURL(out).href);
}

const C = await load(`${DIR}/catalog`);
const W = await load(`${DIR}/accessWrite`);
const { BUNDLED_MANIFESTS } = await load(`${DIR}/roster.gen`);
const CAT = C.buildCatalog(BUNDLED_MANIFESTS);
const YB = CAT.find((e) => e.id === "your-browser");
const DIA = CAT.find((e) => e.id === "dia");
const A = await loadTsx(`${DIR}/AccessSheet`, { "./catalog": C, "./accessWrite": W, "../../shell/refusals": { plainWords: (r, f) => r || f } });

const PLACE = { kind: "project", project: "prj_atlas" };
const BRAVE = { id: "prf_brave", integration_id: "your-browser", name: "Brave", capability_tier: "standard" };
const CHROME = { id: "prf_chrome", integration_id: "your-browser", name: "Chrome", capability_tier: "standard" };
const DIA_P = { id: "prf_dia", integration_id: "dia", name: "Dia", capability_tier: "standard" };
const ybBack = { integration: "your-browser", levels: YB.levels, profiles: [BRAVE, CHROME] };
const diaBack = { integration: "dia", levels: DIA.levels, profiles: [DIA_P] };
const diaBare = { integration: "dia", levels: DIA.levels, profiles: [] };
const policies = (o) => (b) => o[b.integration];

/** A `setAccess` that answers each write as `answers` says (by integration, in turn), keeping what it was sent. */
function hub(answers = {}) {
  const sent = [];
  const seen = {};
  const set = async (p) => {
    sent.push(p);
    const list = answers[p.integration_id] ?? [];
    const i = (seen[p.integration_id] = (seen[p.integration_id] ?? -1) + 1);
    const a = list[i] ?? { ok: true, output: {} };
    if (a === "throw") throw new Error("hub gone");
    return a;
  };
  return { sent, set };
}

// ------------------------------------------------------------------ one form for every browser, or none changed

test("Every profile goes to Your Browser, then Dia; both written, nothing put back", async () => {
  assert.ok(YB && DIA, "both are built in");
  const writes = A.wholeWrites(PLACE, [ybBack, diaBack], policies({}), true, "standard");
  const h = hub();
  const r = await W.writeAcross(writes, h.set);
  assert.deepEqual(r, { ok: true });
  assert.deepEqual(h.sent.map((p) => [p.integration_id, p.all_profiles, p.max_capability_tier]), [["your-browser", true, "standard"], ["dia", true, "standard"]]);
  assert.equal(W.acrossSays(r, (x) => x), true);
});

test("Dia refused after Your Browser was written: Your Browser is put back to what it held, and the row says why and that nothing changed", async () => {
  // Atlas held Chrome by name, Read-only, and Brave not at all.
  const had = { place: PLACE, integration_id: "your-browser", all_profiles: false, max_capability_tier: "standard", profiles: [{ profile: CHROME.id, max_capability_tier: "read_only" }] };
  const writes = A.wholeWrites(PLACE, [ybBack, diaBack], policies({ "your-browser": had }), true, "standard");
  const h = hub({ dia: [{ ok: false, reason: "Dia's machine is away" }] });
  const r = await W.writeAcross(writes, h.set);
  assert.deepEqual(r, { ok: false, integration: "dia", reason: "Dia's machine is away", undone: ["your-browser"], kept: [] });
  assert.equal(h.sent.length, 3, "Your Browser, Dia (refused), Your Browser put back");
  assert.deepEqual(h.sent[2], { place: PLACE, integration_id: "your-browser", all_profiles: false, max_capability_tier: "standard", profiles: [{ profile: CHROME.id, max_capability_tier: "read_only" }] });
  assert.equal(W.acrossSays(r, (x) => x), "Dia's machine is away. Nothing changed.");
  assert.equal(W.acrossSays({ ...r, reason: "" }, (x) => x), "Not saved. Nothing changed.", "a reason with no plain words still says something");
});

test("Dia refused where Your Browser had no access before: Your Browser's new grant is taken back to none", async () => {
  const writes = A.wholeWrites(PLACE, [ybBack, diaBack], policies({}), true, "read_only");
  const h = hub({ dia: [{ ok: false, reason: "Not allowed" }] });
  const r = await W.writeAcross(writes, h.set);
  assert.equal(r.ok, false);
  assert.deepEqual(r.undone, ["your-browser"]);
  assert.deepEqual(h.sent.at(-1), { place: PLACE, integration_id: "your-browser", all_profiles: false, max_capability_tier: "standard", profiles: [] }, "no access: nothing named, not the whole");
});

test("a put-back that fails is said, never swallowed: the browsers that kept the change are named as kept", async () => {
  const writes = A.wholeWrites(PLACE, [ybBack, diaBack], policies({}), true, "standard");
  for (const fails of [{ ok: false, reason: "away" }, "throw"]) {
    const h = hub({ "your-browser": [{ ok: true, output: {} }, fails], dia: [{ ok: false, reason: "Dia refused" }] });
    const r = await W.writeAcross(writes, h.set);
    assert.deepEqual(r, { ok: false, integration: "dia", reason: "Dia refused", undone: [], kept: ["your-browser"] });
    assert.equal(W.acrossSays(r, (x) => x), "Dia refused. Some browsers kept the change. Set it again.");
  }
  // The first one refused: nothing to put back, nothing else written.
  const h = hub({ "your-browser": [{ ok: false, reason: "No." }] });
  const r = await W.writeAcross(writes, h.set);
  assert.deepEqual(r, { ok: false, integration: "your-browser", reason: "No.", undone: [], kept: [] });
  assert.equal(h.sent.length, 1);
  assert.equal(W.acrossSays(r, (x) => x), "No. Nothing changed.");
});

test("turning Every profile off keeps each backend's named grants, and puts back its whole form if the other is refused", async () => {
  const whole = { place: PLACE, integration_id: "your-browser", all_profiles: true, max_capability_tier: "standard", profiles: [{ profile: BRAVE.id, max_capability_tier: "read_only" }] };
  const writes = A.wholeWrites(PLACE, [ybBack, diaBack], policies({ "your-browser": whole }), false, "standard");
  assert.deepEqual(writes[0].next.profiles, [{ profile: BRAVE.id, max_capability_tier: "read_only" }], "named grants sent along");
  assert.equal(writes[0].prior.all_profiles, true);
  const h = hub({ dia: [{ ok: false, reason: "x" }] });
  await W.writeAcross(writes, h.set);
  assert.deepEqual(h.sent.at(-1), { place: PLACE, integration_id: "your-browser", all_profiles: true, max_capability_tier: "standard", profiles: [{ profile: BRAVE.id, max_capability_tier: "read_only" }] });
});

// ------------------------------------------------------------------ Every profile given before Dia was connected

test("Every profile on Your Browser before Dia: Brave and Chrome read Standard, Dia No access; changing or revoking one keeps the rest", () => {
  const ybWhole = { place: PLACE, integration_id: "your-browser", all_profiles: true, max_capability_tier: "standard", profiles: [] };
  const yb = A.asNamed(ybWhole, ybBack);
  assert.equal(yb.all_profiles, false, "read as named: one browser changed never turns the whole form off for the others");
  assert.equal(A.namedLevel(yb, BRAVE, YB.levels), "standard");
  assert.equal(A.namedLevel(yb, CHROME, YB.levels), "standard");
  const dia = A.asNamed(undefined, diaBack);
  assert.equal(A.namedLevel(dia, DIA_P, DIA.levels), A.NONE);
  // Chrome lowered to Read-only: Brave stays at Standard, named.
  assert.deepEqual(A.grantsWith(yb, CHROME, "read_only", YB.levels, ybBack.profiles), [{ profile: BRAVE.id, max_capability_tier: "standard" }, { profile: CHROME.id, max_capability_tier: "read_only" }]);
  // Brave revoked: Chrome alone.
  assert.deepEqual(A.grantsWith(yb, BRAVE, A.NONE, YB.levels, ybBack.profiles), [{ profile: CHROME.id, max_capability_tier: "standard" }]);
  // Dia given Standard: its own integration, by name.
  assert.deepEqual(A.grantsWith(dia, DIA_P, "standard", DIA.levels, diaBack.profiles), [{ profile: DIA_P.id, max_capability_tier: "standard" }]);
  // Read-only as the whole form: each browser held to it, never past its own.
  const low = A.asNamed({ ...ybWhole, max_capability_tier: "read_only" }, ybBack);
  assert.equal(A.namedLevel(low, BRAVE, YB.levels), "read_only");
  // A policy that is named already is left as it is.
  const named = { place: PLACE, integration_id: "your-browser", all_profiles: false, profiles: [{ profile: BRAVE.id, max_capability_tier: "read_only" }] };
  assert.equal(A.asNamed(named, ybBack), named);
  assert.equal(A.asNamed(undefined, ybBack), undefined);
});

// ------------------------------------------------------------------ a Dia from before profiles were kept

test("a legacy Dia with no profile is one row: its level read and written as the whole of it", () => {
  assert.equal(A.bareLevel(undefined, diaBare), A.NONE);
  assert.equal(A.bareLevel({ place: PLACE, integration_id: "dia", all_profiles: true, max_capability_tier: "read_only" }, diaBare), "read_only");
  assert.equal(A.bareLevel({ place: PLACE, integration_id: "dia", all_profiles: false, max_capability_tier: "standard" }, diaBare), A.NONE);
  assert.deepEqual(A.bareWrite(PLACE, diaBare, "read_only"), { place: PLACE, integration_id: "dia", all_profiles: true, max_capability_tier: "read_only", profiles: [] });
  assert.deepEqual(A.bareWrite(PLACE, diaBare, "standard"), { place: PLACE, integration_id: "dia", all_profiles: true, max_capability_tier: "standard", profiles: [] });
  assert.deepEqual(A.bareWrite(PLACE, diaBare, A.NONE), { place: PLACE, integration_id: "dia", all_profiles: false, max_capability_tier: "standard", profiles: [] });
  // A level Dia does not offer is held down to one it does, never sent as it is.
  assert.equal(A.bareWrite(PLACE, diaBare, "admin").max_capability_tier, "standard");
  // With Every profile across both, a legacy Dia's whole form is written with the rest, and put back with them.
  const writes = A.wholeWrites(PLACE, [ybBack, diaBare], policies({}), true, "standard");
  assert.deepEqual(writes[1].next, { place: PLACE, integration_id: "dia", all_profiles: true, max_capability_tier: "standard", profiles: [] });
});

test("the sheet writes Every profile through writeAcross, and reads each row through asNamed and bareLevel", () => {
  const sheet = source(`${DIR}/AccessSheet.tsx`);
  assert.match(sheet, /acrossSays\(await writeAcross\(wholeWrites\(props\.place\.place, backs\(\), policyOf, all, max\), setAccess\)/);
  assert.match(sheet, /value=\{namedLevel\(asNamed\(policyOf\(x\(\)\.b\), x\(\)\.b\), x\(\)\.p, off\(\)\)\}/);
  assert.match(sheet, /setProfileAccess\(x\(\)\.b\.integration, props\.place\.place, asNamed\(policyOf\(x\(\)\.b\), x\(\)\.b\), x\(\)\.p,/);
  assert.match(sheet, /value=\{bareLevel\(policyOf\(b\(\)\), b\(\)\)\}/);
  assert.match(sheet, /wroteOf\(await setAccess\(bareWrite\(props\.place\.place, b, v\)\)\)/);
});
