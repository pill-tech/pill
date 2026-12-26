// Pictures of the setup sheets whose page addresses and examples are longer than a phone is wide: the UI quality gate's
// Layer 3 (engineering/ui-quality-gate) for the link's short label and the placeholder's ellipsis, at desktop (1440x900,
// a mouse), tablet (834x1194, a finger) and phone (390x844, a finger), in Ink (dark) and Paper (light):
//
//   sentinel   three 36-character IDs, a sign-in with one way (in words, not a select), and the Microsoft Entra page its
//              secret is made on (an address with a `#view/…`). No other built-in has one way in words, so while it is held
//              back from the catalog, with no sheet to open, its pictures are left out and the notes say so
//   pagerduty  a select whose line is the field's own, whichever region is chosen, above steps that hold its page's link
//              (integrations-byo-oauth-shots.mjs measures a step's links)
//   datadog    a select whose names carry their addresses, alone on its sheet (a hosted server: no key, so no link)
//   zoho-cliq  the same above steps and a key's fields
//   slack      a page whose address carries an app manifest of a thousand characters, in its first step
//   outlook    Email's own sign-in with Microsoft: the Entra page, then a 36-character ID
//   defectdojo the longest hint a built-in's option has, chosen: three lines or so where there was one
//   aws        two ways in, one named too long for a segmented control: a select, the way's line under it
//   argocd     a page whose label is longer than the sheet is wide: cut with an ellipsis, its icon still beside it
//   long-host  GitLab's own server typed as a lookalike's: the host wraps and is read to its end, only the path is cut
//   runs-on    Grafana's "Runs on" where there is a choice of machines (the rich demo's second machine is up)
//
// Each is measured too: every link is one line (but the long host's), its host is never cut, is said without a query or a fragment and goes to an `https` address, and
// no two are named the same to a screen reader; every example wider than its field ends in an ellipsis; a select is
// filled as a field is, never as the sheet, shows a name it does not cut, and on a phone fills the column with its words on
// the edge the fields' words start on; a hint asked for is drawn whole, in view, over nothing; code is in the links' face; nothing scrolls sideways. A miss is a failure
// (exit 1).
//
//   CHROME=… node test/integrations-link-labels-shots.mjs [folder]   (default $SHOTS_DIR or /tmp/link-labels-shots)
//   SHOTS_VIEWS=desktop,tablet,phone  SHOTS_MODES=ink,paper  SHOTS_DIST=<built app>
//   SHOTS_MEASURE=0: pictures alone (an app built before the change, to set beside this one)

import { mkdirSync, writeFileSync } from "node:fs";
import { join, resolve } from "node:path";
import { openApp } from "./browser.mjs";
import { STUB as MACHINE } from "./integrations-stand-in.mjs";
import { load } from "./ts.mjs";

const { hidden } = await load("settings/integrations/catalog");

const out = resolve(process.argv[2] ?? process.env.SHOTS_DIR ?? "/tmp/link-labels-shots");
mkdirSync(out, { recursive: true });
const MEASURE = process.env.SHOTS_MEASURE !== "0";
const J = JSON.stringify;
const wait = (ms) => new Promise((r) => setTimeout(r, ms));
const taken = [];
const missed = [];
const notes = [];

async function open(app, mode) {
  await app.send("Page.navigate", { url: "about:blank" });
  await wait(300);
  await app.send("Page.navigate", { url: `http://127.0.0.1:${app.port}/${mode === "paper" ? "?mode=paper" : ""}#/` });
  await app.until(`typeof __pill !== 'undefined' && !!document.querySelector('.col') && document.documentElement.dataset.mode === ${J(mode)}`, 30_000);
  await wait(400);
}

