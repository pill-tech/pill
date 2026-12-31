// Integration health, driven (IH-2 Step 4; closes Review 1's M8, which found P2-1 and P2-3 behind source-text pins): the
// real sign-in part (`asks/ConnectPart.tsx`) and the real Settings switch (`settings/integrations/Detail.tsx`) drawn by
// the integration health lab (test/integration-health-lab.mjs: the app's components and stylesheets, the hub stood in
// by `globalThis.__ih`) in a headless Chrome, and pressed as the member presses them.
//
// Pinned here:
// - P2-1: Sign in again opens the sign-in sheet on a screen that mounts no `<SetupHost />` of its own (the Discuss
//   composer, the ask's page), from the ask's page and from a card alike, and only one sheet is drawn;
// - P2-3: a profile whose tool is gone (`missing_binary`) offers Open integration, which goes to its page, never a
//   sign-in that would skip the install; M5: one signed in by now offers Test connection, which tests it;
// - one held back from the catalog since it was connected (`HIDDEN_CATALOG_IDS`) is named, signs in again in the same
//   sheet, and is never sent to a page it does not have, for its tool or for a machine that is gone, nor asked to add
//   a machine it cannot be moved to;
// - the heading names the action, Test connection too, and an answered one goes by how it signs in, whatever became of
//   its profile since; the machine is named only where it is what stands in the way (its tool gone from it, or gone
//   itself), so never on an answered one;
// - a machine's heartbeat draws none of the facts again: an open Details stays open;
// - Not now answers no; Allow again for a machine's permission (M1);
// - P2-2: the switch reads On for a profile's own approval (Some profiles), Off for approvals the hub does not honour,
//   and Off removes every approval for the integration.
//
//   CHROME=/path/to/chrome node --test test/integration-health-connect.test.mjs

import { test, before, after } from "node:test";
import assert from "node:assert/strict";
import { spawn } from "node:child_process";
import { mkdtemp } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { freePort, evalInSession, throwDescribed } from "./browser.mjs";
import { labServer } from "./integration-health-lab.mjs";
import { load } from "./ts.mjs";

const J = JSON.stringify;
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const chrome = process.env.CHROME;
if (!chrome) throw new Error("CHROME is not set: the path to a headless Chrome");

const C = await load("settings/integrations/catalog");
const { BUNDLED_MANIFESTS } = await load("settings/integrations/roster.gen");
/** Those held back from the catalog now that a machine runs. */
const HELD = BUNDLED_MANIFESTS.map(C.toEntry).filter((e) => e && C.hidden(e.id) && e.tier !== "remote");

let server;
let b;
let base;

/** A headless Chrome at desktop size, spoken to over its own protocol. */
async function browser() {
  const profile = await mkdtemp(join(tmpdir(), "pill-ih-drive-"));
  const proc = spawn(chrome, ["--headless", "--remote-debugging-port=0", `--user-data-dir=${profile}`, "--no-first-run", "--hide-scrollbars", ...(process.env.PILL_CHROME_SANDBOX === "1" ? [] : ["--no-sandbox"]), "about:blank"], { stdio: ["ignore", "ignore", "pipe"] });
  const url = await new Promise((res, rej) => {
    let text = "";
    proc.stderr.on("data", (d) => {
      text += d;
      const m = text.match(/DevTools listening on (ws:\/\/\S+)/);
      if (m) res(m[1]);
    });
    proc.on("exit", (c) => rej(new Error(`the browser stopped (${c})`)));
  });
  const ws = new WebSocket(url);
  await new Promise((r) => (ws.onopen = r));
  let n = 0;
  const waiting = new Map();
  const said = [];
  ws.onmessage = (e) => {
    const m = JSON.parse(String(e.data));
    if (m.method === "Runtime.exceptionThrown") said.push(m.params.exceptionDetails?.exception?.description ?? m.params.exceptionDetails?.text ?? "exception");
    const w = waiting.get(m.id);
    if (!w) return;
    waiting.delete(m.id);
    m.error ? w.reject(new Error(m.error.message)) : w.resolve(m.result);
  };
  const raw = (method, params = {}, sessionId) =>
    new Promise((resolve, reject) => {
      const id = ++n;
      waiting.set(id, { resolve, reject });
      ws.send(J({ id, method, params, ...(sessionId ? { sessionId } : {}) }));
    });
  const { targetId } = await raw("Target.createTarget", { url: "about:blank" });
  const { sessionId } = await raw("Target.attachToTarget", { targetId, flatten: true });
  const send = (method, params = {}) => raw(method, params, sessionId);
  await send("Page.enable");
  await send("Runtime.enable");
  await send("Emulation.setDeviceMetricsOverride", { width: 1440, height: 900, deviceScaleFactor: 1, mobile: false });
  // The page's own exception said as its description (its details kept); a promise is held by the page till it
  // settles (evalInSession).
  const run = (expr) => evalInSession(send, sessionId, expr).catch(throwDescribed);
  return { send, run, said, close: () => proc.kill() };
}

