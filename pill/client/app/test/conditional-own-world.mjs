// What the tests and the shots of a conditional part with its own controls share (`asks-conditional-own.test.mjs`,
// `asks-conditional-own-shots.mjs`): the ask itself (a choice, and a secret of two fields asked only on one of its
// options), raised on a real hub, and the page driven as a person drives it. Sample values are put together when they
// run, so no file here holds a string a scanner for leaked keys would match.

import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";

const HUB = resolve(dirname(fileURLToPath(import.meta.url)), "../../../target/release/pill-hub");
export const J = JSON.stringify;
export const rows = (hub, kind) => JSON.parse(execFileSync(HUB, ["get", "rows", J({ kind }), "--data", hub]).toString()).result.map((r) => r.row);
export const cmd = (hub, name, args) => {
  try {
    return JSON.parse(execFileSync(HUB, ["cmd", name, J(args), "--data", hub], { stdio: ["ignore", "pipe", "pipe"] }).toString());
  } catch (e) {
    return { ok: false, said: `${e.stdout ?? ""}${e.stderr ?? ""}`.slice(0, 1500) };
  }
};
export const keep = (hub, name, value) => execFileSync(HUB, ["secret", name, "--data", hub], { input: value, stdio: ["pipe", "ignore", "pipe"] });
export const askRow = (hub, id) => rows(hub, "ask").find((a) => a.id === id);
export const partOf = (hub, ask, part) => askRow(hub, ask)?.parts.find((p) => p.id === part);
export const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
export const waitFor = async (what, get, ms = 20_000) => {
  const end = Date.now() + ms;
  for (;;) {
    const v = get();
    if (v) return v;
    if (Date.now() > end) throw new Error(`timed out: ${what}`);
    await sleep(120);
  }
};

export const COMMENT = "Drop BYO override, built in app";
export const API_ID = ["1234", "5678"].join("");
export const API_HASH = ["sample", "not", "a", "real", "hash", "42"].join("-");
const CHOICE = {
  id: "p1",
  kind: "choice",
  question: "How should Telegram sign in?",
  options: [
    { id: "app", label: "Built into the app", consequence: "One key for every member, kept on your hub." },
    { id: "byo_only", label: "Bring your own only", consequence: "Each member makes a key of their own first." },
  ],
  recommended: "app",
};
export const WHEN = { selected: { part: "p1", option: "app" } };
export const secretPart = (name, over = {}) => ({
  id: "p2",
  kind: "secret",
  secret_kind: "custom",
  name,
  label: "Telegram app",
  what: "The Telegram app's ID and hash",
  service: "Telegram",
  fields: [
    { key: "api_id", label: "App ID" },
    { key: "api_hash", label: "App hash", input: "secret" },
  ],
  required: false,
  when: WHEN,
  ...over,
});
/** An ask raised in `thread`, its id: the choice first, then `more`. */
export function raise(hub, thread, title, more) {
  const out = cmd(hub, "ask.raise", { thread, title, context: "Members connect Telegram from Settings. The app needs one key pair, or each member brings their own.", parts: [CHOICE, ...more] });
  assert.ok(out.ok !== false, J(out).slice(0, 900));
  // The one just raised: an earlier one of the same title (a frame's before this) is answered by then.
  const id = rows(hub, "ask").filter((a) => a.title === title && a.state === "open").at(-1)?.id;
  assert.ok(id, `${title} raised`);
  return id;
}

export const view = (id) => `document.querySelector(${J(`.main.akv[data-ask="${id}"]`)})`;
export const part = (id, pid) => `${view(id)}?.querySelector(${J(`.akv-pt[data-part="${pid}"]`)})`;
/** The ask opened on its own page, its follow-up drawn. */
export async function open(app, id, ready = `!!${part(id, "p2")}`) {
  await app.run(`__pill.go({ project: null, screen: { kind: "needs", ask: ${J(id)} } }); true`);
  await app.until(`${view(id)}?.getAttribute('aria-busy') !== 'true' && ${ready}`, 30_000);
}
/** Typed as a person types: the field focused, the words put in. */
export async function typeIn(app, el, text) {
  await app.run(`(() => { const f = ${el}; f.scrollIntoView({ block: 'center' }); f.focus(); return true; })()`);
  await app.send("Input.insertText", { text });
}
export const comment = (id) => `${part(id, "p1")}.querySelector('.akf textarea')`;
/** Written as a member writes it: with several questions, a comment is one line to press before there is a field. */
export async function writeComment(app, id, text) {
  await app.run(`(${part(id, "p1")}.querySelector('.abn-cm')?.click(), true)`);
  await typeIn(app, comment(id), text);
}
export const field = (root, key) => `${root}?.querySelector(${J(`.vf-f[data-key="${key}"] :is(input, textarea)`)})`;
/** Whether a secret of the kind these asks want is saved on the hub: from then on another offers From vault or New value. */
const oneSaved = (hub) => rows(hub, "ask").some((a) => a.parts.some((p) => p.spec.kind === "secret" && p.spec.secret_kind === "custom" && p.answer?.value?.kind === "given"));
/**
 * With one saved, a secret opens on From vault, its fields hidden, and what is typed in them is never sent. So New value is
 * picked first, as a person would; from then on the part never switches by itself.
 */
