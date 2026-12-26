// Pictures of the vault among the words (Wave N10 follow-up) for looking at by eye (the 4-layer UI gate's layer 3), on
// the real app against a real hub: ⌘K finding "Add item to vault", the Add sheet with each of its kinds (attaching to
// the composer it was opened from, and not), the `/` list, the `/vault` picker (empty, whole, narrowed, no match, being
// read, the hub away, the vault refused: the last three staged in the page, `unread`), the composer holding vault chips
// and a sent message drawing them, on a desktop (1440 by 900), an iPad upright (834 by 1194, a finger) and a phone (390
// by 844, a finger), in Dark and in Light. Each picture is checked as it is shot: nothing runs past the screen, under a
// finger every control of these surfaces is a 44px target and a sent chip takes its own taps, every control is a pill
// with no line round it, words that belong on one line or column are on it, and no value kept in the vault is on the
// screen.
//
//   CHROME=… node test/vault-quick-add-shots.mjs <folder>
//
// Writes <device>-<state>-<mode>.png and manifest.json.

import { execFileSync } from "node:child_process";
import { mkdirSync, writeFileSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { openApp } from "./browser.mjs";

const J = JSON.stringify;
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const out = resolve(process.argv[2] ?? "vault-quick-add-shots");
mkdirSync(out, { recursive: true });
const HUB = resolve(dirname(fileURLToPath(import.meta.url)), "../../../target/release/pill-hub");

const DEVICES = [
  { name: "desktop", width: 1440, height: 900, touch: false, mobile: false },
  { name: "tablet", width: 834, height: 1194, touch: true, mobile: false },
  { name: "phone", width: 390, height: 844, touch: true, mobile: true },
];
const MODES = ["dark", "light"];
/** Shot before anything is kept, then after. */
const EMPTY = ["picker-empty"];
const STATES = ["palette", "add-attach", "add-card", "add-api", "add-totp", "slash", "picker", "picker-found", "picker-none", "picker-reading", "picker-away", "picker-fault", "chips", "sent"];

const VALUES = ["hunter2-github", "5555555555554444", "4242424242424242", "sk-stripe-value", "npm-token-value", "JBSWY3DPEHPK3PXP", "pg-value"];
const KEPT = [
  { name: "GITHUB", kind: "password", label: "GitHub", value: J({ v: 1, kind: "password", username: "sam@example.com", password: VALUES[0], url: "https://github.com" }) },
  { name: "TRAVEL_CARD", kind: "card", label: "Travel card", value: J({ v: 1, kind: "card", cardholder: "Sam Doe", number: VALUES[2], exp_month: 12, exp_year: 2031, cvv: "123" }) },
  { name: "TEAM_CARD", kind: "card", label: "Team card", value: J({ v: 1, kind: "card", cardholder: "Sam Doe", number: VALUES[1], exp_month: 4, exp_year: 2030, cvv: "123" }) },
  { name: "STRIPE_API_KEY", kind: "api_key", label: "Stripe API key", value: VALUES[3] },
  { name: "npm-publish-token", kind: "api_key", value: VALUES[4] },
  { name: "AWS_ROOT", kind: "totp", label: "AWS root", value: J({ v: 1, kind: "totp", secret: VALUES[5], issuer: "AWS", account: "root" }) },
  { name: "STAGING_DB", kind: "password", label: "Staging database, read only, for the nightly reports", value: J({ v: 1, kind: "password", username: "reports", password: VALUES[6] }) },
];
const DRAFT = "Renew the plan with [[pill:vault:TRAVEL_CARD:Travel card]] then rotate [[pill:vault:STRIPE_API_KEY:Stripe API key]] and sign in to [[pill:vault:GITHUB:GitHub]] with [[pill:vault:AWS_ROOT:AWS root]] ";

const CHECK = `(() => {
  const vis = (b) => b.getClientRects().length && getComputedStyle(b).visibility !== 'hidden' && !b.closest('[hidden]');
  const all = (sel) => [...document.querySelectorAll(sel)].filter(vis);
  const named = (b) => (b.getAttribute('aria-label') || b.textContent.trim() || b.className).toString().slice(0, 40);
  const box = (sel) => { const e = all(sel)[0]; if (!e) return null; const r = e.getBoundingClientRect(); return { left: Math.round(r.left), right: Math.round(r.right), top: Math.round(r.top), bottom: Math.round(r.bottom) }; };
  const controls = all('.vpk [role=option], .vpk .vpk-f, .vt-add button, .vt-add .vf-in');
  const chips = all('.rte .ich[data-type="vault"], .ech[data-vault]');
  const sent = all('.utx .ech[data-vault]');
  // Where words stand on their line (a chip that starts a line has what is before it on the last one: the nearer of two): a mark of no size put on it, and taken off.
  const line = (put) => { const m = document.createElement('span'); m.style.cssText = 'display:inline-block;width:0;height:0'; put(m); const y = m.getBoundingClientRect().bottom; m.remove(); return y; };
  const metaTops = all('.vpk .vpk-t').map((t) => Math.round((t.querySelector('.vpk-k > span').getBoundingClientRect().top - t.getBoundingClientRect().top) * 2) / 2);
  const find = all('.vpk .vpk-f input')[0], name = all('.vpk .vpk-r .pkn')[0], list = all('.vpk .vpk-s')[0];
  const cutRow = list && list.scrollHeight > list.clientHeight + 1 ? all('.vpk .vpk-s .vpk-r').map((r) => list.getBoundingClientRect().bottom - r.getBoundingClientRect().top).filter((h) => h > 0 && h < 48)[0] ?? 0 : null;
  const pills = [...all('.vpk [role=option], .vt-add .u-btn, .vt-kinds, .vt-kinds > button'), ...chips];
  return {
    overflow: document.documentElement.scrollWidth - innerWidth,
    coarse: matchMedia('(pointer: coarse)').matches,
    small: controls.map((b) => { const r = b.getBoundingClientRect(); return { c: named(b), w: Math.round(r.width), h: Math.round(r.height) }; }).filter((r) => r.w < 43.5 || r.h < 43.5),
    square: pills.filter((b) => { const r = b.getBoundingClientRect(); return parseFloat(getComputedStyle(b).borderTopLeftRadius) < Math.min(r.height / 2, 12) - 0.5; }).map(named),
    lined: pills.filter((b) => { const s = getComputedStyle(b); return (parseFloat(s.borderTopWidth) > 0 && !/, 0\\)$/.test(s.borderTopColor)) || /inset/.test(s.boxShadow); }).map((b) => named(b) + ': ' + getComputedStyle(b).borderTopWidth + ' ' + getComputedStyle(b).boxShadow),
    // (The kit's own buttons under a finger wear a clear border as their tap room: no line.)
    // Words cut in a control that must read whole.
    cut: all('.vt-kinds > button, .vt-att, .vpk-k > span').filter((b) => b.scrollWidth > b.clientWidth + 1 && getComputedStyle(b).display !== 'inline').map(named),
    segOver: (() => { const s = all('.vt-kinds')[0]; return s ? s.scrollWidth - s.clientWidth : 0; })(),
    chips: chips.map((c) => c.textContent),
    metaUneven: new Set(metaTops).size > 1 ? metaTops : null,
    findOff: find && name ? Math.round((find.getBoundingClientRect().left - name.getBoundingClientRect().left) * 2) / 2 : 0,
    peek: cutRow,
    sentOff: sent.map((c) => { const at = line((m) => c.querySelector('.echt').append(m)); return Math.round(Math.min(Math.abs(at - line((m) => c.before(m))), Math.abs(at - line((m) => c.after(m)))) * 2) / 2; }).filter((d) => d > 0.5),
    // The least room between two sent chips one under the other; null when none are.
    sentGap: (() => { const box = sent.map((c) => c.getBoundingClientRect()); const gaps = box.flatMap((a, i) => box.filter((b, j) => j !== i && b.top > a.top + 4 && Math.min(a.right, b.right) > Math.max(a.left, b.left)).map((b) => b.top - a.bottom)); return gaps.length ? Math.round(Math.min(...gaps) * 10) / 10 : null; })(),
    lit: all('.vpk .vpk-r[data-highlighted] .pkn').map((r) => r.textContent),
    sentCovered: matchMedia('(pointer: coarse)').matches ? sent.filter((c) => { const r = c.getBoundingClientRect(); return [r.top + 2, r.bottom - 2].some((y) => [r.left + 12, (r.left + r.right) / 2, r.right - 12].some((x) => document.elementFromPoint(x, y)?.closest('.ech') !== c)); }).map(named) : [],
    raw: document.body.innerText.includes('[[pill:') || document.body.innerText.includes('pill-vault://'),
    left: document.querySelectorAll('.vpk').length - all('.vpk').length,
    rows: all('.vpk .vpk-r .pkn').map((r) => r.textContent),
    picker: box('.vpk'), add: box('.vpk .vpk-add'), sheet: box('.vt-add'), save: box('.vt-add .u-sheet-f .u-btn'),
    attaches: all('.vt-att').length > 0,
    slash: all('.slp:not(.vpk) .sli-t').map((t) => t.textContent),
    command: all('.srw .rr.pa .rn').map((t) => t.textContent),
    fieldFont: all('.vpk-f input')[0] ? getComputedStyle(all('.vpk-f input')[0]).fontSize : null,
    text: document.body.innerText,
  };
})()`;

const manifest = [];
let failed = 0;
process.env.PILL_DEMO_HUB_ENV = J({ PILL_HUB_FEATURES: "composer_superpowers" });
const app = await openApp({ width: 1440, height: 900, threads: 1, hover: true });
const hub = (name, args) => JSON.parse(execFileSync(HUB, ["cmd", name, J(args), "--data", app.hub], { stdio: ["ignore", "pipe", "pipe"] }).toString());
try {
  const project = app.world.projects[0];
  const thread = app.world.threads[0];
  const press = async (key, code, modifiers = 0) => {
    const e = { key, code: key === "k" ? "KeyK" : key, modifiers, windowsVirtualKeyCode: code, nativeVirtualKeyCode: code };
    await app.send("Input.dispatchKeyEvent", { type: "rawKeyDown", ...e });
    await app.send("Input.dispatchKeyEvent", { type: "keyUp", ...e });
  };
  const type = (text) => app.send("Input.insertText", { text });
  const fill = (sel, v) => app.run(`(() => { const i = document.querySelector(${J(sel)}); Object.getOwnPropertyDescriptor(Object.getPrototypeOf(i), 'value').set.call(i, ${J(v)}); i.dispatchEvent(new InputEvent('input', { bubbles: true })); return true; })()`);
  const open = async (draft = "", fresh = "") => {
    // A new discussion's draft too, before the page is read again: a page open keeps its own over one written under it.
    await app.run(`(localStorage.setItem(${J(`pill:draft:new:${project}`)}, ${J(fresh)}), true)`);
    await app.run(`(${draft ? `localStorage.setItem(${J(`pill:draft:${thread}`)}, ${J(draft)})` : `localStorage.removeItem(${J(`pill:draft:${thread}`)})`}, true)`);
    await app.send("Page.reload", { ignoreCache: false });
    await sleep(500);
    await app.until("typeof __pill !== 'undefined' && !!document.querySelector('.col')", 30_000);
    await app.run(`__pill.go(${J({ project, screen: { kind: "thread", id: thread } })})`);
    await app.until(`!!document.querySelector('.th .comp #msg') && (__pill.the().status.features ?? []).includes("feat:composer_superpowers")`, 30_000);
    await app.until(`document.querySelectorAll('.msgs p').length > 0`, 30_000).catch(() => {});
    await sleep(500);
  };
  const focus = () => app.run(`(document.querySelector('#msg').focus(), true)`);
  const slash = async (words) => {
    await focus();
    await type(words);
    await app.until(`!!document.querySelector('[data-slot=trigger-menu-content][data-open].slp [role=option]:not([hidden])')`, 8_000);
  };
  const picker = async (rows) => {
    await slash("Renew the plan with /vault");
    await press("Enter", 13);
    await app.until(`document.querySelectorAll('.vpk .vpk-r').length === ${rows} && document.activeElement?.matches('.vpk input')`, 10_000);
  };
  const palette = async (fromWords) => {
    if (fromWords) await focus();
    else {
      await app.run(`(document.activeElement?.blur(), true)`);
      await sleep(1100);
    }
    await press("k", 75, 2);
    // Under a finger the palette opens with its keys down: its field is pressed, as a person does.
    await app.until(`!!document.querySelector('.srw .pcm input')`, 8_000);
    await sleep(300);
    await app.run(`(document.querySelector('.srw .pcm input').focus(), true)`);
    await app.until(`document.activeElement?.matches('.srw .pcm input')`, 8_000);
    await type("vault");
    await app.until(`[...document.querySelectorAll('.srw .rr.pa .rn')].some((r) => r.textContent === 'Add item to vault')`, 8_000);
  };
  let sends = 0;
  // Another kind in the sheet opened from no composer; the switcher standing still through every one of them.
  const kind = async (n, says, called) => {
    await open();
    await palette(false);
    await press("Enter", 13);
    await app.until(`!!document.querySelector('.vt-add') && document.activeElement?.id === 'vt-label'`, 8_000);
    await fill("#vt-label", called);
    const tops = [];
    for (const i of [0, 1, 2, 3, n]) {
      await app.run(`([...document.querySelectorAll('.vt-kinds [role=radio]')][${i}].click(), true)`);
      await sleep(250);
      tops.push(Math.round(await app.run(`document.querySelector('.vt-kinds').getBoundingClientRect().top`)));
    }
    await app.until(`${says}.test(document.querySelector('.vt-add').textContent)`, 5_000);
    if (new Set(tops).size > 1) throw new Error(`the kind switcher moved: ${tops}`);
  };
  // The vault not read: staged in the page, as no hub of the demo's holds an answer back, refuses one or drops its line
  // on request. What the picker draws is its own. A page read again is as it was.
  const unread = async (how, says) => {
    await open();
    await app.run(`(() => { const p = __pill.the(), read = p.read.bind(p); p.read = (n, ...a) => (n !== "secrets.list" ? read(n, ...a) : ${how === "fault" ? `Promise.reject(new Error("refused"))` : `new Promise(() => {})`}); return true; })()`);
    if (how === "away")
      await app.run(`(() => { const p = __pill.the(), told = [...p.statusListeners]; const off = (s) => ({ ...s, line: "offline" }); p.statusListeners.clear(); for (const f of told) p.statusListeners.add((s) => f(off(s))); for (const f of told) f(off(p.status)); return true; })()`);
    await picker(1);
    await app.until(`!!document.querySelector('.vpk-x[data-vault=${how}]') && ${says}.test(document.querySelector('.vpk-x').textContent + (document.querySelector('.vpk-x [aria-label]')?.getAttribute('aria-label') ?? ''))`, 8_000);
  };
  const SHOW = {
    "add-api": () => kind(2, "/API key/", "Stripe API key"),
    "add-totp": () => kind(3, "/One-time code/", "AWS root"),
    "picker-reading": () => unread("reading", "/./"),
    "picker-away": () => unread("away", "/Hub offline/"),
    "picker-fault": () => unread("fault", "/Vault unavailable/"),
    "picker-empty": async () => (await open(), await picker(1)),
    palette: async () => (await open(), await palette(true)),
    "add-attach": async () => {
      await open();
      await picker(KEPT.length + 1);
      await press("ArrowUp", 38);
      await sleep(100);
      await press("Enter", 13);
      await app.until(`!!document.querySelector('.vt-add .vt-att') && document.activeElement?.id === 'vt-label'`, 8_000);
      await type("Linear");
    },
    "add-card": async () => {
      await open();
      await palette(false);
      await press("Enter", 13);
      await app.until(`!!document.querySelector('.vt-add') && document.activeElement?.id === 'vt-label'`, 8_000);
      await app.run(`([...document.querySelectorAll('.vt-kinds [role=radio]')][1].click(), true)`);
      await app.until(`/Cardholder/.test(document.querySelector('.vt-add').textContent)`, 5_000);
      await fill("#vt-label", "Office card");
    },
    slash: async () => (await open(), await slash("/")),
    picker: async () => (await open(), await picker(KEPT.length + 1)),
    "picker-found": async () => {
      await open();
      await picker(KEPT.length + 1);
      await type("card");
      await app.until(`document.querySelectorAll('.vpk .vpk-r').length === 3`, 5_000);
    },
    "picker-none": async () => {
      await open();
      await picker(KEPT.length + 1);
      await type("heroku");
      await app.until(`!!document.querySelector('.vpk-x[data-vault=none]')`, 5_000);
    },
    chips: async () => {
      await open(DRAFT);
      await app.until(`document.querySelectorAll('.rte .ich[data-type="vault"]').length === 4 && !!document.querySelector('.rte .ich use[href="#i-card"]')`, 10_000);
    },
    sent: async () => {
      // Sent from a new discussion's composer, as a member sends it: its own bubble, in the thread it makes. Never the
      // very words sent before: a draft that was sent is not given back (`drafts.ts`), so each ends in a space more.
      await open("", DRAFT + " ".repeat(++sends));
      await app.run(`(__pill.go(${J({ project, screen: { kind: "new" } })}), true)`);
      await app.until(`document.querySelectorAll('.th.fresh .rte .ich[data-type="vault"]').length === 4`, 10_000);
      await app.run(`(document.querySelector('form.comp').requestSubmit(), true)`);
      await app.until(`location.hash.includes('thr_') && document.querySelectorAll('.msgs .ech[data-vault]').length >= 4 && !!document.querySelector('.msgs .ech[data-vault] use[href="#i-card"]')`, 15_000);
      await app.run(`([...document.querySelectorAll('.msgs .ech[data-vault]')].pop().scrollIntoView({ block: 'center' }), true)`);
    },
  };
  const shoot = async (device, state, mode) => {
    const file = `${device.name}-${state}-${mode}.png`;
    const problems = [];
    await SHOW[state]().catch((e) => problems.push(`not reached: ${e.message.slice(0, 200)}`));
    await sleep(450);
    await app.shot(join(out, file));
    const { text, ...c } = await app.run(CHECK);
    if (c.overflow > 0) problems.push(`runs ${c.overflow}px past the screen`);
    if (device.touch && !c.coarse) problems.push("not a coarse pointer");
    if (device.touch && c.small.length) problems.push(`under 44px: ${J(c.small)}`);
    if (c.fieldFont && c.fieldFont !== "13px") problems.push(`the picker's field is ${c.fieldFont}, not the interface's own type`);
    if (c.square.length) problems.push(`not pills: ${J(c.square)}`);
    if (c.lined.length) problems.push(`drawn with a line: ${J(c.lined)}`);
    if (c.cut.length || c.segOver > 0) problems.push(`words cut: ${J(c.cut)} ${c.segOver}`);
    if (c.metaUneven) problems.push(`the rows' second lines uneven: ${J(c.metaUneven)}`);
    if (c.findOff) problems.push(`the field's words ${c.findOff}px off the rows'`);
    if (state === "picker" && !(c.peek >= 14 && c.peek <= 40)) problems.push(`no peek of the next row: ${c.peek}`);
    if (c.sentOff.length) problems.push(`a sent chip's words off the line: ${J(c.sentOff)}`);
    if (state === "sent" && !(c.sentGap >= (device.touch ? 4 : 2))) problems.push(`sent chips one under the other ${c.sentGap}px apart`);
    if (["picker-reading", "picker-away", "picker-fault"].includes(state) && c.lit.length) problems.push(`lit with the vault not read: ${J(c.lit)}`);
    if (c.sentCovered.length) problems.push(`a sent chip under another's reach: ${J(c.sentCovered)}`);
    if (c.raw) problems.push("a raw token or link on the screen");
    for (const v of VALUES) if (text.includes(v)) problems.push(`a value on the screen: ${v.slice(0, 4)}…`);
    for (const b of ["picker", "sheet", "save", "add"]) if (c[b] && (c[b].left < 0 || c[b].right > device.width || c[b].top < 0 || c[b].bottom > device.height)) problems.push(`${b} off the screen: ${J(c[b])}`);
    if (c.picker && (!c.add || c.add.bottom > c.picker.bottom)) problems.push("Add out of the picker's reach");
    if (c.left || (c.sheet && c.picker)) problems.push("a closed picker left on the page");
    if (state === "add-attach" && !c.attaches) problems.push("does not say it attaches");
    if (["add-card", "add-api", "add-totp"].includes(state) && c.attaches) problems.push("says it attaches, opened from no composer");
    if (state === "slash" && !c.slash.includes("Attach from vault")) problems.push(`no Attach from vault: ${J(c.slash)}`);
    if (state === "palette" && !c.command.includes("Add item to vault")) problems.push("no command");
    if ((state === "chips" || state === "sent") && c.chips.length < 4) problems.push(`chips: ${J(c.chips)}`);
    if (problems.length) failed++;
    manifest.push({ file, device: device.name, state, mode, ...c, problems });
    console.log(`${file}: ${problems.length ? `FAIL ${problems.join("; ")}` : "ok"}`);
  };
  const pass = async (states) => {
    for (const device of DEVICES) {
      await app.send("Emulation.setDeviceMetricsOverride", { width: device.width, height: device.height, deviceScaleFactor: 2, mobile: device.mobile });
      await app.send("Emulation.setTouchEmulationEnabled", device.touch ? { enabled: true, maxTouchPoints: 5 } : { enabled: false });
      for (const mode of MODES) {
        await app.run(`(localStorage.setItem("pill.theme", ${J(mode)}), true)`);
        for (const state of states) await shoot(device, state, mode);
      }
    }
  };
  for (const name of ["demo/imessage-token", "demo/imessage-webhook"]) hub("secret.delete", { name });
  await pass(EMPTY);
  for (const s of KEPT) hub("secret.save", s);
  await pass(STATES);
} finally {
  writeFileSync(join(out, "manifest.json"), J({ failed, shots: manifest }, null, 2));
  console.log(`${manifest.length} pictures, ${failed} with problems: ${out}`);
  await app.close();
}
process.exit(failed ? 1 : 0);
