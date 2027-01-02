// A machine's Resource usage page where the hub refuses it (UX-9): a reader who is not the workspace's owner finds
// nothing at its address, and a read refused for good is asked no more, where one that failed for a moment is asked
// again. No page: each module is compiled with its JSX drawn as nothing and its imports stood in for, the few that
// matter given, and the page's own poll is run on a clock of the test's. What the page draws is read as text in
// machine-telemetry-static.test.mjs.

import { test } from "node:test";
import assert from "node:assert/strict";
import { mkdtempSync, readFileSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath, pathToFileURL } from "node:url";
import ts from "typescript";
import { AS_MARKUP, asEnglish } from "./i18n-english.mjs";

const SRC = resolve(dirname(fileURLToPath(import.meta.url)), "../src");

/** Anything: callable, any property, iterable. */
const stub = new Proxy(function () {}, {
  get: (_, k) => (k === Symbol.iterator ? function* () { yield stub; yield stub; } : k === Symbol.toPrimitive ? () => "" : stub),
  apply: () => stub,
  construct: () => stub,
});

/** Imports `src/<rel>.tsx`, every import stood in for by `stub` but what `real` gives (`{ "../sync": { read } }`). */
async function loadTsx(rel, real) {
  const js = ts.transpileModule(asEnglish(readFileSync(resolve(SRC, `${rel}.tsx`), "utf8"), {}, AS_MARKUP), {
    compilerOptions: { target: ts.ScriptTarget.ES2022, module: ts.ModuleKind.ESNext, jsx: ts.JsxEmit.React, jsxFactory: "__h", jsxFragmentFactory: "__F" },
  }).outputText;
  const deps = `__mtr_${Math.random().toString(36).slice(2)}`;
  globalThis[deps] = { real, stub };
  const body = js
    .replace(/^import\s+["'][^"']+["'];?\s*$/gm, "")
    .replace(/^import\s+\{([^}]*)\}\s+from\s+["']([^"']+)["'];?\s*$/gm, (_, names, spec) => {
      const list = names.split(",").map((n) => n.trim()).filter(Boolean).map((n) => n.replace(/\s+as\s+/, ": "));
      return `const { ${list.join(", ")} } = new Proxy(globalThis.${deps}.real[${JSON.stringify(spec)}] ?? {}, { get: (t, k) => (k in t ? t[k] : globalThis.${deps}.stub) });`;
    })
    .replace(/^import\s+(\w+)\s+from\s+["']([^"']+)["'];?\s*$/gm, (_, name) => `const ${name} = globalThis.${deps}.stub;`);
  assert.doesNotMatch(body, /^import\s/m, `an import of ${rel} was not stood in for`);
  const out = join(mkdtempSync(join(tmpdir(), "pill-mtr-")), `${rel.replaceAll("/", "__")}.mjs`);
  writeFileSync(out, `const __h = () => null; const __F = () => null;\n${body}`);
  return import(pathToFileURL(out).href);
}

const str = (v) => (typeof v === "string" ? v : v === null || v === undefined ? "" : String(v));
/** A constant of the hub's own, read from its source: a refusal reworded there fails here. */
const hubSays = (file, name) => {
  const said = new RegExp(`pub const ${name}: &str = "([^"]+)"`).exec(readFileSync(resolve(SRC, "../../../crates", file), "utf8"))?.[1];
  assert.ok(said, `${name} in ${file}`);
  return said;
};
const FILES_RS = readFileSync(resolve(SRC, "../../../crates/hub/src/files.rs"), "utf8");
/** One `files.rs` says in a place of its own. */
const filesSay = (text) => (assert.ok(FILES_RS.includes(`"${text}"`), text), text);

const REFUSED = [
  hubSays("hub/src/registry.rs", "MACHINES_OWNER_ONLY"),
  hubSays("record/src/reduce/direct.rs", "DEVICE_ONLY"),
  filesSay("a machine's telemetry is read by a member or a thread"),
  filesSay("no node {}").replace("{}", "nod_01JD0000000000000000000000"),
  "forbidden",
  "permission denied",
  "not found",
];
const FOR_A_MOMENT = [
  "offline",
  "the line dropped",
  filesSay("the machine said no telemetry"),
  filesSay("the machine answered something else"),
  "the machine could not be sampled yet: retry in a moment",
  "",
];

// ------------------------------------------------------------------ the page's reads

