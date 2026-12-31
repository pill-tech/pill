// Pictures of a program's own OAuth sign-in run by the hub (`oauth_pkce` with a `token_env`) for the UI quality
// gate's Layer 3 (engineering/ui-quality-gate), at desktop (1440x900, a mouse), tablet (834x1194, a finger) and phone
// (390x844, a finger), in Ink (dark) and Paper (light), against the branch's own hub and stand-in node:
//
//   a-email-google    Email's sheet, Google chosen: the address, the member's own OAuth client and its secret, each
//                     with the link to make it, and the redirect URIs to allow
//   b-email-outlook   Email's sheet, Outlook chosen: Microsoft's app registration, its secret optional
//   c-zoho-idle       Zoho Cliq's sheet: the nine-data-center picker, the level (Read-only, Standard), the client
//   d-zoho-waiting    the wait once Continue is pressed: the program added, the profile made, Zoho's page open,
//                     "Paste address instead" pressed; `d-zoho-open`: the page still to be opened, as the
//                     primary; `d-zoho-opened`: once it was
//   e-zoho-detail     Zoho Cliq's page: Read-only and Standard, the 30-second "New message" trigger
//   f-analytics-*     Google Analytics' sheet, `idle`: the steps to the member's own Desktop client, each with its page,
//                     and no redirect address (Google asks a Desktop client for none); `waiting`: the wait once Continue
//                     is pressed, its 127.0.0.1 address to paste; `api-off`: signed in, but Google's check answers that
//                     the API is off, said as what to do under the same steps, and no profile left behind; `again`: a
//                     profile signed in before, with no steps and no page to make a second client; `open`: its
//                     install outlasted the press (Chrome keeps one fresh 5s), so the page is still to be opened;
//                     `opened`: once it was, by a press; `checking`: approved, the program being checked;
//                     `setup`: the slow install before `open`
//   g-search-console-*  Google Search Console's, the same
// A sheet of theirs taller than its screen is taken twice: its top, and `-end`, scrolled to its last line. Beside each,
// what a picture cannot hold still is measured (`CRAFT`): pill buttons, no outline or shadow at rest, one numbered list,
// each page linked once and 44px to a finger, fields of one height, nothing wider than its room.
//   f-zendesk-card    the catalog, Zendesk's card in view
//   g-zendesk-detail  Zendesk's page
//   h-zendesk-idle    Zendesk's sheet, nothing typed: the subdomain, the member's own public client (no secret)
//   i-zendesk-acme    the same with "acme" typed: its first step links to that Zendesk's own OAuth clients page, whole
//
// The four `integration.remote_mcp_oauth_*` calls and the machine's install are answered in the page, on its line to
// the sync worker: the start says `hub` (Zoho Cliq's is refused, as the hub refuses it, without its client secret), a
// poll says `pending` (`done` once `__shotsDone` is set, and the check then fails as Google's does with an API off), a
// cancel is done, the install is had (each held while `__shotsHold` names it). Nothing reaches a vendor, and no tab
// opens (`window.open` stood in). The record's own commands (connect, the profile) go to the real hub.
// Not a test: it says what it could not reach or what is not as asked, goes on, and exits 1.
//
//   CHROME=… node test/integrations-oauth-pkce-shots.mjs [folder]   (default $SHOTS_DIR or /tmp/oauth-pkce-shots)
//   SHOTS_VIEWS=desktop,tablet,phone  SHOTS_MODES=ink,paper  SHOTS_DIST=<built app>
//   SHOTS_WALKS=email,zoho,google,zendesk   (which sheets; default all)
//   SHOTS_PRINT_ONLY=a-email-google,c-zoho-idle  SHOTS_PRINT_Q=40  SHOTS_PRINT_SCALE=0.6   (print those, small, as WebP)

