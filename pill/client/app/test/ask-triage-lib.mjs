// The Inbox's asks as the triage tests, their latency bench and their pictures drive them: one of each kind raised on the
// real hub, the keys and presses a person makes, and how long the next ask takes to be on screen, readable, and to take a
// press after an answer, measured in the page from the event's own time. Runs on an older build too (the bench's "before"):
// nothing here asks for what only this one has.

import { createHash } from "node:crypto";
import { cmd, registerKept, rows, uploadKept } from "./deliverables-seed.mjs";
import { signInSeeded } from "./integrations-signed-in.mjs";
import { HUB } from "./deliverables-seed.mjs";

export { cmd, rows };
export const J = JSON.stringify;
export const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const made = (out) => out?.result?.output?.row?.id ?? out?.output?.row?.id ?? out?.result?.row?.id ?? out?.row?.id ?? null;

export const makeProject = (hub, name) => made(cmd(hub, "project.create", { name }));
export const makeThread = (hub, project, title) => made(cmd(hub, "thread.create", { project, title, harness: "claude-code" }));

export function raise(hub, thread, title, parts, more = {}) {
  cmd(hub, "ask.raise", { title, context: "The launch needs a yes before Friday, so the team can start on it today.", blocking: false, parts, ...more }, thread);
  const id = rows(hub, "ask").find((a) => a.title === title && a.thread === thread && a.state === "open")?.id;
  if (!id) throw new Error(`${title} was not raised`);
  return id;
}
export const APPROVE = (what) => [{ id: "go", kind: "approve", action: `Ship ${what}`, does: "Puts it live.", where: "prod", undo: "Roll it back." }];
export const CHOICE = [{ id: "day", kind: "choice", question: "Which day do we ship?", options: [{ id: "fri", label: "Friday", consequence: "Before the weekend." }, { id: "mon", label: "Monday", consequence: "A quieter start." }, { id: "tue", label: "Tuesday", consequence: "After the review." }], recommended: "fri" }];
export const MULTI = [...CHOICE, { id: "who", kind: "choice", question: "Who announces it?", options: [{ id: "team", label: "The team", consequence: "One post." }, { id: "founder", label: "The founder", consequence: "A personal note." }], recommended: "team" }];
export const PREFLIGHT = [{ id: "fly", kind: "preflight_approval", category: "mutation", action: "Rotate the key", target: "The sign-in service", undo: "Put the old key back" }];
export const SECRET = [{ id: "key", kind: "secret", name: "NORTHFIELD_KEY", why: "To read the Northfield orders.", scope: "project" }];

/** An approval with a file pinned to it: `{ ask, deliverable, thread }`. */
export function raisePinned(hub, project, thread, title) {
  const name = `${title.replace(/\W+/g, "-")}.md`;
  const { id: deliverable } = asId(registerKept(hub, { project, thread, name, mime: "text/markdown", bytes: Buffer.from(`# ${title}\n\nThe plan for the launch, as it stands.\n`, "utf8") }));
  const ask = raise(hub, thread, title, APPROVE(title));
  cmd(hub, "deliverable.pin", { ask, deliverables: [{ deliverable }] });
  return { ask, deliverable, name, thread };
}
const asId = (d) => (typeof d === "string" ? { id: d } : (d?.deliverable ?? d));

/** The asker commits a newer revision of a pinned file, under its pin. */
export function moveFile(hub, { deliverable, name, thread }, text) {
  const bytes = Buffer.from(text, "utf8");
  const head = rows(hub, "deliverable").find((d) => d.id === deliverable)?.head_revision;
  cmd(hub, "deliverable.commit_revision", { deliverable, content_ref: { kind: "attachment", attachment: uploadKept(hub, name, "text/markdown", bytes) }, sha256: createHash("sha256").update(bytes).digest("hex"), byte_size: bytes.length, summary: "Dates moved", ...(head ? { expect_head: head } : {}) }, thread);
}

