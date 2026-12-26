// Pictures of Email's sign-in sheet recommending another integration over the way chosen (`auth.providers[].instead`,
// waves/active #57499) for the UI quality gate's Layer 3 (engineering/ui-quality-gate), at desktop (1440x900, a mouse),
// tablet (834x1194, a finger) and phone (390x844, a finger), in Ink (dark) and Paper (light), on the running app
// against the branch's own hub and stand-in node:
//
//   a-gmail                Gmail, with an app password: Google Workspace, over the app password's own fields
//   b-google-oauth         Google, through the member's own OAuth client: Google Workspace
//   c-outlook-oauth        Outlook, through the member's own app registration: Microsoft 365
//   d-outlook              Outlook, with an app password: Microsoft 365
//   e-icloud               iCloud, which recommends nothing: its own fields alone
//   k-custom               Another server, which recommends nothing and links to no page: its own fields alone
//   l-page                 Email's own page, not connected: no Setup panel, its first line says what it works with
//   f-switched             Google Workspace's "Set up" pressed on Email's page: its sheet, over its own page
//   g-switched-m365        the same, for Microsoft 365
//   h-switched-in-thread   the same press with the sheet opened over a thread: the thread stays behind it
//   i-gmail-in-thread      Gmail's recommendation over a thread, before that press: its button as in Settings
//   j-hover                its button under a mouse (desktop alone): the fill steps on, and it never fades
//
// Microsoft 365 is recommended only once it is in the catalog. Where `plugins/integrations/microsoft-365` is not in
// this checkout, c and d are checked to recommend nothing (the name is never shown with nowhere to go), are named
// `…-pending-m365`, and g is skipped; the notes say so.
//
// Each picture is checked as it is taken: what the sheet says, that nothing runs sideways, that the recommendation has
// no visible border or shadow and its button is a pill (36px painted in a 44px box to a finger), that no setup guide
// (SetupGuide.tsx) stands over any of Email's ways, and that Email's own fields and primary are live. An error the page
// says (its console, an exception) fails the run. Nothing reaches a vendor.
//
//   CHROME=… node test/integrations-email-recommend-shots.mjs [folder]   (default $SHOTS_DIR or /tmp/email-recommend-shots)
//   SHOTS_VIEWS=desktop,tablet,phone  SHOTS_MODES=ink,paper  SHOTS_DIST=<built app>