/** The sheet's links and its plain fields, as drawn. */
const MEASURED = `(() => {
  const shown = (e) => e.getClientRects().length > 0;
  const links = [...document.querySelectorAll('.u-sheet .um-int-where .um-int-link')].filter(shown).map((a) => {
    const t = a.querySelector('.um-int-link-t');
    const [h, p] = [t.querySelector('.um-int-link-h'), t.querySelector('.um-int-link-p')];
    const hr = h.getBoundingClientRect();
    const hostWhole = h.scrollWidth <= h.clientWidth + 1 && hr.right <= innerWidth && [...document.querySelectorAll('.u-sheet')].every((s) => hr.right <= s.getBoundingClientRect().right);
    const [w, i, box] = [t.getBoundingClientRect(), a.querySelector('.u-ic').getBoundingClientRect(), a.closest('.um-int-where').getBoundingClientRect()];
    return { named: a.textContent.replace(/\\s+/g, ' ').trim(), ends: getComputedStyle(p).textOverflow, hostWhole, beside: i.width > 0 && i.left >= w.right && i.left - w.right <= 12 && i.right <= box.right + 1 && Math.abs(i.top + i.height / 2 - (w.top + w.height / 2)) <= 2, says: t.textContent.trim(), href: a.href, lines: Math.round(t.getBoundingClientRect().height / parseFloat(getComputedStyle(t).lineHeight)), cut: p.scrollWidth > p.clientWidth, wide: Math.round(a.getBoundingClientRect().width), tall: Math.round(a.getBoundingClientRect().height) };
  });
  const c = document.createElement('canvas').getContext('2d');
  const fields = [...document.querySelectorAll('.u-sheet input.u-input')].filter((i) => shown(i) && i.placeholder && !i.value).map((i) => {
    const s = getComputedStyle(i);
    c.font = s.font;
    const room = i.clientWidth - parseFloat(s.paddingLeft) - parseFloat(s.paddingRight);
    return { example: i.placeholder, over: c.measureText(i.placeholder).width > room, ends: s.textOverflow, focused: i === document.activeElement };
  });
  const fill = (e) => getComputedStyle(e).backgroundColor;
  const field = [...document.querySelectorAll('.u-sheet input.u-input')].find(shown);
  const starts = (e, column) => { const c = getComputedStyle(e); return Math.round((e.getBoundingClientRect().left + parseFloat(c.borderLeftWidth) + parseFloat(c.paddingLeft) - column.getBoundingClientRect().left) * 10) / 10; };
  const bodyOf = (e) => { let b = e.parentElement; while (b && !/auto|scroll/.test(getComputedStyle(b).overflowY)) b = b.parentElement; return b; };
  // A sheet with no plain field has its sealed ones to stand on the same edge as; one with neither (Datadog's) has none.
  const sealed = [...document.querySelectorAll('.u-sheet textarea.um-secret-in')].find(shown);
  const fieldStarts = field ? starts(field, field) : sealed ? starts(sealed, sealed.closest('.um-int-f')) : null;
  const selects = [...document.querySelectorAll('.u-sheet .um-int-f > .sel > select')].filter(shown).map((s) => {
    const [f, pill] = [s.closest('.um-int-f'), s.parentElement];
    const v = pill.querySelector('.sel-v');
    const says = s.selectedOptions[0]?.textContent.trim() ?? '';
    const inks = getComputedStyle(s);
    // Laid out beside it, as Select.tsx's own \`clipped\` does: a canvas's measure can overshoot the words' real width.
    const laid = document.createElement('span');
    laid.style.cssText = 'position:absolute;visibility:hidden;white-space:pre;font:' + inks.font + ';letter-spacing:' + inks.letterSpacing;
    laid.textContent = says;
    pill.append(laid);
    const need = laid.getBoundingClientRect().width;
    laid.remove();
    const cut = v.getClientRects().length ? v.scrollWidth > v.clientWidth : need > s.getBoundingClientRect().width - parseFloat(inks.paddingLeft) - parseFloat(inks.paddingRight) + 0.5;
    // Where its words start, from its column's edge: of what is seen, the words over it under a finger, else its own.
    const seen = v.getClientRects().length ? v : s;
    const p = f.querySelector('.u-field-h');
    const [pr, br] = [p?.getBoundingClientRect(), bodyOf(f)?.getBoundingClientRect()];
    let next = f;
    while (next && !next.nextElementSibling && !next.matches('.u-sheet')) next = next.parentElement;
    const below = next?.nextElementSibling?.getBoundingClientRect();
    const hintWhole = !!pr && !!br && pr.height > 0 && p.scrollHeight <= p.clientHeight + 1 && p.scrollWidth <= p.clientWidth + 1 && pr.top >= br.top && pr.bottom <= br.bottom && pr.top >= s.getBoundingClientRect().bottom && (!below?.height || below.top >= pr.bottom);
    return { is: f.dataset.k, fill: fill(s), says, cut, starts: starts(seen, f), hintWhole, hintLines: pr ? Math.round(pr.height / parseFloat(getComputedStyle(p).lineHeight)) : 0, hint: f.querySelector('.u-field-h')?.textContent.trim() ?? '', short: Math.round(f.getBoundingClientRect().width - s.getBoundingClientRect().width) };
  });
  const words = [...document.querySelectorAll('.u-sheet .um-int-inputs .um-int-f > .um-int-v')].filter(shown).map((e) => ({ is: e.parentElement.dataset.k, says: e.textContent.trim(), hint: e.parentElement.querySelector('.u-field-h')?.textContent.trim() ?? '' }));
  const phone = document.documentElement.dataset.uAt === 'phone';
  const face = (e) => getComputedStyle(e).fontFamily;
  const link = document.querySelector('.u-sheet .um-int-link');
  const codes = [...document.querySelectorAll('.u-sheet .um-int-setup code')].filter(shown).map((e) => ({ says: e.textContent.slice(0, 40), same: !link || face(e) === face(link) }));
  return { links, fields, selects, words, phone, fieldStarts, codes, fieldFill: field ? fill(field) : '', sheetFill: fill(document.querySelector('.u-sheet')), framed: (() => { const s = document.querySelector('.u-sheet'); const x = s.querySelector('.u-sheet-x')?.getBoundingClientRect(); const b = s.getBoundingClientRect(); return !!x && x.top >= b.top && s.scrollTop === 0; })(), sideways: document.documentElement.scrollWidth - innerWidth };
})()`;

