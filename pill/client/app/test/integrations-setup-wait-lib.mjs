// A tool's first install on a machine, held as long as a test wants, for its browser test and pictures
// (integrations-setup-wait-e2e.test.mjs, integrations-setup-wait-shots.mjs): every way in, how each is started, what
// its sheet may not say while the tool is still on its way, and what it says once it is there.

import { execFileSync } from "node:child_process";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { OS_AS, STUB } from "./integrations-stand-in.mjs";

const here = dirname(fileURLToPath(import.meta.url));
const HUB = resolve(here, "../../../target/release/pill-hub");
const J = JSON.stringify;
export const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

/**
 * The answers to the commands in `__held` (names) are kept from the page until `__release()`: the real hub and machine
 * have answered, and the page has not heard. `__heldSent` counts the ones sent. Those in `__unsent` never leave the page
 * until then: for one whose rows would come of it before its answer (a harness added). `__catalogIn`: the hub's catalog
 * has answered (`telegramSheet`).
 */
export const HOLD = `(() => {
  const held = (globalThis.__held = new Set());
  const ids = new Set();
  let queue = [];
  const unsent = (globalThis.__unsent = new Set());
  globalThis.__heldSent = 0;
  globalThis.__release = () => { held.clear(); unsent.clear(); ids.clear(); const q = queue; queue = []; q.forEach((f) => f()); return q.length; };
  const wrap = (fn, self) => (ev) => {
    const id = ev.data?.op === "answer" ? ev.data.answer?.id : undefined;
    if (id !== undefined && ids.has(id)) return void queue.push(() => fn.call(self, ev));
    return fn.call(self, ev);
  };
  const Real = globalThis.Worker;
  const catalog = new Set();
  globalThis.__catalogIn = false;
  globalThis.Worker = class extends Real {
    constructor(...args) {
      super(...args);
      super.addEventListener("message", ({ data }) => data?.op === "reply" && !data.failed && catalog.has(data.req) && setTimeout(() => (globalThis.__catalogIn = true)));
    }
    postMessage(m, ...rest) {
      if (m?.req !== undefined && m.ask?.name === "integration.catalog") catalog.add(m.req);
      if (m?.op === "cmd" && unsent.has(m.name)) return void (globalThis.__heldSent++, queue.push(() => super.postMessage(m, ...rest)));
      if (m?.op === "cmd" && held.has(m.name)) (ids.add(m.id), globalThis.__heldSent++);
      return super.postMessage(m, ...rest);
    }
    addEventListener(type, fn, ...rest) { return super.addEventListener(type, type === "message" && typeof fn === "function" ? wrap(fn, this) : fn, ...rest); }
    set onmessage(fn) { super.onmessage = typeof fn === "function" ? wrap(fn, this) : fn; }
    get onmessage() { return super.onmessage; }
  };
})();`;

/**
 * Every state the sheet is drawn in, as it is drawn: `__seen` holds `{ t, text, setup, plate, title, tall }`, one for each
 * change (what a member could have read, a frame or a minute). Empty it to begin again.
 */
export const RECORD = `(() => {
  globalThis.__seen = [];
  const look = () => {
    const s = [...document.querySelectorAll('.u-sheet')].at(-1);
    const now = { text: s ? s.innerText.replace(/\\s+/g, ' ') : null, setup: !!s?.querySelector('.u-setup'), plate: !!s?.querySelector('.um-int-qr-loading, .um-int-qr'), title: s?.querySelector('.u-setup-t')?.textContent ?? '', tall: Math.round(s?.querySelector('.u-sheet-in')?.offsetHeight ?? s?.offsetHeight ?? 0) };
    const last = globalThis.__seen.at(-1);
    if (last && last.text === now.text && last.setup === now.setup && last.plate === now.plate) return;
    globalThis.__seen.push({ t: Date.now(), ...now });
  };
  const start = () => new MutationObserver(look).observe(document.body, { childList: true, subtree: true, characterData: true, attributes: true, attributeFilter: ['hidden'] });
  document.body ? start() : addEventListener('DOMContentLoaded', start);
})();`;

/**
 * A machine's live sign-in, for a kind whose code the test hands over: `__live.parsed` is what it has shown so far (the
 * hub's words: `device_code`, `verification_uri`, `expires_in_secs`), `__live.started` when each one began. It runs until
 * the page calls it off. Added after `STUB`.
 */