import { existsSync, mkdirSync, writeFileSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { openApp } from "./browser.mjs";

const HERE = dirname(fileURLToPath(import.meta.url));
const M365 = existsSync(resolve(HERE, "../../../plugins/integrations/microsoft-365/pill-plugin.json"));
const out = resolve(process.argv[2] ?? process.env.SHOTS_DIR ?? "/tmp/email-recommend-shots");
mkdirSync(out, { recursive: true });
const J = JSON.stringify;
const wait = (ms) => new Promise((r) => setTimeout(r, ms));
const taken = [];
const missed = [];
const notes = [M365 ? "microsoft-365: in this checkout's catalog" : "microsoft-365: not in this checkout's catalog yet (waves/merges #56379): c and d recommend nothing, g is skipped"];

/** What the sheet on show is: its words, its recommendation as drawn, and whether Email's own form is live. */
const LOOK = `(() => {
  const all = [...document.querySelectorAll('.u-sheet')].filter((s) => s.getClientRects().length);
  const sheet = all.at(-1);
  const guide = !!document.querySelector('.um-int-setup-guide');
  if (!sheet) return { sheets: 0, guide, words: document.querySelector('.us-page')?.innerText ?? '', sideways: document.documentElement.scrollWidth - innerWidth };
  const box = sheet.querySelector('.um-int-instead');
  const btn = box?.querySelector('.u-btn');
  const rect = (el) => { const r = el.getBoundingClientRect(); return { x: r.x, y: r.y, w: r.width, h: r.height, r: r.right }; };
  const css = (el) => { const c = getComputedStyle(el); // A clear border is no edge: under a finger the app paints a 36px pill in its 44px box with one (settings2.css, #19458).
    const clear = c.borderTopColor === 'rgba(0, 0, 0, 0)' && c.backgroundClip === 'padding-box';
    return { border: clear ? '0px' : c.borderTopWidth, painted: el.getBoundingClientRect().height - (clear ? 2 * parseFloat(c.borderTopWidth) : 0), shadow: c.boxShadow, fade: c.opacity, radius: c.borderTopLeftRadius, fill: c.backgroundColor }; };
  const pri = sheet.querySelector('.u-sheet-f .u-btn.pri');
  const kind = box?.nextElementSibling;
  return {
    sheets: all.length,
    guide,
    title: (sheet.querySelector('.u-sheet-h')?.innerText ?? '').trim(),
    words: sheet.innerText,
    fill: css(sheet).fill,
    sideways: document.documentElement.scrollWidth - innerWidth,
    inside: [...sheet.querySelectorAll('.u-sheet-b')].some((b) => b.scrollWidth > b.clientWidth),
    box: box && { ...rect(box), ...css(box), words: box.innerText, under: kind ? kind.getBoundingClientRect().y >= box.getBoundingClientRect().bottom : false, wide: box.scrollWidth > box.clientWidth },
    btn: btn && { ...rect(btn), ...css(btn), words: btn.innerText.trim(), label: btn.getAttribute('aria-label'), pri: btn.classList.contains('pri') },
    inputs: [...sheet.querySelectorAll('.um-int-setup input, .um-int-setup .um-secret-in')].filter((i) => i.getClientRects().length && !i.disabled && !i.closest('[inert], [hidden]')).length,
    pri: pri && !pri.disabled ? pri.innerText.trim() : '',
    focused: sheet.contains(document.activeElement),
    hash: location.hash,
  };
})()`;

/** What every recommendation is, whichever it names: "" for each thing as it should be. */
function recommends(l, name, finger) {
  if (!l.box) return ["recommends nothing"];
  const px = (v) => Number.parseFloat(v) || 0;
  return [
    l.box.words.includes(`Use ${name} instead`) ? "" : `heading: ${J(l.box.words)}`,
    l.btn?.words === "Set up" && l.btn.label === `Set up ${name}` ? "" : `button: ${J([l.btn?.words, l.btn?.label])}`,
    px(l.box.border) === 0 && px(l.btn?.border) === 0 ? "" : `a border (${l.box.border}, ${l.btn?.border})`,
    l.box.shadow === "none" && l.btn?.shadow === "none" ? "" : `a shadow (${l.box.shadow}, ${l.btn?.shadow})`,
    px(l.box.radius) === 12 ? "" : `radius ${l.box.radius}`,
    px(l.btn?.radius) >= (l.btn?.painted ?? 0) / 2 ? "" : `button radius ${l.btn?.radius}`,
    l.box.fill !== l.fill && l.btn?.fill !== l.box.fill ? "" : `no tone step (sheet ${l.fill}, box ${l.box.fill}, button ${l.btn?.fill})`,
    l.btn?.pri ? "its button is a primary" : "",
    finger && (l.btn?.h ?? 0) < 44 ? `button ${l.btn?.h}px tall to a finger` : "",
    finger && l.btn?.painted !== 36 ? `button painted ${l.btn?.painted}px, not 36` : "",
    l.btn && l.btn.r <= l.box.r && !l.box.wide ? "" : "its button runs past it",
    l.box.under ? "" : "not over Email's own fields",
  ].filter(Boolean);
}

async function shot(app, name, tag, { ready, check, sheets = 1 }) {
  const file = `${name}-${tag}.png`;
  try {
    const late = await app.until(ready, 15_000).then(() => "", () => "not ready in 15s");
    await wait(450);
    // Measured once the sheet is still: one read as it opens is a few parts of a pixel short.
    await app.until(`(() => { const s = document.querySelector('.u-sheet'); return !s || document.getAnimations().every((a) => a.playState !== 'running' || !a.effect?.target?.contains(s)); })()`, 3000).catch(() => {});
    const l = await app.run(LOOK);
    const g = await app.send("Page.captureScreenshot", { format: "png" });
    writeFileSync(join(out, file), Buffer.from(g.data, "base64"));
    taken.push(file);
    const bad = [late, l.sheets === sheets ? "" : `${l.sheets} sheets`, l.sideways > 0 ? `sideways ${l.sideways}px` : "", l.inside ? "the sheet scrolls sideways" : "", ...check(l)].filter(Boolean);
    notes.push(`${file}: ${bad.length ? `FAIL ${bad.join("; ")}` : "ok"}`);
    if (bad.length) {
      notes.push(`  it said: ${String(l.words).replace(/\s+/g, " ").slice(0, 700)}`);
      missed.push(`${file}: ${bad.join("; ")}`);
    }
  } catch (e) {
    missed.push(`${file}: ${String(e.message ?? e).slice(0, 200)}`);
  }
}

async function open(app, mode) {
  await app.send("Page.navigate", { url: "about:blank" });
  await wait(300);
  await app.send("Page.navigate", { url: `http://127.0.0.1:${app.port}/${mode === "paper" ? "?mode=paper" : ""}#/` });
  await app.until(`typeof __pill !== 'undefined' && !!document.querySelector('.col') && document.documentElement.dataset.mode === ${J(mode)}`, 30_000);
  await wait(400);
}
const closeSheets = async (app) => {
  await app.run(`(() => { for (const b of document.querySelectorAll('.u-sheet .u-sheet-x')) b.click(); return true; })()`);
  await app.until(`!document.querySelector('.u-sheet')`, 5000).catch(() => {});
  await wait(300);
};
/** Email's sheet over Email's own page, as its Connect opens it, on the way named. */
const emailSheet = async (app, provider) => {
  await closeSheets(app);
  await app.run(`(__pill.go({ project: null, screen: { kind: "settings-page", area: "integrations", path: ["emails"] } }), true)`);
  await app.until(`!!document.querySelector('.us-page #us-t')?.textContent`, 20_000).catch(() => {});
  await wait(300);
  await app.run(`__pill.integrations.openSetup(${J({ integration: "emails", provider })})`);
};
/** The recommendation's own button, pressed. */
const press = async (app) => {
  await app.until(`!!document.querySelector('.um-int-instead .u-btn')`, 10_000).catch(() => {});
  await wait(300);
  return app.run(`(() => { const b = document.querySelector('.um-int-instead .u-btn'); if (!b) return false; b.focus(); b.click(); return true; })()`);
};
const titled = (words) => `(document.querySelector('.u-sheet .u-sheet-h')?.innerText ?? '').includes(${J(words)})`;
const saying = (words) => `(document.querySelector('.u-sheet')?.innerText ?? '').includes(${J(words)})`;

async function walk(app, tag, mode, finger) {
  await open(app, mode);
  /** Email's own way, whole: its first field's label, its primary, and at least `n` live fields. */
  const own = (l, field, pri, n) => [l.guide ? "a setup guide over Email's own fields" : "", l.words.includes(field) ? "" : `no ${J(field)}`, l.pri.startsWith(pri) ? "" : `primary ${J(l.pri)}`, l.inputs >= n ? "" : `${l.inputs} live fields`];
  const ways = [
    ["a-gmail", "gmail", "Gmail address", "Test and connect", 2, "Google Workspace", true],
    ["b-google-oauth", "google_oauth", "OAuth client ID", "Continue to Google", 3, "Google Workspace", true],
    ["c-outlook-oauth", "outlook_oauth", "Application (client) ID", "Continue to Outlook", 3, "Microsoft 365", M365],
    ["d-outlook", "outlook", "Outlook address", "Test and connect", 2, "Microsoft 365", M365],
    ["e-icloud", "icloud", "iCloud Mail address", "Test and connect", 2, "", false],
    ["k-custom", "custom", "Incoming mail server", "Test and connect", 4, "", false],
  ];
  for (const [name, provider, field, pri, n, other, there] of ways) {
    await emailSheet(app, provider);
    await shot(app, other && !there ? `${name}-pending-m365` : name, tag, {
      ready: saying(field),
      check: (l) => [...own(l, field, pri, n), ...(there ? recommends(l, other, finger) : [l.box ? `recommends ${J(l.box.words)}` : ""])],
    });
  }
  // Email's own page, with no sheet over it.
  await closeSheets(app);
  await shot(app, "l-page", tag, { sheets: 0, ready: `!!document.getElementById("int-runs")`, check: (l) => [l.guide ? "a Setup panel" : "", l.words.includes("github.com") ? "links to its tool's repository" : ""] });
  // Under a mouse its button's fill steps on, and it never fades.
  if (!finger) {
    await emailSheet(app, "gmail");
    await app.until(`!!document.querySelector('.um-int-instead .u-btn')`, 10_000).catch(() => {});
    await wait(450);
    const at = await app.run(`(() => { const b = document.querySelector('.um-int-instead .u-btn'); const r = b.getBoundingClientRect(); return { x: r.x + r.width / 2, y: r.y + r.height / 2, rest: getComputedStyle(b).backgroundColor }; })()`);
    await app.send("Input.dispatchMouseEvent", { type: "mouseMoved", x: at.x, y: at.y });
    await shot(app, "j-hover", tag, { ready: `getComputedStyle(document.querySelector('.um-int-instead .u-btn')).backgroundColor !== ${J(at.rest)}`, check: (l) => [...recommends(l, "Google Workspace", finger), l.btn?.fade === "1" ? "" : `faded to ${l.btn?.fade}`] });
    await app.send("Input.dispatchMouseEvent", { type: "mouseMoved", x: 4, y: 4 });
  }
  // The press: the other's sheet in Email's stead, one sheet, the focus in it, and the page behind on the same one.
  const switched = (name, slug, from) => (l) => [
    l.title.includes(`Connect ${name}`) ? "" : `title ${J(l.title)}`,
    l.box ? "still recommends" : "",
    l.focused ? "" : "the focus is not in the sheet",
    from ? (l.hash === from ? "" : `moved to ${l.hash}`) : l.hash.endsWith(`/integrations/${slug}`) ? "" : `the page behind is ${l.hash}`,
  ];
  for (const [name, provider, other, slug] of [["f-switched", "gmail", "Google Workspace", "google-workspace"], ...(M365 ? [["g-switched-m365", "outlook_oauth", "Microsoft 365", "microsoft-365"]] : [])]) {
    await emailSheet(app, provider);
    if (!(await press(app))) missed.push(`${name}-${tag}: no button to press`);
    await shot(app, name, tag, { ready: titled(other), check: switched(other, slug) });
  }
  // Over a thread: nothing behind the sheet moves.
  await closeSheets(app);
  await app.run(`(__pill.go(${J({ project: app.world.projects[0], screen: { kind: "thread", id: app.world.threads[0] } })}), true)`);
  await app.until(`location.hash.includes(${J(app.world.threads[0])})`, 15_000).catch(() => {});
  await wait(600);
  const from = await app.run(`location.hash`);
  await app.run(`(globalThis.__cancelled = 0, __pill.integrations.openSetup({ integration: "emails", provider: "gmail", onCancel: () => { globalThis.__cancelled++; } }), true)`);
  await shot(app, "i-gmail-in-thread", tag, { ready: saying("Gmail address"), check: (l) => [...own(l, "Gmail address", "Test and connect", 2), ...recommends(l, "Google Workspace", finger)] });
  if (!(await press(app))) missed.push(`h-switched-in-thread-${tag}: no button to press (at ${from})`);
  await shot(app, "h-switched-in-thread", tag, { ready: titled("Google Workspace"), check: switched("Google Workspace", "google-workspace", from) });
  const before = await app.run(`globalThis.__cancelled`);
  await closeSheets(app);
  const after = await app.run(`globalThis.__cancelled`);
  notes.push(`h-${tag}: onCancel said ${before} times by the switch, ${after} once the new sheet is closed`);
  if (before !== 0 || after !== 1) missed.push(`h-${tag}: onCancel said ${before} then ${after}, not 0 then 1`);
}

const VIEWS = [
  ["desktop", 1440, 900, false],
  ["tablet", 834, 1194, true],
  ["phone", 390, 844, true],
].filter(([view]) => !process.env.SHOTS_VIEWS || process.env.SHOTS_VIEWS.split(",").includes(view));
const MODES = ["ink", "paper"].filter((m) => !process.env.SHOTS_MODES || process.env.SHOTS_MODES.split(",").includes(m));

for (const [view, width, height, finger] of VIEWS) {
  const app = await openApp({ width, height, hover: !finger, plugins: true, listen: true, ...(process.env.SHOTS_DIST ? { dist: process.env.SHOTS_DIST } : {}) });
  try {
    await app.send("Page.addScriptToEvaluateOnNewDocument", { source: "window.open = () => null;" });
    await app.send("Emulation.setDeviceMetricsOverride", { width, height, deviceScaleFactor: 0, mobile: finger });
    if (finger) await app.send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 5 });
    for (const mode of MODES) await walk(app, `${view}-${mode === "ink" ? "dark" : "light"}`, mode, finger).catch((e) => missed.push(`${view}-${mode}: ${String(e.message ?? e).slice(0, 300)}`));
    const errors = app.said.filter((s) => s.level === "error");
    notes.push(`${view}: ${errors.length} errors said by the page`);
    for (const e of errors.slice(0, 10)) missed.push(`${view}: the page said: ${e.text.slice(0, 300)}`);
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
process.exitCode = missed.length ? 1 : 0;
