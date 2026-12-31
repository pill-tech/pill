// A bare demo hub as a first run that skipped its harness leaves it: no harness, no model, no account. Read by
// project-setup-no-model.test.mjs and its pictures (project-setup-no-model-shots.mjs).

import { J, cmd, rows } from "./asks-interactive-world.mjs";
import { TEAM } from "./np-team.mjs";

export const STRIP = `document.querySelector('.cmp-model')`;
/** The setup discussion's opening, as its row in the thread; and the word in the thread's head. */
export const OPENING = `[...document.querySelectorAll('.th .sys')].find((e) => /^Project setup /.test(e.querySelector('.sys-sum')?.textContent ?? ''))`;
export const HEAD = `document.querySelector('.th .th-word')?.textContent.trim()`;
/** How the thread says it: the row's words, its icon, whether it offers to take itself off the queue, and the head's word. */
export const SAID = `(() => { const r = ${OPENING}; return { row: r?.querySelector('.sys-sum').textContent.trim() ?? null, icon: r?.querySelector('.act-i use')?.getAttribute('href') ?? null, remove: !!r?.querySelector('[aria-label="Remove from queue"]'), head: ${HEAD} ?? null, bad: document.querySelector('.th .th-word')?.hasAttribute('data-bad') ?? null }; })()`;
export const WAITING = { row: "Project setup waiting", icon: "#i-clock", remove: false, head: "Waiting for a model", bad: false };
const FIELD = `document.querySelector('.comp [contenteditable]')`;
const GUIDE = `(location.hash.startsWith('#/onboarding') || !!document.querySelector('.onbw'))`;
const SHEET = `document.querySelector('.u-sheet.np-sh')`;

/** Takes every account, model and harness off. */
export function disconnectAll(hub) {
  for (const a of rows(hub, "account")) cmd(hub, "account.remove", { account: a.name });
  for (const m of rows(hub, "model")) cmd(hub, "model.remove", { model: m.name });
  for (const h of rows(hub, "harness")) if (h.state !== "available") cmd(hub, "harness.remove", { harness: h.name });
}

/**
 * The demo's own harness, its model and the account that serves it, back as demo/run.mjs adds them. All three: a model
 * nobody chose is what new work runs on only once an account serves it (`default_runs`), so the setup waits till then.
 */
export function connectAgain(hub) {
  cmd(hub, "harness.add", { name: "antigravity", version: "1" });
  if (!rows(hub, "model").some((m) => m.name === "Gemini 3 Pro")) cmd(hub, "model.add", { name: "Gemini 3 Pro", names: { harnesses: [{ harness: "antigravity", name: "gemini-3-pro" }] } });
  cmd(hub, "account.add", { name: "Antigravity", provider: "google-antigravity", kind: "sign_in", plan: "Pro", format: "gemini", address: "https://daily-cloudcode-pa.googleapis.com", models: { "Gemini 3 Pro": "" }, serves: { kind: "any" } });
}

/**
 * The app opened at `query` on a hub with nothing connected, past its setup guide: it opens by itself on a first run
 * (`shouldAutoOpenOnboarding`) and is closed as Later closes it, so it never comes over what is open (K18).
 */
export async function openPastGuide(app, query = "") {
  await app.run(`(window.__before = true)`);
  await app.send("Page.navigate", { url: `http://127.0.0.1:${app.port}/${query}` });
  await app.until(`!window.__before && typeof __pill !== 'undefined' && __pill.the().status.caughtUp && !!window.__pillNewProject && (${GUIDE} || localStorage.getItem('pill.welcome-seen') === '1')`, 60_000);
  await app.run(`__pill.onboarding.close()`);
  await app.until(`!${GUIDE} && !document.querySelector('.scr.app.isync')`, 15_000);
}

/** New project, a name typed, Create: its setup discussion's id, once it is on screen. */
export async function createProject(app, name, before = async () => {}) {
  await app.run(`(window.__pillNewProject.open(), true)`);
  await app.until(`${TEAM} && ${SHEET}?.querySelectorAll('.np-role').length === 2`, 20_000);
  await app.run(`(() => { const i = ${SHEET}.querySelector('.np-name'); Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, 'value').set.call(i, ${J(name)}); i.dispatchEvent(new Event('input', { bubbles: true })); return true; })()`);
  await app.until(`!${SHEET}.querySelector('.np-create').disabled`, 10_000);
  await before();
  await app.run(`(${SHEET}.querySelector('.np-create').click(), true)`);
  const hash = await app.until(`!${SHEET} && /^#\\/p\\/prj_[^/]+\\/t\\/thr_[^/]+$/.test(location.hash) ? location.hash : null`, 20_000);
  return hash.split("/t/")[1];
}

/** `words` typed over the composer's and Send pressed: with a finger its button, else Enter. */
export async function pressSend(app, words, finger = false) {
  await app.run(`(${FIELD}.focus(), true)`);
  await app.send("Input.insertText", { text: words });
  if (finger) await app.run(`(document.querySelector('.comp .snd').click(), true)`);
  else await app.send("Input.dispatchKeyEvent", { type: "keyDown", key: "Enter", code: "Enter", windowsVirtualKeyCode: 13, text: "\r" });
}

/** What stands over the composer and in it: the strip's words, its buttons, the older banner, and what is typed. */
export const OVER = `(() => { const s = ${STRIP}; return { says: s?.querySelector('.cmp-model-w').textContent.trim() ?? null, buttons: s ? [...s.querySelectorAll('button')].map((b) => b.textContent.trim()) : [], banner: !!document.querySelector('.sub-setup'), typed: ${FIELD}?.textContent.trim() ?? null }; })()`;
