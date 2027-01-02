// A phone's or a tablet's page for the selection menu's tests and pictures: words selected in a thread's reply, and the
// iOS or Android app's `PillNative` as the page sees it, over the pairing the page already has.

import { readFileSync } from "node:fs";
import { join } from "node:path";
import { NOOR } from "../demo/seed.mjs";
import { rows } from "./deliverables-seed.mjs";

/** Where words are selected: the scroller, what holds the words in it, and some that are far from either end. */
const THREAD = { pane: ".th .msgs", words: ".ag p", tell: "once its gateway restarts" };
export const CHAT = { pane: ".cctr > .trx", words: ".bu", tell: "The museum opens at ten" };

/** Put before the page's own scripts: `kind` the app it runs in, `old` one from before `setSelectionActions`. Notifications
 *  were asked about already: unasked, the iOS app's own sheet for them (MobilePushPrompt.tsx) comes up by itself a moment after
 *  the page has synced, and nothing in the thread under it can be selected. */
export const nativeApp = (kind, { old = false } = {}) => `(() => {
  const heard = new Map();
  const kept = (k) => "test.vault." + k;
  window.__told = [];
  window.__fire = (event, data) => { for (const fn of heard.get(event) ?? []) fn(data); return (heard.get(event) ?? []).length; };
  const plugin = {
    vaultGet: async ({ key }) => ({ value: localStorage.getItem(kept(key)) }),
    vaultSet: async ({ key, value }) => (localStorage.setItem(kept(key), value), {}),
    vaultDelete: async ({ key }) => (localStorage.removeItem(kept(key)), {}),
    biometricsAvailable: async () => ({ kind: "none" }), pushPermission: async () => ({ state: "denied" }),
    keyboardInset: async () => ({ height: 0 }), appUrlOpen: async () => ({ url: null }),
    getPendingShare: async () => ({ share: null }), quickAnswersTake: async () => ({ answers: [] }),
    setSelectionActions: async (a) => {
      ${old ? `throw Object.assign(new Error('"PillNative.setSelectionActions()" is not implemented'), { code: "UNIMPLEMENTED" });` : `window.__told.push({ ...a, at: performance.now() }); return { supported: true };`}
    },
    addListener: (event, fn) => { heard.set(event, [...(heard.get(event) ?? []), fn]); return { remove() { heard.set(event, (heard.get(event) ?? []).filter((f) => f !== fn)); } }; },
  };
  window.Capacitor = { isNativePlatform: () => true, getPlatform: () => ${JSON.stringify(kind)}, registerPlugin: () => plugin };
})();`;

/** The page again as `script` makes it (null: a browser's own), the pairing kept; and an undo of the script. */
export async function reopen(app, script, thread) {
  const added = script ? (await app.send("Page.addScriptToEvaluateOnNewDocument", { source: script })).identifier : null;
  await app.run(`(window.__before = true, setTimeout(() => location.reload(), 0), true)`);
  await app.until(`!window.__before && typeof __pill !== 'undefined'`, 30_000);
  await openThread(app, thread);
  return () => (added ? app.send("Page.removeScriptToEvaluateOnNewDocument", { identifier: added }) : null);
}

export async function openThread(app, thread) {
  await app.until(`!!__pill.the?.()`, 30_000);
  await app.run(`__pill.go({ project: ${JSON.stringify(app.world.projects[0])}, screen: { kind: "thread", id: ${JSON.stringify(thread)} } })`);
  // The seeded reply streams in: wait for its last words, so nothing redraws under a selection.
  await app.until(`[...document.querySelectorAll('.msgs .ag p')].some((p) => p.textContent.includes('once its gateway restarts'))`, 30_000);
}

export const finger = (app, on = true) => app.send("Emulation.setTouchEmulationEnabled", on ? { enabled: true, maxTouchPoints: 5 } : { enabled: false });

