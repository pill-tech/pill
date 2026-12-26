// Pictures of the sign-in sheet's shared parts for the UI quality gate's Layer 3 (engineering/ui-quality-gate), in
// the real app against a real hub, at desktop (1440x900, a mouse), tablet (834x1194, a finger) and phone (390x844, a
// finger), in Ink (dark) and Paper (light):
//
//   a-nextcloud-empty      a page whose address waits on the server: which field, and the page's own note
//   b-nextcloud-typed      the server typed: the link in that line's place, the note still under it
//   c-forgejo-cleared      a server that starts filled in (Codeberg), cleared: the same two lines
//   d-zoho-cliq-redirect   the redirect URI to copy, in the step that asks for it, with no "Allow this" under it
//   e-outlook-redirect     Email's Outlook way on a hub at a public address: the hub's own callback, long enough to wrap
//   f-attio-read-only      a hosted server whose Read-only is Pill's alone: the line under Can do
//   g-attio-standard       Standard chosen: no line, and the row where it was
//   h-ashby-read-only      Read-only its one level: the line, with no choice in the row
//   i-monarch-read-only    a sign-in that asks for less (`oauth_scopes`): no line
//   j-slack-read-only      the same, with the member's own client
//   k-zendesk-empty        a numbered step whose page waits on the subdomain over it: which field, in the link's place
//   l-zendesk-typed        the subdomain typed: the step's link
//   n-supabase-read-only   the line under a list of what Read-only does, further off than from a bare row
//   m-attio-again          a Read-only profile signed in again: no Can do row, so no line and no gap where they were
//
// (integrations-byo-oauth-shots.mjs measures the steps and their copy rows; `d` and `e` are here for the whole sheet.)
//
// The demo's hub is on this machine and gives no address a vendor could send anyone back to, so its redirect is the
// loopback one. For `e` alone the status its sync worker posts is given a public address (`HUB_AT`), as a hub on a domain
// of its own posts it; everything else is the hub's and the app's own.
//
// Each is measured too: what it must say and never say; the address whole and inside the sheet, its Copy at least 32px
// (44 under a finger); Can do's row the same height and its choice in the same place in it whichever level is chosen;
// the line one line long, a phone's too, in the sheet's hint type (12/16), 6px under the row or 12px under a list of what
// the level does; nothing scrolling sideways. A miss is a
// failure (exit 1).
//
//   CHROME=… node test/integrations-setup-polish-shots.mjs [folder]   (default $SHOTS_DIR or /tmp/setup-polish-shots)
//   SHOTS_VIEWS=desktop,tablet,phone  SHOTS_MODES=ink,paper  SHOTS_DIST=<built app>

