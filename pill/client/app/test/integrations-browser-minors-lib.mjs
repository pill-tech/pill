// What the tests and the pictures of Your Browser's follow-up minors share (integrations-browser-minors-e2e.test.mjs,
// integrations-browser-minors-shots.mjs; itm_01MAXQMK95RBD1P68YK0AF2D79, itm_01MAWTH882ECH4H3YF2MDDHSYE): a workspace
// seeded through the hub's own commands, a list held back as on a slow start, and presses as a mouse makes them.

import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { signInSeeded } from "./integrations-signed-in.mjs";

const here = dirname(fileURLToPath(import.meta.url));
export const HUB = resolve(here, "../../../target/release/pill-hub");
export const STAND_IN = resolve(here, "../../../target/release/examples/stand_in_node");
export const MAC_OS = "macOS 26.1";
export const J = JSON.stringify;
export const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

export const cmd = (hub, name, args, thread) => {
  try {
    return JSON.parse(execFileSync(HUB, ["cmd", name, J(args), ...(thread ? ["--as-thread-id", thread] : []), "--data", hub], { stdio: ["ignore", "pipe", "pipe"] }).toString());
  } catch (e) {
    return { ok: false, error: `${e.stdout ?? ""}${e.stderr ?? ""}`.slice(0, 400) || String(e.message) };
  }
};
/** As `cmd`, which the hub must take. */
export const must = (hub, name, args, thread) => {
  const o = cmd(hub, name, args, thread);
  assert.ok(o?.ok !== false && o?.result?.ok !== false, `${name}: ${J(o).slice(0, 400)}`);
  return o;
};
export const madeId = (o) => o?.result?.output?.row?.id ?? o?.output?.row?.id ?? o?.result?.row?.id ?? o?.row?.id ?? null;
export const rows = (hub, kind) => JSON.parse(execFileSync(HUB, ["get", "rows", J({ kind }), "--data", hub]).toString()).result.map((r) => r.row);
export const conns = (hub, id) => rows(hub, "integration_connection").filter((c) => c.integration_id === id);
export const profs = (hub, id) => rows(hub, "integration_profile").filter((p) => p.integration_id === id);
export const nodeCalled = (hub, name) => rows(hub, "node").find((n) => !n.revoked && !n.sandbox && n.name === name);

export async function until(ok, ms = 15_000) {
  for (const end = Date.now() + ms; Date.now() < end; await sleep(100)) {
    const v = await ok();
    if (v) return v;
  }
  return ok();
}

// ------------------------------------------------------------------ seeds

export const connect = (hub, id, node) => must(hub, "integration.connect", { integration_id: id, default_node: node.id });
const add = (hub, node, integration_id, name, o = {}) => madeId(must(hub, "integration.profile_add", { integration_id, name, node: node.id, capability_tier: "standard", ...o }));
export const browser = (hub, node, name, id) => add(hub, node, "your-browser", name, { account_label: `${name} on ${node.name}`, fields: { browser_id: id, browser_app: name, browser_name: name } });
export const dia = (hub, node) => add(hub, node, "dia", "Dia", { account_label: `Dia on ${node.name}` });
/** iMessage on `node`, its profile named after the machine, as its sheet makes it. */
export const imessage = (hub, node, slug, o = {}) => add(hub, node, "imessage", node.name, { slug, account_label: `iMessage on ${node.name}`, ...o });
export const signIn = (hub) => assert.deepEqual(signInSeeded(HUB, hub).refused, [], "seeded as signed in");

/**
 * iMessage kept on `node` and GitHub's Northfield, each asked for by a thread of its own; iMessage suggested there too, and
 * its sign-in asked for in Inbox. Then the machine is renamed "Editing Mac": `{ im, gh: { thread, request }, ask, project }`.
 */
export async function seedAsks(app, node) {
  const { hub } = app;
  const project = app.world.projects[0];
  connect(hub, "imessage", node);
  const profile = imessage(hub, node, "mac-1");
  connect(hub, "github", node);
  add(hub, node, "github", "Northfield", { slug: "northfield", account_label: "GitHub on Northfield" });
  signIn(hub);
  const asked = async (title, id, slug) => {
    const thread = madeId(must(hub, "thread.create", { project, title, harness: "claude-code" }));
    must(hub, "thread.send", { thread, text: `show me integrations ${id} ${slug}` });
    const of = () => rows(hub, "integration_access_request").find((r) => r.thread === thread);
    const request = await until(of, 60_000);
    assert.ok(request?.profile, `${id}: the thread's agent asked for one profile: ${J(request)}`);
    return { thread, request: request.id };
  };
  const im = await asked("Text the venue", "imessage", "mac-1");
  const gh = await asked("Fix the checkout", "github", "northfield");
  must(hub, "ask.raise", { title: "Allow iMessage again", context: "The iMessage check could not read Messages, so new replies are not coming in.", parts: [{ id: "signin", kind: "connect", integration_id: "imessage", integration_profile: profile }] }, im.thread);
  const ask = rows(hub, "ask").find((a) => a.title === "Allow iMessage again")?.id;
  assert.ok(ask, "the sign-in ask");
  must(hub, "node.rename", { node: node.id, name: "Editing Mac" });
  return { im, gh, ask, project, profile };
}