let answer = () => Promise.reject(new Error("no answer set"));
let reads = 0;
/** What the page said of itself, newest last: its signals' values, in the order it makes them. */
let signals = [];
const page = await loadTsx("settings/MachineTelemetry", {
  "solid-js": {
    createSignal: (first) => {
      const held = { value: first };
      signals.push(held);
      return [() => held.value, (v) => (held.value = typeof v === "function" ? v(held.value) : v)];
    },
    createMemo: (fn) => fn,
    createEffect: (compute, apply) => apply(compute()),
    onCleanup: () => {},
  },
  "../sync": { read: () => (reads++, answer()) },
});
/** Lets every answer on its way come in. */
const settled = () => new Promise((done) => setImmediate(done));

/** Opens the page on a machine that is online and lets `polls` polls pass; gives how often it read. */
async function open(t, polls) {
  t.mock.timers.enable({ apis: ["setInterval"] });
  reads = 0;
  signals = [];
  page.MachineTelemetry({ nodeId: "nod_1", online: true });
  await settled();
  for (let i = 0; i < polls; i++) {
    t.mock.timers.tick(page.TELEMETRY_POLL_MS);
    await settled();
  }
  return reads;
}
const shows = (value) => signals.some((s) => s.value === value);

test("a refusal no later read changes is told from a read that failed for a moment", () => {
  for (const why of REFUSED) {
    assert.equal(page.permanentRefusal(new Error(why)), true, why);
    assert.equal(page.permanentRefusal(why), true, why);
  }
  for (const why of FOR_A_MOMENT) assert.equal(page.permanentRefusal(new Error(why)), false, why);
  for (const odd of [undefined, null, 7, {}]) assert.equal(page.permanentRefusal(odd), false);
});

for (const why of REFUSED)
  test(`refused for good, it is asked once and no more, and the page says so: ${why.slice(0, 48)}`, async (t) => {
    answer = () => Promise.reject(new Error(why));
    assert.equal(await open(t, 6), 1);
    assert.ok(shows("stale"), "Unavailable at once, never Checking… for good");
  });

test("refused after it had answered, the figures go and it is asked no more", async (t) => {
  let n = 0;
  const sample = { os: "linux", available: true };
  answer = () => (++n <= 2 ? Promise.resolve(sample) : Promise.reject(new Error(REFUSED[0])));
  assert.equal(await open(t, 6), 3);
  assert.ok(shows("stale") && !shows(sample), "the last sample is never left as if live");
});

test("failed for a moment, it is asked again at every poll, and shows what comes", async (t) => {
  for (const why of FOR_A_MOMENT) {
    answer = () => Promise.reject(new Error(why));
    assert.equal(await open(t, 6), 7, why);
    assert.ok(shows("stale"), why);
    t.mock.timers.reset();
  }
  let n = 0;
  const sample = { os: "linux", available: true };
  answer = () => (++n <= 4 ? Promise.reject(new Error("the line dropped")) : Promise.resolve(sample));
  assert.equal(await open(t, 6), 7);
  assert.ok(shows(sample) && !shows("stale"), "live again");
});

// ------------------------------------------------------------------ its address, opened directly

let features = [];
let member;
const places = await loadTsx("settings/Places", {
  "../ui": { str },
  "@pill/sync": { isMachine: () => true },
  "../features": { hasFeature: (id) => features.includes(id) },
  "./shared": { notFound: () => "Not found" },
  "./areaPage": {
    shared: (make) => { let made; return () => (made ??= make()); },
    titleOf: (rows, loaded, id, loading, name) => { const row = rows.find((r) => r.id === id); return row ? name(row) : loaded ? "Not found" : loading; },
  },
  "../sync": {
    status: () => ({ member: "mem_1", caughtUp: true }),
    useRow: () => () => member,
    useRows: () => () => [{ local_node: "nod_9" }],
    useRowsLoaded: (kind) => ({ rows: () => (kind === "node" ? [{ id: "nod_1", name: "Studio" }] : []), loaded: () => true }),
  },
});
const title = (...path) => places.placesTitle(path);

test("Resource usage is at its address for the owner alone, where the hub offers it", () => {
  const OWNER = { role: "owner" };
  for (const [offered, who, said] of [
    [["machine_resource_usage"], OWNER, "Resource usage"],
    [["machine_resource_usage"], { role: "member" }, "Not found"],
    [["machine_resource_usage"], null, "Not found"],
    // Who reads it is still being read: the area's own word, never Not found for a moment.
    [["machine_resource_usage"], undefined, "Places"],
    [[], OWNER, "Not found"],
    [[], undefined, "Not found"],
  ]) {
    [features, member] = [offered, who];
    assert.equal(title("nod_1", "resource-usage"), said, JSON.stringify([offered, who]));
  }
  // The machine's other pages are as they were, for anyone.
  [features, member] = [[], { role: "member" }];
  assert.deepEqual([title("nod_1"), title("nod_1", "file-access"), title("nod_1", "resource-usage", "x"), title("nod_2", "resource-usage")], ["Studio", "File access", "Not found", "Not found"]);
});