import { execFileSync } from "node:child_process";
import { mkdirSync, writeFileSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { openApp } from "./browser.mjs";
import { signInSeeded } from "./integrations-signed-in.mjs";

const HUB = resolve(dirname(fileURLToPath(import.meta.url)), "../../../target/release/pill-hub");

const out = resolve(process.argv[2] ?? process.env.SHOTS_DIR ?? "/tmp/setup-polish-shots");
mkdirSync(out, { recursive: true });
const J = JSON.stringify;
const wait = (ms) => new Promise((r) => setTimeout(r, ms));
const taken = [];
const missed = [];
const notes = [];

const HUB_AT = "https://hub.northfield.example.com";
/** On a page opened with `hubAt`, the worker's status says the hub is at `HUB_AT` (see the top). */
const HUB_STUB = `(() => {
  if (!location.search.includes('hubAt')) return;
  const wrap = (fn, self) => (ev) => {
    if (ev.data?.op === 'status' && ev.data.status) ev.data.status.directHttpOrigin = ${J(HUB_AT)};
    return fn.call(self, ev);
  };
  const Real = globalThis.Worker;
  globalThis.Worker = class extends Real {
    addEventListener(type, fn, ...rest) {
      return super.addEventListener(type, type === 'message' && typeof fn === 'function' ? wrap(fn, this) : fn, ...rest);
    }
    set onmessage(fn) {
      super.onmessage = typeof fn === 'function' ? wrap(fn, this) : fn;
    }
    get onmessage() {
      return super.onmessage;
    }
  };
})();`;

/** What the sheet draws of the three parts, as laid out. */
const MEASURED = `(() => {
  const sheet = document.querySelector('.u-sheet');
  if (!sheet) return null;
  const box = (e) => { const r = e.getBoundingClientRect(); return { x: r.left, y: r.top, w: r.width, h: r.height, r: r.right }; };
  const lines = (e) => Math.round(e.getBoundingClientRect().height / parseFloat(getComputedStyle(e).lineHeight));
  const S = box(sheet);
  const codes = [...sheet.querySelectorAll('.um-int-copy-row')].map((e) => {
    const [code, copy] = [e.querySelector('code'), e.querySelector('button')];
    return { says: code.textContent, whole: code.scrollWidth <= code.clientWidth + 1 && box(e).r <= S.r + 1, copy: Math.min(box(copy).w, box(copy).h), named: copy.getAttribute('aria-label') };
  });
  const row = sheet.querySelector('.um-int-can-wrap > [data-k=can]');
  const seg = row?.querySelector('.u-seg');
  const note = sheet.querySelector('.um-int-ro-note');
  const gap = row?.querySelector(':scope > .um-int-scopes') ? 12 : 6;
  return {
    words: sheet.innerText, codes,
    can: row ? { h: Math.round(box(row).h), segX: seg ? Math.round(box(seg).x) : null, segY: seg ? Math.round(box(seg).y - box(row).y) : null } : null,
    note: note && !row ? { lines: lines(note), alone: true } : note ? { lines: lines(note), under: Math.round(box(note).y - box(row).y - box(row).h), gap, start: Math.round(box(note).x - box(row).x), type: getComputedStyle(note).fontSize + '/' + getComputedStyle(note).lineHeight } : null,
    hollow: !row && !note && !!sheet.querySelector('.um-int-can-wrap')?.getClientRects().length,
    coarse: matchMedia('(pointer: coarse)').matches, sideways: document.documentElement.scrollWidth - innerWidth,
  };
})()`;

async function open(app, mode, hubAt = false) {
  await app.send("Page.navigate", { url: "about:blank" });
  await wait(300);
  await app.send("Page.navigate", { url: `http://127.0.0.1:${app.port}/?mode=${mode}${hubAt ? "&hubAt" : ""}#/` });
  await app.until(`typeof __pill !== 'undefined' && !!document.querySelector('.col') && document.documentElement.dataset.mode === ${J(mode)}`, 30_000);
  await wait(400);
}

const closeSheets = async (app) => {
  await app.run(`(() => { for (const b of document.querySelectorAll('.u-sheet .u-sheet-x')) b.click(); return true; })()`);
  await app.until(`!document.querySelector('.u-sheet')`, 5000).catch(() => {});
  await wait(300);
};

async function sheet(app, integration, more = {}) {
  await closeSheets(app);
  await app.run(`(__pill.go({ project: null, screen: ${J({ kind: "settings-page", area: "integrations", path: [integration] })} }), true)`);
  await app.until(`!!document.querySelector('.us-page #us-t')?.textContent`, 20_000).catch(() => {});
  await wait(300);
  await app.run(`__pill.integrations.openSetup(${J({ integration, ...more })})`);
  await app.until(`!!document.querySelector('.u-sheet .um-int-setup')`, 10_000).catch(() => {});
  await wait(400);
}

/** Brings what `selector` names to the middle of the sheet's own body, never moving the sheet's frame. */
const toMiddle = async (app, selector) => {
  await app.run(`(() => {
    const e = document.querySelector(${J(selector)});
    let body = e?.parentElement;
    while (body && !/auto|scroll/.test(getComputedStyle(body).overflowY)) body = body.parentElement;
    if (!e || !body || !body.closest('.u-sheet')) return false;
    const [r, b] = [e.getBoundingClientRect(), body.getBoundingClientRect()];
    body.scrollTop += r.top + r.height / 2 - (b.top + b.height / 2);
    return true;
  })()`);
  await wait(150);
};

/** Chooses a level in Can do, as a press does. */
const level = async (app, name) => {
  const did = await app.run(`(() => { const b = [...document.querySelectorAll('.u-sheet [data-k=can] .u-seg :is(button, [role=radio])')].find((e) => e.textContent.trim() === ${J(name)}); b?.click(); return !!b; })()`);
  await wait(300);
  return did;
};

/** One picture, and what is wrong with it. `redirect`: the sheet shows one; `note`: the Read-only line is there. */
async function shot(app, name, tag, { must = [], never = [], redirect = false, note = false } = {}) {
  const file = `${name}-${tag}.png`;
  const finger = !tag.startsWith("desktop");
  try {
    await app.until(`!/Update ready/.test(document.body.innerText)`, 15_000).catch(() => notes.push(`${file}: the update notice was still up`));
    await wait(450);
    const m = await app.run(MEASURED);
    const g = await app.send("Page.captureScreenshot", { format: "png" });
    writeFileSync(join(out, file), Buffer.from(g.data, "base64"));
    taken.push(file);
    if (!m) throw new Error("no sheet");
    const c = m.codes[0];
    const bad = [
      ...must.filter((w) => !m.words.includes(w)).map((w) => `missing "${w}"`),
      ...never.filter((w) => m.words.includes(w)).map((w) => `says "${w}"`),
      ...(m.codes.length === (redirect ? 1 : 0) ? [] : [`${m.codes.length} addresses to copy`]),
      ...(redirect && c && !c.whole ? [`the address is cut: ${c.says}`] : []),
      ...(redirect && c && c.copy < (finger ? 44 : 32) ? [`Copy is ${c.copy}px`] : []),
      ...(redirect && c && c.named !== "Copy redirect URI" ? [`Copy is named ${c.named}`] : []),
      ...(!!m.note === note ? [] : [note ? "no line under Can do" : "a line under Can do"]),
      ...(m.note?.alone ? ["the line stands with no Can do row"] : []),
      ...(m.hollow ? ["an empty gap where Can do was"] : []),
      ...(m.note?.type && m.note.type !== "12px/16px" ? [`the line is ${m.note.type}`] : []),
      ...(m.note && m.note.lines > 1 ? [`the line takes ${m.note.lines} lines`] : []),
      ...(m.note && !m.note.alone && (m.note.under !== m.note.gap || m.note.start !== 0) ? [`the line is ${m.note.under}px under Can do, not ${m.note.gap}px, and ${m.note.start}px in`] : []),
      ...(m.coarse === finger ? [] : [`pointer: coarse is ${m.coarse}`]),
      ...(m.sideways > 0 ? [`sideways ${m.sideways}px`] : []),
    ];
    notes.push(`${file}: ${bad.length ? `FAIL ${bad.join("; ")}` : "ok"}`, `  ${J({ ...m, words: undefined })}`);
    if (bad.length) {
      notes.push(`  it said: ${m.words.replace(/\s+/g, " ").slice(0, 900)}`);
      missed.push(`${file}: ${bad.join("; ")}`);
    }
    return m;
  } catch (e) {
    missed.push(`${file}: ${String(e.message ?? e).slice(0, 200)}`);
    return null;
  }
}

/** The hub's own command, as the member. */
const cmd = (app, name, args) => {
  try {
    return JSON.parse(execFileSync(HUB, ["cmd", name, J(args), "--data", app.hub], { stdio: ["ignore", "pipe", "pipe"] }).toString());
  } catch (e) {
    return { ok: false, error: String(e.stderr || e.stdout || e.message).slice(0, 300) };
  }
};
const idOf = (o) => o?.result?.output?.row?.id ?? o?.output?.row?.id ?? o?.result?.row?.id ?? "";

/** A Read-only profile that has signed in before, its own "Sign in again" sheet, then the profile taken away for the next pass. */
async function again(app, integration, name, tag, asked) {
  await closeSheets(app);
  const nodes = JSON.parse(execFileSync(HUB, ["get", "rows", J({ kind: "node" }), "--data", app.hub]).toString()).result.map((r) => r.row).filter((n) => !n.revoked && !n.sandbox);
  const connection = idOf(cmd(app, "integration.connect", { integration_id: integration, default_node: (nodes.find((n) => /studio/i.test(String(n.name))) ?? nodes[0])?.id }));
  const made = cmd(app, "integration.profile_add", { integration_id: integration, name: "Work", capability_tier: "read_only" });
  const profile = idOf(made);
  try {
    if (!profile) return void missed.push(`${name}-${tag}: no profile (${J(made).slice(0, 200)})`);
    const marked = signInSeeded(HUB, app.hub, (p) => p.id === profile);
    if (!marked.signed.includes(profile)) missed.push(`${name}-${tag}: not signed in (${J(marked).slice(0, 200)})`);
    await app.run(`(__pill.go({ project: null, screen: ${J({ kind: "settings-page", area: "integrations", path: [integration] })} }), true)`);
    // The sheet reads its profile once, as it opens: the page has to have it, and its check, first.
    const page = `(document.querySelector('.us-page')?.innerText ?? '')`;
    await app.until(`${page}.includes('Work') && !${page}.includes('Unchecked')`, 20_000).catch(() => missed.push(`${name}-${tag}: its page never said it is signed in`));
    await sheet(app, integration, { again: profile });
    await shot(app, name, tag, asked);
    await closeSheets(app);
  } finally {
    if (profile) cmd(app, "integration.profile_remove", { profile });
    if (connection) cmd(app, "integration.disconnect", { connection });
  }
}

async function walk(app, tag, mode) {
  await open(app, mode);
  const WHERE = ".u-sheet .um-int-where";
  const type = (v) => app.run(`(() => { const i = document.querySelector('.u-sheet input.u-input'); i.value = ${J(v)}; i.dispatchEvent(new InputEvent('input', { bubbles: true })); return true; })()`);
  const NEXTCLOUD = "Under Devices & sessions, choose Create new app password.";
  const FORGEJO = "Under Access tokens, give it a name, pick its permissions and choose Generate token.";
  await sheet(app, "nextcloud-files");
  await toMiddle(app, WHERE);
  await shot(app, "a-nextcloud-empty", tag, { must: ["Type the server address above first.", NEXTCLOUD] });
  await type("cloud.example.com");
  await app.until(`!!document.querySelector('${WHERE} .um-int-link')`, 5000).catch(() => {});
  await toMiddle(app, WHERE);
  await shot(app, "b-nextcloud-typed", tag, { must: ["cloud.example.com", NEXTCLOUD], never: ["above first."] });
  await sheet(app, "forgejo");
  await type("");
  await app.until(`!document.querySelector('${WHERE} .um-int-link')`, 5000).catch(() => {});
  await toMiddle(app, WHERE);
  await shot(app, "c-forgejo-cleared", tag, { must: ["Type the server address above first.", FORGEJO] });

  const STEP = ".u-sheet .um-int-guide > li";
  const ZENDESK = "acme.zendesk.com/admin/apps-integrations/apis/oauth-clients";
  await sheet(app, "zendesk");
  await toMiddle(app, STEP);
  await shot(app, "k-zendesk-empty", tag, { redirect: true, must: ["Subdomain", "Type the subdomain above first."], never: [ZENDESK] });
  await type("acme");
  await app.until(`!!document.querySelector('${STEP} .um-int-link')`, 5000).catch(() => {});
  await toMiddle(app, STEP);
  await shot(app, "l-zendesk-typed", tag, { redirect: true, must: [ZENDESK], never: ["above first."] });

  const CODE = ".u-sheet .um-int-copy-row";
  const never = ["Allow this in your app's settings."];
  await sheet(app, "zoho-cliq");
  await toMiddle(app, CODE);
  await shot(app, "d-zoho-cliq-redirect", tag, { redirect: true, must: ["http://127.0.0.1:51180/"], never: [...never, "above first."] });
  await open(app, mode, true);
  await sheet(app, "emails", { provider: "outlook_oauth" });
  await toMiddle(app, CODE);
  await shot(app, "e-outlook-redirect", tag, { redirect: true, must: ["Redirect URI", `${HUB_AT}/oauth/remote-mcp/callback`, "Mobile and desktop applications"], never });
  await open(app, mode);

  const CAN = ".u-sheet [data-k=can]";
  const NOTE = "Sign-in may ask for write access. Pill blocks writes.";
  const NO_NOTE = ["write access", "Pill blocks writes"];
  await sheet(app, "attio");
  if (!(await level(app, "Read-only"))) missed.push(`attio-${tag}: no Read-only to choose`);
  await toMiddle(app, CAN);
  const ro = await shot(app, "f-attio-read-only", tag, { note: true, must: [NOTE] });
  if (!(await level(app, "Standard"))) missed.push(`attio-${tag}: no Standard to choose`);
  const std = await shot(app, "g-attio-standard", tag, { never: NO_NOTE });
  if (ro && std && J(ro.can) !== J(std.can)) missed.push(`attio-${tag}: Can do's row moves with its level: ${J(ro.can)} then ${J(std.can)}`);
  await sheet(app, "ashby");
  await toMiddle(app, CAN);
  await shot(app, "h-ashby-read-only", tag, { note: true, must: [NOTE] });
  for (const [name, id] of [["i-monarch-read-only", "monarch"], ["j-slack-read-only", "slack"]]) {
    await sheet(app, id);
    if (!(await level(app, "Read-only"))) missed.push(`${id}-${tag}: no Read-only to choose`);
    await toMiddle(app, CAN);
    await shot(app, name, tag, { never: NO_NOTE });
  }
  await sheet(app, "supabase");
  if (!(await level(app, "Read-only"))) missed.push(`supabase-${tag}: no Read-only to choose`);
  await toMiddle(app, CAN);
  const listed = await shot(app, "n-supabase-read-only", tag, { note: true, must: [NOTE, "Read table rows, logs and advisors"] });
  if (listed?.note && listed.note.gap !== 12) missed.push(`supabase-${tag}: no list over the line`);
  await again(app, "attio", "m-attio-again", tag, { must: ["Sign in to Attio again", "This server runs outside Pill", "Continue to Attio"], never: ["Can do", ...NO_NOTE] });
  await closeSheets(app);
}

const VIEWS = [
  ["desktop", 1440, 900, false],
  ["tablet", 834, 1194, true],
  ["phone", 390, 844, true],
].filter(([view]) => !process.env.SHOTS_VIEWS || process.env.SHOTS_VIEWS.split(",").includes(view));
const MODES = ["ink", "paper"].filter((m) => !process.env.SHOTS_MODES || process.env.SHOTS_MODES.split(",").includes(m));

for (const [view, width, height, finger] of VIEWS) {
  const app = await openApp({ width, height, hover: !finger, plugins: true, ...(process.env.SHOTS_DIST ? { dist: process.env.SHOTS_DIST } : {}) });
  try {
    await app.send("Page.addScriptToEvaluateOnNewDocument", { source: HUB_STUB });
    await app.send("Emulation.setDeviceMetricsOverride", { width, height, deviceScaleFactor: 0, mobile: finger });
    if (finger) await app.send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 5 });
    for (const mode of MODES) await walk(app, `${view}-${mode === "ink" ? "dark" : "light"}`, mode).catch((e) => missed.push(`${view}-${mode}: ${String(e.message ?? e).slice(0, 300)}`));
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