/** GitHub connected with a profile `project` may only read, for its threads to ask for more. */
export function connectGithub(hub, project) {
  const studio = rows(hub, "node").find((x) => /studio/i.test(String(x.name))) ?? rows(hub, "node")[0];
  cmd(hub, "integration.connect", { integration_id: "github", default_node: studio?.id });
  cmd(hub, "integration.profile_add", { integration_id: "github", name: "Work", account_label: "octo-work", capability_tier: "standard", git: { forge: "github", clone_mode: "ssh", prs_enabled: true } });
  signInSeeded(HUB, hub);
  setGithub(hub, project);
}
/** Another project gets the same read-only GitHub, once it is connected. */
export function setGithub(hub, project) {
  const work = rows(hub, "integration_profile").find((p) => p.integration_id === "github" && p.name === "Work");
  cmd(hub, "integration.set_access", { place: { kind: "project", project }, integration_id: "github", all_profiles: false, max_capability_tier: "standard", profiles: [{ profile: work.id, max_capability_tier: "read_only" }] });
}
/** A new thread of `project` asks for GitHub (the stand-in agent does, told so): the request's id. */
export async function requestAccess(hub, project, title) {
  const had = new Set(rows(hub, "integration_access_request").map((r) => r.id));
  cmd(hub, "thread.send", { thread: makeThread(hub, project, title), text: "show me integrations" });
  for (let i = 0; i < 120; i++) {
    const got = rows(hub, "integration_access_request").find((r) => !had.has(r.id));
    if (got) return got.id;
    await sleep(500);
  }
  throw new Error("no access request came");
}

// ---- The page ----------------------------------------------------------------------------------------------------------

export const SHOWN = `(document.querySelector('.main.akv[data-ask]')?.dataset.ask ?? null)`;
export const view = (id) => `document.querySelector(${J(`.main.akv[data-ask="${id}"]`)})`;
export const PRIMARY = `[...document.querySelectorAll('.main.akv[data-ask] :is(.akb, .akp-answers, .nip-acts) .btn.pri, .main.akv[data-ask] .nip-acts .u-btn.pri')].find((b) => b.getClientRects().length)`;
const KEYS = { Enter: ["Enter", 13, "\r"], Escape: ["Escape", 27], ArrowRight: ["ArrowRight", 39], ArrowLeft: ["ArrowLeft", 37] };
for (const c of "123456789") KEYS[c] = [`Digit${c}`, c.charCodeAt(0), c];
for (const c of "ansjk") KEYS[c] = [`Key${c.toUpperCase()}`, c.toUpperCase().charCodeAt(0), c];
export async function key(app, k) {
  const [code, windowsVirtualKeyCode, text] = KEYS[k];
  await app.send("Input.dispatchKeyEvent", { type: text ? "keyDown" : "rawKeyDown", key: k, code, windowsVirtualKeyCode, ...(text ? { text } : {}) });
  await app.send("Input.dispatchKeyEvent", { type: "keyUp", key: k, code, windowsVirtualKeyCode });
}
export async function clickAt(app, el) {
  const [x, y] = await app.run(`(() => { const e = ${el}; e.scrollIntoView({ block: 'nearest' }); const r = e.getBoundingClientRect(); return [r.left + Math.min(40, r.width / 2), r.top + r.height / 2]; })()`);
  await app.send("Input.dispatchMouseEvent", { type: "mouseMoved", x, y });
  await app.send("Input.dispatchMouseEvent", { type: "mousePressed", x, y, button: "left", buttons: 1, clickCount: 1 });
  await app.send("Input.dispatchMouseEvent", { type: "mouseReleased", x, y, button: "left", buttons: 0, clickCount: 1 });
}
/** Opened from its row in the list, as the list's own, and taking a press. */
export async function openFromList(app, project, id) {
  await app.run(`__pill.go({ project: ${J(project)}, screen: { kind: "needs" } })`);
  const row = `document.querySelector(${J(`.main :is(.akrl, .mbi-l) > li:is([data-ask-id="${id}"], [data-request-id="${id}"]) > .ar`)})`;
  await app.until(`!!document.querySelector('.main.akn, .mbi-panel')`, 20_000);
  await app.run(`(() => { for (const b of document.querySelectorAll('.main .gp h2 .fw[aria-expanded=false]')) b.click(); for (const b of document.querySelectorAll('.main .gp .sa')) b.click(); return true; })()`);
  await app.until(`!!${row}`, 20_000);
  await app.run(`(${row}.click(), true)`);
  await app.until(`${SHOWN} === ${J(id)} && !!(${PRIMARY})`, 20_000);
  await app.until(`__pillFocus.pressCounts(${J(`ask:${id}`)}, performance.now())`, 10_000);
}

/** Every answer and read of the hub's comes `ms` later than it did, as over a line that long. */
export const LINE = (ms) => `(() => {
  const p = __pill.the();
  if (!p.__line) {
    p.__line = { ms: 0 };
    const late = (x) => new Promise((r) => setTimeout(r, p.__line.ms)).then(() => x);
    const read = p.read.bind(p), send = p.send.bind(p);
    p.read = (...a) => late(null).then(() => read(...a));
    p.send = (...a) => { const s = send(...a); return { ...s, id: s.id, answer: s.answer.then(late, (e) => late(null).then(() => { throw e; })) }; };
  }
  p.__line.ms = ${ms};
  return true;
})()`;

