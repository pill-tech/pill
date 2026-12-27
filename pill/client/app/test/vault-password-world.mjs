// A vault with something in it, on a real hub that offers a Vault password (VP-2): a card, two logins, an API key and
// their grants, a thread that asks to use them, and one-use links as the hub mints them. Every name and number is made up.
// Used by the real-hub test (vault-password-e2e.test.mjs) and its contact sheet (vault-password-shots.mjs).

import { inflateRawSync } from "node:zlib";
import { openApp } from "./browser.mjs";
import { J, askOf, cmd, madeId, rows, sleep } from "./asks-interactive-world.mjs";

export { J, cmd, rows, sleep };
export const PASSWORD = "a long vault password";
export const NEXT = "an even longer vault password";

/** The app on a demo hub that offers a Vault password, as every hub does; `offered: false`, one told to leave it out. `features`: the parts it is told to offer by name. */
export async function vaultApp({ offered = true, features = "vault_sync_ui", signal, ...opts } = {}) {
  const had = process.env.PILL_DEMO_HUB_ENV;
  process.env.PILL_DEMO_HUB_ENV = J({ PILL_HUB_FEATURES: offered ? features : `${features},-vault_password` });
  try {
    const app = await openApp({ width: 1440, height: 900, ...opts, signal });
    // The form of a direct link dials the hub at `/`; the demo's server passes only `/feed` on to it.
    await app.send("Page.addScriptToEvaluateOnNewDocument", { source: DIAL });
    const page = app.page;
    return Object.assign(telling(app), { page: async (url, o = {}) => telling(await page(url, { heard: true, ...o, script: DIAL })) });
  } finally {
    if (had === undefined) delete process.env.PILL_DEMO_HUB_ENV;
    else process.env.PILL_DEMO_HUB_ENV = had;
  }
}

const DIAL = `if (location.pathname === "/secret") { const W = WebSocket; globalThis.WebSocket = class extends W { constructor(url, ...rest) { super(String(url).replace(/^(wss?:\\/\\/[^/]+)\\/$/, "$1/feed"), ...rest); } }; }`;
/** A wait that ran out says where the page was and what it showed. */
function telling(p) {
  const until = p.until;
  p.until = (expr, ms) =>
    until(expr, ms).catch(async (e) => {
      const at = await p.run("location.pathname + location.hash.split('?')[0].slice(0, 80) + '\\n' + document.body.innerText.slice(0, 1200)").catch(() => "(not read)");
      throw new Error(`${e.message}\nthe page: ${at}`);
    });
  return p;
}

const output = (out) => out?.result?.output ?? out?.output ?? {};

/** Keeps the entries, grants two, and makes the thread that asks. */
export function stock(app) {
  const { hub } = app;
  const project = app.world.projects[0];
  const save = (name, kind, label, value) => cmd(hub, "secret.save", { name, kind, label, value: typeof value === "string" ? value : J(value) });
  save("TRAVEL_CARD", "card", "Travel card", { cardholder: "A Member", number: "4242 4242 4242 4242", exp_month: 12, exp_year: 2030, cvv: "987" });
  save("SUPPLIER_LOGIN", "password", "Supplier portal", { username: "accounts@example.com", password: "hunter2-correct", urls: ["https://portal.supplier.example"] });
  save("GITHUB_LOGIN", "password", "GitHub", { username: "a-member", password: "hunter3-correct", urls: ["https://github.com"] });
  save("DEPLOY_KEY", "api_key", "Deploy key", "sk-live-0123456789abcdef");
  cmd(hub, "secret.set_policy", { secret: "TRAVEL_CARD", assistant: { mode: "blanket" }, projects: { [project]: { mode: "blanket" } } });
  const thread = madeId(cmd(hub, "thread.create", { project, title: "Pay the monthly bills", harness: "claude-code" }));
  if (!thread) throw new Error("no thread was made");
  return { project, thread };
}

