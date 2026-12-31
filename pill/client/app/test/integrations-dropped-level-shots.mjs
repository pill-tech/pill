// A profile kept at a level its integration no longer offers, on the profile's own page: pictures for the UI quality
// gate's Layer 3, at desktop (1440x900, a mouse), tablet (834x1194, a finger) and phone (390x844, a finger), in Ink
// (dark) and Paper (light): the real app on a real hub and a real `pill-node`.
//
//   dropped-several   OpenTofu (Standard and Admin) kept at Read-only: the notice under Level, neither choice taken
//   dropped-hover     the mouse over Standard there (desktop alone): a tone under it, and still neither taken
//   dropped-confirm   Standard pressed there: "Raise Work to Standard?", with no word of a sign-in: OpenTofu has none
//   dropped-refused   Raise pressed there and the hub refusing it: the reason in the confirm, which stays
//   dropped-raised    Raise pressed again and taken: Standard taken, no notice, and what it lets agents do
//   dropped-one       Rippling (Standard alone) kept at Read-only: the notice, and Raise to Standard
//   offered           OpenTofu kept at Standard: Standard taken, no notice
//   raised-held       that one raised to Admin: Cobalt, given it at Standard, keeps Standard, and Harbor launch, set to Every
//                     profile, rises to Admin, as the confirm said
//   signed-out        Rippling signed out, as the hub says it: Status alone says so, once, and sends nobody to this page
//   way-gone          Email (Himalaya) signed in a way its catalog has dropped, Sign in again pressed: that is said, with Close alone
//
// The profiles are legacy ones the way a real one is (integrations-raise-prompt-shots.mjs): the hub first runs on a copy
// of the built-in plugins that still offer Read-only, the profiles are added at it, and the hub is started again on the
// plugins as they are shipped. The hub itself refuses to add one at Read-only now. That copy's Himalaya has one more way
// in, which the hub itself clears from its profile as it starts on the shipped ones.
//
// Each picture of the page is held to its words, to which choice is taken, to the notice in the quieter ink (red is a
// state's word alone) and the choice in full ink while none of it is taken, each 4.5:1 or more on what is behind it, to
// the notice as what describes the choice to a screen reader (Chrome's own accessibility tree), to no sideways scroll and
// no cut words, to pill shapes, to a finger-sized target, to no outlined box, and to its choice standing level with its
// words (under them on the phone). Beside the pictures, on each screen: Tab alone reaches the choice, Space there asks to
// raise to Standard and the arrow to Admin; Cancel and Escape send nothing, leave the hub's row at Read-only and neither
// choice taken; a press on Admin asks to raise to Admin; a refused raise (answered in the page: the hub has no reason to
// refuse one) leaves the row at Read-only with nothing said to be raised; one refused only once another profile's page is
// open is said in a toast, never in that one's confirm; and the raise itself is the page's own write to
// the real hub, whose row is then at Standard, with no sign-in sheet opened. Each mode raises a profile of its own.
// Exits 1 where one is not as asked, or the page said an error.
//
//   CHROME=… node test/integrations-dropped-level-shots.mjs [folder]   SHOTS_VIEWS=desktop,tablet,phone  SHOTS_MODES=ink,paper