export const LIVE = `(() => {
  const live = (globalThis.__live = { parsed: {}, started: [] });
  const Real = globalThis.Worker;
  globalThis.Worker = class extends Real {
    postMessage(m, ...rest) {
      const step = m?.op === "cmd" ? /^integration[.]owner_step_(start|poll|cancel)$/.exec(m.name)?.[1] : undefined;
      if (!step) return super.postMessage(m, ...rest);
      if (step === "start") live.started.push(Date.now());
      const id = "live-" + live.started.length;
      const output = () => step === "start" ? { kind: "integration_owner_step_started", session_id: id } : step === "cancel" ? { kind: "integration_owner_step_cancelled", session_id: m.args.session_id, cancelled: true } : { kind: "integration_owner_step_events", session_id: m.args.session_id, state: "running", seq: 1, parsed: live.parsed };
      setTimeout(() => this.dispatchEvent(new MessageEvent("message", { data: { op: "answer", answer: { id: m.id, ok: true, rev: 0, output: output() } } })), step === "poll" ? 200 : 40);
    }
  };
})();`;

/** `__long`, where it is set: how long the page's 45s waits take instead (`LONG_WAIT_MS`, `INSTALL_LONG_MS`). */
export const SHORT = `(() => {
  const real = globalThis.setTimeout;
  globalThis.__long = 0;
  globalThis.setTimeout = (fn, ms, ...args) => real(fn, ms === 45000 && globalThis.__long ? globalThis.__long : ms, ...args);
})();`;

/** `__beat()`: every machine's heartbeat comes, as the hub sends it (a new health row, `beat_at` moved). False: no row to send yet. */
export const BEAT = `(() => {
  const subs = new Set();
  let from, last, rev = 0;
  const note = (sub, what) => what?.row?.kind === "health" && subs.add(sub);
  globalThis.__beat = () => {
    if (!last?.value?.places?.length) return false;
    last = { ...last, value: { ...last.value, places: last.value.places.map((p) => ({ ...p, beat_at: Date.now() })) } };
    from.dispatchEvent(new MessageEvent("message", { data: { op: "values", values: [...subs].map((sub) => ({ ...last, sub })), rev } }));
    return true;
  };
  const Real = globalThis.Worker;
  globalThis.Worker = class extends Real {
    constructor(...args) {
      super(...args);
      this.addEventListener("message", ({ data, isTrusted }) => {
        if (!isTrusted || data?.op !== "values") return;
        rev = data.rev;
        for (const v of data.values) if (subs.has(v.sub) && v.value) [from, last] = [this, v];
      });
    }
    postMessage(m, ...rest) {
      if (m?.op === "sub") note(m.sub, m.what);
      if (m?.op === "subs") for (const s of m.subs ?? []) note(s.sub, s.what);
      return super.postMessage(m, ...rest);
    }
  };
})();`;

/** What only a tool that is there can lead to: none of it is said while it is on its way. */
export const TOO_SOON = /Getting a |Generating QR|Scan with|Waiting for (?:you|code|scan|sign-in page|approval)|Testing (?:the|your|with|it)|Reading your sign-in|Syncing your|not handed|Asking for a code|New code|Link Desktop Device|Linked Devices|Paste the link|turn on its connection/;
/** What only a slow install says. */
export const MINUTES = /few minutes/;

/**
 * Each way in that puts a tool on a machine: `press`, what begins it; `name`, what is set up; `next`, what the sheet
 * says once it is there (none for one that is then done). `stops`: "Stop waiting" stands in for Cancel. Telegram's own
 * is on a real machine (integrations-telegram-live.mjs).
 */