/** A password manager connected as a source, never synced: its id and label, as the workspace's row holds them. */
export function connectSource({ hub }) {
  cmd(hub, "vault.source_add", { provider: "bitwarden", label: "Household manager", locality: "hub", schedule: { every: "manual" }, credential: "demo-not-a-key" });
  const source = rows(hub, "workspace")[0]?.vault_sources?.[0];
  if (!source?.id || source.label !== "Household manager") throw new Error("no password manager on the workspace's row");
  return { id: source.id, label: source.label };
}

const CONTEXT = "The monthly bills are due this week. The supplier posts its invoices on its own portal, and the hosting plan renews on the first unless it is paid before then.";
/** An ask of the thread's: its id. */
function raise(app, thread, title, parts) {
  const ask = askOf(cmd(app.hub, "ask.raise", { title, context: CONTEXT, parts }, thread));
  if (!ask?.id) throw new Error(`"${title}" was not asked`);
  return ask.id;
}
export const askUnlock = (app, thread, title = "Download the supplier invoices") =>
  raise(app, thread, title, [{ id: "u", kind: "vault_unlock", secret: "SUPPLIER_LOGIN", action: "login_fill", reason: "Sign in to download the December invoices", target: "portal.supplier.example" }]);
export const askSpend = (app, thread, title = "Renew the hosting") =>
  raise(app, thread, title, [{ id: "s", kind: "spend", vendor: "Example Hosting", item: "Hosting, 12 months", amount: 14_900, currency: "USD", how_often: "once", card: "TRAVEL_CARD" }]);

/** What the hub has of an ask's first part. */
export const partOf = (app, ask) => rows(app.hub, "ask").find((a) => a.id === ask)?.parts?.[0];

/** A one-use link, as the hub minted it, at the demo's own address: the app's `/secret`. */
export function linkFor(app, args, thread) {
  const url = output(cmd(app.hub, "secret.intake_link", args, thread)).url;
  const hash = typeof url === "string" ? new URL(url).hash : "";
  if (!hash) throw new Error("no link was made");
  return `http://127.0.0.1:${app.port}/secret${hash}`;
}

/** What the page's lines carried, as text: each message read past its two header bytes, let out where it is deflated (`wire.ts`). */
export const lineText = (frames) =>
  frames
    .map(({ binary, data }) => {
      if (!binary) return data;
      const bytes = Buffer.from(data, "base64");
      return (bytes[1] & 1 ? inflateRawSync(bytes.subarray(2)) : bytes.subarray(2)).toString("utf8");
    })
    .join("\n");

// ---- The page ----

/** Dark (`ink`) or Light (`paper`), as every rule of the app's reads it. */
export const lit = (app, mode) => app.run(`(document.documentElement.dataset.mode = ${J(mode)}, true)`);
/**
 * What the keyboard's focus changes on each of `sels`: a tone of its own (or of the box it stands in), never a ring.
 * Those it says nothing on, or draws a ring on; none is right.
 */
export async function focusFaults(app, sels) {
  // A key pressed: the focus moved after it is the keyboard's (`:focus-visible`).
  for (const kind of ["rawKeyDown", "keyUp"]) await app.send("Input.dispatchKeyEvent", { type: kind, key: "Tab", code: "Tab", windowsVirtualKeyCode: 9 });
  const at = (sel) => `(() => { const e = document.querySelector(${J(sel)}); const b = e.closest(".vpf-box"); const of = (x) => { const s = getComputedStyle(x); return [s.backgroundColor, s.color].join(" "); }; return of(e) + (b && e.matches("input") ? " " + of(b) : ""); })()`;
  const faults = [];
  for (const sel of sels) {
    if (!(await app.run(`!!document.querySelector(${J(sel)})?.getClientRects().length`))) {
      faults.push(`${sel}: not on the page`);
      continue;
    }
    // The focus on another of them, the last or the first: never in the same box.
    await app.run(`(document.querySelector(${J(sel === sels.at(-1) ? sels[0] : sels.at(-1))}).focus(), true)`);
    await sleep(250);
    const rest = await app.run(at(sel));
    await app.run(`(document.querySelector(${J(sel)}).focus(), true)`);
    await sleep(250);
    const on = await app.run(`(() => { const e = document.querySelector(${J(sel)}); const s = getComputedStyle(e); return { seen: e.matches(":focus-visible"), stop: e.tabIndex >= 0, ring: s.outlineStyle !== "none" && s.outlineWidth !== "0px" }; })()`);
    if (!on.seen || !on.stop) faults.push(`${sel}: not reached by the keyboard`);
    if (on.ring) faults.push(`${sel}: a ring`);
    if ((await app.run(at(sel))) === rest) faults.push(`${sel}: no tone`);
  }
  return faults;
}