/** The header's Connecting, Reconnecting or Syncing gone, and still gone a moment later: a page just opened again says one while it catches up. */
export async function calm(app) {
  for (let still = 0, end = Date.now() + 30_000; still < 4; await new Promise((r) => setTimeout(r, 250))) {
    if (Date.now() > end) throw new Error("the header still says the page is catching up");
    still = (await app.run(`[...document.querySelectorAll('.sy-st')].every((e) => e.hidden || !e.getClientRects().length)`)) ? still + 1 : 0;
  }
}

/** Fills Noor's iMessage chat past a phone's pane: a long message of hers, posted as the provider would. Her contact. */
export async function seedChat(app) {
  const atRest = async (what) => {
    for (const end = Date.now() + 120_000; ; await new Promise((r) => setTimeout(r, 500))) {
      const noor = rows(app.hub, "contact").find((c) => c.name === "Noor");
      const t = noor && rows(app.hub, "thread").find((x) => x.origin?.kind === "channel" && x.origin.contact === noor.id);
      if (t?.reply_on && !t.turn && !(t.queued ?? []).length && t.state !== "running") return noor.id;
      if (Date.now() > end) throw new Error(`Noor's thread never came to rest (${what}): ${t?.state}`);
    }
  };
  const noor = await atRest("her first message");
  const hooks = readFileSync(join(app.hub, "hooks.addr"), "utf8").trim();
  // One long message: the channel takes only a few a minute from a person.
  const text = ["Here is the weekend so far:", "Our hotel is ten minutes from the river", "Dinner on Friday is at eight", "The museum opens at ten and is quiet before noon", "Tickets are cheaper if we book online", "The tram from the airport takes half an hour", "There is a good bakery beside the hotel", "Our return flight leaves at four"].join("\n");
  const r = await fetch(`http://${hooks}/hooks/iMessage`, { method: "POST", headers: { "content-type": "application/json", "x-secret": "a-demo-webhook-secret" }, body: JSON.stringify({ type: "message", from: NOOR.address, text, id: "noor-more", at: Date.now() }) });
  if (r.status !== 200) throw new Error(`Noor's message did not go in: ${r.status}`);
  // Answered, so the chat has something under her words to scroll to.
  await new Promise((r) => setTimeout(r, 3_000));
  await atRest("the weekend");
  return noor;
}

export async function openChat(app, contact) {
  await app.run(`__pill.go({ project: null, screen: { kind: "chat", channel: "iMessage", contact: ${JSON.stringify(contact)} } })`);
  await app.until(`(() => { const b = [...document.querySelectorAll('.cctr > .trx .bu')]; const at = b.findIndex((x) => x.textContent.includes('Our return flight leaves')); return at >= 0 && at < b.length - 1; })()`, 30_000);
}

/** Opens a thread of its own, taller than a tablet's pane, with nothing asked in it (a thread with an open ask says that, never its work). */
export const WORK = { pane: ".th .msgs", words: ".ag p", tell: "Part 4:" };
export async function openTall(app) {
  const send = async (name, args) => {
    const a = await app.run(`__pill.the().send(${JSON.stringify(name)}, ${JSON.stringify(args)}).answer`);
    if (!a.ok) throw new Error(`${name}: ${JSON.stringify(a)}`);
    return a.output;
  };
  const thread = (await send("thread.create", { project: app.world.projects[0], title: "Read every part", harness: "claude-code" })).row.id;
  await app.until(`!!__pill.the().row('thread', ${JSON.stringify(thread)})`);
  await app.run(`__pill.go({ project: ${JSON.stringify(app.world.projects[0])}, screen: { kind: "thread", id: ${JSON.stringify(thread)} } })`);
  for (const n of [40, 41]) {
    await send("thread.send", { thread, text: `show me a long run of work ${n} tall` });
    await app.until(`(() => { const p = [...document.querySelectorAll('.msgs .ag p')].map((e) => e.textContent); const at = p.findIndex((t) => t.includes('Read all ${n} parts')); return at >= 0 && p.slice(at).some((t) => t.includes('Part 8:')); })()`, 60_000);
  }
  return thread;
}

