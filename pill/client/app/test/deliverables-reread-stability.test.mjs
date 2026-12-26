// `#38144` (`itm_01MAACZHQNBAKQ81RZYM6HNT1K`): a picture read beside a thread, Expanded, on a phone or in Compare
// loaded, fitted (`24%`), and then, 15 seconds later, lost its size readout under a loading surface that never lifted.
// `DeliverableView` reads its file again every `REREAD_MS` (and after every command): fresh objects for an unchanged
// revision. It set them anyway (`now !== v.revision`), the Surface handed the adapter a new `mounted()` (the same
// address in it), and every adapter effect keyed on a plain `() => props.fileUrl` ran again (Solid 2 effects never
// compare: `engineering/solid-2-ui-hazards` §1). The picture's reset wiped its loaded size while the `<img>` kept its
// `src`, so no second `load` ever came.
//
// Checked here three ways:
//   - with no page: `sameRevisionRecord`, the View's guard against an unchanged revision read again; and, from the
//     source, every adapter effect on the address or revision keyed on a memo (Office's Compare diff, the deck's opened
//     boxes, the text and media readers);
//   - in a real headless Chrome, the Surface built by Vite as the app builds it, with each read again pushed through
//     it as `DeliverableView` does (an equal clone of the revision, a clone of the record, then a revision whose summary
//     changed for the same address): a probe adapter counts what reaches it (main side and Compare's other side); the
//     real picture (PNG and SVG), table and 3D model adapters keep what they drew, never fetch again, never show their
//     wait again; a picture already loaded (cached) never sticks in its wait.
//
// The same scenario against the real hub and app (Side Panel, Expanded, phone, Compare, Dark and Light) is
// `deliverables-reread-e2e.test.mjs`.