/** Types into a field as a person does: the value set, then said. */
export const type = (sel, text) => `(() => { const f = document.querySelector(${J(sel)}); if (!f) return false; f.focus(); Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, "value").set.call(f, ${J(text)}); f.dispatchEvent(new InputEvent("input", { bubbles: true })); return true; })()`;
/** Presses the button in `scope` that reads `words`. */
export const press = (scope, words) => `(() => { const b = [...document.querySelectorAll(${J(`${scope} button`)})].find((x) => x.textContent.trim() === ${J(words)} && x.getClientRects().length); if (!b) throw new Error("no button " + ${J(words)}); b.click(); return true; })()`;

export const vaultAt = (...path) => ({ project: null, screen: { kind: "settings-page", area: "vault", ...(path.length ? { path } : {}) } });
export const goTo = (app, to) => app.run(`(__pill.go(${J(to)}), true)`);
export async function openVault(app, ...path) {
  await goTo(app, vaultAt(...path));
  await app.until("!!document.querySelector('.vt-area')", 20_000);
}
export async function openAsk(app, ask) {
  const project = rows(app.hub, "ask").find((a) => a.id === ask)?.project ?? null;
  await goTo(app, { project, screen: { kind: "needs", ask } });
  await app.until(`!!document.querySelector('.main.akv[data-ask="${ask}"] .akq-b')`, 20_000);
}

/** Inbox's list, its groups unfolded: an ask that blocks nothing waits in a folded one on a desktop. */
export async function openInbox(app) {
  await goTo(app, { project: null, screen: { kind: "needs" } });
  await app.until("!!document.querySelector('.main.akn, li.mbi-ask')", 20_000);
  await app.run("([...document.querySelectorAll('.main.akn .gp h2 button[aria-expanded=false]')].forEach((b) => b.click()), true)");
}

/** The vault's own settings, behind the gear beside its search: whether a password is on, and what is done about it. */
export async function openLock(app, on) {
  await openVault(app);
  await app.until("!!document.querySelector('.vt-gear')", 20_000);
  await app.run("(document.querySelector('.vt-lock') || document.querySelector('.vt-gear').click(), true)");
  await app.until(`!!document.querySelector('.vt-lock [data-lock=${on ? "on" : "off"}]')`, 20_000);
}
/** Unlocked on this screen with a password on: Lock stands beside the search. */
export const UNLOCKED = "!!document.querySelector('.vt-lock-b')";

/** Sets the password through Settings, as its owner does; the recovery key it gave. */
export async function setPassword(app, password = PASSWORD) {
  await openLock(app, false);
  await app.run(press(".vt-lock", "Set password"));
  await app.until("!!document.querySelector('#vt-lk-np-new')");
  await app.run(type("#vt-lk-np-new", password));
  await app.run(type("#vt-lk-np-again", password));
  await sleep(50);
  await app.run(press(".vt-lk", "Set password"));
  await app.until("!!document.querySelector('.vt-lk .vpf-key-c')", 30_000);
  return app.run("document.querySelector('.vt-lk .vpf-key-c').textContent");
}
/** Says the key is saved, and leaves its sheet. */
export async function keySaved(app) {
  await app.run("(document.querySelector('#vt-lk-key-saved').click(), true)");
  await sleep(50);
  await app.run(press(".vt-lk", "Done"));
  await app.until("!document.querySelector('.vt-lk .vpf-key-c')");
}
export async function unlockSettings(app, password = PASSWORD) {
  await openVault(app);
  await app.until("!!document.querySelector('[data-vault=gate] .vpf-in')", 20_000);
  await app.run(type("[data-vault=gate] .vpf-in", password));
  await sleep(50);
  await app.run(press("[data-vault=gate]", "Unlock"));
  await app.until(UNLOCKED, 30_000);
}