/** Opens the lab at `params` and waits for it to draw. */
async function open(params) {
  b.said.length = 0;
  await b.send("Page.navigate", { url: `${base}?${new URLSearchParams({ mode: "ink", ...params })}` });
  const t0 = Date.now();
  while (!(await b.run("!!window.__ihLab").catch(() => false))) {
    if (Date.now() - t0 > 30_000) throw new Error(`the lab did not draw ${J(params)}: ${b.said.join(" | ").slice(0, 1500)}`);
    await sleep(100);
  }
}

/** Waits until `expr` is true in the page. */
async function until(expr, ms = 10_000) {
  const t0 = Date.now();
  while (!(await b.run(`!!(${expr})`).catch(() => false))) {
    if (Date.now() - t0 > ms) throw new Error(`timed out waiting for ${expr}: ${b.said.join(" | ").slice(0, 800)}`);
    await sleep(100);
  }
}

/** The buttons of the sign-in part, by their words. */
const actions = () => b.run(`[...document.querySelectorAll(".cnp .cnp-acts > button")].map((x) => x.textContent.trim())`);
const heading = () => b.run(`document.querySelector(".akv-q")?.textContent.trim()`);
/** What the part's ledger says of its machine, or null where it names none. */
const machine = () => b.run(`[...document.querySelectorAll(".cnp-kv > div")].find((x) => x.querySelector("dt").textContent === "Machine")?.querySelector("dd").textContent.trim() ?? null`);
const press = (words) => b.run(`(() => { const x = [...document.querySelectorAll(".cnp button, section[data-sec-name] button")].find((x) => x.textContent.trim() === ${J(words)}); if (!x) throw new Error("no " + ${J(words)}); x.click(); return true; })()`);
const sent = () => b.run("globalThis.__ih.sent");

before(async () => {
  const port = await freePort();
  server = await labServer({ port });
  await server.listen();
  base = `http://127.0.0.1:${port}/test/fixtures/integration-health-lab/index.html`;
  b = await browser();
});

after(async () => {
  b?.close();
  await server?.close();
});

test("P2-1: Sign in again opens the sheet on a page that mounts no host of its own (the ask's page, the Discuss composer)", async () => {
  for (const surface of ["inbox", "card"]) {
    await open({ surface, state: "expired" });
    assert.equal(await b.run(`document.querySelectorAll(".um-int-sheet").length`), 0, `${surface}: no sheet before the press`);
    assert.deepEqual(await actions(), ["Sign in again", "Not now"], surface);
    await press("Sign in again");
    await until(`document.querySelector(".um-int-sheet")`);
    assert.equal(await b.run(`document.querySelectorAll(".um-int-sheet").length`), 1, `${surface}: one sheet, drawn once`);
    assert.deepEqual(b.said, [], `${surface}: nothing went wrong on the page`);
  }
});