import { after, before, describe, test } from "node:test";
import assert from "node:assert/strict";
import { spawn } from "node:child_process";
import { createServer } from "node:http";
import { existsSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { mkdtemp, rm } from "node:fs/promises";
import { tmpdir } from "node:os";
import { dirname, extname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { crc32, deflateSync } from "node:zlib";
import { loadMany } from "./ts.mjs";
import { SYNC_ALIAS } from "./sync-alias.mjs";

const here = dirname(fileURLToPath(import.meta.url));
const APP = resolve(here, "..");
const SRC = resolve(APP, "src");
const J = JSON.stringify;
const read = (f) => readFileSync(resolve(SRC, f), "utf8");
const code = (t) => t.replace(/\/\*[\s\S]*?\*\//g, "").replace(/^\s*\/\/.*$/gm, "");

const [guards, reminting] = await loadMany(["deliverables/viewGuards", "deliverables/adapters/remint"]);

// ------------------------------------------------------------------------------------------------- no page

const REV = {
  id: "rev_2",
  deliverable: "del_1",
  seq: 2,
  parents: ["rev_1"],
  state: "committed",
  content_ref: { kind: "attachment", attachment: "att_2" },
  sha256: "ab".repeat(32),
  byte_size: 4096,
  actor: { kind: "member", member: "mem_1" },
  summary: "Key art on a clear ground",
  change_set_summary: { headline: "Key art", changed_count: 2 },
  created_at: 1_700_000_000_000,
  rev: 41,
  created_rev: 40,
};
const clone = (v) => JSON.parse(JSON.stringify(v));

describe("sameRevisionRecord: a revision read again, unchanged, is the same", () => {
  test("a fresh copy of every field (a read again's JSON) is the same; so is the same object, and null with null only as different", () => {
    assert.equal(guards.sameRevisionRecord(REV, clone(REV)), true);
    assert.equal(guards.sameRevisionRecord(REV, REV), true);
    // Keys in another order, an `undefined` field the same as none: still the same record.
    const reordered = Object.fromEntries(Object.entries(clone(REV)).reverse());
    assert.equal(guards.sameRevisionRecord(REV, { ...reordered, resolved_at: undefined }), true);
    assert.equal(guards.sameRevisionRecord(null, REV), false);
    assert.equal(guards.sameRevisionRecord(REV, undefined), false);
  });
  test("any field that changes is another record: state, summary, change set, hash, size, rev, parents, actor, resolution", () => {
    const changed = {
      state: "superseded",
      summary: "Key art, warmer",
      change_set_summary: { headline: "Key art", changed_count: 3 },
      sha256: "cd".repeat(32),
      byte_size: 4097,
      rev: 42,
      parents: ["rev_0"],
      actor: { kind: "member", member: "mem_2" },
      resolved_at: 1_700_000_000_500,
      superseded_by: "rev_3",
      has_inline_patch: true,
    };
    for (const [k, v] of Object.entries(changed)) assert.equal(guards.sameRevisionRecord(REV, { ...clone(REV), [k]: v }), false, k);
    // A change set hydrated on entering Compare, where the list read had none.
    const { change_set_summary: _, ...bare } = clone(REV);
    assert.equal(guards.sameRevisionRecord(bare, REV), false, "a change set read in");
    assert.equal(guards.sameRevisionRecord({ ...clone(REV), parents: ["rev_1", "rev_0"] }, REV), false, "a longer parents list");
  });
});

// Structure, not spelling (`#38144` M3): a memo or a local may be renamed, a line wrapped or a body reformatted, and these
// still hold; what they ratchet is the shape: which getter an effect is keyed on, that it is a memo of the address
// (words), never a fresh arrow or tuple, and that a reset is deferred and settles a picture already loaded.
const S = String.raw;
/** A name, a getter or an expression's parts, with any spacing between them: `ws("a", "(", "b")` → `a\s*\(\s*b`. */
const ws = (...parts) => parts.join(S`\s*`);
/** The name a memo of `body` (a regex source) is kept under, whatever it is called: `const <name> = createMemo(() => <body>)`. */
function memoOf(t, body, what) {
  const m = t.match(new RegExp(S`const (\w+)\s*=\s*createMemo\(\s*\(\)\s*=>\s*(?:\{\s*return\s*)?` + body + S`\s*;?\s*\}?\s*,?\s*\)`));
  assert.ok(m, `${what}: kept in a memo`);
  return m[1];
}
/** The body of the effect keyed on the getter `name` (`createEffect(name, …)`), from its key to the next effect or the end. */
function effectOn(t, name, what) {
  const at = t.search(new RegExp(S`createEffect\(\s*` + name + S`\s*,`));
  assert.ok(at >= 0, `${what}: an effect keyed on the memo \`${name}\` itself`);
  const next = t.indexOf("createEffect(", at + 1);
  return t.slice(at, next < 0 ? undefined : next);
}
/** The bodies of every effect keyed on the getter `name`, in the file's order (`effectOn` reads the first alone). */
function effectsOn(t, name) {
  const key = new RegExp(S`^createEffect\(\s*` + name + S`\s*,`);
  return t.split(/(?=\bcreateEffect\()/).filter((e) => key.test(e));
}
const DEFERRED = /\{\s*defer:\s*true\s*\}/;

describe("readRanOut: whether a failed read could be a ticket that ran out, for each reader", () => {
  const STATUSES = [undefined, 400, 401, 403, 404, 410, 416, 429, 500, 502, 503];
  const yes = (also) => STATUSES.filter((s) => reminting.readRanOut(s, also));
  test("a PDF: 404 and 410 alone; an SVG: no answer at all too; never another refusal", () => {
    assert.deepEqual(yes(), [404, 410]);
    assert.deepEqual(yes({ brokenOff: true }), [undefined, 404, 410]);
  });
  test("each reader asks it its own way, and keeps no list of its own", () => {
    const asks = {
      "adapters/PdfAdapter.tsx": /readRanOut\(\s*status\s*\)/,
      "adapters/ImageAdapter.tsx": /readRanOut\(\s*b\.status\s*,\s*\{\s*brokenOff:\s*true\s*\}\s*\)/,
      "adapters/pdfRange.ts": /readRanOut\(\s*res\.status\s*\)/,
      "adapters/longText.ts": /readRanOut\(\s*res\.status\s*\)/,
    };
    for (const [f, how] of Object.entries(asks)) {
      const t = code(read(`deliverables/${f}`));
      assert.match(t, how, f);
      assert.doesNotMatch(t, /\bstatusRemints\b|===\s*4(?:01|03|04|10)\b/, `${f}: no list of its own`);
    }
  });
});

describe("the wiring: what is set and what an adapter keys on (#38144)", () => {
  test("DeliverableView sets the revision drawn only when its record changed, never on object identity", () => {
    const v = code(read("deliverables/DeliverableView.tsx"));
    assert.match(v, /import\s*\{[^}]*\bsameRevisionRecord\b[^}]*\}\s*from\s*"\.\/viewGuards"/);
    // `if (<now> && !sameRevisionRecord(<now>, <v>.revision)) setView({ ...<v>, revision: <now> })`, any names.
    assert.match(v, new RegExp(S`if\s*\(\s*(\w+)\s*&&\s*!\s*sameRevisionRecord\(\s*\1\s*,\s*(\w+)\.revision\s*\)\s*\)\s*\{?\s*setView\(\s*\{\s*\.\.\.\2\s*,\s*revision:\s*\1\s*\}\s*\)`));
    assert.doesNotMatch(v, /\b\w+\s*!==\s*\w+\.revision\s*\)\s*\{?\s*setView\(/, "never set on object identity");
  });
  test("the Surface hands each side's adapter its address through a memo, and keeps an unchanged revision", () => {
    const s = code(read("deliverables/DeliverableSurface.tsx"));
    for (const side of ["mounted", "before"]) {
      const name = memoOf(s, ws(`${side}\\(\\)`, "\\.fileUrl"), `${side}'s address`);
      assert.match(s, new RegExp(ws("fileUrl=\\{", `${name}\\(\\)`, "\\}")), `${side}: handed on as the memo`);
    }
    assert.doesNotMatch(s, /fileUrl=\{\s*(?:mounted|before)\(\)\.fileUrl\s*\}/, "never the bare getter");
    // The mount is set again only for a changed record or a changed address, never for a fresh copy of the same.
    assert.match(s, new RegExp(S`if\s*\(\s*!\s*sameRevisionRecord\(\s*(\w+)\.revision\s*,\s*(\w+)\.revision\s*\)\s*\|\|\s*\1\.fileUrl\s*!==\s*\2\.fileUrl\s*\)\s*\{?\s*setMounted\(`));
  });
  test("no adapter keys an effect on a plain `() => props.fileUrl` or `() => props.revision?.id` getter", () => {
    // `CodeAndDocsAdapter` is left out (another wave owns it): its effect only sets an equal-guarded address signal that
    // `useBytes` memoizes, and the Surface's `mountedFileUrl` memo already keeps a read again from reaching it.
    for (const f of ["adapters/ImageAdapter.tsx", "adapters/Model3dAdapter.tsx", "adapters/DataGridAdapter.tsx", "adapters/MediaAdapter.tsx", "office/OfficeView.tsx", "office/PresentationEditor.tsx"]) {
      const t = code(read(`deliverables/${f}`));
      assert.doesNotMatch(t, /createEffect\(\s*\(\)\s*=>\s*props\.fileUrl\s*,/, `${f}: an effect on the bare address`);
      assert.doesNotMatch(t, /createEffect\(\s*\(\)\s*=>\s*props\.revision\??\.id\b/, `${f}: an effect on the bare revision id`);
      assert.doesNotMatch(t, /createEffect\(\s*\(\)\s*=>\s*\[[^\]]*\bprops\.fileUrl\b[^\]]*\]/, `${f}: a fresh tuple with the bare address`);
    }
  });
  test("the picture: words for its plan, its SVG read and its address; the reset on the address drawn, deferred, with the cached load settled", () => {
    const t = code(read("deliverables/adapters/ImageAdapter.tsx"));
    // The plan is read as words (`via`), never kept as an object a fresh record would make anew.
    assert.match(t, /createMemo\(\s*\(\)\s*=>\s*imagePlan\([^;]*?\)\.via\s*\)/);
    assert.doesNotMatch(t, /=\s*createMemo\(\s*\(\)\s*=>\s*imagePlan\([^;.]*?\)\s*\)\s*;/, "no plan object memo");
    // The SVG's decode is keyed on a memo of its read, never on `useBytes`'s getter wrapped afresh.
    const svgRead = memoOf(t, S`\(?\s*\w+\(\)\s*===\s*"data"\s*\?\s*\w+(?:\.bytes)?\(\)\s*:\s*null\s*\)?`, "the SVG's read");
    assert.match(effectOn(t, svgRead, "the SVG's decode"), /setSvg\(/);
    // The `<img>`'s address is a memo; the reset (its size, its failure) is keyed on it, deferred, and settles a load.
    const drawn = t.match(/const (\w+)\s*=\s*createMemo\(\s*\(\)\s*=>\s*\{\s*const (\w+)\s*=\s*src\(\);\s*return \2\.s === "ok" \? \2\.src : "";\s*\}\s*\)/)?.[1];
    assert.ok(drawn, "the address drawn kept in a memo of the source");
    const reset = effectOn(t, drawn, "the reset");
    assert.match(reset, DEFERRED, "deferred: the first address is not a change");
    assert.match(reset, /setBroken\(\s*null\s*\)/, "a new address clears the failure");
    assert.match(reset, /if\s*\(\s*!\s*settleLoaded\(\s*\w+\s*,\s*\w+\s*\)\s*\)\s*setNatural\(\s*null\s*\)/, "a size already loaded is settled, not wiped");
    assert.match(t, new RegExp(S`<Show when=\{[^}]*\b${drawn}\(\)\s*\}>`), "the stage is shown on the memo");
    assert.match(t, /el\.complete\s*\|\|\s*el\.naturalWidth\s*<=\s*0\s*\|\|\s*el\.getAttribute\("src"\)\s*!==\s*\w+/, "settled only for its own address, loaded");
  });
  test("the picture's re-mint: a failed ticket address minted again by the host, within a guard counted per view (#38144 M1)", () => {
    const t = code(read("deliverables/adapters/ImageAdapter.tsx"));
    assert.match(t, /import\s*\{[^}]*\bremintGuard\b[^}]*\}\s*from\s*"\.\/remint"/);
    assert.match(t, /onError=\{\s*(\w+)\s*\}/);
    const handler = t.match(/onError=\{\s*(\w+)\s*\}/)[1];
    const body = t.slice(t.search(new RegExp(S`const ${handler}\s*=`)), t.search(new RegExp(S`const ${handler}\s*=`)) + 900);
    assert.match(body, /isTicketAddress\(/, "only a ticket's address is minted again");
    assert.ok(body.search(/mayDraw\(/) >= 0 && body.search(/mayDraw\(/) < body.search(/\.take\(/), "a format this browser can't draw is never minted again (P2-1)");
    assert.match(body, /\.take\(\s*untrack\(\s*\w+\s*\)\s*,\s*\w+\s*\)/, "within the guard, counted per view");
    assert.match(t, /remintFileUrl!?\(\)/, "asked of the host");
    const view = memoOf(t, S`viewKey\(\s*props\.deliverable\s*,\s*props\.revision\s*\)`, "the view counted");
    assert.match(effectOn(t, view, "a new view"), DEFERRED);
    const host = memoOf(t, S`props\.fileUrl`, "the host's address");
    assert.match(effectOn(t, host, "a newer host address"), DEFERRED);
    const card = t.match(/<Show when=\{props\.placement !== "inline"\} fallback=\{(<Notice [^>]*\/>)\}>\s*(<DroppedCard [^\n]*\/>)\s*<\/Show>/);
    assert.ok(card, "the workbook's card, but in a thread's card");
    assert.match(card[2], /\bretry=\{retry\}/, "a failure that could be the network says Try again");
    // Never in a card: its crop is inert (a tap opens the file), so a button there could never be pressed.
    assert.doesNotMatch(card[1], /action|button/i, "nothing to press in a card's crop");
  });
  test("the 3D model loads on words (format and address), the table resets on its address memo, Office diffs on memos, the deck on its revision id, the media reader on its address memo", () => {
    const m = code(read("deliverables/adapters/Model3dAdapter.tsx"));
    // A key of words (a template literal with the address in it) behind a memo, the load keyed on it.
    const key = m.match(/const (\w+)\s*=\s*createMemo\(\s*\(\)\s*=>\s*\{[\s\S]*?return [^;]*`[^`]*\$\{\w+\}[^`]*`[^;]*;\s*\}\s*\);\s*createEffect\(\s*\1\s*,/)?.[1];
    assert.ok(key, "the 3D model's load keyed on a memo of words");
    const g = code(read("deliverables/adapters/DataGridAdapter.tsx"));
    // Two effects on the one memo, each found by what it sets, so neither hides the other: the address read, and the reset.
    const onAddress = effectsOn(g, memoOf(g, S`props\.fileUrl`, "the table's address"));
    for (const [what, sets] of [["the table's address read", /\bsetReadUrl\(/], ["the table's reset", /\bsetSort\(\s*null\s*\)/]]) {
      const found = onAddress.filter((e) => sets.test(e));
      assert.equal(found.length, 1, `${what}: one effect, keyed on the address memo`);
      assert.match(found[0], DEFERRED, `${what}: deferred, the first address is not a change`);
      if (what === "the table's address read") assert.match(found[0], /\bif\s*\(\s*!\s*ownRevision\(\s*\)\s*\)\s*setReadUrl\(/, `${what}: never for the revision its own save made`);
    }
    const o = code(read("deliverables/office/OfficeView.tsx"));
    const compare = memoOf(o, S`props\.compareWith\?\.fileUrl\s*\?\?\s*null`, "Compare's address");
    const bytes = memoOf(o, S`state\(\)\?\.view\.bytes\s*\?\?\s*null`, "the bytes viewed");
    assert.match(o, new RegExp(S`createEffect\(\s*\(\)\s*=>\s*\[[^\]]*\b${compare}\(\)[^\]]*\b${bytes}\(\)[^\]]*\]\s*as const\s*,`), "the diff keyed on the memos");
    const p = code(read("deliverables/office/PresentationEditor.tsx"));
    effectOn(p, memoOf(p, S`props\.revision\?\.id\s*\?\?\s*null`, "the deck's revision id"), "the deck's reset");
    const v = code(read("deliverables/adapters/MediaAdapter.tsx"));
    effectOn(v, memoOf(v, S`props\.fileUrl`, "the media reader's host address"), "the media reader's newer address");
  });
});

// ------------------------------------------------------------------------------------------------- in Chrome

/** A PNG of `w` by `h`, a gradient with a disc, made here (no canvas in Node). */
function png(w, h) {
  const row = w * 4 + 1;
  const raw = Buffer.alloc(row * h);
  for (let y = 0; y < h; y++) {
    raw[y * row] = 0;
    for (let x = 0; x < w; x++) {
      const o = y * row + 1 + x * 4;
      const disc = (x - w / 2) ** 2 + (y - h / 2) ** 2 < (Math.min(w, h) / 3) ** 2;
      raw[o] = disc ? 229 : Math.round(15 + (x / w) * 200);
      raw[o + 1] = disc ? 72 : Math.round(42 + (y / h) * 120);
      raw[o + 2] = disc ? 77 : 74;
      raw[o + 3] = 255;
    }
  }
  const chunk = (type, data) => {
    const len = Buffer.alloc(4);
    len.writeUInt32BE(data.length);
    const td = Buffer.concat([Buffer.from(type, "latin1"), data]);
    const c = Buffer.alloc(4);
    c.writeUInt32BE(crc32(td) >>> 0);
    return Buffer.concat([len, td, c]);
  };
  const ihdr = Buffer.alloc(13);
  ihdr.writeUInt32BE(w, 0);
  ihdr.writeUInt32BE(h, 4);
  ihdr[8] = 8;
  ihdr[9] = 6;
  return Buffer.concat([Buffer.from([0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a]), chunk("IHDR", ihdr), chunk("IDAT", deflateSync(raw)), chunk("IEND", Buffer.alloc(0))]);
}

const PNG_A = png(1344, 756);
const PNG_B = png(640, 480);
const SVG = `<svg xmlns="http://www.w3.org/2000/svg" width="800" height="600" viewBox="0 0 800 600"><rect width="800" height="600" fill="#3a6ea5"/><circle cx="400" cy="300" r="200" fill="#d9a441"/></svg>`;
const CSV = ["region,channel,orders", ...Array.from({ length: 40 }, (_, i) => `${["North", "South", "East", "West"][i % 4]},${i % 3 ? "web" : "store"},${100 + i}`)].join("\n");
const STL = "solid t\nfacet normal 0 0 1\nouter loop\nvertex 0 0 0\nvertex 1 0 0\nvertex 0 1 0\nendloop\nendfacet\nendsolid t\n";

/** A headless Chrome on one page, spoken to over its debugging protocol. */
async function openChrome(url) {
  const chrome = process.env.CHROME;
  if (!chrome) throw new Error("CHROME is not set: the path to a headless Chrome");
  const profile = await mkdtemp(join(tmpdir(), "pill-chrome-"));
  const flags = ["--headless", "--remote-debugging-port=0", `--user-data-dir=${profile}`, "--no-first-run", "--window-size=1200,900", "--use-angle=swiftshader", "--enable-unsafe-swiftshader", ...(process.env.PILL_CHROME_SANDBOX === "1" ? [] : ["--no-sandbox"])];
  const proc = spawn(chrome, [...flags, "about:blank"], { stdio: ["ignore", "ignore", "pipe"] });
  const wsUrl = await new Promise((res, rej) => {
    let text = "";
    proc.stderr.on("data", (d) => {
      text += d;
      const m = text.match(/DevTools listening on (ws:\/\/\S+)/);
      if (m) res(m[1]);
    });
    proc.on("exit", (c) => rej(new Error(`the browser stopped (${c})`)));
  });
  const ws = new WebSocket(wsUrl);
  await new Promise((r) => (ws.onopen = r));
  let n = 0;
  const waiting = new Map();
  const said = [];
  ws.onmessage = (e) => {
    const m = JSON.parse(String(e.data));
    if (m.method === "Runtime.exceptionThrown") said.push(m.params.exceptionDetails?.exception?.description ?? m.params.exceptionDetails?.text ?? "exception");
    if (m.method === "Runtime.consoleAPICalled" && m.params.type === "error") said.push((m.params.args ?? []).map((a) => a.value ?? a.description ?? "").join(" "));
    const w = waiting.get(m.id);
    if (!w) return;
    waiting.delete(m.id);
    m.error ? w.reject(new Error(m.error.message)) : w.resolve(m.result);
  };
  const send = (method, params = {}, sessionId) =>
    new Promise((resolve, reject) => {
      const id = ++n;
      waiting.set(id, { resolve, reject });
      ws.send(JSON.stringify({ id, method, params, ...(sessionId ? { sessionId } : {}) }));
    });
  const { targetId } = await send("Target.createTarget", { url: "about:blank" });
  const { sessionId } = await send("Target.attachToTarget", { targetId, flatten: true });
  await send("Runtime.enable", {}, sessionId);
  await send("Page.enable", {}, sessionId);
  await send("Emulation.setDeviceMetricsOverride", { width: 1200, height: 900, deviceScaleFactor: 1, mobile: false }, sessionId);
  await send("Page.navigate", { url }, sessionId);
  const run = async (expression) => {
    const r = await send("Runtime.evaluate", { expression, awaitPromise: true, returnByValue: true }, sessionId);
    if (r.exceptionDetails) throw new Error(JSON.stringify(r.exceptionDetails).slice(0, 1500));
    return r.result.value;
  };
  const until = async (expression, ms = 15_000) => {
    const end = Date.now() + ms;
    for (;;) {
      const v = await run(expression).catch(() => null);
      if (v) return v;
      if (Date.now() > end) throw new Error(`not in time: ${expression}\nthe page said: ${said.join("\n") || "(nothing)"}`);
      await new Promise((r) => setTimeout(r, 50));
    }
  };
  const close = async () => {
    ws.close();
    proc.kill("SIGKILL");
    await new Promise((r) => setTimeout(r, 200));
    await rm(profile, { recursive: true, force: true, maxRetries: 10, retryDelay: 200 }).catch(() => {});
  };
  /** A real mouse's click in the middle of what `el` (an expression) names: moved there, pressed, let go. */
  const click = async (el) => {
    const at = await run(`(() => { const e = ${el}; e.scrollIntoView({ block: "nearest" }); const r = e.getBoundingClientRect(); return { x: r.left + r.width / 2, y: r.top + r.height / 2 }; })()`);
    await send("Input.dispatchMouseEvent", { type: "mouseMoved", ...at }, sessionId);
    await send("Input.dispatchMouseEvent", { type: "mousePressed", ...at, button: "left", buttons: 1, clickCount: 1 }, sessionId);
    await send("Input.dispatchMouseEvent", { type: "mouseReleased", ...at, button: "left", buttons: 0, clickCount: 1 }, sessionId);
  };
  return { run, until, close, said, click };
}

const ENTRY = `import { render } from "@solidjs/web";
import { createEffect, createSignal } from "solid-js";
import ${J(resolve(SRC, "design/unified.css"))};
import ${J(resolve(SRC, "deliverables/deliverables.css"))};
import ${J(resolve(SRC, "deliverables/adapters/adapters.css"))};
import { DeliverableSurface } from ${J(resolve(SRC, "deliverables/DeliverableSurface.tsx"))};
import { imageAdapter } from ${J(resolve(SRC, "deliverables/adapters/ImageAdapter.tsx"))};
import { dataGridAdapter } from ${J(resolve(SRC, "deliverables/adapters/DataGridAdapter.tsx"))};
import { model3dAdapter } from ${J(resolve(SRC, "deliverables/adapters/Model3dAdapter.tsx"))};

const ME = { kind: "member", member: "mem_1" };
const REV = ${J(REV)};
const clone = (v: any) => JSON.parse(JSON.stringify(v));

/** Every read the page's code starts (an SVG's bytes), by path: one dropped before it reaches the server counts too. */
const reads: Record<string, number> = {};
const pageFetch = window.fetch.bind(window);
window.fetch = (input: any, init?: any) => {
  const path = new URL(typeof input === "string" ? input : input.url ?? String(input), location.href).pathname;
  reads[path] = (reads[path] ?? 0) + 1;
  return pageFetch(input, init);
};
/** What reached each side's adapter: every run of an effect keyed, as adapters were, on the bare getter. */
const seen: any = { main: { urls: [], revs: [], mounts: 0 }, before: { urls: [], revs: [], mounts: 0 } };
function Probe(p: any) {
  const side = p.onCompareChanges ? "main" : "before";
  seen[side].mounts++;
  createEffect(() => p.fileUrl, (u: string) => void seen[side].urls.push(u));
  createEffect(() => p.revision, (r: any) => void seen[side].revs.push(r?.summary ?? null));
  return <div class="t-probe" data-side={side} style="height:100%" />;
}
/** What the hub mints for the host's re-mint: each call takes the next address queued, else none. */
const remints: any = { calls: 0, next: [] as (string | null)[], hold: false, held: [] as ((u: string | null) => void)[] };
const mintNext = async (): Promise<string | null> => {
  remints.calls++;
  // Held: the answer waits until the test gives it (\`held.shift()(url)\`), as a slow hub's would.
  if (remints.hold) return new Promise<string | null>((r) => remints.held.push(r));
  return remints.next.length ? remints.next.shift() : null;
};
/** Where the surface asked to move (Expanded), and how often its Download was pressed, since the last mount. */
const moves: string[] = [];
const downloads = { calls: 0 };
const probe = { id: "probe", kind: "data", canHandle: () => true, capabilities: () => ({ view: true, annotate: false, edit: false, search: false, outline: false, compare: true, selectors: [] }), Component: Probe };
const ADAPTERS: any = { probe, image: imageAdapter, grid: dataGridAdapter, model: model3dAdapter };

function mount(o: any) {
  const el = document.createElement("div");
  moves.length = downloads.calls = 0;
  el.innerHTML = '<div style="width:' + (o.width ?? 1000) + 'px;height:' + (o.height ?? 640) + 'px;display:flex"><div class="t-host' + (o.pin ? ' akp-file" data-placement="panel' : '') + '" style="flex:1;min-width:0;display:grid"></div></div>';
  document.body.append(el);
  const base = { id: "del_1", name: o.name, media_type: o.type, source: { kind: "artifact", attachment: "att_2" }, scope: "owner", revision_count: 2, head_revision: REV.id, archived: false, created_at: 0, updated_at: 0, created_by: { kind: "hub" }, rev: 41, created_rev: 0 };
  const [deliverable, setDeliverable] = createSignal<any>(base);
  const [revision, setRevision] = createSignal<any>(clone(REV));
  const [url, setUrl] = createSignal<string>(o.url);
  const [compare, setCompare] = createSignal<any>(o.compare ? { revision: { ...clone(REV), id: "rev_1", seq: 1, summary: "First cut" }, fileUrl: o.compare } : null);
  let gone = false;
  /**
   * The host's re-mint, as \`DeliverableView\`'s (\`remintShown\`): the fresh address is drawn first, over the one it was
   * minted for, then answered; a newer one drawn meanwhile is kept and answered instead. Once another revision is drawn,
   * or the view is gone, it draws nothing, yet still answers it (the real one answers none): the adapter drops it itself.
   */
  const remintFileUrl = async () => {
    const at = revision().id;
    const was = url();
    const fresh = await mintNext();
    if (!fresh || gone || revision().id !== at) return fresh;
    if (url() !== was) return url();
    setUrl(fresh);
    return fresh;
  };
  const dispose = render(
    () => (
      <DeliverableSurface
        deliverable={deliverable()}
        revision={revision()}
        placement={o.placement ?? "fullpage"}
        theme="dark"
        me={ME}
        notes={[]}
        sendCommand={async () => ({})}
        adapter={ADAPTERS[o.adapter]}
        fileUrl={url()}
        compare={compare()}
        remintFileUrl={o.remint ? remintFileUrl : undefined}
        onPlacementChange={(p: string) => void moves.push(p)}
        onDownload={o.downloads ? () => void downloads.calls++ : undefined}
      />
    ),
    el.querySelector(".t-host") as HTMLElement,
  );
  /** A read again as DeliverableView's every REREAD_MS: fresh objects; \`summary\` set changes the revision's words. */
  const reread = (summary?: string) => {
    setDeliverable(clone(deliverable()));
    setRevision(summary ? { ...clone(revision()), summary, rev: revision().rev + 1 } : clone(revision()));
    if (compare()) setCompare(clone(compare()));
  };
  /** Another revision drawn (another view): its id and seq. */
  const revise = (id: string) => setRevision({ ...clone(revision()), id, seq: revision().seq + 1 });
  return { el, reread, setUrl, revise, dispose: () => ((gone = true), dispose(), el.remove()) };
}

(window as any).__t = { mount, seen, remints, reads, moves, downloads };
(window as any).__ready = true;
`;

/**
 * Watches the mounted surface for the picture's (or any media's) wait standing again and its size readout going, from
 * now on, at every change of the page and every frame: `__watch.saw()` says what it saw.
 */
const HELPERS = `
  window.__sleep = (ms) => new Promise((r) => setTimeout(r, ms));
  window.__watch = (root) => {
    const seen = { wait: 0, readoutGone: 0, imgSwapped: 0 };
    const img0 = root.querySelector("img.dla-img");
    const look = () => {
      if (root.querySelector(".dla-media-wait, .dla-wait")) seen.wait++;
      if (img0 && !root.querySelector(".dla-readout.dla-tools-end")) seen.readoutGone++;
      if (img0 && root.querySelector("img.dla-img") !== img0) seen.imgSwapped++;
    };
    const mo = new MutationObserver(look);
    mo.observe(root, { subtree: true, childList: true, attributes: true });
    let on = true;
    const frame = () => { if (!on) return; look(); requestAnimationFrame(frame); };
    requestAnimationFrame(frame);
    return { saw: () => ({ ...seen }), stop: () => { on = false; mo.disconnect(); return { ...seen }; } };
  };
  /** Every notice seen in \`root\` from now on, by its title (\`#38144\` M1: a re-mint is quiet, never a notice first). */
  window.__notices = (root) => {
    const seen = new Set();
    const look = () => root.querySelectorAll(".dla-notice-t, .dlv-fallback-why").forEach((t) => seen.add(t.textContent));
    const mo = new MutationObserver(look);
    mo.observe(root, { subtree: true, childList: true, characterData: true });
    look();
    return { stop: () => (mo.disconnect(), [...seen]) };
  };
  window.__notice = (root) => {
    const n = root.querySelector(".dla-notice, .dlv-fallback");
    const words = (sel) => n.querySelector(sel)?.textContent ?? "";
    return n ? { title: words(".dla-notice-t, .dlv-fallback-why"), detail: words(".dla-notice-d, .dlv-fallback-next"), action: [...n.querySelectorAll("button")].map((b) => b.textContent.trim()).join(", ") || null } : null;
  };
  window.__img = (root) => {
    const i = root.querySelector("img.dla-img");
    return {
      wait: !!root.querySelector(".dla-media-wait"),
      natural: i ? i.naturalWidth + "x" + i.naturalHeight : null,
      readout: root.querySelector(".dla-readout.dla-tools-end")?.textContent ?? null,
      zoom: root.querySelector(".dla-zoom")?.textContent?.trim() ?? null,
      src: i?.getAttribute("src")?.slice(0, 40) ?? null,
    };
  };
  true;
`;

/** The entry built by Vite inside the app (its imports resolved there), served with its files; every file read counted. */
async function harness() {
  const { build } = await import("vite");
  const solid = (await import("@solidjs/vite-plugin")).default;
  const srcDir = mkdtempSync(join(here, ".dlreread-src-"));
  const outDir = mkdtempSync(join(tmpdir(), "pill-dlreread-out-"));
  const hits = new Map();
  /**
   * Reads of a path still to refuse, and how: an HTTP status (404, a ticket the hub no longer has), `"drop"` (the
   * connection closed with no answer) or `"cut"` (closed partway through the file). Never cached.
   */
  const failing = new Map();
  let server;
  let page;
  const close = async () => {
    await page?.close();
    await new Promise((r) => (server ? server.close(() => r()) : r()));
    for (const dir of [srcDir, outDir]) if (existsSync(dir)) rmSync(dir, { recursive: true, force: true });
  };
  const FILES = {
    "/f/a.png": ["image/png", PNG_A, "max-age=3600"],
    "/f/b.png": ["image/png", PNG_B, "max-age=3600"],
    "/f/c.png": ["image/png", PNG_B, "no-store"],
    "/f/art.svg": ["image/svg+xml", SVG, "no-store"],
    "/f/art-2.svg": ["image/svg+xml", SVG, "no-store"],
    "/f/orders.csv": ["text/csv", CSV, "no-store"],
    "/f/orders-2.csv": ["text/csv", CSV, "no-store"],
    "/f/tri.stl": ["model/stl", STL, "no-store"],
  };
  try {
    writeFileSync(join(srcDir, "entry.tsx"), ENTRY);
    writeFileSync(join(srcDir, "index.html"), '<!doctype html><html><head><meta charset="utf-8"></head><body><script type="module" src="./entry.tsx"></script></body></html>\n');
    await build({
      configFile: false,
      root: srcDir,
      logLevel: "warn",
      plugins: [solid()],
      define: { __PILL_APP_VERSION__: JSON.stringify("") },
      resolve: { alias: SYNC_ALIAS },
      build: { outDir, emptyOutDir: true, target: "es2022", sourcemap: false, minify: false },
    });
    const TYPES = { ".html": "text/html", ".js": "text/javascript", ".css": "text/css", ".wasm": "application/wasm" };
    server = createServer((req, res) => {
      const path = decodeURIComponent((req.url ?? "/").split("?")[0]);
      const f = FILES[path];
      const fail = failing.get(path);
      if (f && fail?.n > 0) {
        fail.n--;
        hits.set(path, (hits.get(path) ?? 0) + 1);
        if (fail.how === "drop") return void res.destroy();
        if (fail.how === "cut") {
          res.writeHead(200, { "content-type": f[0], "cache-control": "no-store", "content-length": Buffer.byteLength(f[1]) });
          return void res.write(f[1].slice(0, 40), () => res.destroy());
        }
        return void res.writeHead(fail.how, { "cache-control": "no-store" }).end();
      }
      if (f) {
        hits.set(path, (hits.get(path) ?? 0) + 1);
        return void res.writeHead(200, { "content-type": f[0], "cache-control": f[2] }).end(f[1]);
      }
      const file = join(outDir, path === "/" ? "index.html" : path.replace(/^\/+/, ""));
      if (!file.startsWith(outDir) || !existsSync(file)) return void res.writeHead(404, { "cache-control": "no-store" }).end();
      res.writeHead(200, { "content-type": TYPES[extname(file)] ?? "application/octet-stream" }).end(readFileSync(file));
    });
    await new Promise((r) => server.listen(0, "127.0.0.1", r));
    page = await openChrome(`http://127.0.0.1:${server.address().port}/`);
    await page.until("window.__ready === true", 30_000);
    await page.run(HELPERS);
  } catch (e) {
    await close();
    throw e;
  }
  return { page, close, hits: (p) => hits.get(p) ?? 0, failNext: (p, n, how = 404) => void failing.set(p, { n, how }) };
}

/** Pushes `n` reads again through the mounted surface, a beat apart (each flushed and drawn before the next). */
const rereads = (page, n, summary) => page.run(`(async () => { for (let i = 0; i < ${n}; i++) { __m.reread(${summary ? J(summary) : ""}${summary ? " + i" : ""}); await __sleep(120); } await __sleep(400); return true; })()`);

describe("#38144: a read again in the Surface, in Chrome", () => {
  let h;
  let page;
  before(async () => {
    h = await harness();
    page = h.page;
  });
  after(async () => {
    await h?.close();
  });
  const unmount = () => page.run("(window.__m?.dispose(), window.__m = null, true)");

  test("Layer 1: an unchanged revision read again reaches neither side's adapter; a changed one updates the revision alone; a new address reaches it", async () => {
    await page.run(`(window.__m = __t.mount({ adapter: "probe", name: "plan.bin", type: "application/octet-stream", url: "/f/main", compare: "/f/before", placement: "compare" }), true)`);
    await page.until(`!!document.querySelector('.t-probe[data-side=main]') && !!document.querySelector('.t-probe[data-side=before]')`);
    await page.run("__sleep(200)");
    const at0 = await page.run("JSON.parse(JSON.stringify(__t.seen))");
    assert.deepEqual(at0.main.urls, ["/f/main"]);
    assert.deepEqual(at0.before.urls, ["/f/before"]);
    await rereads(page, 4);
    const same = await page.run("JSON.parse(JSON.stringify(__t.seen))");
    assert.deepEqual(same.main.urls, ["/f/main"], "the main side's address effect never ran again");
    assert.deepEqual(same.before.urls, ["/f/before"], "Compare's other side's never either");
    assert.deepEqual(same.main.revs, at0.main.revs, "an equal revision is not handed on");
    assert.equal(same.main.mounts, 1, "never mounted again");
    assert.equal(same.before.mounts, 1);
    // A revision whose words changed (its address the same): the revision reaches the adapter, the address does not.
    await rereads(page, 2, "Key art, warmer");
    const changed = await page.run("JSON.parse(JSON.stringify(__t.seen))");
    assert.deepEqual(changed.main.urls, ["/f/main"], "the address effect still never ran again");
    assert.deepEqual(changed.main.revs.slice(-2), ["Key art, warmer0", "Key art, warmer1"], "the changed revision lands");
    assert.equal(changed.main.mounts, 1);
    // A new address (a re-mint) does reach it, once.
    await page.run(`(__m.setUrl("/f/main-2"), __sleep(200))`);
    assert.deepEqual(await page.run("__t.seen.main.urls"), ["/f/main", "/f/main-2"]);
    await unmount();
  });

  for (const placement of ["panel", "fullpage", "mobile", "compare"]) {
    test(`the PNG (${placement}): loaded, fitted, read again unchanged and changed: its wait never stands again, its size and zoom stay`, async () => {
      await page.run(`(window.__m = __t.mount({ adapter: "image", name: "Launch key art.png", type: "image/png", url: "/f/a.png", placement: ${J(placement)}${placement === "compare" ? `, compare: "/f/b.png"` : ""}${placement === "mobile" ? ", width: 390, height: 700" : placement === "panel" ? ", width: 420, height: 700" : ""} }), true)`);
      const root = `__m.el.querySelector('.dlv-side[data-side=main]') ?? __m.el`;
      await page.until(`(() => { const s = __img(${root}); return !s.wait && s.readout === "1344 × 756" && s.zoom !== "100%"; })()`);
      if (placement === "compare") await page.until(`!__m.el.querySelector('.dla-media-wait') && __m.el.querySelectorAll('img.dla-img').length === 2 && [...__m.el.querySelectorAll('img.dla-img')].every((i) => i.naturalWidth > 0)`);
      const before = await page.run(`__img(${root})`);
      await page.run(`(window.__w = __watch(__m.el), true)`);
      await rereads(page, 4);
      await rereads(page, 2, "Key art, warmer");
      const saw = await page.run("__w.stop()");
      const now = await page.run(`__img(${root})`);
      assert.deepEqual(saw, { wait: 0, readoutGone: 0, imgSwapped: 0 }, `${placement}: nothing went back to waiting (${J(now)})`);
      assert.deepEqual(now, before, `${placement}: the same size, zoom and address`);
      assert.ok((await page.run(`__m.el.querySelector('img.dla-img').naturalWidth`)) > 0);
      await unmount();
    });
  }

  test("the SVG: read and decoded once, never back to its wait as its record is read again", async () => {
    await page.run(`(window.__m = __t.mount({ adapter: "image", name: "art.svg", type: "image/svg+xml", url: "/f/art.svg" }), true)`);
    await page.until(`(() => { const s = __img(__m.el); return !s.wait && s.readout === "800 × 600" && (s.src ?? "").startsWith("data:image/svg+xml"); })()`);
    const reads = h.hits("/f/art.svg");
    const before = await page.run("__img(__m.el)");
    await page.run(`(window.__w = __watch(__m.el), true)`);
    await rereads(page, 4);
    await rereads(page, 2, "Bluer");
    assert.deepEqual(await page.run("__w.stop()"), { wait: 0, readoutGone: 0, imgSwapped: 0 });
    assert.deepEqual(await page.run("__img(__m.el)"), before);
    assert.equal(h.hits("/f/art.svg"), reads, "never read again");
    await unmount();
  });

  test("a new address: the size goes and comes back with it; one already loaded (cached) never sticks in its wait", async () => {
    await page.run(`(window.__m = __t.mount({ adapter: "image", name: "Launch key art.png", type: "image/png", url: "/f/a.png" }), true)`);
    await page.until(`(() => { const s = __img(__m.el); return !s.wait && s.readout === "1344 × 756"; })()`);
    await page.run(`(__m.setUrl("/f/b.png"), true)`);
    await page.until(`(() => { const s = __img(__m.el); return !s.wait && s.readout === "640 × 480"; })()`, 5_000);
    // Back to the first, already in the browser's cache: its size lands, from `load` or settled at once.
    await page.run(`(__m.setUrl("/f/a.png"), true)`);
    await page.until(`(() => { const s = __img(__m.el); return !s.wait && s.readout === "1344 × 756"; })()`, 3_000);
    // The same address set as a new string (a re-mint giving the same ticket): nothing resets, nothing waits.
    await page.run(`(window.__w = __watch(__m.el), __m.setUrl(["/f/", "a.png"].join("")), true)`);
    await page.run("__sleep(400)");
    assert.deepEqual(await page.run("__w.stop()"), { wait: 0, readoutGone: 0, imgSwapped: 0 });
    await unmount();
  });

  test("the table: its filter, sort, chosen cell and place stay as its record is read again; read once; a new address resets them", async () => {
    await page.run(`(window.__m = __t.mount({ adapter: "grid", name: "orders.csv", type: "text/csv", url: "/f/orders.csv" }), true)`);
    await page.until(`!!__m.el.querySelector('.dla-filter input[type=search]') && !!__m.el.querySelector('.dla-grid-row')`);
    const reads = h.hits("/f/orders.csv");
    await page.run(`(() => { const i = __m.el.querySelector('input[type=search]'); i.value = "North"; i.dispatchEvent(new InputEvent("input", { bubbles: true })); return true; })()`);
    await page.run("__sleep(600)");
    const facts = () => page.run(`__m.el.querySelector('.dla-facts')?.textContent ?? ""`);
    const filtered = await facts();
    assert.match(filtered, /10/, `filtered to North's ten rows: ${filtered}`);
    // Sorted by `orders`, highest first (two presses), and a cell chosen as the anchor (M4): the third row's orders.
    const ordersHead = `[...__m.el.querySelectorAll('button.dla-grid-h')].find((b) => b.querySelector('.dla-grid-hn')?.textContent === "orders")`;
    await page.run(`(${ordersHead}.click(), true)`);
    await page.until(`${ordersHead}.getAttribute("aria-sort") === "ascending"`, 3_000);
    await page.run(`(${ordersHead}.click(), true)`);
    await page.until(`${ordersHead}.getAttribute("aria-sort") === "descending"`, 3_000);
    const col = await page.run(`${ordersHead}.getAttribute("aria-colindex")`);
    await page.run(`(__m.el.querySelectorAll('.dla-grid-row')[2].querySelector('.dla-grid-c[aria-colindex="${col}"]').click(), true)`);
    /** The rows in view (file row, then the orders cell), the sort, and the cells chosen (row, column, text). */
    const grid = () =>
      page.run(`(() => ({
        rows: [...__m.el.querySelectorAll('.dla-grid-row')].map((r) => r.querySelector('.dla-grid-num').textContent + ":" + r.querySelector('.dla-grid-c[aria-colindex="${col}"]')?.textContent),
        sort: [...__m.el.querySelectorAll('button.dla-grid-h')].map((b) => b.getAttribute("aria-sort")).join(","),
        chosen: [...__m.el.querySelectorAll('.dla-grid-c[data-sel]')].map((c) => c.closest('.dla-grid-row').querySelector('.dla-grid-num').textContent + "/" + c.getAttribute("aria-colindex") + "=" + c.textContent),
      }))()`);
    const set = await grid();
    assert.equal(set.chosen.length, 1, `one cell chosen: ${J(set)}`);
    const orders = set.rows.map((r) => Number(r.split(":")[1]));
    assert.deepEqual(orders, [...orders].sort((a, b) => b - a), `sorted highest first: ${J(set.rows)}`);
    assert.equal(set.chosen[0], `${set.rows[2].split(":")[0]}/${col}=${orders[2]}`, "the third row's orders cell is the one chosen");
    await rereads(page, 4);
    await rereads(page, 2, "More orders");
    assert.equal(await page.run(`__m.el.querySelector('input[type=search]').value`), "North", "the filter typed stays");
    assert.equal(await facts(), filtered, "still filtered");
    assert.deepEqual(await grid(), set, "the same sort, the same rows in the same order, the same cell chosen");
    assert.equal(h.hits("/f/orders.csv"), reads, "never read again");
    await page.run(`(__m.setUrl("/f/orders-2.csv"), true)`);
    await page.until(`__m.el.querySelector('input[type=search]')?.value === ""`, 5_000);
    await page.until(`(() => { const g = [...__m.el.querySelectorAll('button.dla-grid-h')]; return g.length > 0 && g.every((b) => b.getAttribute("aria-sort") === "none") && !__m.el.querySelector('.dla-grid-c[data-sel]'); })()`, 5_000);
    // The reset is drawn before the new address is read: wait for that read to land and be drawn, then a beat for a second.
    for (const end = Date.now() + 5_000; h.hits("/f/orders-2.csv") < 1 && Date.now() < end; ) await new Promise((r) => setTimeout(r, 50));
    await page.until(`!__m.el.querySelector('.dla-wait') && !!__m.el.querySelector('.dla-grid-row')`, 5_000);
    await page.run("__sleep(400)");
    assert.equal(h.hits("/f/orders-2.csv"), 1, "the new address read, once");
    await unmount();
  });

  // `#38144` M1: a picture's address that fails (a dropped connection, a ticket the hub no longer has) recovers in place.
  const remints = () => page.run("__t.remints.calls");
  const queueRemints = (urls) => page.run(`(__t.remints.calls = 0, __t.remints.next = ${J(urls)}, __t.remints.hold = false, __t.remints.held = [], true)`);
  /** The next mints wait until the test answers them (`__t.remints.held.shift()(url)`). */
  const holdRemints = () => page.run(`(__t.remints.calls = 0, __t.remints.next = [], __t.remints.held = [], __t.remints.hold = true, true)`);
  /** The reads of a path the page has started, whether or not they reached the server. */
  const readsStarted = (path) => page.run(`__t.reads[${J(path)}] ?? 0`);
  /** Until the server has been asked for a path `n` times (10 s at most). */
  const untilHits = async (path, n) => {
    for (let i = 0; i < 200 && h.hits(path) < n; i++) await new Promise((res) => setTimeout(res, 50));
    assert.equal(h.hits(path), n, `${path} read`);
  };
  const DIDNT = { title: "This picture didn’t load", detail: "The connection may have dropped", action: "Try again, Download" };
  /** Try again on the picture's card: the filled one, first. */
  const TRY_AGAIN = ".dlv-fallback .dlv-btn.is-primary";

  test("a picture whose address failed: minted again quietly under its wait, drawn from the fresh address, never a notice", async () => {
    await queueRemints(["/f/a.png"]);
    await page.run(`(window.__m = __t.mount({ adapter: "image", name: "Launch key art.png", type: "image/png", url: "/f/gone.png", remint: true }), window.__n = __notices(__m.el), true)`);
    await page.until(`(() => { const s = __img(__m.el); return !s.wait && s.readout === "1344 × 756" && s.src === "/f/a.png"; })()`);
    assert.deepEqual(await page.run("__n.stop()"), [], "no notice ever stood, not even for a moment");
    assert.equal(await remints(), 1, "one fresh address asked for");
    // The host drew the same fresh address as its own before it answered (`remintShown`); set again, nothing resets.
    await page.run(`(window.__w = __watch(__m.el), __m.setUrl("/f/a.png"), true)`);
    await page.run("__sleep(300)");
    assert.deepEqual(await page.run("__w.stop()"), { wait: 0, readoutGone: 0, imgSwapped: 0 });
    // A read again changes nothing either.
    await rereads(page, 2);
    assert.equal((await page.run("__img(__m.el)")).readout, "1344 × 756");
    await unmount();
  });

  test("a fresh address that fails too: no loop, the notice says it didn't load, and Try again mints afresh and draws", async () => {
    await queueRemints(["/f/gone-2.png"]);
    await page.run(`(window.__m = __t.mount({ adapter: "image", name: "Launch key art.png", type: "image/png", url: "/f/gone.png", remint: true }), true)`);
    await page.until(`!!__notice(__m.el)`);
    assert.deepEqual(await page.run("__notice(__m.el)"), DIDNT);
    await page.run("__sleep(400)");
    assert.equal(await remints(), 1, "the guard stops at one: a fresh address that never loaded is not minted again and again");
    assert.equal(await page.run(`!!__m.el.querySelector('.dla-media-wait')`), false, "no wait left under the notice");
    await queueRemints(["/f/b.png"]);
    await page.run(`(__m.el.querySelector('${TRY_AGAIN}').click(), true)`);
    await page.until(`(() => { const s = __img(__m.el); return !s.wait && s.readout === "640 × 480"; })()`);
    assert.equal(await remints(), 1, "Try again asked for one fresh address");
    assert.equal(await page.run("__notice(__m.el)"), null);
    await unmount();
  });

  test("no fresh address to give: the notice, then Try again reads the same address again, and it draws", async () => {
    h.failNext("/f/c.png", 1);
    const reads = h.hits("/f/c.png");
    await page.run(`(window.__m = __t.mount({ adapter: "image", name: "Board.png", type: "image/png", url: "/f/c.png" }), true)`);
    await page.until(`!!__notice(__m.el)`);
    assert.deepEqual(await page.run("__notice(__m.el)"), DIDNT);
    assert.equal(h.hits("/f/c.png"), reads + 1, "read once, refused");
    await page.run(`(__m.el.querySelector('${TRY_AGAIN}').click(), true)`);
    await page.until(`(() => { const s = __img(__m.el); return !s.wait && s.readout === "640 × 480" && s.src === "/f/c.png"; })()`);
    assert.equal(h.hits("/f/c.png"), reads + 2, "read again once");
    await unmount();
  });

  // Review 1 (#64785) P1: the view captures a mouse's press to pan, so a click on the card in it went to the view, and
  // neither button did anything. Only a real mouse shows it: a scripted `.click()` is never captured.
  // Each its own address (the server reads the path alone): one drawn before is drawn again from the page's own cache.
  for (const [where, o] of [
    ["in an ask's pin", { placement: "panel", pin: true, width: 720, height: 480, url: "/f/c.png?pin" }],
    ["Expanded", { placement: "fullpage", url: "/f/c.png?expanded" }],
  ]) {
    test(`a real mouse presses Download and Try again on the card of a picture that didn't load, ${where}`, async () => {
      h.failNext("/f/c.png", 1);
      const reads = h.hits("/f/c.png");
      await page.run(`(window.__m = __t.mount(${J({ adapter: "image", name: "Board.png", type: "image/png", downloads: true, ...o })}), true)`);
      await page.until(`!!__notice(__m.el)`);
      const button = (word) => `[...__m.el.querySelectorAll(".dlv-fallback button")].find((b) => b.textContent.trim() === ${J(word)})`;
      await page.click(button("Download"));
      await page.run("__sleep(150)");
      assert.equal(await page.run("__t.downloads.calls"), 1, "Download saves the file, once");
      assert.deepEqual(await page.run("__notice(__m.el)"), DIDNT, "the card still stands");
      assert.equal(h.hits("/f/c.png"), reads + 1, "nothing read by Download's press");
      await page.click(button("Try again"));
      await page.until(`(() => { const s = __img(__m.el); return !s.wait && s.readout === "640 × 480"; })()`);
      assert.equal(h.hits("/f/c.png"), reads + 2, "Try again read it again, once");
      assert.deepEqual(await page.run("__t.moves"), [], "neither press opened it Expanded");
      if (o.pin) {
        // The picture's own click, after the card's: the view takes presses as before.
        await page.click(`__m.el.querySelector(".dla-viewport")`);
        await page.until(`__t.moves.length > 0`, 3_000);
        assert.deepEqual(await page.run("__t.moves"), ["fullpage"], "a click on the picture still opens it");
        // The file is carried there as a view transition (`shell/morph.ts`): until it is over, the next test's press on
        // its card lands on the page, not the button.
        await page.until(`!document.documentElement.hasAttribute("data-morph")`, 5_000);
      }
      await unmount();
    });
  }

  test("a ticket's TIFF this browser can't draw: can't be shown at once, never minted again (P2-1)", async () => {
    await queueRemints(["/f/a.png"]);
    await page.run(`(window.__m = __t.mount({ adapter: "image", name: "Scan.tiff", type: "image/tiff", url: "/f/scan.tiff", remint: true }), true)`);
    await page.until(`!!__notice(__m.el)`);
    assert.deepEqual(await page.run("__notice(__m.el)"), { title: "This picture can’t be shown", detail: "The file isn’t a picture this browser can draw", action: null });
    await page.run("__sleep(300)");
    assert.equal(await remints(), 0, "no fresh address asked for a format, not an address, that failed");
    await unmount();
  });

  test("a fresh address that comes after the view changed, or after the picture left, is dropped (Minor 7)", async () => {
    await holdRemints();
    await page.run(`(window.__m = __t.mount({ adapter: "image", name: "Launch key art.png", type: "image/png", url: "/f/gone.png", remint: true }), true)`);
    await page.until(`__t.remints.held.length === 1`);
    assert.equal(await page.run(`!!__m.el.querySelector('.dla-media-wait')`), true, "the wait stands while the fresh address is asked");
    // Another revision, at its own address, before the answer comes: it is drawn, and the late answer is not.
    await page.run(`(__m.revise("rev_3"), __m.setUrl("/f/b.png"), true)`);
    await page.until(`(() => { const s = __img(__m.el); return !s.wait && s.readout === "640 × 480" && s.src === "/f/b.png"; })()`);
    await page.run(`(__t.remints.held.shift()("/f/a.png"), __sleep(400))`);
    const now = await page.run("__img(__m.el)");
    assert.equal(now.src, "/f/b.png", "the stale answer is never drawn over the new view");
    assert.equal(now.readout, "640 × 480");
    assert.equal(await page.run("__notice(__m.el)"), null);
    await unmount();
    // Gone before the answer: nothing drawn, nothing said.
    await page.run(`(window.__m = __t.mount({ adapter: "image", name: "Launch key art.png", type: "image/png", url: "/f/gone.png", remint: true }), true)`);
    await page.until(`__t.remints.held.length === 1`);
    const said = page.said.length;
    await unmount();
    await page.run(`(__t.remints.held.shift()("/f/a.png"), __sleep(300))`);
    assert.deepEqual(page.said.slice(said), [], "a late answer to a picture that left says nothing");
    await queueRemints([]);
  });

  // `#38144` Minor 6: an SVG's bytes are read by the app, so a ticket that ran out (the hub's 404) is minted again too.
  test("an SVG whose ticket ran out: minted again quietly under its wait, read from the fresh address, never a notice", async () => {
    h.failNext("/f/art.svg", 1);
    await queueRemints(["/f/art-2.svg"]);
    const fresh = h.hits("/f/art-2.svg");
    const started = await readsStarted("/f/art-2.svg");
    await page.run(`(window.__m = __t.mount({ adapter: "image", name: "art.svg", type: "image/svg+xml", url: "/f/art.svg", remint: true }), window.__n = __notices(__m.el), true)`);
    await page.until(`(() => { const s = __img(__m.el); return !s.wait && s.readout === "800 × 600" && (s.src ?? "").startsWith("data:image/svg+xml"); })()`);
    assert.deepEqual(await page.run("__n.stop()"), [], "no notice ever stood, not even \"can’t be shown\" for a moment");
    assert.equal(await remints(), 1, "one fresh address asked for");
    await page.run("__sleep(200)");
    assert.equal(h.hits("/f/art-2.svg"), fresh + 1, "read once from the fresh address");
    assert.equal((await readsStarted("/f/art-2.svg")) - started, 1, "one read started: none dropped for a second");
    await unmount();
  });

  // The host may draw the fresh address well before its answer is heard; another mint may even have drawn it.
  test("an SVG whose fresh address is drawn while the mint is still out: that read is kept, never a second one", async () => {
    h.failNext("/f/art.svg", 1);
    await holdRemints();
    const started = await readsStarted("/f/art-2.svg");
    await page.run(`(window.__m = __t.mount({ adapter: "image", name: "art.svg", type: "image/svg+xml", url: "/f/art.svg", remint: true }), window.__n = __notices(__m.el), true)`);
    await page.until(`__t.remints.held.length === 1`);
    const hits = h.hits("/f/art-2.svg");
    await page.run(`(__m.setUrl("/f/art-2.svg"), true)`);
    await untilHits("/f/art-2.svg", hits + 1);
    await page.run(`__sleep(200)`);
    await page.run(`(__t.remints.held.shift()("/f/art-2.svg"), true)`);
    await page.until(`(() => { const s = __img(__m.el); return !s.wait && s.readout === "800 × 600"; })()`);
    await page.run("__sleep(200)");
    assert.equal((await readsStarted("/f/art-2.svg")) - started, 1, "one read of the fresh address");
    assert.equal(await remints(), 1);
    assert.deepEqual(await page.run("__n.stop()"), []);
    await unmount();
    await queueRemints([]);
  });

  test("an SVG whose fresh address, drawn while the mint is still out, is lost too: read again once the answer comes, never a wait for good", async () => {
    h.failNext("/f/art.svg", 1);
    h.failNext("/f/art-2.svg", 1);
    await holdRemints();
    await page.run(`(window.__m = __t.mount({ adapter: "image", name: "art.svg", type: "image/svg+xml", url: "/f/art.svg", remint: true }), true)`);
    await page.until(`__t.remints.held.length === 1`);
    const hits = h.hits("/f/art-2.svg");
    await page.run(`(__m.setUrl("/f/art-2.svg"), true)`);
    await untilHits("/f/art-2.svg", hits + 1);
    await page.run("__sleep(200)");
    assert.equal(await page.run(`!!__m.el.querySelector('.dla-media-wait')`), true, "the wait stands while the mint is out");
    await page.run(`(__t.remints.held.shift()("/f/art-2.svg"), true)`);
    await page.until(`(() => { const s = __img(__m.el); return !s.wait && s.readout === "800 × 600"; })()`);
    assert.equal(h.hits("/f/art-2.svg"), hits + 2, "lost once, read again once");
    assert.equal(await page.run("__notice(__m.el)"), null);
    await unmount();
    await queueRemints([]);
  });

  // A read with no status to say why: closed before any answer, or partway through the file. As many as come are
  // dropped (Chrome itself asks again once for a kept connection that closed unanswered), so no count of hits here.
  for (const how of ["drop", "cut"]) {
    test(`an SVG whose read broke off (${how}): minted again quietly; the fresh one broken off too, the notice, and Try again draws`, async () => {
      h.failNext("/f/art.svg", Infinity, how);
      await queueRemints(["/f/art-2.svg"]);
      await page.run(`(window.__m = __t.mount({ adapter: "image", name: "art.svg", type: "image/svg+xml", url: "/f/art.svg", remint: true }), window.__n = __notices(__m.el), true)`);
      await page.until(`(() => { const s = __img(__m.el); return !s.wait && s.readout === "800 × 600"; })()`);
      assert.deepEqual(await page.run("__n.stop()"), [], "no notice ever stood");
      assert.equal(await remints(), 1, "one fresh address asked for");
      await unmount();

      h.failNext("/f/art-2.svg", Infinity, how);
      await queueRemints(["/f/art-2.svg"]);
      await page.run(`(window.__m = __t.mount({ adapter: "image", name: "art.svg", type: "image/svg+xml", url: "/f/art.svg", remint: true }), true)`);
      await page.until(`!!__notice(__m.el)`);
      assert.deepEqual(await page.run("__notice(__m.el)"), DIDNT);
      await page.run("__sleep(300)");
      assert.equal(await remints(), 1, "the guard stops at one");
      h.failNext("/f/art.svg", 0);
      h.failNext("/f/art-2.svg", 0);
      await queueRemints(["/f/art-2.svg"]);
      await page.run(`(__m.el.querySelector('${TRY_AGAIN}').click(), true)`);
      await page.until(`(() => { const s = __img(__m.el); return !s.wait && s.readout === "800 × 600"; })()`);
      assert.equal(await remints(), 1, "Try again asked for one fresh address");
      assert.equal(await page.run("__notice(__m.el)"), null);
      await unmount();
    });
  }

  test("an SVG refused with 410 (gone) is minted again as a 404 is; with 401, 403, 429, 500 or 503 it can't be shown, never minted again", async () => {
    h.failNext("/f/art.svg", 1, 410);
    await queueRemints(["/f/art-2.svg"]);
    await page.run(`(window.__m = __t.mount({ adapter: "image", name: "art.svg", type: "image/svg+xml", url: "/f/art.svg", remint: true }), true)`);
    await page.until(`(() => { const s = __img(__m.el); return !s.wait && s.readout === "800 × 600"; })()`);
    assert.equal(await remints(), 1, "410: one fresh address asked for");
    await unmount();
    for (const status of [401, 403, 429, 500, 503]) {
      h.failNext("/f/art.svg", 1, status);
      await queueRemints(["/f/art-2.svg"]);
      const hits = h.hits("/f/art.svg");
      await page.run(`(window.__m = __t.mount({ adapter: "image", name: "art.svg", type: "image/svg+xml", url: "/f/art.svg", remint: true }), true)`);
      await page.until(`!!__notice(__m.el)`);
      assert.deepEqual(await page.run("__notice(__m.el)"), { title: "This picture can’t be shown", detail: "This file couldn’t be read", action: null }, String(status));
      await page.run("__sleep(200)");
      assert.equal(await remints(), 0, `${status}: no fresh address asked for`);
      assert.equal(h.hits("/f/art.svg"), hits + 1, `${status}: read once`);
      await unmount();
    }
  });

  test("an SVG whose re-mint gives the same address back: read again from it, and drawn", async () => {
    h.failNext("/f/art.svg", 1);
    await queueRemints(["/f/art.svg"]);
    const reads = h.hits("/f/art.svg");
    await page.run(`(window.__m = __t.mount({ adapter: "image", name: "art.svg", type: "image/svg+xml", url: "/f/art.svg", remint: true }), true)`);
    await page.until(`(() => { const s = __img(__m.el); return !s.wait && s.readout === "800 × 600"; })()`);
    assert.equal(h.hits("/f/art.svg"), reads + 2, "refused once, read again once");
    assert.equal(await page.run("__notice(__m.el)"), null);
    await unmount();
  });

  test("an SVG whose fresh address fails too: no loop, the notice says it didn't load, and Try again mints afresh and draws", async () => {
    h.failNext("/f/art.svg", 1);
    h.failNext("/f/art-2.svg", 1);
    await queueRemints(["/f/art-2.svg"]);
    await page.run(`(window.__m = __t.mount({ adapter: "image", name: "art.svg", type: "image/svg+xml", url: "/f/art.svg", remint: true }), true)`);
    await page.until(`!!__notice(__m.el)`);
    assert.deepEqual(await page.run("__notice(__m.el)"), DIDNT, "never \"This file couldn’t be read\" with nothing to press");
    await page.run("__sleep(400)");
    assert.equal(await remints(), 1, "the guard stops at one");
    assert.equal(await page.run(`!!__m.el.querySelector('.dla-media-wait')`), false, "no wait left under the notice");
    await queueRemints(["/f/art-2.svg"]);
    await page.run(`(__m.el.querySelector('${TRY_AGAIN}').click(), true)`);
    await page.until(`(() => { const s = __img(__m.el); return !s.wait && s.readout === "800 × 600"; })()`);
    assert.equal(await remints(), 1, "Try again asked for one fresh address");
    assert.equal(await page.run("__notice(__m.el)"), null);
    await unmount();
  });

  test("an SVG with no fresh address to give: the notice, then Try again reads the same address again, and it draws", async () => {
    h.failNext("/f/art.svg", 1);
    const reads = h.hits("/f/art.svg");
    await page.run(`(window.__m = __t.mount({ adapter: "image", name: "art.svg", type: "image/svg+xml", url: "/f/art.svg" }), true)`);
    await page.until(`!!__notice(__m.el)`);
    assert.deepEqual(await page.run("__notice(__m.el)"), DIDNT);
    assert.equal(h.hits("/f/art.svg"), reads + 1, "read once, refused");
    await page.run(`(__m.el.querySelector('${TRY_AGAIN}').click(), true)`);
    await page.until(`(() => { const s = __img(__m.el); return !s.wait && s.readout === "800 × 600"; })()`);
    assert.equal(h.hits("/f/art.svg"), reads + 2, "read again once");
    await unmount();
  });

  test("an SVG that didn't load in a thread's card: the notice, with no Try again its inert crop could never press", async () => {
    h.failNext("/f/art.svg", 1);
    await page.run(`(window.__m = __t.mount({ adapter: "image", name: "art.svg", type: "image/svg+xml", url: "/f/art.svg", placement: "inline", width: 420, height: 240 }), true)`);
    await page.until(`!!__notice(__m.el)`);
    assert.deepEqual(await page.run("__notice(__m.el)"), { ...DIDNT, action: null });
    await unmount();
  });

  test("an SVG refused for another reason, or one that isn't a drawing: can't be shown, never minted again", async () => {
    await queueRemints(["/f/art.svg"]);
    await page.run(`(window.__m = __t.mount({ adapter: "image", name: "notes.svg", type: "image/svg+xml", url: "/f/orders.csv", remint: true }), true)`);
    await page.until(`!!__notice(__m.el)`);
    assert.deepEqual(await page.run("__notice(__m.el)"), { title: "This picture can’t be shown", detail: "This file isn’t an SVG drawing", action: null });
    assert.equal(await remints(), 0);
    await unmount();
  });

  test("a ticket's JPEG XL in Chrome (WebKit alone draws it): can't be shown at once, never minted again (R2)", async () => {
    await queueRemints(["/f/a.png"]);
    await page.run(`(window.__m = __t.mount({ adapter: "image", name: "Hero.jxl", type: "image/jxl", url: "/f/hero.jxl", remint: true }), true)`);
    await page.until(`!!__notice(__m.el)`);
    assert.deepEqual(await page.run("__notice(__m.el)"), { title: "This picture can’t be shown", detail: "The file isn’t a picture this browser can draw", action: null });
    await page.run("__sleep(300)");
    assert.equal(await remints(), 0);
    await unmount();
  });

  test("a picture held on this device that can't be drawn: the plain notice, never a re-mint or Try again", async () => {
    await queueRemints(["/f/a.png"]);
    await page.run(`(window.__m = __t.mount({ adapter: "image", name: "torn.png", type: "image/png", url: "data:image/png;base64,iVBORw0KGgoAAAA=", remint: true }), true)`);
    await page.until(`!!__notice(__m.el)`);
    assert.deepEqual(await page.run("__notice(__m.el)"), { title: "This picture can’t be shown", detail: "The file isn’t a picture this browser can draw", action: null });
    assert.equal(await remints(), 0);
    await unmount();
  });

  test("the 3D model: loaded once, never torn down, fetched or drawn again as its record is read again", async (t) => {
    await page.run(`(window.__m = __t.mount({ adapter: "model", name: "tri.stl", type: "model/stl", url: "/f/tri.stl" }), true)`);
    await page.until(`!!__m.el.querySelector('.dla-3d')`);
    const gl = await page.run(`(() => { const c = document.createElement("canvas"); return !!(c.getContext("webgl2") ?? c.getContext("webgl")); })()`);
    if (!gl) {
      t.skip("no WebGL in this Chrome: the model's view says so and loads nothing");
      await unmount();
      return;
    }
    await page.until(`!!__m.el.querySelector('.dla-3d canvas.dla-3d-canvas') && !__m.el.querySelector('.dla-3d .dla-wait')`, 20_000);
    const reads = h.hits("/f/tri.stl");
    assert.equal(reads, 1);
    const canvas0 = await page.run(`(__m.el.querySelector('.dla-3d canvas.dla-3d-canvas').dataset.t = "first", true)`);
    assert.ok(canvas0);
    await page.run(`(window.__w = __watch(__m.el), true)`);
    await rereads(page, 4);
    await rereads(page, 2, "Turned");
    assert.equal((await page.run("__w.stop()")).wait, 0, "never loading again");
    assert.equal(h.hits("/f/tri.stl"), reads, "never fetched again");
    assert.equal(await page.run(`__m.el.querySelector('.dla-3d canvas.dla-3d-canvas')?.dataset.t ?? null`), "first", "the same canvas: never torn down");
    await unmount();
  });
});