// ------------------------------------------------------------------ the page

/**
 * Before the stand-in: the lists and rows of the kind `hold` named (`sessionStorage.__heldKind`) are kept from the page
 * until `__lateLet()`, everything else as it comes: a slow start, stopped where it can be read. `__lateRows()` then keeps
 * the rows alone, their lists as they come: one added later, stopped between its key and its row. And a late refusal's
 * toast stays up (`__toastsStay`), so what takes it down is never its own time.
 */
export const HELD = `(() => {
  let kind = "", stay = false;
  try {
    kind = sessionStorage.getItem("__heldKind") || "";
    stay = sessionStorage.getItem("__toastsStay") === "1";
    sessionStorage.removeItem("__heldKind");
  } catch {}
  if (stay) {
    const real = globalThis.setTimeout;
    globalThis.setTimeout = (f, ms, ...a) => real(f, ms > 9000 && ms <= 10000 ? 120000 : ms, ...a);
  }
  // Every fault an offer said, at every change of the page.
  globalThis.__stuckSaid = [];
  new MutationObserver(() => {
    const s = document.querySelector(".um-int-stuck")?.innerText;
    if (s) globalThis.__stuckSaid.push(s);
  }).observe(document, { childList: true, subtree: true, characterData: true });
  if (!kind) return;
  const Real = globalThis.Worker;
  const subs = new Set();
  const rows = new Set();
  const late = [];
  let held = subs;
  const note = (x) => JSON.stringify(x?.what ?? null).includes('"kind":"' + kind + '"') && (subs.add(x.sub), x.what.row && rows.add(x.sub));
  globalThis.__lateHeld = () => late.length;
  globalThis.__lateLet = () => ((held = null), late.splice(0).map((go) => go()).length);
  globalThis.__lateRows = () => ((held = rows), true);
  globalThis.Worker = class extends Real {
    constructor(...a) {
      super(...a);
      this.addEventListener("message", (ev) => {
        const d = ev.data;
        if (!held || !ev.isTrusted || d?.op !== "values" || !Array.isArray(d.values)) return;
        const of = held;
        const values = d.values.filter((v) => of.has(v.sub));
        if (!values.length) return;
        d.values = d.values.filter((v) => !of.has(v.sub));
        late.push(() => this.dispatchEvent(new MessageEvent("message", { data: { op: "values", values, rev: d.rev } })));
      });
    }
    postMessage(m, ...rest) {
      if (m?.op === "sub") note(m);
      if (m?.op === "subs") for (const x of m.subs ?? []) note(x);
      return super.postMessage(m, ...rest);
    }
  };
})()`;
/** The next page loaded is kept waiting for its rows of `kind` ("integration_profile", "node"), until `letGo`. */
export const hold = (app, kind) => app.run(`(sessionStorage.setItem("__heldKind", ${J(kind)}), true)`);
export const letGo = async (app) => assert.ok((await until(() => app.run("globalThis.__lateHeld()"))) && (await app.run("globalThis.__lateLet()")) > 0, "there was something held");

/** From now on the page is told of a row of the kind `hold` named, but not the row itself, until `letGo`. */
export const holdRows = (app) => app.run("globalThis.__lateRows()");

