// A contact's settings under a finger, drawn (the demo's hub and a headless browser): the Style chip and the Where it
// runs select are the same 36px pill in a 44px target on the phone and the tablet, the Style label stands level with
// its chip (stacked, and beside the list on a 13-inch iPad on its side), and a select is as wide as its words, its chevron the
// desktop's 7px after them however long the name. A pill beside a select is drawn as it is: a channel's Style
// chips, Change and Fresh after, a contact's Voice, New senders' quiet hours, a pre-approval's Match, a group's name and
// the address in Add your contact. The pages' own buttons are too, hovered as at rest, and paint 40 where they
// are as wide as a phone's page; a field's placeholder is 13px. Then what must not move: a capability's select, and the Pre-approve sheet's Where it
// runs, a field that fills its row. Every fault is collected, so a run on an older build
// (PILL_TOUCH_DIST) still pictures and measures each view. @2x screenshots to PILL_TOUCH_SHOTS.

import { test } from "node:test";
import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { mkdirSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { openApp } from "./browser.mjs";

const HUB = resolve(dirname(fileURLToPath(import.meta.url)), "../../../target/release/pill-hub");
const SHOTS = process.env.PILL_TOUCH_SHOTS || "/tmp/contact-touch-shots";
const dist = process.env.PILL_TOUCH_DIST || "";
const skip = !process.env.CHROME && "CHROME is not set";
const J = JSON.stringify;
const pause = (ms) => new Promise((r) => setTimeout(r, ms));
const asId = (prefix, n) => `${prefix}_01JDAS${String(n).padStart(20, "0")}`;
const contacts = (hub) => JSON.parse(execFileSync(HUB, ["get", "rows", J({ kind: "contact" }), "--data", hub]).toString()).result.map((r) => r.row);

const VIEWS = [
  { name: "desktop", width: 1440, height: 900, finger: false },
  { name: "tablet", width: 834, height: 1194, finger: true },
  { name: "tablet-landscape", width: 1194, height: 834, finger: true },
  { name: "tablet-13-landscape", width: 1366, height: 1024, finger: true, beside: true },
  { name: "phone", width: 390, height: 844, finger: true },
];
const MODES = [
  { name: "dark", mode: "ink" },
  { name: "light", mode: "paper" },
];

async function at(app, v, mode) {
  await app.send("Emulation.setTouchEmulationEnabled", v.finger ? { enabled: true, maxTouchPoints: 5 } : { enabled: false });
  await app.send("Emulation.setEmulatedMedia", { features: v.finger ? [{ name: "hover", value: "none" }, { name: "pointer", value: "coarse" }, { name: "any-hover", value: "none" }, { name: "any-pointer", value: "coarse" }] : [] });
  await app.send("Emulation.setDeviceMetricsOverride", { width: v.width, height: v.height, deviceScaleFactor: 2, mobile: v.width <= 600 });
  await app.send("Page.navigate", { url: "about:blank" });
  await app.send("Page.navigate", { url: `http://127.0.0.1:${app.port}/${mode === "paper" ? "?mode=paper" : ""}#/` });
  await app.until(`typeof __pill !== 'undefined' && !!__pill.assistant && document.documentElement.dataset.mode === ${J(mode)}`, 30_000);
  assert.equal(await app.run(`matchMedia('(pointer: coarse)').matches`), v.finger);
}
async function go(app, tab, sel) {
  await app.run(`__pill.go({ project: null, screen: ${J({ kind: "assistant", tab, sel })} })`);
  await app.until(`!!document.querySelector('.asx .adp .adh')`, 25_000);
  await pause(300);
}

/** The words' own box (a name cut short ends where its ellipsis does), a pill's box and its painted part (inside its clear border), in CSS pixels. */
const MEASURE = `(() => {
  const n = (x) => Math.round(x * 10) / 10;
  const box = (e) => { const r = e.getBoundingClientRect(), c = getComputedStyle(e); return { h: n(r.height), clip: c.backgroundClip, drawn: n(r.height - parseFloat(c.borderTopWidth) - parseFloat(c.borderBottomWidth)), mid: n((r.top + r.bottom) / 2), l: n(r.left), r: n(r.right), paintL: n(r.left + parseFloat(c.borderLeftWidth)) }; };
  const words = (e) => { const g = document.createRange(); g.selectNodeContents(e); return g.getBoundingClientRect(); };
  const sel = (s) => { if (!s) return null; const p = s.parentElement, v = p.querySelector(':scope > .sel-v'), ic = p.querySelector(':scope > .ic').getBoundingClientRect(), pill = p.getBoundingClientRect();
    return { ...box(s), says: s.selectedOptions[0]?.textContent, w: n(pill.width), room: n(p.parentElement.getBoundingClientRect().width), gap: v.getClientRects().length ? n(ic.left - Math.min(words(v).right, v.getBoundingClientRect().right - parseFloat(getComputedStyle(v).paddingRight))) : null, end: n(pill.right - ic.right) }; };
  const page = document.querySelector('.asx .adp'), sty = page.querySelector('[data-sec=channels] .styf, .lnsty .styf');
  const chip = sty?.querySelector('.styc'), label = sty?.querySelector('.styk');
  return { stacked: !!document.querySelector('.asx.astk'), phone: !!document.querySelector('.asx.aphn'),
    chip: chip && box(chip), label: label && { mid: n((words(label).top + words(label).bottom) / 2), l: n(words(label).left) },
    place: sel(page.querySelector('[data-sec=place] select') ?? document.querySelector('.arqf .awir select')), own: sel(page.querySelector('.aaddl select')), caps: [...page.querySelectorAll('.acapl select')].map(sel), others: [...page.querySelectorAll('.lnv select, .av select')].map(sel),
    sheet: sel(document.querySelector('.apd .awcmp select')), sheetFields: [...document.querySelectorAll('.apd .ainp')].map(box),
    pills: [...page.querySelectorAll('.lnsty .styc, .lnv > .u-btn.quiet:not(.lnlink), .lnnum, .ainp:not(textarea, .arn-in)')].map((e) => ({ says: e.getAttribute('aria-label') || e.textContent.trim() || e.labels?.[0]?.textContent.trim() || e.className, field: e.matches('.lnnum') ? n(e.querySelector('input').getBoundingClientRect().height) : null, wide: e.matches('.lnnum') ? n(e.querySelector('input').getBoundingClientRect().width) : null, ...box(e) })),
    btns: [...page.querySelectorAll('.btn, .u-btn')].filter((e) => e.getClientRects().length && !e.matches('.lnlink, .u-mp-chip, .u-mp-place, .arqf *, .awel-go *')).map((e) => ({ says: e.textContent.trim(), group: e.parentElement.matches('[role=group]:not(.arm)'), top: n(e.getBoundingClientRect().top), ...box(e) })),
    wide: [...document.querySelectorAll('.asx .arqf > .btn, .asx .awel-go > .btn')].map((e) => ({ says: e.textContent.trim(), ...box(e) })),
    hints: [...page.querySelectorAll('.ainp:not(textarea, .arn-in), .lnnum .u-input')].filter((e) => e.placeholder).map((e) => ({ says: e.placeholder, hint: getComputedStyle(e, '::placeholder').fontSize, typed: getComputedStyle(e).fontSize, even: getComputedStyle(e, '::placeholder').fontVariantNumeric.includes('tabular-nums') })), over: document.documentElement.scrollWidth - innerWidth };
})()`;

/** Painted 36px in a 44px target: the clear edge is only clear while the fill stops at it (`background-clip`). */
function painted(bad, what, b) {
  if (b.h !== 44 || b.drawn !== 36) bad.push(`${what}: ${b.drawn}px drawn in ${b.h}px, not 36 in 44`);
  if (b.clip !== "padding-box") bad.push(`${what}: its fill runs over its clear edge (background-clip ${b.clip})`);
}
/** The pills and fields beside a page's selects, `least` of them there. */
function beside(bad, what, m, least) {
  if (m.pills.length < least) bad.push(`${what}: ${m.pills.length} pills beside the selects, not ${least}`);
  for (const p of m.pills) {
    painted(bad, `${what} "${p.says}"`, p);
    if ((p.field ?? 44) !== 44) bad.push(`${what} "${p.says}": its field takes ${p.field}px, not 44`);
    if ((p.wide ?? 44) < 44) bad.push(`${what} "${p.says}": its field is ${p.wide}px wide, under 44`);
  }
}
/** The page's own buttons, those `named` among them; its fields' placeholders and typed words both the interface's 13px, so the first letter typed stands where the word did. */
function buttons(bad, what, m, named) {
  for (const w of named) if (!m.btns.some((b) => b.says.startsWith(w))) bad.push(`${what}: no "${w}"`);
  for (const b of m.btns) painted(bad, `${what} "${b.says}"`, b);
  const tops = [...new Set(m.btns.filter((b) => b.group).map((b) => b.top))];
  for (let i = 1; i < tops.length; i++) if (Math.abs(tops[i] - tops[i - 1] - 44) > 0.5) bad.push(`${what}: wrapped rows ${tops[i] - tops[i - 1]}px apart, not 44`);
  for (const h of m.hints) if (h.hint !== "13px" || h.typed !== "13px" || !h.even) bad.push(`${what} "${h.says}": placeholder ${h.hint} over ${h.typed}${h.even ? "" : ", its figures uneven"}`);
}
/** The phone's page-wide buttons, `least` of them: 40px in the 44 box. */
function wide(bad, what, m, least) {
  if (m.wide.length < least) bad.push(`${what}: ${m.wide.length} page-wide buttons, not ${least}`);
  for (const b of m.wide) if (b.h !== 44 || b.drawn !== 40 || b.clip !== "padding-box") bad.push(`${what} "${b.says}": ${b.drawn}px drawn in ${b.h}px (${b.clip}), not 40 in 44`);
}
/** A press's hover, whose fill is a shorthand: it stops at the clear edge still. */
async function hovered(app, bad, what, sel) {
  await app.send("DOM.enable");
  await app.send("CSS.enable");
  const { root } = await app.send("DOM.getDocument", { depth: 0 });
  const { nodeId } = await app.send("DOM.querySelector", { nodeId: root.nodeId, selector: sel });
  if (!nodeId) return void bad.push(`${what}: no ${sel}`);
  await app.send("CSS.forcePseudoState", { nodeId, forcedPseudoClasses: ["hover"] });
  const c = await app.run(`(() => { const c = getComputedStyle(document.querySelector(${J(sel)})); return { fill: c.backgroundColor, clip: c.backgroundClip }; })()`);
  await app.send("CSS.forcePseudoState", { nodeId, forcedPseudoClasses: [] });
  if (c.fill === "rgba(0, 0, 0, 0)" || c.clip !== "padding-box") bad.push(`${what} ${sel} hovered: ${c.fill}, ${c.clip}`);
}
/** A select sized to its words: the 36px pill in a 44px target, the chevron 7px after them and 11px from the end. */
function pill(bad, what, s) {
  if (!s) return void bad.push(`${what}: no select`);
  painted(bad, what, s);
  if (!(Math.abs(s.gap - 7) <= 1)) bad.push(`${what}: ${s.gap}px before the chevron, not 7 (${s.says})`);
  if (Math.abs(s.end - 11) > 1) bad.push(`${what}: the chevron ${s.end}px from the end, not 11`);
}
function style(bad, what, m) {
  if (!m.chip) return void bad.push(`${what}: no Style chip`);
  painted(bad, `${what} Style chip`, m.chip);
  if (!m.phone && Math.abs(m.label.mid - m.chip.mid) > 1) bad.push(`${what}: Style label ${Math.round((m.chip.mid - m.label.mid) * 10) / 10}px above its chip's centre`);
  if (m.phone && Math.abs(m.label.l - m.chip.paintL) > 1) bad.push(`${what}: the chip starts at ${m.chip.paintL}, its label at ${m.label.l}`);
}

test("a contact's settings and a channel's Setup on the hub, at five sizes, dark and light", { skip, timeout: 600_000 }, async (t) => {
  mkdirSync(SHOTS, { recursive: true });
  const app = await openApp({ width: 1440, height: 900, hover: true, dist, signal: t.signal });
  const bad = [];
  try {
    let noor;
    for (let i = 0; i < 300 && !(noor = contacts(app.hub).find((c) => c.name === "Noor" && c.access?.runs_at)); i++) await pause(200);
    assert.ok(noor, "the demo's Noor, set to run somewhere");
    for (const v of VIEWS)
      for (const { name: theme, mode } of MODES) {
        const tag = `${v.name}-${theme}`;
        await at(app, v, mode);
        await go(app, "approved", noor.id);
        await app.until(`!!document.querySelector('.asx [data-sec=place] select:not(:disabled)') && !!document.querySelector('.asx [data-sec=channels] .styc')`, 25_000);
        await app.run(`document.querySelector('.asx [data-sec=place]').scrollIntoView({ block: 'start' }); true`);
        await pause(300);
        await app.shot(join(SHOTS, `contact-${tag}.png`));
        const m = await app.run(MEASURE);
        console.log(`measured ${tag}: ${J({ stacked: m.stacked, chip: m.chip, label: m.label, place: m.place })}`);
        if (m.over > 0) bad.push(`${tag}: ${m.over}px sideways`);
        // The channel's Setup: its plugin's keys and settings, each with Change or Add, beside Runs on.
        await go(app, "lines", "line:iMessage");
        await app.until(`!!document.querySelector('.asx .lnv > .u-btn.quiet:not(.lnlink)')`, 25_000);
        await app.run(`document.querySelector('.asx .lnv > .u-btn.quiet:not(.lnlink)').scrollIntoView({ block: 'center' }); true`);
        await pause(300);
        await app.shot(join(SHOTS, `channel-setup-${tag}.png`));
        const c = await app.run(MEASURE);
        if (v.finger) {
          if (!c.pills.some((p) => /^(Change|Add) /.test(p.says))) bad.push(`${tag} channel Setup: no Change or Add`);
          beside(bad, `${tag} channel Setup`, c, 1);
          for (const s of c.others) pill(bad, `${tag} channel Setup "${s.says}"`, s);
        }
        if (!v.finger) {
          // A mouse keeps the desktop's 32px controls, its label level with its chip.
          if (m.place?.h !== 32 || m.place.drawn !== 32) bad.push(`${tag}: Where it runs ${m.place?.drawn} in ${m.place?.h}, not 32`);
          if (m.chip?.h !== 32 || Math.abs(m.label.mid - m.chip.mid) > 1) bad.push(`${tag}: Style chip ${m.chip?.h}, label off by ${m.chip.mid - m.label.mid}`);
          continue;
        }
        if (m.stacked === !!v.beside) bad.push(`${tag}: ${m.stacked ? "stacked" : "beside the list"}`);
        style(bad, tag, m);
        pill(bad, `${tag} Where it runs`, m.place);
        buttons(bad, tag, m, ["Undo", "Block", "Remove"]);
        buttons(bad, `${tag} channel Setup`, c, ["Change", "Remove channel"]);
        await go(app, "approved", noor.id);
        await app.until(`!!document.querySelector('.asx .adp .btn.bad') && !!document.querySelector('.asx .adp .aacts .btn.ghost')`, 25_000);
        await hovered(app, bad, tag, ".asx .adp .btn.bad");
        await hovered(app, bad, tag, ".asx .adp .aacts .btn.ghost");
      }
    assert.deepEqual(bad, [], `\n${bad.join("\n")}`);
  } finally {
    await app.close();
  }
});

/** A Voice row as StyleField.tsx draws it, put in the page's first Style: no plugin that ships offers voices yet. */
const VOICE = `(() => {
  const f = document.querySelector('.asx [data-sec=channels] .styf'), k = document.createElement('span'), v = document.createElement('div');
  k.className = 'styk'; k.textContent = 'Voice'; v.className = 'styv';
  v.innerHTML = '<label class="fld"><span class="sr">Voice</span><input type="text" placeholder="The plugin’s own"></label>';
  f.append(k, v);
  const n = (x) => Math.round(x * 10) / 10, w = document.createRange(); w.selectNodeContents(k);
  const e = v.firstChild, r = e.getBoundingClientRect(), c = getComputedStyle(e), l = w.getBoundingClientRect();
  const out = { h: n(r.height), drawn: n(r.height - parseFloat(c.borderTopWidth) - parseFloat(c.borderBottomWidth)), clip: c.backgroundClip, off: n((r.top + r.bottom) / 2 - (l.top + l.bottom) / 2) };
  k.remove(); v.remove();
  return out;
})()`;

test("the assistant's other pages under a finger: every select, and every pill beside one; Pre-approve's sheet as it was", { skip, timeout: 900_000 }, async (t) => {
  mkdirSync(SHOTS, { recursive: true });
  const app = await openApp({ width: 834, height: 1194, dist, signal: t.signal });
  const faults = [];
  try {
    for (const v of VIEWS)
      for (const { name: theme, mode } of MODES) {
        const tag = `${v.name}-${theme}`;
        // A mouse's desktop is pictured; what is checked is a finger's.
        const bad = v.finger ? faults : [];
        const shot = async (what, to = null) => {
          if (to) await app.run(`document.querySelector(${J(to)}).scrollIntoView({ block: 'center' }); true`);
          await pause(300);
          await app.shot(join(SHOTS, `${what}-${tag}.png`));
          return app.run(MEASURE);
        };
        await at(app, v, mode);
        await app.run(`__pill.assistant.fixture({})`);

        // Sam runs in "Home Server, Isolated VM"; Custom instructions opened under the chip.
        await go(app, "approved", asId("ctc", 2));
        await app.run(`document.querySelector('.asx [data-sec=channels] .styc').click(); true`);
        await app.until(`!!document.querySelector('.stylb')`);
        await app.run(`[...document.querySelectorAll('.stylb .pkn')].find((e) => e.textContent === 'Custom').closest('[data-slot=listbox-item], ui-listbox-item').click(); true`);
        await app.until(`!!document.querySelector('.asx .stya')`);
        await app.run(`document.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true })); true`);
        let m = await shot("custom-style", ".asx [data-sec=channels]");
        style(bad, `${tag} Sam`, m);
        pill(bad, `${tag} Sam's Where it runs`, m.place);
        buttons(bad, `${tag} Sam`, m, ["Conversation"]);
        const voice = await app.run(VOICE);
        painted(bad, `${tag} Voice`, voice);
        if (!m.phone && Math.abs(voice.off) > 1) bad.push(`${tag}: Voice label ${voice.off}px off its field's centre`);

        // Ali is Fine-tuned: Memory and Contact wiki are selects in the capabilities' card.
        await go(app, "approved", asId("ctc", 3));
        m = await app.run(MEASURE);
        if (!m.caps.length) bad.push(`${tag}: no capability select`);
        for (const c of m.caps) pill(bad, `${tag} capability "${c.says}"`, c);

        await go(app, "lines", "line:Telegram");
        m = await shot("channel");
        if (!m.others.length) bad.push(`${tag}: no channel select`);
        for (const c of m.others) pill(bad, `${tag} channel "${c.says}"`, c);
        beside(bad, `${tag} channel`, m, 3);
        buttons(bad, `${tag} channel`, m, []);
        if (!m.hints.some((h) => h.says === "Never")) bad.push(`${tag} channel: no "Never"`);

        await go(app, "requests", "new-senders");
        m = await shot("new-senders");
        if (!m.others.length) bad.push(`${tag}: no New senders select`);
        for (const c of m.others) pill(bad, `${tag} New senders "${c.says}"`, c);
        beside(bad, `${tag} quiet hours`, m, 2);

        // A request: Where it runs in the page, or in the phone's foot; a group's, with its name's field.
        await go(app, "requests", asId("arq", 1));
        m = await shot("request", v.width <= 600 ? null : ".asx [data-sec=place]");
        pill(bad, `${tag} request's Where it runs`, m.place);
        buttons(bad, `${tag} request`, m, m.phone ? ["Show photo"] : ["Show photo", "Approve as", "Reply once"]);
        if (m.phone) wide(bad, `${tag} request`, m, 2);
        await go(app, "requests", asId("arq", 2));
        m = await shot("request-group", ".asx [data-sec=name]");
        pill(bad, `${tag} group request's Where it runs`, m.place);
        beside(bad, `${tag} group request`, m, 1);

        // Someone pre-approved: Match's three fields over Where it runs.
        await go(app, "requests", asId("apv", 2));
        m = await shot("preapproved", ".asx .akv > .ain .ainp");
        pill(bad, `${tag} pre-approved Where it runs`, m.place);
        beside(bad, `${tag} pre-approved Match`, m, 3);
        buttons(bad, `${tag} pre-approved`, m, ["48 hours", "7 days", "No expiry"]);
        await shot("preapproved-place", ".asx [data-sec=place]");

        await go(app, "approved", "you-0");
        await app.run(`[...document.querySelectorAll('.asx .adp button')].find((b) => b.textContent.trim() === 'Add your contact').click(); true`);
        await app.until(`!!document.querySelector('.asx .aaddl .ainp')`);
        m = await shot("add-your-contact", ".asx .aaddl");
        pill(bad, `${tag} Add your contact's Channel`, m.own);
        beside(bad, `${tag} Add your contact`, m, 1);
        buttons(bad, `${tag} Add your contact`, m, ["Add as you", "Cancel"]);

        // The Pre-approve sheet's own: fields, 44px drawn, Where it runs as wide as its row.
        await go(app, "approved", asId("ctc", 2));
        await app.until(`!!document.querySelector('.asx .apreb')`);
        await app.run(`document.querySelector('.asx .apreb').click(); true`);
        await app.until(`!!document.querySelector('.apd .awcmp select')`);
        await pause(300);
        m = await shot("preapprove", ".apd .awcmp");
        if (m.sheet.drawn !== 44 || Math.abs(m.sheet.w - m.sheet.room) > 1) bad.push(`${tag}: Pre-approve's Where it runs ${m.sheet.drawn}px, ${m.sheet.w} of ${m.sheet.room} wide`);
        if (!m.sheetFields.length || m.sheetFields.some((f) => f.drawn !== 44)) bad.push(`${tag}: Pre-approve's fields ${J(m.sheetFields.map((f) => f.drawn))}, not 44`);

        // A contact's Chat: Open thread on its card, whose own fill (raised on a dark phone) stops at the clear edge too.
        await at(app, v, mode);
        await app.run(`__pill.assistant.fixture({})`);
        await go(app, "approved", asId("ctc", 2));
        await app.until(`!!document.querySelector('.asx .adp .aviewh [data-slot=segmented-control-item]')`);
        await app.run(`[...document.querySelectorAll('.asx .adp .aviewh [data-slot=segmented-control-item]')].find((b) => b.textContent.trim() === 'Chat').click(); true`);
        await app.until(`!!document.querySelector('.asx .adp .athc > .btn')`);
        m = await shot("contact-chat", ".asx .adp .athc > .btn");
        buttons(bad, `${tag} Chat`, m, ["Open thread"]);

        // The first time: one button, as wide as a phone's page.
        await at(app, v, mode);
        await app.run(`__pill.assistant.fixture({ firstTime: true })`);
        await app.run(`__pill.go({ project: null, screen: { kind: "assistant" } })`);
        await app.until(`!!document.querySelector('.asx .awel-go > .btn')`, 25_000);
        await pause(300);
        await app.shot(join(SHOTS, `first-time-${tag}.png`));
        const first = await app.run(`(() => { const e = document.querySelector('.asx .awel-go > .btn'), c = getComputedStyle(e), h = e.getBoundingClientRect().height; return { says: e.textContent.trim(), h, drawn: h - parseFloat(c.borderTopWidth) - parseFloat(c.borderBottomWidth), clip: c.backgroundClip }; })()`);
        if (v.width <= 600) wide(bad, `${tag} first time`, { wide: [first] }, 1);
        else painted(bad, `${tag} first time "${first.says}"`, first);
      }
    assert.deepEqual(faults, [], `\n${faults.join("\n")}`);
  } finally {
    await app.close();
  }
});