import { execFileSync } from "node:child_process";
import { cpSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { openApp } from "./browser.mjs";
import { HUB, cmd, createdId, liveNode, missing, rows, sleep } from "./integrations-live-node.mjs";
import { SHEET, press, sheetText, until } from "./integrations-telegram-live.mjs";

const lack = missing();
if (lack) {
  console.error(lack);
  process.exit(1);
}
const out = resolve(process.argv[2] ?? process.env.SHOTS_DIR ?? "/tmp/dropped-level-shots");
mkdirSync(out, { recursive: true });
const J = JSON.stringify;
const notes = [];
const missed = [];
let taken = 0;

/** What the notice says: where a level is chosen, and where one button raises it. */
const CHOOSE = "Agents cannot use this profile until you choose a level.";
const RAISE = "Agents cannot use this profile until you raise it.";
const CAN = '.us-sec[aria-labelledby="int-can"]';

/** The built-in plugins as shipped, and a copy whose OpenTofu and Rippling offer Read-only too. */
const SHIPPED = resolve(dirname(fileURLToPath(import.meta.url)), "../../../plugins");
const scratch = mkdtempSync(join(tmpdir(), "pill-dropped-"));
process.on("exit", () => rmSync(scratch, { recursive: true, force: true }));
const BEFORE = join(scratch, "plugins");
cpSync(SHIPPED, BEFORE, { recursive: true });
for (const [id, offers] of [["opentofu", ["standard", "admin"]], ["rippling", ["standard"]]]) {
  const at = join(BEFORE, `integrations/${id}/pill-plugin.json`);
  const m = JSON.parse(readFileSync(at, "utf8"));
  if (J(m.runtime.capability_tiers) !== J(offers)) throw new Error(`${id} offers ${J(m.runtime.capability_tiers)} now, not ${J(offers)}: pick another integration`);
  m.runtime.capability_tiers = ["read_only", ...offers];
  writeFileSync(at, J(m));
}
{
  const at = join(BEFORE, "integrations/emails/pill-plugin.json");
  const m = JSON.parse(readFileSync(at, "utf8"));
  m.auth.providers.push({ ...m.auth.providers.find((w) => w.id === "icloud"), id: "retired", name: "Retired" });
  writeFileSync(at, J(m));
}

/** Why the hub refuses a raise, where the page answers one itself. */
const REFUSED = "The hub is restarting. Try again in a moment.";
/** What the hub keeps of a hosted sign-in it no longer has (`integrations/tools.rs`, the catalog's sync). */
const OUT = "Rippling is not signed in — sign in again in Settings → Integrations";
const SIGN_IN = '.us-sec[aria-labelledby="int-sign-in"]';

/** Keeps every integration command the page sends (`__sent`); its reads are not commands. While `__refuse` is set, a write of a profile is refused with it and never reaches the hub. */
const LINE = `(() => {
  const sent = (globalThis.__sent = []);
  const Real = globalThis.Worker;
  globalThis.Worker = class extends Real {
    postMessage(m, ...rest) {
      if (m && m.op === "cmd" && typeof m.name === "string" && m.name.startsWith("integration.")) {
        sent.push(m.name);
        const reason = globalThis.__refuse;
        if (reason && m.name === "integration.profile_update") return void setTimeout(() => this.dispatchEvent(new MessageEvent("message", { data: { op: "answer", answer: { id: m.id, ok: false, reason, rejected: { why: "invalid" } } } })), globalThis.__refuseIn ?? 40);
      }
      return super.postMessage(m, ...rest);
    }
  };
})();`;
const levelNow = (app, profile) => rows(app.hub, "integration_profile").find((p) => p.id === profile)?.capability_tier;
/** What the confirm says of places, and the two that show it is so: one given each OpenTofu profile by name, at that profile's own level, and one set to Every profile. */
const PLACES = "Places set to Every profile also rise, up to their limit. Others keep the level set under Access.";
const PLACE = "Cobalt";
const EVERY = "Harbor launch";
/** The level the hub keeps for that place. */
const givenNow = (app, project, profile) => rows(app.hub, "integration_access").find((a) => a.integration_id === "opentofu" && a.place?.project === project)?.profiles?.find((g) => g.profile === profile)?.max_capability_tier;
/** What the page's Access says a place may do. */
const placeSays = (app, place = PLACE) => app.run(`(() => { const r = [...document.querySelectorAll('.us-sec[aria-labelledby="int-reach"] .us-row')].find((e) => e.querySelector('.us-row-n')?.textContent.trim() === ${J(place)}); return r?.querySelector('.us-row-v')?.textContent.trim() ?? null; })()`);

/** Can do as painted: its words, its choice, its shapes and where they stand. */
const SEEN = `(() => {
  const s = document.querySelector(${J(CAN)});
  if (!s) return null;
  const shown = (e) => e.getClientRects().length > 0;
  const all = [...s.querySelectorAll('*')].filter(shown);
  const px = parseFloat;
  const clear = (c) => /^(transparent|rgba\\(.*, 0\\))$/.test(c);
  // A box drawn as an outline: a painted line on all four sides, or a ring. A finger's pill has clear lines above and under it.
  const outlined = all.filter((e) => {
    const c = getComputedStyle(e);
    return ['Top', 'Right', 'Bottom', 'Left'].every((d) => px(c['border' + d + 'Width']) > 0 && c['border' + d + 'Style'] !== 'none' && !clear(c['border' + d + 'Color'])) || c.boxShadow !== 'none';
  });
  const round = (b) => {
    const c = getComputedStyle(b);
    const [x, y = x] = c.borderTopLeftRadius.split(' ').map(px);
    const half = b.clientHeight / 2 - 0.5;
    return x - px(c.borderLeftWidth) >= half && y - px(c.borderTopWidth) >= half;
  };
  const tall = (b) => { const a = getComputedStyle(b, '::after'); return Math.max(b.getBoundingClientRect().height, a.content !== 'none' && a.position === 'absolute' ? px(a.height) || 0 : 0); };
  const box = (e) => { if (!e) return null; const r = e.getBoundingClientRect(); return { top: r.top, bottom: r.bottom, left: r.left, right: r.right, mid: (r.top + r.bottom) / 2, width: r.width }; };
  const row = [...s.querySelectorAll('.us-row')].filter(shown).find((r) => r.querySelector('.us-row-n')?.textContent.trim() === 'Level');
  const line = row?.querySelector('.us-row-s');
  const seg = row?.querySelector('[role=radiogroup]');
  const buttons = [...(row?.querySelectorAll('button') ?? [])].filter(shown);
  // An ink as painted over every ground behind it, whatever way its colour is written, and how far it stands off them.
  const pen = document.createElement('canvas').getContext('2d', { willReadFrequently: true });
  const over = (tones) => { for (const c of ['#fff', ...tones]) { pen.fillStyle = c; pen.fillRect(0, 0, 1, 1); } return [...pen.getImageData(0, 0, 1, 1).data].slice(0, 3); };
  const grounds = (e) => { const tones = []; for (let at = e; at; at = at.parentElement) tones.unshift(getComputedStyle(at).backgroundColor); return tones; };
  const token = (name) => { const i = document.createElement('i'); i.style.color = 'var(' + name + ')'; row.append(i); const c = getComputedStyle(i).color; i.remove(); return c; };
  const light = (c) => { const [r, g, b] = c.map((v) => { v /= 255; return v <= 0.04045 ? v / 12.92 : ((v + 0.055) / 1.055) ** 2.4; }); return 0.2126 * r + 0.7152 * g + 0.0722 * b; };
  const tokens = ['--u-fault', '--u-text', '--u-text-2'].map((name) => [name, token(name)]);
  const ink = (e) => {
    if (!e) return null;
    const under = grounds(e);
    const c = over([...under, getComputedStyle(e).color]);
    const [a, b] = [light(c), light(over(under))].sort((x, y) => y - x);
    return { of: tokens.find(([, t]) => over([...under, t]).join() === c.join())?.[0] ?? c.join(), ratio: Math.round(((a + 0.05) / (b + 0.05)) * 10) / 10 };
  };
  return {
    inks: { line: ink(line), choices: seg ? buttons.map(ink) : [] },
    words: s.innerText,
    line: line?.textContent.replace(/[\\u2066-\\u2069]/g, '').trim() ?? null,
    lines: line ? Math.round(line.getBoundingClientRect().height / px(getComputedStyle(line).lineHeight)) : 0,
    choices: seg ? buttons.map((b) => b.textContent.trim() + (b.getAttribute('aria-checked') === 'true' ? '*' : '')) : null,
    filled: seg ? buttons.filter((b) => !clear(getComputedStyle(b).backgroundColor)).map((b) => b.textContent.trim()) : [],
    stops: seg ? buttons.map((b) => b.tabIndex) : null,
    presses: seg ? [] : buttons.map((b) => b.textContent.trim()),
    scopes: s.querySelectorAll('ul[aria-label^="What "] li').length,
    sideways: document.documentElement.scrollWidth - innerWidth,
    off: all.filter((e) => { const r = e.getBoundingClientRect(); return r.right > innerWidth + 0.5 || r.left < -0.5; }).length,
    cut: all.filter((e) => e.scrollWidth - e.clientWidth > 1 && getComputedStyle(e).overflowX !== 'visible' && e.clientWidth > 1).map((e) => e.className || e.tagName).join(', '),
    square: [...(seg ? [seg] : []), ...buttons].filter((b) => !round(b)).map((b) => b.textContent.trim()).join(', '),
    tall: Math.min(...buttons.map(tall)),
    wide: Math.min(...buttons.map((b) => b.getBoundingClientRect().width)),
    lined: outlined.map((e) => e.className || e.tagName).join(', '),
    at: { row: box(row), words: box(row?.querySelector('.us-row-t')), end: box(row?.querySelector('.us-row-e')), seg: box(seg) },
  };
})()`;

/** What Chrome tells a screen reader of the choice: its role, name and description, or null with no choice drawn. */
async function told(app) {
  const { result } = await app.send("Runtime.evaluate", { expression: `document.querySelector(${J(`${CAN} [role=radiogroup]`)})` });
  if (!result.objectId) return null;
  const { nodes } = await app.send("Accessibility.getPartialAXTree", { objectId: result.objectId, fetchRelatives: false });
  const [n] = nodes;
  return { role: n.role?.value, name: n.name?.value, description: (n.description?.value ?? "").replace(/[\u2066-\u2069]/g, "").trim() };
}
async function picture(app, name, tag) {
  const { data } = await app.send("Page.captureScreenshot", { format: "png" });
  writeFileSync(join(out, `${name}-${tag}.png`), Buffer.from(data, "base64"));
  taken++;
}
const verdict = (name, tag, bad, ok) => {
  notes.push(`${name}-${tag}: ${bad.length ? `NOT AS ASKED ${bad.join("; ")}` : `ok, ${ok}`}`);
  if (bad.length) missed.push(`${name}-${tag}: ${bad.join("; ")}`);
};

/** The page's Can do, pictured with nothing focused and held to what is asked of it. */
async function shot(app, name, tag, { line, choices = null, presses = [], scopes, finger, phone }) {
  await app.run(`(document.activeElement?.blur?.(), document.querySelector(${J(CAN)}).scrollIntoView({ block: 'center' }), true)`);
  await app.send("Input.dispatchMouseEvent", { type: "mouseMoved", x: 1, y: 1 });
  await sleep(500);
  const seen = await app.run(SEEN);
  const heard = await told(app);
  await picture(app, name, tag);
  const { inks } = seen;
  const none = !!choices && !choices.some((c) => c.endsWith("*"));
  const { row, words, end, seg } = seen.at;
  const bad = [
    ...(seen.line === line ? [] : [`says ${J(seen.line)}`]),
    ...(J(seen.choices) === J(choices) ? [] : [`choices ${J(seen.choices)}`]),
    ...(J(seen.filled) === J((choices ?? []).filter((c) => c.endsWith("*")).map((c) => c.slice(0, -1))) ? [] : [`drawn as taken: ${J(seen.filled)}`]),
    ...(J(seen.presses) === J(presses) ? [] : [`buttons ${J(seen.presses)}`]),
    ...((inks.line?.of ?? null) === (line ? "--u-text-2" : null) ? [] : [`the notice in ${J(inks.line)}`]),
    ...(!choices || inks.choices.every((i, at) => i.of === (none || choices[at].endsWith("*") ? "--u-text" : "--u-text-2")) ? [] : [`the choice in ${J(inks.choices)}`]),
    ...([inks.line, ...inks.choices].every((i) => !i || i.ratio >= 4.5) ? [] : [`hard to read: ${J(inks)}`]),
    ...(J(heard) === J(choices ? { role: "radiogroup", name: "Level", description: line ?? "" } : null) ? [] : [`told as ${J(heard)}`]),
    ...(seen.scopes > 0 === scopes ? [] : [`${seen.scopes} lines of what it lets agents do`]),
    ...(seen.sideways > 0 || seen.off ? [`sideways ${seen.sideways}px, ${seen.off} parts past the edge`] : []),
    ...(seen.cut ? [`cut: ${seen.cut}`] : []),
    ...(seen.square ? [`no pill: ${seen.square}`] : []),
    ...(finger && (seen.tall < 44 || seen.wide < 44) ? [`${seen.wide}x${seen.tall}px for a finger`] : []),
    ...(seen.lined ? [`outlined: ${seen.lined}`] : []),
    // Beside its words, level with their middle and clear of them; on the phone the choice is under them, the row's width.
    ...(phone && seg
      ? [...(end.top >= words.bottom ? [] : ["the choice is not under its words"]), ...(Math.abs(seg.width - row.width) <= 1 ? [] : [`the choice is ${seg.width} of ${row.width}px wide`])]
      : [...(Math.abs(end.mid - words.mid) <= 1 ? [] : [`${(end.mid - words.mid).toFixed(1)}px off its words' middle`]), ...(end.left >= words.right ? [] : ["over its words"])]),
  ];
  verdict(name, tag, bad, `${seen.lines} lines of notice, row ${Math.round(row.bottom - row.top)}px, words ${Math.round(words.width)}px, target ${Math.round(seen.wide)}x${Math.round(seen.tall)}px, ink off its ground ${[inks.line, ...inks.choices].map((i) => (i ? `${i.of} ${i.ratio}` : "-")).join(", ")}, described as ${J(heard?.description ?? null)}`);
}

/** The mouse over Standard while neither is taken: a tone under it alone, both words still easy to read, neither taken. */
async function hovered(app, tag) {
  const at = await app.run(`(() => { const r = document.querySelector(${J(`${CAN} [role=radiogroup] button`)}).getBoundingClientRect(); return { x: r.left + r.width / 2, y: r.top + r.height / 2 }; })()`);
  await app.send("Input.dispatchMouseEvent", { type: "mouseMoved", ...at });
  await sleep(300);
  const { choices, filled, inks, square, lined } = await app.run(SEEN);
  await picture(app, "dropped-hover", tag);
  const bad = [
    ...((await app.run("matchMedia('(hover: hover)').matches")) ? [] : ["this Chrome has no mouse that hovers"]),
    ...(J(choices) === J(["Standard", "Admin"]) ? [] : [`choices ${J(choices)}`]),
    ...(J(filled) === J(["Standard"]) ? [] : [`toned: ${J(filled)}`]),
    ...(inks.choices.every((i) => i.of === "--u-text" && i.ratio >= 4.5) ? [] : [`the choice in ${J(inks.choices)}`]),
    ...(square ? [`no pill: ${square}`] : []),
    ...(lined ? [`outlined: ${lined}`] : []),
  ];
  verdict("dropped-hover", tag, bad, `a tone under Standard alone, neither taken, ink off its ground ${inks.choices.map((i) => i.ratio).join(", ")}`);
  await app.send("Input.dispatchMouseEvent", { type: "mouseMoved", x: 1, y: 1 });
  await sleep(200);
}

/** The app opened anew in `mode` on a profile's own page, its Can do drawn from the hub's own catalog. */
async function profilePage(app, mode, path, ready) {
  await app.send("Page.navigate", { url: "about:blank" });
  await sleep(200);
  await app.send("Page.navigate", { url: `http://127.0.0.1:${app.port}/${mode === "paper" ? "?mode=paper" : ""}#/` });
  await app.until(`typeof __pill !== 'undefined' && !!document.querySelector('.col') && document.documentElement.dataset.mode === ${J(mode)}`, 30_000);
  await app.run(`(__pill.go({ project: null, screen: ${J({ kind: "settings-page", area: "integrations", path })} }), true)`);
  await app.until(`(document.querySelector(${J(CAN)})?.innerText ?? '').includes(${J(ready)})`, 20_000);
}
async function key(app, name, code, text) {
  const k = { key: name, code: name === " " ? "Space" : name, windowsVirtualKeyCode: code, nativeVirtualKeyCode: code };
  await app.send("Input.dispatchKeyEvent", { type: text ? "keyDown" : "rawKeyDown", ...k, ...(text ? { text, unmodifiedText: text } : {}) });
  await app.send("Input.dispatchKeyEvent", { type: "keyUp", ...k });
  await sleep(80);
}
/** Which of the choice's buttons has the focus, or "". */
const onChoice = (app) => app.run(`(() => { const a = document.activeElement; return a?.closest(${J(`${CAN} [role=radiogroup]`)}) ? a.textContent.trim() : ''; })()`);
const settled = (app) => app.until(`(() => { const s = ${SHEET}; return !!s && s.getAnimations().every((a) => a.playState !== 'running'); })()`, 5000);
const closed = (app) => app.until("!document.querySelector('.u-sheet')", 5000);
/** The confirm asked for is up, by its title; else what is there instead. */
async function asks(app, title) {
  const up = await until(async () => String(await sheetText(app)).includes(title), 3000);
  if (up) await settled(app);
  return up ? "" : J(String(await sheetText(app)).slice(0, 120));
}

/** What the toasts on show say. */
const toasts = (app) => app.run("(document.querySelector('.u-toasts')?.innerText ?? '').trim()");
/** The confirm on show: its words, its buttons, and what is wrong with how it is drawn. */
async function confirm(app, finger) {
  const at = await app.run(`(() => {
    const s = ${SHEET};
    if (!s) return { words: '', foot: [], sheets: 0 };
    const foot = [...s.querySelectorAll('.u-sheet-f button')];
    const tall = (b) => { const a = getComputedStyle(b, '::after'); return Math.max(b.getBoundingClientRect().height, a.content !== 'none' && a.position === 'absolute' ? parseFloat(a.height) || 0 : 0); };
    return {
      words: s.innerText, foot: foot.map((b) => b.textContent.trim()), sheets: document.querySelectorAll('.u-sheet').length,
      sideways: Math.max(document.documentElement.scrollWidth - innerWidth, s.scrollWidth - s.clientWidth),
      tall: Math.min(...foot.map(tall)),
      pills: foot.every((b) => parseFloat(getComputedStyle(b).borderTopLeftRadius) >= b.clientHeight / 2 - 0.5),
    };
  })()`);
  return { ...at, bad: [...(at.sheets === 1 ? [] : [`${at.sheets} sheets`]), ...(at.sideways > 0 ? [`sideways ${at.sideways}px`] : []), ...(at.pills ? [] : ["a button is no pill"]), ...(finger && at.tall < 44 ? [`a button is ${at.tall}px tall for a finger`] : [])] };
}
/** A signed-out profile's Sign-in, pictured: Status says it once, and nothing sends the member to the page they are on. */
async function signedOut(app, tag) {
  await app.until(`(document.querySelector(${J(SIGN_IN)})?.innerText ?? '').includes('Signed out')`, 10_000);
  await app.run(`(document.activeElement?.blur?.(), document.querySelector(${J(SIGN_IN)}).scrollIntoView({ block: 'center' }), true)`);
  await sleep(500);
  const seen = await app.run(`(() => {
    const s = document.querySelector(${J(SIGN_IN)});
    const rows = [...s.querySelectorAll('.us-row')].filter((r) => r.getClientRects().length).map((r) => [r.querySelector('.us-row-n')?.textContent.trim() ?? '', r.querySelector('.us-row-s')?.textContent.replace(/[\\u2066-\\u2069]/g, '').trim() ?? '']);
    return { rows, words: s.innerText, sideways: document.documentElement.scrollWidth - innerWidth };
  })()`);
  await picture(app, "signed-out", tag);
  const status = seen.rows.find(([name]) => name === "Status")?.[1];
  const bad = [
    ...(status === "Signed out" ? [] : [`Status says ${J(status)}`]),
    ...(seen.rows.some(([name]) => name === "Last error") ? [`Last error says ${J(seen.rows.find(([name]) => name === "Last error")[1])}`] : []),
    ...(/in Settings|not signed in/i.test(seen.words) ? [J(seen.words)] : []),
    ...(seen.words.includes("Sign in again") ? [] : ["no Sign in again"]),
    ...(seen.sideways > 0 ? [`sideways ${seen.sideways}px`] : []),
  ];
  verdict("signed-out", tag, bad, `Status says "Signed out", with no Last error beside it: ${J(seen.rows.map(([name]) => name))}`);
}

/**
 * A raise of `who` to Admin called off as it runs, then straight to Lab's page, whose own raise to Admin is asked: the
 * refusal comes late, in a toast that names `who`, and never in Lab's confirm.
 */
async function crossed(app, tag, who) {
  await app.run(`(globalThis.__refuse = ${J(REFUSED)}, globalThis.__refuseIn = 6000, true)`);
  await press(app, /^Admin$/, CAN);
  const first = await asks(app, `Raise ${who} to Admin?`);
  await press(app, /^Raise$/);
  await press(app, /^Cancel$/);
  await closed(app);
  await app.run(`(__pill.go({ project: null, screen: ${J({ kind: "settings-page", area: "integrations", path: ["opentofu", "lab"] })} }), true)`);
  await app.until(`(document.querySelector('.us-sec[aria-labelledby="int-reach"] ul.us-rows')?.getAttribute('aria-label') ?? '').includes('Lab')`, 10_000);
  const early = (await toasts(app)).includes("was not raised");
  await press(app, /^Admin$/, CAN);
  const second = await asks(app, "Raise Lab to Admin?");
  const told = await until(async () => (await toasts(app)).includes(`${who} was not raised to Admin.`), 12_000);
  await sleep(300);
  const words = String(await sheetText(app));
  verdict("straight to another profile", tag, [
    ...(first ? [`${who}'s page asks ${first}`] : []),
    ...(second ? [`Lab's page asks ${second}`] : []),
    ...(early ? ["the refusal came before the page was left: nothing was crossed"] : []),
    ...(told ? [] : [`the toast says ${J(await toasts(app))}`]),
    ...(words.includes("Raise Lab to Admin?") && !words.includes(REFUSED) ? [] : [`Lab's confirm says ${J(words)}`]),
  ], `${who}'s refusal is in a toast alone, Lab's confirm its own`);
  await app.run("(delete globalThis.__refuse, delete globalThis.__refuseIn, true)");
  await press(app, /^Cancel$/);
  await closed(app);
}

/** Sign in again on a profile whose way in the catalog dropped: the sheet says so, and offers nothing that would save. */
async function wayGone(app, tag, finger) {
  await press(app, /^Sign in again$/, SIGN_IN);
  const other = await asks(app, "Sign in to Email again");
  await sleep(400);
  await picture(app, "way-gone", tag);
  const { words, foot, bad } = await confirm(app, finger);
  verdict("way-gone", tag, [
    ...bad,
    ...(other ? [`it asks ${other}`] : []),
    ...(words.includes("Mail signed in a way this Pill does not offer now. To connect again, add a new profile.") && !/Update|Save|provider/i.test(words) ? [] : [J(words)]),
    ...(J(foot) === J(["Close"]) ? [] : [`foot ${J(foot)}`]),
  ], "says the way is gone, with Close alone");
  await press(app, /^Close$/);
  await closed(app);
  const went = await app.run("globalThis.__sent");
  if (went.length) missed.push(`${tag}: a way that is gone sent ${J(went)}`);
}

const VIEWS = [
  ["desktop", 1440, 900, false],
  ["tablet", 834, 1194, true],
  ["phone", 390, 844, true],
].filter(([view]) => !process.env.SHOTS_VIEWS || process.env.SHOTS_VIEWS.split(",").includes(view));
const MODES = ["ink", "paper"].filter((m) => !process.env.SHOTS_MODES || process.env.SHOTS_MODES.split(",").includes(m));

for (const [view, width, height, finger] of VIEWS) {
  let app, node;
  try {
    app = await openApp({ width, height, plugins: BEFORE, restartable: true, listen: true, hover: !finger });
    if (finger) await app.send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 5 });
    await app.send("Page.addScriptToEvaluateOnNewDocument", { source: LINE });
    // The page is left first, so its line is not dialled while the hub is away.
    await app.send("Page.navigate", { url: "about:blank" });
    node = await liveNode(app);
    const made = {};
    for (const [integration_id, slug, name, capability_tier] of [["opentofu", "work", "Work", "read_only"], ["opentofu", "client", "Client", "read_only"], ["opentofu", "lab", "Lab", "standard"], ["rippling", "work", "Work", "read_only"], ["rippling", "team", "Team", "standard"]]) {
      const kept = cmd(app.hub, "integration.connect", { integration_id, default_node: node.id });
      const added = cmd(app.hub, "integration.profile_add", { integration_id, name, slug, capability_tier });
      const id = createdId(added);
      if (!id || levelNow(app, id) !== capability_tier) throw new Error(`no ${integration_id} profile at ${capability_tier}: ${J(kept)} ${J(added)}`);
      for (const found of [{ auth_state: "ok" }, ...(slug === "team" ? [{ auth_state: "expired", reason: OUT }] : [])])
        execFileSync(HUB, ["cmd", "hub.integration_profile_checked", J({ profile: id, ...found }), "--as-hub", "--data", app.hub], { stdio: ["ignore", "pipe", "pipe"] });
      made[`${integration_id}/${slug}`] = id;
    }
    cmd(app.hub, "integration.connect", { integration_id: "emails", default_node: node.id });
    const mailed = cmd(app.hub, "integration.profile_add", { integration_id: "emails", name: "Mail", slug: "mail", provider: "retired", capability_tier: "read_only", fields: { email: "sam@northfield.example" } });
    const mail = createdId(mailed);
    if (!mail) throw new Error(`no Email profile: ${J(mailed)}`);
    execFileSync(HUB, ["cmd", "hub.integration_profile_checked", J({ profile: mail, auth_state: "expired" }), "--as-hub", "--data", app.hub], { stdio: ["ignore", "pipe", "pipe"] });
    const wayNow = () => rows(app.hub, "integration_profile").find((p) => p.id === mail)?.provider ?? null;
    if (wayNow() !== "retired") throw new Error(`Mail signs in by ${J(wayNow())}`);
    const project = rows(app.hub, "project").find((p) => p.name === PLACE)?.id;
    const tofu = ["work", "client", "lab"].map((slug) => made[`opentofu/${slug}`]);
    cmd(app.hub, "integration.set_access", { place: { kind: "project", project }, integration_id: "opentofu", all_profiles: false, max_capability_tier: "standard", profiles: tofu.map((profile) => ({ profile, max_capability_tier: levelNow(app, profile) })) });
    if (J(tofu.map((p) => givenNow(app, project, p))) !== J(["read_only", "read_only", "standard"])) throw new Error(`${PLACE} is given ${J(tofu.map((p) => givenNow(app, project, p)))}`);
    const every = rows(app.hub, "project").find((p) => p.name === EVERY)?.id;
    const whole = cmd(app.hub, "integration.set_access", { place: { kind: "project", project: every }, integration_id: "opentofu", all_profiles: true, max_capability_tier: "admin", profiles: [] });
    if (!rows(app.hub, "integration_access").some((a) => a.integration_id === "opentofu" && a.place?.project === every && a.all_profiles)) throw new Error(`${EVERY} is not set to Every profile: ${J(whole)}`);
    await app.restartHub(undefined, { PILL_HUB_PLUGINS: SHIPPED });
    const refused = cmd(app.hub, "integration.profile_add", { integration_id: "opentofu", name: "New", slug: "new", capability_tier: "read_only" });
    if (createdId(refused)) missed.push(`${view}: the hub still offers Read-only for OpenTofu: the profile is no legacy one`);
    if (wayNow() !== null) missed.push(`${view}: the hub keeps the way its catalog dropped: ${J(wayNow())}`);

    for (const mode of MODES) {
      const tag = `${view}-${mode === "ink" ? "dark" : "light"}`;
      const phone = view === "phone";
      // A raise is for good, so each mode has a profile of its own to raise.
      const [slug, who] = mode === "ink" ? ["work", "Work"] : ["client", "Client"];
      const work = made[`opentofu/${slug}`];
      try {
        await profilePage(app, mode, ["opentofu", slug], CHOOSE);
        const stops = (await app.run(SEEN)).stops;
        await shot(app, "dropped-several", tag, { line: CHOOSE, choices: ["Standard", "Admin"], scopes: false, finger, phone });
        if (!finger) await hovered(app, tag);

        /** Called off by `how`: nothing was sent, the hub's row is as it was, and neither choice is taken. */
        const untouched = async (how) => {
          await closed(app);
          await sleep(300);
          const went = await app.run("globalThis.__sent");
          const { choices } = await app.run(SEEN);
          const bad = [...(went.length ? [`sent ${J(went)}`] : []), ...(levelNow(app, work) === "read_only" ? [] : [`the profile is at ${levelNow(app, work)}`]), ...(J(choices) === J(["Standard", "Admin"]) ? [] : [`choices ${J(choices)}`])];
          verdict(how, tag, bad, "nothing sent, still at read_only, neither choice taken");
        };
        // By keyboard: from the page's top, Tab alone comes to the choice.
        await app.run("(document.activeElement?.blur?.(), getSelection()?.removeAllRanges(), true)");
        let tabs = 0;
        while (tabs < 120 && !(await onChoice(app))) {
          await key(app, "Tab", 9);
          tabs++;
        }
        const first = await onChoice(app);
        if (!first) missed.push(`${tag}: ${tabs} Tabs never reach the choice (tabindex ${J(stops)})`);
        else {
          await key(app, "Enter", 13, "\r");
          await sleep(300);
          const entered = (await app.run(`!!${SHEET}`)) ? "Enter opens the confirm" : "Enter does nothing (the kit's radio: Space and the arrows choose)";
          if (await app.run(`!!${SHEET}`)) {
            await key(app, "Escape", 27);
            await untouched("Enter, then Escape");
          }
          await key(app, " ", 32, " ");
          const other = await asks(app, `Raise ${who} to Standard?`);
          if (other) missed.push(`${tag}: Space on ${first} asks ${other}`);
          await key(app, "Escape", 27);
          await untouched("Space, then Escape");
          const back = await until(() => onChoice(app), 3000);
          await key(app, "ArrowRight", 39);
          const admin = await asks(app, `Raise ${who} to Admin?`);
          if (admin) missed.push(`${tag}: the arrow from ${J(back)} asks ${admin}`);
          await key(app, "Escape", 27);
          await untouched("the arrow, then Escape");
          notes.push(`${tag}: tabindex ${J(stops)}, ${tabs} Tabs to ${first}; ${entered}; the focus back on ${J(back)} after Escape`);
        }

        // By pointer: each choice asks for its own level, twice over for the one called off.
        for (const [to, name] of [["Standard", ""], ["Admin", ""], ["Standard", "dropped-confirm"]]) {
          await press(app, new RegExp(`^${to}$`), CAN);
          const other = await asks(app, `Raise ${who} to ${to}?`);
          if (other) missed.push(`${tag}: a press on ${to} asks ${other}`);
          if (name) {
            await sleep(400);
            await picture(app, name, tag);
            const { words, foot, bad } = await confirm(app, finger);
            verdict(name, tag, [...bad, ...(words.includes(PLACES) && !/sign|grant/i.test(words) ? [] : [J(words)]), ...(J(foot) === J(["Cancel", "Raise"]) ? [] : [`foot ${J(foot)}`])], "asks first, with no word of a sign-in");
          } else {
            await press(app, /^Cancel$/);
            await untouched(`${to}, then Cancel`);
          }
        }
        // Refused: the confirm stays and says why, and nothing says it was raised.
        await app.run(`(globalThis.__refuse = ${J(REFUSED)}, true)`);
        await press(app, /^Raise$/);
        await until(async () => String(await sheetText(app)).includes(REFUSED), 5000);
        await sleep(400);
        await picture(app, "dropped-refused", tag);
        {
          const { words, foot, bad } = await confirm(app, finger);
          const { choices } = await app.run(SEEN);
          const went = await app.run("globalThis.__sent");
          verdict("dropped-refused", tag, [
            ...bad,
            ...(words.includes(`Raise ${who} to Standard?`) && words.includes(REFUSED) ? [] : [`the confirm says ${J(words)}`]),
            ...(J(foot) === J(["Cancel", "Raise"]) ? [] : [`foot ${J(foot)}`]),
            ...((await toasts(app)) ? [`a toast: ${J(await toasts(app))}`] : []),
            ...(levelNow(app, work) === "read_only" ? [] : [`the profile is at ${levelNow(app, work)}`]),
            ...(J(choices) === J(["Standard", "Admin"]) ? [] : [`choices ${J(choices)}`]),
            ...(J(went) === J(["integration.profile_update"]) ? [] : [`sent ${J(went)}`]),
          ], "the reason in the confirm, no toast, the profile still at read_only");
        }

        // Taken: the page's own write to the hub, with no other sheet on the way.
        await app.run("(delete globalThis.__refuse, true)");
        await press(app, /^Raise$/);
        const shut = await until(() => app.run("!document.querySelector('.u-sheet')"), 5000);
        const at = await until(() => levelNow(app, work) === "standard" && "standard", 5000);
        const told = await until(async () => (await toasts(app)).includes(`${who} raised to Standard`), 3000);
        await until(async () => (await app.run(SEEN))?.line === null, 5000);
        const went = await app.run("globalThis.__sent");
        const reach = await placeSays(app);
        const wide = await placeSays(app, EVERY);
        verdict("raise", tag, [
          ...(shut ? [] : [`a sheet is up: ${J(String(await sheetText(app)).slice(0, 200))}`]),
          ...(at ? [] : [`the hub's row is at ${levelNow(app, work)}`]),
          ...(told ? [] : [`the toast says ${J(await toasts(app))}`]),
          ...(J(went) === J(Array(2).fill("integration.profile_update")) ? [] : [`sent ${J(went)}`]),
          ...(reach === "No access" && givenNow(app, project, work) === "read_only" ? [] : [`${PLACE} says ${J(reach)}, given ${givenNow(app, project, work)}`]),
          ...(wide === "Every profile, standard" ? [] : [`${EVERY} says ${J(wide)}`]),
        ], `the hub's row at standard, said in a toast, with no sign-in opened; ${PLACE} still has none, ${EVERY} rose to it`);
        await shot(app, "dropped-raised", tag, { line: null, choices: ["Standard*", "Admin"], scopes: true, finger, phone });

        await crossed(app, tag, who);
        if (levelNow(app, work) !== "standard" || levelNow(app, made["opentofu/lab"]) !== "standard") missed.push(`${tag}: a refused raise moved a profile`);
        await profilePage(app, mode, ["opentofu", "lab"], "Standard");
        await shot(app, "offered", tag, { line: null, choices: ["Standard*", "Admin"], scopes: true, finger, phone });
        // What the confirm says of places, in use: Cobalt works at Standard before the raise and after it, Harbor launch rises.
        const lab = made["opentofu/lab"];
        const before = await placeSays(app);
        const low = await placeSays(app, EVERY);
        await press(app, /^Admin$/, CAN);
        const other = await asks(app, "Raise Lab to Admin?");
        const { words } = await confirm(app, finger);
        await press(app, /^Raise$/);
        await until(() => levelNow(app, lab) === "admin", 5000);
        const held = await until(async () => String((await app.run(SEEN))?.words ?? "").includes(`Held lower in ${PLACE}. Change it under Access.`), 5000);
        const after = await placeSays(app);
        const high = await placeSays(app, EVERY);
        verdict("raise, a place given it", tag, [
          ...(other ? [`Admin asks ${other}`] : []),
          ...(words.includes(PLACES) ? [] : [J(words)]),
          ...(levelNow(app, lab) === "admin" ? [] : [`the profile is at ${levelNow(app, lab)}`]),
          ...(before === "Standard" && after === "Standard" && givenNow(app, project, lab) === "standard" ? [] : [`${PLACE} was ${J(before)}, is ${J(after)}, given ${givenNow(app, project, lab)}`]),
          ...(low === "Every profile, standard" && high === "Every profile, admin" ? [] : [`${EVERY} was ${J(low)}, is ${J(high)}`]),
          ...(held ? [] : [`Can do says ${J((await app.run(SEEN))?.words)}`]),
        ], `${PLACE} keeps Standard, and Can do says so; ${EVERY} rose to Admin`);
        await shot(app, "raised-held", tag, { line: null, choices: ["Standard", "Admin*"], scopes: true, finger, phone });
        // Put back for the next mode.
        cmd(app.hub, "integration.profile_update", { profile: lab, capability_tier: "standard" });
        await profilePage(app, mode, ["rippling", "work"], RAISE);
        await shot(app, "dropped-one", tag, { line: RAISE, presses: ["Raise to Standard"], scopes: false, finger, phone });
        await profilePage(app, mode, ["rippling", "team"], "Standard");
        await signedOut(app, tag);
        await profilePage(app, mode, ["emails", "mail"], "Level");
        await wayGone(app, tag, finger);
      } catch (e) {
        missed.push(`${tag}: ${String(e.message ?? e).slice(0, 300)}`);
      }
    }
    const errors = app.said.filter((s) => s.level === "error").map((s) => s.text.slice(0, 300));
    notes.push(`${view}: ${errors.length} console or page errors`);
    if (errors.length) missed.push(`${view}: the page said ${J([...new Set(errors)].slice(0, 6))}`);
  } catch (e) {
    missed.push(`${view}: ${String(e.message ?? e).slice(0, 400)}`);
  } finally {
    await node?.stop().catch((e) => missed.push(`${view}: the node was not stopped: ${String(e.message ?? e).slice(0, 300)}`));
    await app?.close();
  }
}
const due = MODES.length * VIEWS.reduce((n, [, , , finger]) => n + (finger ? 9 : 10), 0);
if (taken !== due) missed.push(`${taken} pictures of ${due}`);
writeFileSync(join(out, "notes.txt"), `${notes.join("\n")}\n\n${missed.length ? `not as asked:\n  ${missed.join("\n  ")}` : "every picture as asked"}\n`);
console.log(notes.join("\n"));
console.log(`shots: ${taken} taken in ${out}${missed.length ? `\nnot as asked:\n  ${missed.join("\n  ")}` : ""}`);
process.exitCode = missed.length ? 1 : 0;
