// Settings → Integrations, Wave B, Surface B (INTEGRATIONS_UNIFIED_SPEC 6.1 to 6.8; rulings 5, 6, 7, 36, 38, 40, 44):
// the sign-in sheet. No page: the sheet's pure parts are read from its sources (a `.tsx` module compiled with its JSX
// and its imports stood in for, the catalog and the types given for real), and what the sheet draws, sends and says is
// read from the source text. The ten kinds each drawn from the manifest with no generic key form; several ways in at
// their thresholds; the inputs, their steps and their links; the sealed field's contract; the extension's rulings; the
// pairing link never drawn; Ruling 36's switch only where the machine can sandbox calls.

import { test } from "node:test";
import assert from "node:assert/strict";
import { existsSync, mkdtempSync, readFileSync, readdirSync, writeFileSync } from "node:fs";
import { createRequire } from "node:module";
import { tmpdir } from "node:os";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath, pathToFileURL } from "node:url";
import ts from "typescript";
import { load, loadMany } from "./ts.mjs";
import { accountFields } from "../tools/gen-integrations-roster.mjs";

const SRC = resolve(dirname(fileURLToPath(import.meta.url)), "../src");
const source = (rel) => readFileSync(resolve(SRC, rel), "utf8");
const DIR = "settings/integrations";
const FILES = ["SetupSheet", "SetupFields", "SetupKinds", "ExtensionPairSetup"].map((f) => `${DIR}/${f}.tsx`);
const SHEET = source(`${DIR}/SetupSheet.tsx`);
const FIELDS = source(`${DIR}/SetupFields.tsx`);
const KINDS = source(`${DIR}/SetupKinds.tsx`);
const EXT = source(`${DIR}/ExtensionPairSetup.tsx`);

/** Anything: callable, any property, iterable. */
const stub = new Proxy(function () {}, {
  get: (_, k) => (k === Symbol.iterator ? function* () { yield stub; yield stub; } : k === Symbol.toPrimitive ? () => "" : stub),
  apply: () => stub,
  construct: () => stub,
});

/** `{expr}` in JSX as `__lazy(() => expr)`: a branch a `Show` leaves out is never run, as in the app. */
const lazyBraces = (ctx) => (file) => {
  const f = ctx.factory;
  const visit = (node) => {
    const n = ts.visitEachChild(node, visit, ctx);
    if (!ts.isJsxExpression(n) || !n.expression) return n;
    const get = f.createArrowFunction(undefined, undefined, [], undefined, undefined, f.createParenthesizedExpression(n.expression));
    return f.updateJsxExpression(n, f.createCallExpression(f.createIdentifier("__lazy"), undefined, [get]));
  };
  return ts.visitNode(file, visit);
};

/**
 * Imports `src/<rel>.tsx` with no page: its JSX draws nothing, every import is `stub` but those named in `real`. Each
 * element made is shown to `globalThis.__wbsSeen` where a test sets it (a control's own handlers, read as made; its
 * children as written, a list's row function among them).
 * `patch` changes the source before it is compiled; `tail` is added to the module's end. `draws`: each element is kept
 * as `{ t, p, kids }`, for `drawn` below to walk, what its JSX says in braces read only when asked, as Solid's is.
 */
async function loadTsx(rel, real = {}, { patch = (s) => s, tail = "", draws = false } = {}) {
  const js = ts.transpileModule(patch(source(`${rel}.tsx`)), {
    compilerOptions: { target: ts.ScriptTarget.ES2022, module: ts.ModuleKind.ESNext, jsx: ts.JsxEmit.React, jsxFactory: "__h", jsxFragmentFactory: "__F" },
    transformers: draws ? { before: [lazyBraces] } : undefined,
  }).outputText;
  const deps = `__wbs_${Math.random().toString(36).slice(2)}`;
  globalThis[deps] = { real, stub };
  const body = js
    .replace(/^import\s+["'][^"']+["'];?\s*$/gm, "")
    .replace(/^import\s+\{([^}]*)\}\s+from\s+["']([^"']+)["'];?\s*$/gm, (_, names, spec) => {
      const list = names.split(",").map((n) => n.trim()).filter(Boolean).map((n) => n.replace(/\s+as\s+/, ": "));
      return `const { ${list.join(", ")} } = new Proxy(globalThis.${deps}.real[${JSON.stringify(spec)}] ?? {}, { get: (t, k) => (k in t ? t[k] : globalThis.${deps}.stub) });`;
    });
  assert.doesNotMatch(body, /^import\s/m, `an import of ${rel} was not stood in for`);
  const out = join(mkdtempSync(join(tmpdir(), "pill-wbs-")), `${rel.replaceAll("/", "__")}.mjs`);
  const h = draws
    ? "const __lazy = (get) => ({ __lazy: get }); const __F = Symbol.for('wbs.fragment'); const __h = (t, p, ...kids) => ({ t, p: p ?? {}, kids });"
    : "const __h = (t, p, ...kids) => (globalThis.__wbsSeen?.(t, p, kids), null); const __F = () => null;";
  writeFileSync(out, `${h}\n${body}\n${tail}`);
  return import(pathToFileURL(out).href);
}

const C = await load(`${DIR}/catalog`);
const T = await load(`${DIR}/types`);
const { BUNDLED_MANIFESTS } = await load(`${DIR}/roster.gen`);
const CAT = C.buildCatalog(BUNDLED_MANIFESTS);
const byId = (id) => CAT.find((e) => e.id === id);
/** A shipped manifest's entry, one held back from the catalog too (`HIDDEN_CATALOG_IDS`): its form is still kept. */
const shipped = (id) => C.toEntry(BUNDLED_MANIFESTS.find((m) => m.folder === id));
const real = { "./catalog": C, "./types": T, "./browserPick": await load(`${DIR}/browserPick`) };
/** No sign-in already on the machine: the sheet as it is without one (integrations-local-adopt.test.mjs has its own). */
const NO_ADOPT = { useLocalAdopt: () => ({ found: () => null, running: () => false, press: () => {}, Panel: () => null }) };
const F = await loadTsx(`${DIR}/SetupFields`, real);
const S = await loadTsx(`${DIR}/SetupSheet`, real);
const K = await loadTsx(`${DIR}/SetupKinds`, real);
const X = await loadTsx(`${DIR}/ExtensionPairSetup`, real);
/** api.ts's own word for a program that said no more than its exit code. */
const BARE = /const BARE_EXIT = (\/.+\/[a-z]*);/.exec(source(`${DIR}/api.ts`))?.[1];
assert.ok(BARE, "api.ts says what a bare exit code reads as");
const BARE_EXIT_OF = (reason) => !reason.trim() || (0, eval)(BARE).test(reason.trim());
/** And for one that was killed. */
const SIGNAL = /const BARE_SIGNAL = (\/.+\/[a-z]*);/.exec(source(`${DIR}/api.ts`))?.[1];
assert.ok(SIGNAL, "api.ts says what a killed program reads as");
const KILLED_OF = (reason) => (0, eval)(SIGNAL).test(reason.trim());

// ------------------------------------------------------------------ the ten kinds