async function shot(app, name, tag, { links, long, cut = false, select = "", hint = "", words = "", wraps = false }) {
  const file = `${name}-${tag}.png`;
  try {
    await app.until(`!/Update ready/.test(document.body.innerText)`, 15_000).catch(() => notes.push(`${file}: the update notice was still up`));
    await wait(450);
    const m = await app.run(MEASURED);
    const g = await app.send("Page.captureScreenshot", { format: "png" });
    writeFileSync(join(out, file), Buffer.from(g.data, "base64"));
    taken.push(file);
    const bad = [
      ...(m.links.length < links ? [`${m.links.length} links, want ${links}`] : []),
      ...m.links.filter((l) => (wraps ? l.lines < 2 : l.lines !== 1)).map((l) => `a link of ${l.lines} lines: ${l.says.slice(0, 80)}`),
      ...m.links.filter((l) => /[?#]/.test(l.says) || !l.href.startsWith("https://")).map((l) => `a link says ${l.says.slice(0, 80)}`),
      ...(new Set(m.links.map((l) => l.named)).size < m.links.length ? ["two links with one name"] : []),
      ...m.links.filter((l) => !l.hostWhole).map((l) => `a host is cut: ${l.says.slice(0, 80)}`),
      ...m.links.filter((l) => !l.beside).map((l) => `the icon is not beside ${l.says.slice(0, 80)}`),
      ...m.links.filter((l) => (cut !== null && l.cut !== cut) || (l.cut && l.ends !== "ellipsis")).map((l) => `a link cut ${l.cut} (${l.ends}), want ${cut}: ${l.says.slice(0, 80)}`),
      ...(select && !m.selects.some((s) => s.is === select) ? [`no select for ${select}`] : []),
      ...m.selects.filter((s) => s.fill === m.sheetFill || (m.fieldFill && s.fill !== m.fieldFill)).map((s) => `the select ${s.is} is filled ${s.fill}: field ${m.fieldFill}, sheet ${m.sheetFill}`),
      ...m.selects.filter((s) => s.cut).map((s) => `the select ${s.is} cuts ${s.says}`),
      ...m.selects.filter((s) => m.phone && s.short > 1).map((s) => `the select ${s.is} is ${s.short}px short of the column`),
      ...m.selects.filter((s) => m.phone && m.fieldStarts !== null && s.starts !== m.fieldStarts).map((s) => `the select ${s.is} starts its words at ${s.starts}px, the fields at ${m.fieldStarts}px`),
      ...m.selects.filter((s) => hint && s.is === select && !s.hintWhole).map((s) => `the line under ${s.is} is cut, out of view or over something`),
      ...(hint && !m.selects.some((s) => s.is === select && s.hint.includes(hint)) ? [`no line under ${select} says ${hint}`] : []),
      ...(words && !m.words.some((w) => w.is === words && w.says && w.hint) ? [`${words} is not in words`] : []),
      ...m.codes.filter((c) => !c.same).map((c) => `code in another face: ${c.says}`),
      ...(m.fields.some((f) => f.example.length === 36) === long ? [] : [`a 36-character example: want ${long}`]),
      ...m.fields.filter((f) => f.over && f.ends !== "ellipsis").map((f) => `an example is clipped: ${f.example}`),
      ...(m.framed ? [] : ["the sheet's own frame is scrolled: its head is out of view"]),
      ...(m.sideways > 0 ? [`sideways ${m.sideways}px`] : []),
    ];
    notes.push(`${file}: ${!MEASURE ? "not measured" : bad.length ? `FAIL ${bad.join("; ")}` : "ok"}`, `  ${J({ ...m, links: m.links.map((l) => ({ ...l, says: l.says.slice(0, 90), href: l.href.slice(0, 90) })) })}`);
    if (MEASURE && bad.length) missed.push(`${file}: ${bad.join("; ")}`);
  } catch (e) {
    missed.push(`${file}: ${String(e.message ?? e).slice(0, 200)}`);
  }
}

const closeSheets = async (app) => {
  await app.run(`(() => { for (const b of document.querySelectorAll('.u-sheet .u-sheet-x')) b.click(); return true; })()`);
  await app.until(`!document.querySelector('.u-sheet')`, 5000).catch(() => {});
  await wait(300);
};

async function sheet(app, integration) {
  await app.run(`(__pill.go({ project: null, screen: ${J({ kind: "settings-page", area: "integrations", path: [integration] })} }), true)`);
  await app.until(`!!document.querySelector('.us-page #us-t')?.textContent`, 20_000).catch(() => {});
  await wait(300);
  await app.run(`__pill.integrations.openSetup(${J({ integration })})`);
  await app.until(`!!document.querySelector('.u-sheet')`, 10_000).catch(() => {});
  await wait(400);
}

/**
 * What `selector` names, brought to the middle of the sheet's body as a person scrolls it: the body alone.
 * (`scrollIntoView` moves the sheet's own frame too, which clips but can be scrolled by script: its head goes away.)
 */
const toMiddle = (app, selector) =>
  app.run(`(() => {
    const e = document.querySelector(${J(selector)});
    let body = e?.parentElement;
    while (body && !/auto|scroll/.test(getComputedStyle(body).overflowY)) body = body.parentElement;
    if (!e || !body || !body.closest('.u-sheet')) return false;
    const [r, b] = [e.getBoundingClientRect(), body.getBoundingClientRect()];
    body.scrollTop += r.top + r.height / 2 - (b.top + b.height / 2);
    return true;
  })()`);
const toLink = (app) => toMiddle(app, ".u-sheet .um-int-where .um-int-link");

/** A host that opens as a site one trusts and is another's: its last names are what must be read. */
const LOOKALIKE = "login.microsoftonline.com.device-sign-in.accounts-verification.example.net";

/** Picks the option whose name matches, as the member's own pick does. */
const choose = async (app, field, name) => {
  await app.run(`(() => { const s = document.querySelector('.u-sheet .um-int-f[data-k=${field}] select'); s.value = [...s.options].find((o) => ${name}.test(o.textContent)).value; s.dispatchEvent(new Event('change', { bubbles: true })); return true; })()`);
  await wait(200);
};

/** Where the ways in are a list, the row whose words match. */
const pickWay = (app, words) =>
  app.run(`(() => { const r = [...document.querySelectorAll('.u-sheet button, .u-sheet [role=button], .u-sheet li')].find((e) => ${words}.test(e.textContent)); (r?.querySelector('button') ?? r)?.click(); return !!r; })()`);

async function walk(app, tag, mode) {
  await open(app, mode);
  if (hidden("microsoft-sentinel")) notes.push(`sentinel-${tag}: left out, held back from the catalog`);
  else {
    await sheet(app, "microsoft-sentinel");
    await shot(app, "sentinel", tag, { links: 1, long: true, words: "credential" });
    await toLink(app);
    await shot(app, "sentinel-link", tag, { links: 1, long: true });
    await closeSheets(app);
  }
  await sheet(app, "pagerduty");
  await shot(app, "pagerduty", tag, { links: 0, long: false, cut: null, select: "region" });
  await choose(app, "region", /Europe/);
  await shot(app, "pagerduty-eu", tag, { links: 0, long: false, cut: null, select: "region" });
  await closeSheets(app);
  await sheet(app, "datadog");
  await shot(app, "datadog", tag, { links: 0, long: false, select: "site", hint: "The address you sign in to Datadog at." });
  await closeSheets(app);
  await sheet(app, "zoho-cliq");
  await shot(app, "zoho-cliq", tag, { links: 0, long: false, cut: null, select: "region", hint: "The domain you sign in to Zoho at." });
  await closeSheets(app);
  await sheet(app, "slack");
  await shot(app, "slack", tag, { links: 0, long: false });
  await closeSheets(app);
  await sheet(app, "emails");
  if (!(await pickWay(app, /signed in with Microsoft/))) missed.push(`outlook-${tag}: no row to sign in with Microsoft`);
  await app.until(`!!document.querySelector('.u-sheet .um-int-where .um-int-link')`, 5000).catch(() => {});
  await shot(app, "outlook", tag, { links: 1, long: true, select: "provider", hint: "signed in with Microsoft" });
  await closeSheets(app);
  await sheet(app, "defectdojo");
  await choose(app, "allow_writes", /Allow changes/);
  await toMiddle(app, '.u-sheet .um-int-f[data-k="allow_writes"]');
  await shot(app, "defectdojo", tag, { links: 0, long: false, select: "allow_writes", hint: "for projects granted Standard." });
  await closeSheets(app);
  await sheet(app, "aws");
  if (!(await pickWay(app, /IAM Identity Center/))) missed.push(`aws-${tag}: no row for IAM Identity Center`);
  await app.until(`!!document.querySelector('.u-sheet .um-int-f[data-k="provider"] select')`, 5000).catch(() => {});
  await shot(app, "aws", tag, { links: 0, long: false, cut: null, select: "provider", hint: "no key to copy" });
  await closeSheets(app);
  await sheet(app, "argocd");
  await toLink(app);
  await shot(app, "argocd", tag, { links: 1, long: false, cut: true });
  await closeSheets(app);
  await sheet(app, "gitlab");
  await app.run(`([...document.querySelectorAll('.u-sheet .u-seg button, .u-sheet .u-seg [role=radio]')].find((e) => /Access token/.test(e.textContent))?.click(), true)`);
  await app.until(`!!document.querySelector('.u-sheet .um-int-where .um-int-link')`, 5000).catch(() => {});
  await app.run(`(() => { const i = document.querySelector('.u-sheet input.u-input'); i.value = ${J(LOOKALIKE)}; i.dispatchEvent(new InputEvent('input', { bubbles: true })); return true; })()`);
  await wait(200);
  await toLink(app);
  await shot(app, "long-host", tag, { links: 1, long: false, cut: null, wraps: true });
  await closeSheets(app);
}

/** "Runs on" with a choice: only where a second machine that can run it is up, which the rich demo has. */
async function runsOn(app, tag, mode) {
  await open(app, mode);
  await sheet(app, "grafana");
  const on = `.u-sheet .um-int-f[data-k="on"] > .sel`;
  await app.until(`!!document.querySelector(${J(on)})`, 30_000).catch(() => {});
  await toMiddle(app, on);
  await shot(app, "runs-on", tag, { links: 1, long: false, cut: null, select: "on" });
  await closeSheets(app);
}

const VIEWS = [
  ["desktop", 1440, 900, false],
  ["tablet", 834, 1194, true],
  ["phone", 390, 844, true],
].filter(([view]) => !process.env.SHOTS_VIEWS || process.env.SHOTS_VIEWS.split(",").includes(view));
const MODES = ["ink", "paper"].filter((m) => !process.env.SHOTS_MODES || process.env.SHOTS_MODES.split(",").includes(m));

for (const [view, width, height, finger] of VIEWS) for (const [rich, take] of [[false, walk], [true, runsOn]]) {
  const app = await openApp({ width, height, plugins: true, rich, ...(process.env.SHOTS_DIST ? { dist: process.env.SHOTS_DIST } : {}) });
  try {
    await app.send("Page.addScriptToEvaluateOnNewDocument", { source: MACHINE() });
    if (finger) await app.send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 5 });
    for (const mode of MODES) await take(app, `${view}-${mode === "ink" ? "dark" : "light"}`, mode).catch((e) => missed.push(`${view}-${mode}: ${String(e.message ?? e).slice(0, 300)}`));
  } catch (e) {
    missed.push(`${view}: ${String(e.message ?? e).slice(0, 300)}`);
  } finally {
    await app.close();
  }
}

writeFileSync(join(out, "notes.txt"), `${notes.join("\n")}\n${missed.length ? `\nnot as asked:\n  ${missed.join("\n  ")}\n` : "\nevery picture as asked\n"}`);
console.log(notes.join("\n"));
console.log(`shots: ${taken.length} taken in ${out}`);
console.log(missed.length ? `shots: not as asked:\n  ${missed.join("\n  ")}` : "shots: every picture as asked");
if (missed.length) process.exitCode = 1;