import { execFileSync } from "node:child_process";
import { mkdirSync, writeFileSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { openApp } from "./browser.mjs";
import { studioOf } from "./integrations-setup-wait-lib.mjs";
import { signInSeeded } from "./integrations-signed-in.mjs";

// The sheet where the member brings the address back: every hub catches it itself now, unless told not to.
process.env.PILL_DEMO_HUB_ENV = JSON.stringify({ PILL_HUB_FEATURES: "-oauth_loopback_capture" });

const HUB = resolve(dirname(fileURLToPath(import.meta.url)), "../../../target/release/pill-hub");

const out = resolve(process.argv[2] ?? process.env.SHOTS_DIR ?? "/tmp/oauth-pkce-shots");
mkdirSync(out, { recursive: true });
const J = JSON.stringify;
const wait = (ms) => new Promise((r) => setTimeout(r, ms));
/** Pictures whose name begins with one of these are printed too, between `===SHOT_BEGIN:<file>===` and
 * `===SHOT_END:<file>===` lines, as WebP at SHOTS_PRINT_Q (default 40) scaled by SHOTS_PRINT_SCALE (default 0.6): for a
 * sandbox whose files do not come back. Every PNG is still written whole. */
const PRINT_ONLY = (process.env.SHOTS_PRINT_ONLY ?? "").split(",").filter(Boolean);
const PRINT_Q = Number(process.env.SHOTS_PRINT_Q ?? 40);
const PRINT_SCALE = Number(process.env.SHOTS_PRINT_SCALE ?? 0.6);
const printed = [];
const taken = [];
const missed = [];
const notes = [];

/** The page's stand-in for the hub's sign-in calls and the machine's install (see the top). */
const STUB = `(() => {
  window.open = () => null;
  const answer = (name, args) => {
    const flow = "opk_shots";
    switch (name) {
      case "integration.install":
        return { ok: true, output: { kind: "integration_installed", ok: true, installed: true } };
      case "integration.remote_mcp_oauth_start": {
        // Zoho Cliq's sheet types a client secret before Continue: a start without it is refused, as the hub does.
        if (args.integration_id === "dev.pill.zoho-cliq" && !args.secrets?.client_secret) return { ok: false, reason: "enter the OAuth client secret" };
        // A Google Desktop client comes back to the loopback address alone, pasted back.
        if (/google-(analytics|search-console)$/.test(args.integration_id)) {
          if (!args.secrets?.client_secret) return { ok: false, reason: "enter the OAuth client secret" };
          return { ok: true, output: { kind: "integration_remote_mcp_oauth_started", flow_id: flow, authorize_url: "https://accounts.google.com/o/oauth2/v2/auth?client_id=shots&state=shots", redirect_uri: "http://127.0.0.1:51180/", callback_mode: "paste", expires_in_secs: 600 } };
        }
        const redirect = (args.callback_origin || location.origin) + "/oauth/remote-mcp/callback";
        return { ok: true, output: { kind: "integration_remote_mcp_oauth_started", flow_id: flow, authorize_url: "https://accounts.zoho.eu/oauth/v2/auth?client_id=1000.SHOTS&state=shots", redirect_uri: redirect, callback_mode: "hub", expires_in_secs: 600 } };
      }
      case "integration.profile_test": {
        const api = /analytics$/.test(args.integration_id) ? ["get_account_summaries", "Google Analytics Admin API", "analyticsadmin"] : ["list_sites", "Google Search Console API", "searchconsole"];
        return { ok: true, output: { kind: "integration_tested", ok: false, error: "its test tool " + api[0] + " failed: Error executing tool " + api[0] + ": 403 " + api[1] + " has not been used in project 123456789012 before or it is disabled. Enable it by visiting https://console.developers.google.com/apis/api/" + api[2] + ".googleapis.com/overview?project=123456789012 then retry. If you enabled this API recently, wait a few minutes for the action to propagate to our systems and retry." } };
      }
      case "integration.remote_mcp_oauth_poll":
        if (globalThis.__shotsDone) return { ok: true, output: { kind: "integration_remote_mcp_oauth", flow_id: flow, state: "done" } };
      case "integration.remote_mcp_oauth_finish":
        return { ok: true, output: { kind: "integration_remote_mcp_oauth", flow_id: flow, state: "pending" } };
      case "integration.remote_mcp_oauth_cancel":
        return { ok: true, output: { kind: "integration_remote_mcp_oauth_cancelled", flow_id: flow, cancelled: true } };
    }
    return null;
  };
  const Real = globalThis.Worker;
  globalThis.Worker = class extends Real {
    postMessage(m, ...rest) {
      try {
        if (m && m.op === "cmd" && typeof m.name === "string") {
          const a = answer(m.name, m.args || {});
          if (a) {
            const data = { op: "answer", answer: a.ok ? { id: m.id, ok: true, rev: 0, output: a.output } : { id: m.id, ok: false, reason: a.reason } };
            const say = () => (globalThis.__shotsHold === m.name ? setTimeout(say, 40) : this.dispatchEvent(new MessageEvent("message", { data })));
            setTimeout(say, 40);
            return;
          }
        }
      } catch {}
      return super.postMessage(m, ...rest);
    }
  };
})();`;

const text = (scope) => `(document.querySelector(${J(scope)})?.innerText ?? '')`;
const SHEET = `!!document.querySelector('.u-sheet')`;
/**
 * An expression that presses something, run as a person's own press (`userGesture`): a script's bare `click()` is none,
 * and the sheet then says the vendor's page is still to be opened, as it would be in a browser that held it back.
 */
const press = async (app, expression) => (await app.send("Runtime.evaluate", { expression, returnByValue: true, userGesture: true })).result?.value;
const click = (app, scope, re) =>
  press(app, `(() => { const re = new RegExp(${J(re.source)}, ${J(re.flags)}); const b = [...document.querySelectorAll(${J(`${scope} button`)})].filter((b) => b.getClientRects().length && !b.disabled && re.test((b.textContent || '').trim())).at(-1); if (!b) return false; b.scrollIntoView({ block: 'center' }); b.click(); return true; })()`);
/**
 * Types into the sheet's input for `name`, over what it holds, as a person does: focused, then typed. A secret's sealed
 * field is found by its own `data-k`; any other field by its label (`label`), the kit's Field having no `data-k` of its own.
 */
const type = async (app, name, value, label) => {
  const found = await app.run(`(() => {
    const box = document.querySelector('.u-sheet [data-k=${name}]');
    let i = box && box.querySelector('.um-secret-in, input, textarea');
    if (!i && ${J(label ?? "")}) {
      const l = [...document.querySelectorAll('.u-sheet label')].find((l) => (l.textContent || '').trim().startsWith(${J(label ?? "")}));
      i = l && (l.control || (l.htmlFor && document.getElementById(l.htmlFor)) || l.querySelector('input, textarea') || l.parentElement?.querySelector('input, textarea'));
    }
    if (!i) return false;
    i.scrollIntoView({ block: 'center' });
    i.focus();
    i.select?.();
    return true;
  })()`);
  if (found) await app.send("Input.insertText", { text: value });
  await wait(200);
  return found;
};

async function open(app, mode) {
  await app.send("Page.navigate", { url: "about:blank" });
  await wait(300);
  await app.send("Page.navigate", { url: `http://127.0.0.1:${app.port}/${mode === "paper" ? "?mode=paper" : ""}#/` });
  await app.until(`typeof __pill !== 'undefined' && !!document.querySelector('.col') && document.documentElement.dataset.mode === ${J(mode)}`, 30_000);
  await wait(400);
}

async function shot(app, name, tag, { ready, scope = ".u-sheet", must = [], never = [] }) {
  const file = `${name}-${tag}.png`;
  try {
    const late = ready ? await app.until(ready, 15_000).then(() => "", () => "not ready in 15s") : "";
    await wait(450);
    const words = String(await app.run(text(scope)));
    const sideways = await app.run(`document.documentElement.scrollWidth - innerWidth`);
    const g = await app.send("Page.captureScreenshot", { format: "png" });
    writeFileSync(join(out, file), Buffer.from(g.data, "base64"));
    taken.push(file);
    if (PRINT_ONLY.some((p) => file.startsWith(p))) {
      const size = await app.run(`({ w: innerWidth, h: innerHeight })`);
      const small = await app.send("Page.captureScreenshot", { format: "webp", quality: PRINT_Q, clip: { x: 0, y: 0, width: size.w, height: size.h, scale: PRINT_SCALE } });
      const named = file.replace(/\.png$/, ".webp");
      printed.push(`===SHOT_BEGIN:${named}===\n${small.data}\n===SHOT_END:${named}===`);
    }
    const bad = [...(late ? [late] : []), ...must.filter((m) => !words.includes(m)).map((m) => `missing "${m}"`), ...never.filter((n) => words.includes(n)).map((n) => `says "${n}"`), ...(sideways > 0 ? [`sideways ${sideways}px`] : [])];
    notes.push(`${file}: ${bad.length ? `FAIL ${bad.join("; ")}` : "ok"}`);
    if (bad.length) {
      notes.push(`  it said: ${words.replace(/\s+/g, " ").slice(0, 900)}`);
      missed.push(`${file}: ${bad.join("; ")}`);
    }
  } catch (e) {
    missed.push(`${file}: ${String(e.message ?? e).slice(0, 200)}`);
  }
}

const closeSheets = async (app) => {
  await app.run(`(() => { for (const b of document.querySelectorAll('.u-sheet .u-sheet-x')) b.click(); return true; })()`);
  await app.until(`!document.querySelector('.u-sheet')`, 5000).catch(() => {});
  await wait(300);
};
const page = async (app, ...path) => {
  await app.run(`(__pill.go({ project: null, screen: ${J({ kind: "settings-page", area: "integrations", path })} }), true)`);
  await app.until(`!!document.querySelector('.us-page #us-t')?.textContent`, 20_000).catch(() => {});
  await wait(300);
};
const openSheet = async (app, integration, more = {}) => {
  await page(app, integration);
  await app.run(`__pill.integrations.openSetup(${J({ integration, ...more })})`);
  await app.until(SHEET, 10_000).catch(() => {});
  await wait(400);
};

/** Zendesk: its card, its page, its sheet before and after a subdomain is typed. */
async function zendesk(app, tag) {
  await page(app);
  // Its shelf first: the page opens on what is connected.
  const tab = `document.querySelector('#um-int-tab-business_finance')`;
  await app.until(`!!${tab}`, 15_000).catch(() => missed.push(`f-${tag}: no Business, Finance & Sales tab`));
  await app.run(`(${tab}?.scrollIntoView({ inline: 'center', block: 'nearest' }), ${tab}?.click(), true)`);
  const card = `[...document.querySelectorAll('#um-int-shelf button.us-row')].find((e) => /^Zendesk/.test((e.innerText || '').trim()))`;
  await app.until(`!!(${card})`, 15_000).catch(() => missed.push(`f-${tag}: no Zendesk card`));
  await app.run(`(${card})?.scrollIntoView({ block: 'center' })`);
  await shot(app, "f-zendesk-card", tag, { scope: "#um-int-shelf", must: ["Zendesk", "Support tickets, customers and organizations"] });
  await page(app, "zendesk");
  await shot(app, "g-zendesk-detail", tag, { scope: ".us-page", ready: `${text(".us-page")}.includes('Finds tickets')`, must: ["Finds tickets, looks up customers, and sends replies or updates after you approve."] });
  // How many lines the about line takes, for the notes.
  const lines = await app.run(`(() => { const w = document.createTreeWalker(document.querySelector('.us-page'), NodeFilter.SHOW_TEXT); while (w.nextNode()) { if (!w.currentNode.data.includes('Finds tickets, looks up')) continue; const r = document.createRange(); r.selectNodeContents(w.currentNode); return new Set([...r.getClientRects()].map((x) => Math.round(x.top))).size; } return 0; })()`);
  notes.push(`g-zendesk-detail-${tag}: about on ${lines} line(s)`);
  await openSheet(app, "zendesk");
  await shot(app, "h-zendesk-idle", tag, {
    ready: `${text(".u-sheet")}.includes('Subdomain')`,
    must: ["Subdomain", "Client identifier", "choose Add OAuth client", "Read-only", "Standard", "Redirect URI", "Continue to Zendesk"],
    never: ["OAuth client identifier", "Client secret", "{subdomain}", "{client_id}"],
  });
  if (!(await type(app, "subdomain", "acme", "Subdomain"))) missed.push(`i-${tag}: no Subdomain field`);
  const link = `document.querySelector('.u-sheet .um-int-guide a.um-int-link')`;
  await app.until(`!!${link}`, 10_000).catch(() => missed.push(`i-${tag}: no link`));
  await app.run(`${link}?.scrollIntoView({ block: 'center' })`);
  await shot(app, "i-zendesk-acme", tag, { must: ["acme.zendesk.com", "Client identifier"] });
  const facts = await app.run(`(() => { const a = ${link}; if (!a) return null; const box = a.closest('.u-sheet').getBoundingClientRect(); const cut = [...a.querySelectorAll('*')].filter((e) => e.scrollWidth > e.clientWidth + 1 && getComputedStyle(e).overflow !== 'visible' && !e.classList.contains('u-sr')).map((e) => ({ cls: e.className, ends: getComputedStyle(e).textOverflow })); const r = a.getBoundingClientRect(); return { href: a.href, inside: r.left >= box.left && r.right <= box.right + 0.5, cut }; })()`);
  notes.push(`i-zendesk-acme-${tag}: link ${J(facts)}`);
  if (facts?.href !== "https://acme.zendesk.com/admin/apps-integrations/apis/oauth-clients") missed.push(`i-${tag}: link is ${facts?.href}`);
  if (!facts?.inside || facts.cut.length) missed.push(`i-${tag}: link cut, or past the sheet`);
  await closeSheets(app);
}

const WALKS = (process.env.SHOTS_WALKS ?? "email,zoho,google,zendesk").split(",");

/** What is not as asked of a Google sheet's craft, in words. */
const CRAFT = (finger, steps) => `(() => {
  const sheet = document.querySelector('.u-sheet');
  if (!sheet) return ['no sheet'];
  const css = (e) => getComputedStyle(e);
  const seen = (sel) => [...sheet.querySelectorAll(sel)].filter((e) => e.getClientRects().length && !e.closest('.u-sr'));
  const bad = [];
  const n = seen('.um-int-guide > li').length;
  if (n !== ${steps}) bad.push(n + ' steps, not ${steps}');
  const counts = seen('.um-int-steps').filter((l) => css(l.querySelector('li'), '::before').content !== 'none').length;
  if (counts > 1) bad.push(counts + ' numbered lists');
  const links = seen('a.um-int-link');
  if (links.length !== (${steps} ? 3 : 0)) bad.push(links.length + ' links');
  if (new Set(links.map((a) => a.href)).size < links.length) bad.push('one page linked twice');
  if (links.some((a) => !a.closest('.um-int-guide'))) bad.push('a page outside the steps');
  if (${finger}) for (const a of links) if (a.getBoundingClientRect().height < 44) bad.push('a link ' + a.getBoundingClientRect().height + 'px tall');
  if (seen('.um-int-copy-row, [data-k=redirect]').length) bad.push('a redirect address');
  const boxed = (e) => ['Top', 'Right', 'Bottom', 'Left'].some((s) => parseFloat(css(e)['border' + s + 'Width']) > 0 && !/rgba\\(0, 0, 0, 0\\)|transparent/.test(css(e)['border' + s + 'Color'])) || css(e).boxShadow !== 'none';
  for (const b of seen('button')) {
    // A finger's 44px holds a 36px pill, in a border that is not painted: the radius is the pill's.
    if (boxed(b) && b !== document.activeElement) bad.push('an outlined button: ' + (b.textContent || b.ariaLabel));
    if (b.matches('.u-btn, .u-ib') && parseFloat(css(b).borderTopLeftRadius) < Math.min(b.clientWidth, b.clientHeight) / 2 - 0.5) bad.push('a square button: ' + (b.textContent || b.ariaLabel));
  }
  const fields = new Set(seen('.um-int-inputs input.u-input, .um-int-inputs .um-secret-box').map((e) => Math.round(e.getBoundingClientRect().height)));
  if (fields.size > 1) bad.push('fields of ' + [...fields].join(' and ') + 'px');
  for (const e of seen('.um-int-setup, .um-int-setup *')) if (!/^(INPUT|TEXTAREA|SELECT|svg|path)$/i.test(e.tagName) && css(e).display !== 'inline' && css(e).textOverflow !== 'ellipsis' && e.scrollWidth > e.clientWidth + 1) bad.push('wider than its room: ' + (e.className || e.tagName));
  return bad;
})()`;
/** What scrolls in the sheet: its body, or the sheet itself. */
const BODY = `[document.querySelector('.u-sheet'), ...document.querySelectorAll('.u-sheet *')].find((e) => e && /auto|scroll/.test(getComputedStyle(e).overflowY) && e.scrollHeight > e.clientHeight + 1)`;
const scrolled = (app, to) => app.run(`(() => { const b = ${BODY}; if (!b) return false; b.scrollTop = ${to}; return true; })()`);

/** One Google sheet with its setup in sight: its picture, its craft, and its end where it is taller than its screen. */
async function setup(app, name, tag, finger, steps, more) {
  await app.run("document.activeElement?.blur()");
  await scrolled(app, 0);
  await shot(app, name, tag, more);
  for (const b of await app.run(CRAFT(finger, steps))) missed.push(`${name}-${tag}: ${b}`);
  if (await scrolled(app, "b.scrollHeight")) {
    await shot(app, name, `${tag}-end`, {});
    await scrolled(app, 0);
  }
}

/** The hub's own command, as the member; and its rows of a kind. */
const cmd = (app, name, args) => JSON.parse(execFileSync(HUB, ["cmd", name, J(args), "--data", app.hub], { stdio: ["ignore", "pipe", "pipe"] }).toString());
const rows = (app, kind) => JSON.parse(execFileSync(HUB, ["get", "rows", J({ kind }), "--data", app.hub]).toString()).result.map((r) => r.row);
const idOf = (o) => o?.result?.output?.row?.id ?? o?.output?.row?.id ?? o?.result?.row?.id ?? "";

/** Holds the page's answer to one command until another is named, or none (""). */
const hold = (app, name) => app.run(`(globalThis.__shotsHold = ${J(name)}, true)`);
/** Waits until the last press is no longer fresh, as Chrome itself says it. */
const stale = (app, what) => app.until("!navigator.userActivation.isActive", 15_000).catch(() => missed.push(`${what}: the press never went stale`));
/** What the sheet says it is at, whether that spins, and the buttons in sight, exactly; what is not so, in words. */
const waitIs = async (app, what, want) => {
  const got = await app.run(`(() => { const s = document.querySelector('.u-sheet'); const b = (q) => [...s.querySelectorAll(q)].filter((e) => e.getClientRects().length).map((e) => e.textContent.trim()); return { says: b('.um-int-wait > span:last-child, .um-int-now').join('|'), spins: !!s.querySelector('.um-int-wait'), foot: b('.u-sheet-f .u-btn'), body: b('[data-k=paste] button') }; })()`);
  for (const k of Object.keys(want)) if (J(got[k]) !== J(want[k])) missed.push(`${what}: ${k} is ${J(got[k])}, not ${J(want[k])}`);
};
/** What has the focus: a button by its words, a field by its type, else its tag. */
const focusIs = async (app, what, want) => {
  const got = await app.run(`(() => { const e = document.activeElement; return e?.matches('button') ? e.textContent.trim() : e?.matches('input') ? e.type : e?.closest('.um-int-sheet') === e ? 'sheet' : e?.tagName ?? ''; })()`);
  if (got !== want) missed.push(`${what}: the focus is on ${J(got)}, not ${J(want)}`);
};
/** Where the foot's buttons are, by their words. */
const footAt = (app) => app.run(`Object.fromEntries([...document.querySelectorAll('.u-sheet .u-sheet-f .u-btn')].map((b) => { const r = b.getBoundingClientRect(); return [b.textContent.trim(), { x: r.x, y: r.y, w: r.width, h: r.height }]; }))`);
/** The part two boxes share, or null. */
const shared = (a, b) => {
  const [x, y] = [Math.max(a.x, b.x), Math.max(a.y, b.y)];
  const [w, h] = [Math.min(a.x + a.w, b.x + b.w) - x, Math.min(a.y + a.h, b.y + b.h) - y];
  return w > 0 && h > 0 ? { x, y, w, h } : null;
};

/** Google Analytics and Google Search Console: the member's own Desktop client, step by step, and every way it goes on. */
async function google(app, tag, finger) {
  for (const [id, name, key, api, reuse] of [
    ["google-analytics", "Google Analytics", "f-analytics", "Google Analytics Admin API", "Google Search Console"],
    ["google-search-console", "Google Search Console", "g-search-console", "Google Search Console API", "Google Analytics"],
  ]) {
    const never = ["ervice account", "so Pill cannot inspect its code", "{client_id}", "/oauth/remote-mcp/callback", "Choose file", "Redirect URI", "127.0.0.1", "in your app's settings", "googleapis.com/auth", "undefined"];
    const asked = { must: ["Personal Mode", "Audience Internal", "OAuth client ID", "OAuth client secret", `Reuse one from ${reuse} in the same Google Cloud project`, "Read-only"], never: [...never, "Create a Google OAuth client", "Calendar & Contacts"] };
    await closeSheets(app);
    await openSheet(app, id);
    await setup(app, `${key}-idle`, tag, finger, 4, { ready: `${text(".u-sheet")}.includes('OAuth client ID')`, must: [...asked.must, `Continue to ${name}`], never: asked.never });
    const go = async (state) => {
      if (!(await type(app, "client_id", "1234567890-abc123.apps.googleusercontent.com", "OAuth client ID"))) missed.push(`${key}-${state}-${tag}: no client ID field`);
      if (!(await type(app, "client_secret", "GOCSPX-shots-0123456789"))) missed.push(`${key}-${state}-${tag}: no client secret field`);
      if (!(await click(app, ".u-sheet", /^Continue to /))) missed.push(`${key}-${state}-${tag}: no Continue`);
    };
    // Its install outlasts the press: Google's page is still to be opened.
    const toOpen = async (state) => {
      await hold(app, "integration.install");
      await go(state);
      if (state === "open") await shot(app, `${key}-setup`, tag, { ready: `!!document.querySelector('.u-sheet .u-setup')`, must: [`Setting up ${name}`, "may take a few minutes", "Stop waiting"], never: ["GOCSPX-shots", "to approve", "Finish"] });
      await stale(app, `${key}-${state}-${tag}`);
      await hold(app, "");
      await app.until(`!!document.querySelector('.u-sheet input[type=url]')`, 15_000).catch(() => missed.push(`${key}-${state}-${tag}: never asked for the address`));
    };
    await toOpen("open");
    await shot(app, `${key}-open`, tag, { ready: `!!document.querySelector('.u-sheet input[type=url]')`, never: ["GOCSPX-shots", "Waiting for", "Open the page again"] });
    await waitIs(app, `${key}-open-${tag}`, { says: `Open ${name} to approve.`, spins: false, foot: ["Stop waiting", `Open ${name}`], body: [] });
    await focusIs(app, `${key}-open-${tag}`, `Open ${name}`);
    const before = await footAt(app);
    if (!(await click(app, ".u-sheet .u-sheet-f", /^Open /))) missed.push(`${key}-opened-${tag}: nothing to open`);
    await shot(app, `${key}-opened`, tag, { ready: `${text(".u-sheet")}.includes('Waiting for you to approve')` });
    await waitIs(app, `${key}-opened-${tag}`, { says: `Waiting for you to approve in ${name}.`, spins: true, foot: ["Stop waiting", "Finish"], body: ["Open the page again"] });
    await focusIs(app, `${key}-opened-${tag}`, tag.startsWith("phone") ? "Finish" : "url");
    if (id === "google-search-console") {
      // A double press on Open, where its second half would be on "Stop waiting" if the foot moves under it.
      const after = await footAt(app);
      const under = shared(before[`Open ${name}`], after["Stop waiting"]);
      notes.push(`${key}-double-${tag}: Open was ${J(before[`Open ${name}`])}; then Stop waiting ${J(after["Stop waiting"])}, Finish ${J(after.Finish)}; shared with Stop waiting ${J(under)}`);
      await click(app, ".u-sheet", /^Stop waiting$/);
      await app.until(`${text(".u-sheet")}.includes('OAuth client ID')`, 10_000).catch(() => {});
      await toOpen("double");
      await wait(300);
      const on = under ?? (await footAt(app))[`Open ${name}`];
      const at = { x: on.x + on.w / 2, y: on.y + on.h / 2, button: "left" };
      for (const clickCount of [1, 2]) {
        for (const type of ["mousePressed", "mouseReleased"]) await app.send("Input.dispatchMouseEvent", { type, ...at, clickCount });
        await wait(120);
      }
      await wait(600);
      await waitIs(app, `${key}-double-${tag}`, { says: `Waiting for you to approve in ${name}.`, foot: ["Stop waiting", "Finish"], body: ["Open the page again"] });
      if (await app.run(`${text(".u-sheet")}.includes('Paste the whole address')`)) missed.push(`${key}-double-${tag}: told off for no address`);
    }
    await click(app, ".u-sheet", /^Stop waiting$/);
    await app.until(`${text(".u-sheet")}.includes('OAuth client ID')`, 10_000).catch(() => {});
    await go("waiting");
    await shot(app, `${key}-waiting`, tag, {
      ready: `!!document.querySelector('.u-sheet input[type=url]')`,
      must: [`Waiting for you to approve in ${name}.`, "Address you were sent to", "After you approve, the page may not load. Copy its address from the address bar.", "Finish", "Stop waiting"],
      never: ["GOCSPX-shots", "Paste address instead"],
    });
    // Approved at Google: the program is checked, and its own check then answers that the API is off.
    await hold(app, "integration.profile_test");
    await app.run("(globalThis.__shotsDone = true)");
    await shot(app, `${key}-checking`, tag, { ready: `${text(".u-sheet")}.includes('Checking')`, never: ["GOCSPX-shots", "Waiting for", "Address you were sent to"] });
    await waitIs(app, `${key}-checking-${tag}`, { says: `Checking ${name} on ${studioOf(app.hub).name}.`, foot: ["Stop waiting"], body: [] });
    // The field held the focus and is gone: the sheet has it, never the page behind.
    if (!(await app.run(`!!document.activeElement?.closest('.u-sheet')`))) missed.push(`${key}-checking-${tag}: the focus left the sheet`);
    await hold(app, "");
    await setup(app, `${key}-api-off`, tag, finger, 4, {
      ready: `!!document.querySelector('.u-sheet .um-int-fault')`,
      must: [...asked.must, `${api} is off in its Google Cloud project. Turn it on, wait a few minutes, then try again.`, "Try again"],
      never: [...asked.never, "Connected", "propagate to our systems"],
    });
    await app.run("(globalThis.__shotsDone = false, true)");
    await closeSheets(app);
    const left = rows(app, "integration_profile").filter((p) => p.integration_id === id && !p.removed_at);
    if (left.length) missed.push(`${key}-api-off-${tag}: a profile left behind (${left.map((p) => p.auth_state).join(", ")})`);
    // Signed in before: its client is made.
    const connection = idOf(cmd(app, "integration.connect", { integration_id: id, default_node: rows(app, "node").find((n) => !n.revoked && !n.sandbox)?.id }));
    const profile = idOf(cmd(app, "integration.profile_add", { integration_id: id, name: "Work", capability_tier: "read_only", fields: { client_id: "1234567890-abc123.apps.googleusercontent.com" } }));
    if (!signInSeeded(HUB, app.hub, (p) => p.id === profile).signed.length) missed.push(`${key}-again-${tag}: not signed in`);
    await page(app, id);
    await app.until(`${text(".us-page")}.includes('Work') && !${text(".us-page")}.includes('Unchecked')`, 20_000).catch(() => missed.push(`${key}-again-${tag}: its page never said it is signed in`));
    await openSheet(app, id, { again: profile });
    await setup(app, `${key}-again`, tag, finger, 0, { ready: `${text(".u-sheet")}.includes('OAuth client ID')`, must: ["OAuth client ID", "OAuth client secret"], never: asked.never });
    await closeSheets(app);
    cmd(app, "integration.profile_remove", { profile });
    if (connection) cmd(app, "integration.disconnect", { connection });
  }
}

async function walk(app, tag, mode, finger) {
  await open(app, mode);
  if (WALKS.includes("google")) await google(app, tag, finger);
  if (WALKS.includes("email")) await email(app, tag);
  if (WALKS.includes("zoho")) await zoho(app, tag);
  if (WALKS.includes("zendesk")) await zendesk(app, tag);
}

async function email(app, tag) {
  // a: Email, Google: the member's own client, its links, and the addresses to allow.
  await openSheet(app, "emails", { provider: "google_oauth" });
  await shot(app, "a-email-google", tag, {
    ready: `${text(".u-sheet")}.includes('OAuth client ID')`,
    must: ["Google account email", "OAuth client ID", "OAuth client secret", "Redirect URI", "http://127.0.0.1:51180/", "Continue to Google"],
    never: ["so Pill cannot inspect its code", "App password", "{client_id}", "/oauth/remote-mcp/callback", "Redirect URIs"],
  });
  // b: Email, Outlook: Microsoft's app registration, its secret optional.
  await closeSheets(app);
  await openSheet(app, "emails", { provider: "outlook_oauth" });
  await shot(app, "b-email-outlook", tag, {
    ready: `${text(".u-sheet")}.includes('Application (client) ID')`,
    must: ["Microsoft account email", "Application (client) ID", "Client secret", "Redirect URI", "Continue to Outlook"],
    never: ["so Pill cannot inspect its code", "App password"],
  });
  await closeSheets(app);
}

async function zoho(app, tag) {
  // c: Zoho Cliq: nine data centers, its two levels, the member's own client.
  await openSheet(app, "zoho-cliq");
  await shot(app, "c-zoho-idle", tag, {
    ready: `${text(".u-sheet")}.includes('Data center')`,
    must: ["Data center", "Client ID", "Client secret", "Read-only", "Standard", "this redirect URI:", "Continue to Zoho Cliq"],
    never: ["so Pill cannot inspect its code", "zohomcp"],
  });
  const go = async () => {
    if (!(await type(app, "client_id", "1000.SHOTSCLIENT0123456789ABCD", "Client ID"))) missed.push(`d-${tag}: no Client ID field`);
    if (!(await type(app, "client_secret", "shots-secret-0123456789"))) missed.push(`d-${tag}: no Client secret field`);
    if (!(await click(app, ".u-sheet", /^Continue to /))) missed.push(`d-${tag}: no Continue`);
  };
  // d-zoho-open: added slowly, so Zoho's page is still to be opened: the primary opens it, and is then the page again.
  await hold(app, "integration.install");
  await go();
  await stale(app, `d-zoho-open-${tag}`);
  await hold(app, "");
  await shot(app, "d-zoho-open", tag, { ready: `${text(".u-sheet")}.includes('Paste address instead')`, never: ["shots-secret", "Waiting for"] });
  await waitIs(app, `d-zoho-open-${tag}`, { says: "Open Zoho Cliq to approve.", spins: false, foot: ["Stop waiting", "Open Zoho Cliq"], body: ["Paste address instead"] });
  await focusIs(app, `d-zoho-open-${tag}`, "Open Zoho Cliq");
  await click(app, ".u-sheet .u-sheet-f", /^Open Zoho Cliq$/);
  await shot(app, "d-zoho-opened", tag, { ready: `${text(".u-sheet")}.includes('Open the page again')`, never: ["shots-secret"] });
  await waitIs(app, `d-zoho-opened-${tag}`, { says: "Waiting for you to approve in Zoho Cliq.", spins: true, foot: ["Stop waiting", "Open the page again"] });
  await focusIs(app, `d-zoho-opened-${tag}`, "Open the page again");
  await click(app, ".u-sheet", /^Stop waiting$/);
  await app.until(`${text(".u-sheet")}.includes('Data center')`, 10_000).catch(() => {});
  // d: the wait: the program added, the profile made, Zoho's page open; pasting one press away.
  await go();
  await app.until(`${text(".u-sheet")}.includes('Waiting for you to approve')`, 20_000).catch(() => {});
  await app.until(`${text(".u-sheet")}.includes('Paste address instead')`, 15_000).catch(() => {});
  await click(app, ".u-sheet", /^Paste address instead$/);
  await shot(app, "d-zoho-waiting", tag, {
    ready: `!!document.querySelector('.u-sheet input[type=url]')`,
    must: ["Waiting for you to approve in Zoho Cliq.", "Address you were sent to", "Finish", "Stop waiting", "Open the page again"],
    never: ["shots-secret"],
  });
  await click(app, ".u-sheet", /^Stop waiting$/);
  await wait(300);
  await closeSheets(app);
  // e: Zoho Cliq's own page: its levels and its 30-second trigger.
  await page(app, "zoho-cliq");
  await shot(app, "e-zoho-detail", tag, { scope: ".us-page", ready: `${text(".us-page")}.includes('Zoho Cliq')`, must: ["Zoho Cliq", "New message"], never: ["zohomcp", "Pill cannot inspect it"] });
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
    await app.send("Page.addScriptToEvaluateOnNewDocument", { source: STUB });
    await app.send("Emulation.setDeviceMetricsOverride", { width, height, deviceScaleFactor: 0, mobile: finger });
    if (finger) await app.send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 5 });
    for (const mode of MODES) await walk(app, `${view}-${mode === "ink" ? "dark" : "light"}`, mode, finger).catch((e) => missed.push(`${view}-${mode}: ${String(e.message ?? e).slice(0, 300)}`));
  } catch (e) {
    missed.push(`${view}: ${String(e.message ?? e).slice(0, 300)}`);
  } finally {
    await app.close();
  }
}

writeFileSync(join(out, "notes.txt"), `${notes.join("\n")}\n${missed.length ? `\nnot as asked:\n  ${missed.join("\n  ")}\n` : "\nevery picture as asked\n"}`);
for (const p of printed) console.log(p);
console.log(notes.join("\n"));
console.log(`shots: ${taken.length} taken in ${out}`);
console.log(missed.length ? `shots: not as asked:\n  ${missed.join("\n  ")}` : "shots: every picture as asked");
process.exitCode = missed.length ? 1 : 0;