/** That thread, at work for some 25 seconds. */
export async function work(app) {
  const thread = await openTall(app);
  const a = await app.run(`__pill.the().send("thread.send", { thread: ${JSON.stringify(thread)}, text: "show me live work" }).answer`);
  if (!a.ok) throw new Error(JSON.stringify(a));
  await app.until(`['tool', 'thinking'].includes(document.querySelector('.th > .desk')?.dataset.desk)`, 30_000);
}

/** Scrolls the thread to its end (`which: "end"`, where Jump to latest goes), or the reply's closing words up the pane, or down to its foot (`which: "last"`: just above the strip where a
 *  thread scrolled up fades its words out, as low as a finger can select), and waits for them to stay there: a thread opens at its end, where a phone shows none of them, and holds itself there while it loads. */
export async function bring(app, which = "first", at = THREAD) {
  const placed = `(() => {
    const pane = document.querySelector(${JSON.stringify(at.pane)});
    if (${which === "end"}) return (pane.scrollTop = pane.scrollHeight), !document.querySelector('.th .desk-dn');
    const p = [...pane.querySelectorAll(${JSON.stringify(at.words)})].findLast((e) => e.textContent.includes(${JSON.stringify(at.tell)}));
    if (!p) return (pane.scrollTop = Math.max(0, pane.scrollTop - pane.clientHeight / 2)), false;
    const [r, at] = [p.getBoundingClientRect(), pane.getBoundingClientRect()];
    const off = r.top - (${which === "last" ? "at.bottom - 56 - r.height" : "at.top + at.height * 0.35"});
    const was = pane.scrollTop;
    pane.scrollTop += off;
    return Math.abs(off) < 2 || (pane.scrollTop === was && r.top >= at.top && r.bottom <= at.bottom);
  })()`;
  // Twice running, so a pane still settling is not taken for one at rest.
  for (let still = 0, end = Date.now() + 10_000; still < 2; await new Promise((r) => setTimeout(r, 200))) {
    if (Date.now() > end) throw new Error(`the reply never came to rest (${which}): ${await app.run(`document.querySelector(${JSON.stringify(at.pane)})?.innerText.slice(0, 400)`)}`);
    still = (await app.run(placed)) ? still + 1 : 0;
  }
}

/** Selects a word of six letters or more in the reply: the first on the screen, or the last (`which: "last"`). */
export const selectWord = (which = "first", { event = "touch", at = THREAD } = {}) => `(() => {
  const pane = document.querySelector(${JSON.stringify(at.pane)}).getBoundingClientRect();
  // Not a word under the band Jump to latest stands in, where nobody sees it to select it.
  const foot = document.querySelector('.th > .desk > .desk-band.over')?.getBoundingClientRect().top ?? pane.bottom;
  const found = [];
  for (const p of document.querySelectorAll(${JSON.stringify(`${at.pane} ${at.words}`)})) {
    const walk = document.createTreeWalker(p, NodeFilter.SHOW_TEXT);
    for (let n; (n = walk.nextNode()); ) for (const m of n.textContent.matchAll(/[A-Za-z]{6,}/g)) {
      const r = document.createRange();
      r.setStart(n, m.index); r.setEnd(n, m.index + m[0].length);
      const b = r.getBoundingClientRect();
      if (b.width && b.top >= pane.top && b.bottom <= Math.min(foot, pane.bottom)) found.push(r);
    }
  }
  const r = found.at(${which === "last" ? -1 : 0});
  if (!r) return null;
  ${event ? `r.startContainer.parentElement.dispatchEvent(new PointerEvent('pointerdown', { bubbles: true, pointerType: ${JSON.stringify(event)} }));` : ""}
  const s = getSelection(); s.removeAllRanges(); s.addRange(r);
  return s.toString();
})()`;