test("P2-3: a tool gone from its machine offers Open integration, which opens its page; never a sign-in that skips the install", async () => {
  await open({ surface: "inbox", state: "missing_binary" });
  assert.deepEqual(await actions(), ["Open integration", "Not now"]);
  assert.equal(await b.run(`document.querySelector(".cnp-st")?.textContent.trim()`), "Not installed");
  assert.equal(await heading(), "Set up again", "the heading names what the action leads to");
  assert.equal(await machine(), "Studio", "and the machine its tool is gone from is named");
  await press("Open integration");
  await until(`location.hash.includes("integrations")`);
  assert.match(await b.run("location.hash"), /integrations\/uber\/work/);
  assert.equal(await b.run(`document.querySelectorAll(".um-int-sheet").length`), 0, "no sign-in sheet");
});

test("one held back since it was connected is named and signs in again; with its tool gone it is tested, never sent to a page it does not have", async () => {
  for (const e of HELD) {
    await open({ surface: "inbox", state: "expired", integration: e.id });
    assert.equal(await b.run(`document.querySelector(".cnp-name")?.textContent.trim()`), e.name);
    assert.deepEqual(await actions(), ["Sign in again", "Not now"], e.id);
    assert.equal(await heading(), "Sign in again", e.id);
    assert.equal(await machine(), null, `${e.id}: its machine is there, so it is not named`);
    await press("Sign in again");
    await until(`document.querySelector(".um-int-sheet")`);
    await until(`document.querySelector(".um-int-sheet").textContent.includes(${J(e.name)})`);
    const says = await b.run(`document.querySelector(".um-int-sheet").textContent`);
    assert.ok(!says.includes("not in the catalog"), `${e.id}: ${says.slice(0, 200)}`);
    assert.deepEqual(b.said, [], `${e.id}: nothing went wrong on the page`);
  }
  await open({ surface: "inbox", state: "missing_binary", integration: HELD[0].id });
  assert.deepEqual(await actions(), ["Test connection", "Not now"]);
  assert.equal(await b.run(`document.querySelector(".cnp-st")?.textContent.trim()`), "Not installed");
  assert.equal(await heading(), "Test connection", "never Sign in again beside Not installed");
  assert.equal(await machine(), "Studio");
  await press("Test connection");
  await until(`globalThis.__ih.sent.some(([n]) => n === "integration.profile_test")`);
  assert.doesNotMatch(await b.run("location.hash"), /integrations/);
});

/** What the sign-in sheet of a profile whose machine is gone says, and its foot's buttons. */
async function goneSheet(integration, machine = "gone") {
  await open({ surface: "inbox", state: "expired", integration, machine });
  await press("Sign in again");
  await until(`document.querySelector(".um-int-sheet")?.textContent.includes("is gone")`);
  return b.run(`({ says: document.querySelector(".um-int-sheet").textContent, foot: [...document.querySelectorAll(".um-int-sheet .u-sheet-f button")].map((x) => x.textContent.trim()) })`);
}

test("one held back whose machine is gone offers no page of its own: the sheet says so and closes", async () => {
  const uber = await goneSheet("uber");
  assert.ok(uber.foot.some((w) => w.startsWith("Open ")), `one with a page offers it: ${J(uber.foot)}`);
  const held = await goneSheet(HELD[0].id);
  assert.deepEqual(held.foot, ["Close"]);
  assert.ok(held.says.includes(`The machine that keeps ${HELD[0].name} is gone.`), held.says);
  assert.doesNotMatch(held.says, /on its page/);
});

test("with no other machine connected either, one held back still offers Close alone: it cannot be moved to a machine added", async () => {
  const uber = await goneSheet("uber", "alone");
  assert.deepEqual(uber.foot, ["Close", "Add a machine"], "one with a page can be moved to it");
  for (const e of HELD) {
    const held = await goneSheet(e.id, "alone");
    assert.deepEqual(held.foot, ["Close"], e.id);
    assert.match(held.says, /The machine that keeps .+ is gone\./, e.id);
    assert.doesNotMatch(held.says, /None is\.|on its page/, `${e.id}: ${held.says}`);
  }
});