test("every one of the ten kinds is drawn by a kind of its own, with no default that falls back to a key form", () => {
  const body = KINDS.slice(KINDS.indexOf("export function KindBody"), KINDS.indexOf("const working"));
  for (const k of T.AUTH_KINDS) assert.match(body, new RegExp(`case "${k}":\\s*\\n\\s*return <`), `${k} has its own case`);
  assert.equal((body.match(/case "/g) ?? []).length, T.AUTH_KINDS.length, "one case each, no more");
  assert.doesNotMatch(body, /default\s*:/, "no default fallthrough");
  assert.match(body, /case "extension_pair":\s*\n\s*return <ExtensionPairSetup/);
  // A flow the catalog does not know is read as the catalog reads it, never as a key.
  assert.equal(S.kindOf({ flow: "api_key_guided" }), "api_key_guided");
  assert.equal(S.kindOf({ flow: "something_new" }), "none");
  assert.equal(S.kindOf(undefined), "none");
});

test("no generic token fallback: a key field is drawn only from the manifest's secrets", () => {
  for (const f of FILES) {
    const s = source(f);
    assert.doesNotMatch(s, /"API key"|"Token"|"Access token"|Paste your (API )?key/, `${f} names no key the manifest did not`);
  }
  // A key sign-in with no inputs is "Connect" and "Can do", not a field.
  assert.match(KINDS, /label: f\.has \? "Test and connect" : "Connect"/);
});

test("the primaries and the waits each kind says (6.2, the state matrix)", () => {
  for (const w of ['"Continue in browser"', "`Open ${who}`", '"Get a new code"', "`Continue to ${who}`", '"Open sign-in window"', '"Show a new code"', '"Test and connect"', '"Sign in again"', '"Sign in"', '"Add"', '"Connect"', '"Check again"'])
    assert.ok(KINDS.includes(w), `${w} is a primary or plain action`);
  for (const w of ["This code ran out.", "The code stopped refreshing.", "Copy code", "Code copied", ", so Pill cannot inspect its code.", "Your session is kept there, encrypted. The key never leaves that machine.", "Stop waiting"])
    assert.ok(KINDS.includes(w), w);
  assert.match(KINDS, /class="um-int-code" role="group" aria-label=\{link \? `Phrase for \$\{x\.entry\.name\}` : `Code for \$\{x\.entry\.name\}`\}/);
  assert.match(KINDS, /class="um-int-code-v"/);
  assert.match(KINDS, /class="um-int-clock"/);
  assert.match(KINDS, /class="um-int-qr"/);
  assert.doesNotMatch(KINDS, /<TierChip/, "no tier chip on a sheet: the vendor's server is said in words");
  assert.match(KINDS, /<Apart entry=\{x\.entry\}/, "Web Browser's `instead` through Apart");
});

test("the owner's step runs as the hub's wire has it: login for a sign-in, probe for a machine's settings", () => {
  for (const k of ["OauthKind", "DeviceKind", "VaultKind", "BrowserKind", "QrKind"]) {
    const body = KINDS.slice(KINDS.indexOf(`function ${k}`), KINDS.indexOf("\nfunction ", KINDS.indexOf(`function ${k}`) + 10));
    assert.match(body, /step: "login"/, `${k} runs login`);
  }
  // The program's own browser sign-in is read while it waits, so its page is there to open again (§15.3).
  const oauth = KINDS.slice(KINDS.indexOf("function OauthKind"), KINDS.indexOf("\nfunction ", KINDS.indexOf("function OauthKind") + 10));
  assert.match(oauth, /x\.run\(\{ step: "login", stream: true,/);
  assert.match(oauth, /label: "Open the page again"/);
  // Bridge 2: a hosted MCP server's sign-in is the hub's own, never a step on a machine.
  const remote = KINDS.slice(KINDS.indexOf("function RemoteKind"), KINDS.indexOf("\nfunction ", KINDS.indexOf("function RemoteKind") + 10));
  assert.doesNotMatch(remote, /step: "login"|ownerStep\(|x\.run\(/, "RemoteKind runs nothing on a machine");
  assert.match(remote, /remoteMcpOauthStart\(/);
  assert.match(remote, /let secrets: Record<string, string> \| undefined = f\.secrets\(\);\n\s+f\.clear\(\);\n\s+try \{/, "the sealed field is read and emptied as Continue is pressed, before the stage takes it away");
  assert.match(KINDS, /step: "probe"/);
  assert.match(SHEET, /readStepOutput\(s\.output\)/);
  assert.match(SHEET, /profileTest\(e\.id, id, host\(\)\)/, "then the profile is tested");
  assert.match(SHEET, /const install = async \(at = host\(\)\)[\s\S]{0,120}installCall\(e\.id, at\)/, "the tool is added before it connects");
});

test("addresses outside Pill open only in a new tab, only where they are https", () => {
  assert.match(FIELDS, /if \(u\.protocol !== "https:"\) return false;/);
  assert.match(FIELDS, /window\.open\(u\.href, "_blank", "noopener,noreferrer"\)/);
  for (const f of FILES) {
    const s = source(f);
    const opens = s.match(/window\.open\(/g) ?? [];
    assert.ok(opens.length <= (f.endsWith("SetupFields.tsx") ? 1 : 0), `${f} opens addresses only through openOut`);
  }
});

// ------------------------------------------------------------------ QR (rulings 6) and a machine's settings (ruling 7)

test("a QR drawn in text is read back into modules, and a dark terminal's code is turned over", () => {
  const art = ["█▀▀█", "█▄▄█"].join("\n");
  // Its edge is all ink, so it was printed for a dark terminal: it is turned over.
  assert.deepEqual(K.artMatrix(art), [
    [false, false, false, false],
    [false, true, true, false],
    [false, true, true, false],
    [false, false, false, false],
  ]);
  assert.deepEqual(K.artMatrix(["▄▄", "  "].join("\n")), [[false, false], [true, true]], "a light edge is kept as it is");
  assert.equal(K.artMatrix("no code here").length, 0, "lines with no blocks are not a code");
  const svg = K.artSvg(["▄▄", "▀▀"].join("\n"), 'QR <code> "x"');
  assert.match(svg, /^<svg /);
  assert.doesNotMatch(svg, /<code>|"x"/, "the label is escaped");
  assert.match(KINDS, /qrSvg\(props\.qr, \{ label: props\.label \}\)/, "a QR's text goes through src/qr.ts");
  // Ruling 6 on a phone: one sentence before a code shows, and the copy under the plate once one does.
  assert.ok(KINDS.includes("`Open this on another screen to scan the QR code with ${app}.`"), "Ruling 6 on a phone, before");
  assert.ok(KINDS.includes("`Open this on another screen to scan with ${app}`"), "Ruling 6 on a phone, under the plate");
});

test("a machine's settings: words for each, its state from the probe, and words where there is no screen (Ruling 7)", () => {
  assert.deepEqual(K.permWords("full_disk_access"), { name: "Full Disk Access", pane: "Privacy & Security, Full Disk Access" });
  assert.equal(K.permWords("files_and_folders").name, "Files and folders");
  const ids = ["full_disk_access", "automation"];
  assert.deepEqual(K.readChecks('{"permissions":{"full_disk_access":true,"automation":false}}', ids), { full_disk_access: true, automation: false });
  assert.deepEqual(K.readChecks('{"checks":[{"id":"automation","ok":true}]}', ids), { automation: true });
  assert.deepEqual(K.readChecks('{"full_disk_access":"granted"}', ids), { full_disk_access: true });
  assert.equal(K.readChecks("not json", ids), null);
  assert.ok(KINDS.includes("Change this on ${x.hostName()} itself, then check again."));
  assert.match(KINDS, /disabled: !ready\(\)/, "Connect stays off until all are allowed");
});

test("#25712: a tool not on the machine yet is named, never read as permissions not allowed", () => {
  for (const r of ["pill-dia-mcp is not installed on this machine", "imsg is not installed on this machine", "Dia Browser is not installed on that machine", "iMessage Is Not Installed On That Machine"])
    assert.equal(K.isNotInstalledReason(r), true, r);
  for (const r of ["its check did not pass", "Not authorized to send Apple events", "it is not installed here", "", undefined])
    assert.equal(K.isNotInstalledReason(r), false, String(r));
});

test("#25712: what LocalKind draws while the tool is missing, and that only its button installs (behavior: the runtime tests below)", () => {
  const at = KINDS.indexOf("function LocalKind");
  const body = KINDS.slice(at, KINDS.indexOf("\nfunction ", at + 10) === -1 ? undefined : KINDS.indexOf("\nfunction ", at + 10));
  // Consent first: the effect checks the machine and never installs; the one call is the button's.
  const effect = body.slice(body.indexOf("createEffect("), body.indexOf("onCleanup("));
  assert.ok(effect.length > 0, "the effect is found");
  assert.doesNotMatch(effect, /installAndCheck|x\.install\(/, "never installed on open or on a switch of machine");
  assert.equal((body.match(/installAndCheck\(\)/g) ?? []).length, 1, "installAndCheck runs from the button alone");
  // Truthful structured values while it is missing, never "Not allowed yet" or the System Settings words.
  for (const w of ['value="Not installed"', '"Install first"', "`Tool on ${x.hostName()}`", "`Install ${name} on ${x.hostName()} to check its permissions.`", '<Wait label="Installing">', "`Installing ${name} on ${x.hostName()}.`", '"its check did not pass"'])
    assert.ok(body.includes(w), w);
  assert.ok(body.indexOf("if (notInstalled())") < body.indexOf("Allow each one in System Settings."), "no System Settings words while it is missing");
});

// ------------------------------------------------------------------ #25712 Review 1 P1-1: LocalKind on the real runtime
// Solid's own reactive core runs LocalKind, as the app does: "solid-js" in Node resolves its server build, whose
// effects never call back, so the browser build (dist/solid.js, the app's) is taken by its file. The sheet (`x`) is a
// stand-in whose machine reads a heartbeat, as `useMachines()`'s health does every few seconds; the machine's probe and
// the install answer only when a test says so.
const SOLID = await import(pathToFileURL(join(dirname(createRequire(import.meta.url).resolve("solid-js")), "solid.js")).href);
let ownerStepNow = async () => ({ ok: false, reason: "" });
let openPaneNow = async () => ({ ok: true, output: { ok: true } });
let nativeNow = false;
const PERMISSION = await load("kit/permission");
let phoneNow = false;
const KR = await loadTsx(`${DIR}/SetupKinds`, { ...real, "solid-js": SOLID, "../../kit": { phone: () => phoneNow }, "../../kit/permission": PERMISSION, "../../features": { hasFeature: (id) => id === "macos_native_permissions" && nativeNow }, "./api": { ownerStep: (a) => ownerStepNow(a), openPrivacyPane: (i, n, p) => openPaneNow(i, n, p) } });
/** The kinds with the fields' own `openOut`, so what a press opens is read from the window. */
const KO = await loadTsx(`${DIR}/SetupKinds`, { ...real, "solid-js": SOLID, "./SetupFields": F }, { tail: "export { OauthKind };" });
const NOT_THERE = { ok: false, reason: "pill-dia-mcp is not installed on this machine" };
const ALLOWED = { ok: true, output: { ok: true, stdout: '{"permissions":{"automation":true}}' } };

function localRig({ native = false, ids = ["automation"], os = "macOS", screen = true, here = true, kind = KR.LocalKind } = {}) {
  const { createRoot, createSignal } = SOLID;
  const r = { probes: [], opened: [], installs: [], said: [], stages: [], parts: null };
  nativeNow = native;
  openPaneNow = (integration, node, pane) => new Promise((done) => r.opened.push({ integration, node, pane, done }));
  let gen = 0;
  const [stage, setStage] = createSignal("idle");
  const [host, setHost] = createSignal("mac-a");
  const [beat, setBeat] = createSignal(0);
  ownerStepNow = (a) => new Promise((done) => r.probes.push({ node: a.node, step: a.step, ask: a.ask, done }));
  const x = {
    entry: { id: "dev.pill.dia", name: "Dia Browser", local: true },
    way: { os_permissions: ids },
    again: undefined,
    stage,
    why: () => "",
    to: (s, w = "") => {
      gen++;
      r.stages.push([s, w]);
      setStage(s);
    },
    host: () => (beat(), host()),
    hostName: () => (host() === "mac-a" ? "MacBook" : "Mac mini"),
    machine: () => (beat(), { screen, os }),
    here: () => here,
    say: (t) => r.said.push(t),
    use: (p) => (r.parts = p),
    Can: () => null,
    install: () => new Promise((done) => r.installs.push({ node: host(), done })),
    words: (reason, fallback) => reason || fallback,
    toolWords: (reason, fallback) => reason || fallback,
    detailsOf: () => "",
    run: async () => {},
    live: (g) => g === gen,
    gen: () => gen,
  };
  createRoot((dispose) => {
    r.dispose = dispose;
    kind({ x });
  });
  r.settle = async () => {
    for (let i = 0; i < 6; i++) {
      SOLID.flush();
      await new Promise((done) => setTimeout(done, 0));
    }
    SOLID.flush();
  };
  r.heartbeat = async (n = 3) => {
    for (let i = 0; i < n; i++) {
      setBeat((b) => b + 1);
      await r.settle();
    }
  };
  r.switchTo = async (h) => {
    setHost(h);
    await r.settle();
  };
  r.act = () => r.parts.act();
  r.alt = () => r.parts.alt();
  r.press = async (a) => {
    a.on();
    await r.settle();
  };
  return r;
}

/** Runs a scenario on a fresh rig, and always ends its root (and with it the 5s poll). */
async function onRig(fn, opts) {
  const r = localRig(opts);
  try {
    await r.settle();
    await fn(r);
  } finally {
    r.dispose?.();
  }
}

/** A fresh rig whose first probe has answered that the tool is not there. */
async function missing(r) {
  assert.equal(r.probes.length, 1, "the sheet checks its machine once on open (effects run: the client build)");
  r.probes[0].done(NOT_THERE);
  await r.settle();
  assert.equal(r.act()?.label, "Install & check");
  assert.ok(!r.act().disabled, "Install & check is never disabled");
}

test("#25712 P1-1 A: a heartbeat while the tool is missing keeps Not installed and asks the machine nothing", async () => {
  await onRig(async (r) => {
    await missing(r);
    await r.heartbeat();
    assert.equal(r.act()?.label, "Install & check", "still Install & check, never a disabled Connect");
    assert.equal(r.alt()?.label, "Check again");
    assert.equal(r.probes.length, 1, "no probe from a heartbeat");
  });
});

test("#25712 P1-1 B: a heartbeat mid-install keeps it installing, then its failure or its success is said", async () => {
  await onRig(async (r) => {
    await missing(r);
    await r.press(r.act());
    assert.equal(r.installs.length, 1);
    assert.equal(r.act(), null, "no primary while it installs");
    await r.heartbeat();
    assert.equal(r.act(), null, "still installing after a heartbeat");
    r.installs[0].done("Dia Browser could not be added to MacBook.");
    await r.settle();
    assert.deepEqual(r.stages.at(-1), ["failed", "Dia Browser could not be added to MacBook."], "the failure is said");
    assert.equal(r.act()?.label, "Install & check", "and it can be tried again");
  });
  await onRig(async (r) => {
    await missing(r);
    await r.press(r.act());
    await r.heartbeat();
    r.installs[0].done("");
    await r.settle();
    assert.ok(r.said.includes("Dia Browser installed on MacBook. Checking permissions."));
    assert.equal(r.probes.length, 2, "the check after the install runs");
    r.probes[1].done(ALLOWED);
    await r.settle();
    assert.equal(r.act()?.label, "Connect");
    assert.ok(!r.act().disabled, "Connect once every permission is allowed");
    assert.ok(r.said.includes("Automation, allowed"));
  });
});

test("#25712 P1-1 C: a retry after a failed install keeps its check, and still missing is said once", async () => {
  await onRig(async (r) => {
    await missing(r);
    await r.press(r.act());
    r.installs[0].done("Dia Browser could not be added to MacBook.");
    await r.settle();
    await r.press(r.act());
    r.installs[1].done("");
    await r.settle();
    assert.deepEqual(r.stages.at(-1), ["idle", ""], "the failed install's fault is cleared");
    assert.equal(r.probes.length, 2, "the check after the install is not dropped by the stage turning idle");
    r.probes[1].done(NOT_THERE);
    await r.settle();
    const still = "Dia Browser was installed, but still could not be found on MacBook.";
    assert.deepEqual(r.stages.at(-1), ["failed", still]);
    assert.equal(r.stages.filter(([, w]) => w === still).length, 1, "said once");
    await r.heartbeat();
    assert.equal(r.probes.length, 2, "and never checked again in a loop");
    assert.equal(r.act()?.label, "Install & check");
  });
});

test("#25712 P1-1 D: a heartbeat while all is allowed keeps Connect on and says nothing again", async () => {
  await onRig(async (r) => {
    r.probes[0].done(ALLOWED);
    await r.settle();
    assert.equal(r.act()?.label, "Connect");
    assert.ok(!r.act().disabled);
    assert.deepEqual(r.said, ["Automation, allowed"]);
    await r.heartbeat(4);
    assert.ok(!r.act().disabled, "Connect stays on");
    assert.deepEqual(r.said, ["Automation, allowed"], "no allowed said again");
    assert.equal(r.probes.length, 1);
  });
});

test("#25712 P1-1 E: another machine mid-install starts over, drops the last one's answers, and checks the new one at once", async () => {
  await onRig(async (r) => {
    await missing(r);
    await r.press(r.act());
    await r.switchTo("mac-b");
    assert.equal(r.probes.length, 2);
    assert.equal(r.probes[1].node, "mac-b", "the new machine is checked at once");
    assert.equal(r.act()?.label, "Connect", "nothing found yet of the new machine");
    assert.ok(r.act().disabled);
    r.installs[0].done("");
    await r.settle();
    assert.ok(!r.said.some((t) => /installed on/.test(t)), "the last machine's install says nothing");
    assert.equal(r.probes.length, 2, "and checks nothing");
    r.probes[1].done(NOT_THERE);
    await r.settle();
    assert.equal(r.act()?.label, "Install & check", "the new machine's own answer stands");
    assert.deepEqual(r.stages, [], "no failure from either");
  });
  // M4: a probe of the last machine still in flight never holds up the new machine's.
  await onRig(async (r) => {
    await r.switchTo("mac-b");
    assert.deepEqual(r.probes.map((p) => p.node), ["mac-a", "mac-b"]);
    r.probes[0].done(NOT_THERE);
    await r.settle();
    assert.equal(r.act()?.label, "Connect", "the last machine's late answer is dropped");
    r.probes[1].done(ALLOWED);
    await r.settle();
    assert.ok(!r.act().disabled);
  });
});

test("Review 2 m1: a check that failed for a reason of its own leaves a permission Unchecked; only macOS's refusal says Not allowed yet", async () => {
  // The list's row function, as LocalKind made it: called again, it draws the row as it stands now.
  let row;
  globalThis.__wbsSeen = (t, p, kids) => void (t === SOLID.For && p?.each?.[0] === "automation" && (row = kids[0]));
  try {
    await onRig(async (r) => {
      assert.equal(typeof row, "function", "the permissions' rows are found");
      const said = () => {
        let value;
        const was = globalThis.__wbsSeen;
        globalThis.__wbsSeen = (_, p) => void (p && "value" in p && (value = p.value));
        row("automation");
        globalThis.__wbsSeen = was;
        return value;
      };
      const answer = async (a) => {
        r.probes.at(-1).done(a);
        await r.settle();
      };
      const again = async () => {
        const n = r.probes.length;
        await r.press(r.act());
        assert.equal(r.probes.length, n + 1, "Check again asks the machine again");
      };
      assert.equal(said(), undefined, "nothing said of it before the first answer");
      for (const reason of ["its test timed out after 30s", "Dia Browser is not running. Open Dia and retry.", "its check did not pass", "Messages has no history on this Mac: open Messages, sign in with your Apple Account, then check again"]) {
        await answer({ ok: false, reason });
        assert.equal(said(), "Unchecked", reason);
        assert.equal(r.act()?.label, "Check again");
        await again();
      }
      for (const reason of ["Pill needs permission to control Notes: open System Settings \u203a Privacy & Security \u203a Automation, turn on Notes under Pill, then check again", "Not authorized to send Apple events to Notes. (-1743)"]) {
        await answer({ ok: false, reason });
        assert.equal(said(), "Not allowed yet", reason);
        await again();
      }
      // Refused, then a check that never got so far: no longer known.
      await answer({ ok: false, reason: "its test timed out after 30s" });
      assert.equal(said(), "Unchecked", "the last check's word");
      await again();
      await answer({ ok: true, output: { ok: true, stdout: '{"permissions":{"automation":false}}' } });
      assert.equal(said(), "Not allowed yet", "a check that passed and says no");
    });
  } finally {
    delete globalThis.__wbsSeen;
  }
  // The node's own list of macOS's refusals (local_permission.rs `REFUSED`), word for word.
  const rust = readFileSync(resolve(SRC, "../../../crates/node/src/integrations/local_permission.rs"), "utf8");
  const refused = [...rust.slice(rust.indexOf("const REFUSED"), rust.indexOf("];", rust.indexOf("const REFUSED"))).matchAll(/"([^"]+)"/g)].map((m) => m[1]);
  assert.ok(refused.length > 10, "the list is found");
  for (const w of refused) assert.equal(K.isPermissionReason(`its test failed: ${w}`), true, w);
  for (const w of ["permission denied: ~/.config/x", "its test timed out after 30s", undefined]) assert.equal(K.isPermissionReason(w), false, String(w));
});

test("#25712 M3: a check that never reached the machine leaves what was found as it was", async () => {
  await onRig(async (r) => {
    await missing(r);
    await r.press(r.alt());
    assert.equal(r.probes.length, 2);
    r.probes[1].done({ ok: false, reason: "" });
    await r.settle();
    assert.equal(r.act()?.label, "Install & check", "still not installed");
    assert.deepEqual(r.stages, []);
  });
  assert.match(KINDS, /<FaultNote text=\{probeError\(\)\} details=\{x\.detailsOf\(probeError\(\)\)\} \/>/, "M1: a failed check reads as a fault");
});

// ------------------------------------------------------------------ Wave 4C: macOS asked by Pill Node, its settings opened

/** The node's own refusals (`guidance_for`, local_permission.rs), and what the row says to do about each. */
const SAID = {
  calendars: ["Pill Node needs full access to your calendars: open System Settings \u203a Privacy & Security \u203a Calendars, set Pill Node to Full Access (not Add Events Only), then check again", "Set Pill Node to Full Access"],
  reminders: ["Pill Node needs access to your reminders: open System Settings \u203a Privacy & Security \u203a Reminders, turn on Pill Node (Full Access), then check again", "Turn on Pill Node (Full Access)"],
  full_disk_access: ["Pill Node needs Full Disk Access to read your messages: open System Settings \u203a Privacy & Security \u203a Full Disk Access, turn on Pill Node, then check again", "Turn on Pill Node to read your messages"],
  automation: ["Pill Node needs permission to control Notes: open System Settings \u203a Privacy & Security \u203a Automation, turn on Notes under Pill Node, then check again", "Turn on Notes under Pill Node"],
};
const PRIVACY = (pane) => `Pill Node needs access: open System Settings \u203a Privacy & Security \u203a ${pane}, turn on Pill Node, then check again`;
const NOT_ASKED = "Pill Node has not asked for access to your calendars yet: check again from its setup, then choose Allow on this Mac's screen";
/** The same words from a node inside Pill.app, which macOS lists as Pill (`os_alerts::host_app`). */
const inPillApp = (words) => words.replaceAll("Pill Node", "Pill");
const OPEN = "Open Privacy & Security";

test("Wave 4C: the pane opened is the one the machine says was refused, else the first permission not allowed that has one", () => {
  assert.equal(K.deniedPane(PRIVACY("Reminders"), ["reminders"], {}), "reminders");
  assert.equal(K.deniedPane(PRIVACY("Automation"), ["reminders"], {}), undefined, "a pane the integration does not ask for: the hub would refuse it");
  assert.equal(K.deniedPane("macOS restricts access to reminders on this Mac (Screen Time or a device profile): lift the restriction, then check again", ["reminders"], {}), undefined, "no switch there lifts a restriction");
  assert.equal(K.deniedPane(PRIVACY("Automation"), ["full_disk_access", "automation"], {}), "automation");
  assert.equal(K.deniedPane(PRIVACY("Full Disk Access"), ["full_disk_access", "automation"], {}), "full_disk_access");
  assert.equal(K.deniedPane(PRIVACY("Calendars"), ["calendars"], {}), "calendars");
  assert.equal(K.deniedPane("Not authorized to send Apple events (-1743)", ["full_disk_access", "automation"], { full_disk_access: true }), "automation");
  assert.equal(K.deniedPane("access denied", ["calendars"], {}), "calendars");
  assert.equal(K.deniedPane("access denied", ["camera", "constructor"], {}), undefined, "no pane of the closed list");
  assert.equal(K.deniedPane(undefined, ["calendars"], { calendars: true }), undefined, "nothing refused");
  // The hub's closed list, word for word.
  const rust = readFileSync(resolve(SRC, "../../../crates/proto/src/integrations_exec.rs"), "utf8");
  const at = rust.indexOf("pub enum LocalPermissionPane {");
  const panes = [...rust.slice(at, rust.indexOf("\n}", at)).matchAll(/^    ([A-Z]\w+),$/gm)].map((m) => m[1].replace(/(?<!^)([A-Z])/g, "_$1").toLowerCase()).filter((p) => p !== "unknown");
  for (const p of panes) assert.equal(K.deniedPane("", [p], {}), p, p);
  assert.deepEqual(panes.sort(), ["automation", "calendars", "full_disk_access", "reminders"]);
  // The node's own words for a question macOS has not put yet.
  for (const as of [(words) => words, inPillApp]) {
    assert.equal(K.isNotAskedReason(as(NOT_ASKED)), true, as(NOT_ASKED));
    assert.equal(K.isNotAskedReason(as(PRIVACY("Calendars"))), false);
    assert.equal(K.deniedPane(as(PRIVACY("Calendars")), ["calendars"], {}), "calendars");
  }
  assert.match(readFileSync(resolve(SRC, "../../../crates/node/src/integrations/local_permission.rs"), "utf8"), /format!\("\{host\} \{LOCAL_PERMISSION_NOT_ASKED\} \{what\} yet: /);
  assert.match(rust, /pub const LOCAL_PERMISSION_NOT_ASKED: &str = "has not asked for";/);
});

/** Each permission's row as it stands now: its line, its word, and whether the word stands. */
function rowsOf(row, ids) {
  const was = globalThis.__wbsSeen;
  try {
    return ids.map((id) => {
      const said = {};
      globalThis.__wbsSeen = (_, p) => {
        if (!p) return;
        if ("word" in p) Object.assign(said, { word: p.word, stands: p.stands === true, fault: !!p.fault });
        else if ("value" in p) Object.assign(said, { line: p.line, ...(p.value ? { word: p.value } : {}) });
      };
      row(id);
      return [id, said.word, said.line, !!said.stands, !!said.fault];
    });
  } finally {
    globalThis.__wbsSeen = was;
  }
}
/** A rig with the rows' own function in hand, as LocalKind made it. */
async function onRows(ids, fn, opts = {}) {
  let row;
  globalThis.__wbsSeen = (t, p, kids) => void (t === SOLID.For && p?.each === ids && (row = kids[0]));
  try {
    await onRig(async (r) => {
      assert.equal(typeof row, "function", "the permissions' rows are found");
      await fn(r, () => rowsOf(row, ids));
    }, { native: true, ids, ...opts });
  } finally {
    delete globalThis.__wbsSeen;
  }
}

test("Wave 4C polish M1: each refusal is one step on its row, read from the machine's own words", async () => {
  const rust = readFileSync(resolve(SRC, "../../../crates/node/src/integrations/local_permission.rs"), "utf8");
  for (const [pane, [said, step]] of Object.entries(SAID)) {
    assert.equal(K.refusalStep(said), step, pane);
    // The words are the node's: its tail after the pane, with its names put in.
    const tail = said.slice(said.lastIndexOf("\u203a")).replace(/^\u203a [^,]+/, "{at}").replaceAll("Pill Node", "{host}").replaceAll("Notes", "{app}");
    assert.ok(rust.includes(tail), `${pane}: ${tail}`);
    // By either app a node runs in: PillNode.app is Pill Node, Pill.app Pill.
    assert.equal(K.refusalStep(inPillApp(said)), inPillApp(step), `${pane}, in Pill.app`);
    assert.ok(!inPillApp(step).includes("Pill Node") && inPillApp(step).includes("Pill"), inPillApp(step));
    for (const [reason, line] of [[said, step], [inPillApp(said), inPillApp(step)]]) {
      await onRows([pane], async (r, rows) => {
        r.probes[0].done({ ok: false, reason });
        await r.settle();
        assert.deepEqual(rows(), [[pane, "Needs access", line, true, false]], "needed, in the name's weight, never red");
      });
    }
  }
  for (const none of ["Not authorized to send Apple events to Notes. (-1743)", "its test timed out after 30s", "macOS restricts access to calendars on this Mac (Screen Time or a device profile): lift the restriction, then check again", "", undefined])
    assert.equal(K.refusalStep(none), "", String(none));
  const body = KINDS.slice(KINDS.indexOf("export function LocalKind"));
  assert.match(body, /probeError\(\) && !step\(\) && x\.stage\(\) !== "failed"/, "the red note stands only where no row says what to do");
});

test("Wave 4C polish M2: only the permission macOS refused needs access; one beside it was not looked at", async () => {
  await onRows(["full_disk_access", "automation"], async (r, rows) => {
    r.probes[0].done({ ok: false, reason: SAID.full_disk_access[0] });
    await r.settle();
    assert.deepEqual(rows(), [
      ["full_disk_access", "Needs access", SAID.full_disk_access[1], true, false],
      ["automation", "Unchecked", undefined, false, false],
    ]);
  });
  // A hub that does not offer the settings: as it was.
  await onRows(["full_disk_access"], async (r, rows) => {
    r.probes[0].done({ ok: false, reason: SAID.full_disk_access[0] });
    await r.settle();
    assert.deepEqual(rows(), [["full_disk_access", "Not allowed yet", "Privacy & Security, Full Disk Access", false, false]]);
  }, { native: false });
});

test("Wave 4C polish M4: not asked yet names no pane, on a hub that offers the settings and one that does not", async () => {
  for (const native of [true, false])
    await onRows(["calendars"], async (r, rows) => {
      r.probes[0].done({ ok: false, reason: NOT_ASKED });
      await r.settle();
      assert.deepEqual(rows(), [["calendars", "Not asked yet", undefined, false, false]], `native ${native}`);
      assert.equal(r.act()?.label, "Allow access", "and never a fault or Connect held off");
      assert.equal(r.alt(), null);
    }, { native });
});

test("Wave 4C polish M5 to M7: where it opens, one note, a sheet that stays put, and a phone's foot of two", async () => {
  const body = KINDS.slice(KINDS.indexOf("export function LocalKind"));
  assert.match(body, /if \(notAsked\(\)\) return asking\(\) \|\| x\.here\(\) \? "" : `macOS will ask on \$\{x\.hostName\(\)\}\.`;/);
  assert.match(body, /: x\.here\(\) \? "" : `Opens System Settings on \$\{x\.hostName\(\)\}\.`;/);
  assert.match(body, /`On \$\{x\.hostName\(\)\}: System Settings \u203a Privacy & Security \u203a \$\{permWords\(pane\(\)!\)\.name\}`/);
  assert.equal((body.match(/<FaultNote /g) ?? []).length, 2, "the settings' or the check's");
  assert.match(body, /when=\{paneError\(\) && pane\(\)\}\s*fallback=/, "one at a time");
  assert.match(body, /checking\(\) && !installing\(\) && \(asking\(\) \|\| !\(answered\(\) \|\| notAsked\(\) \|\| probeError\(\)\)\)/, "no line that comes and goes at each 5s look");
  try {
    for (const [phone, reason, two] of [[true, SAID.calendars[0], true], [false, SAID.calendars[0], false], [true, NOT_ASKED, false], [true, "its test timed out after 30s", false]]) {
      phoneNow = phone;
      await onRig(async (r) => {
        r.probes[0].done({ ok: false, reason });
        await r.settle();
        assert.equal(r.parts.replacesCancel(), two, `${phone} ${reason}`);
      }, { native: true, ids: ["calendars"] });
    }
  } finally {
    phoneNow = false;
  }
});

test("Wave 4C: a refused permission offers its settings on that Mac, once at a time, and says why when they do not open", async () => {
  await onRig(
    async (r) => {
      r.probes[0].done({ ok: false, reason: PRIVACY("Full Disk Access") });
      await r.settle();
      assert.equal(r.act()?.label, OPEN);
      assert.equal(r.alt()?.label, "Check again");
      await r.press(r.act());
      assert.deepEqual(r.opened.map(({ integration, node, pane }) => [integration, node, pane]), [["dev.pill.dia", "mac-a", "full_disk_access"]]);
      assert.equal(r.act()?.disabled, true, "held while it opens");
      r.opened[0].done({ ok: false, reason: "Update Pill on MacBook to open its settings from here" });
      await r.settle();
      // It did not open: checking is the way on, and opening it can be tried again beside.
      assert.equal(r.act()?.label, "Check again");
      assert.equal(r.alt()?.label, OPEN);
      assert.ok(!r.alt().disabled);
      await r.press(r.alt());
      r.opened[1].done({ ok: true, output: { ok: true } });
      await r.settle();
      assert.ok(r.said.includes("System Settings is open."));
      assert.equal(r.act()?.label, OPEN, "open now: first again");
      await r.press(r.alt());
      r.probes.at(-1).done({ ok: true, output: { ok: true } });
      await r.settle();
      assert.equal(r.act()?.label, "Connect", "allowed: nothing left to open");
      assert.equal(r.alt(), null);
    },
    { native: true, ids: ["full_disk_access", "automation"] },
  );
});

test("Wave 4C: only a press that has macOS ask waits for an answer; any other is checking", async () => {
  // The line's own condition, as the source writes it, handed to the test beside LocalKind's signals.
  let found = 0;
  const patch = (s) => s.replace(/<Show when=\{(asking\(\) && [^}]+)\} fallback=\{<Wait label="Checking">/, (_, cond) => (found++, `<Show when={(globalThis.__w4cWaits = () => ${cond}, false)} fallback={<Wait label="Checking">`));
  const deps = { ...real, "solid-js": SOLID, "../../kit": { phone: () => false }, "../../kit/permission": PERMISSION, "../../features": { hasFeature: () => nativeNow }, "./api": { ownerStep: (a) => ownerStepNow(a), openPrivacyPane: (i, n, p) => openPaneNow(i, n, p) } };
  const { LocalKind } = await loadTsx(`${DIR}/SetupKinds`, deps, { patch });
  assert.equal(found, 1, "the line is found");
  assert.match(KINDS, /<Wait label="Checking">\{`Checking \$\{x\.hostName\(\)\}\.`\}<\/Wait>\}>\s*<Wait label="Waiting">\{`Waiting for your answer on \$\{x\.hostName\(\)\}\.`\}/);
  try {
    for (const native of [true, false])
      for (const [reason, press, waits] of [
        [NOT_ASKED, "Allow access", true],
        [PRIVACY("Calendars"), "Check again", false],
        ["its test timed out after 30s", "Check again", false],
      ])
        await onRig(async (r) => {
          r.probes[0].done({ ok: false, reason });
          await r.settle();
          assert.equal(globalThis.__w4cWaits(), false, "nothing pressed");
          await r.press([r.act(), r.alt()].find((a) => a?.label === press));
          assert.equal(r.probes[1]?.ask, true, "pressed");
          assert.equal(globalThis.__w4cWaits(), waits, `${press}, native ${native}: ${reason}`);
        }, { native, ids: ["calendars"], kind: LocalKind });
  } finally {
    delete globalThis.__w4cWaits;
  }
});

test("Wave 4C: a press for a machine switched away from and back never lands on the newer one", async () => {
  await onRig(
    async (r) => {
      const refuse = async () => {
        r.probes.at(-1).done({ ok: false, reason: PRIVACY("Calendars") });
        await r.settle();
      };
      await refuse();
      await r.press(r.act());
      await r.switchTo("mac-b");
      await refuse();
      await r.switchTo("mac-a");
      await refuse();
      assert.ok(!r.act().disabled, "the first press was let go");
      await r.press(r.act());
      assert.equal(r.opened.length, 2);
      r.opened[0].done({ ok: false, reason: "late" });
      await r.settle();
      assert.equal(r.act()?.label, OPEN, "the late answer says nothing of the press on its way");
      assert.equal(r.act()?.disabled, true, "nor lets it go");
      r.opened[1].done({ ok: true, output: { ok: true } });
      await r.settle();
      assert.ok(!r.act().disabled);
    },
    { native: true, ids: ["calendars"] },
  );
});

test("Wave 4C: no settings button without the hub's word, off a Mac, with no screen, or before anything is refused", async () => {
  const refused = { ok: false, reason: PRIVACY("Automation") };
  for (const [why, opts, answer] of [
    ["the hub does not offer it", { native: false }, refused],
    ["not a Mac", { native: true, os: "Linux" }, refused],
    ["its system not said", { native: true, os: "" }, refused],
    ["no screen", { native: true, screen: false }, refused],
    ["a check that failed for a reason of its own", { native: true }, { ok: false, reason: "its test timed out after 30s" }],
    ["the tool is not there", { native: true }, NOT_THERE],
    ["a permission with no pane here", { native: true, ids: ["camera"] }, { ok: false, reason: "access denied" }],
    ["macOS restricts it", { native: true, ids: ["calendars"] }, { ok: false, reason: "macOS restricts access to calendars on this Mac (Screen Time or a device profile): lift the restriction, then check again" }],
  ])
    await onRig(async (r) => {
      assert.notEqual(r.act()?.label, OPEN, `${why}: before an answer`);
      r.probes[0].done(answer);
      await r.settle();
      assert.notEqual(r.act()?.label, OPEN, why);
      assert.notEqual(r.alt()?.label, OPEN, why);
    }, opts);
});

test("Wave 4C: macOS is asked only at a press, never by the sheet's own checks, whatever the hub offers", async () => {
  for (const native of [true, false]) await onRig(
    async (r) => {
      assert.equal(r.probes[0].ask, false, "on open: a look");
      r.probes[0].done({ ok: false, reason: NOT_ASKED });
      await r.settle();
      assert.equal(r.act()?.label, "Allow access");
      assert.equal(r.alt(), null);
      await r.press(r.act());
      assert.equal(r.probes[1].ask, true, "the press has macOS ask");
      assert.equal(r.act()?.disabled, true, "one question at a time");
      r.probes[1].done({ ok: false, reason: PRIVACY("Calendars") });
      await r.settle();
      const again = native ? r.alt() : r.act();
      assert.equal(again?.label, "Check again");
      assert.equal(r.act()?.label, native ? OPEN : "Check again", "refused: its settings, where the hub opens them");
      await r.press(again);
      assert.equal(r.probes[2].ask, true, "Check again is a press too");
    },
    { native, ids: ["calendars"] },
  );
  // A press while a look of the sheet's own is on its way is never dropped behind it.
  for (const native of [true, false])
    await onRig(async (r) => {
      r.probes[0].done({ ok: false, reason: "its test timed out after 30s" });
      await r.settle();
      await r.switchTo("mac-b");
      assert.deepEqual(r.probes.map((p) => p.ask), [false, false], "the new machine's look is on its way");
      await r.press(r.alt());
      assert.equal(r.probes[2]?.ask, true, `native ${native}`);
    }, { native, ids: ["calendars"] });
});

test("Wave 4C: a machine's health beat never rebuilds the foot's buttons under a press", async () => {
  await onRig(
    async (r) => {
      r.probes[0].done({ ok: false, reason: PRIVACY("Calendars") });
      await r.settle();
      let drawn = 0;
      const end = SOLID.createRoot((dispose) => {
        SOLID.createEffect(() => [r.act()?.label, r.alt()?.label], () => void drawn++);
        return dispose;
      });
      await r.settle();
      const first = drawn;
      assert.ok(first > 0, "the foot is drawn");
      assert.equal(r.act()?.label, OPEN);
      await r.heartbeat(5);
      assert.equal(drawn, first, "drawn no more");
      end();
    },
    { native: true, ids: ["calendars"] },
  );
});

/** A page for the return's listeners: only what LocalKind asks of it. */
async function onPage(fn) {
  const was = { window: globalThis.window, document: globalThis.document };
  const page = Object.assign(new EventTarget(), { visibilityState: "visible" });
  const win = new EventTarget();
  globalThis.window = win;
  globalThis.document = page;
  try {
    await fn({ focus: () => win.dispatchEvent(new Event("focus")), seen: () => page.dispatchEvent(new Event("visibilitychange")), page });
  } finally {
    for (const k of ["window", "document"]) was[k] === undefined ? delete globalThis[k] : (globalThis[k] = was[k]);
  }
}

test("Wave 4C: back in the app the permissions are checked at once, once for a return, and never after the sheet", async () => {
  await onPage(async ({ focus, seen, page }) => {
    const refused = { ok: false, reason: PRIVACY("Automation") };
    let gone;
    await onRig(async (r) => {
      gone = r;
      focus();
      assert.equal(r.probes.length, 1, "one on its way: no other");
      r.probes[0].done(refused);
      await r.settle();
      page.visibilityState = "hidden";
      seen();
      focus();
      assert.equal(r.probes.length, 1, "hidden: nothing");
      page.visibilityState = "visible";
      focus();
      assert.equal(r.probes.length, 2, "back: checked at once");
      assert.equal(r.probes[1].ask, false, "a look, never macOS's question");
      r.probes[1].done(refused);
      await r.settle();
      seen();
      assert.equal(r.probes.length, 2, "its visibility is the same return");
      await new Promise((done) => setTimeout(done, K.RETURN_MS + 20));
      seen();
      assert.equal(r.probes.length, 3, "a later return is one of its own");
      r.probes[2].done({ ok: true, output: { ok: true } });
      await r.settle();
      await new Promise((done) => setTimeout(done, K.RETURN_MS + 20));
      focus();
      assert.equal(r.probes.length, 3, "all allowed: nothing to check");
    }, { native: true });
    focus();
    assert.equal(gone.probes.length, 3, "the sheet gone: no listener left");
  });
  await onPage(async ({ focus }) => {
    await onRig(async (r) => {
      await missing(r);
      focus();
      assert.equal(r.probes.length, 1, "not installed: nothing can have changed");
      await r.press(r.act());
      focus();
      assert.equal(r.probes.length, 1, "installing: nothing");
    }, { native: true });
  });
});

// ------------------------------------------------------------------ several ways in (6.4)

test("several ways in: two or three short names are a segmented control; more is the list, then a select", () => {
  const ways = (id) => shipped(id).setup.providers;
  assert.equal(F.waysMode(ways("gitlab")), "seg");
  assert.equal(F.waysMode(ways("vdirsyncer")), "list");
  // Cloudflare: the account sign-in first, so the sheet opens on it; a profile from before the two keeps its token.
  assert.deepEqual(ways("cloudflare").map((w) => [w.id, w.name, w.flow]), [["oauth", "Cloudflare account", "device_code"], ["api_token", "API token", "api_key_guided"]]);
  assert.equal(F.waysMode(ways("cloudflare")), "seg");
  assert.equal(shipped("cloudflare").setup.legacy_provider, "api_token");
  assert.equal(F.waysMode(null), "none");
  assert.equal(F.waysMode([{ id: "a", name: "A" }]), "none");
  assert.equal(F.waysMode([{ id: "a", name: "A" }, { id: "b", name: "A name of nineteen c" }]), "list", "a name over 18 characters is the list");
  assert.equal(F.waysMode(["a", "b", "c", "d"].map((id) => ({ id, name: id }))), "list");
  // One integration alone has a way with a choice of its own: its other way is said quietly, every other's as before.
  assert.deepEqual(CAT.filter((e) => F.quietWay(e.setup.providers)).map((e) => e.id), ["telegram"]);
  const { main, other } = F.quietWay(ways("telegram"));
  assert.deepEqual([main.id, other.id, F.useWay(other)], ["telegram_login", "session_string", "Use a session string"]);
  assert.equal(F.quietWay(null), null);
  assert.equal(F.quietWay([main]), null, "a hub that gives one way has nothing to change to");
  assert.match(FIELDS, /<Seg label=\{props\.label\}/);
  assert.match(FIELDS, /aria-label=\{`\$\{props\.label\}: \$\{name\(\)\}`\}/, "the select reads 'Provider: iCloud'");
  assert.match(FIELDS, /onOpen=\{\(\) => props\.onPick\(w\.id \?\? ""\)\} detailKey=\{`via-\$\{w\.id/, "a row is the press");
  // What was typed is kept by its name: the frame's values outlive the way; the kind (and its secrets) is drawn anew.
  assert.match(SHEET, /const wayKey = \(\) => \(listing\(\) \? \[\] : \[`\$\{provider\(\)\}\|\$\{kind\(\)\}`\]\)/);
  assert.match(SHEET, /const \[values, setValues\] = createSignal<Record<string, string>>/);
});

// ------------------------------------------------------------------ the inputs (6.5, 6.6)

test("a code's clock: never more than it was given, whole seconds up, and 0 only once its time is up", () => {
  const at = 1_800_000_000_000;
  // The sheet's clock ticks once a second, so it may still stand before the code came: 5:00, never 5:01.
  for (const [now, left] of [[at - 1000, 300], [at - 1, 300], [at, 300], [at + 1, 300], [at + 999, 300], [at + 1000, 299], [at + 299_000, 1], [at + 299_999, 1], [at + 300_000, 0], [at + 400_000, 0]]) assert.equal(F.secsLeft(at, 300, now), left, `${now - at} ms on`);
  assert.equal(F.clock(F.secsLeft(at, 300, at - 900)), "5:00");
});

test("steps: inputs that share a page are one step, titled by the catalog or 'Create a/an' + the label", () => {
  // Two keys, each made on a page of its own, beside a select: no built-in asks for this today, so it is written out.
  const two = {
    fields: [{ name: "site", label: "Site", type: "select", options: [{ value: "us", label: "US", vars: { app: "app.example.com" } }] }],
    secrets: [
      { name: "api_key", label: "API key", create_url: "https://{site.app}/settings/api-keys" },
      { name: "app_key", label: "Application key", create_url: "https://{site.app}/settings/application-keys" },
    ],
  };
  const steps = F.stepsOf(two.fields, two.secrets);
  assert.deepEqual(steps.map((s) => s.title), ["Create an API key", "Create an application key"]);
  const bw = byId("bitwarden").setup;
  const one = F.stepsOf(bw.fields ?? [], bw.secrets ?? []);
  assert.equal(one.length, 1, "client_id and client_secret share a page");
  assert.equal(one[0].title, "Copy your personal API key");
  assert.equal(one[0].inputs.length, 2);
  const cf = shipped("cloudflare").setup.providers.find((w) => w.id === "api_token");
  assert.equal(F.loneKey(cf.fields ?? [], cf.secrets ?? [])?.name, cf.secrets[0].name, "one key on one page keeps its three steps");
  assert.equal(F.loneKey(two.fields, two.secrets), undefined);
  // A hosted server signed in to with OAuth makes no key: Datadog's one site select, and no step.
  const dd = byId("datadog").setup;
  assert.deepEqual([F.stepsOf(dd.fields ?? [], dd.secrets ?? []), (dd.secrets ?? []).length, (dd.fields ?? []).map((d) => d.name)], [[], 0, ["site"]]);
  assert.match(FIELDS, /um-int-steps um-int-steps-1/);
  assert.match(FIELDS, /"Give it these permissions"/);
  assert.match(FIELDS, /props\.can\("Give it these permissions", \(l\) => p\[l\] \?\? \[\]\)/, "permissions by level, in words");
});

test("an app the member makes says what to tick by level, a step of its own right after the app's (Zoom)", async () => {
  // Solid's own, read once: enough to draw the steps with no page.
  const Show = Symbol("Show");
  const once = { createMemo: (fn) => ((v) => () => v)(fn()), createSignal: (v) => [() => v, () => {}], Show };
  const I = await loadTsx(`${DIR}/SetupFields`, { ...real, "solid-js": once });
  const drawn = (way, more = {}) => {
    const order = [];
    const was = globalThis.__wbsSeen;
    // Children are made before their `Show` is seen here: what a closed one holds is taken back out.
    globalThis.__wbsSeen = (t, p, kids) => {
      if (t === "li") order.push("step");
      if (t === Show && !p.when) for (const k of kids) if (order.includes(k)) order.splice(order.indexOf(k), 1);
    };
    try {
      const can = (label, lines, ...more) => {
        const said = { label, more, read_only: lines("read_only"), standard: lines("standard") };
        order.push(said);
        return said;
      };
      I.Inputs({ way, name: "Zoom", who: "Zoom", values: () => ({}), setValue: () => {}, level: () => "read_only", can, ref: () => {}, ...more });
    } finally {
      globalThis.__wbsSeen = was;
    }
    return order;
  };
  const zoom = byId("zoom").setup;
  assert.deepEqual(zoom.secrets ?? [], [], "a public client has no secret");
  const [field] = zoom.fields;
  assert.deepEqual([field.permissions.read_only.length, field.permissions.standard.length], [4, 8]);
  const picks = ({ read_only, standard }) => ({ label: "Give it these permissions", more: [], read_only, standard });
  assert.deepEqual(drawn(zoom), ["step", picks(field.permissions), "step"], "the app's page and its field, then its scopes as step 2");
  assert.match(field.create_note, /http:\/\/127\.0\.0\.1:51138\/callback as its redirect URL .* the ones in step 2\.$/, "the address to add, whole, and where the scopes are");
  // Under the guide, whose first step opens that page: no step of the fields' own, the scopes still listed.
  // The same where its app is made already, and the guide is not drawn.
  const bare = { ...zoom, fields: [{ ...field, create_url: undefined }] };
  const listed = [picks(field.permissions)];
  assert.deepEqual(drawn(bare, { guided: true, guide: () => null }), listed);
  assert.deepEqual(drawn(bare, { guided: true }), listed, "signed in before: no guide, the scopes still");
  // A way with no guide and no page (a member's own manifest) still has its level to choose, once.
  assert.deepEqual(drawn(bare), listed);
  // A key made with its ID on one page: both in the first step, then what to tick (Proxmox).
  const proxmox = byId("proxmox").setup;
  const key = proxmox.secrets.find((d) => d.permissions);
  assert.ok(key.create_url, "Proxmox's secret names its page");
  assert.deepEqual(drawn(proxmox), ["step", picks(key.permissions), "step"]);
  // A lone key: its page, the level and what to tick, then the key.
  assert.deepEqual(drawn({ ...proxmox, fields: [] }), ["step", picks(key.permissions), "step", "step"]);
  // Without any, no such step.
  assert.deepEqual(drawn({ ...zoom, fields: [{ ...field, permissions: undefined }] }), ["step"]);
  assert.deepEqual(drawn({ ...zoom, fields: [{ ...field, permissions: {} }] }), ["step"]);
  // The level is picked there, so a hosted server's sheet never asks for it twice.
  const from = KINDS.indexOf("export function RemoteKind");
  const remote = KINDS.slice(from, KINDS.indexOf("\nfunction ", from));
  assert.ok(from > 0 && remote.includes("Address you were sent to"), "the hosted server's own kind, whole");
  assert.match(remote, /<div class="um-int-can-wrap">\s*\{f\.can\(\)\}/);
  assert.doesNotMatch(remote, /\n\s+\{x\.Can\(\)\}/);
  assert.match(KINDS, /const perms = !!permissionsOf\(\[\.\.\.\(opts\.secrets === false \? \[\] : \(x\.way\.secrets \?\? \[\]\)\), \.\.\.\(x\.way\.fields \?\? \[\]\)\]\);/);
  assert.match(KINDS, /can: \(\) => \(perms \? null : x\.Can\(\)\),/);
});

test("a page's address is offered only once it is whole and https, through fillUrl, in a new tab", () => {
  assert.match(FIELDS, /fillUrl\(p\.step\.url, props\.values\(\), vars\(\)\)/);
  assert.match(FIELDS, /class="um-int-link" href=\{href\(\)\} target="_blank" rel="noopener noreferrer"/);
  // Named by its step too: two pages of one site (Slack's new app, and its list of apps) read apart in a list of links.
  assert.ok(FIELDS.includes('<span class="u-sr">, {p.step.title}, opens in a new tab</span>'));
  // The catalog's own: a select's `vars` fill `{site.app}`, an address waits for its input.
  assert.equal(C.fillUrl("https://{site.app}/organization-settings/api-keys", { site: "datadoghq.eu" }, { site: { app: "app.datadoghq.eu" } }), "https://app.datadoghq.eu/organization-settings/api-keys");
  assert.equal(C.fillUrl("https://{server}/settings/user/security", {}), "");
});

test("a page's link says its host whole, then its path, and still goes to the whole address", () => {
  const entra = "https://entra.microsoft.com/#view/Microsoft_AAD_RegisteredApps/ApplicationsListBlade";
  const said = (url) => Object.values(C.linkLabel(url));
  assert.deepEqual(said(entra), ["entra.microsoft.com", ""]);
  assert.deepEqual(said("https://api.slack.com/apps?new_app=1&manifest_json=%7B%7D"), ["api.slack.com", "/apps"]);
  assert.deepEqual(said("https://github.com/settings/personal-access-tokens/new"), ["github.com", "/settings/personal-access-tokens/new"]);
  assert.deepEqual(said("https://git.example.com:8443/user/settings/"), ["git.example.com:8443", "/user/settings"]);
  assert.deepEqual(said("not an address"), ["not an address", ""]);
  assert.match(FIELDS, /<span class="um-int-link-h">\s*<For each=\{linkLabel\(href\(\)\)\.host\.split/);
  assert.match(FIELDS, /<span class="um-int-link-p">\{linkLabel\(href\(\)\)\.path\}<\/span>/);
  assert.equal(C.fillUrl(entra, {}), entra, "the link's own address keeps its fragment");
  // Every page a built-in names: its label is never empty, and never a query or a fragment.
  for (const m of BUNDLED_MANIFESTS)
    for (const [, url] of JSON.stringify(m).matchAll(/"create_url":"(https:[^"{]+)"/g)) assert.match(said(url).join(""), /^[^\s?#]+$/, url);
  const css = source("design/integrations.css");
  // Only the path is ever cut: a lookalike's long host (`login.microsoftonline.com.….example.net`) shows its real end.
  assert.match(css, /\.um-int-link-p \{[^}]*text-overflow: ellipsis;[^}]*white-space: nowrap;/);
  for (const part of ["t", "h"]) assert.doesNotMatch(css.match(new RegExp(`\\.um-int-link-${part} \\{[^}]*\\}`))[0], /overflow|nowrap;/, `the host is never cut (${part})`);
  assert.match(css, /input\.u-input:placeholder-shown \{\s*text-overflow: ellipsis;/);
  assert.match(css, /\.um-int-f > \.sel \{\s*--step: var\(--u-control\);/, "a select is filled as the fields are, not as the sheet is");
  assert.match(css, /:where\(\.um-int-setup\) code \{\s*font: var\(--u-t-code\);/);
});

test("each input is drawn and finished by its type, and says what stops the sheet", () => {
  assert.equal(F.tidyValue({ name: "s", type: "url" }, " cloud.example.com/ "), "https://cloud.example.com");
  assert.equal(F.tidyValue({ name: "h", type: "host" }, "https://gitlab.example.com/x"), "gitlab.example.com");
  assert.equal(F.fieldMiss({ name: "org", label: "Organization slug" }, ""), "Type the organization slug.");
  assert.equal(F.fieldMiss({ name: "o", label: "Org", required: false }, ""), "");
  assert.equal(F.fieldMiss({ name: "e", label: "Email", type: "email" }, "sam@"), "Type the whole address, with the part after the @.");
  assert.equal(F.fieldMiss({ name: "u", label: "Server address", type: "url" }, "http://x.example"), "Use an address that starts with https://.");
  assert.equal(F.fieldMiss({ name: "u", label: "Server address", type: "url" }, "http://localhost:8080"), "Use an address that starts with https://.", "https only, as check_url_field (plugin/src/integration.rs) takes it");
  assert.equal(F.fieldMiss({ name: "u", label: "Server address", type: "url" }, "https://localhost:8080"), "");
  assert.equal(F.fieldMiss({ name: "r", label: "Region", type: "select" }, ""), "Choose a region.");
  assert.equal(F.secretMiss({ name: "k", label: "API key" }, "", "Sentry", false), "Paste the API key first.");
  assert.equal(F.secretMiss({ name: "p", label: "Password" }, "", "Email", false), "Type the password first.");
  // Only a manifest's own `min` says how short is too short: a real password may be short (Review 1 minor).
  assert.equal(F.secretMiss({ name: "t", label: "Auth token" }, "abc", "Sentry", true), "");
  assert.equal(F.secretMiss({ name: "t", label: "Auth token", min: 8 }, "abc", "Sentry", true), "That is too short to be a Sentry token.");
  assert.equal(F.secretMiss({ name: "p", label: "Password" }, "   ", "Email", false), "Type the password first.", "spaces alone are not a secret");
  // An address is https alone: never another scheme.
  for (const bad of ["ftp://files.example.com", "javascript://alert(1)", "file:///etc/passwd"]) assert.equal(F.fieldMiss({ name: "u", label: "Server address", type: "url" }, bad), "Use an address that starts with https://.", bad);
  assert.equal(F.labelOf({ name: "u", label: "Username", required: false }), "Username (optional)");
  assert.equal(F.fewOptions(byId("datadog").setup.fields[0]), false, "seven sites are a select");
  assert.equal(F.fewOptions({ name: "s", type: "select", options: [{ value: "tls", label: "TLS" }, { value: "starttls", label: "STARTTLS" }] }), true);
  assert.match(FIELDS, /class="um-int-hp"/);
  assert.match(FIELDS, /<Fold summary="Server settings">/);
  assert.match(FIELDS, /Object\.entries\(chosen\?\.set \?\? \{\}\)/, "a choice moves another input");
});

test("a select shows names alone, and the chosen one's hint is the line under it", () => {
  const field = (id, name) => shipped(id).setup.fields.find((d) => d.name === name);
  const env = field("remote-com", "environment");
  const [live, sandbox] = env.options;
  assert.equal(F.choiceHint(env, live.value), env.hint, "an option with nothing to say leaves the field's own line");
  assert.equal(F.choiceHint(env, sandbox.value), sandbox.hint);
  assert.equal(F.choiceHint({ name: "r" }, "x"), "");
  assert.match(FIELDS, /options=\{opts\.map\(\(o\) => \(\{ value: o\.value, name: o\.label \}\)\)\}\s*onChange=\{pick\}/);
  assert.match(FIELDS, /options=\{props\.ways\.map\(\(w\) => \(\{ value: w\.id \?\? "", name: w\.name \?\? "" \}\)\)\}\s*onChange=/);
  assert.equal(FIELDS.match(/aria-describedby=\{`\$\{kid\}-h`\}/g).length, 2, "each select is described by its line");
  // Nothing that tells two options apart is lost with the hint: Datadog's sites say their address in their names.
  for (const o of field("datadog", "site").options) assert.ok(o.label.endsWith(` (${o.vars.app})`), o.label);
  // The names left are short enough for a phone's select, in every built-in.
  for (const e of CAT)
    for (const way of [e.setup, ...(e.setup?.providers ?? [])])
      for (const d of way?.fields ?? []) for (const o of d.options ?? []) assert.ok(o.label.length <= 36, `${e.id}: ${o.label}`);
});

test("a select with one option and nothing to choose is words, and that option is what is sent", () => {
  const how = shipped("microsoft-sentinel").setup.fields.find((d) => d.type === "select");
  assert.equal(F.soleOption(how), how.options[0]);
  assert.match(F.choiceHint(how, how.options[0].value), /never a browser sign-in/, "its statement is read whole under it");
  assert.equal(F.soleOption({ ...how, none: "Choose one" }), undefined, "one that starts empty is still asked");
  assert.equal(F.soleOption({ ...how, options: [...how.options, { value: "b", label: "B" }] }), undefined);
  assert.equal(F.soleOption({ name: "h", type: "host" }), undefined);
  assert.match(FIELDS, /if \(sole\) \{\s*if \(has !== sole\.value\) props\.setValue\(d\.name, sole\.value\);/, "whatever was kept from before");
  assert.match(FIELDS, /if \(sole\) return <Said d=\{d\} option=\{sole\} \/>;/);
});

test("on a phone a select fills the column, its own box and the kit's pill alike, its words on the fields' edge", () => {
  const css = source("design/integrations.css");
  assert.match(css, /html\[data-u-at="phone"\] \.um-int-f > \.sel \{\s*justify-self: stretch;\s*width: 100%;/);
  assert.match(css, /html\[data-u-at="phone"\] \.um-int-f > \.sel > select \{\s*width: 100%;/);
  // Three `.pd-sel`: over the kit's own finger rules (r5c-polish.css), for the select and the words drawn over it.
  assert.match(css, /html\[data-u-at="phone"\] \.um-int-f > \.sel\.pd-sel\.pd-sel\.pd-sel > :is\(select, \.sel-v\) \{\s*padding-inline-start: 16px;/);
});

// ------------------------------------------------------------------ the sealed field (6.3)

test("secrets go through the sealed field only: read at the press by name, sent once, then cleared", () => {
  for (const f of FILES) {
    const s = source(f);
    assert.doesNotMatch(s, /type="password"|type: "password"/, `${f}: never a password field`);
    assert.doesNotMatch(s, /<form\b/, `${f}: never inside a form`);
    assert.doesNotMatch(s, /localStorage|sessionStorage|console\.(log|info|debug)/, `${f}: nothing kept or logged`);
  }
  assert.match(FIELDS, /<SealedSecretField/);
  assert.match(FIELDS, /handleRef=\{\(h\) => handles\.set\(d\.name, h\)\}/, "one handle per secret");
  assert.match(FIELDS, /clear: \(\) => handles\.forEach\(\(h\) => h\.clear\(false\)\)/);
  const at = SHEET.indexOf("const read = f.secrets?.() ?? {};");
  assert.ok(at > SHEET.indexOf("const p = await profile("), "the secrets follow the profile");
  const send = SHEET.indexOf("profileSecretSet({ integration: e.id, profile: id, node: host(), secrets: read })", at);
  assert.ok(send > at, "sent once, batched by name");
  assert.ok(SHEET.indexOf("f.clear?.();", send) > send, "then every field is cleared");
  // No secret value is put in a signal.
  for (const f of FILES) assert.doesNotMatch(source(f), /createSignal[^;]*\.read\(\)/);
});

// ------------------------------------------------------------------ the frame (6.1)

test("the frame's parts, title and words", () => {
  for (const c of ["um-int-setup", "um-int-setup-top", "um-int-setup-main", "um-int-setup-on", "um-int-setup-last"]) assert.ok(SHEET.includes(`"${c}"`), c);
  // Its own frame class beside the shared one (Review 4 P2-E): the sign-in sheet's 440 frame touches no other sheet.
  assert.ok(SHEET.includes('"um-int-sheet um-int-setup-sheet"'), "um-int-sheet um-int-setup-sheet");
  assert.equal(S.titleOf({ name: "GitHub", kind: "device_code", more: false }), "Connect GitHub");
  assert.equal(S.titleOf({ name: "GitHub", kind: "device_code", more: true }), "New GitHub profile");
  assert.equal(S.titleOf({ name: "Web Browser", kind: "none", more: false }), "Add Web Browser");
  assert.equal(S.titleOf({ name: "Uber", kind: "browser_session", again: { name: "Personal" }, more: true }), "Sign in to Uber again");
  assert.equal(S.titleOf({ name: "Bitwarden", kind: "session_vault", again: { name: "Personal" }, more: true }), "Sign in to Bitwarden again", "never Unlock: Pill cannot unlock a vault from here yet (N4)");
  assert.equal(S.titleOf({ name: "iMessage", kind: "local_permission", again: { name: "Mac mini" }, more: true }), "Allow iMessage again");
  assert.equal(S.titleOf({ name: "Your Browser", kind: "extension_pair", again: { name: "Chrome" }, more: true }), "Pair Chrome again");
  assert.equal(S.titleOf({ name: "Your Browser", kind: "extension_pair", more: true }), "Pair another browser");
  for (const w of ["Runs on", "Sign-in kept on", "Can do", "Profile name", "Set access", "Done", "Add a machine", "Your own threads can use it. Projects cannot until you give them access.", "Only threads on that machine can use it."])
    assert.ok(SHEET.includes(w), w);
  assert.ok(SHEET.includes('needs ${needs(e)}${screen() ? " with a screen" : ""} that is connected. None is.'));
});

test("a new profile's name, and what stops it", () => {
  assert.equal(S.profileNameFor({ taken: [] }), "Personal");
  assert.equal(S.profileNameFor({ taken: ["Personal"] }), "Work");
  assert.equal(S.profileNameFor({ called: "Chrome", taken: ["Chrome"] }), "Chrome 2");
  assert.equal(S.profileNameFor({ given: "Mac mini", taken: ["Mac mini"] }), "Mac mini");
  assert.equal(S.profileNameFor({ way: "iCloud Mail", taken: [] }), "iCloud Mail");
  // How the last step says it went: as somebody, to somewhere, or "Connected" alone; never "as" the integration.
  const how = (m) => { const h = S.madeSays(m, "Firebase"); return h.lead + h.who; };
  assert.equal(how({ account: "sam@northfield.example" }), "Connected as sam@northfield.example");
  assert.equal(how({}), "Connected");
  assert.equal(how({ lead: "Connected as ", account: undefined }), "Connected");
  assert.equal(how({ account: "" }), "Connected");
  assert.equal(how({ lead: "Connected to " }), "Connected to Firebase");
  assert.equal(how({ lead: "Added to ", given: "Mac mini" }), "Added to Mac mini");
  assert.equal(S.nameMiss("  ", []), "Give the profile a name.");
  assert.equal(S.nameMiss("work", ["Work"]), "Another profile has that name.");
  assert.equal(S.nameMiss("Client A", ["Work"]), "");
  assert.match(SHEET, /openIntegrations\(e\.id, /, "Set access leads to the profile's page");
});

test("machines: every one listed, those that cannot keep it disabled with the reason; a screen for the kinds that need the member", () => {
  assert.deepEqual([...S.SCREEN_KINDS].sort(), ["browser_session", "extension_pair", "local_permission", "qr_code"]);
  const machines = [
    { id: "h", name: "Hub", os: "Linux", connected: true, hub: true, sandboxes: false, screen: false },
    { id: "m", name: "Mac Studio", os: "macOS", connected: true, hub: false, sandboxes: true, screen: true },
    { id: "a", name: "Build box", os: "Linux", connected: false, hub: false, sandboxes: false, screen: true },
  ];
  const e = byId("wacli");
  assert.deepEqual(C.eligible(e, machines, { screen: true }).map((n) => n.why), ["No screen", "", "Not connected"]);
  assert.equal(C.firstHost(e, machines, { screen: true }), "m");
  assert.match(SHEET, /eligible\(props\.unified && e\.id !== props\.unified\.parent\.id \? props\.unified\.parent : e, props\.machines\(\), \{ screen: screen\(\) \}\)/);
  assert.match(SHEET, /name: n\.ok \? n\.name : `\$\{n\.name\} \(\$\{n\.why\}\)`, disabled: !n\.ok/);
});

test("Ruling 36: the switch is offered from a remote thread only where the machine sandboxes calls, on by default, and asks first to turn on", () => {
  assert.match(SHEET, /const offerProxy = \(\) => !!req\.remote && e\.tier !== "remote" && !again;/, "every entry a machine runs, a manifest's word aside (#26009)");
  const at = SHEET.indexOf("<Show when={offerProxy() && !gone()}>");
  const gate = SHEET.indexOf("when={letsIn()}", at);
  const sw = SHEET.indexOf('label="Other machines and sandboxes"', at);
  assert.ok(at > 0 && gate > at && sw > gate, "the Toggle sits under the machine's gate (entryLetsIn)");
  assert.match(SHEET, /fallback=\{\s*<p class="um-int-say">/, "else a muted sentence");
  assert.match(SHEET, /Pill has not heard yet whether \$\{shutName\(\)\} can hold calls from other machines/, "a catalog that has not answered is not a 'cannot'");
  // #19563: offline, not heard from yet, and its own no are three sentences, as on the integration's page.
  // #19691 M3: the health's silence on a cold open is never "offline" (`hostConnected`).
  assert.match(SHEET, /const hostShut = \(\): HostBlocked => hostBlocked\(nodeCapabilities\(host\(\)\), hostConnected\(machine\(\)\)\);/);
  assert.match(SHEET, /hostShut\(\) === "cannot"\s*\? `\$\{cap\(shutName\(\)\)\} cannot hold calls from other machines in a sandbox of its own, so only threads on it can use \$\{e\.name\}\.`/, "only an online machine's own no is a 'cannot'");
  assert.match(SHEET, /hostShut\(\) === "offline"\s*\? `\$\{cap\(shutName\(\)\)\} is offline, so Pill cannot confirm whether it can hold calls from other machines yet\. Until it is back, only threads on it can use \$\{e\.name\}\.`/);
  // #19691 m2: a machine the connection keeps it on that is gone (once the machines have come) is said as that; one not
  // listed before then is "that machine", never "a machine that is gone".
  assert.match(SHEET, /const hostGone = \(\) => !!host\(\) && !machine\(\) && !!props\.machines\.loaded\?\.\(\);/);
  // A gone machine is said by the sheet itself in the switch's stead (gone-host follow-up): no switch line at all.
  assert.match(SHEET, /<Show when=\{offerProxy\(\) && !gone\(\)\}>/);
  assert.match(SHEET, /const shutName = \(\) => machine\(\)\?\.name \|\| "that machine";/);
  const shut = SHEET.slice(SHEET.indexOf("hostShut() === \"cannot\""), SHEET.indexOf('label="Other machines and sandboxes"'));
  assert.doesNotMatch(shut, /hostName\(\)/, "no sentence in the switch's place names a machine by machineIn");
  assert.doesNotMatch(SHEET, /\{nodeCapabilities\(host\(\)\)\s*\?/, "capabilities heard is no longer taken as a 'cannot'");
  assert.match(SHEET, /onChange=\{\(on\) => \(on \? setAsking\(true\) : setProxyOn\(false\)\)\}/, "on asks first");
  assert.match(SHEET, /<Confirm\s+open=\{asking\(\)\}/);
  // #26009: on by default, the connection's own word until the owner flips it; only a flip is written.
  assert.match(SHEET, /const \[proxyPick, setProxyPick\] = createSignal<boolean \| null>\(null, \{ ownedWrite: true \}\);/);
  assert.match(SHEET, /const proxyOn = \(\) => proxyPick\(\) \?\? conn\(\)\?\.proxy_allowed !== false;/, "on by default");
  // Turned off: proxy_allowed false; left on: nothing written (setupEnd.ts `saveOthers`, driven in integrations-proxy-default.test.mjs).
  assert.match(SHEET, /const w = await finishOthers\(ends, \{ connection: k, offered: offerProxy\(\), pick: proxyPick\(\), now: conn\(\)\?\.proxy_allowed !== false, update: updateConnection \}, \(\) => live\(my\)\);/);
  assert.doesNotMatch(SHEET, /proxy_allowed: true \}\)/, "never a write of on that was not a flip");
  // #19691 N1: written, and said, only where the machine still holds calls from elsewhere in its own sandbox: a word
  // that turned to no while the sheet was open never lets others in.
  assert.match(SHEET, /const proxyMeant = \(\) => proxyOn\(\) && letsIn\(\);/);
  assert.match(SHEET, /if \(e\.local && !proxyMeant\(\)\) return "Only threads on that machine can use it\.";/);
  assert.match(SHEET, /if \(m\.reach && !proxyMeant\(\)\) return m\.reach;/);
  assert.doesNotMatch(SHEET, /!proxyOn\(\)\) return|&& proxyOn\(\)\) await/, "no write or word on the switch alone");
});

test("open point 4: a profile made from a thread reaches that thread's project only, at the level chosen", () => {
  assert.match(SHEET, /if \(id && req\.project && !again\)/);
  assert.match(SHEET, /const place = \{ kind: "project" as const, project: req\.project \}/);
  assert.match(SHEET, /setAccess\(\{ place, integration_id: e\.id, all_profiles: false/);
});

test("every timer ends with its stage and with the sheet; closing takes back what it made", () => {
  assert.match(SHEET, /const to = \(s: Stage, w = ""\) => \{\s*gen\+\+;\s*stop\(\);/);
  // A host taken down ends the sheet as a close would; closing calls the kind off and takes back what it made.
  assert.match(SHEET, /onCleanup\(\(\) => \{\n\s*\/\/ The screen that drew the sheet went away[\s\S]*?if \(ends\.cleanup\(made\(\)\)\) queueMicrotask\(\(\) => setupRequest\(\) === req && closeSetup\(\)\);\s*stop\(\);/);
  assert.match(SHEET, /const ending = \(parts\.cancel \?\? kindCancel\)\?\.\(\);\n\s*if \(ending instanceof Promise\) void ending\.catch\(\(\) => undefined\)\.finally\(undo\);\n\s*else undo\(\);/);
  // A retry after a failure never moves the rows it made: "Runs on" holds once the sheet made a connection or a profile.
  assert.match(SHEET, /const fixedHost = \(\) => \(!!again && !\(props\.unified && !props\.unified\.fixed\)\) \|\| rowsMade\(\) \|\|/);
  assert.match(SHEET, /let hostSeq = 0;/, "one host draws, however many are mounted");
  assert.match(SHEET, /const mine = \(\) => hosts\(\)\[0\] === me;/);
});

// ------------------------------------------------------------------ an extension in the member's own browser (6.8)

test("the extension's words: the disclosure filled, rulings 38 and 44, the rows", () => {
  assert.equal(X.fillWords("Agents work in your own {browser} on {machine}.", { browser: "Chrome", machine: "Sam's MacBook Pro" }), "Agents work in your own Chrome on Sam's MacBook Pro.");
  assert.equal(X.awaySays("Mac Studio", "Chrome"), "Open Pill on Mac Studio to connect its Chrome.");
  assert.equal(X.answeredSays("Edge", "Chrome"), "Edge answered, not Chrome.");
  const stores = byId("your-browser").setup.extension_pair.stores;
  assert.equal(X.storeOf(stores, "Microsoft Edge")?.browser, "edge");
  assert.equal(X.storeOf(stores, "chrome")?.name, "Chrome");
  assert.equal(X.detectedSays(stores, ["chrome"]), "Chrome is on this machine.");
  assert.equal(X.detectedSays(stores, ["chrome", "edge"]), "Chrome and Edge are on this machine.");
  const s = { browsers: [{ name: "Chrome", browser_id: "b1", paired: true }, { name: "Edge", browser_id: "b2", paired: false }] };
  assert.equal(X.newcomer(s, ["b1"])?.name, "Edge", "a browser another profile holds is not this one");
  assert.equal(X.newcomer(s, [])?.name, "Chrome");
  for (const w of ['name="Extension"', 'name="Pairing"', 'name="Test"', '"Copy link"', '"New link"', "Test again", "Not connected yet", "Not paired yet", "Not run yet", "That link ran out. Make a new one.", '"Continue"', '"Back"', '"Connect"', "Link copied", "um-int-say um-int-now"])
    assert.ok(EXT.includes(w), w);
  assert.match(EXT, /toast\(`Copied on \$\{x\.hostName\(\)\}`\)/, "copiedOnHost says where");
  assert.match(EXT, /disabled: test\(\) !== "ok"/, "Connect is off until the test passed");
  assert.match(EXT, /x\.every\(pollMs, \(\) => void poll\(\)\)/, "polled every verify_poll_ms while working");
  assert.match(EXT, /const pollMs = ep\.verify_poll_ms \?\? 2000;/);
  assert.match(EXT, /lead: "Connected to ", called: b/);
  assert.match(EXT, /profileUpdate\(\{ profile: pid, account_label: account, fields: boundFields\(\{ browser_id: browserId\(\), app: app\(\) \|\| store\(\)\?\.name, name: b \}\) \}\)/, "Track 1's BOUND_BROWSER_FIELDS alone, bound at Connect");
  assert.match(EXT, /replace_browser_id: replacing/, "pair again replaces the pairing, by the browser_id the row's fields keep");
});

test("the browser this setup pairs, among every one the machine lists (as the real `bsk` names them)", () => {
  const stores = byId("your-browser").setup.extension_pair.stores;
  const store = (id) => stores.find((s) => s.browser === id);
  const other = (id) => (b) => X.isOther(stores, store(id), b);
  const row = (browser_id, name, paired = false) => ({ browser_id, name, paired });
  // Ruling 38: Brave, Vivaldi, Chromium and Chrome Beta all say "chrome"; Edge and Opera say themselves.
  for (const id of ["chrome", "brave", "vivaldi", "chromium", "chrome_beta"]) assert.equal(X.isOther(stores, store(id), { name: "chrome" }), false, id);
  for (const id of ["edge", "opera"]) assert.equal(X.isOther(stores, store(id), { name: id }), false, id);
  assert.equal(X.isOther(stores, store("edge"), { name: "chrome" }), true);
  assert.equal(X.isOther(stores, store("brave"), { name: "edge" }), true);
  assert.equal(X.isOther(stores, store("edge"), { name: "Work", app: "edge" }), false, "one its owner named is known by its app");
  const pick = (list, id, known = [], left = []) => X.newcomer({ browsers: list }, known, { other: other(id), left })?.browser_id;
  // Chromium has the extension too, unpaired and listed first: Edge is the one chosen, unpaired or paired.
  assert.equal(pick([row("c", "chrome"), row("e", "edge")], "edge"), "e");
  assert.equal(pick([row("c", "chrome"), row("e", "edge", true)], "edge"), "e");
  // The link pasted into Chrome instead: Chrome answered, whatever Edge does.
  assert.equal(pick([row("e", "edge"), row("c", "chrome", true)], "edge"), "c");
  // Of two that both say "chrome", the one paired is the one the link was pasted into.
  assert.equal(pick([row("c", "chrome"), row("b", "chrome", true)], "brave"), "b");
  // Another profile's browser never is; nor one an earlier setup paired and left, whatever it is called.
  assert.equal(pick([row("c", "chrome", true)], "edge", ["c"]), undefined);
  assert.equal(pick([row("c", "chrome", true)], "edge", [], ["c"]), undefined);
  assert.equal(pick([row("c", "chrome", true), row("e", "edge")], "edge", [], ["c"]), "e");
  assert.equal(pick([row("b", "chrome", true)], "chrome", [], ["b"]), undefined, "Brave's, left behind, is not Chrome's answer");
  assert.equal(pick([row("e", "edge", true)], "edge", [], ["e"]), undefined, "nor its own: nobody pasted this link into it");
  // As the real `bsk` lists them: Chromium unpaired and first, then Chrome and Edge. Edge chosen never takes another's name.
  const real = JSON.parse(readFileSync(new URL("../../../crates/proto/tests/fixtures/bsk/0.6.0-browsers-3.json", import.meta.url), "utf8")).map((b) => row(b.instance_id, b.browser_name));
  assert.deepEqual(real.map((b) => b.name), ["chrome", "chrome", "edge"]);
  assert.equal(pick(real, "edge"), "940da8ca", "Edge, not paired yet, before the Chromium listed first");
  assert.equal(pick(real.slice(0, 2), "edge"), undefined, "its extension not there yet: nobody answered");
  assert.equal(pick(real.map((b) => ({ ...b, paired: b.name === "edge" })), "edge"), "940da8ca");
  // Another that only has the extension has answered nothing: the one chosen is still waited for.
  assert.equal(pick([row("c", "chrome")], "edge"), undefined);
  // One that may be another by its name alone gives way to one that is not, and to one paired.
  const unsure = (b) => b.browser_id === "c";
  const pickSure = (list) => X.newcomer({ browsers: list }, [], { other: other("chrome_beta"), unsure })?.browser_id;
  assert.equal(pickSure([row("c", "chrome"), row("n", "chrome")]), "n");
  assert.equal(pickSure([row("c", "chrome"), row("n", "chrome", true)]), "n");
  assert.equal(pickSure([row("c", "chrome")]), "c", "alone, it may still be the one");
});

test("the rows with several browsers there: another's extension is not this one's, and Copy link once the store opened", () => {
  assert.match(EXT, /if \(!seen\(\) && \(b \|\| \(s\.extension_connected && !s\.browsers\?\.length\)\)\)/, "a second browser waits for its own extension, never the first one's");
  assert.match(EXT, /const one = paired\(\) \? s\.browsers\?\.find\(\(x\) => x\.browser_id === browserId\(\)\) : newcomer\(/, "once paired it stays the one");
  assert.match(EXT, /const b = one && unsure\(one\) \? undefined : one;/, "one that may be another browser's is never said to be connected");
  assert.match(EXT, /if \(!opened\(\)\) for \(const b of s\.browsers \?\? \[\]\) if \(b\.browser_id\) early\.add\(b\.browser_id\);/, "one that comes once the store page was opened is the one chosen");
  assert.match(EXT, /\(seen\(\) \|\| opened\(\) \|\| maybe\(\)\) && !paired\(\) \?/, "an extension whose pairing was let go is not listed until it is paired again");
});

test("the pairings left behind: every one no profile holds, but this setup's own, until it has made a link", () => {
  const status = (paired_ids, browsers = []) => ({ paired_ids, browsers });
  const at = (o = {}) => ({ linked: false, held: [], ...o });
  // Listed by the machine, open or closed; those a profile holds are theirs.
  assert.deepEqual(X.leftBehind([], status(["b", "c"]), at({ held: ["c"] })), ["b"]);
  // One first seen on a later read is left behind too, as long as no link was made.
  assert.deepEqual(X.leftBehind([], status(["b"]), at()), ["b"]);
  assert.deepEqual(X.leftBehind(["b"], status(["b", "c"]), at()), ["b", "c"]);
  // This setup's own, paired before Connect failed, answers again.
  assert.deepEqual(X.leftBehind([], status(["b"]), at({ own: "b" })), []);
  // A link made: a browser newly paired is the answer, and one left behind stays so until it is let go.
  assert.deepEqual(X.leftBehind(["b"], status(["b", "c"]), at({ linked: true })), ["b"]);
  assert.deepEqual(X.leftBehind(["b"], status(["c"]), at({ linked: true })), []);
  assert.deepEqual(X.leftBehind([], status(["b"]), at({ linked: true })), [], "let go, then paired again: it answers");
  // A helper that lists no pairings: what answers paired is all there is to go by.
  assert.deepEqual(X.leftBehind([], { browsers: [{ browser_id: "b", name: "x", paired: true }, { browser_id: "c", name: "x", paired: false }] }, at()), ["b"]);
});

test("Ruling 44: the rows run from here only on this machine's own hub, warmed as the sheet opens; a step in flight waits (K21)", () => {
  assert.match(EXT, /if \(offered\) hubHereKnown\(\);/, "the workspace is asked for as the sheet opens, not at the first press");
  assert.match(EXT, /const hubHere = createMemo<boolean \| null>\(\(prev\) => \(hubHereKnown\(\) \? hubIsHere\(\) : \(prev \?\? null\)\)\);/, "latched once known: a later catch-up never takes the rows (or Connect, or focus) away mid-setup");
  assert.match(EXT, /const at = \(\) => offered && x\.here\(\) && hubHere\(\) === true && proof\(\) === true;/, "never the rows where the hub this screen is connected to is another machine's");
  assert.doesNotMatch(EXT, /const at = [^;]*hubIsHere\(\)/, "the rows read the latched answer, not the live one");
  assert.match(EXT, /const finding = \(\) => offered && x\.here\(\) && !waited\(\) && proof\(\) !== false && hubHere\(\) !== false && \(proof\(\) === null \|\| hubHere\(\) === null\);/, "either half known false says where to finish at once, without waiting on the other");
  assert.match(EXT, /const waiting = setTimeout\(\(\) => setWaited\(true\), hubHereWaitMs\(\)\);\s*onCleanup\(\(\) => clearTimeout\(waiting\)\);/, "finding out is bounded (offline, a large workspace's first catch-up): the note shows after the step's own wait");
  assert.match(source("settings/integrations/api.ts"), /\(await hubIsHereSoon\(\)\) \? await hostProof\(\) : ""/, "the step that sends the proof still asks again (pairStep)");
  assert.match(EXT, /last: \(\) => \(uni \|\| at\(\) \|\| finding\(\) \? null :/, "no 'finish on the machine' while it is still finding out");
  assert.match(EXT, /aria-busy=\{busy\(\) === "open" \? "true" : undefined\}/, "Open store says it waits");
  assert.match(EXT, /aria-busy=\{busy\(\) === "link" \? "true" : undefined\}/, "Copy link says it waits");
  assert.match(EXT, /const openStore = async \(\) => \{\s*const s = store\(\);\s*if \(!s \|\| busy\(\)\) return;/, "a second Open store press while one is in flight is not taken");
  assert.match(EXT, /const newLink = async \(\) => \{\s*if \(busy\(\)\) return;/, "nor a second Copy link");
  assert.equal((EXT.match(/\.finally\(\(\) => setBusy\(""\)\)/g) ?? []).length, 2, "the wait ends with the step, refused or not");
});

test("Ruling 40: cancel takes off the tool the sheet added, naming its profile; the link is always let go", () => {
  assert.match(EXT, /const cancelPairing = \(\) => \{\n\s*if \(!started \|\| again \|\| backedOut\) return undefined;/, "Pair X again never cancels: the hub's cancel would stop the helper's service (#14650 R1)");
  assert.match(EXT, /const mine = named\(\);\n\s*const args = \{ remove_helper: toolAdded, \.\.\.mine \};\n\s*const off = \(\) => pairStep\(e\.id, "cancel", args\);/, "what it names is read at once: Back clears it while the steps are on their way");
  assert.match(EXT, /const ids = \[\.\.\.made\];\n\s*made\.clear\(\);\n\s*own = undefined;\n\s*if \(!ids\.length\) return off\(\);/, "every browser this sheet paired is unpaired first, and none it did not");
  assert.match(EXT, /cancel: \(\) => \{\n\s*dropPairLink\(\);\n\s*return cancelPairing\(\);/, "the frame's cancel, through the one call");
  assert.equal(EXT.match(/pairStep\(e\.id, "cancel"/g).length, 1, "one cancel, and only that one");
  // The frame takes back what it made only once that step is done (its profile is named in it).
  assert.match(source("settings/integrations/SetupSheet.tsx"), /if \(ending instanceof Promise\) void ending\.catch\(\(\) => undefined\)\.finally\(undo\);/);
  assert.match(EXT, /onCleanup\(\(\) => dropPairLink\(\)\)/);
});

/**
 * The pairing's own body with no page (`loadTsx`), taken through Continue, Copy link, the browser that answers paired
 * once it has the link (one paired before it is an earlier setup's: `leftBehind`) and a test that passes, up to
 * Connect. The sheet is a stand-in whose `finish` waits for `ends` (the owner's Off on its way).
 */
async function pairedUpToConnect({ again } = {}) {
  const sent = [];
  let parts;
  let ends;
  let stage = "idle";
  let gen = 0;
  let linked = false;
  let look;
  const signals = {
    createSignal: (v) => [() => v, (next) => (v = typeof next === "function" ? next(v) : next)],
    createMemo: (f) => () => f(),
    createEffect: () => {},
    onCleanup: () => {},
  };
  const api = {
    integrationRows: () => ({ profiles: () => (again ? [again] : []) }),
    profilesOf: (all) => all,
    browserIdOf: (p) => p?.fields?.browser_id ?? "",
    browserAppOf: (p) => p?.fields?.browser_app ?? "",
    hostProofOffered: () => true,
    hostProof: async () => "proof",
    hubHereKnown: () => true,
    hubIsHere: () => true,
    install: async () => ({ ok: true, output: { installed: true } }),
    pairPoll: async () => ({ ok: true, output: { browsers: [{ name: "Chrome", app: "Google Chrome", browser_id: "chrome-1", paired: linked }] } }),
    pairStep: async (_, step, extra) => (sent.push([step, extra]), step === "start" && (linked = true), { ok: true }),
    profileUpdate: async () => ({ ok: true }),
    noteTested: () => {},
    dropPairLink: () => {},
  };
  // The rows are drawn once, before Continue, so "Copy link" is pressed through its own handler.
  const patch = (src) => {
    assert.equal(src.split("\n  x.use({").length, 2, "the body hands its parts over once");
    return src.replace("\n  x.use({", "\n  x.copyLink = newLink;\n  x.use({");
  };
  const M = await loadTsx(`${DIR}/ExtensionPairSetup`, { ...real, "solid-js": signals, "./api": api, "./SetupSheet": { freeName: (n) => n } }, { patch });
  const x = {
    entry: byId("your-browser"),
    way: { extension_pair: { stores: [{ browser: "chrome", name: "Chrome", label: "Chrome Web Store" }] } },
    again,
    request: {},
    here: () => true,
    host: () => "nod_a",
    hostName: () => "Studio",
    conn: () => undefined,
    catalog: () => CAT,
    stage: () => stage,
    gen: () => gen,
    live: (g) => g === gen,
    now: () => 0,
    to: (s) => (gen++, (stage = s)),
    say: () => {},
    every: (_, f) => (look = f),
    whileInstalling: (_name, work) => work(),
    words: (r, w) => r || w,
    connection: async () => ({ id: "icn_1" }),
    profile: async () => ({ id: "ipr_1" }),
    takeBack: async () => void sent.push(["takeBack"]),
    finish: () => new Promise((r) => (ends = r)),
    use: (p) => (parts = p),
    Can: () => null,
  };
  const page = { document: globalThis.document, requestAnimationFrame: globalThis.requestAnimationFrame };
  globalThis.document = { querySelector: () => null, body: {}, activeElement: null };
  globalThis.requestAnimationFrame = () => 0;
  const rest = () => new Promise((r) => setTimeout(r, 0));
  M.ExtensionPairSetup({ x });
  await rest();
  parts.act().on();
  await rest();
  assert.equal(parts.act().label, "Connect");
  assert.equal(parts.act().disabled, true, "not paired until the link is copied");
  await x.copyLink();
  look();
  await rest();
  assert.equal(parts.act().disabled, false, "its test passed");
  sent.length = 0;
  parts.act().on();
  await rest();
  assert.equal(typeof ends, "function", "Connect reached the sheet's finish, still on its way");
  return { parts, sent, rest, stage: () => stage, ends: () => ends(), restore: () => Object.assign(globalThis, page) };
}
/** The browser this sheet paired is unpaired first, then its pairing called off. */
const CALLED_OFF = [
  ["revoke", { browser_id: "chrome-1", profile: "ipr_1" }],
  ["cancel", { remove_helper: true, profile: "ipr_1" }],
];

test("#54904: Cancel while the sheet's last write is on its way, or after it was refused, calls the pairing off on its machine", async () => {
  const s = await pairedUpToConnect();
  try {
    const off = s.parts.cancel();
    assert.ok(off instanceof Promise, "the sheet waits for it before it takes the profile back");
    await off;
    assert.deepEqual(s.sent, CALLED_OFF);
  } finally {
    s.restore();
  }
  // Refused: `finish` ended with the sheet still open, and Cancel follows.
  const b = await pairedUpToConnect();
  try {
    b.ends();
    await b.rest();
    await b.parts.cancel();
    assert.deepEqual(b.sent, CALLED_OFF);
  } finally {
    b.restore();
  }
});

test("#54904: Back while the sheet's last write is on its way calls the pairing off, then takes its rows back, once", async () => {
  const s = await pairedUpToConnect();
  try {
    s.parts.alt().on();
    await s.rest();
    assert.equal(s.stage(), "idle");
    assert.deepEqual(s.sent, [...CALLED_OFF, ["takeBack"]]);
    assert.equal(s.parts.cancel(), undefined, "a close after it cancels nothing twice");
    await s.rest();
    assert.equal(s.sent.length, 3);
  } finally {
    s.restore();
  }
});

test("#54904: Pair again is still never called off, its last write on its way or not", async () => {
  const s = await pairedUpToConnect({ again: { id: "ipr_0", name: "Chrome", fields: { browser_id: "chrome-1", browser_app: "Google Chrome" } } });
  try {
    assert.equal(s.parts.cancel(), undefined);
    assert.deepEqual(s.sent, []);
  } finally {
    s.restore();
  }
});

test("the pairing link is never drawn, logged or kept: copyPairLink alone reads it", () => {
  assert.match(EXT, /copyPairLink\(\)/);
  assert.doesNotMatch(EXT, /\{link\}|\.link\b|pairLink\b|sign_in_link|ws:\/\//, "no link in the extension's source");
  for (const f of FILES) assert.doesNotMatch(source(f), /\{\s*[a-z]*[lL]ink\(\)\s*\}/, `${f} draws no link value`);
});

// ------------------------------------------------------------------ NI-W4: a vault's sheet, unlocked per lease in Inbox

test("NI-W4: a vault's sheet says it unlocks per lease in Inbox, as one fact, never a dead end; OpenBao's verify token is never kept", () => {
  const body = KINDS.slice(KINDS.indexOf("function VaultKind"), KINDS.indexOf("\nfunction ", KINDS.indexOf("function VaultKind") + 10));
  // The dead end from before is said only where the hub does not offer the unlock per lease.
  assert.equal(body.match(/vaultCannot\(/g)?.length, 2);
  assert.match(body, /\.\.\.\(offered\(\) \? \{\} : \{ made: \(\) => \(\{ reach: vaultCannot\(x\.entry\.name, word\) \}\) \}\)/);
  assert.equal(K.vaultCannot("Bitwarden", "Master password"), "Pill never keeps your master password, and cannot unlock Bitwarden from here yet. Until it can, agents cannot read from it.");
  assert.equal(`${C.VAULT_UNLOCKS.k} ${C.VAULT_UNLOCKS.v.toLowerCase()}`, C.VAULT_LOCKED.how.toLowerCase().replace(/^u/, "U"), "the same words as every other screen");
  assert.match(body, /<Show when=\{offered\(\)\} fallback=\{<Note>\{vaultCannot\(x\.entry\.name, word\)\}<\/Note>\}>\s*<Facts facts=\{\[\{ k: VAULT_UNLOCKS\.k, v: VAULT_UNLOCKS\.v \}\]\} \/>/, "one fact");
  assert.doesNotMatch(body, /VAULT_LOCKED|"Locked"/, "nothing is called locked before there is a vault");
  assert.match(body, /<Show when=\{tokenVault && offered\(\) &&/, "no verify token for a hub that would drop it");
  assert.match(body, /let token = tokenVault && offered\(\) \? \(verify\?\.read\(\) \?\? ""\) : "";/, "nor read for one");
  // Bitwarden's server, client_id and client_secret, OpenBao's address and namespace: the manifest's own inputs.
  assert.match(body, /const f = useInputs\(x, \{ onEnter: signIn \}\);/);
  // OpenBao's one-time verify token: sealed, `Not saved`, read once at the press and emptied before the sign-in runs.
  assert.match(body, /Verify token \(optional\) <span class="u-chip">Not saved<\/span>/);
  assert.match(body, /<SealedSecretField name=\{`Verify token for \$\{x\.entry\.name\}`\}/);
  assert.match(body, /onCleanup\(\(\) => verify\?\.clear\(false\)\)/);
  assert.ok(body.indexOf("verify?.clear(false);") < body.indexOf("void x.run("), "emptied before the sign-in runs");
  assert.equal(body.match(/verify\?\.read\(\)/g)?.length, 1, "read once");
  assert.ok(body.indexOf("verify?.read()") < body.indexOf("verify?.clear(false);\n    void x.run("), "read, then emptied, then handed over");
  // Handed over once, to the check alone: the second ask for it gets nothing.
  assert.match(body, /verify: \(\) => \{\s*const once = token;\s*token = "";\s*return once;/);
  const api = source("settings/integrations/api.ts");
  assert.match(api, /\.\.\.\(a\.verifyToken \? \{ verify_token: a\.verifyToken \} : \{\}\)/, "sent only when typed");
  assert.equal(K.vaultWord("BAO_TOKEN"), "Unlock token");
  assert.equal(K.vaultWord("BW_SESSION"), "Master password");
});

// ------------------------------------------------------------------ the glossary and the house rules

test("no mid-dot, no status dot, no 'Needs you', no raw 'Node' on screen, US spelling", () => {
  for (const f of [...FILES, "design/integrations.css"]) {
    const s = source(f);
    assert.doesNotMatch(s, /·|&middot;|&#183;/, `${f}: no mid-dot`);
    assert.doesNotMatch(s, /Needs you/, f);
    assert.doesNotMatch(s, /"Node\b|>Node\b|Favourite|Licence|Organisation/, f);
    assert.doesNotMatch(s, /orange|#f[0-9a-f]{2}[0-9]0{2}\b/i, `${f}: no orange`);
  }
  // Comments cite issues (`#19439`), never colours: only the rules are held to tokens.
  assert.doesNotMatch(source("design/integrations.css").replace(/\/\*[\s\S]*?\*\//g, ""), /#[0-9a-f]{3,6}\b/i, "tokens only");
});

/** What the foot reads of the machines: nowhere's (stranded's too) before gone's, as one word that changes only with the answer. */
const STANDING = /const standing = createMemo\(\(\) => \(nowhere\(\) \|\| stranded\(\) \? "nowhere" : gone\(\) \? "gone" : ""\)\);/;

test("gone host (Layer-3 #22465, Review 1 P2-2): no Add on a machine that is gone; what is said and opened is what the page offers", () => {
  assert.match(SHEET, /const gone = \(\) => hostGone\(\) && stage\(\) !== "working" && stage\(\) !== "done";/);
  // Reachable: a connection's machine revoked keeps `default_node_id` (defHost), and a profile's keeps `node_id`.
  assert.match(SHEET, /if \(!perOne && conn\(\)\?\.default_node_id\) return conn\(\)!\.default_node_id!;/);
  assert.match(SHEET, /if \(again\) return profileMachine\(conn\(\), again\);/);
  // Each case, in Detail's order: one per machine (a paired browser), a vendor's sign-in, a companion's, else Move.
  assert.match(SHEET, /each\(\) \? \(kind\(\) === "extension_pair" \? "pair" : "each"\) : e\.tier === "remote" \? "remote" : companion\(\) \? "tied" : "move"/);
  assert.match(SHEET, /const companion = \(\): Entry \| undefined => \(e\.tier !== "remote" \? signsInWith\(props\.catalog\(\), e\) : undefined\);/, "tied as Detail's: a companion, never for a vendor's server");
  assert.match(
    SHEET,
    /c === "pair" \? "The machine this browser was paired on is gone\." : c === "each" \? "The machine that keeps this profile is gone\." : `The machine that keeps \$\{e\.name\} is gone\.`;/,
  );
  for (const said of [
    "`${lost} Pair another browser instead.`",
    "`${lost} Add a new profile on another machine instead.`",
    "`${lost} Disconnect it on its page, then connect it again.`",
    "`${lost} Move ${companion()!.name} to another machine first.`",
    "`${lost} Move it to another machine on its page first.`",
  ])
    assert.ok(SHEET.includes(said), said);
  assert.match(SHEET, /const goneTo = \(\): Entry => \(goneCase\(\) === "tied" \? companion\(\)! : e\);/, "a companion's page, else its own");
  // The foot: gone decided before the list of ways and before the kind's own act.
  const foot = SHEET.slice(SHEET.indexOf("const foot = () => {"), SHEET.indexOf("// The kind is drawn again"));
  assert.match(SHEET, STANDING);
  const at = foot.indexOf('if (standing() === "gone") {');
  assert.ok(at > 0 && at < foot.indexOf("if (listing())") && at < foot.indexOf("parts.act?.()"), "gone before listing (M3) and the kind's Add");
  const g = foot.slice(at, foot.indexOf("if (listing())"));
  // M1: another page is opened by goTo; on that page already, never a go(): Show machine (Move) or Close. One held back
  // from the catalog has no page: Close alone, and what is lost with no page named.
  assert.match(SHEET, /const gonePage = \(\) => settingsPathOf\(goneTo\(\)\)\.length > 0;/);
  assert.match(SHEET, /if \(!gonePage\(\)\) return lost;\s*switch \(c\) \{/);
  assert.match(g, /if \(gonePage\(\) && !goneHere\(\)\) \{[\s\S]*?<Btn onClick=\{close\}>Cancel<\/Btn>\s*<Btn kind="pri" onClick=\{\(\) => goTo\(goneTo\(\)\.id\)\}>\s*\{`Open \$\{goneTo\(\)\.name\}`\}/);
  assert.match(g, /if \(!gonePage\(\) \|\| goneCase\(\) !== "move"\) \{\s*return \(\s*<Btn kind="pri" onClick=\{close\}>\s*Close\s*<\/Btn>/);
  assert.match(g, /<Btn kind="pri" onClick=\{showRunsOn\}>\s*Show machine\s*<\/Btn>/);
  assert.doesNotMatch(g.replace(/\/\/.*$/gm, ""), /openIntegrations\(|\bgo\(/, "no address written from the gone foot itself");
  assert.match(SHEET, /const goneHere = \(\) => hashOf\(place\(\)\) === hashOf\(settingsAt\("integrations", goneTo\(\)\.id\)\);/);
  const show = SHEET.slice(SHEET.indexOf("const showRunsOn = () => {"), SHEET.indexOf("// ---------------------------------------------------------------- \"Can do\""));
  assert.match(show, /close\(\);[\s\S]*document\.getElementById\("int-host"\)\?\.closest\("section"\)[\s\S]*scrollIntoView\(\{ block: "center" \}\)[\s\S]*select:not\(:disabled\), button:not\(:disabled\), \[role=switch\][\s\S]*\.focus\(/);
  assert.doesNotMatch(show, /go\(|openIntegrations\(/);
  // The body: why, in the kind's place; no way choice, list of ways, Runs on or what it says under it (M3).
  assert.match(SHEET, /<Show when=\{gone\(\)\}>\s*<Note fault>\{goneSays\(\)\}<\/Note>\s*<\/Show>\s*(?:\{\/\*[^{}]*\*\/\}\s*)?<Show when=\{guide\(\)\}>\s*<SetupGuide [^>]*\/>\s*<\/Show>\s*<Show when=\{wayGone && !gone\(\)\}>\s*<Note>\{wayGone\}<\/Note>\s*<\/Show>\s*<Show when=\{stage\(\) !== "done" && !gone\(\) && !wayGone\}>\s*<For each=\{wayKey\(\)\}>/);
  assert.match(SHEET, /const guide = \(\) => \(listing\(\) \|\| stage\(\) === "done" \|\| gone\(\)[^?]*\? "" : guideOnSheet\(/, "and goes with them");
  assert.match(SHEET, /<Show when=\{fault\(\) && !gone\(\)\}>/);
  assert.match(SHEET, /ways && !listing\(\) && idle\(\) && !gone\(\) \? \(\s*linkScoped \?[\s\S]*?<LinkScopes[\s\S]*?<WaysChoice/);
  assert.match(SHEET, /<Show when=\{listing\(\) && !gone\(\)\}>\s*<WaysList/);
  assert.match(SHEET, /<Show when=\{!nowhere\(\) && !listing\(\) && idle\(\) && !gone\(\) && !wayGone && host\(\)\}>\s*<div class="um-int-setup-on">/);
  assert.match(SHEET, /<Show when=\{!nowhere\(\) && !listing\(\) && idle\(\) && !gone\(\) && !wayGone && last\(\)\}>/);
  // A profile whose way in this hub stopped offering: said the same way, with Close alone, and never for a new profile.
  assert.match(SHEET, /const wayGone = again\?\.provider && !ways \? `\$\{again\.name\} signed in a way this Pill does not offer now\./);
  assert.match(foot, /^const foot = \(\) => \{\s*ver\(\);\s*if \(wayGone\) \{\s*return \(\s*<Btn kind="pri" onClick=\{close\}>\s*Close\s*<\/Btn>/);
});

test("Layer-4 (#22465, Review 1 M2, N4): focus is handed on when the switch or the sign-in goes, and why is said", () => {
  const h = SHEET.slice(SHEET.indexOf("const handOn = () =>"), SHEET.indexOf("let switchWas = false;"));
  assert.match(h, /if \(ends\.closed \|\| stage\(\) === "working"\) return;/, "never during a wait");
  assert.match(h, /if \(!sheet \|\| focusIn\(sheet, at\)\) return;/, "a focus still in the sheet stays");
  // ...where the member can still reach it: never under a part hidden under a note (#40777 P2-1), in to() as well.
  assert.match(SHEET, /const focusIn = \(sheet: HTMLElement, at: Element \| null\): boolean => !!at && at !== document\.body && sheet\.contains\(at\) && !at\.closest\("\[hidden\]"\);/);
  assert.match(SHEET, /const lost = !focusIn\(sheet, at\);/);
  assert.match(h, /\(sheet\.querySelector<HTMLButtonElement>\("\.u-sheet-f \.u-btn\.pri:not\(:disabled\)"\) \?\? sheet\)\.focus\(\{ preventScroll: true \}\)/);
  const fx = SHEET.slice(SHEET.indexOf("let switchWas = false;"), SHEET.indexOf("const runsOn = () =>"));
  assert.match(fx, /\(\) => offerProxy\(\) && letsIn\(\)/, "watches what draws the switch");
  assert.match(fx, /if \(shown \|\| !was\) return;\s*setAsking\(false\);\s*handOn\(\);/, "its confirm goes with it (N4)");
  assert.match(
    fx,
    /\(now\) => \{[\s\S]*?if \(now === was\) return;\s*if \(now\) \{\s*setAsking\(false\);\s*say\(now === 3 \? nowhereSays\(\) : goneSays\(\)\);\s*\}\s*handOn\(\);/,
    "gone mid-sheet: the confirm let go (#40777 M1), said, focus handed on (M2)",
  );
});

// ------------------------------------------------------------------ Review 2 #24889 residuals (N1 to N4)

test("#24889 N1: a sheet opened on a gone machine says why on open too, and its comment says so", () => {
  const fx = SHEET.slice(SHEET.indexOf("let switchWas = false;"), SHEET.indexOf("const runsOn = () =>"));
  // `goneWas` starts at 0 (not gone), so the effect's first run (the sheet opened gone) says why and hands the focus on.
  assert.match(fx, /let goneWas = 0;\s*createEffect\(\s*\(\) => \(nowhere\(\) \? 3 : gone\(\) \? \(stranded\(\) \? 2 : 1\) : 0\),/);
  const note = fx.slice(fx.indexOf("// The machine is gone"), fx.indexOf("let goneWas = 0;"));
  assert.match(note, /on open \(the sheet opened on it\), or once the sheet is open/);
  assert.match(note, /on open as well/);
  assert.doesNotMatch(note, /while the sheet is open/, "never says it is only mid-sheet");
});

test("#24889 N2: the companion the gone copy names is Detail's own (signsInWith on the entry), never a way's", () => {
  assert.match(SHEET, /import \{[^}]*\bsignsInWith\b[^}]*\} from "\.\/catalog";/);
  const c = SHEET.slice(SHEET.indexOf("const companion = "), SHEET.indexOf("const goneCase = "));
  assert.doesNotMatch(c, /wayOf\(|requires_integrations/, "never the chosen way's requires_integrations");
  assert.match(source(`${DIR}/Detail.tsx`), /const need = \(\) => signsInWith\(catalog\(\), e\(\)\);\s*const tied = \(\) => !!need\(\);/);
  // One rule, in one place: Detail re-exports the catalog's.
  const detail = source(`${DIR}/Detail.tsx`);
  assert.match(detail, /\bsignsInWith\b[^}]*\} from "\.\/catalog";/);
  assert.match(detail, /^export \{ signsInWith \};$/m);
  assert.doesNotMatch(detail, /export const signsInWith/);
  const way = { ...byId("github"), setup: { requires_integrations: [], providers: [{ id: "x", requires_integrations: ["agent-browser"] }] } };
  assert.equal(C.signsInWith(CAT, way), undefined, "a way's own requires_integrations is never the companion");
  const own = { ...byId("github"), setup: { requires_integrations: ["agent-browser"] } };
  assert.equal(C.signsInWith(CAT, own)?.id, byId("agent-browser").id);
});

test("#31489: a tool's install and check failures say the tool's own reason (toolFailureWords), the hub's stay plainWords", async () => {
  const { toolFailureWords } = await load("shell/refusals");
  // Wave 2C: each goes through `failureCopy`, whose one line is `toolFailureWords`' (a tool's) or `plainWords`' (the hub's).
  assert.match(SHEET, /import \{ copyAs, failureCopy \} from "\.\/failureCopy";/);
  assert.match(SHEET, /const toolWords = \(reason: string, fallback: string\) => keepRaw\(failureCopy\(reason, fallback, "tool"\)\);/);
  assert.match(SHEET, /const words = \(reason: string, fallback: string\) => keepRaw\(failureCopy\(reason, fallback, "hub"\)\);/);
  assert.match(SHEET, /return a\.ok \? "" : toolWords\(a\.reason, `\$\{e\.name\} could not be added to \$\{hostName\(\)\}\.`\);/, "the install says npm's reason");
  assert.match(SHEET, /\n\s+toolWords,\n\s+detailsOf: /, "the kinds are given it, and what each failure said in full");
  assert.match(KINDS, /setProbeError\(generic \? probeFailed\(\) : x\.toolWords\(a\.reason, probeFailed\(\)\)\);/, "a check's error is said; an unsafe or empty one says the check failed, never nothing");
  assert.match(KINDS, /setWhy\(\(a\.ok \? x\.words : x\.toolWords\)\(k\.reason, `\$\{tool\.name\} could not be added/, "a needed tool's install says its reason; a refused connect stays the hub's words");
  assert.match(SHEET, /reason: words\(a\.reason, `\$\{e\.name\} did not connect\.`\)/, "the hub's own refusals stay plainWords");
  // What the sheet shows for the failures seen live (#31489): Exa's npm install and a Calendar check.
  assert.equal(
    toolFailureWords("the install failed: npm error code ETARGET npm error notarget No matching version found for exa-mcp-server@3.5.2 with a date before 12/12/2026.", "Exa could not be added to MacBook."),
    "The install failed: No matching version found for exa-mcp-server@3.5.2 with a date before 12/12/2026",
  );
  assert.equal(toolFailureWords("Error: Calendar access denied", ""), "Calendar access denied");
  assert.equal(toolFailureWords("No such file or directory (os error 2)", ""), "", "an unsafe check error stays hidden");
});

test("#24889 N3: a picked machine gone mid-sheet is let go before rows are made; after, the pick holds for retry and undo", () => {
  const fx = SHEET.slice(SHEET.indexOf("// A machine picked for a sign-in not begun"), SHEET.indexOf("const runsOn = () =>"));
  assert.match(
    SHEET,
    /const lostPick = \(\) => !!picked\(\) && !rowsMade\(\) && stage\(\) !== "working" && !!props\.machines\.loaded\?\.\(\) && !props\.machines\(\)\.some\(\(m\) => m\.id === picked\(\)\);/,
  );
  assert.match(fx, /createEffect\(lostPick, \(lost\) => \{\s*if \(lost\) setPicked\(""\);\s*\}\);/);
  // With the pick let go, Runs on falls back to defHost (a live machine) and never shows the gone-host Move sheet.
  assert.match(SHEET, /const host = \(\) => \(picked\(\) && !lostPick\(\) \? picked\(\) : defHost\(\)\);/);
  // After rows are made the host is fixed and undo takes them back from host(): the pick it was made with.
  assert.match(SHEET, /const fixedHost = \(\) => \(!!again && !\(props\.unified && !props\.unified\.fixed\)\) \|\| rowsMade\(\)/);
  // (The take-back is `madeRows.ts`'s, given the sheet's own `host()`, read as each take-back begins.)
  assert.match(SHEET, /const undo = \(\) => ours\.undo\(\);/);
  assert.match(SHEET, /const ours = madeRows\(\{[^]*?\n\s+host: \(\) => host\(\),\n\s+\}\);/);
  const made = readFileSync(resolve(SRC, "settings/integrations/madeRows.ts"), "utf8");
  const undo = made.slice(made.indexOf("undo: () => {"), made.indexOf("takeBack: async"));
  assert.match(undo, /const at = d\.host\(\);/);
  // rowsMade is never set back: once made, the pick is never cleared under a retry or a take-back.
  assert.doesNotMatch(SHEET, /setRowsMade\(false\)/);
  assert.equal((SHEET.match(/setPicked\(""\)/g) ?? []).length, 1, "the pick is let go in one place only");
});

test("#24889 N4: gone with no live machine left (a profile signed in again included) promises no Move or new profile", () => {
  // Never one held back from the catalog, which has no page to be moved on: a machine added would not help it.
  assert.match(SHEET, /const stranded = \(\) => gone\(\) && gonePage\(\) && !elig\(\)\.some\(\(n\) => n\.ok\);/);
  assert.match(SHEET, /const nowhere = \(\) => !again && /, "nowhere still leaves a sign-in made again to gone");
  const says = SHEET.slice(SHEET.indexOf("const goneSays = (): string => {"), SHEET.indexOf("/** The page that offers it"));
  const at = says.indexOf("if (stranded()) return `${lost} ${nowhereSays()}`;");
  assert.ok(at > 0 && at < says.indexOf("switch (c)"), "said before any case's way on");
  // Its foot is nowhere's: Close and Add a machine, before the gone foot's Open, Show machine or Close.
  const foot = SHEET.slice(SHEET.indexOf("const foot = () => {"), SHEET.indexOf("// The kind is drawn again"));
  assert.match(SHEET, STANDING);
  const none = foot.indexOf('if (standing() === "nowhere") {');
  assert.ok(none > 0 && none < foot.indexOf('if (standing() === "gone") {'));
  assert.match(foot, /if \(standing\(\) === "nowhere"\) \{[\s\S]*?<Btn onClick=\{close\}>Close<\/Btn>[\s\S]*?go\(settingsAt\("places"\)\);[\s\S]*?Add a machine/);
});

// ------------------------------------------------------------------ Review 1 #25097 minors (m1, m2)

test("#25097 m1: host() skips a lost pick by the effect's own test, so gone() never flips on for one flush", () => {
  // One predicate, read by both: host() falls back the same flush the machines change, before the effect clears it.
  const lost = SHEET.indexOf("const lostPick = () =>");
  const host = SHEET.indexOf("const host = () =>");
  assert.ok(lost > 0 && lost < host, "lostPick is declared before host() reads it");
  assert.match(SHEET.slice(host, SHEET.indexOf("\n", host)), /picked\(\) && !lostPick\(\) \? picked\(\) : defHost\(\)/);
  assert.equal((SHEET.match(/lostPick\(\)|createEffect\(lostPick,/g) ?? []).length, 2, "read by host() and keyed by the effect, nowhere else");
  // gone() is hostGone()'s, which reads host(): a lost pick is never the host, so never the gone one.
  assert.match(SHEET, /const hostGone = \(\) => !!host\(\) && !machine\(\) && !!props\.machines\.loaded\?\.\(\);/);
  // After rows are made (or during a create) lostPick is false: the pick holds, and a gone one there is gone()'s.
  const body = SHEET.slice(lost, SHEET.indexOf("\n", lost));
  assert.match(body, /!rowsMade\(\)/);
  assert.match(body, /stage\(\) !== "working"/);
});

test("#25097 m2: a move between gone with a machine left and gone with none (stranded) is said again and hands the focus on", () => {
  const fx = SHEET.slice(SHEET.indexOf("let goneWas = 0;"), SHEET.indexOf("// A machine picked for a sign-in not begun"));
  assert.match(fx, /createEffect\(\s*\(\) => \(nowhere\(\) \? 3 : gone\(\) \? \(stranded\(\) \? 2 : 1\) : 0\),/, "keyed on what is said, not on gone() alone");
  assert.match(fx, /const was = goneWas;\s*goneWas = now;\s*if \(now === was\) return;\s*if \(now\) \{\s*setAsking\(false\);\s*say\(now === 3 \? nowhereSays\(\) : goneSays\(\)\);\s*\}\s*handOn\(\);/);
  // What is said changes with it: stranded's sentence, else the case's way on; and the foot swaps (Close / Add a machine).
  const says = SHEET.slice(SHEET.indexOf("const goneSays = (): string => {"), SHEET.indexOf("switch (c)", SHEET.indexOf("const goneSays")));
  assert.match(says, /if \(stranded\(\)\) return/);
});

// ------------------------------------------------------------------ Review 1 #38746 sibling note (N4)

test("#38746 N4: no machine left to keep it (nowhere) mid-sheet is said as its note says it, and the focus is handed on", () => {
  const fx = SHEET.slice(SHEET.indexOf("let goneWas = 0;"), SHEET.indexOf("// A machine picked for a sign-in not begun"));
  // One effect for every note drawn in the fields' stead: nowhere (3) is read first, as the body draws its note before gone's.
  assert.match(fx, /\(\) => \(nowhere\(\) \? 3 : gone\(\) \? \(stranded\(\) \? 2 : 1\) : 0\)/);
  assert.match(fx, /\bsay\(now === 3 \? nowhereSays\(\) : goneSays\(\)\);/, "nowhere says its own note, never stranded's");
  // Back to the fields (a machine came back) nothing is said, but the foot under the focus is swapped: handed on all the same.
  assert.match(fx, /if \(now === was\) return;\s*if \(now\) \{[^}]*\}\s*handOn\(\);/);
  assert.equal((SHEET.match(/let goneWas = 0;/g) ?? []).length, 1, "one effect, so nowhere and stranded never both say");
  // The note and what is said are one sentence, in one place; stranded's adds why first.
  assert.match(SHEET, /const nowhereSays = \(\) => `\$\{e\.name\} needs \$\{needs\(e\)\}\$\{screen\(\) \? " with a screen" : ""\} that is connected\. None is\.`;/);
  assert.match(SHEET, /<Show when=\{nowhere\(\)\}>\s*<Note fault>\{nowhereSays\(\)\}<\/Note>/);
  assert.equal((SHEET.match(/that is connected\. None is\./g) ?? []).length, 1);
  assert.ok(SHEET.indexOf("const nowhereSays = ") < SHEET.indexOf("const goneSays = "), "declared before goneSays reads it");
  // handOn never takes a focus still in the sheet, nor moves it during a wait: safe on every change of the key.
  const h = SHEET.slice(SHEET.indexOf("const handOn = () =>"), SHEET.indexOf("let switchWas = false;"));
  assert.match(h, /if \(ends\.closed \|\| stage\(\) === "working"\) return;/);
});

// ------------------------------------------------------------------ the wait's words: the server's name alone

test("a sentence names the server alone, never the path typed after it", async () => {
  const FI = await loadTsx(`${DIR}/SetupFields`, { ...real, "solid-js": SOLID });
  const says = (way, values) => {
    const entry = shipped("vdirsyncer");
    let form;
    SOLID.createRoot((dispose) => {
      FI.Inputs({ way: entry.setup.providers.find((w) => w.id === way), ways: entry.setup.providers, name: entry.name, who: "Another server", values: () => values, setValue: () => {}, level: () => "standard", can: () => null, ref: (h) => (form = h) });
      dispose();
    });
    return [form.host(), form.testSays(), form.failSays()];
  };
  const long = "https://caldav.fastmail.com/dav/calendars/user/a.very.long.address.for.a.phone@example.com/";
  assert.deepEqual(says("custom", { caldav_url: long, username: "me" }), ["caldav.fastmail.com", "Signing in to caldav.fastmail.com.", "caldav.fastmail.com did not accept that sign-in."]);
  assert.equal(says("custom", { caldav_url: "https://dav.example.com:8443?x=1#y" })[0], "dav.example.com:8443", "its port is kept");
  assert.equal(says("nextcloud", { server: "https://cloud.example.com/nextcloud" })[0], "cloud.example.com");
  assert.equal(says("custom", {})[1], "Testing the sign-in with Another server.", "nothing typed yet");
});

// ------------------------------------------------------------------ the program's own browser sign-in, opened again

test("a page that ends on its own machine is opened again only there; one approved anywhere, from any device", () => {
  const google = `https://accounts.google.com/o/oauth2/v2/auth?client_id=1-a.apps.googleusercontent.com&redirect_uri=${encodeURIComponent("http://127.0.0.1:43817")}&state=s`;
  const device = "https://gitlab.com/oauth/device?user_code=ABCD-1234";
  const hosted = `https://vendor.example.com/authorize?redirect_uri=${encodeURIComponent("https://pill.example.com/oauth/callback")}`;
  for (const [url, ends] of [[google, true], ["https://a.example.com/?redirect_uri=http://localhost:1/cb", true], ["https://a.example.com/?redirect_uri=http://[::1]:1/", true], [device, false], [hosted, false], ["https://a.example.com/?redirect_uri=http://127.0.0.1.evil.example/", false], ["https://a.example.com/?redirect_uri=nonsense", false], ["not a page", false], [undefined, false]])
    assert.equal(K.endsOnItsMachine(url), ends, String(url));
  // The kind itself, on the machine and away from it, as its page comes while the step waits.
  const opened = [];
  const was = globalThis.window;
  globalThis.window = { open: (url) => opened.push(url) };
  try {
    for (const [here, url, offered] of [[true, google, true], [false, google, false], [true, device, true], [false, device, true], [false, hosted, true]]) {
      let parts;
      let run;
      let stage = "idle";
      SOLID.createRoot((dispose) => {
        KO.OauthKind({ x: { entry: shipped("vdirsyncer"), way: { flow: "oauth_pkce", login_args: ["login"] }, who: "Google", stage: () => stage, here: () => here, use: (p) => (parts = p), run: async (a) => void (run = a), Can: () => null } });
        parts.act().on();
        assert.deepEqual([run.step, run.stream], ["login", true]);
        stage = "working";
        assert.equal(parts.alt(), null, "no page yet");
        run.found({ url });
        SOLID.flush();
        const alt = parts.alt();
        assert.equal(alt?.label, offered ? "Open the page again" : undefined, `${here ? "at" : "away from"} the machine: ${url}`);
        opened.length = 0;
        alt?.on();
        assert.deepEqual(opened, offered ? [new URL(url).href] : []);
        stage = "idle";
        assert.equal(parts.alt(), null, "only while it waits");
        dispose();
      });
    }
  } finally {
    globalThis.window = was;
  }
});

test("a program's own browser sign-in that did not finish says so, never that the member closed the page", async () => {
  const { failureCopy } = await load(`${DIR}/failureCopy`);
  const { couldNotFinish } = await load(`${DIR}/remoteWords`);
  const KW = await loadTsx(`${DIR}/SetupKinds`, { ...real, "solid-js": SOLID, "./SetupFields": F, "./remoteWords": { couldNotFinish } }, { tail: "export { OauthKind };" });
  for (const [id, who, way] of [["whoop", "WHOOP", shipped("whoop").setup], ["vdirsyncer", "Google", { flow: "oauth_pkce", login_args: ["login"] }]]) {
    let parts;
    let run;
    SOLID.createRoot((dispose) => {
      KW.OauthKind({ x: { entry: shipped(id), way, who, again: undefined, stage: () => "idle", here: () => true, host: () => "m", values: () => ({}), use: (p) => (parts = p), run: async (a) => void (run = a), Can: () => null } });
      parts.act().on();
      dispose();
    });
    const unfinished = `${who}'s sign-in could not finish. Try again.`;
    // The flow's own sentence, and the sheet's for a stage with none of its own (a sign-in run out).
    assert.deepEqual([run.fail(), parts.fail(), parts.expired], [unfinished, unfinished, undefined]);
    // As the sheet reads each failure (`run`, then `words`): the program ended (its exit code or signal alone is left
    // out first), refused, crashed.
    const said = (reason) => failureCopy(BARE_EXIT_OF(reason) ? "" : reason, run.fail(), "hub").summary;
    for (const reason of ["whoop-ai-mcp ended with exit code 1", "whoop-ai-mcp was ended by a signal"]) assert.equal(said(reason), unfinished, reason);
    for (const reason of ["", '{"error":"access_denied"}', "`login` failed: os error 111", "Error: connect ECONNREFUSED\n    at TCPConnectWrap.afterConnect [as oncomplete] (node:net:1555:16)"]) assert.doesNotMatch(said(reason), /closed|approv/i, reason);
    assert.equal(said(""), unfinished);
    assert.equal(said("`login` failed: os error 111"), unfinished);
    // A plain reason is still said as it is.
    assert.equal(said("Mac Studio is away"), "Mac Studio is away");
  }
  assert.doesNotMatch(KINDS, /You closed the page before approving/);
});

test("a browser window's sign-in that did not finish says so, never that the member closed the window", async () => {
  const { failureCopy } = await load(`${DIR}/failureCopy`);
  const { couldNotFinish } = await load(`${DIR}/remoteWords`);
  // What Uber's window opens in is there already, and this device is no phone: its primary opens the window.
  const there = { integrationRows: () => ({ connections: () => [{ id: "icn_web", integration_id: "agent-browser" }] }), connectionOf: (rows, id) => rows.find((c) => c.integration_id === id) };
  const KW = await loadTsx(`${DIR}/SetupKinds`, { ...real, "solid-js": SOLID, "../../kit": { phone: () => false }, "./SetupFields": F, "./api": there, "./remoteWords": { couldNotFinish } }, { tail: "export { BrowserKind };" });
  const entry = shipped("uber");
  let parts;
  let run;
  SOLID.createRoot((dispose) => {
    KW.BrowserKind({ x: { entry, way: entry.setup, who: "Uber", again: undefined, catalog: () => CAT, stage: () => "idle", here: () => true, host: () => "m", hostName: () => "MacBook", values: () => ({}), detailsOf: () => "", use: (p) => (parts = p), run: async (a) => void (run = a), Can: () => null } });
    assert.equal(parts.act().label, "Open sign-in window");
    parts.act().on();
    dispose();
  });
  assert.deepEqual([run.step, run.stream], ["login", true]);
  const unfinished = "Uber's sign-in could not finish. Try again.";
  // The flow's own sentence, and the sheet's for a stage with none of its own; one run out is Pill's own time limit,
  // never blamed on Uber.
  assert.deepEqual([run.fail(), parts.fail(), parts.expired()], [unfinished, unfinished, "This sign-in ran out."]);
  assert.doesNotMatch(KINDS, /ended the session/);
  // As the sheet reads each failure (`run`, then `words`): a bare exit code or signal is left out first, then what is not plain.
  const said = (reason) => failureCopy(BARE_EXIT_OF(reason) ? "" : reason, run.fail(), "hub").summary;
  for (const reason of ["", "uber ended with exit code 1", "uber was ended by a signal", "`login` failed: os error 111", "Error: connect ECONNREFUSED\n    at TCPConnectWrap.afterConnect [as oncomplete] (node:net:1555:16)", '{"error":"access_denied"}']) {
    assert.equal(said(reason), unfinished, reason);
    assert.doesNotMatch(said(reason), /closed/i, reason);
  }
  // A plain reason is still said as it is.
  assert.equal(said("Mac Studio is away"), "Mac Studio is away");
  assert.doesNotMatch(KINDS, /The window was closed before you signed in/);
});

// ------------------------------------------------------------------ Review 1 #40777 residuals (M1, M2, Note A)
// The sheet's own Frame on Solid's real reactive core (the browser build, as LocalKind's rig above): its JSX draws
// nothing, so what a member would see is read from the sheet itself: the live region's words (`said`), whether the
// switch's confirm is open (`asking`), and where `handOn` puts the focus on a stand-in page. The switch is the sheet's
// own Toggle, pressed by its own `onChange`; the machines are a signal flipped mid-sheet, as `useMachines()` does.

const FRAME_HOOK =
  "  globalThis.__wbsFrame?.({ said, asking, nowhere, fieldsHeld, stage, to, kind, why, run, level, setLevel, setValues, callOff, takeBack, choose, wayInstead, switchTo, pickWay, makeSetup, foot, close });\n";
/** The hub a sheet that signs in talks to: each call by name, answered by the test that sets it. */
let hubNow = {};
/**
 * What the sheet asks of the hub, the address and the launcher, as they come; a test reads them, and may hold a create.
 * `request` is the launcher's own (launch.ts): the sheet asked for last, or none once closed.
 */
const did = { calls: [], at: "", connect: null, hub: undefined, request: null };
const note = (name, out) => (...a) => (did.calls.push([name, ...a]), out);
const hubCall = (name) => async (...args) => (did.calls.push([name, ...args]), (did.hub ?? hubNow)[name](...args));
/** The sheet's look for a sign-in already on the machine: none, but where a test gives it the real one. */
let adoptWith = NO_ADOPT.useLocalAdopt;
const FR = await loadTsx(
  `${DIR}/SetupSheet`,
  {
    ...real,
    "solid-js": SOLID,
    "./setupEnd": await load(`${DIR}/setupEnd`),
    "./madeRows": await load(`${DIR}/madeRows`),
    "./profileWrites": await load(`${DIR}/profileWrites`),
    "./inFlight": await load(`${DIR}/inFlight`),
    "../../shell/refusals": await load("shell/refusals"),
    "./failureCopy": await load(`${DIR}/failureCopy`),
    "./remoteWords": await load(`${DIR}/remoteWords`),
    // Which way a sheet starts on, for real: a stand-in here would give an integration of one way a provider it has not.
    "./SetupFields": F,
    "./localImport": await load(`${DIR}/localImport`),
    "./localAdopt": await load(`${DIR}/localAdopt`),
    "./LocalAdoptPanel": { useLocalAdopt: (o) => adoptWith(o) },
    "./stripeLink": await load(`${DIR}/stripeLink`),
    "./api": {
      ...Object.fromEntries(["install", "connect", "profileAdd", "profileUpdate", "profileSecretSet", "profileSecretClear", "removeProfile", "profileTest", "updateConnection", "disconnect", "ownerStepComplete"].map((name) => [name, hubCall(name)])),
      runOwnerStepStream: (...args) => hubNow.runOwnerStepStream(...args),
      bareExit: BARE_EXIT_OF,
      killed: KILLED_OF,
      // api.ts's own, as written there.
      connectionOf: (rows, integration) => rows.find((c) => c.integration_id === integration),
      profilesOf: (rows, integration) => rows.filter((p) => p.integration_id === integration),
      hereMachine: () => "",
    },
    // An address is its path here; `did.at` is the one on show.
    "../../route": { place: () => did.at, hashOf: (p) => p, settingsAt: (...path) => path.join("/"), go: note("go") },
    "./launch": {
      openSetup: (r) => (did.calls.push(["openSetup", r]), (did.request = r), undefined),
      openIntegrations: note("openIntegrations"),
      closeSetup: () => (did.calls.push(["closeSetup"]), (did.request = null), undefined),
      setupRequest: () => did.request,
    },
  },
  {
    patch: (src) => {
      const at = "\n  return (\n    <SheetShell\n      open={props.open()}\n";
      assert.equal(src.split(at).length, 2, "the Frame's return is where the rig reads the sheet");
      return src.replace(at, `\n${FRAME_HOOK}${at.slice(1)}`);
    },
    tail: "export { Frame as __Frame };",
  },
);

const MAC = { id: "m", name: "Mac Studio", os: "macOS", connected: true, hub: false, sandboxes: true, screen: true };

/** The sheet for GitHub from a remote thread (the switch offered), on Mac Studio, with a stand-in page for the focus. */
function frameRig({ machines: start = [MAC], entry = "github", request: asks = {}, connections = [], profiles = [], catalog, hub, unified } = {}) {
  const { createRoot, createSignal } = SOLID;
  const r = { frames: [], focused: null, toggle: null };
  const [machines, setMachines] = createSignal(start);
  const list = Object.assign(() => machines(), { loaded: () => true });
  // The page: the sheet, a field in it (where the member was typing), and the foot's primary, where there is one.
  const none = () => null;
  const held = { name: "held" };
  const body = { name: "body", closest: none };
  // The field sits in the fields held under nowhere's note: hidden (and inert) while it stands, as the sheet draws it.
  const field = { name: "field", closest: (sel) => (sel === "[hidden]" && r.sheet.nowhere() ? held : null) };
  const focus = (el) => () => {
    r.focused = el.name;
    r.page.activeElement = el;
  };
  const pri = { name: "primary", closest: none };
  pri.focus = focus(pri);
  const sheet = {
    name: "sheet",
    closest: none,
    contains: (el) => el === sheet || el === field || el === pri,
    // Nowhere's foot is Close and Add a machine: no primary.
    querySelector: (sel) => (sel.includes(".u-btn.pri") ? (r.sheet.nowhere() ? null : pri) : null),
  };
  sheet.focus = focus(sheet);
  r.page = { body, field, activeElement: field, querySelector: (sel) => (sel === ".um-int-sheet" ? sheet : null) };
  r.raf = [];
  const was = { document: globalThis.document, requestAnimationFrame: globalThis.requestAnimationFrame };
  globalThis.document = r.page;
  globalThis.requestAnimationFrame = (fn) => r.raf.push(fn);
  globalThis.__wbsFrame = (f) => (r.sheet = f);
  r.seen = [];
  globalThis.__wbsSeen = (_, p, kids) => {
    r.seen.push({ p: p ?? {}, kids });
    if (p && p.label === "Other machines and sandboxes") r.toggle = p;
  };
  Object.assign(did, { calls: [], at: "", connect: null, hub });
  const e = typeof entry !== "string" ? entry : catalog ? catalog.find((x) => x.id === entry) : shipped(entry);
  const request = { integration: e.id, remote: true, ...asks };
  did.request = request;
  const [open, setOpen] = createSignal(true);
  createRoot((dispose) => {
    r.dispose = () => {
      dispose();
      globalThis.document = was.document;
      globalThis.requestAnimationFrame = was.requestAnimationFrame;
      globalThis.__wbsFrame = globalThis.__wbsSeen = undefined;
    };
    FR.__Frame({
      request,
      entry: e,
      catalog: () => catalog ?? CAT,
      rows: { connections: () => connections, profiles: () => profiles, policies: () => [], profilesLoaded: () => true },
      machines: list,
      model: null,
      open,
      setOpen,
      unified,
    });
  });
  r.entry = e;
  // Read from the way the sheet has chosen (its own `kind()`), never the entry's: an entry with several ways in may
  // need a screen for one and not another (Review 1 m3).
  Object.defineProperty(r, "nowhereSays", {
    get: () => `${e.name} needs ${C.needs(e)}${S.SCREEN_KINDS.has(r.sheet.kind()) ? " with a screen" : ""} that is connected. None is.`,
  });
  /** Effects run, then each animation frame they asked for (said, focus), then what those set. */
  r.settle = async () => {
    for (let i = 0; i < 4; i++) {
      SOLID.flush();
      await new Promise((done) => setTimeout(done, 0));
      const frames = r.raf.splice(0);
      for (const fn of frames) fn();
    }
    SOLID.flush();
  };
  /**
   * The last machine goes offline (still listed: "Not connected"), or comes back. The focus is left where it was: a
   * browser may keep it on a field hidden under the note (WebKit does), so the sheet itself must move it off.
   */
  r.offline = async (off) => {
    setMachines([{ ...MAC, connected: !off }]);
    await r.settle();
  };
  r.setMachines = async (list) => {
    setMachines(list);
    await r.settle();
  };
  return r;
}

/** Runs a scenario on a fresh sheet; the page's globals are put back whatever throws, the rig's making included. */
async function onFrame(fn, opts) {
  const was = { document: globalThis.document, requestAnimationFrame: globalThis.requestAnimationFrame };
  let r;
  try {
    r = frameRig(opts);
    await r.settle();
    await fn(r);
  } finally {
    try {
      r?.dispose?.();
    } finally {
      globalThis.document = was.document;
      globalThis.requestAnimationFrame = was.requestAnimationFrame;
      globalThis.__wbsFrame = globalThis.__wbsSeen = undefined;
    }
  }
}

test("#40777 M2: the last machine going offline mid-sheet says nowhere's note in the live region and hands the focus to the sheet", async () => {
  await onFrame(async (r) => {
    assert.equal(r.sheet.nowhere(), false, "Mac Studio keeps it");
    assert.equal(r.sheet.said(), "", "nothing said on open with a machine to keep it");
    r.focused = null;
    assert.equal(r.page.activeElement, r.page.field, "the member is in a field");
    await r.offline(true);
    assert.equal(r.sheet.nowhere(), true);
    assert.equal(r.sheet.said(), r.nowhereSays, "the live region says the note's own sentence");
    assert.match(r.sheet.said(), /^GitHub needs .+ that is connected\. None is\.$/);
    assert.equal(r.focused, "sheet", "the field is hidden under the note: the focus is moved off it, to the sheet (nowhere's foot has no primary)");
    assert.notEqual(r.page.activeElement, r.page.field, "never left on a hidden field (#40777 P2-1)");
    // Back: nothing more is said, and the focus, in the sheet now, stays where it is.
    r.focused = null;
    await r.offline(false);
    assert.equal(r.sheet.nowhere(), false);
    assert.equal(r.sheet.said(), r.nowhereSays, "the fields coming back say nothing new");
    assert.equal(r.focused, null, "a focus in the sheet is never moved");
    assert.equal(r.page.activeElement.name, "sheet");
    // Offline again with the focus dropped on the page from the foot, then back: it goes to the primary the fields bring.
    await r.offline(true);
    r.page.activeElement = r.page.body;
    r.focused = null;
    await r.offline(false);
    assert.equal(r.focused, "primary", "a focus dropped on the page goes to the primary the fields bring back");
  });
});

test("#40777 P2-1: a stage's change under nowhere moves a focus kept on a hidden field off it (to()'s own frame)", async () => {
  await onFrame(async (r) => {
    await r.offline(true);
    assert.equal(r.sheet.nowhere(), true);
    // The browser kept the focus on the hidden field (WebKit), and the sign-in fails while nowhere stands: what is
    // said in the fields' stead does not change (no handOn), so to()'s own frame must move it.
    r.page.activeElement = r.page.field;
    r.focused = null;
    r.sheet.to("failed", "It did not answer.");
    await r.settle();
    assert.equal(r.sheet.nowhere(), true);
    assert.equal(r.focused, "sheet", "moved off the hidden field, never returned early as if it were still in reach");
    // A field in reach keeps the focus, as before: the machine back, then a failure.
    await r.offline(false);
    r.page.activeElement = r.page.field;
    r.focused = null;
    r.sheet.to("failed", "It did not answer.");
    await r.settle();
    assert.equal(r.focused, null, "a reachable field keeps the focus");
  });
  assert.match(SHEET, /<div class="um-int-setup-held" hidden=\{nowhere\(\)\} inert=\{nowhere\(\) \? true : undefined\}>/, "inert too, for WebKit");
});

test("#40777 M1: an open 'Let other machines use it?' confirm is let go when the last machine goes, and never reopens by itself", async () => {
  await onFrame(async (r) => {
    assert.ok(r.toggle, "the switch is offered from a remote thread");
    r.toggle.onChange(true);
    await r.settle();
    assert.equal(r.sheet.asking(), true, "turning it on asks first");
    await r.offline(true);
    assert.equal(r.sheet.asking(), false, "Runs on goes with the fields, and the confirm with it");
    await r.offline(false);
    assert.equal(r.sheet.asking(), false, "the machine back draws the switch again, its confirm still shut (N4)");
  });
});

test("#40777 Note A: a sign-in on its way, or a made profile's name step, is never taken down by the last machine dropping", async () => {
  await onFrame(async (r) => {
    r.sheet.to("working");
    await r.settle();
    assert.equal(r.sheet.said(), "Waiting");
    await r.offline(true);
    assert.equal(r.sheet.nowhere(), false, "while a sign-in is on its way the kind keeps the sheet");
    assert.equal(r.sheet.said(), "Waiting", "nothing said in its stead");
    // The sign-in fails (the machine never answered): now nowhere's note is drawn, and said.
    r.sheet.to("failed", "It did not answer.");
    await r.settle();
    assert.equal(r.sheet.nowhere(), true);
    assert.equal(r.sheet.said(), r.nowhereSays);
    await r.offline(false);
    r.sheet.to("done");
    await r.settle();
    await r.offline(true);
    assert.equal(r.sheet.nowhere(), false, "the name step of a profile made holds");
  });
});

test("#40777 Note A: the fields, once drawn, are held (hidden) under nowhere's note; a sheet opened with nowhere draws none", async () => {
  await onFrame(async (r) => {
    assert.equal(r.sheet.fieldsHeld(), true);
    await r.offline(true);
    assert.equal(r.sheet.fieldsHeld(), true, "a moment's drop never takes down what was typed");
    await r.offline(false);
    assert.equal(r.sheet.fieldsHeld(), true);
  });
  await onFrame(
    async (r) => {
      assert.equal(r.sheet.nowhere(), true);
      assert.equal(r.sheet.said(), r.nowhereSays, "said on open too");
      assert.equal(r.sheet.fieldsHeld(), false, "no kind is drawn (nor probes a machine) with nowhere to keep it");
      await r.offline(false);
      assert.equal(r.sheet.fieldsHeld(), true, "a machine come: the fields are drawn");
    },
    { machines: [{ ...MAC, connected: false }] },
  );
  // Drawn under one Show, hidden by nowhere's, and a box of no size of their own (the column's gap holds).
  assert.match(SHEET, /<Show when=\{fieldsHeld\(\)\}>\s*<div class="um-int-setup-held" hidden=\{nowhere\(\)\} inert=\{nowhere\(\) \? true : undefined\}>/);
  assert.match(SHEET, /const fieldsHeld = \(\) => fieldsDrawn \|\| \(!nowhere\(\) && \(fieldsDrawn = true\)\);/);
  const css = readFileSync(resolve(SRC, "design/integrations.css"), "utf8");
  assert.match(css, /\.um-int-setup-held \{\s*display: contents;\s*\}\s*\.um-int-setup-held\[hidden\] \{\s*display: none;\s*\}/);
  // A kind that draws nothing still collapses the column, as `:empty` did before the wrapper (#40777 m1).
  assert.match(css, /\.um-int-setup > \.um-int-setup-main:has\(> \.um-int-setup-held:only-child:empty\) \{\s*display: none;\s*\}/);
  // The shots' probe walks the wrapper's children as the column's own (#40777 m2).
  const shots = readFileSync(resolve(dirname(fileURLToPath(import.meta.url)), "integrations-detail-polish-shots.mjs"), "utf8");
  assert.ok(shots.includes(":scope > :not(.um-int-setup-held), :scope > .um-int-setup-held > *"));
});

test("#40777 Note B: a kind that needs a screen says so where the only connected machine has none", async () => {
  assert.ok(byId("apple-notes"), "Apple Notes is in the catalog");
  await onFrame(
    async (r) => {
      assert.equal(r.sheet.kind(), "local_permission", "Apple Notes asks for macOS's permission at the machine: a screen kind");
      assert.equal(r.sheet.nowhere(), true, "a connected Mac with no screen cannot keep it");
      assert.equal(r.sheet.said(), "Apple Notes needs a Mac with a screen that is connected. None is.");
      assert.equal(r.sheet.said(), r.nowhereSays);
      // A screen comes: the fields are back, and nothing new is said.
      await r.setMachines([MAC]);
      assert.equal(r.sheet.nowhere(), false);
      assert.equal(r.sheet.said(), r.nowhereSays);
    },
    { entry: "apple-notes", machines: [{ ...MAC, screen: false }] },
  );
  // A kind that needs no screen keeps its words: no machine connected is all it says.
  await onFrame(async (r) => {
    assert.ok(!S.SCREEN_KINDS.has(r.sheet.kind()), "GitHub's way in needs no screen");
    await r.offline(true);
    assert.equal(r.sheet.said(), `GitHub needs ${C.needs(byId("github"))} that is connected. None is.`);
  });
});

test("#40777 Note a: the sheet's live region stays drawn while it says nothing, out of the column's flow", () => {
  const css = readFileSync(resolve(SRC, "design/integrations.css"), "utf8");
  // `:empty` collapses the column's empty children, never the live region: one drawn and filled in one step is missed.
  assert.match(css, /\.um-int-setup > :empty:not\(\[aria-live\]\) \{\s*display: none;\s*\}/);
  assert.doesNotMatch(css, /\.um-int-setup > :empty \{/);
  // It is the column's own child, its last, and a polite region (`<Live>` draws `aria-live`).
  // The column is the frame's `body()`, drawn in its own sheet or in Your Browser's (`embed`): either way its last child.
  assert.match(SHEET, /<Live text=\{said\(\)\} \/>\s*<\/div>\s*\);/);
  assert.match(SHEET, /foot=\{foot\(\)\}\s*>\s*\{body\(\)\}\s*<\/SheetShell>/);
  const kit = readFileSync(resolve(SRC, "kit/States.tsx"), "utf8");
  assert.match(kit, /export function Live[\s\S]*?class="u-sr"[^>]*aria-live=/);
  // `.u-sr` is out of flow, so the region being drawn adds no gap to the column.
  const unified = readFileSync(resolve(SRC, "design/unified.css"), "utf8");
  assert.match(unified, /\.u-sr \{\s*position: absolute;/);
});

test("sheet bodies (Layer-3 #22465; Step 4c, Review 4 P2-E): every integration sheet keeps its fade, the sign-in sheet alone drops it for even padding", () => {
  const css = readFileSync(resolve(SRC, "design/integrations.css"), "utf8");
  // Every integration sheet (access, routine, wallet): the body's room at its end is more than its fade, on a phone and
  // over its keys; each selector outweighs the kit's own phone (0,2,1) and keyboard (0,4,1) paddings.
  const all = css.slice(css.indexOf(".um-int-sheet .u-sheet-b,"), css.indexOf("}", css.indexOf(".um-int-sheet .u-sheet-b,")));
  assert.match(all, /html\[data-u-at="phone"\] \.um-int-sheet\.u-sheet-in \.u-sheet-b,/);
  assert.match(all, /html\[data-u-at="phone"\]\[data-u-kb\] \.um-int-sheet\.u-sheet-in \.u-sheet-b \{/);
  assert.match(all, /--um-int-fade: 24px;/);
  assert.match(all, /padding-bottom: calc\(var\(--um-int-fade\) \+ 8px\);/);
  assert.match(all, /mask-image: linear-gradient\(to bottom, black calc\(100% - var\(--um-int-fade\)\), transparent\);/);
  // The sign-in sheet's own body, after it and as weighty: no fade, even padding; its head and foot hold hairlines.
  const at = css.indexOf(".um-int-setup-sheet > .u-sheet-b,");
  assert.ok(at > css.indexOf(".um-int-sheet .u-sheet-b,"), "named after the shared rule, so it wins a tie");
  const own = css.slice(at, css.indexOf("}", at));
  assert.match(own, /html\[data-u-at="phone"\] \.um-int-setup-sheet\.u-sheet-in > \.u-sheet-b,/);
  assert.match(own, /html\[data-u-at="phone"\]\[data-u-kb\] \.um-int-setup-sheet\.u-sheet-in > \.u-sheet-b \{/);
  assert.match(own, /padding: 20px;/);
  assert.match(own, /mask-image: none;/);
  assert.match(css, /\.um-int-setup-sheet > \.u-sheet-f \{[^}]*border-top: 1px solid var\(--u-rule\);/);
  assert.match(css, /\.um-int-setup-sheet > \.u-sheet-h \{[^}]*border-bottom: 1px solid var\(--u-rule\);/);
  assert.match(css, /\.um-int-setup-sheet > \.u-sheet-h \{[^}]*padding-inline: 20px 12px;/, "logical, so RTL mirrors");
  // Its foot's buttons part from the sheet by their tone alone, in Light as in Dark: no line drawn round one at rest.
  assert.doesNotMatch(css, /\.um-int-setup-sheet[^{}]*\.u-btn[^{}]*\{[^}]*(?:box-shadow|border|outline):/);
  // Nothing of the sign-in sheet's frame is named on the shared class.
  for (const sel of [/\.um-int-sheet\.u-sheet-in \{\s*width: min\(440px/, /\.um-int-sheet > \.u-sheet-[hf] \{/, /html\[data-mode="paper"\] \.um-int-sheet \.u-sheet-f/]) assert.doesNotMatch(css, sel);
});

// ------------------------------------------------------------------ signed in again: another account's values

const OTHER_ACCOUNT = "Add a new profile to connect a different account; changing this profile in place would mix local data from the previous account.";

/** Signs `profile` in again with `typed` over its values and a new secret, `update` answering the profile's change. */
async function signAgain({ entry, profile, typed = {}, secret, update }) {
  const calls = [];
  const says = (name, answer) => async (a, ...more) => {
    calls.push({ name, args: a, more });
    return typeof answer === "function" ? answer(a) : answer;
  };
  const ok = { ok: true, output: {} };
  const never = (name) => () => assert.fail(`${name}: nothing new is made for a profile signed in again`);
  hubNow = {
    install: says("install", ok),
    connect: never("connect"),
    profileAdd: never("profileAdd"),
    removeProfile: () => assert.fail("removeProfile: a profile signed in again is never taken away"),
    profileUpdate: says("profileUpdate", update),
    profileSecretSet: says("profileSecretSet", ok),
    profileTest: says("profileTest", ok),
    updateConnection: says("updateConnection", ok),
  };
  const id = shipped(entry).id;
  const out = { calls, names: () => calls.map((c) => c.name), of: (name) => calls.filter((c) => c.name === name).map((c) => c.args) };
  let cleared = 0;
  try {
    await onFrame(
      async (r) => {
        r.sheet.setValues((was) => ({ ...was, ...typed }));
        await r.settle();
        await r.sheet.run({ secrets: () => secret, clear: () => cleared++, fail: () => "The key did not work." });
        await r.settle();
        out.stage = r.sheet.stage();
        out.why = r.sheet.why();
      },
      { entry, request: { remote: false, again: profile.id }, connections: [{ id: "icn_1", integration_id: id, default_node: MAC.id }], profiles: [{ integration_id: id, name: "Work", slug: "work", account_label: "", capability_tier: "standard", node_id: MAC.id, ...profile }] },
    );
  } finally {
    hubNow = {};
  }
  return { ...out, cleared };
}

const ARGO = { id: "ipf_argo", fields: { server: "argocd.example.com" } };
const TOKEN = { auth_token: "a-new-token" };

test("signed in again with another account's values, a profile with no provider (Argo CD) keeps its token: the refusal is said, no secret is sent", async () => {
  const at = await signAgain({ entry: "argocd", profile: ARGO, typed: { server: "other.example.com" }, secret: TOKEN, update: { ok: false, reason: OTHER_ACCOUNT } });
  assert.deepEqual(at.of("profileUpdate"), [{ profile: "ipf_argo", fields: { server: "other.example.com" } }], "the values typed, and no provider to name");
  assert.deepEqual(at.of("profileSecretSet"), [], "the old account's token is never written over");
  assert.deepEqual(at.of("profileTest"), [], "nothing is tested");
  assert.equal(at.cleared, 0, "what was typed stays for the next try");
  assert.equal(at.stage, "failed");
  assert.equal(at.why, OTHER_ACCOUNT.replace(/\.$/, ""), "the hub's own sentence, whole");
});

test("a change that never reached the hub stops it too: which account the profile is now is not known", async () => {
  const at = await signAgain({ entry: "argocd", profile: ARGO, typed: { server: "other.example.com" }, secret: TOKEN, update: { ok: false, reason: "" } });
  assert.deepEqual([at.of("profileSecretSet"), at.stage, at.why], [[], "failed", "Work did not sign in again."]);
});

test("a profile with a provider (Calendar & Contacts) is held the same", async () => {
  const at = await signAgain({ entry: "vdirsyncer", profile: { id: "ipf_dav", provider: "icloud", fields: { email: "me@icloud.com" } }, typed: { email: "you@icloud.com" }, secret: { password: "xxxx" }, update: { ok: false, reason: OTHER_ACCOUNT } });
  assert.deepEqual(at.of("profileUpdate"), [{ profile: "ipf_dav", fields: { email: "you@icloud.com" } }]);
  assert.deepEqual([at.of("profileSecretSet"), at.stage], [[], "failed"]);
});

test("the same values and a new token: the hub skips the values, and the token is replaced and tested", async () => {
  const at = await signAgain({ entry: "argocd", profile: ARGO, secret: TOKEN, update: { ok: true, output: { kind: "skipped", reason: "the profile is so already" } } });
  assert.deepEqual(at.names().filter((n) => n.startsWith("profile")), ["profileUpdate", "profileSecretSet", "profileTest"]);
  assert.deepEqual(at.of("profileSecretSet"), [{ integration: shipped("argocd").id, profile: "ipf_argo", node: MAC.id, secrets: TOKEN }]);
  assert.equal(at.cleared, 1, "the sealed field is emptied once it is handed over");
  assert.notEqual(at.stage, "failed", at.why);
});

// ------------------------------------------------------------------ a first sign-in tried again: the account put right

// The app's own reading of a hub's catalog (api.ts), its line to the hub stood in for.
const [HUB] = await loadMany([`${DIR}/api`], {
  "../../sync": `const hasFeature = () => true; const status = () => null; const hubTakesSignInCodes = () => true; const link = () => 0; const send = () => ({ answer: Promise.resolve({ ok: true, output: {} }) }); const read = async () => ({});
const useHealth = () => () => null; const useRow = () => () => null; const useRows = () => () => []; const useRowsLoaded = () => () => true;`,
  "./sync": "const status = () => null;",
  "../areaPage": "const shared = (f) => { let v; let made = false; return () => (made ? v : ((made = true), (v = f()))); };",
  "@pill/sync": "const keptOffDevice = () => true;",
});
/** What a hub's catalog says of a shipped integration (`catalog_entry`, hub/src/integrations.rs): its manifest's own `profiles` among it, with nothing the roster works out. */
function hubSays(id) {
  const m = JSON.parse(readFileSync(resolve(SRC, `../../../plugins/integrations/${id}/pill-plugin.json`), "utf8"));
  return { id, manifest_id: m.id, name: m.name, display_name: m.display_name ?? null, summary_line: m.summary, category: m.category, subcategory: m.subcategory, is_builtin: true, official_remote_mcp: null, auth: m.auth, profiles: m.profiles, runtime: { mode: m.runtime.mode, command: m.runtime.command, tiers: m.runtime.capability_tiers, os_support: m.runtime.os_support }, setup_note: m.setup_note ?? null };
}
const hubManifests = (id) => HUB.readCatalogAnswer({ entries: [hubSays(id)], node_capabilities: {} }).manifests;
/** An integration's entry as a connected app has it: the hub's word laid over the bundled roster's. */
const connected = (id) => C.toEntry(HUB.mergeManifests(BUNDLED_MANIFESTS, hubManifests(id))[0]);

/**
 * A first sign-in of `entry` by `way`, tried once for each of `tries` (what is typed, the level picked, the secrets,
 * whether its check passes), against a hub that keeps a profile to the account its files were written for, as `seeded_profile_update_ok`.
 */
async function signFirst({ entry, way, tries, remove = REMOVES, listed = [] }) {
  const calls = [];
  const kept = new Map();
  /** The level the hub holds each profile to. */
  const levels = new Map();
  // What the hub locks is its own to know: never read from the entry under test.
  const named = shipped(entry).raw.profiles?.account_fields?.[way ?? ""] ?? [];
  const e = connected(entry);
  let sheet;
  let n = 0;
  let now;
  const says = (name, answer) => async (...args) => {
    calls.push([name, ...args]);
    return answer(...args);
  };
  const ok = { ok: true, output: {} };
  hubNow = {
    install: says("install", () => ok),
    connect: says("connect", () => ({ ok: true, output: { id: "icn_1" } })),
    updateConnection: says("updateConnection", () => ok),
    profileAdd: says("profileAdd", (a) => {
      kept.set(`ipf_${++n}`, { provider: a.provider, name: a.name, fields: a.fields, secrets: {} });
      levels.set(`ipf_${n}`, a.capability_tier);
      return { ok: true, output: { id: `ipf_${n}` } };
    }),
    profileUpdate: says("profileUpdate", (a) => {
      const p = kept.get(a.profile);
      if (!p) return { ok: false, reason: "no such profile" };
      if ((a.provider && a.provider !== p.provider) || (a.fields && named.some((k) => p.fields[k] && a.fields[k] !== p.fields[k]))) return { ok: false, reason: OTHER_ACCOUNT };
      Object.assign(p, a.fields ? { fields: a.fields } : {});
      if (a.capability_tier) levels.set(a.profile, a.capability_tier);
      return ok;
    }),
    profileSecretClear: says("profileSecretClear", () => ok),
    profileSecretSet: says("profileSecretSet", (a) => {
      Object.assign(kept.get(a.profile).secrets, a.secrets);
      return ok;
    }),
    removeProfile: says("removeProfile", (_, p) => remove({ id: p.id, sheet, kept, go: () => kept.delete(p.id) })),
    disconnect: says("disconnect", () => ok),
    profileTest: says("profileTest", () => (now.good ? ok : { ok: false, reason: "The server did not accept that sign-in." })),
  };
  const seen = [];
  try {
    await onFrame(
      async (r) => {
        sheet = r.sheet;
        for (now of tries) {
          const typed = now;
          calls.length = 0;
          r.sheet.setValues(() => ({ ...typed.fields }));
          if (typed.level) r.sheet.setLevel(typed.level);
          await r.settle();
          await r.sheet.run({ secrets: () => typed.secret, clear: () => {}, fail: () => "It did not sign in." });
          // A take-back begun meanwhile ends too.
          await new Promise((done) => setTimeout(done, 40));
          await r.settle();
          seen.push({ names: calls.map((c) => c[0]), calls: [...calls], stage: r.sheet.stage(), why: r.sheet.why(), shows: r.sheet.level(), levels: Object.fromEntries(levels), kept: structuredClone([...kept]) });
        }
      },
      { entry: e, profiles: listed, request: { remote: false, ...(way ? { provider: way } : {}) } },
    );
  } finally {
    hubNow = {};
  }
  assert.equal(e.id, entry);
  return seen;
}

/** The hub removes a profile, and says so. */
const REMOVES = ({ go }) => (go(), { ok: true, left: false, away: false });
const WRITES = ["profileAdd", "profileUpdate", "removeProfile", "profileSecretSet", "profileTest"];
const writes = (t) => t.names.filter((n) => WRITES.includes(n));

test("a first sign-in whose address was mistyped, then put right: the profile made for it goes, then a new one is made (Email, Calendar & Contacts)", async () => {
  for (const [entry, way, secret] of [["emails", "icloud", { password: "app-pass" }], ["vdirsyncer", "icloud", { password: "app-pass" }]]) {
    const [first, then] = await signFirst({ entry, way, tries: [{ fields: { email: "jnae@icloud.com" }, secret }, { fields: { email: "jane@icloud.com" }, secret, good: true }] });
    assert.equal(first.stage, "failed", entry);
    assert.deepEqual(first.kept.map(([id]) => id), ["ipf_1"], `${entry}: kept, its secrets handed over`);
    assert.deepEqual(writes(then), ["removeProfile", "profileAdd", "profileSecretSet", "profileTest"], `${entry}: gone before a new one is made`);
    assert.deepEqual(then.calls.find((c) => c[0] === "removeProfile").slice(1), [entry, { id: "ipf_1", node_id: MAC.id }, { node: MAC.id }]);
    assert.deepEqual(then.kept, [["ipf_2", { provider: way, name: first.kept[0][1].name, fields: { email: "jane@icloud.com" }, secrets: secret }]], `${entry}: one profile, the address put right, its password with it, under the same name`);
    const made = [first, then].map((t) => t.calls.find((c) => c[0] === "profileAdd")[1]);
    assert.equal(made[1].slug, made[0].slug, `${entry}: and the same address`);
    assert.notEqual(then.stage, "failed", then.why);
  }
});

test("a level lowered after a failed first sign-in is the profile's before the next try signs in, never Admin under a sheet that says Read-only (Proxmox VE)", async () => {
  const fields = { server: "https://pve.example.lan:8006", token_id: "pill@pve!agents" };
  const secret = { token_secret: "11111111-2222-3333-4444-555555555555" };
  const [first, lowered] = await signFirst({ entry: "proxmox", tries: [{ fields, secret }, { fields, secret, level: "read_only", good: true }] });
  assert.deepEqual([first.stage, first.shows, first.levels], ["failed", "admin", { ipf_1: "admin" }], "made at the level the sheet starts at, and kept: its secret was handed over");
  assert.deepEqual(writes(lowered), ["profileUpdate", "profileSecretSet", "profileTest"], "before its secret is handed over again");
  assert.deepEqual(lowered.calls.find((c) => c[0] === "profileUpdate").slice(1), [{ profile: "ipf_1", capability_tier: "read_only" }], "the level alone: nothing else changed");
  assert.deepEqual([lowered.shows, lowered.levels], ["read_only", { ipf_1: "read_only" }], "what the sheet says is what the profile is");
  assert.notEqual(lowered.stage, "failed", lowered.why);
  // Left as it was, nothing is written over it.
  const [, same] = await signFirst({ entry: "proxmox", tries: [{ fields, secret }, { fields, secret, good: true }] });
  assert.deepEqual([writes(same), same.levels], [["profileSecretSet", "profileTest"], { ipf_1: "admin" }]);
  // A level and a value changed together are one update; a level changed again is written again.
  const other = { ...fields, token_id: "pill@pve!other" };
  const [, both, back] = await signFirst({ entry: "proxmox", tries: [{ fields, secret }, { fields: other, secret, level: "read_only" }, { fields: other, secret, level: "standard", good: true }] });
  assert.deepEqual(both.calls.filter((c) => c[0] === "profileUpdate").map((c) => c[1]), [{ profile: "ipf_1", capability_tier: "read_only", fields: other }]);
  assert.deepEqual(back.calls.filter((c) => c[0] === "profileUpdate").map((c) => c[1]), [{ profile: "ipf_1", capability_tier: "standard" }]);
  assert.deepEqual(back.levels, { ipf_1: "standard" });
});

test("a lowered level the hub refuses ends the try there, and the next one sends it again", async () => {
  const W = await load(`${DIR}/profileWrites`);
  const sent = [];
  let away = true;
  const hub = {
    forget: () => assert.fail("the same way in: no secret is forgotten"),
    update: async (a) => (sent.push(a), away ? { ok: false, reason: "the hub is away" } : { ok: true, output: {} }),
  };
  const was = { way: "", name: "Personal", level: "admin", fields: { server: "https://pve.example.lan:8006" } };
  const now = { ...was, level: "read_only" };
  const first = await W.mendMade(hub, "ipf_1", was, now);
  assert.deepEqual(first, { written: was, refused: { reason: "the hub is away" }, profile: "ipf_1" }, "still known as Admin");
  away = false;
  const next = await W.mendMade(hub, "ipf_1", first.written, now);
  assert.deepEqual(next, { written: now, refused: null, profile: "ipf_1" });
  assert.deepEqual(sent, [{ profile: "ipf_1", capability_tier: "read_only" }, { profile: "ipf_1", capability_tier: "read_only" }]);
  await W.mendMade(hub, "ipf_1", next.written, now);
  assert.equal(sent.length, 2, "written once, it is not written again");
});

test("another provider chosen after a failed first sign-in is a new profile too", async () => {
  const W = await load(`${DIR}/profileWrites`);
  const of = (id) => shipped(id).raw.profiles.account_fields;
  const icloud = { way: "icloud", fields: { email: "jane@icloud.com" } };
  for (const id of ["emails", "vdirsyncer"]) assert.equal(W.swapsAccount(of(id), icloud, { way: "fastmail", fields: { email: "jane@icloud.com" } }), true, id);
  // No other account: a slash at an address's end, a value there was none of. Another one is, and so is one taken out.
  const own = { way: "custom", fields: { caldav_url: "https://dav.example.com/c/", username: "jane" } };
  const now = (fields) => W.swapsAccount(of("vdirsyncer"), own, { way: "custom", fields: { ...own.fields, ...fields } });
  assert.deepEqual([now({}), now({ caldav_url: "https://dav.example.com/c" }), now({ carddav_url: "https://dav.example.com/a/" })], [false, false, false]);
  assert.deepEqual([now({ caldav_url: "https://dav.example.net/c/" }), now({ username: "sam" }), now({ username: "" })], [true, true, true]);
  // An integration that writes no file for a profile (Telegram, GitLab) is brought to it in place, as before.
  for (const id of ["telegram", "gitlab"]) assert.equal(W.swapsAccount(of(id), { way: "a", fields: { x: "1" } }, { way: "b", fields: { x: "2" } }), false, id);
});

test("a first sign-in tried again for the same account keeps the profile it made: only the password is handed over again", async () => {
  const fields = { email: "jane@icloud.com" };
  for (const entry of ["emails", "vdirsyncer"]) {
    const [, then] = await signFirst({ entry, way: "icloud", tries: [{ fields, secret: { password: "wrong" } }, { fields, secret: { password: "right" }, good: true }] });
    assert.deepEqual(writes(then), ["profileSecretSet", "profileTest"], entry);
    assert.deepEqual(then.kept, [["ipf_1", { provider: "icloud", name: then.kept[0][1].name, fields, secrets: { password: "right" } }]], entry);
  }
});

test("the profile first made could not be removed: the refusal is said, and nothing is made beside it", async () => {
  const secret = { password: "app-pass" };
  let away = true;
  const right = { fields: { email: "jane@icloud.com" }, secret, good: true };
  const [, held, then] = await signFirst({ entry: "emails", way: "icloud", remove: (p) => (away ? ((away = false), { ok: false, reason: "the hub is away" }) : REMOVES(p)), tries: [{ fields: { email: "jnae@icloud.com" }, secret }, right, right] });
  assert.deepEqual([writes(held), held.stage, held.kept.map(([id]) => id)], [["removeProfile"], "failed", ["ipf_1"]]);
  assert.match(held.why, /hub is away/i);
  // Tried once more, it goes, and then the new one is made.
  assert.deepEqual([writes(then), then.kept.map(([id]) => id)], [["removeProfile", "profileAdd", "profileSecretSet", "profileTest"], ["ipf_2"]]);
});

test("a hub's own answer keeps the values that name an account, so a connected app makes a new profile too (Review #59177)", () => {
  for (const id of ["emails", "vdirsyncer"]) {
    const said = hubSays(id);
    assert.ok(said.profiles && !("account_fields" in said.profiles), `${id}: the hub sends its manifest's profiles, without the roster's list`);
    const { account_fields, ...rest } = connected(id).raw.profiles;
    assert.deepEqual(account_fields, shipped(id).raw.profiles.account_fields, id);
    assert.deepEqual(rest, said.profiles, `${id}: the rest is the hub's word`);
  }
  // As the app reads it, whole: the catalog its screens are drawn from.
  const W_ = HUB.catalogOf(BUNDLED_MANIFESTS, hubManifests("emails"), true, true, true).find((e) => e.id === "emails");
  assert.deepEqual(W_.raw.profiles.account_fields.icloud, ["email"]);
  // A hub that says nothing of profiles leaves the roster's; one with no list of its own gains none.
  const { profiles: _, ...silent } = hubManifests("emails")[0];
  assert.deepEqual(HUB.mergeManifests(BUNDLED_MANIFESTS, [silent])[0].profiles, shipped("emails").raw.profiles);
  assert.ok(!("account_fields" in (connected("gitlab").raw.profiles ?? {})));
});

test("a removal whose answer was lost: the next try finds it gone and goes on, and no other refusal passes for that", async () => {
  const W = await load(`${DIR}/profileWrites`);
  const gone = "integration_profile ipf_1 does not exist";
  assert.deepEqual([W.goneAlready(gone, "ipf_1"), W.goneAlready(gone, "ipf_2"), W.goneAlready("", "ipf_1"), W.goneAlready("the hub is away", "ipf_1")], [true, false, false, false]);
  const secret = { password: "app-pass" };
  const right = { fields: { email: "jane@icloud.com" }, secret, good: true };
  const remove = ({ id, kept, go }) => (kept.has(id) ? (go(), { ok: false, reason: "" }) : { ok: false, reason: `integration_profile ${id} does not exist` });
  const [, lost, then] = await signFirst({ entry: "emails", way: "icloud", remove, tries: [{ fields: { email: "jnae@icloud.com" }, secret }, right, right] });
  assert.deepEqual([writes(lost), lost.stage], [["removeProfile"], "failed"], "no answer is no yes: nothing is made on it");
  assert.deepEqual([writes(then), then.kept.map(([id]) => id)], [["removeProfile", "profileAdd", "profileSecretSet", "profileTest"], ["ipf_2"]]);
  assert.notEqual(then.stage, "failed", then.why);
});

test("the sheet closed, or its wait stopped, while the first profile is being removed: nothing it made is left behind", async () => {
  const secret = { password: "app-pass" };
  const tries = [{ fields: { email: "jnae@icloud.com" }, secret }, { fields: { email: "jane@icloud.com" }, secret, good: true }];
  // The first profile's row may still be listed as it goes: it never keeps the connection.
  const listed = [{ id: "ipf_1", integration_id: "emails", name: "iCloud", slug: "icloud" }];
  // Pressed while the removal is on its way: a moment after it was sent, as a press is.
  const tick = () => new Promise((done) => setTimeout(done, 5));
  const during = (what) => async ({ sheet, go }) => {
    await tick();
    if (what) what(sheet);
    what = null;
    await tick();
    return go(), { ok: true, left: false, away: false };
  };
  const [, closed] = await signFirst({ entry: "emails", way: "icloud", listed, tries, remove: during((s) => s.callOff()) });
  assert.deepEqual([closed.names.includes("profileAdd"), closed.names.includes("profileSecretSet"), closed.names.includes("disconnect"), closed.kept], [false, false, true, []], "closed: no new profile, and the connection goes");
  const [, stopped] = await signFirst({ entry: "emails", way: "icloud", tries, remove: during((s) => (s.to("idle"), void s.takeBack())) });
  assert.deepEqual([stopped.names.includes("profileSecretSet"), stopped.names.includes("disconnect"), stopped.kept], [false, true, []], "stopped: whatever was made after it is taken back too");
});

test("a retry never sends an empty password: the form asks for it again before anything runs", () => {
  for (const id of ["emails", "vdirsyncer"])
    for (const w of shipped(id).setup.providers) for (const d of (w.secrets ?? []).filter((x) => x.required !== false)) assert.match(F.secretMiss(d, "", w.name, false), /^(Type|Paste) the .+ first\.$/, `${id} ${w.id} ${d.name}`);
  // Each kind that hands over what is typed checks the form first, and the sealed fields are emptied as they are sent.
  for (const kind of ["KeyKind", "OauthKind"]) {
    const src = KINDS.slice(KINDS.indexOf(`function ${kind}(`));
    assert.match(src.slice(0, src.indexOf("x.run(")), /if \(!f\.check\(\)\) return;/, kind);
  }
  assert.match(SHEET, /ours\.handed\(id\);\n\s*f\.clear\?\.\(\);/);
});

test("the values that name an account are the ones each manifest writes into a profile's files", () => {
  const of = (id) => BUNDLED_MANIFESTS.find((m) => m.folder === id).profiles.account_fields;
  assert.deepEqual(of("vdirsyncer"), { icloud: ["email"], google: ["client_id"], fastmail: ["email"], nextcloud: ["server", "username"], custom: ["caldav_url", "carddav_url", "username"] });
  assert.deepEqual(of("emails").custom, ["email", "imap_host", "smtp_host"]);
  // One with a single way in is kept under no way's name; what is optional and no address names no account.
  const seeded = (content) => accountFields({ profiles: { seed_files: [{ mode: "template", content }] }, auth: { fields: [{ name: "site", type: "host" }, { name: "email", type: "email" }, { name: "project", required: false }] } });
  assert.deepEqual(seeded("{{field.site}} {{field.email}} {{field.project}}"), { "": ["site", "email"] });
  assert.equal(seeded("{{field.project}}"), undefined);
  assert.deepEqual(BUNDLED_MANIFESTS.filter((m) => m.profiles?.account_fields).map((m) => m.folder).sort(), ["emails", "vdirsyncer"]);
});

test("Your Browser's sheet asks no machine for a sign-in of Dia's, and draws none", async () => {
  const asked = [];
  const panel = await loadTsx(`${DIR}/LocalAdoptPanel`, {
    "solid-js": SOLID,
    "../../features": { hasFeature: () => true },
    "./localAdopt": await load(`${DIR}/localAdopt`),
    "./api": {
      nodeCapabilities: () => ({ local_signin_adopt: true, online: true }),
      localSigninDetect: async (a) => (asked.push(a), { ok: true, output: { found: true, source_label: "Dia", detail: "set_up" } }),
    },
  });
  let adopt;
  adoptWith = (o) => (adopt = panel.useLocalAdopt(o));
  const unifiedIn = (backend) => ({
    parent: shipped("your-browser"),
    backend: () => backend,
    pick: () => (backend === "dia" ? "dia" : "chrome"),
    choose: () => {},
    detected: () => ["chrome", "dia"],
    setDetected: () => {},
    offersDia: () => true,
    fixed: false,
    diaOn: () => undefined,
    settle: () => {},
    settled: async () => {},
    gone: new Set(),
    drawn: () => `${backend}#0`,
    redraw: () => {},
  });
  const opened = async (entry, unified) => {
    asked.length = 0;
    const r = frameRig({ entry, unified });
    try {
      await r.settle();
      return { asked: [...asked], found: adopt.found()?.label ?? null };
    } finally {
      r.dispose();
    }
  };
  try {
    // Alone, the same machine is asked and what it found is drawn: the look is live here, so none below is no accident.
    assert.deepEqual(await opened("dia"), { asked: [{ integration: "dia", node: "m" }], found: "Dia" });
    for (const id of ["dia", "your-browser"]) assert.deepEqual(await opened(id, unifiedIn(id)), { asked: [], found: null }, id);
  } finally {
    adoptWith = NO_ADOPT.useLocalAdopt;
  }
});

// ------------------------------------------------------------------ another way chosen after a failed check
// The hub moves no profile to or from a way whose session its machine keeps (`provider_switch_ok`: IAM Identity Center,
// a Microsoft account). The sheet's own Frame, on Solid's real core, against a hub that keeps the real one's rules; its
// rows reach the sheet only when a test says so (`hub.sync`), as the record's do a moment after the call answers.

let switchHub = null;
const viaHub = (name) => (...args) => switchHub[name](...args);
const SW = await loadTsx(
  `${DIR}/SetupSheet`,
  {
    ...real,
    "solid-js": SOLID,
    "./SetupFields": F,
    "./setupEnd": await load(`${DIR}/setupEnd`),
    "./madeRows": await load(`${DIR}/madeRows`),
    "./inFlight": await load(`${DIR}/inFlight`),
    "./profileWrites": await load(`${DIR}/profileWrites`),
    "./localImport": await load(`${DIR}/localImport`),
    "./localAdopt": await load(`${DIR}/localAdopt`),
    "./LocalAdoptPanel": NO_ADOPT,
    "./stripeLink": { isLinkScoped: () => false },
    "./failureCopy": { failureCopy: (reason, fallback) => ({ summary: reason || fallback }) },
    "./api": {
      connectionOf: (rows, integration) => rows.find((c) => c.integration_id === integration),
      profilesOf: (rows, integration) => rows.filter((p) => p.integration_id === integration),
      hereMachine: () => "",
      telegramLack: () => "",
      readStepOutput: () => ({}),
      ...Object.fromEntries(["install", "connect", "disconnect", "profileAdd", "profileUpdate", "removeProfile", "profileSecretClear", "profileSecretSet", "profileTest", "ownerStep"].map((n) => [n, viaHub(n)])),
    },
  },
  {
    patch: (src) => {
      const at = "\n  return (\n    <SheetShell\n      open={props.open()}\n";
      assert.equal(src.split(at).length, 2, "the Frame's return is where the rig reads the sheet");
      return src.replace(at, `\n  globalThis.__wbsFrame?.({ stage, why, provider, pickWay, setLevel, makeSetup, close, ours });\n${at.slice(1)}`);
    },
    tail: "export { Frame as __Frame };",
  },
);

/** Microsoft Sentinel with its two ways in: a Microsoft account its machine signs in to, and the service principal shipped. */
const SENTINEL = (() => {
  const m = BUNDLED_MANIFESTS.find((x) => x.folder === "microsoft-sentinel");
  const principal = m.auth.providers?.find((w) => w.id === "service_principal") ?? { ...m.auth, id: "service_principal", name: "Service principal" };
  const microsoft = {
    id: "microsoft",
    name: "Microsoft account",
    flow: "device_code",
    fields: [{ name: "subscription_id", required: false }, { name: "tenant_id", required: false }],
    azure_device_code: { allowed_resources: ["https://management.azure.com"] },
  };
  return { ...m, auth: { providers_label: "How to connect", legacy_provider: "service_principal", providers: [microsoft, principal] } };
})();
const shippedManifest = (id) => BUNDLED_MANIFESTS.find((m) => m.folder === id);
const UUID = "00000000-0000-0000-0000-000000000001";
/** Each integration's two ways that no profile moves between, and what a try of each gives. */
const APART = {
  aws: {
    manifest: shippedManifest("aws"),
    key: { id: "access_key", name: "Access key", typed: { access_key_id: "AKIAEXAMPLE0000001" }, secrets: { secret_access_key: "s" } },
    session: { id: "sso", name: "IAM Identity Center", typed: { sso_start_url: "https://d-1.awsapps.com/start", sso_region: "eu-central-1", sso_account_id: "123456789012", sso_role_name: "ReadOnly", region: "eu-west-1" } },
  },
  "microsoft-sentinel": {
    manifest: SENTINEL,
    key: { id: "service_principal", name: "Service principal", typed: { tenant_id: UUID, client_id: UUID, subscription_id: UUID, credential: "EnvironmentCredential" }, secrets: { client_secret: "s" } },
    session: { id: "microsoft", name: "Microsoft account", typed: { subscription_id: UUID } },
  },
};

/** The hub and its machine, as far as one integration goes, by the real ones' rules. */
function standInHub(manifest) {
  const id = manifest.folder;
  const wayOf = (p) => manifest.auth.providers.find((w) => w.id === (p ?? manifest.auth.legacy_provider));
  const h = { connections: [], profiles: [], shown: { connections: [], profiles: [] }, sent: [], refuse: {}, bad: new Set(), seq: 0, held: null };
  h.sync = () => (h.shown = { connections: [...h.connections], profiles: h.profiles.map((p) => ({ ...p })) });
  /** Holds the next call of that name until `release()`. */
  h.hold = (name) => (h.held = { name });
  h.release = () => {
    const { go } = h.held;
    h.held = null;
    go();
  };
  const call = (name, run) => async (...args) => {
    h.sent.push(name);
    if (h.held?.name === name && !h.held.go) await new Promise((go) => (h.held.go = go));
    const why = h.refuse[name];
    if (why) {
      delete h.refuse[name];
      return { ok: false, reason: why };
    }
    const out = run(...args);
    return typeof out === "string" ? { ok: false, reason: out } : { ok: true, output: out ?? {} };
  };
  const undeclared = (p, fields = {}) => {
    const odd = Object.keys(fields).find((k) => !(wayOf(p).fields ?? []).some((f) => f.name === k || f.port?.name === k));
    return odd ? `${odd} is not a field of this way in` : "";
  };
  const need = (pid) => h.profiles.find((p) => p.id === pid);
  const apart = (p) => !!wayOf(p).aws_sso || !!wayOf(p).azure_device_code;
  h.install = call("install", () => ({}));
  h.connect = call("connect", () => {
    if (h.connections.length) return `${id} is connected already`;
    const row = { id: `con_${++h.seq}`, integration_id: id, default_node_id: "m" };
    h.connections.push(row);
    return { id: row.id };
  });
  h.disconnect = call("disconnect", () => void ((h.connections = []), (h.profiles = [])));
  h.profileAdd = call("add", (a) => {
    if (!h.connections.length) return `${id} is not connected: connect it first`;
    if (h.profiles.some((p) => p.slug === a.slug)) return `${id} has a profile \`${a.slug}\` already`;
    const odd = undeclared(a.provider, a.fields);
    if (odd) return odd;
    const row = { ...a, id: `ipr_${++h.seq}`, secrets: {} };
    h.profiles.push(row);
    return { id: row.id };
  });
  h.profileUpdate = call("update", ({ profile, ...a }) => {
    const row = need(profile);
    if (!row) return "no such profile";
    if (a.provider && a.provider !== row.provider && (apart(row.provider) || apart(a.provider))) return `${manifest.name}'s profile ${row.name} keeps the way it signs in: add another profile for the other way`;
    const odd = undeclared(a.provider ?? row.provider, a.fields);
    if (odd) return odd;
    Object.assign(row, a);
  });
  h.removeProfile = call("remove", (_, { id: pid }) => {
    if (!need(pid)) return "no such profile";
    h.profiles = h.profiles.filter((p) => p.id !== pid);
  });
  h.profileSecretClear = call("forget", ({ profile }) => void (need(profile).secrets = {}));
  h.profileSecretSet = call("keep", ({ profile, secrets }) => {
    const row = need(profile);
    const odd = Object.keys(secrets).find((k) => !(wayOf(row.provider).secrets ?? []).some((s) => s.name === k));
    if (odd) return `"${odd}" is not a secret of this way in`;
    Object.assign(row.secrets, secrets);
  });
  h.ownerStep = call("login", () => ({}));
  h.profileTest = call("test", (_, pid) => (h.bad.has(need(pid)?.provider) ? "That sign-in was not accepted." : {}));
  return h;
}

/** A sheet for a new profile of `manifest`, on Mac Studio, with a page that has nothing on it. */
async function onSwitch(manifest, fn) {
  const was = { document: globalThis.document, requestAnimationFrame: globalThis.requestAnimationFrame };
  const hub = (switchHub = standInHub(manifest));
  const r = { hub };
  globalThis.document = { querySelector: () => null, activeElement: null };
  globalThis.requestAnimationFrame = () => 0;
  globalThis.__wbsFrame = (f) => (r.sheet = f);
  let dispose;
  try {
    SOLID.createRoot((end) => {
      dispose = end;
      const entry = C.toEntry(manifest);
      const request = { integration: entry.id };
      const machines = Object.assign(() => [MAC], { loaded: () => true });
      SW.__Frame({ request, entry, catalog: () => [entry], rows: { connections: () => hub.shown.connections, profiles: () => hub.shown.profiles, profilesLoaded: () => true, policies: () => [] }, machines, model: null, open: () => true, setOpen: () => {} });
    });
    /** Chooses a way, types what it asks for, and presses its button; `more` as the way's own kind adds to the run. */
    r.start = (way, more = {}) => {
      SOLID.flush();
      if (r.sheet.provider() !== way.id) r.sheet.pickWay(way.id);
      SOLID.flush();
      const x = r.sheet.makeSetup(way.id);
      for (const [k, v] of Object.entries(way.typed)) x.setValue(k, v);
      SOLID.flush();
      r.x = x;
      return x.run({ ...(way.secrets ? { secrets: () => way.secrets } : { step: "login" }), ...more }).then(() => SOLID.flush());
    };
    r.settle = async () => {
      for (let i = 0; i < 20; i++) await new Promise((done) => setTimeout(done, 0));
      SOLID.flush();
    };
    await fn(r, hub);
    await r.settle();
  } finally {
    dispose?.();
    globalThis.document = was.document;
    globalThis.requestAnimationFrame = was.requestAnimationFrame;
    globalThis.__wbsFrame = undefined;
    switchHub = null;
  }
}
/** `manifest` with nothing in it that tells a way keeping its own session: neither its mark, nor a sign-in of its own beside a key's. */
const silentOf = (manifest) => ({ ...manifest, auth: { ...manifest.auth, providers: manifest.auth.providers.map(({ aws_sso: _a, azure_device_code: _z, ...w }) => (w.flow === "device_code" ? { ...w, flow: "browser_session" } : w)) } });
/** What was sent since the last look. */
const since = (hub) => hub.sent.splice(0);

for (const [id, { manifest, key, session }] of Object.entries(APART)) {
  for (const [from, to] of [[key, session], [session, key]]) {
    test(`${id}: ${from.name} refused, then ${to.name}: the draft is removed and a new one added, on the same connection`, async () => {
      await onSwitch(manifest, async (r, hub) => {
        hub.bad.add(from.id);
        await r.start(from);
        assert.equal(r.sheet.stage(), "failed");
        // A key is kept for the next try; a sign-in with no secret handed over goes behind its failure.
        const kept = !!from.secrets;
        await r.settle();
        assert.equal(hub.profiles.length, kept ? 1 : 0);
        const [old] = hub.profiles;
        const connection = hub.connections[0]?.id;
        hub.sync();
        since(hub);
        await r.start(to);
        assert.equal(r.sheet.stage(), "done", r.sheet.why());
        const sent = since(hub);
        assert.ok(!sent.includes("update"), "never asked to move it");
        if (kept) {
          assert.deepEqual(sent.slice(0, 3), ["install", "remove", "add"]);
          assert.equal(hub.connections[0].id, connection);
          assert.notEqual(hub.profiles[0].id, old.id);
        }
        assert.equal(hub.profiles.length, 1, "one profile, no orphan");
        const [now] = hub.profiles;
        // What was typed for the other way stays where this one asks for it too (a directory's ID).
        const names = new Set(manifest.auth.providers.find((w) => w.id === to.id).fields.map((f) => f.name));
        const asked = Object.fromEntries(Object.entries({ ...from.typed, ...to.typed }).filter(([name]) => names.has(name)));
        assert.deepEqual([now.provider, now.name, now.fields, now.secrets], [to.id, "Personal", asked, to.secrets ?? {}], "only what the new way asks for, under a name of the member's kind: never the way's");
        assert.equal(r.sheet.ours.profile, now.id);
      });
    });
  }

  test(`${id}: a rule only the hub knows still ends in a new profile (its refusal read)`, async () => {
    // The catalog says nothing the sheet knows the rule by, so it asks for the move and is refused.
    const silent = silentOf(manifest);
    await onSwitch(silent, async (r, hub) => {
      hub.bad.add(key.id);
      await r.start(key);
      const [old] = hub.profiles;
      since(hub);
      hub.refuse.update = `${manifest.name}'s profile ${old.name} keeps the way it signs in: add another profile for the other way`;
      await r.start(session);
      assert.deepEqual(since(hub), ["install", "forget", "update", "remove", "add", "login", "test"]);
      assert.equal(r.sheet.stage(), "done", r.sheet.why());
      assert.deepEqual(hub.profiles.map((p) => [p.provider, p.id === old.id]), [[session.id, false]]);
    });
  });

  test(`${id}: a level lowered with the other way chosen is the new profile's, asked first or made again on the hub's refusal`, async () => {
    const silent = { ...manifest, auth: { ...manifest.auth, providers: manifest.auth.providers.map(({ aws_sso: _a, azure_device_code: _z, ...w }) => w) } };
    for (const m of [manifest, silent])
      await onSwitch(m, async (r, hub) => {
        r.sheet.setLevel("standard");
        hub.bad.add(key.id);
        await r.start(key);
        assert.deepEqual(hub.profiles.map((p) => p.capability_tier), ["standard"]);
        if (m === silent) hub.refuse.update = `${m.name}'s profile ${hub.profiles[0].name} keeps the way it signs in: add another profile for the other way`;
        r.sheet.setLevel("read_only");
        await r.start(session);
        assert.equal(r.sheet.stage(), "done", r.sheet.why());
        assert.deepEqual(hub.profiles.map((p) => [p.provider, p.capability_tier]), [[session.id, "read_only"]]);
      });
  });

  test(`${id}: a draft the hub does not remove is kept, said, and removed by the next try`, async () => {
    await onSwitch(manifest, async (r, hub) => {
      hub.bad.add(key.id);
      await r.start(key);
      const [old] = hub.profiles;
      hub.refuse.remove = "the hub is away";
      since(hub);
      await r.start(session);
      assert.deepEqual([r.sheet.stage(), r.sheet.why()], ["failed", "the hub is away"]);
      assert.deepEqual(since(hub), ["install", "remove"], "nothing added beside it");
      assert.equal(r.sheet.ours.profile, old.id, "still the sheet's to take back");
      await r.start(session);
      assert.equal(r.sheet.stage(), "done", r.sheet.why());
      assert.deepEqual(hub.profiles.map((p) => p.provider), [session.id]);
    });
  });

  test(`${id}: a new profile refused once the draft is gone: the next try adds it, with nothing left to remove`, async () => {
    await onSwitch(manifest, async (r, hub) => {
      hub.bad.add(key.id);
      await r.start(key);
      hub.sync();
      hub.refuse.add = "the hub is away";
      await r.start(session);
      assert.deepEqual([r.sheet.stage(), r.sheet.why(), r.sheet.ours.profile, hub.profiles.length], ["failed", "the hub is away", "", 0]);
      since(hub);
      await r.start(session);
      assert.deepEqual(since(hub), ["install", "add", "login", "test"]);
      assert.equal(r.sheet.stage(), "done", r.sheet.why());
      assert.equal(hub.profiles[0].name, "Personal", "the removed draft's name is free, though its row is still listed");
    });
  });

  for (const at of ["forget", "update"]) {
    test(`${id}: stopped or closed while a move the hub refuses is at its ${at}: nothing is left, however it ends`, async () => {
      const silent = silentOf(manifest);
      for (const how of ["stopped", "closed"])
        await onSwitch(silent, async (r, hub) => {
          hub.bad.add(key.id);
          await r.start(key);
          hub.sync();
          since(hub);
          hub.refuse.update = `${manifest.name}'s profile ${hub.profiles[0].name} keeps the way it signs in: add another profile for the other way`;
          hub.hold(at);
          const run = r.start(session);
          await r.settle();
          assert.equal(hub.sent.at(-1), at);
          if (how === "closed") r.sheet.close();
          else {
            r.sheet.makeSetup(session.id).to("idle");
            r.x.fall();
          }
          await r.settle();
          assert.equal(hub.sent.at(-1), at, `${how}: the take-back waits for the whole of it`);
          hub.release();
          await run;
          await r.settle();
          assert.deepEqual([hub.connections, hub.profiles], [[], []], how);
          assert.equal(hub.sent.includes("add"), how === "stopped", "closed: no new one is made");
          assert.equal(hub.sent.at(-1), "disconnect");
        });
    });
  }

  for (const at of ["remove", "add"]) {
    test(`${id}: closed while the draft's ${at} is on its way: nothing is left, though the rows still list the draft`, async () => {
      await onSwitch(manifest, async (r, hub) => {
        hub.bad.add(key.id);
        await r.start(key);
        hub.sync();
        since(hub);
        hub.hold(at);
        const run = r.start(session);
        await r.settle();
        assert.equal(hub.sent.at(-1), at);
        r.sheet.close();
        await r.settle();
        assert.ok(!hub.sent.includes("disconnect"), "the take-back waits for what is on its way");
        hub.release();
        await run;
        await r.settle();
        assert.deepEqual([hub.connections, hub.profiles], [[], []]);
        assert.equal(hub.sent.includes("add"), at === "add", "closed before the add: it is never sent");
      });
    });

    test(`${id}: stopped while the draft's ${at} is on its way: what lands is taken back, never between the two`, async () => {
      await onSwitch(manifest, async (r, hub) => {
        hub.bad.add(key.id);
        await r.start(key);
        hub.sync();
        since(hub);
        hub.hold(at);
        const run = r.start(session);
        await r.settle();
        r.sheet.makeSetup(session.id).to("idle");
        r.x.fall();
        hub.release();
        await run;
        await r.settle();
        assert.deepEqual(hub.sent, ["install", "remove", "add", "remove", "disconnect"]);
        assert.deepEqual([hub.connections, hub.profiles], [[], []]);
      });
    });
  }
}

test("back to the first way again: its name and slug are free, though the rows still list the draft removed", async () => {
  const { manifest, key, session } = APART.aws;
  await onSwitch(manifest, async (r, hub) => {
    hub.bad.add(key.id);
    await r.start(key);
    hub.sync();
    hub.refuse.add = "the hub is away";
    await r.start(session);
    hub.bad.clear();
    await r.start(key);
    assert.equal(r.sheet.stage(), "done", r.sheet.why());
    assert.deepEqual(hub.profiles.map((p) => [p.name, p.slug]), [["Personal", "personal"]], "never \"Work\"");
  });
});

test("Telegram's two ways: the same profile still moves between them in place", async () => {
  await onSwitch(shippedManifest("telegram"), async (r, hub) => {
    const pasted = { id: "session_string", typed: { api_id: "12345" }, secrets: { api_hash: "0".repeat(32), session_string: "1bad" } };
    hub.bad.add("session_string");
    await r.start(pasted);
    const [old] = hub.profiles;
    since(hub);
    await r.start({ id: "telegram_login", typed: {} }, { fields: () => ({}) });
    assert.equal(r.sheet.stage(), "done", r.sheet.why());
    assert.deepEqual(since(hub), ["install", "forget", "update", "login", "test"]);
    assert.deepEqual(hub.profiles.map((p) => [p.id, p.provider, p.secrets]), [[old.id, "telegram_login", {}]]);
  });
});

// ------------------------------------------------------------------ what an Add sheet says of what it adds

const KN = await loadTsx(`${DIR}/SetupKinds`, { ...real, "solid-js": SOLID, "./SetupFields": F }, { tail: "export { NoneKind };" });
/** The facts an Add sheet draws of `entry`, in order: each one's key, its words (a value drawn as code by its text) and its help. */
function factsOf(entry) {
  let facts;
  const codes = [];
  const was = globalThis.__wbsSeen;
  globalThis.__wbsSeen = (tag, props, kids) => {
    if (tag === "code") codes.push(kids.flat().join(""));
    if (props?.facts) facts = props.facts;
  };
  try {
    SOLID.createRoot((dispose) => {
      KN.NoneKind({ x: { entry, catalog: () => CAT, way: entry.setup, who: entry.name, stage: () => "idle", hostName: () => "Mac Studio", values: () => ({}), use: () => {}, Can: () => null } });
      dispose();
    });
  } finally {
    globalThis.__wbsSeen = was;
  }
  return facts.map((f) => [f.k, f.v === null ? codes.shift() : f.v, ...(f.help ? [f.help] : [])]);
}

test("a hosted server's Add sheet says where the server is, never who runs it, a tool or a download (CoinGecko, Kiwi)", () => {
  const closed = ["Source", "Pill cannot inspect it"];
  assert.deepEqual(factsOf(shipped("coingecko")), [["Server", "mcp.api.coingecko.com"], closed]);
  assert.deepEqual(factsOf(shipped("kiwi")).map(([k]) => k), ["Server", "Source"]);
  assert.deepEqual(factsOf({ ...shipped("coingecko"), runs: {} }), [["Server", "Hosted"], closed], "no one address: never an empty one");
  // The member's own server: no vendor's name nor address.
  const own = shipped("coingecko");
  assert.deepEqual(factsOf({ ...own, runs: { ...own.runs, customHost: true, host: undefined } }), [["Server", "Your server"], closed]);
});

test("a program's Add sheet says its tool, its source and its version", () => {
  const of = (id) => factsOf(shipped(id)).slice(1);
  assert.deepEqual(factsOf(shipped("kicad"))[0][0], "Tool");
  assert.deepEqual(of("kicad"), [["Source", "Open source, GPL-3.0-or-later"], ["Version", "Your own install"]]);
  assert.deepEqual(of("ffmpeg"), [["Source", "Open source, GPL-3.0-or-later"], ["Version", "Homebrew or your own install"]]);
  assert.deepEqual(of("uk-legislation")[1], ["Version", "Pinned", "The download is checked before it runs."]);
});

// ------------------------------------------------------------------ what a level lets it do, in words

const PARTS = await loadTsx(`${DIR}/parts`);
const LEVELS = ["read_only", "standard", "admin"];
/** Every built-in's ways in, from the manifests themselves: `{ at, tiers, way }`. */
const WAYS = readdirSync(resolve(SRC, "../../../plugins/integrations"), { withFileTypes: true })
  .filter((d) => d.isDirectory())
  .map((d) => [d.name, resolve(SRC, `../../../plugins/integrations/${d.name}/pill-plugin.json`)])
  .filter(([, file]) => existsSync(file))
  .flatMap(([id, file]) => {
    const m = JSON.parse(readFileSync(file, "utf8"));
    const ways = m.auth?.providers ?? [m.auth ?? {}];
    return ways.map((way) => ({ at: way.id ? `${id} (${way.id})` : id, tiers: m.runtime?.capability_tiers ?? [], way, runtime: m.runtime ?? {} }));
  });
/**
 * What holds a way at `level`, above Read-only: the level's own command list and pinned settings, the flags blocked at it,
 * and the scopes its sign-in asks for. Two levels held to the same are the same, whatever they are called.
 */
function heldTo({ way, runtime }, level) {
  const scopes = (s) => (Array.isArray(s) ? s : s?.[level]) ?? null;
  const flags = (runtime.blocked_flags ?? []).filter((f) => !f.tier || LEVELS.indexOf(f.tier) >= LEVELS.indexOf(level)).map((f) => JSON.stringify([f.subcommand ?? null, f.flag]));
  return JSON.stringify([runtime.tier_subcommands?.[level] ?? null, runtime.tier_runtime?.[level] ?? null, flags, scopes(way.oauth?.scopes), scopes(way.remote_mcp_oauth?.scopes)]);
}
/** What is wrong with a way's Standard and Admin lists beside what holds each: "" where they are honest. */
function levelsWrong(w) {
  const { standard, admin } = w.way.permissions ?? {};
  if (!standard || !admin) return "";
  const alike = heldTo(w, "standard") === heldTo(w, "admin");
  const kept = admin.filter((line) => !standard.includes(line));
  if (alike && kept.length) return `Standard is held to no less than Admin, and does not say: ${kept.join("; ")}`;
  if (alike && standard.length !== admin.length) return "Standard is held to no less than Admin, and Admin does not say it all";
  if (!alike && standard.join() === admin.join()) return "Admin is held to more than Standard, and says the same";
  return "";
}
/** Why a line is a vendor's tag and not words: "" where it reads as words. */
function tagIn(line) {
  if (!/^[A-Z]/.test(line)) return "does not start as a sentence does";
  if (/[A-Za-z0-9]_[A-Za-z0-9]/.test(line)) return "snake_case";
  if (/[A-Za-z]:[A-Za-z]/.test(line)) return "a colon tag";
  if (/:\/\//.test(line)) return "an address";
  if (/[a-z]\.[A-Za-z]/.test(line)) return "a dotted scope";
  if (/\bPVE/.test(line)) return "an internal role";
  return "";
}

test("no built-in's permission list shows a raw scope or permission tag", () => {
  // The check itself knows each kind of tag that was once shown.
  for (const raw of ["repo", "read:org", "delete_repo", "https://mail.google.com/", "ZohoCliq.Chats.READ", "VIEW_PORTFOLIO", "PVEAuditor", "accounting.invoices.read", "read_api", "organization:read"]) assert.notEqual(tagIn(raw), "", raw);
  for (const words of ["Zone: Read", "Places API (New)", "Read & Write", "Manage members, CI/CD variables, deploy keys and access tokens"]) assert.equal(tagIn(words), "", words);
  let lists = 0;
  for (const { at, tiers, way } of WAYS) {
    for (const [what, map] of [["permissions", way.permissions], ...(way.secrets ?? []).map((s) => [`${s.name}'s permissions`, s.permissions])]) {
      if (!map) continue;
      lists++;
      for (const [level, lines] of Object.entries(map)) {
        assert.ok(tiers.includes(level), `${at}: ${what} at ${level}, a level it does not offer`);
        for (const line of lines) assert.equal(tagIn(line), "", `${at}: ${what} at ${level}: "${line}"`);
      }
    }
  }
  assert.ok(lists >= 61, `${lists} lists read`);
});

test("every way that asks for scopes says what each level lets it do, in a few words of its own", () => {
  let oauth = 0;
  let hosted = 0;
  for (const { at, tiers, way } of WAYS) {
    if (way.oauth?.scopes) oauth++;
    if (way.remote_mcp_oauth?.scopes) hosted++;
    if (way.oauth?.scopes || way.remote_mcp_oauth?.scopes) assert.deepEqual(Object.keys(way.permissions ?? {}), tiers, `${at}: a list for each level it offers`);
    const seen = new Set();
    for (const [level, lines] of Object.entries(way.permissions ?? {})) {
      assert.ok(lines.length >= 2 && lines.length <= 5, `${at}: ${lines.length} lines at ${level}`);
      for (const line of lines) assert.ok(line.length <= 80 && !line.endsWith("."), `${at}: "${line}"`);
      // Admin beside Standard is `levelsWrong`'s, below: Read-only is held to less than either.
      if (level !== "admin") assert.ok(!seen.has(lines.join()), `${at}: ${level} says what a lower level does`);
      seen.add(lines.join());
    }
  }
  assert.ok(oauth >= 9 && hosted >= 38, `${oauth} oauth ways, ${hosted} hosted`);
});

test("Standard and Admin say the same exactly where they are held to the same", () => {
  for (const w of WAYS) assert.equal(levelsWrong(w), "", w.at);
  const of = (at) => WAYS.find((w) => w.at === at);
  for (const at of ["github", "gitlab (browser)"]) assert.deepEqual(of(at).way.permissions.standard, of(at).way.permissions.admin, at);
  assert.ok(of("github").way.permissions.standard.includes("Delete repositories and packages"));
  // The mistake this holds off: a power said under Admin alone, where nothing keeps Standard from it.
  const gh = of("github");
  const less = (permissions, runtime = gh.runtime) => levelsWrong({ ...gh, runtime, way: { ...gh.way, permissions } });
  assert.match(less({ standard: ["Change code"], admin: ["Change code", "Delete repositories"] }), /does not say: Delete repositories/);
  assert.match(less({ standard: ["Change code", "Delete repositories"], admin: ["Change code"] }), /Admin does not say it all/);
  // Held apart, by commands, flags or scopes, the two must differ.
  const lists = { standard: ["Change code"], admin: ["Change code"] };
  assert.match(less(lists, { ...gh.runtime, tier_subcommands: { ...gh.runtime.tier_subcommands, standard: [["pr"]] } }), /says the same/);
  assert.match(less(lists, { ...gh.runtime, blocked_flags: [{ flag: "--admin", tier: "standard" }] }), /says the same/);
  assert.match(levelsWrong({ ...gh, way: { ...gh.way, oauth: { scopes: { standard: ["repo"], admin: ["repo", "delete_repo"] } }, permissions: lists } }), /says the same/);
});

test("a choice of level never swaps the control it is made on: one row or a list, the same at every level", () => {
  const says = (way) => (l) => {
    const own = PARTS.permissionsFor(way, l);
    return own.length ? own : [C.CAN[l]];
  };
  const one = (way, levels) => S.oneLineEach(levels, says(way));
  const neon = WAYS.find((w) => w.at === "neon");
  assert.equal(one(neon.way, neon.tiers), false);
  // No words at all: the plain line beside the choice, at every level.
  assert.equal(one({}, LEVELS), true);
  assert.equal(one({ secrets: [{ name: "token", permissions: { standard: ["A: Read", "B: Read"] } }] }, LEVELS), true, "a key's own list is its step's");
  // A member's own manifest that words some levels, or one level at length: a list at all of them.
  assert.equal(one({ permissions: { standard: ["Read issues", "Change issues"] } }, LEVELS), false);
  assert.equal(one({ permissions: { read_only: ["Read issues"], standard: ["Read issues", "Change issues"] } }, ["read_only", "standard"]), false);
  assert.equal(one({ permissions: { read_only: ["Read issues"], standard: ["Change issues"] } }, ["read_only", "standard"]), true);
  // A level it words but does not offer is not asked.
  assert.equal(one({ permissions: { admin: ["Delete issues", "Manage members"] } }, ["read_only", "standard"]), true);
  // The sheet asks it of every level offered, and never of the chosen one.
  const inline = SHEET.match(/const inline = \(\) => ([^;]*);/)[1];
  assert.match(inline, /oneLineEach\(levels, linesAt\)/);
  assert.doesNotMatch(inline, /level\(\)|\blines\(\)/);
});

test("a key with permissions by level always has its level to choose, whether or not its page is named", () => {
  // "Can do" is left to the key's own step, so a way whose step is never drawn would offer no level at all.
  for (const { at, way } of WAYS) if (way.secrets?.some((s) => s.permissions)) assert.ok(F.stepsOf(way.fields ?? [], way.secrets).length, `${at}: the page its key is made on`);
  const pve = WAYS.find((w) => w.at === "proxmox").way;
  const [step] = F.stepsOf(pve.fields, pve.secrets);
  assert.equal(step.title, "Create an API token");
  assert.match(step.note, /Auditor, VM Admin and Datastore User start with PVE\.$/);
  assert.equal(C.fillUrl(step.url, { server: "https://pve.example.lan:8006" }), "https://pve.example.lan:8006/");
  assert.deepEqual(step.inputs.map((d) => d.name), ["token_id", "token_secret"], "made together, on one page");
  // A member's own manifest that names no page: the level and its permissions are drawn over the key.
  assert.deepEqual(F.stepsOf([], [{ name: "token", label: "Token", permissions: { read_only: ["Read"] } }]), []);
  assert.match(FIELDS, /<Show when=\{!steps\(\)\.length && perms\(\)\}>[\s\S]{0,400}\{permsStep\(\)\}\s*<\/Show>\s*<For each=\{loose\(\)\}>/);
  assert.equal(FIELDS.match(/permsStep\(\)/g).length, 3, "in a lone key's steps, in any other's, and where there are none: never twice in one sheet");
});

test("the roster carries each way's words and no scopes", () => {
  const words = new Map(WAYS.map((w) => [w.at, w.way.permissions]));
  for (const m of BUNDLED_MANIFESTS) {
    for (const w of m.auth?.providers ?? [m.auth ?? {}]) {
      const at = w.id ? `${m.folder} (${w.id})` : m.folder;
      assert.deepEqual(w.permissions, words.get(at), at);
      assert.ok(!("scopes" in w) && !w.oauth?.scopes && !w.remote_mcp_oauth?.scopes, `${at}: no scopes`);
    }
  }
});

test("a level's list is the way's own words alone: never its scopes, nor what its key's page is ticked with", () => {
  const of = PARTS.permissionsFor;
  const scopes = { read_only: ["repo"], standard: ["repo", "read:org"] };
  for (const way of [undefined, {}, { scopes }, { scopes: ["repo"] }, { oauth: { scopes } }, { remote_mcp_oauth: { scopes } }]) for (const l of LEVELS) assert.deepEqual(of(way, l), [], JSON.stringify(way));
  const key = [{ name: "id" }, { name: "token", permissions: { read_only: ["Zone: Read"] } }];
  assert.deepEqual(of({ oauth: { scopes }, permissions: { read_only: ["Read issues"] }, secrets: key }, "read_only"), ["Read issues"]);
  assert.deepEqual(of({ secrets: key }, "read_only"), [], "what to tick is the setup step's to say, never what agents can do");
  assert.deepEqual(of({ permissions: { standard: ["Change issues"] } }, "read_only"), [], "a level with no words: the caller says the level's own line");
  for (const m of BUNDLED_MANIFESTS) for (const w of m.auth?.providers ?? [m.auth ?? {}]) for (const l of LEVELS) assert.deepEqual(of(w, l), w.permissions?.[l] ?? [], m.folder);
  // Drawn as words wherever they are drawn: no code type, and no guess at what is a tag.
  const profile = source(`${DIR}/Profile.tsx`);
  for (const [name, src] of [["SetupSheet", SHEET], ["Profile", profile]]) {
    assert.doesNotMatch(src, /\bRAW\b|scopesFor/, name);
    assert.doesNotMatch(src, /<Scopes[^>]*\bcode=/, name);
  }
  assert.doesNotMatch(source(`${DIR}/parts.tsx`).match(/export function Scopes[\s\S]*?\n}\n/)[0], /<code/);
});

test("a hub from before the words keeps the roster's, way by way; one that says its own is taken at its word", () => {
  const strip = ({ permissions: _p, ...way }) => way;
  const before = (id, change = (a) => a) => {
    const [m] = hubManifests(id);
    return { ...m, auth: change({ ...strip(m.auth), ...(m.auth.providers ? { providers: m.auth.providers.map(strip) } : {}) }) };
  };
  const merged = (m) => HUB.mergeManifests(BUNDLED_MANIFESTS, [m])[0].auth;
  const bundled = (id) => shipped(id).raw.auth;
  // One way in.
  assert.deepEqual(merged(before("github")).permissions, bundled("github").permissions);
  // Several: each by its id, a way with no words left with none, a way only the hub has left as it is.
  const old = merged(before("emails", (a) => ({ ...a, providers: [...a.providers, { id: "hub_only", flow: "api_key_guided" }] })));
  assert.ok(old.providers.length > 2);
  for (const w of old.providers) assert.deepEqual(w.permissions, bundled("emails").providers.find((b) => b.id === w.id)?.permissions, w.id);
  assert.ok(old.providers.find((w) => w.id === "google_oauth").permissions.read_only.length);
  // The hub's own words win.
  const own = { read_only: ["Read what the hub says"] };
  assert.deepEqual(merged({ ...before("github"), auth: { ...before("github").auth, permissions: own } }).permissions, own);
  assert.deepEqual(merged(before("emails", (a) => ({ ...a, providers: a.providers.map((w) => (w.id === "google_oauth" ? { ...w, permissions: own } : w)) }))).providers.find((w) => w.id === "google_oauth").permissions, own);
  // Another sign-in than the roster's: none of the roster's words are laid under it.
  assert.equal(merged({ ...before("github"), auth: { flow: "api_key_guided" } }).permissions, undefined);
});

// ------------------------------------------------------------------ the hosting CLIs' browser sign-ins (Fly.io)

/**
 * A browser sign-in run on the sheet's own Frame against a hub that keeps its rows: what was called, in order, and the
 * live session, ended by the test (`end`). `took` is what the machine's second step answers to each code.
 */
async function browserSignIn({ entry = "flyctl", provider = "browser", took = () => ({ ok: true, output: {} }), test: tests = () => ({ ok: true, output: {} }) }, fn) {
  const log = [];
  const kept = new Map();
  let n = 0;
  const says = (name, answer) => async (...args) => (log.push(name), answer(...args));
  const ok = { ok: true, output: {} };
  const s = { log, kept, ended: null, code: null, codes: [], cancels: 0 };
  hubNow = {
    install: says("install", () => ok),
    connect: says("connect", () => ({ ok: true, output: { id: "icn_1" } })),
    updateConnection: says("updateConnection", () => ok),
    disconnect: says("disconnect", () => ok),
    profileAdd: says("profileAdd", (a) => (kept.set(`ipf_${++n}`, { provider: a.provider, name: a.name }), { ok: true, output: { id: `ipf_${n}` } })),
    profileUpdate: says("profileUpdate", (a) => (a.provider && a.provider !== kept.get(a.profile)?.provider ? { ok: false, reason: "this profile signs in another way: add a new profile" } : ok)),
    profileSecretSet: says("profileSecretSet", () => ok),
    profileSecretClear: says("profileSecretClear", () => ok),
    removeProfile: says("removeProfile", (_, p) => (kept.delete(p.id), { ok: true, left: false, away: false })),
    profileTest: says("profileTest", (...args) => tests(...args)),
    ownerStepComplete: says("ownerStepComplete", (a) => (s.codes.push(a), took(a))),
    runOwnerStepStream: (a) => {
      log.push("start");
      s.started = a;
      let done;
      const ends = new Promise((r) => (done = r));
      s.end = (state, more = {}) => done({ state, found: { url: "https://fly.io/app/auth/cli/6f74" }, reason: "", ...more });
      const cancel = () => (s.cancels++, log.push("cancel"), s.end("cancelled"));
      return { done: ends, cancel, input: async () => ({ ok: false, reason: "" }), answer: async () => ({ ok: false, reason: "" }) };
    },
  };
  try {
    await onFrame(
      async (r) => {
        /** The browser way's run, as DeviceKind starts it. */
        s.run = (fail = "The sign-in was not approved.") => {
          s.code = null;
          return r.sheet.run({ step: "login", stream: true, found: () => {}, code: (send) => (s.code = send), fail: () => fail });
        };
        s.until = async (is) => {
          for (let i = 0; i < 50 && !is(); i++) await r.settle();
          assert.ok(is(), log.join(" "));
        };
        await fn(s, r);
      },
      { entry, request: { remote: false, provider } },
    );
  } finally {
    hubNow = {};
  }
}

test("Fly.io approved on its machine finishes by itself: no code is asked for, and the profile is checked", async () => {
  await browserSignIn({}, async (s, r) => {
    const run = s.run();
    await s.until(() => s.code);
    s.end("done", { exitCode: 0 });
    await run;
    assert.deepEqual(s.log.filter((n) => ["start", "cancel", "ownerStepComplete", "profileTest", "removeProfile"].includes(n)), ["start", "profileTest"]);
    assert.notEqual(r.sheet.stage(), "failed", r.sheet.why());
    assert.deepEqual([...s.kept.values()], [{ provider: "browser", name: "Personal" }], "named as a person would, never after the way in");
  });
});

test("Fly.io's code pasted while its program waits: that program ends first, then the second step takes the code, then the check", async () => {
  await browserSignIn({}, async (s, r) => {
    const run = s.run();
    await s.until(() => s.code);
    assert.equal(await s.code("fly-code-1"), "");
    await run;
    assert.deepEqual(s.log.filter((n) => ["start", "cancel", "ownerStepComplete", "profileTest", "removeProfile"].includes(n)), ["start", "cancel", "ownerStepComplete", "profileTest"]);
    const { code, integration, profile, provider, node } = s.codes[0];
    assert.deepEqual([code, integration, profile, provider, node], ["fly-code-1", "flyctl", "ipf_1", "browser", MAC.id], "for the same profile, way and machine");
    assert.notEqual(r.sheet.stage(), "failed", r.sheet.why());
  });
});

test("a Fly.io code turned down is said at the field, its rows kept, and the next one pasted finishes it", async () => {
  const says = { lost: "The network connection was lost while signing in", early: "Error: this login hasn't been approved yet", wrong: "flyctl ended with exit code 1" };
  await browserSignIn({ took: (a) => (a.code === "good" ? { ok: true, output: {} } : { ok: false, reason: says[a.code] }) }, async (s, r) => {
    const run = s.run();
    await s.until(() => s.code);
    assert.match(await s.code("lost"), /network connection was lost/, "a reason that says more is said, never blamed on the code");
    for (const own of ["early", "wrong"]) assert.equal(await s.code(own), "That code did not work. Check it, then paste it again.", "in plain words, never the program's own error");
    assert.deepEqual([r.sheet.stage(), [...s.kept.keys()], s.cancels], ["working", ["ipf_1"], 3], "still waiting, nothing taken back");
    assert.equal(await s.code("good"), "");
    await run;
    assert.ok(s.log.includes("profileTest"));
    assert.notEqual(r.sheet.stage(), "failed", r.sheet.why());
    assert.equal(s.log.includes("removeProfile"), false);
  });
});

test("Fly.io's page never approved, or stopped while a code is checked: nothing is left behind", async () => {
  await browserSignIn({}, async (s, r) => {
    const run = s.run();
    await s.until(() => s.code);
    s.end("failed", { exitCode: 1, reason: "flyctl ended with exit code 1" });
    await run;
    await s.until(() => !s.kept.size);
    assert.deepEqual([r.sheet.stage(), r.sheet.why()], ["failed", "The sign-in was not approved."], "never an exit code");
  });
  let taken;
  await browserSignIn({ took: () => new Promise((done) => (taken = done)) }, async (s, r) => {
    void s.run();
    await s.until(() => s.code);
    const sent = s.code("late");
    await s.until(() => taken);
    r.sheet.to("idle");
    taken({ ok: true, output: {} });
    await sent;
    await s.until(() => !s.kept.size);
    assert.deepEqual([r.sheet.stage(), s.log.includes("profileTest")], ["idle", false]);
  });
  // A code turned down, then the wait run out or another way chosen: its program is long gone, and its rows go all the same.
  for (const end of [(r) => r.sheet.to("expired"), (r) => r.sheet.choose("api_token")])
    await browserSignIn({ took: () => ({ ok: false, reason: "" }) }, async (s, r) => {
      const run = s.run();
      await s.until(() => s.code);
      assert.notEqual(await s.code("wrong"), "");
      end(r);
      await run;
      await s.until(() => !s.kept.size);
      assert.equal(s.log.includes("profileTest"), false);
    });
});

test("a sign-in whose program was killed blames nobody, whatever its kind says of one that failed (Review 1 P2-1)", async () => {
  const { couldNotFinish } = await load(`${DIR}/remoteWords`);
  // Each kind's own sentence for a failure, and whose sign-in it is: the integration's name, never a way's.
  for (const [entry, provider, program, fail, who] of [
    ["github", "", "gh", "The sign-in was not approved.", "GitHub"],
    ["flyctl", "browser", "flyctl", "The sign-in was not approved.", "Fly.io"],
    ["microsoft-365", "personal", "ms-365-mcp-server", "The sign-in was not approved.", "Microsoft 365"],
    ["stripe-link", "payments", "link-cli", "Stripe turned the request down.", "Stripe Link"],
    ["gcp", "", "gcloud", "That code did not work. Try again for a new one.", "Google Cloud"],
    ["gcp", "", "gcloud", "Google Cloud's sign-in did not start.", "Google Cloud"],
    ["wacli", "", "wacli", "WhatsApp did not finish linking.", "WhatsApp"],
    // The kind's own is that sentence already, by the provider it signs in with: kept.
    ["vdirsyncer", "google", "vdirsyncer", couldNotFinish("Google"), "Google"],
  ]) {
    const unfinished = `${who}'s sign-in could not finish. Try again.`;
    for (const [reason, says] of [[`${program} was ended by a signal`, unfinished], [`${program} ended with exit code 1`, fail], ["", fail], ["The network connection was lost while signing in", "The network connection was lost while signing in"]])
      await browserSignIn({ entry, provider }, async (s, r) => {
        const run = s.run(fail);
        await s.until(() => s.end);
        s.end("failed", { reason });
        await run;
        assert.deepEqual([r.sheet.stage(), r.sheet.why().replace(/\.$/, "")], ["failed", says.replace(/\.$/, "")], `${entry}: ${reason}`);
      });
  }
});

test("a pasted code's second step killed never blames the code: at the field while the program waits, or on the sheet", async () => {
  const says = { killed: "it was ended by a signal", wrong: "" };
  const took = (a) => ({ ok: false, reason: says[a.code] });
  // Fly.io's, beside its waiting program: said at the field.
  await browserSignIn({ took }, async (s, r) => {
    const run = s.run();
    await s.until(() => s.code);
    assert.equal(await s.code("killed"), "Fly.io's sign-in could not finish. Try again.");
    assert.equal(await s.code("wrong"), "That code did not work. Check it, then paste it again.");
    r.sheet.to("idle");
    await run;
  });
  // Firebase's, once its program printed the page and ended: the sheet's own failure.
  const own = "That code did not work. Try again for a new one.";
  for (const [code, why] of [["killed", "Firebase's sign-in could not finish. Try again."], ["wrong", own]])
    await browserSignIn({ entry: "firebase", provider: "", took }, async (s, r) => {
      const run = s.run(own);
      await s.until(() => s.end);
      s.end("done", { exitCode: 0 });
      await s.until(() => s.code);
      s.code(code);
      await run;
      assert.deepEqual([r.sheet.stage(), r.sheet.why()], ["failed", why]);
    });
});

test("a token that did not work, then the browser instead: a new profile takes the old one's place", async () => {
  for (const [entry, token] of [["flyctl", "api_token"], ["railway", "api_token"], ["netlify", "api_token"], ["heroku", "api_token"], ["planetscale", "service_token"]]) {
    let good = false;
    await browserSignIn({ entry, provider: token, test: () => (good ? { ok: true, output: {} } : { ok: false, reason: "That token was not accepted." }) }, async (s, r) => {
      await r.sheet.run({ secrets: () => ({ TOKEN: "made-up" }), clear: () => {}, fail: () => "It did not sign in." });
      await r.settle();
      assert.deepEqual([r.sheet.stage(), [...s.kept.keys()]], ["failed", ["ipf_1"]], entry);
      r.sheet.choose("browser");
      await r.settle();
      good = true;
      s.log.length = 0;
      const run = s.run();
      await s.until(() => s.end);
      s.end("done", { exitCode: 0 });
      await run;
      assert.deepEqual(s.log.filter((n) => /^profile|^remove|^start/.test(n)), ["removeProfile", "profileAdd", "start", "profileTest"], `${entry}: ${r.sheet.why()}`);
      assert.deepEqual([...s.kept], [["ipf_2", { provider: "browser", name: "Personal" }]], entry);
    });
  }
});

// ------------------------------------------------------------------ a way in recommends another integration (#57499)

/** The catalog with Microsoft 365 in it: its own once it ships, else a stand-in made of Google Workspace's manifest. */
const CAT_MS = byId("microsoft-365")
  ? CAT
  : C.buildCatalog([...BUNDLED_MANIFESTS, { ...BUNDLED_MANIFESTS.find((m) => m.id === "dev.pill.google-workspace"), id: "dev.pill.microsoft-365", folder: "microsoft-365", name: "Microsoft 365", display_name: undefined }]);
/** A hub that makes what a try asks for, and takes it back; `did.connect` holds the connection until a test lands it. */
const MAKES = {
  connect: () => did.connect ?? { ok: true, output: { id: "con_1" } },
  profileAdd: () => ({ ok: true, output: { id: "prf_1" } }),
  removeProfile: () => ({ ok: true }),
  disconnect: () => ({ ok: true }),
};
const email = (provider, more = {}) => ({ entry: "emails", catalog: CAT_MS, hub: MAKES, ...more, request: { provider, remote: false, ...more.request } });
const callsOf = (name) => did.calls.filter((c) => c[0] === name).map((c) => c.slice(1));

test("#57499: Gmail and Google recommend Google Workspace, Outlook's two ways Microsoft 365, by name and in a whole sentence", async () => {
  for (const [way, id, name] of [
    ["gmail", "google-workspace", "Google Workspace"],
    ["google_oauth", "google-workspace", "Google Workspace"],
    ["outlook_oauth", "microsoft-365", "Microsoft 365"],
    ["outlook", "microsoft-365", "Microsoft 365"],
  ])
    await onFrame(async (r) => {
      const i = r.sheet.wayInstead();
      assert.equal(i?.target.id, id, way);
      assert.equal(i.target.name, name);
      assert.equal(i.says, byId("emails").setup.providers.find((p) => p.id === way).instead.says);
      assert.match(i.says, /^\S.*\.$/);
      // What it draws: the mark, the heading, the sentence, and one plain button that names where it goes.
      const drawn = r.seen.find((s) => s.p.when && s.p.when === i);
      assert.ok(drawn, "the sheet draws it as it opens");
      r.seen.length = 0;
      drawn.kids[0](() => i);
      const said = r.seen.flatMap((s) => s.kids).filter((k) => typeof k === "string");
      assert.deepEqual(said, [`Use ${name} instead`, i.says, "Set up"]);
      assert.ok(r.seen.some((s) => s.p.id === id && s.p.size === 20), "its own mark");
      const btn = r.seen.find((s) => s.kids[0] === "Set up");
      assert.equal(btn.p["aria-label"], `Set up ${name}`, "named whole to a screen reader");
      assert.equal(btn.p.kind, undefined, "never a second primary beside the foot's");
      btn.p.onClick();
      assert.equal(callsOf("openSetup")[0][0].integration, id, "its press sets that one up");
    }, email(way));
});

test("#57499: nothing is recommended by a way with no instead, before a way is chosen, or where the catalog does not show it", async () => {
  for (const way of ["icloud", "fastmail", "custom"]) await onFrame(async (r) => assert.equal(r.sheet.wayInstead(), null, way), email(way));
  // The list of ways: none chosen yet. Choosing one brings its recommendation, another's takes its place, or none.
  await onFrame(async (r) => {
    assert.equal(r.sheet.wayInstead(), null, "no way chosen");
    for (const [way, id] of [["gmail", "google-workspace"], ["outlook", "microsoft-365"], ["icloud", undefined], ["google_oauth", "google-workspace"]]) {
      r.sheet.pickWay(way);
      await r.settle();
      assert.equal(r.sheet.wayInstead()?.target.id, id, way);
    }
  }, email(undefined));
  // Held back from the catalog, or not in this hub's at all.
  const without = (id) => CAT_MS.filter((e) => e.id !== id);
  await onFrame(async (r) => assert.equal(r.sheet.wayInstead(), null), email("gmail", { catalog: without("google-workspace") }));
  await onFrame(async (r) => assert.equal(r.sheet.wayInstead(), null), email("outlook_oauth", { catalog: without("microsoft-365") }));
});

test("#57499: a profile signed in again, a sign-in on its way or done, and a sheet with no machine recommend nothing; a failed try does", async () => {
  const kept = { id: "prf_kept", integration_id: "emails", slug: "personal", name: "Personal", provider: "gmail", node_id: "m" };
  await onFrame(async (r) => assert.equal(r.sheet.wayInstead(), null, "signed in again"), email("gmail", { profiles: [kept], request: { again: "prf_kept" } }));
  await onFrame(async (r) => {
    for (const [stage, shown] of [["working", false], ["failed", true], ["working", false], ["expired", true], ["done", false], ["idle", true]]) {
      r.sheet.to(stage);
      await r.settle();
      assert.equal(!!r.sheet.wayInstead(), shown, stage);
    }
    await r.offline(true);
    assert.equal(r.sheet.wayInstead(), null, "no machine to keep it");
    await r.offline(false);
    assert.ok(r.sheet.wayInstead());
  }, email("gmail"));
});

test("#57499: Email's own way stays whole beside it: its fields drawn and live, its primary on", async () => {
  await onFrame(async (r) => {
    assert.ok(r.sheet.wayInstead());
    const held = r.seen.find((s) => s.p.class === "um-int-setup-held");
    assert.ok(!held.p.hidden && !held.p.inert, "the fields are neither hidden nor inert");
    const x = r.sheet.makeSetup("gmail");
    assert.deepEqual([...x.way.fields, ...x.way.secrets].map((f) => f.name), ["email", "password"]);
    let pressed = 0;
    x.use({ act: () => ({ label: "Test and connect", on: () => pressed++ }) });
    r.seen.length = 0;
    r.sheet.foot();
    const pri = r.seen.filter((s) => s.p.kind === "pri");
    assert.equal(pri.length, 1);
    assert.equal(pri[0].kids[0], "Test and connect");
    assert.equal(pri[0].p.disabled, false);
    pri[0].p.onClick();
    assert.equal(pressed, 1);
  }, email("gmail"));
  // Right over the kind's own fields, inside what nowhere's note hides, under a fault.
  const at = ["<Show when={fault() && !gone()}>", "<Show when={wayInstead()}>", "<Show when={gone()}>", "<KindBody x="].map((w) => SHEET.indexOf(w, SHEET.indexOf('class="um-int-setup-held"')));
  assert.ok(at.every((n, i) => n > 0 && (!i || n > at[i - 1])), String(at));
});

test("#57499: the switch opens the other's sheet for the same thread, never cancels, and moves the page only from Email's own", async () => {
  const from = { project: "prj_1", thread: "thr_1", remote: true, node: "m" };
  for (const [at, follows] of [["integrations/emails", true], ["thread/thr_1", false], ["integrations/emails/personal", false], ["inbox", false]]) {
    let cancelled = 0;
    const onCancel = () => cancelled++;
    const onDone = () => assert.fail("never said done");
    await onFrame(async (r) => {
      did.at = at;
      r.sheet.switchTo("google-workspace");
      await r.settle();
      // Exactly these: no onDone (a thread's card binds it to Email), way, level, stage or profile.
      assert.deepEqual(callsOf("openSetup"), [[{ integration: "google-workspace", ...from, onCancel }]], at);
      assert.deepEqual(callsOf("openIntegrations"), follows ? [["google-workspace"]] : [], at);
      if (follows) assert.ok(did.calls.findIndex((c) => c[0] === "openIntegrations") < did.calls.findIndex((c) => c[0] === "openSetup"), "the page moves first: an address that changes closes an open sheet");
      // Pressed twice, or closed as it goes: nothing more.
      r.sheet.switchTo("google-workspace");
      r.sheet.close();
      r.dispose();
      await new Promise((done) => setTimeout(done, 0));
      assert.equal(callsOf("openSetup").length, 1);
      assert.equal(callsOf("closeSetup").length, 0, "the new sheet is never closed by the old one going");
      assert.equal(did.request, callsOf("openSetup")[0][0], "it is still the one asked for");
      assert.equal(cancelled, 0, "onCancel is the new sheet's now");
    }, email("gmail", { request: { ...from, provider: "gmail", level: "standard", stage: "idle", onDone, onCancel } }));
  }
  // The same sheet taken down without a switch does say it was cancelled.
  let cancelled = 0;
  await onFrame(async (r) => {
    r.dispose();
    await new Promise((done) => setTimeout(done, 0));
    assert.equal(callsOf("closeSetup").length, 1, "and closes its own request, so no other host draws it again");
    assert.equal(did.request, null);
  }, email("gmail", { request: { onCancel: () => cancelled++ } }));
  assert.equal(cancelled, 1);
});

test("#57499: the switch takes back what a failed try of Email made, a connection still on its way included", async () => {
  await onFrame(async (r) => {
    const x = r.sheet.makeSetup("gmail");
    assert.deepEqual(await x.connection(), { id: "con_1" });
    assert.deepEqual(await x.profile(), { id: "prf_1" });
    r.sheet.to("failed", "It did not answer.");
    await r.settle();
    r.sheet.switchTo("google-workspace");
    await r.settle();
    assert.equal(callsOf("removeProfile")[0]?.[1].id, "prf_1");
    assert.deepEqual(callsOf("disconnect"), [["con_1"]]);
  }, email("gmail"));
  await onFrame(async (r) => {
    let land;
    did.connect = new Promise((done) => (land = done));
    void r.sheet.makeSetup("gmail").connection();
    r.sheet.switchTo("google-workspace");
    await r.settle();
    assert.deepEqual(callsOf("disconnect"), [], "not made yet");
    land({ ok: true, output: { id: "con_late" } });
    await r.settle();
    assert.deepEqual(callsOf("disconnect"), [["con_late"]], "taken back as it lands");
  }, email("gmail"));
  // Nothing made: nothing asked of the hub.
  await onFrame(async (r) => {
    r.sheet.switchTo("google-workspace");
    await r.settle();
    assert.deepEqual(did.calls.map((c) => c[0]), ["openSetup"]);
  }, email("gmail"));
});

test("#57499: its look: a tone step on the sheet with no edge or shadow, its pill a tint over it, 36 painted in 44 for a finger", () => {
  const css = readFileSync(resolve(SRC, "design/integrations.css"), "utf8");
  const rule = (sel) => css.slice(css.indexOf(`\n${sel} {`), css.indexOf("}", css.indexOf(`\n${sel} {`)));
  const box = rule(".um-int-instead");
  for (const d of ["background: var(--u-control);", "--u-step: color-mix(in srgb, var(--u-text) 10%, transparent);", "border-radius: var(--u-r-panel);", "border: 0;", "box-shadow: none;"]) assert.ok(box.includes(d), d);
  assert.ok(rule(".um-int-instead > .u-btn").includes("border-radius: var(--u-r-pill);"));
  for (const at of ["  :root .um-int-instead > .u-btn {", 'html[data-u-at="phone"] .um-int-instead > .u-btn {']) {
    const touch = css.slice(css.indexOf(at), css.indexOf("}", css.indexOf(at)));
    for (const d of ["height: 44px;", "border-block: 4px solid transparent;", "border-radius: 18px / 22px;", "background-clip: padding-box;"]) assert.ok(css.includes(at) && touch.includes(d), `${at} ${d}`);
  }
});

// ------------------------------------------------------------------ the level is asked once (Proxmox VE's sheet asked for none)
// The kinds themselves on Solid's real core, their JSX walked as the app would draw it (`Show` and `For` followed, the
// sheet's own components run, the kit's controls named by their label), with the sheet's "Can do" noted wherever it
// comes: how many times the level is asked, under which words, where, and what each level says.

const DRAWS = { draws: true };
const SHOW = Symbol("Show");
const FOR = Symbol("For");
const SOLID_DRAWN = { ...SOLID, Show: SHOW, For: FOR };
const FIELDS_DRAWN = await loadTsx(`${DIR}/SetupFields`, { ...real, "solid-js": SOLID_DRAWN }, DRAWS);
const API_DRAWN = { integrationRows: () => ({ connections: () => [], profiles: () => [] }), connectionOf: () => undefined, profilesOf: () => [], hubCallbackOrigin: () => "", telegramLack: () => "" };
const drawnWith = { ...real, "solid-js": SOLID_DRAWN, "./SetupFields": FIELDS_DRAWN, "./api": API_DRAWN, "./localImport": await load(`${DIR}/localImport`), "../../kit": { phone: () => false } };
const EXT_DRAWN = await loadTsx(`${DIR}/ExtensionPairSetup`, { ...drawnWith, "./api": { ...API_DRAWN, pairStep: () => ({}) } }, DRAWS);
const KINDS_DRAWN = await loadTsx(`${DIR}/SetupKinds`, { ...drawnWith, "./ExtensionPairSetup": EXT_DRAWN }, DRAWS);

const unlazy = (v) => (v && typeof v === "object" && "__lazy" in v ? unlazy(v.__lazy()) : v);

/** The words written in a tree, as one line. */
const words = (v) => {
  const n = unlazy(v);
  if (Array.isArray(n)) return n.map(words).join("");
  return typeof n === "string" || typeof n === "number" ? String(n) : n && typeof n === "object" && n !== stub && n.kids ? words(n.kids) : "";
};

/**
 * What a tree draws, in the order it is on the page: "Can do" as `{ can }`, a sentence or a control's hint as
 * `{ say }`, a labelled control or a `data-k` as its name.
 */
function drawn(node, out = []) {
  const n = unlazy(node);
  if (n === stub || n === null || typeof n !== "object") return out;
  if (Array.isArray(n)) return n.forEach((k) => drawn(k, out)), out;
  if (n.can) return out.push(n), out;
  const get = (k) => unlazy(n.p[k]);
  // A lone child may be a function (`Show`'s, `For`'s row): given as written.
  const kids = () => (n.kids.length === 1 ? unlazy(n.kids[0]) : n.kids);
  if (n.t === SHOW) {
    const when = get("when");
    const body = when ? kids() : get("fallback");
    return drawn(typeof body === "function" ? body(() => when) : body, out);
  }
  if (n.t === FOR) return [...(get("each") ?? [])].forEach((v, i) => drawn(kids()(v, () => i), out)), out;
  if (typeof n.t === "function" && n.t !== stub) {
    const props = Object.defineProperties({}, Object.fromEntries([...Object.keys(n.p).map((k) => [k, { get: () => get(k) }]), ["children", { get: kids }]]));
    return drawn(n.t(props), out);
  }
  const name = typeof n.t === "string" ? get("data-k") : get("label");
  if (typeof name === "string") out.push(name);
  const say = n.t === "p" ? words(n.kids) : typeof n.t === "string" ? "" : get("hint");
  if (say && typeof say === "string") out.push({ say });
  const body = kids();
  return drawn(typeof body === "function" ? null : body, out);
}

/** The ways of an entry as the sheet reads them (`wayOf`): what its `providers` share, and over it each one's own. */
const waysOf = (e) => {
  const { providers, providers_label: _l, legacy_provider: _p, ...shared } = e.setup;
  return providers?.length ? providers.map((w) => ({ ...shared, ...w })) : [e.setup];
};

/** The sheet for one way of `entry`, not begun: what it draws. */
function sheetOf(entry, way, { stage = "idle", again } = {}) {
  const values = {};
  const x = {
    entry, way, again, provider: way.id ?? "", ways: entry.setup.providers ?? null, kind: S.kindOf(way),
    request: {}, catalog: () => CAT, open: () => [], pick: () => {}, conn: () => undefined,
    who: way.name ?? entry.name, vendor: entry.name, remote: false,
    stage: () => stage, why: () => "", to: () => {}, level: () => C.defaultLevel(entry), gen: () => 0, live: () => true,
    host: () => "m", hostName: () => "Mac Studio", machine: () => MAC, here: () => true,
    values: () => values, setValue: (k, v) => void (values[k] = v),
    now: () => 0, say: () => {}, after: () => {}, every: () => {}, use: () => {}, goTo: () => {},
    words: (r, f) => r || f, toolWords: (r, f) => r || f, detailsOf: () => "", run: async () => {}, install: async () => "",
    installing: () => false, settingUp: () => {}, installSlow: () => false, whileInstalling: async (_n, work) => work(),
    // As the sheet's own `Can` has it: nothing where no level is offered, nor on a second sign-in but in a key's own step.
    Can: (p = {}) => (C.offeredLevels(entry).length && (!again || p.always) ? { can: p.label ?? "Can do", lines: p.lines } : null),
  };
  return SOLID.createRoot((dispose) => {
    try {
      return drawn(KINDS_DRAWN.KindBody({ x }));
    } finally {
      dispose();
    }
  });
}
const cansOf = (seen) => seen.filter((k) => k.can);
/** The page's controls in order, its sentences left out. */
const namesOf = (seen) => seen.filter((k) => !k.say).map((k) => k.can ?? k);
/** What stands right before and after a sentence, and how many times it is said. */
const around = (seen, say) => {
  const at = seen.findIndex((k) => k.say === say);
  const name = (k) => k?.say ?? k?.can ?? k;
  return { times: seen.filter((k) => k.say === say).length, before: name(seen[at - 1]), after: name(seen[at + 1]) };
};

/** A plugin of the member's own: one key with permissions by level and no page to make it on, signed in by `flow`. */
const PERMISSIONS = { read_only: ["Viewer"], standard: ["Editor"], admin: ["Owner"] };
const ownPlugin = (setup, secret = {}) =>
  C.toEntry({
    ...BUNDLED_MANIFESTS.find((m) => m.folder === "proxmox"),
    id: "example.own", name: "Own", folder: "own",
    auth: { fields: [{ name: "server", label: "Server address", type: "url" }], secrets: [{ name: "key", label: "Key", permissions: PERMISSIONS, ...secret }], ...setup },
  });
/** Each kind that draws a way's own inputs, by what its manifest says. */
const INPUT_KINDS = {
  none: { flow: "none" },
  "oauth_pkce, on the machine": { flow: "oauth_pkce" },
  "oauth_pkce, a code pasted back": { flow: "oauth_pkce", login_stdin_code: true },
  "oauth_pkce, by the hub": { flow: "oauth_pkce", hub_signin: true },
  device_code: { flow: "device_code" },
  api_key_guided: { flow: "api_key_guided" },
  session_vault: { flow: "session_vault" },
  remote_mcp_oauth: { flow: "remote_mcp_oauth" },
};

test("every shipped way asks for the level exactly once: never not at all, never twice", () => {
  const asked = [];
  const notAsked = [];
  for (const m of BUNDLED_MANIFESTS) {
    const e = C.toEntry(m);
    if (!e || !C.offeredLevels(e).length) continue;
    for (const way of waysOf(e)) {
      const at = `${e.id}${way.id ? ` (${way.id})` : ""}, ${S.kindOf(way)}`;
      const n = cansOf(sheetOf(e, way)).length;
      const inputs = !!(way.fields?.length || way.secrets?.length);
      // Two ask none by design: a tool only added makes no profile to hold to a level (one that makes a profile for
      // its machine, or a vendor's server, does: Docker, Tailscale, CoinGecko), and one read from an app on the machine
      // is read-only alone, which its own facts say.
      const added = S.kindOf(way) === "none" && !inputs && e.tier !== "remote" && !C.eachMachine(e);
      const none = added || !!way.local_secret_import;
      if (way.local_secret_import) assert.deepEqual(C.offeredLevels(e), ["read_only"], `${at}: read from an app, it offers no other level`);
      assert.equal(n, none ? 0 : 1, `${at}: the level is asked ${n} times`);
      (none ? notAsked : asked).push(at);
      if (none) assert.ok(!way.secrets?.some((d) => d.permissions), `${at}: permissions by level, and no level asked`);
    }
  }
  assert.ok(asked.length > 100, `the walk reaches the catalog (${asked.length} asked, ${notAsked.length} not)`);
  for (const id of ["proxmox", "docker", "tailscale", "coingecko"]) assert.ok(asked.some((a) => a.startsWith(`${id},`)), `${id} among them`);
  assert.ok(notAsked.some((a) => a.startsWith("ffmpeg,")), "a tool only added is not");
});

test("on a phone, a browser window's sign-in says where to sign in, and promises no window nor asks a level it cannot use", async () => {
  const entry = shipped("uber");
  const sheet = async (phone, { web = true, host = "m" } = {}) => {
    const there = { ...API_DRAWN, integrationRows: () => ({ connections: () => (web ? [{ id: "icn_web", integration_id: "agent-browser" }] : []), profiles: () => [] }), connectionOf: (rows, id) => rows.find((c) => c.integration_id === id) };
    const KW = await loadTsx(`${DIR}/SetupKinds`, { ...drawnWith, "./api": there, "../../kit": { phone: () => phone } }, { ...DRAWS, tail: "export { BrowserKind };" });
    return SOLID.createRoot((dispose) => {
      let parts;
      const tree = KW.BrowserKind({ x: { entry, way: entry.setup, who: "Uber", again: undefined, catalog: () => CAT, stage: () => "idle", here: () => false, host: () => host, hostName: () => (host ? "MacBook" : ""), values: () => ({}), detailsOf: () => "", use: (p) => (parts = p), run: async () => {}, installing: () => false, installSlow: () => false, whileInstalling: async (_n, work) => work(), Can: () => ({ can: "Can do" }) } });
      const seen = { body: drawn(tree), act: parts.act()?.label ?? null, last: parts.last() && words(parts.last()), closes: parts.onlyCloses() };
      dispose();
      return seen;
    });
  };
  const phone = { body: [], act: null, last: "Open Pill on MacBook to sign in to Uber.", closes: true };
  assert.deepEqual(await sheet(true), phone);
  assert.deepEqual(await sheet(true, { web: false }), phone, "Web Browser not added: nor is it asked for first");
  assert.deepEqual(await sheet(true, { host: "" }), { ...phone, last: null }, "no machine to name: no sentence with a hole in it");
  // Anywhere else it is all there: the same rig draws it, so what a phone leaves out is really left out.
  assert.deepEqual(await sheet(false), { body: [{ say: "A browser window opens on MacBook's screen. Sign in there as you would in any browser." }, { can: "Can do" }], act: "Open sign-in window", last: null, closes: false });
  const first = await sheet(false, { web: false });
  assert.deepEqual([first.act, first.closes], ["Add Web Browser", false]);
  assert.ok(first.body.includes("What it needs first"), JSON.stringify(first.body));
});

test("a sign-in, or Web Browser's add, under way as the window narrows to a phone's width is still cancelled, never only closed (Review 2 Minor 1)", async () => {
  const entry = shipped("uber");
  let narrow = false;
  let stage = "idle";
  const there = { ...API_DRAWN, integrationRows: () => ({ connections: () => [], profiles: () => [] }), connectionOf: () => undefined, install: () => new Promise(() => {}) };
  const KW = await loadTsx(`${DIR}/SetupKinds`, { ...drawnWith, "./api": there, "../../kit": { phone: () => narrow } }, { ...DRAWS, tail: "export { BrowserKind };" });
  SOLID.createRoot((dispose) => {
    let parts;
    KW.BrowserKind({ x: { entry, way: entry.setup, who: "Uber", again: undefined, catalog: () => CAT, stage: () => stage, gen: () => 0, live: () => true, say: () => {}, here: () => false, host: () => "m", hostName: () => "MacBook", values: () => ({}), detailsOf: () => "", use: (p) => (parts = p), run: async () => {}, installing: () => false, installSlow: () => false, whileInstalling: async (_n, work) => work(), Can: () => null } });
    const add = parts.act();
    narrow = true;
    assert.equal(parts.onlyCloses(), true, "nothing begun");
    stage = "working";
    assert.equal(parts.onlyCloses(), false, "a sign-in under way");
    stage = "idle";
    add.on();
    SOLID.flush();
    assert.equal(parts.onlyCloses(), false, "Web Browser on its way");
    dispose();
  });
});

test("Docker: nothing to sign in to, but a profile is made for its machine, so its level is asked, never Admin unseen", () => {
  const e = byId("docker");
  assert.deepEqual([S.kindOf(e.setup), !!e.setup.fields?.length, !!e.setup.secrets?.length, C.eachMachine(e)], ["none", false, false, true]);
  assert.deepEqual(C.offeredLevels(e), ["read_only", "standard", "admin"]);
  assert.equal(C.defaultLevel(e), "admin");
  assert.deepEqual(cansOf(sheetOf(e, e.setup)).map((c) => c.can), ["Can do"]);
  // The one fact both turn on: a profile made is a level asked.
  const kind = KINDS.slice(KINDS.indexOf("function NoneKind"), KINDS.indexOf("function OauthKind"));
  assert.match(kind, /noProfile: !makes,/);
  assert.match(kind, /<Show when=\{makes\}>\{f\.can\(\)\}<\/Show>/);
});

test("Proxmox VE: its token is made before its ID is asked for, then the permissions to give it, with Proxmox's own roles", () => {
  const e = byId("proxmox");
  const seen = sheetOf(e, e.setup);
  assert.deepEqual(namesOf(seen), ["Server address", "Certificate fingerprint (optional)", "Token ID", "token_secret", "Give it these permissions"]);
  const [can] = cansOf(seen);
  assert.deepEqual(can.lines("read_only"), ["Auditor role: view everything"]);
  assert.deepEqual(can.lines("standard"), ["VM Admin role: manage VMs and containers", "Datastore User role: use storage and make backups"]);
  assert.deepEqual(can.lines("admin"), ["Administrator role: full access"]);
  // The page is the member's own server: named once its address is typed, and its note stands over the token's own fields.
  const note = e.setup.fields.find((d) => d.name === "token_id").create_note;
  assert.deepEqual(around(seen, note), { times: 1, before: "Type the server address above first.", after: "Token ID" });
  assert.equal(C.defaultLevel(e), "admin", "the level it starts at is now shown, and can be lowered");
});

test("Proxmox VE signed in again: its level and that level's roles are still said, once", () => {
  const e = byId("proxmox");
  const again = { id: "ipf_pve", name: "Homelab", capability_tier: "standard", fields: {} };
  const seen = sheetOf(e, e.setup, { again });
  const cans = cansOf(seen);
  assert.deepEqual(cans.map((c) => c.can), ["Give it these permissions"]);
  assert.deepEqual(cans[0].lines(again.capability_tier), ["VM Admin role: manage VMs and containers", "Datastore User role: use storage and make backups"]);
  assert.deepEqual(namesOf(seen), namesOf(sheetOf(e, e.setup)), "the same sheet as the first time");
  // The sheet's own `Can` says the profile's level in words there, never a choice of another.
  assert.match(SHEET, /<Show when=\{levels\.length > 1 && !again\} fallback=\{p\.raise \? <Rise \/> : <p class="um-int-v">\{levelWord\(level\(\)\)\}<\/p>\}>/);
  assert.match(SHEET, /<Show when=\{levels\.length && \(!again \|\| p\.always \|\| p\.raise \|\| raiseConfirmed\(\)\)\}>/);
  // A sign-in with no roles of its own asks nothing the second time.
  const docker = byId("docker");
  assert.deepEqual(cansOf(sheetOf(docker, docker.setup, { again })), []);
});

test("how a key is made is said where no page makes it: over its permissions, else under its label", () => {
  const note = (d) => d.create_note;
  // A plugin whose key has permissions and no page: a heading of its own right before them, so "it" is the key.
  const pageless = ownPlugin({ flow: "api_key_guided" }, { label: "Token secret", create_note: "Under Settings, press New token." });
  assert.deepEqual(around(sheetOf(pageless, pageless.setup), "Under Settings, press New token."), { times: 1, before: "make", after: "Give it these permissions" });
  assert.match(FIELDS, /<span class="um-int-k">\{makeTitle\(d\(\)\)\}<\/span>/);
  assert.equal(F.stepsOf([], [{ ...pageless.setup.secrets[0], create_url: "https://own.example.com" }])[0].title, "Create a token secret");
  // Flighty's pasted token names no permissions: said in the key's own block, before its field.
  for (const [id, name] of [["flighty", "token"]]) {
    const e = byId(id);
    const way = waysOf(e).find((w) => !w.local_secret_import && w.secrets?.some((d) => d.name === name));
    const seen = sheetOf(e, way);
    const said = around(seen, note(way.secrets.find((d) => d.name === name)));
    assert.deepEqual([said.times, said.before], [1, name], id);
    assert.ok(!seen.includes("make"), `${id}: no heading of its own`);
  }
  // Every shipped input that says how it is made says it once, page or none; where the way's numbered guide says its
  // steps instead (a client of the member's own: Slack, Asana), the note is not said beside it.
  let notes = 0;
  const guides = [];
  for (const m of BUNDLED_MANIFESTS) {
    const e = C.toEntry(m);
    if (!e) continue;
    for (const way of waysOf(e)) {
      // The kinds that draw what a way asks for; a one-click import asks for nothing.
      if (way.local_secret_import || !["none", "oauth_pkce", "device_code", "api_key_guided", "session_vault", "remote_mcp_oauth"].includes(S.kindOf(way))) continue;
      const inputs = [...(way.fields ?? []), ...(way.secrets ?? [])];
      // Inputs made on one page share its step, which says the first one's note.
      const firsts = inputs.filter((d, i) => d.create_note && (!d.create_url || inputs.findIndex((o) => o.create_url === d.create_url) === i));
      const all = sheetOf(e, way).filter((k) => k.say).map((k) => k.say);
      const guided = KINDS_DRAWN.showsInlineSetupGuide(e, way);
      if (guided && firsts.length) guides.push(e.id);
      for (const d of firsts) {
        notes++;
        assert.equal(all.filter((s) => s.includes(d.create_note.trim())).length, guided ? 0 : 1, `${e.id}${way.id ? ` (${way.id})` : ""}, ${d.name}`);
      }
    }
  }
  assert.ok(notes > 50, `the walk reaches the catalog's notes (${notes})`);
  for (const id of ["asana", "slack", "google-workspace"]) assert.ok(guides.includes(id), `${id} is guided (${guides.join(", ")})`);
  // A plugin's own field with no page says it in its hint, before what the hint says already.
  const own = ownPlugin({ flow: "api_key_guided", fields: [{ name: "org", label: "Organization", create_note: "It is in your account's settings.", hint: "Ten digits." }] });
  assert.ok(sheetOf(own, own.setup).some((k) => k.say === "It is in your account's settings. Ten digits."));
  // With a page, the page's step says it, and the field under it does not say it again.
  const paged = ownPlugin({ flow: "api_key_guided" }, { create_url: "https://own.example.com/keys", create_note: "Under Keys, press New." });
  assert.equal(around(sheetOf(paged, paged.setup), "Under Keys, press New.").times, 1);
});

test("the sign-in sheet's frame never scrolls: the segments' hidden inputs stay in the body that does", () => {
  const css = source("design/integrations.css");
  assert.match(css, /\.um-int-setup-sheet\.u-sheet-in \{\s*overflow: hidden;\s*overflow: clip;\s*\}/);
  assert.match(css, /\.um-int-setup-sheet > \.u-sheet-b \{\s*position: relative;\s*\}/);
});

test("three levels always stand under their line, so the choice never moves as the line changes; two and one keep the row", () => {
  assert.match(SHEET, /data-k="can" data-row="inline" data-stack=\{levels\.length > 2 && !again \? "" : undefined\}/);
  assert.match(source("design/integrations.css"), /\.um-int-f\[data-k="can"\]\[data-row="inline"\]\[data-stack\] \{\s*display: grid;/);
});

test("a plugin of the member's own: permissions by level are asked once in every kind that draws inputs, with a page for the key or none", () => {
  for (const [kind, setup] of Object.entries(INPUT_KINDS))
    for (const [page, secret] of Object.entries({ "no page": {}, "a page": { create_url: "https://own.example.com/keys" } })) {
      const e = ownPlugin(setup, secret);
      const cans = cansOf(sheetOf(e, e.setup));
      assert.deepEqual(cans.map((c) => c.can), ["Give it these permissions"], `${kind}, ${page}`);
      for (const [l, lines] of Object.entries(PERMISSIONS)) assert.deepEqual(cans[0].lines(l), lines, `${kind}, ${page}, ${l}`);
      // The same key with no permissions named: the sheet's own "Can do", once.
      const bare = ownPlugin(setup, { ...secret, permissions: undefined });
      assert.deepEqual(cansOf(sheetOf(bare, bare.setup)).map((c) => c.can), ["Can do"], `${kind}, ${page}, no permissions named`);
    }
  // A browser's session brings its own secrets, so none is asked and the permissions are not the inputs' to draw.
  const window = ownPlugin({ flow: "browser_session" });
  assert.deepEqual(cansOf(sheetOf(window, window.setup)).map((c) => c.can), ["Can do"]);
  // A code that ran out takes the inputs away: the sheet's own "Can do" stands alone.
  const code = ownPlugin({ flow: "device_code" });
  assert.deepEqual(cansOf(sheetOf(code, code.setup, { stage: "expired" })).map((c) => c.can), ["Can do"]);
});