export const KINDS = [
  { id: "helm", kind: "none", press: /^Add$/, name: "Helm" },
  { id: "whoop", kind: "oauth_pkce, run by the hub, its own MCP server", press: /^Connect WHOOP$/, name: "WHOOP", next: /Waiting for |Open WHOOP to approve\./, stops: true },
  { id: "firebase", kind: "oauth_pkce, a code pasted back", press: /^Continue in browser$/, name: "Firebase", next: /Waiting for sign-in page/, stops: true },
  { id: "zoho-cliq", kind: "oauth_pkce, run by the hub", press: /^Connect Zoho Cliq$/, name: "Zoho Cliq", next: /Waiting for |Open Zoho Cliq to approve\./, stops: true },
  { id: "github", kind: "device_code", press: /^Get a code$/, name: "GitHub", next: /Getting a code from GitHub/, stops: true },
  { id: "resend", kind: "api_key_guided", press: /^Test and connect$/, name: "Resend", next: /Testing/ },
  { id: "flighty", kind: "api_key_guided, read from an app", press: /^Connect from Flighty app$/, name: "Flighty", next: /Reading your sign-in from Flighty/ },
  { id: "bitwarden", kind: "session_vault", press: /^Sign in$/, name: "Bitwarden", next: /Testing/ },
  { id: "uber", kind: "browser_session, its companion", press: /^Add Web Browser$/, name: "Web Browser", next: /Added/ },
  { id: "wacli", kind: "qr_code", press: /^Show a QR code$/, name: "WhatsApp", next: /Generating QR code/, stops: true },
  { id: "dia", kind: "local_permission", press: /^Install & check$/, name: "Dia", missing: true, next: /Allowed|Not allowed yet|Unchecked|Checking/ },
  { id: "your-browser", kind: "extension_pair", press: /^Continue$/, name: "BrowserSkill", next: /turn on its connection/ },
];

export const cmd = (hub, name, args) => {
  try {
    return JSON.parse(execFileSync(HUB, ["cmd", name, J(args), "--data", hub], { stdio: ["ignore", "pipe", "pipe"] }).toString());
  } catch (e) {
    return JSON.parse(String(e.stdout || "{}") || "{}");
  }
};
export const rows = (hub, kind) => JSON.parse(execFileSync(HUB, ["get", "rows", J({ kind }), "--data", hub]).toString()).result.map((r) => r.row);
/** A machine the sheets can put a tool on. */
export const studioOf = (hub) => {
  const nodes = rows(hub, "node").filter((n) => !n.revoked && !n.sandbox);
  return nodes.find((n) => /studio/i.test(String(n.name))) ?? nodes[0];
};
/** What a sheet left on the hub for `id`: none, once it was called off. */
export const left = (hub, id) => [...rows(hub, "integration_profile"), ...rows(hub, "integration_connection")].filter((r) => r.integration_id === id);
export function unseed(hub, id) {
  for (const p of rows(hub, "integration_profile").filter((p) => p.integration_id === id)) cmd(hub, "integration.profile_remove", { profile: p.id });
  for (const c of rows(hub, "integration_connection").filter((c) => c.integration_id === id)) cmd(hub, "integration.disconnect", { connection: c.id });
}

/** Puts the stand-in machine (a Mac, the page on it), the recorder and `more` in the page; `load` opens the app on them. */
export async function standIn(app, more = []) {
  const studio = studioOf(app.hub);
  for (const source of [STUB({ here: studio.id }), OS_AS, RECORD, ...more]) await app.send("Page.addScriptToEvaluateOnNewDocument", { source });
  return studio;
}
export async function load(app, mode = "ink", hash = "") {
  await app.run(`(localStorage.setItem("stand-in-os", "macOS"), true)`).catch(() => {});
  await app.send("Page.navigate", { url: "about:blank" });
  await sleep(200);
  await app.send("Page.navigate", { url: `http://127.0.0.1:${app.port}/${mode === "paper" ? "?mode=paper" : ""}#/${hash}` });
  await app.until(`typeof __pill !== 'undefined' && !!document.querySelector('.col') && document.documentElement.dataset.mode === ${J(mode)}`, 30_000);
  await sleep(500);
}

/**
 * Telegram's sheet by `open` (integrations-telegram-live.mjs `openSheet`), once the hub's catalog has answered: until then
 * the app draws Telegram with its one way from before (a pasted session string), and a sheet keeps the ways it opened with.
 * The page asks for the catalog, so it is gone to first. For a page with `HOLD`.
 */
export async function telegramSheet(app, open, more) {
  await app.run(`(__pill.go({ project: null, screen: { kind: "settings-page", area: "integrations", path: ["telegram"] } }), true)`);
  await app.until("globalThis.__catalogIn === true", 60_000);
  await open(app, more);
}

export const SHEET = `[...document.querySelectorAll('.u-sheet')].at(-1)`;
export const words = (app) => app.run(`(${SHEET}?.innerText ?? '').replace(/\\s+/g, ' ')`);