async function newValue(app, root) {
  const seg = `[...(${root}?.querySelectorAll('.um-secret-seg [data-slot=segmented-control-item]') ?? [])].find((b) => b.textContent.trim() === 'New value')`;
  await app.until(`!!${seg}`, 20_000);
  await press(app, seg);
  await app.until(`${root}?.querySelector('.um-secret')?.dataset.mode === 'paste' && !!${field(root, "api_id")}?.getClientRects().length`, 10_000);
}
export async function fillSecret(app, root) {
  if (oneSaved(app.hub)) await newValue(app, root);
  await typeIn(app, field(root, "api_id"), API_ID);
  await typeIn(app, field(root, "api_hash"), API_HASH);
}
export const values = (app, root) => app.run(`[${field(root, "api_id")}?.value ?? null, ${field(root, "api_hash")}?.value ?? null]`);
export const press = (app, el) => app.run(`(() => { const b = ${el}; if (!b) throw new Error('no such button'); b.click(); return true; })()`);
export const save = (root) => `${root}?.querySelector('.um-secret-bar .u-btn.pri')`;
export const sent = (root) => `!!${root}?.querySelector('.um-secret[data-mode=sealed]')`;
export const errOf = (root) => `(${root}?.querySelector('.um-secret-err:not([hidden])')?.textContent.trim() ?? '')`;
export const pick = (app, id, label) => app.run(`(() => { [...${part(id, "p1")}.querySelectorAll('.aop-o')].find((o) => o.textContent.includes(${J(label)})).querySelector('input').click(); return true; })()`);
export const barSend = (id) => `${view(id)}?.querySelector('.akb .btn.pri')`;
/**
 * Makes the page's copy of an ask lag behind the hub, as when an answer given on another device is a moment away: while
 * `window.__behind`, `p1` reads as not answered in every row the copy gives; and an ask in `window.__held` stays the row kept
 * there. `__hear()` ends it, as the news coming in does. What the hub's record says is never touched.
 */
export const lag = `(() => { const t = __pill.the(); if (t.__lag) return true; t.__lag = true; const was = new WeakMap(); const seen = new Set(); const old = (k, r) => { if (k !== 'ask' || !r) return r; if (window.__held?.id === r.id) return window.__held; if (!window.__behind) return r; if (!was.has(r)) was.set(r, { ...r, parts: r.parts.map((p) => (p.id === 'p1' ? { ...p, answer: null } : p)) }); return was.get(r); }; const row = t.row.bind(t); t.row = (k, id) => old(k, row(k, id)); const watch = t.watchRow.bind(t); t.watchRow = (k, id, fn) => { const w = {}; seen.add(w); const stop = watch(k, id, (r, pending) => { w.tell = () => fn(old(k, r), pending); w.tell(); }); return () => { seen.delete(w); stop(); }; }; window.__hear = () => { window.__behind = false; window.__held = null; for (const w of [...seen]) w.tell?.(); return true; }; return true; })()`;
/** The next read of `id`'s record never comes back (`window.__hung` once it is asked for): a line that is up and slow. */
export const hang = (id) => `(() => { const t = __pill.the(); const r = t.read; window.__hung = false; t.read = (n, a) => { if (n !== 'record.rows' || a?.id !== ${J(id)}) return r(n, a); t.read = r; window.__hung = true; return new Promise(() => {}); }; return true; })()`;
/** The ask opened as its row in the Inbox's list opens it, so an answer moves on to the next one. */
export async function fromList(app, id, ready = `!!${part(id, "p2")}`) {
  await app.run(`__pill.go({ project: null, screen: { kind: "needs" } }); true`);
  const row = `document.querySelector(${J(`.main.akn button.akr[data-ask="${id}"]`)})`;
  await app.until(`(() => { if (${row}) return true; for (const b of document.querySelectorAll('.main.akn button')) if (/^Show \\d+ more$/.test(b.textContent.trim()) || (b.getAttribute('aria-expanded') === 'false' && /locking/.test(b.textContent))) b.click(); return false; })()`, 20_000);
  await app.run(`${row}.click(); true`);
  await app.until(`__pillFocus.openedFromList() === ${J(id)} && ${ready}`, 20_000);
  // An ask that just opened takes a press only once it has been in place a moment.
  await sleep(700);
}