/**
 * Armed before a press: from the press's own event, in ms: when the page first hears of it (`heard`), when the next ask
 * (another than the one shown) is in the page (`swap`), when the first frame that shows it has been painted (`paint`),
 * when its words can be read (`read`: their opacity and every box's round them at 0.9 or more), and when a press on it
 * counts (`press`, looked for between frames too: a press comes at any time).
 */
export const ARM = `(() => {
  const was = ${SHOWN};
  window.__took = null;
  const m = {};
  const from = (e) => {
    if (m.t0 !== undefined) return;
    m.t0 = e.timeStamp;
    m.heard = performance.now() - m.t0;
    const seen = (el) => { let o = 1; for (let n = el; n; n = n.parentElement) o *= Number(getComputedStyle(n).opacity); return o; };
    const next = () => { const id = ${SHOWN}; return id && id !== was ? id : null; };
    const swapped = () => { if (m.swap === undefined && next()) m.swap = performance.now() - m.t0; };
    const mo = new MutationObserver(swapped);
    mo.observe(document.body, { subtree: true, childList: true, attributes: true, attributeFilter: ['class', 'data-ask'] });
    const takes = () => {
      const id = next();
      if (m.press !== undefined || !id) return;
      const pri = ${PRIMARY};
      const now = performance.now();
      if (pri && !pri.disabled && window.__pillFocus.pressCounts('ask:' + id, now)) m.press = now - m.t0;
    };
    const poll = setInterval(takes, 4);
    const end = (took) => { clearInterval(poll); mo.disconnect(); window.__took = took; };
    let painted = false;
    const look = () => {
      const now = performance.now();
      const id = next();
      if (id) {
        swapped();
        if (!painted) {
          painted = true;
          const c = new MessageChannel();
          c.port1.onmessage = () => (m.paint = performance.now() - m.t0);
          c.port2.postMessage(0);
        }
        const words = document.querySelector('.main.akv[data-ask] .akv-a > .akv-b');
        if (m.read === undefined && words && seen(words) >= 0.9) m.read = now - m.t0;
        takes();
      }
      if (now - m.t0 > 15000) return end({ timeout: true, ...m });
      if (m.paint !== undefined && m.read !== undefined && (m.press !== undefined || window.__swapOnly)) return end({ to: id, heard: m.heard, swap: m.swap, paint: m.paint, read: m.read, press: m.press });
      requestAnimationFrame(look);
    };
    requestAnimationFrame(look);
  };
  for (const t of ['pointerup', 'keydown']) window.addEventListener(t, from, { capture: true, once: true });
  return was;
})()`;
/** `swapOnly`: the next takes no press until something is typed in it (a secret), so none is waited for. */
export async function timed(app, act, { swapOnly = false } = {}) {
  await app.run(`window.__swapOnly = ${swapOnly}`);
  await app.run(ARM);
  await act();
  await app.until(`!!window.__took`, 20_000);
  return app.run(`window.__took`);
}
/**
 * What the machine itself takes: a press on a button of the page's own that changes one word, from the press's event to
 * the frame that shows it painted, by the same clock as `ARM`'s `paint`. No answer can be shown sooner than this.
 */
export async function floor(app) {
  await app.run(`(() => {
    const b = document.createElement('button');
    Object.assign(b, { id: 'bench-floor', textContent: 'one' }).style.cssText = 'position:fixed;left:4px;bottom:4px;z-index:2147483647';
    window.__took = null;
    b.addEventListener('pointerup', (e) => {
      b.textContent = 'two';
      requestAnimationFrame(() => {
        const c = new MessageChannel();
        c.port1.onmessage = () => (window.__took = { paint: performance.now() - e.timeStamp });
        c.port2.postMessage(0);
      });
    });
    document.body.append(b);
    return true;
  })()`);
  await clickAt(app, `document.querySelector('#bench-floor')`);
  await app.until(`!!window.__took`, 20_000);
  return app.run(`(document.querySelector('#bench-floor').remove(), window.__took)`);
}
export const pageErrors = (app) => app.said.filter((s) => s.level === "error" && !/favicon|ERR_|net::|^\[network\]/i.test(s.text)).map((s) => s.text.slice(0, 300));
export const stateOf = (app, id) => rows(app.hub, id.startsWith("irq_") ? "integration_access_request" : "ask").find((a) => a.id === id)?.state;
export async function waitState(app, id, state, ms = 20_000) {
  for (const end = Date.now() + ms; Date.now() < end; await sleep(150)) if (stateOf(app, id) === state) return;
  throw new Error(`${id} never ${state}: ${stateOf(app, id)}`);
}