/** The middle of the last enabled button of the foot whose words match, where a press would land on it; else null. */
export const button = (app, re) =>
  app.run(`(() => {
    const re = new RegExp(${J(re.source)});
    const b = [...(${SHEET}?.querySelectorAll('.u-sheet-f button') ?? [])].filter((b) => b.getClientRects().length && !b.disabled && re.test((b.textContent || '').trim())).at(-1);
    if (!b) return null;
    const r = b.getBoundingClientRect();
    const at = { x: r.left + r.width / 2, y: r.top + r.height / 2 };
    return b.contains(document.elementFromPoint(at.x, at.y)) ? at : null;
  })()`);
const spot = async (app, re, ms) => {
  let at = null;
  for (let i = 0; i < ms / 100 && !(at = await button(app, re)); i++) await sleep(100);
  if (!at) throw new Error(`no ${re} to press: ${await words(app)}`);
  return at;
};
const click = async (app, at, clickCount = 1) => {
  for (const type of ["mouseMoved", "mousePressed", "mouseReleased"]) await app.send("Input.dispatchMouseEvent", { type, x: at.x, y: at.y, button: "left", clickCount: type === "mouseMoved" ? 0 : clickCount });
};
/** These do nothing for 500ms after the primary, as the other half of a double press: a member's comes later. */
export async function press(app, re, ms = 10_000) {
  if (["^Stop waiting$", "^Cancel$", "^Done$", "^Set access$"].includes(re.source)) await sleep(600);
  await click(app, await spot(app, re, ms));
}
/** A double press on one spot, 150ms between its halves: what the second half lands on: a button's words, "outside", or "" for the sheet. */
export async function pressTwice(app, re, ms = 10_000) {
  const at = await spot(app, re, ms);
  await click(app, at);
  await sleep(150);
  const under = await app.run(`(() => {
    const el = document.elementFromPoint(${at.x}, ${at.y})?.closest('button, .u-sheet-in');
    return !el ? 'outside' : el.matches('button') ? el.textContent.trim() : '';
  })()`);
  await click(app, at, 2);
  return under;
}

/**
 * A double press on one spot, 150ms between its halves, the page held up for `freeze` ms from the first: the second is
 * heard only after. `on` as `pressTwice` says it; `made` and `heard`, ms between the two by when they were made (the
 * events' own times) and by when the page came to them.
 */
export async function pressTwiceHeldUp(app, re, freeze = 800, ms = 10_000) {
  const at = await spot(app, re, ms);
  await app.run(`(() => {
    globalThis.__twiceOff?.abort();
    const off = (globalThis.__twiceOff = new AbortController());
    const said = (globalThis.__twice = []);
    const note = (e) => {
      const el = e.target.closest?.('button, .u-sheet-in');
      said.push({ type: e.type, made: e.timeStamp, heard: performance.now(), on: !el ? 'outside' : el.matches('button') ? el.textContent.trim() : '' });
    };
    for (const type of ['pointerdown', 'click']) addEventListener(type, note, { capture: true, signal: off.signal });
    // Last of all to hear the first click: the sheet has begun, and is drawn so, by then.
    addEventListener('click', () => { const until = performance.now() + ${freeze}; while (performance.now() < until); }, { once: true, signal: off.signal });
    return true;
  })()`);
  const send = (type, clickCount) => app.send("Input.dispatchMouseEvent", { type, x: at.x, y: at.y, button: "left", clickCount });
  await send("mouseMoved", 0);
  await send("mousePressed", 1);
  // Not waited for: the page answers none of these until it is let go.
  const sent = [send("mouseReleased", 1)];
  await sleep(150);
  sent.push(send("mousePressed", 2), send("mouseReleased", 2));
  await Promise.all(sent);
  const all = await app.run(`(__twiceOff.abort(), __twice)`);
  const first = all.find((e) => e.type === "click");
  const second = all.filter((e) => e.type === "pointerdown")[1];
  if (!first || !second) throw new Error(`two presses: ${J(all)}`);
  return { on: second.on, made: Math.round(all.at(-1).made - first.made), heard: Math.round(second.heard - first.heard) };
}

/**
 * Presses the foot's `re` and then, as soon as `next` stands there, `next` itself (`there`), or the same spot again. `on`
 * as `pressTwice` says it; `made`, ms between the two by the events' own times.
 */