export const settings = (app, ...path) => app.run(`(__pill.go({ project: null, screen: ${J({ kind: "settings-page", area: "integrations", ...(path.length ? { path } : {}) })} }), true)`);
export const go = (app, screen, project = null) => app.run(`(__pill.go({ project: ${J(project)}, screen: ${J(screen)} }), true)`);
export const titleOf = (app) => app.run(`document.querySelector('.us-page #us-t')?.textContent.trim() ?? ''`);
export const pageText = (app) => app.run(`document.querySelector('.us-page')?.innerText ?? ''`);
export const section = (app, name) => app.run(`document.querySelector('section[data-sec-name="${name}"]')?.innerText ?? ''`);
export const dialogOf = (app) => app.run(`[...document.querySelectorAll('[role=dialog], [role=alertdialog]')].filter((d) => d.getClientRects().length).at(-1)?.innerText ?? ''`);
/** The toasts' cards: the line kept for a screen reader stays in the page after its toast has gone. */
export const toastsOf = async (app) => (await app.run(`[...document.querySelectorAll('.u-toast-item:not([data-leaving])')].map((c) => c.innerText).join('\\n')`)).replace(/\s+/g, " ");
export const sentOf = async (app, name) => (await app.run("globalThis.__wbSent")).filter((s) => s.name === name);
/** An integration's or a profile's page, by its title. */
export async function pageOf(app, title, ...path) {
  await settings(app, ...path);
  assert.ok(await until(async () => (await titleOf(app)) === title), `${title}'s page: ${await titleOf(app)}`);
}
/** The page's last button, once it is there: its words, and whether it can be pressed. */
export const danger = (app) => app.run(`(() => { const b = document.querySelector('.us-page .us-danger button'); return b ? { says: b.textContent.trim(), off: b.disabled } : null; })()`);

/** Presses the visible, live button in `scope` whose words (or label) match, once it stands still, as a mouse does. */
export async function press(app, scope, words, ms = 15_000) {
  const find = () => app.run(`(() => {
    const re = new RegExp(${J(words.source)});
    const b = [...document.querySelectorAll(${J(scope.split(", ").map((s) => `${s} button, ${s} summary`).join(", "))})].filter((b) => b.getClientRects().length && !b.disabled && b.getAttribute('aria-disabled') !== 'true' && (re.test(b.textContent.trim()) || re.test(b.getAttribute('aria-label') || ''))).at(-1);
    if (!b) return null; b.scrollIntoView({ block: 'center' }); const r = b.getBoundingClientRect(); return { x: r.left + r.width / 2, y: r.top + r.height / 2 }; })()`);
  let was = null;
  let same = 0;
  const at = await until(async () => {
    const now = await find();
    same = now && was && Math.abs(now.x - was.x) < 0.5 && Math.abs(now.y - was.y) < 0.5 ? same + 1 : 0;
    was = now;
    return same >= 3 ? now : null;
  }, ms);
  assert.ok(at, `${words.source} in ${scope}; the page says ${(await app.run("document.body.innerText")).slice(0, 600)}`);
  for (const type of ["mouseMoved", "mousePressed", "mouseReleased"]) await app.send("Input.dispatchMouseEvent", { type, x: at.x, y: at.y, button: "left", clickCount: type === "mouseMoved" ? 0 : 1 });
}
/** Brings `sel` to the middle of its scroller as a reader does: a wheel first, so a thread lets go of its newest message. */
export async function see(app, sel) {
  const at = await app.run(`(() => { const m = document.querySelector('.th .msgs'); if (!m || !m.contains(document.querySelector(${J(sel)}))) return null; const r = m.getBoundingClientRect(); return { x: r.left + r.width / 2, y: r.top + r.height / 2 }; })()`);
  if (at) {
    await app.send("Input.dispatchMouseEvent", { type: "mouseWheel", ...at, deltaX: 0, deltaY: -240 });
    await sleep(500);
  }
  await app.run(`(document.querySelector(${J(sel)})?.scrollIntoView({ block: 'center' }), true)`);
}
export const DIALOGS = "[role=dialog], [role=alertdialog]";
/** The page's last button and then its confirm's, whose call is held; the page left; then the call let go, and refused. */
export async function refusedOnceLeft(app, button, ok, call, why) {
  await press(app, ".us-page", button);
  assert.ok(await until(() => dialogOf(app)), `${button.source}: the dialog opens`);
  // Refused by what is asked of (`__wbRefuse`), unless a reason is given: then this one call, once it is let go.
  await app.run(`(globalThis.__wbHold = { ${J(call)}: true }, ${why ? `globalThis.__wbFail[${J(call)}] = ${J(why)}` : "0"}, true)`);
  const from = (await sentOf(app, call)).length;
  await press(app, DIALOGS, ok);
  assert.ok(await until(async () => (await sentOf(app, call)).length > from), `${call} sent`);
  await settings(app);
  assert.ok(await until(async () => (await titleOf(app)) === "Integrations" && !(await dialogOf(app))), "the list");
  await app.run(`(globalThis.__wbHold = {}, globalThis.__wbRelease())`);
}