test("a machine that is gone is said on the ask itself, before the sheet is opened", async () => {
  for (const integration of ["uber", HELD[0].id]) {
    await open({ surface: "inbox", state: "expired", integration, machine: "gone" });
    assert.equal(await machine(), "A machine that is gone", integration);
  }
  await open({ surface: "inbox", state: "expired", integration: "notion", machine: "gone" });
  assert.equal(await machine(), null, "a hosted server runs on none of them");
});

test("M5: a profile signed in by now is tested, which runs the check that answers the ask", async () => {
  await open({ surface: "inbox", state: "ok" });
  assert.deepEqual(await actions(), ["Test connection", "Not now"]);
  assert.equal(await heading(), "Test connection", "never Sign in again beside Signed in");
  await press("Test connection");
  await until(`globalThis.__ih.sent.some(([n]) => n === "integration.profile_test")`);
  const [, args] = (await sent()).find(([n]) => n === "integration.profile_test");
  assert.deepEqual(args, { integration_id: "uber", profile_id: "ipr_work", node_id: "nod_mac" });
});

test("an answered ask's heading goes by how it signs in, never by what became of its profile since", async () => {
  for (const [integration, asked] of [["uber", "Sign in again"], [HELD[0].id, "Sign in again"], ["imessage", "Allow again"]]) {
    for (const state of ["ok", "expired", "missing_binary"]) {
      await open({ surface: "inbox", state, integration, answer: "resolved" });
      assert.deepEqual(await actions(), [], `${integration} ${state}`);
      assert.equal(await heading(), asked, `${integration} ${state}`);
      assert.match(await b.run(`document.querySelector(".cnp-done")?.textContent`), /Signed in/, `${integration} ${state}`);
    }
  }
});

test("an answered ask names no machine, gone since or its tool gone from it: nothing is in the way any more", async () => {
  for (const answer of ["resolved", "no"]) {
    for (const gone of [{ state: "ok", machine: "gone" }, { state: "missing_binary" }]) {
      await open({ surface: "inbox", integration: HELD[0].id, answer, ...gone });
      assert.equal(await b.run(`document.querySelectorAll(".cnp-kv > div").length > 0`), true, "its facts are drawn");
      assert.equal(await machine(), null, `${answer} ${J(gone)}`);
    }
  }
});

test("a machine's heartbeat leaves an open Details open, its rows the same ones", async () => {
  // One named after its machine, renamed since, is worked out anew at each beat: it says the same, and nothing is drawn again.
  for (const [answer, more] of [["open", {}], ["resolved", {}], ["open", { integration: "imessage", renamed: "1" }], ["resolved", { integration: "imessage", renamed: "1" }]]) {
    await open({ surface: "inbox", state: "expired", error: "long", answer, ...more });
    if (more.renamed) assert.deepEqual(await b.run(`[...document.querySelectorAll(".cnp-kv > div")].slice(0, 2).map((x) => x.querySelector("dd").textContent.trim())`), ["Studio", "iMessage on Studio"], "by its name now");
    await b.run(`(() => { const d = document.querySelector(".cnp-err details"); d.querySelector("summary").click(); d.querySelector("pre").focus(); globalThis.__was = [...document.querySelectorAll(".cnp-kv > div")]; return true; })()`);
    assert.equal(await b.run(`document.querySelector(".cnp-err details").open`), true, `${answer}: Details is opened`);
    for (let n = 1; n <= 3; n++) {
      const at = await b.run(`(() => { const at = globalThis.__ih.heard + 15000; globalThis.__ih.beat(at); return at; })()`);
      await b.run(`new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(r)))`);
      // Open, the part reads its machine, so the beat reached it; answered, it names none and reads no health at all.
      if (answer === "open") assert.equal(await b.run("globalThis.__ih.heard"), at, `beat ${n} was read`);
      assert.equal(await b.run(`document.querySelector(".cnp-err details").open`), true, `${answer}: still open after beat ${n}`);
      assert.equal(await b.run(`document.activeElement === document.querySelector(".cnp-err pre")`), true, `${answer}: focus kept after beat ${n}`);
      assert.equal(await b.run(`(() => { const now = [...document.querySelectorAll(".cnp-kv > div")]; return now.length === __was.length && now.every((x, i) => x === __was[i]); })()`), true, `${answer}: no row drawn again by beat ${n}`);
    }
    assert.deepEqual(b.said, [], `${answer}: nothing went wrong on the page`);
  }
});