export async function pressThenNext(app, re, next, there, ms = 10_000) {
  const at = await spot(app, re, ms);
  await app.run(`(() => {
    globalThis.__thenOff?.abort();
    const off = (globalThis.__thenOff = new AbortController());
    const said = (globalThis.__then = []);
    const note = (e) => {
      const el = e.target.closest?.('button, .u-sheet-in');
      said.push({ type: e.type, made: e.timeStamp, on: !el ? 'outside' : el.matches('button') ? el.textContent.trim() : '' });
    };
    for (const type of ['pointerdown', 'click']) addEventListener(type, note, { capture: true, signal: off.signal });
    return true;
  })()`);
  await click(app, at);
  let to = null;
  for (const until = Date.now() + 2000; Date.now() < until && !(to = await button(app, next)); ) await sleep(10);
  if (!to) throw new Error(`no ${next} after ${re}: ${await words(app)}`);
  await click(app, there ? to : at, there ? 1 : 2);
  const all = await app.run(`(__thenOff.abort(), __then)`);
  const first = all.find((e) => e.type === "click");
  const second = all.filter((e) => e.type === "pointerdown")[1];
  if (!first || !second) throw new Error(`two presses: ${J(all)}`);
  return { on: second.on, made: Math.round(all.at(-1).made - first.made) };
}

/**
 * Presses outside the sheet and then, as soon as `next` stands in the foot, the same spot again. `on` as `pressTwice` says
 * it; `made`, ms from the start of the first to the end of the second by the events' own times. Or, no `next`, once.
 */
export async function pressOutside(app, next, ms = 10_000) {
  const at = await app.run(`(() => {
    const at = { x: Math.round(innerWidth / 2), y: 12 };
    const el = document.elementFromPoint(at.x, at.y);
    globalThis.__thenOff?.abort();
    const off = (globalThis.__thenOff = new AbortController());
    const said = (globalThis.__then = []);
    const note = (e) => {
      const el = e.target.closest?.('button, .u-sheet-in');
      said.push({ type: e.type, made: e.timeStamp, on: !el ? 'outside' : el.matches('button') ? el.textContent.trim() : '' });
    };
    for (const type of ['pointerdown', 'click']) addEventListener(type, note, { capture: true, signal: off.signal });
    return el && !el.closest('.u-sheet-in') ? at : null;
  })()`);
  if (!at) throw new Error(`nowhere outside the sheet to press: ${await words(app)}`);
  await click(app, at);
  if (!next) return null;
  let to = null;
  for (const until = Date.now() + ms; Date.now() < until && !(to = await button(app, next)); ) await sleep(10);
  if (!to) throw new Error(`no ${next} after a press outside: ${await words(app)}`);
  await click(app, at, 2);
  const all = await app.run(`(__thenOff.abort(), __then)`);
  const downs = all.filter((e) => e.type === "pointerdown");
  if (downs.length !== 2) throw new Error(`two presses: ${J(all)}`);
  return { on: downs[1].on, made: Math.round(all.at(-1).made - downs[0].made) };
}

/**
 * Enter in the sheet's first field and then, as soon as `next` stands in the foot, `next` itself (`there`), or Enter again
 * wherever the focus is by then. `on` and `made` as `pressThenNext` says them. `named`: Enter again only once the last
 * step has put the focus in its name's field, as it does but on a phone. Sooner, it lands on the sheet, where it does
 * nothing whatever the sheet makes of a double press.
 */