/** The toolbar as drawn, against the words selected, the pane they are in, and what a docked one stands beside or over:
 *  Jump to latest, the band's words, and the row at the pane's foot (`card`: the composer it is in, at rest the row itself). */
export const MENU = `(() => {
  const m = document.querySelector('.slm');
  if (!m) return null;
  const box = (e) => { const r = e.getBoundingClientRect(); return { l: Math.round(r.left), t: Math.round(r.top), r: Math.round(r.right), b: Math.round(r.bottom) }; };
  const s = getSelection();
  const cs = getComputedStyle(m.firstElementChild);
  const seen = (e) => !!e.getClientRects().length && getComputedStyle(e).visibility !== 'hidden';
  const pane = document.querySelector('.th .msgs, .cctr > .trx');
  const host = pane.closest('.th, .cctr');
  const [jump, st, row] = [host.querySelector('.desk-band > .desk-dn'), host.querySelector('.desk-band > .desk-st'), host.querySelector(':scope > .cmp > .comp-rest, :scope > .cmp > .comp > .comp-bar, :scope > .ccfoot')];
  const probe = m.appendChild(document.createElement('i'));
  probe.style.background = 'var(--u-float)';
  const float = getComputedStyle(probe).backgroundColor;
  probe.remove();
  return {
    cls: m.className, box: box(m), pane: box(pane), words: s.rangeCount && !s.isCollapsed ? box(s.getRangeAt(0)) : null,
    buttons: [...m.querySelectorAll('button')].map((b) => ({ text: b.textContent.trim(), h: Math.round(b.getBoundingClientRect().height), radius: parseFloat(getComputedStyle(b).borderRadius) })),
    dock: host.dataset.selDock ?? null, jump: jump && box(jump), card: box(row?.closest('.comp') ?? host),
    status: st && { text: st.textContent.trim(), seen: seen(st) }, row: row && { box: box(row), seen: [...row.querySelectorAll(row.matches('.ccfoot') ? 'p' : 'button, .rte')].some(seen) },
    tone: cs.backgroundColor, float, bare: [...m.querySelectorAll('button')].every((b) => getComputedStyle(b).backgroundColor === 'rgba(0, 0, 0, 0)'),
    border: cs.borderTopWidth, edge: cs.borderTopColor, clip: cs.backgroundClip, shadow: cs.boxShadow, radius: parseFloat(cs.borderRadius), w: innerWidth, h: innerHeight,
  };
})()`;

/** Words selected as `bring` and `selectWord` do, and the toolbar they get, at rest: again when what loads in under them
 *  (a helper's card) moved them off where they were brought. The words and `MENU`, or a throw saying where they stood. */
export async function pick(app, which = "first", { event = "touch", at = THREAD } = {}) {
  let m;
  for (let i = 0; i < 6; i++) {
    await bring(app, which, at);
    const word = await app.run(selectWord(which, { event, at }));
    if (!word) continue;
    await app.until(`!!document.querySelector('.slm .slb') && getSelection().toString() === ${JSON.stringify(word)}`, 5_000);
    // At rest once nothing has moved for a second: a thread just opened still draws what stands under the words.
    let was = "";
    for (let still = 0, end = Date.now() + 10_000; still < 5 && Date.now() < end; await new Promise((r) => setTimeout(r, 200))) {
      m = await app.run(MENU);
      const now = JSON.stringify([m?.box, m?.words, m?.pane]);
      [still, was] = [now === was ? still + 1 : 0, now];
    }
    if (m?.words) return { word, m };
    await app.run(`(getSelection().removeAllRanges(), true)`);
    await app.until(`!document.querySelector('.slm')`, 5_000);
  }
  throw new Error(`no words that stay selected (${which}): ${JSON.stringify(m)}`);
}