test("M1: a machine's permission is allowed again, in Settings' own words; Not now answers no", async () => {
  await open({ surface: "inbox", state: "permission_revoked", integration: "imessage" });
  assert.deepEqual(await actions(), ["Allow again", "Not now"]);
  assert.equal(await b.run(`document.querySelector(".cnp-st")?.textContent.trim()`), "Not allowed");
  assert.equal(await b.run(`document.querySelector(".akv-q")?.textContent.trim()`), "Allow again", "the heading names the action");
  await press("Not now");
  await until(`globalThis.__ih.sent.some(([n]) => n === "ask.answer")`);
  const [, args] = (await sent()).find(([n]) => n === "ask.answer");
  assert.equal(args.ask, "ask_lab");
  assert.equal(args.part, "p1");
  assert.deepEqual(args.value, { kind: "no" });
});

test("V1: the record's own answer reads Signed in and Verified under one check", async () => {
  await open({ surface: "inbox", state: "ok", answer: "resolved" });
  assert.deepEqual(await b.run(`[...document.querySelectorAll(".cnp-done .u-chip")].map((c) => c.textContent.trim())`), ["Signed in", "Verified"]);
  assert.equal(await b.run(`document.querySelectorAll(".cnp-done .ic, .cnp-done .u-ic").length`), 1, "one check mark");
  assert.equal(await b.run(`document.querySelectorAll(".cnp .cnp-acts").length`), 0, "nothing left to press");
});

/** The switch of Assistant auto re-sign-in on the integration's page: whether it is on, and its line. */
const sw = () =>
  b.run(`(() => { const row = [...document.querySelectorAll("section[data-sec-name=Health] .us-tog")].find((r) => r.textContent.includes("Assistant auto re-sign-in")); const s = row?.querySelector("[role=switch], input[type=checkbox], .u-switch"); return row ? { on: s?.getAttribute("aria-checked") === "true" || s?.checked === true || (s?.hasAttribute("data-checked") ?? false), line: row.querySelector(".us-row-s")?.textContent.trim() ?? "" } : null; })()`);
const flip = () => b.run(`(() => { const row = [...document.querySelectorAll("section[data-sec-name=Health] .us-tog")].find((r) => r.textContent.includes("Assistant auto re-sign-in")); (row.querySelector("[role=switch], input[type=checkbox], .u-switch") ?? row).click(); return true; })()`);

test("P2-2: the switch reads every approval the hub honours, a profile's own included, and Off removes them all", async () => {
  await open({ surface: "detail", state: "expired", reauth: "all" });
  assert.deepEqual(await sw(), { on: true, line: "Workspace standing rule" });

  await open({ surface: "detail", state: "expired", reauth: "some" });
  assert.deepEqual(await sw(), { on: true, line: "Some profiles" }, "a profile's own approval is never shown as Off");
  await flip();
  await until(`globalThis.__ih.sent.some(([n]) => n === "rule.remove")`);
  assert.deepEqual((await sent()).filter(([n]) => n.startsWith("rule.")), [["rule.remove", { rule: "rul_work" }]], "Off removes the profile's approval");

  await open({ surface: "detail", state: "expired", reauth: "ignored" });
  assert.deepEqual(await sw(), { on: false, line: "" }, "ended, a role's and a project's approvals allow the assistant nothing");
  await flip();
  await until(`globalThis.__ih.sent.some(([n]) => n.startsWith("rule."))`);
  const rules = (await sent()).filter(([n]) => n.startsWith("rule."));
  assert.equal(rules.length, 1);
  assert.equal(rules[0][0], "rule.add", "On adds the whole integration's approval");
  assert.equal(rules[0][1].kind.standing.gate, "integration.auto_reauth:uber");
  assert.equal(rules[0][1].kind.standing.per_thing, false);
});