export async function enterThenNext(app, next, there, { named = false, ms = 10_000 } = {}) {
  const begun = await app.run(`(() => {
    const el = [...(${SHEET}?.querySelectorAll('input.u-input') ?? [])].find((el) => el.getClientRects().length && !el.disabled && !el.readOnly);
    el?.focus();
    globalThis.__thenOff?.abort();
    const off = (globalThis.__thenOff = new AbortController());
    const said = (globalThis.__then = []);
    const note = (e) => {
      if (e.type === 'keydown' && e.key !== 'Enter') return;
      const el = e.target.closest?.('button, input, .u-sheet-in');
      said.push({ type: e.type, made: e.timeStamp, on: !el ? 'outside' : el.matches('button') ? el.textContent.trim() : el.matches('input') ? 'a field' : '' });
    };
    for (const type of ['keydown', 'click']) addEventListener(type, note, { capture: true, signal: off.signal });
    return !!el && document.activeElement === el;
  })()`);
  if (!begun) throw new Error(`no field to press Enter in: ${await words(app)}`);
  const enter = async () => {
    const k = { key: "Enter", code: "Enter", windowsVirtualKeyCode: 13, nativeVirtualKeyCode: 13 };
    await app.send("Input.dispatchKeyEvent", { type: "keyDown", ...k, text: "\r" });
    await app.send("Input.dispatchKeyEvent", { type: "keyUp", ...k });
  };
  await enter();
  let to = null;
  for (const until = Date.now() + ms; Date.now() < until && !(to = await button(app, next)); ) await sleep(10);
  if (!to) throw new Error(`no ${next} after Enter: ${await words(app)}`);
  if (named) await app.until(`(() => { const el = document.activeElement; return !!el?.matches('input[maxlength="40"]') && !!${SHEET}?.contains(el); })()`, ms);
  await (there ? click(app, to) : enter());
  const all = await app.run(`(__thenOff.abort(), __then)`);
  const second = there ? all.find((e) => e.type === "click") : all.filter((e) => e.type === "keydown")[1];
  if (all[0]?.type !== "keydown" || !second) throw new Error(`Enter, then another press: ${J(all)}`);
  return { on: second.on, made: Math.round(second.made - all[0].made) };
}

/** The sheet of `k` on `node`, what it asks for typed in, up to the press that begins it. */
export async function openKind(app, k, node) {
  if (k.id === "uber") unseed(app.hub, "agent-browser");
  await app.run(`(globalThis.__wbFail = ${J(k.missing ? { "integration.owner_step": `${k.id} is not installed on this machine` } : {})}, true)`);
  await app.run(`(__pill.go({ project: null, screen: { kind: "settings-page", area: "integrations", path: [${J(k.id)}] } }), true)`);
  await app.until(`!!document.querySelector('.us-page #us-t')?.textContent`, 20_000);
  await sleep(300);
  await app.run(`(__pill.integrations.openSetup(${J({ integration: k.id, node })}), true)`);
  await app.until(`!!${SHEET}`, 10_000);
  await sleep(500);
  await fill(app, k);
}
/** Types what the sheet of `k` asks for: an address where one is shown as the example, else the sheet refuses it. */
export async function fill(app, k) {
  const boxes = await app.run(`${SHEET}.querySelectorAll('input.u-input, textarea.um-secret-in').length`);
  for (let i = 0; i < boxes; i++) {
    const text = await app.run(`(() => {
      const el = ${SHEET}.querySelectorAll('input.u-input, textarea.um-secret-in')[${i}];
      if (!el || !el.getClientRects().length || el.disabled || el.readOnly) return '';
      const label = (el.closest('.u-field, .um-secret, .um-int-f')?.innerText ?? '') + (el.getAttribute('aria-label') ?? '');
      if (/optional/i.test(label)) return '';
      el.focus();
      el.select?.();
      return el.tagName === 'TEXTAREA' ? ${J(k.id === "resend" ? `re_${"e2e0".repeat(8)}` : "e2e-secret-0123456789")} : (el.placeholder || '').includes('@') ? 'e2e@example.com' : ${J(k.id === "zoho-cliq" ? `1000.${"E2E0".repeat(7)}` : "e2e-client-id")};
    })()`);
    if (text) await app.send("Input.insertText", { text });
  }
  await sleep(200);
}
/** Where the wait stands in its sheet: whether all of it is in the body's view, and whether the body scrolls at all. */
export const waitAt = (app) =>
  app.run(`(() => {
    const wait = ${SHEET}?.querySelector('.u-setup');
    const body = wait?.closest('.u-sheet-b');
    if (!body) return null;
    const w = wait.getBoundingClientRect(), b = body.getBoundingClientRect();
    return { inView: w.top >= b.top - 0.5 && w.bottom <= b.bottom + 0.5, scrolls: body.scrollHeight > body.clientHeight + 1, top: Math.round(body.scrollTop), under: Math.round(b.bottom - w.bottom) };
  })()`);
export async function closeSheet(app) {
  await app.run(`(${SHEET}?.querySelector('.u-sheet-x')?.click(), true)`);
  await app.until(`!${SHEET}`, 5000).catch(() => {});
  await sleep(300);
}
