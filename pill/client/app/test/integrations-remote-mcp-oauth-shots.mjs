// Pictures of a hosted MCP server's sign-in run by the hub (Bridge 2) for the UI quality gate's Layer 3
// (engineering/ui-quality-gate), at desktop (1440x900, a mouse), tablet (834x1194, a finger) and phone (390x844, a
// finger), in Ink (dark) and Paper (light), against the branch's own hub and stand-in node:
//
//   a-dcr-idle         Better Stack's sheet: nothing to type, the server found and its client registered by the hub
//   b-byo-idle         PagerDuty's sheet: the member's own OAuth client (its service region, its client ID and
//                      secret, each with the link to make it)
//   b-operator-idle    Frame.io's sheet, whose server Adobe runs: it says where the server runs, and names no operator
//   b-operator-page    Frame.io's page before it is connected: What runs says its Server and that Pill cannot inspect its source,
//                      never who runs it
//   b-servers-page     Google Workspace's page: several servers, so no one address: "Hosted"
//   b-hosted-list      the Connected list: each hosted server by the address its profile reaches (Notion's, Vanta's
//                      in Europe), "2 servers" where its profiles reach two (Intercom's), Splunk's as the member's own;
//                      on a phone, their profiles alone
//   b-hosted-page      Notion's page, connected: What runs says its server and where the sign-in is kept, with no Runs on
//   b-region-page      Vanta's, connected in Europe: the server the list names, never the default region's
//   b-regions-page     Intercom's, connected in two regions: "2 servers"
//   c-waiting          the wait, the vendor's page open: "Paste address instead" on the sheet's text edge (measured)
//   c-waiting-long     the same on a site too long for the line: under the wait, at the line's end (measured)
//   c-waiting-paste    the same, "Paste address instead" pressed: "Finish" the primary, the page
//                      again a plain press under the field
//   c-paste-hub        the same, the address asked for by the hub (`callback_mode: "paste"`)
//   c-paste-empty      "Finish" pressed with nothing pasted
//   c-paste-refused    an address the hub refused, in its own words (remote_mcp_oauth.rs `pasted_return`)
//   c-paste-ended      the address taken, then its code refused by the vendor's server: the sheet failed at once, with
//                      Details, never still waiting and never the server's address in its line
//   d-expired          the sign-in ran out
//   d-error            the hub refused the start
//   f-too-long         approved in Linear, then its server's answer longer than Pill reads: never that it was not approved
//   f-too-long-details the same, its Details open: what the hub said in full
//   f-check            approved, then Linear's server refused the new sign-in
//   f-down             approved, then Linear's server answered 503
//   f-turned-down      the member's own no in Linear: "The sign-in was not approved.", with no Details
//   f-read-only        approved in Linear, whose server gave more than Read-only or did not say: what to do about it
//   f-read-only-details  the same, its Details open: the hub's own sentence
//   f-read-only-own-app  the same at Zoom, whose app is the member's own: use another; f-read-only-own-app-details
//   g-unclear          Zendesk (a program's sign-in the hub runs), approved, its server naming no access; g-unclear-details
//   h-oauth-failed     WHOOP's own browser sign-in ended with an exit code alone: never that the page was closed
//   h-oauth-signal     the same, its program killed: never that it "was ended by a signal" but under Details
//   i-browser-failed   Uber's window on the machine ended with an exit code alone: never that the window was closed; its
//                      primary opens the window again (desktop and tablet)
//   i-browser-expired  the same, Pill's own time limit run out: never blamed on Uber (desktop and tablet)
//   i-browser-signal   the same, its program killed: as i-browser-failed, with no Details (desktop and tablet)
//   i-browser-phone    Uber's sheet on a phone, which is never the machine the window opens on: where to sign in, with no
//                      window promised, no level asked and no "Open sign-in window"; "Close", nothing to cancel (phone)
//   i-browser-phone-no-tool  the same before Web Browser is added: never asked for first, on a phone (phone)
//   i-browser-phone-again    the same, Uber signed in again: "Runs on" first, with no rule of its own under the header's (phone)
//   j-github-again     GitHub signed in again, which asks nothing first either: the same one rule (desktop and tablet)
//   e-lower-confirm    a hosted profile's level lowered from its page: asked first
//   e-signed-out       once lowered: Signed out, "Level lowered, sign in again", "Sign in again" (the row stood in: a seed
//                      holds no sign-in to let go, see the stub)
//
// The four `integration.remote_mcp_oauth_*` calls are answered in the page, on its line to the sync worker (as
// integrations-stand-in.mjs answers a machine's calls): the start says `hub` (or `paste` for PagerDuty and Xero, whose
// vendors send the member back to a fixed address, or for any while `__rmPaste` is set, as on a line that is not straight
// to the hub), a poll says `pending` (or what `__rmPoll` says), a cancel is done.
// A machine's own calls (WHOOP's and Zendesk's program added, a secret handed over) are integrations-stand-in.mjs's, and
// a live sign-in's (`integration.owner_step_*`) this file's: it ends at once as `__rmStepState` ("failed" unless set) for
// the reason `__rmStepErr` (WHOOP's program's exit code unless set), with an exit code only where the reason names one,
// as the machine has it (owner_step.rs).
// Nothing reaches a vendor, and no tab opens (`window.open` stood in). The record's own commands go to the real hub, so
// the lowered level is the hub's own doing. Not a test: it says what it could not reach and goes on.
//
//   CHROME=… node test/integrations-remote-mcp-oauth-shots.mjs [folder]   (default $SHOTS_DIR or /tmp/bridge2-shots)
//   SHOTS_VIEWS=desktop,tablet,phone  SHOTS_MODES=ink,paper  SHOTS_DIST=<built app>
//   SHOTS_WALKS=sheets,finishes,programs,lower   (which parts; default all)
//   SHOTS_PRINT_ONLY=c-waiting,b-byo  SHOTS_PRINT_JPEG=60   (print only those, as JPEG; every PNG is still written)
//
// Each picture is a PNG in the folder, and is printed as base64 between `===SHOT_BEGIN:<file>===` and
// `===SHOT_END:<file>===` lines, for a sandbox whose files do not come back (SHOTS_PRINT=0 to leave that out).

import { execFileSync } from "node:child_process";
import { mkdirSync, writeFileSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { openApp } from "./browser.mjs";
import { signInSeeded } from "./integrations-signed-in.mjs";
import { STUB as MACHINE } from "./integrations-stand-in.mjs";

const here = dirname(fileURLToPath(import.meta.url));
const HUB = resolve(here, "../../../target/release/pill-hub");
const out = resolve(process.argv[2] ?? process.env.SHOTS_DIR ?? "/tmp/bridge2-shots");
mkdirSync(out, { recursive: true });
const J = JSON.stringify;
const wait = (ms) => new Promise((r) => setTimeout(r, ms));
const PRINT = process.env.SHOTS_PRINT !== "0";
/** Only pictures whose name begins with one of these are printed (a job keeps the newest 512 KiB of its output). */
const PRINT_ONLY = (process.env.SHOTS_PRINT_ONLY ?? "").split(",").filter(Boolean);
/** Printed as JPEG at this quality (the PNG is still written whole); unset: the PNG itself. */
const PRINT_JPEG = Number(process.env.SHOTS_PRINT_JPEG ?? 0);
/** The printed copy's format where a quality is given: `jpeg` (default) or `webp` (smaller, for a job's 512 KiB window). */
const PRINT_FORMAT = process.env.SHOTS_PRINT_FORMAT === "webp" ? "webp" : "jpeg";
/** The parts walked, each on its own sheets. */
const WALKS = (process.env.SHOTS_WALKS ?? "sheets,finishes,programs,lower").split(",");
const printed = [];
const taken = [];
const missed = [];
const notes = [];

const cmd = (hub, name, args) => {
  try {
    return JSON.parse(execFileSync(HUB, ["cmd", name, J(args), "--data", hub]).toString());
  } catch (e) {
    try {
      return JSON.parse(String(e.stdout || "{}") || "{}");
    } catch {
      return { ok: false, error: String(e.stderr || e.message).slice(0, 300) };
    }
  }
};
/** A command on the hub's own demo seat, as integrations-signed-in.mjs sends its own. */
const asHub = (hub, name, args) => {
  try {
    return JSON.parse(execFileSync(HUB, ["cmd", name, J(args), "--as-hub", "--data", hub], { stdio: ["ignore", "pipe", "pipe"] }).toString());
  } catch (e) {
    return { ok: false, error: String(e.stderr || e.stdout || e.message).slice(0, 300) };
  }
};
const rowsOf = (hub, kind) => JSON.parse(execFileSync(HUB, ["get", "rows", J({ kind }), "--data", hub]).toString()).result.map((r) => r.row);
const idOf = (o) => o?.result?.output?.row?.id ?? o?.output?.row?.id ?? o?.result?.row?.id ?? "";

/** The page's stand-in for the hub's hosted sign-in calls (see the top). */
const STUB = `(() => {
  const PASTE = { pagerduty: "http://localhost:51130/callback", xero: "http://localhost:51122/" };
  const sent = (globalThis.__rmSent = []);
  globalThis.__rmFail = {};
  globalThis.__rmPoll = "pending";
  globalThis.__rmPaste = false;
  globalThis.__rmFinishMs = 40;
  window.open = () => null;
  const answer = (name, args) => {
    const fail = globalThis.__rmFail[name];
    if (fail) return { ok: false, reason: fail };
    const flow = "rmf_shots";
    switch (name) {
      case "integration.remote_mcp_oauth_start": {
        const pinned = PASTE[args.integration_id] || (globalThis.__rmPaste ? "http://127.0.0.1:51180/" : "");
        const redirect = pinned || (args.callback_origin || location.origin) + "/oauth/remote-mcp/callback";
        return { ok: true, output: { kind: "integration_remote_mcp_oauth_started", flow_id: flow, authorize_url: "https://" + (globalThis.__rmSite || "auth.example.com") + "/authorize?client_id=pill&state=shots", redirect_uri: redirect, callback_mode: pinned ? "paste" : "hub", expires_in_secs: 600 } };
      }
      case "integration.remote_mcp_oauth_poll":
      case "integration.remote_mcp_oauth_finish": {
        const said = globalThis.__rmPoll;
        if (said && typeof said === "object") return { ok: false, reason: said.reason };
        return { ok: true, output: { kind: "integration_remote_mcp_oauth", flow_id: flow, state: said } };
      }
      case "integration.remote_mcp_oauth_cancel":
        return { ok: true, output: { kind: "integration_remote_mcp_oauth_cancelled", flow_id: flow, cancelled: true } };
      case "integration.owner_step_start":
        return { ok: true, output: { kind: "integration_owner_step_started", session_id: "ostep_shots" } };
      case "integration.owner_step_poll": {
        const error = globalThis.__rmStepErr || "gcloud ended with exit code 1";
        const code = /ended with exit code (\\d+)$/.exec(error);
        return { ok: true, output: { kind: "integration_owner_step_events", session_id: "ostep_shots", state: globalThis.__rmStepState || "failed", seq: 1, chunks: [], exit_code: code ? Number(code[1]) : null, error } };
      }
      case "integration.owner_step_cancel":
        return { ok: true, output: { kind: "integration_owner_step_cancelled", session_id: "ostep_shots", cancelled: true } };
    }
    return { ok: false, reason: "unknown" };
  };
  // The seeded profile holds no sign-in (the hub alone keeps one, never a seed), so lowering it signs nothing out
  // (Step 4 P2-1). Once \`__rmSignedOut\` is set, the profile row the worker hands the page is drawn as the hub marks a
  // lowered sign-in: expired, with its reason. The hub's own path is the e2e test's (remote_mcp_oauth_bridge2.rs).
  const mark = (v, depth = 0) => {
    if (!globalThis.__rmSignedOut || !v || typeof v !== "object" || depth > 10) return;
    if (Array.isArray(v)) return void v.forEach((x) => mark(x, depth + 1));
    if (v.integration_id === "notion" && v.slug === "work" && "auth_state" in v) {
      v.auth_state = "expired";
      v.auth_reason = globalThis.__rmSignedOut;
    }
    for (const k in v) if (v[k] && typeof v[k] === "object") mark(v[k], depth + 1);
  };
  const wrap = (fn, self) => (ev) => {
    try {
      mark(ev.data);
    } catch {}
    return fn.call(self, ev);
  };
  const Real = globalThis.Worker;
  globalThis.Worker = class extends Real {
    addEventListener(type, fn, ...rest) {
      return super.addEventListener(type, type === "message" && typeof fn === "function" ? wrap(fn, this) : fn, ...rest);
    }
    set onmessage(fn) {
      super.onmessage = typeof fn === "function" ? wrap(fn, this) : fn;
    }
    get onmessage() {
      return super.onmessage;
    }
    postMessage(m, ...rest) {
      try {
        if (m && m.op === "cmd" && typeof m.name === "string" && /^integration\\.(?:remote_mcp_oauth_|owner_step_)/.test(m.name)) {
          sent.push({ name: m.name, keys: Object.keys(m.args || {}) });
          const a = answer(m.name, m.args || {});
          const data = { op: "answer", answer: a.ok ? { id: m.id, ok: true, rev: 0, output: a.output } : { id: m.id, ok: false, reason: a.reason, rejected: { kind: "invalid", why: a.reason } } };
          setTimeout(() => this.dispatchEvent(new MessageEvent("message", { data })), m.name.endsWith("_finish") ? globalThis.__rmFinishMs : 40);
          return;
        }
      } catch {}
      return super.postMessage(m, ...rest);
    }
  };
})();`;

const text = (scope) => `(document.querySelector(${J(scope)})?.innerText ?? '')`;
const SHEET = `!!document.querySelector('.u-sheet')`;
/** Where "Paste address instead" starts, the sheet's text edge, and its target's height. */
const PASTE_EDGE = `(() => {
  const b = document.querySelector('.u-sheet .um-int-f[data-k="paste"] > button');
  const line = document.querySelector('.u-sheet .um-int-wait');
  if (!b || !line) return null;
  const r = document.createRange();
  r.selectNodeContents(b);
  return { words: r.getBoundingClientRect().left, sheet: line.getBoundingClientRect().left, tall: b.getBoundingClientRect().height };
})()`;
/** The site a wait is on: at the line's end, and on the wait's own line, or (`wraps`) the next, one too long for it. */
const siteCheck = (wraps = false) => `(() => {
  const site = document.querySelector('.u-sheet .um-int-paste-at'), line = document.querySelector('.u-sheet .um-int-paste-now'), says = line?.querySelector('.um-int-wait');
  if (!site || !says) return ['no site by the wait'];
  const range = document.createRange();
  range.selectNodeContents(site);
  const [s, w, l] = [range, says, line].map((e) => e.getBoundingClientRect());
  const out = [];
  if (Math.abs(s.right - l.right) > 1) out.push('the site ends ' + (l.right - s.right) + "px off the line's end");
  if (${wraps} ? s.top < w.bottom : Math.abs((s.top + s.bottom) / 2 - (w.top + w.bottom) / 2) > 2) out.push(${wraps} ? 'the site does not wrap' : 'the site is not on the line of its wait');
  return out;
})()`;
/** The Connected table's chevrons, each centred on its row's words to within a pixel (none on a phone, whose rows are the kit's). */
const CHEVRONS = `[...document.querySelectorAll('.um-int-conn tbody > tr')].flatMap((tr) => {
  const mid = (e) => { const r = e.getBoundingClientRect(); return (r.top + r.bottom) / 2; };
  const ic = tr.querySelector('td.end > .ic'), name = tr.querySelector('.um-int-name');
  if (!ic || !name) return [];
  const off = mid(ic) - mid(name);
  return Math.abs(off) > 1 ? ['the chevron of ' + name.textContent.trim() + ' is ' + off.toFixed(1) + 'px off its words'] : [];
})`;
/** The Server row's value: an address in the interface's own code face, whole; words in none. */
const serverFace = (server) => `(() => {
  const code = [...document.querySelectorAll('.us-page .us-row-e > code')].find((c) => c.textContent === ${J(server)});
  if (!${J(server)}.includes('.')) return code ? ['words drawn as code'] : [];
  if (!code) return ['no address in code'];
  const s = getComputedStyle(code), probe = document.body.appendChild(Object.assign(document.createElement('span'), { style: 'font: var(--u-t-code)' }));
  const want = getComputedStyle(probe).fontFamily;
  probe.remove();
  return [...(s.fontFamily === want ? [] : ['the address is in ' + s.fontFamily + ', not ' + want]), ...(code.scrollWidth > code.clientWidth ? ['the address is cut short'] : [])];
})()`;
/**
 * An expression that presses something, run as a person's own press (`userGesture`): a script's bare `click()` is none,
 * and the sheet then says the vendor's page is still to be opened, as it would be in a browser that held it back.
 */
const press = async (app, expression) => (await app.send("Runtime.evaluate", { expression, returnByValue: true, userGesture: true })).result?.value;
/** Clicks the last visible, enabled button in `scope` whose words match. */
const click = (app, scope, re) =>
  press(app, `(() => { const re = new RegExp(${J(re.source)}, ${J(re.flags)}); const b = [...document.querySelectorAll(${J(`${scope} button`)})].filter((b) => b.getClientRects().length && !b.disabled && re.test((b.textContent || '').trim())).at(-1); if (!b) return false; b.scrollIntoView({ block: 'center' }); b.click(); return true; })()`);

async function open(app, mode) {
  await app.send("Page.navigate", { url: "about:blank" });
  await wait(300);
  await app.send("Page.navigate", { url: `http://127.0.0.1:${app.port}/${mode === "paper" ? "?mode=paper" : ""}#/` });
  await app.until(`typeof __pill !== 'undefined' && !!document.querySelector('.col') && document.documentElement.dataset.mode === ${J(mode)}`, 30_000);
  await wait(400);
}

/** One picture, as PNG; with what the page must say, and must never, and what `check` (run in the page) finds wrong. */
async function shot(app, name, tag, { ready, scope = ".u-sheet", must = [], never = [], check = "[]" }) {
  const file = `${name}-${tag}.png`;
  try {
    const late = ready ? await app.until(ready, 15_000).then(() => "", () => "not ready in 15s") : "";
    await wait(450);
    const words = String(await app.run(text(scope)));
    const sideways = await app.run(`document.documentElement.scrollWidth - innerWidth`);
    const wrong = await app.run(check);
    const g = await app.send("Page.captureScreenshot", { format: "png" });
    writeFileSync(join(out, file), Buffer.from(g.data, "base64"));
    taken.push(file);
    if (PRINT && (!PRINT_ONLY.length || PRINT_ONLY.some((p) => file.startsWith(p)))) {
      if (PRINT_JPEG) {
        const j = await app.send("Page.captureScreenshot", { format: PRINT_FORMAT, quality: PRINT_JPEG });
        const named = file.replace(/\.png$/, PRINT_FORMAT === "webp" ? ".webp" : ".jpg");
        printed.push(`===SHOT_BEGIN:${named}===\n${j.data}\n===SHOT_END:${named}===`);
      } else printed.push(`===SHOT_BEGIN:${file}===\n${g.data}\n===SHOT_END:${file}===`);
    }
    const bad = [...(late ? [late] : []), ...must.filter((m) => !words.includes(m)).map((m) => `missing "${m}"`), ...never.filter((n) => words.includes(n)).map((n) => `says "${n}"`), ...(sideways > 0 ? [`sideways ${sideways}px`] : []), ...wrong];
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
const openSheet = async (app, integration, more = {}) => {
  // The sheet is drawn by the Integrations area's host: open the integration's page first, then its sheet.
  await app.run(`(__pill.go({ project: null, screen: ${J({ kind: "settings-page", area: "integrations", path: [integration] })} }), true)`);
  await app.until(`!!document.querySelector('.us-page #us-t')?.textContent`, 20_000).catch(() => {});
  await wait(300);
  await app.run(`__pill.integrations.openSetup(${J({ integration, ...more })})`);
  await app.until(SHEET, 10_000).catch(() => {});
  await wait(400);
};
const setStub = (app, poll, fail = {}) => app.run(`(() => { globalThis.__rmPoll = ${J(poll)}; globalThis.__rmFail = ${J(fail)}; return true; })()`);
/** The sheet's foot, in sight: where its primary is. */
const toFoot = (app) => app.run(`(() => { document.querySelector('.u-sheet .u-sheet-f')?.scrollIntoView({ block: 'end' }); return true; })()`);

/** What a sheet asking for the address must be: "Finish" its one primary, the page again plain under the field. */
const PASTE_HINT = "Copy it from the address bar after you approve.";
/** The same, where the hub asks for the address: nothing may answer there. */
const PASTE_HUB_HINT = "After you approve, the page may not load. Copy its address from the address bar.";
const PASTE_MISSED = "Paste the whole address from the address bar.";
const PASTE_REFUSED = "that address carries no sign-in code: paste the whole address from the address bar";
/** The same as the sheet says it: a sentence, closed with a full stop as the page's own errors are. */
const PASTE_REFUSED_SAID = "That address carries no sign-in code: paste the whole address from the address bar.";
const PINNED = /^Starts with 127\.0\.0\.1:51180$/;
/** Longer than any vendor's in the catalog: past the widest sheet's line beside its wait. */
const LONG_SITE = "sign-in.northfield-production-databases.eu-central-1.auth.example.com";
const PASTE_MUST = ["Waiting for sign-in", "Address you were sent to", "Open the page again", "Stop waiting", "Finish"];
/** `says`: the one line under the field. `site`: what the empty field says its address starts with. `caret`: in the field. */
const pasteCheck = ({ says, site, caret }) => `(() => {
  const words = (el) => (el?.textContent || '').trim();
  const foot = [...document.querySelectorAll('.u-sheet .u-sheet-f .u-btn')];
  const pri = foot.filter((b) => b.matches('.pri')).map(words);
  const plain = foot.filter((b) => !b.matches('.pri')).map(words);
  const under = [...document.querySelectorAll('.u-sheet .um-int-group[data-k="paste"] .u-btn')];
  const out = [];
  if (pri.join() !== 'Finish') out.push('primary "' + pri.join() + '"');
  if (plain.join() !== 'Stop waiting') out.push('beside it "' + plain.join() + '"');
  if (under.map(words).join() !== 'Open the page again') out.push('under the field "' + under.map(words).join() + '"');
  if (under.some((b) => b.matches('.pri'))) out.push('the page again drawn as a primary');
  const lines = [...document.querySelectorAll('.u-sheet .um-int-group[data-k="paste"] .u-field-h')].map(words).filter(Boolean);
  if (lines.join('|') !== ${J(says)}) out.push('under the field it says "' + lines.join('|') + '"');
  const input = document.querySelector('.u-sheet input[type=url]');
  const hold = input?.placeholder ?? '';
  if (!${site}.test(hold)) out.push('the empty field says "' + hold + '"');
  // What the empty field says must fit; an address typed in it scrolls, as any does.
  if (input && !input.value && input.scrollWidth > input.clientWidth) out.push('the field is cut off');
  if ((document.activeElement === input) !== ${caret}) out.push('the caret is on ' + (words(document.activeElement).slice(0, 40) || document.activeElement?.tagName));
  return out;
})()`;
/** Whether the page is the mouse or the finger this view stands for. */
const pointerIs = (app, finger) => app.run(`matchMedia('(any-hover: hover)').matches === ${!finger} && matchMedia('(pointer: coarse)').matches === ${finger}`);

const typeAddress = async (app, url) => {
  await app.run(`(() => { const i = document.querySelector('.u-sheet input[type=url]'); i.focus(); i.select(); return true; })()`);
  await app.send("Input.insertText", { text: url });
  await wait(100);
};
const pressEnter = async (app) => {
  for (const type of ["keyDown", "keyUp"]) await app.send("Input.dispatchKeyEvent", { type, key: "Enter", code: "Enter", windowsVirtualKeyCode: 13 });
};

/**
 * K21, on the sheet as it stands: an address on its way turns the "Finish" already drawn busy and keeps the focus on
 * it. Refused, "Finish" is free again with the focus still on it; one refused from the field gives the caret back to
 * the field. Taken, "Finish" stays busy while the sign-in has not ended.
 */
async function busyKeepsFocus(app, tag) {
  const back = "http://127.0.0.1:51180/?code=c&state=s";
  const foot = () => app.run(`(() => { const b = document.querySelector('.u-sheet .u-sheet-f .u-btn.pri'); return { same: b === globalThis.__rmFoot, focus: document.activeElement === b, busy: b.getAttribute('aria-busy'), held: b.getAttribute('aria-disabled'), native: b.disabled }; })()`);
  const press = () => app.run(`(() => { const b = (globalThis.__rmFoot = document.querySelector('.u-sheet .u-sheet-f .u-btn.pri')); b.focus(); b.click(); return true; })()`);
  const busy = (f) => f.same && f.focus && f.busy === "true" && f.held === "true" && !f.native;
  const free = (f) => f.same && f.focus && f.busy === null && f.held === null;
  await app.run(`(() => { globalThis.__rmFinishMs = 1200; return true; })()`);
  await setStub(app, "pending", { "integration.remote_mcp_oauth_finish": PASTE_REFUSED });
  await typeAddress(app, back);
  await press();
  await wait(300);
  const during = await foot();
  await wait(1300);
  const refused = await foot();
  await typeAddress(app, back);
  await pressEnter(app);
  await wait(1700);
  const entered = await app.run(`({ caret: document.activeElement === document.querySelector('.u-sheet input[type=url]'), error: !!document.querySelector('.u-sheet .u-field[data-state="error"]') })`);
  await setStub(app, "pending");
  await press();
  await wait(1700);
  const taken = await foot();
  await app.run(`(() => { globalThis.__rmFinishMs = 40; return true; })()`);
  const ok = busy(during) && free(refused) && entered.caret && entered.error && busy(taken);
  const line = `busy-${tag}: ${ok ? "ok" : "FAIL"} ${J({ during, refused, entered, taken })}`;
  notes.push(line);
  if (!ok) missed.push(line);
}

/** A hosted profile at Standard, for its page: seeded on the hub as a member makes it. */
function seed(app) {
  const hub = app.hub;
  const c = cmd(hub, "integration.connect", { integration_id: "notion" });
  const p = cmd(hub, "integration.profile_add", { integration_id: "notion", name: "Work", slug: "work", account_label: "sam@northfield.example", capability_tier: "standard" });
  notes.push(`seed: connect notion ${c?.ok === false ? J(c).slice(0, 200) : "ok"}; profile ${idOf(p) || J(p).slice(0, 200)}`);
  // Beside it in the Connected list: a server in another region than the default's, and one the member runs.
  for (const [id, fields] of [["vanta", { region: "eu" }], ["splunk", { endpoint: "https://acme.splunkcloud.com:8089/services/mcp" }]]) {
    const k = cmd(hub, "integration.connect", { integration_id: id });
    const q = cmd(hub, "integration.profile_add", { integration_id: id, name: "Northfield", slug: "northfield", fields });
    notes.push(`seed: connect ${id} ${k?.ok === false ? J(k).slice(0, 200) : "ok"}; profile ${idOf(q) || J(q).slice(0, 200)}`);
  }
  // One whose two profiles are in two regions, on two servers.
  const two = cmd(hub, "integration.connect", { integration_id: "intercom" });
  const made = [["US team", "us"], ["EU team", "eu"]].map(([name, region]) => cmd(hub, "integration.profile_add", { integration_id: "intercom", name, slug: region, fields: { region } }));
  notes.push(`seed: connect intercom ${two?.ok === false ? J(two).slice(0, 200) : "ok"}; profiles ${made.map((q) => idOf(q) || J(q).slice(0, 200)).join(", ")}`);
  // What Uber's window opens in, there already: its sheet then opens at "Open sign-in window".
  const web = cmd(hub, "integration.connect", { integration_id: "agent-browser" });
  notes.push(`seed: connect agent-browser ${web?.ok === false ? J(web).slice(0, 200) : "ok"}`);
  // Signed in, so lowering its level is what signs it out.
  notes.push(`seed: signed in ${J(signInSeeded(HUB, hub))}`);
  return idOf(p);
}

/** A sign-in the vendor sent back, then ended by the hub (`remote_mcp_oauth.rs` `trade`), in the hub's own words. */
const NOT_APPROVED = "The sign-in was not approved.";
const FINISHES = [
  ["f-too-long", "linear did not take the new sign-in: https://mcp.linear.app/mcp answered with more than 8388608 bytes", "Signed in, but Linear sent more than Pill can read."],
  ["f-check", "linear did not take the new sign-in: it refused the token", "Signed in, but Linear's check did not pass. Try again."],
  ["f-down", "linear did not take the new sign-in: https://mcp.linear.app/mcp answered 503", "Linear's server is not answering right now. Try again later."],
  ["f-turned-down", "the authorization server refused the sign-in: access_denied", NOT_APPROVED],
  ["f-read-only", "the server granted more than reading, or did not say what it granted: a Read-only sign-in is not kept", "Linear did not confirm Read-only access, so Pill did not keep the sign-in. Remove Pill's access in Linear, then try again. If asked, choose read-only."],
];
/** The level chosen on the sheet, as its segmented choice draws it. */
const READ_ONLY_ON = `(() => { const on = [...document.querySelectorAll('.u-sheet .u-seg > button[aria-checked="true"]')].map((b) => b.textContent.trim()); return on.join() === 'Read-only' ? [] : ['the level chosen is "' + on.join() + '"']; })()`;
/**
 * What Zoom's own list under the level names to add to the member's app at Read-only (its manifest's, for its Public
 * client ID): those scopes and no more. The list alone is read, so its setup steps may name any scope.
 */
const ZOOM_READS = ["meeting:read:search", "meeting:read:assets", "cloud_recording:read:list_user_recordings", "cloud_recording:read:content"];
const ZOOM_LIST = `(() => { const said = [...document.querySelectorAll('.u-sheet .um-int-scopes li')].filter((l) => !l.closest('[aria-hidden="true"]')).map((l) => l.textContent.trim()).join(', '); return said === ${J(ZOOM_READS.join(", "))} ? [] : ['the scopes to add are "' + said + '"']; })()`;
/** Those pictured with their Details open too, and what the hub said that they show. */
const DETAILED = { "f-too-long": "answered with more than 8388608 bytes", "f-read-only": "a Read-only sign-in is not kept" };
/** Opens the failure's Details; false where it has none. */
const openDetails = (app) => app.run(`(() => { const d = document.querySelector('.u-sheet .um-int-fault details'); d?.querySelector('summary').click(); return !!d; })()`);
/** The failure's line on one row, at every width: no last word left alone under it. */
const ONE_ROW = `(() => { const r = document.createRange(); r.selectNodeContents(document.querySelector('.u-sheet .um-int-fault-b > span')); const rows = new Set([...r.getClientRects()].map((b) => Math.round(b.top))).size; return rows === 1 ? [] : ['the line takes ' + rows + ' rows']; })()`;
async function finishes(app, tag) {
  await setStub(app, "pending");
  await openSheet(app, "linear");
  let press = /^Continue to /;
  for (const [name, reason, says] of FINISHES) {
    await setStub(app, { reason });
    // The hub refuses this one at Read-only alone.
    const readOnly = name === "f-read-only";
    if (readOnly && !(await click(app, ".u-sheet", /^Read-only$/))) missed.push(`${name}-${tag}: Read-only not selected`);
    // What Read-only lets it do, as Linear's manifest says it, and never what Standard adds.
    const level = readOnly ? ["Read issues, comments and documents", "Read projects, cycles and teams"] : [];
    const writes = readOnly ? ["Create, change, complete and delete issues"] : [];
    if (!(await click(app, ".u-sheet", press))) missed.push(`${name}-${tag}: no ${press}`);
    press = /^Try again$/;
    await toFoot(app);
    const never = ["https://", "answered", ...(says === NOT_APPROVED ? ["Details"] : [NOT_APPROVED]), ...writes];
    await shot(app, name, tag, { ready: `${text(".u-sheet")}.includes(${J(says)})`, must: [says, "Try again", ...level], never, ...(name === "f-too-long" ? { check: ONE_ROW } : readOnly ? { check: READ_ONLY_ON } : {}) });
    if (!DETAILED[name]) continue;
    if (!(await openDetails(app))) missed.push(`${name}-details-${tag}: no Details`);
    await toFoot(app);
    await shot(app, `${name}-details`, tag, { must: [says, DETAILED[name], ...level], never: writes, ...(readOnly ? { check: READ_ONLY_ON } : {}) });
  }
  await closeSheets(app);

  // The same refusal where the app is the member's own (Zoom's): its level says which scopes to add to that app, by name.
  const name = "f-read-only-own-app";
  const says = "Zoom did not confirm Read-only access, so Pill did not keep the sign-in. Use an app that has never had write access, then try again.";
  await setStub(app, { reason: FINISHES.find(([n]) => n === "f-read-only")[1] });
  await openSheet(app, "zoom");
  if (!(await fillField(app, "Public client ID", "shots_public_client"))) missed.push(`${name}-${tag}: no field Public client ID`);
  if (!(await click(app, ".u-sheet", /^Read-only$/))) missed.push(`${name}-${tag}: Read-only not selected`);
  if (!(await click(app, ".u-sheet .u-sheet-f", /^Continue to /))) missed.push(`${name}-${tag}: no Continue`);
  await app.until(`${text(".u-sheet")}.includes(${J(says)})`, 15_000).catch(() => {});
  await toFoot(app);
  const zoom = { must: [says, "Try again"], never: ["Schedule and change meetings", "Remove Pill's access", NOT_APPROVED], check: `[...${READ_ONLY_ON}, ...${ZOOM_LIST}]` };
  await shot(app, name, tag, zoom);
  if (!(await openDetails(app))) missed.push(`${name}-details-${tag}: no Details`);
  await toFoot(app);
  await shot(app, `${name}-details`, tag, { ...zoom, must: [...zoom.must, DETAILED["f-read-only"]] });
  await closeSheets(app);
}

/** Types into the sheet's field labelled `label` as a person does; a sealed one takes a paste, never typed keys. */
const fillField = async (app, label, value) => {
  const found = await app.run(`(() => {
    const box = [...document.querySelectorAll('.u-sheet .um-int-inputs *')].filter((e) => (e.textContent || '').trim().startsWith(${J(label)}) && e.querySelector('input, textarea') && e.getClientRects().length).at(-1);
    const i = box?.querySelector('input.u-input, textarea.um-secret-in');
    if (!i) return '';
    i.scrollIntoView({ block: 'center' });
    i.focus();
    if (!i.matches('.um-secret-in')) return 'plain';
    const dt = new DataTransfer();
    dt.setData('text/plain', ${J(value)});
    i.dispatchEvent(new ClipboardEvent('paste', { clipboardData: dt, bubbles: true, cancelable: true }));
    return 'sealed';
  })()`);
  if (found === "plain") await app.send("Input.insertText", { text: value });
  await wait(150);
  return !!found;
};

/** The rule over "Runs on", as drawn: none (`0px`) where nothing is above it but the header, whose own rule is right there. */
const ruleOver = (want) => `(() => {
  const on = document.querySelector('.u-sheet .um-int-setup-on');
  if (!on) return ['no "Runs on"'];
  const is = getComputedStyle(on).borderTopWidth;
  return is === ${J(want)} ? [] : ['the rule over "Runs on" is ' + is + ', not ${want}'];
})()`;

/**
 * How a live sign-in ends from here on: its reason and state, as the machine says them. With none, the stub's own again.
 */
const stepEnds = (app, error = "", state = "") => app.run(`(() => { globalThis.__rmStepErr = ${J(error)}; globalThis.__rmStepState = ${J(state)}; return true; })()`);

/**
 * A program's sign-ins: one the hub runs, whose server named no access; one the program runs itself, ended or killed; and
 * one in a window on the machine, ended, killed or run out, or on a phone, where no window opens.
 */
async function programs(app, tag) {
  const unclear = "Zendesk did not say what access it gave, so Pill did not keep the sign-in. Try again.";
  const unfinished = "Google Cloud's sign-in could not finish. Try again.";
  for (const [name, id, fields, press, says, never, detail, ends = ""] of [
    ["g-unclear", "zendesk", [["Subdomain", "acme"], ["Client identifier", "pill"]], /^Continue to /, unclear, ["the sign-in server", NOT_APPROVED], "did not say what it granted"],
    ["h-oauth-failed", "gcp", [], /^Continue in browser$/, unfinished, ["closed the page", "exit code", NOT_APPROVED]],
    ["h-oauth-signal", "gcp", [], /^Continue in browser$/, unfinished, ["ended by a signal", "window was closed", "closed the page", NOT_APPROVED], "", "gcloud was ended by a signal"],
  ]) {
    await stepEnds(app, ends);
    await setStub(app, { reason: "the sign-in server did not say what it granted: that sign-in is not kept. Sign in again" });
    await openSheet(app, id);
    for (const [label, value] of fields) if (!(await fillField(app, label, value))) missed.push(`${name}-${tag}: no field ${label}`);
    if (!(await click(app, ".u-sheet .u-sheet-f", press))) missed.push(`${name}-${tag}: no ${press}`);
    await app.until(`${text(".u-sheet")}.includes(${J(says)})`, 15_000).catch(() => {});
    await toFoot(app);
    await shot(app, name, tag, { ready: `${text(".u-sheet")}.includes(${J(says)})`, must: [says], never });
    if (detail) {
      if (!(await openDetails(app))) missed.push(`${name}-details-${tag}: no Details`);
      await toFoot(app);
      await shot(app, `${name}-details`, tag, { must: [says, detail] });
    }
    await closeSheets(app);
    await stepEnds(app);
  }
  await setStub(app, "pending");

  // Uber's, in a window on the machine; a phone is never that machine (Ruling 5), so it says where to sign in instead.
  const opens = "Open sign-in window";
  /** The page has heard from the hub: `is` holds on an integration's page, or the picture after it says nothing. */
  const heard = async (name, integration, is) => {
    await app.run(`(__pill.go({ project: null, screen: ${J({ kind: "settings-page", area: "integrations", path: [integration] })} }), true)`);
    await app.until(is, 20_000).catch(() => missed.push(`${name}-${tag}: ${integration}'s page never showed it`));
  };
  const took = (name, what, o) => (o?.ok === false || o?.result?.ok === false) && missed.push(`${name}-${tag}: ${what} refused: ${J(o).slice(0, 300)}`);
  /** A profile that worked, its sign-in since ended, on the studio's machine. */
  const endedProfile = async (name, integration) => {
    const studio = rowsOf(app.hub, "node").find((n) => !n.revoked && /studio/i.test(String(n.name)));
    took(name, integration, cmd(app.hub, "integration.connect", { integration_id: integration, ...(studio ? { default_node: studio.id } : {}) }));
    const made = cmd(app.hub, "integration.profile_add", { integration_id: integration, name: "Personal", slug: "personal" });
    took(name, "its profile", made);
    const profile = idOf(made);
    took(name, "its check passed", asHub(app.hub, "hub.integration_profile_checked", { profile, auth_state: "ok" }));
    took(name, "its sign-in ended", asHub(app.hub, "hub.integration_profile_checked", { profile, auth_state: "expired", reason: "not signed in" }));
    await heard(name, integration, `${text(".us-page")}.includes('Sign in again')`);
    return profile;
  };
  if (tag.startsWith("phone")) {
    const where = "to sign in to Uber.";
    const phoneSheet = async (name, { more = {}, rule, never = [] }) => {
      await openSheet(app, "uber", more);
      await toFoot(app);
      await shot(app, name, tag, {
        ready: `${text(".u-sheet")}.includes(${J(where)})`,
        must: ["Open Pill on ", where, "Close"],
        never: [opens, "to finish signing in", "A browser window opens", "What it needs first", "Can do", "Cancel", "window was closed", NOT_APPROVED, ...never],
        check: ruleOver(rule),
      });
      await closeSheets(app);
    };
    await phoneSheet("i-browser-phone", { rule: "1px" });

    // Before Web Browser is added, as a first-time member has it.
    const web = rowsOf(app.hub, "integration_connection").find((c) => c.integration_id === "agent-browser");
    took("i-browser-phone-no-tool", "Web Browser's removal", web ? cmd(app.hub, "integration.disconnect", { connection: web.id }) : { ok: false, error: "it was not connected" });
    await heard("i-browser-phone-no-tool", "agent-browser", `[...document.querySelectorAll('.us-page button')].some((b) => /^(?:Connect|Add Web Browser)$/.test(b.textContent.trim()) && b.getClientRects().length)`);
    await phoneSheet("i-browser-phone-no-tool", { rule: "1px" });
    took("i-browser-phone-no-tool", "Web Browser, added back", cmd(app.hub, "integration.connect", { integration_id: "agent-browser" }));

    // Signed in again, so the sheet draws no setup card.
    const profile = await endedProfile("i-browser-phone-again", "uber");
    await phoneSheet("i-browser-phone-again", { more: { again: profile }, rule: "0px", never: ["Sign in to Uber in Pill's browser"] });
  } else {
    const ended = "Uber's sign-in could not finish. Try again.";
    for (const [name, error, state, says, never] of [
      ["i-browser-failed", "uber ended with exit code 1", "failed", ended, ["exit code"]],
      ["i-browser-signal", "uber was ended by a signal", "failed", ended, ["ended by a signal"]],
      ["i-browser-expired", "uber timed out after 900s", "expired", "This sign-in ran out.", ["ended the session", "timed out"]],
    ]) {
      await openSheet(app, "uber");
      await stepEnds(app, error, state);
      if (!(await click(app, ".u-sheet .u-sheet-f", /^Open sign-in window$/))) missed.push(`${name}-${tag}: no ${opens}`);
      await app.until(`${text(".u-sheet")}.includes(${J(says)})`, 15_000).catch(() => {});
      await toFoot(app);
      await shot(app, name, tag, { ready: `${text(".u-sheet")}.includes(${J(says)})`, must: [says, opens], never: [...never, "window was closed", NOT_APPROVED] });
      await closeSheets(app);
      await stepEnds(app);
    }
    // GitHub's own code, signed in again: a kind that asks nothing first, so "Runs on" leads here too.
    const again = await endedProfile("j-github-again", "github");
    await openSheet(app, "github", { again });
    await toFoot(app);
    await shot(app, "j-github-again", tag, { ready: `${text(".u-sheet")}.includes('Runs on')`, must: ["Sign in to GitHub again", "Runs on"], never: ["Can do"], check: ruleOver("0px") });
    await closeSheets(app);
  }
}

async function walk(app, tag, mode) {
  await open(app, mode);
  if (WALKS.includes("sheets")) await sheets(app, tag);
  // f: approved in Linear, then not finished by the hub; and the member's own no there.
  if (WALKS.includes("finishes")) await finishes(app, tag);
  // g, h, i: a program's sign-ins.
  if (WALKS.includes("programs")) await programs(app, tag);
  if (WALKS.includes("lower")) await lower(app, tag);
}

async function sheets(app, tag) {
  // The field takes the caret as it comes, but on a phone.
  const caret = !tag.startsWith("phone");
  // a: nothing to type: Better Stack's server and its client are the hub's to find.
  await openSheet(app, "better-stack");
  await shot(app, "a-dcr-idle", tag, { ready: `${text(".u-sheet")}.includes('Continue to')`, must: ["Continue to Better Stack", "so Pill cannot inspect its code"], never: ["Runs on"] });

  // b: the member's own client: PagerDuty's service region, client ID and secret, each with its link.
  await closeSheets(app);
  await openSheet(app, "pagerduty");
  await shot(app, "b-byo-idle", tag, { ready: `!!document.querySelector('.u-sheet input')`, must: ["Continue to PagerDuty", "mcp.pagerduty.com"], never: ["{region"] });

  // A server run by another company than the integration is named for.
  await closeSheets(app);
  await openSheet(app, "frame-io");
  await shot(app, "b-operator-idle", tag, { ready: `${text(".u-sheet")}.includes('Continue to')`, must: ["Continue to Frame.io", "This server runs outside Pill at "], never: ["runs this server"] });

  // Its page, and the pages of hosted servers connected: where each runs, never who runs it.
  await closeSheets(app);
  const operator = ["Run by", "'s servers", "\u2019s servers", "its own servers", "undefined", "{region"];
  const settings = (...path) => app.run(`(__pill.go({ project: null, screen: ${J({ kind: "settings-page", area: "integrations", path })} }), true)`);
  const section = async (id) => {
    await app.until(`!!document.getElementById(${J(id)})`, 15_000).catch(() => {});
    await app.run(`(() => { document.getElementById(${J(id)})?.scrollIntoView({ block: 'center' }); return true; })()`);
  };
  await settings("frame-io");
  await section("int-runs");
  await shot(app, "b-operator-page", tag, { scope: ".us-page", ready: `${text(".us-page")}.includes('mcp.frame.io')`, must: ["Server", "mcp.frame.io", "Source", "Pill cannot inspect it"], never: operator });
  // Google Workspace's nine servers: no one address, never an empty row.
  await settings("google-workspace");
  await section("int-runs");
  await shot(app, "b-servers-page", tag, { scope: ".us-page", ready: `${text(".us-page")}.includes('Google Workspace') && ${text(".us-page")}.includes('Pill cannot inspect it')`, must: ["Server", "Hosted", "Source", "Pill cannot inspect it"], never: ["Run by", "Hosted server", "gmailmcp", "undefined"] });
  await settings();
  // A tablet's column beside the settings is too narrow for Runs on (integrations.css): the list leaves it out there.
  const wide = tag.startsWith("desktop");
  const where = wide ? ["mcp.notion.com", "mcp.eu.vanta.com", "2 servers", "Your server"] : ["Vanta", "Northfield", "Intercom", "EU team and US team"];
  await shot(app, "b-hosted-list", tag, { scope: ".us-page", ready: `${text(".us-page")}.includes(${J(where[0])})`, must: where, never: [...operator, ...(wide ? [] : ["mcp.notion.com", "mcp.eu.vanta.com", "your server"])], check: CHEVRONS });
  // Connected, each page names the server the list does, in the code face, and where the sign-in is kept: rows alone.
  const prose = ["runs outside Pill", "Agents everywhere", "Runs on", "RUNS ON"];
  for (const [name, id, server, ...no] of [["b-hosted-page", "notion", "mcp.notion.com"], ["b-region-page", "vanta", "mcp.eu.vanta.com", "mcp.vanta.com"], ["b-regions-page", "intercom", "2 servers", "mcp.intercom.com", "mcp.eu.intercom.com"]]) {
    await settings(id);
    await section("int-runs");
    await shot(app, name, tag, { scope: ".us-page", ready: `${text(".us-page")}.includes('Sign-in kept on')`, must: ["Server", server, "Sign-in kept on", "This hub", "Source", "Pill cannot inspect it"], never: [...operator, ...prose, ...no], check: serverFace(server) });
  }

  // c: the wait, the vendor's page open; pasting the address one press away.
  await closeSheets(app);
  await setStub(app, "pending");
  await openSheet(app, "better-stack");
  if (!(await click(app, ".u-sheet", /^Continue to /))) missed.push(`c-${tag}: no Continue`);
  await app.until(`${text(".u-sheet")}.includes('Waiting for sign-in')`, 15_000).catch(() => {});
  // The paste switch comes with the hub's answer to the start, a moment after the wait shows.
  await app.until(`${text(".u-sheet")}.includes('Paste address instead')`, 15_000).catch(() => {});
  await shot(app, "c-waiting", tag, { must: ["Waiting for sign-in", "auth.example.com", "Paste address instead"], check: siteCheck() });
  const edge = await app.run(PASTE_EDGE);
  notes.push(`c-waiting-${tag}: paste link ${J(edge)}`);
  if (!edge || Math.abs(edge.words - edge.sheet) > 1 || (!tag.startsWith("desktop") && edge.tall < 44)) missed.push(`c-waiting-${tag}: "Paste address instead" off the text edge, or under a finger's 44px: ${J(edge)}`);
  await click(app, ".u-sheet", /^Paste address instead$/);
  await shot(app, "c-waiting-paste", tag, { ready: `!!document.querySelector('.u-sheet input[type=url]')`, must: PASTE_MUST, check: pasteCheck({ says: PASTE_HINT, site: /^Starts with 127\.0\.0\.1:\d+$/, caret }) });
  await click(app, ".u-sheet", /^Stop waiting$/);
  await wait(300);
  // A site too long for the line.
  await app.run(`(() => { globalThis.__rmSite = ${J(LONG_SITE)}; return true; })()`);
  if (!(await click(app, ".u-sheet", /^Continue to /))) missed.push(`c-waiting-long-${tag}: no Continue`);
  await shot(app, "c-waiting-long", tag, { ready: `${text(".u-sheet")}.includes('Paste address instead')`, must: ["Waiting for sign-in", LONG_SITE, "Paste address instead"], check: siteCheck(true) });
  await click(app, ".u-sheet", /^Stop waiting$/);
  await wait(300);
  await app.run(`(() => { globalThis.__rmSite = ""; return true; })()`);
  // The hub asks for the address itself; then "Finish" pressed with nothing pasted.
  await app.run(`(() => { globalThis.__rmPaste = true; return true; })()`);
  if (!(await click(app, ".u-sheet", /^Continue to /))) missed.push(`c-paste-hub-${tag}: no Continue`);
  await shot(app, "c-paste-hub", tag, { ready: `!!document.querySelector('.u-sheet input[type=url]')`, must: PASTE_MUST, check: pasteCheck({ says: PASTE_HUB_HINT, site: PINNED, caret }) });
  if (!(await click(app, ".u-sheet .u-sheet-f", /^Finish$/))) missed.push(`c-paste-empty-${tag}: no Finish`);
  await shot(app, "c-paste-empty", tag, { ready: `${text(".u-sheet")}.includes(${J(PASTE_MISSED)})`, must: PASTE_MUST, check: pasteCheck({ says: PASTE_MISSED, site: PINNED, caret: true }) });
  await setStub(app, "pending", { "integration.remote_mcp_oauth_finish": PASTE_REFUSED });
  await typeAddress(app, "http://127.0.0.1:51180/");
  await pressEnter(app);
  await shot(app, "c-paste-refused", tag, { ready: `${text(".u-sheet")}.includes('no sign-in code')`, must: PASTE_MUST, check: pasteCheck({ says: PASTE_REFUSED_SAID, site: PINNED, caret: true }) });
  await busyKeepsFocus(app, tag);
  // Taken, then its code refused by the vendor's server: the sign-in is over, and the poll sent after says the same.
  await click(app, ".u-sheet", /^Stop waiting$/);
  await wait(300);
  await setStub(app, "pending");
  if (!(await click(app, ".u-sheet", /^Continue to /))) missed.push(`c-paste-ended-${tag}: no Continue`);
  await app.until(`!!document.querySelector('.u-sheet input[type=url]')`, 15_000).catch(() => {});
  await typeAddress(app, "http://127.0.0.1:51180/?code=c&state=s");
  await setStub(app, { reason: "https://auth.example.com/token refused the code: invalid_grant: the code has expired" });
  await pressEnter(app);
  const ended = "Better Stack's sign-in could not finish. Try again.";
  await shot(app, "c-paste-ended", tag, { ready: `${text(".u-sheet")}.includes(${J("sign-in could not finish")})`, must: [ended, "Details", "Try again"], never: ["Waiting for sign-in", "auth.example.com", "invalid_grant", "refused the code"] });
  await app.run(`(() => { globalThis.__rmPaste = false; return true; })()`);
  await setStub(app, "pending");
  await closeSheets(app);
  await openSheet(app, "better-stack");

  // d: ran out; then refused at the start.
  await setStub(app, "expired");
  await click(app, ".u-sheet", /^Continue to /);
  await toFoot(app);
  await shot(app, "d-expired", tag, { ready: `${text(".u-sheet")}.includes('The sign-in ran out.')`, must: ["The sign-in ran out.", "Try again"] });
  // "Try again" starts the sign-in again at once (Step 4 V2): its start is refused this time.
  // The longest of the start's plain reasons (remoteWords.ts): the vendor's server not reached, here by its name.
  const unreached = "Your hub could not reach Better Stack's server. Check the hub's internet connection and the server address, then try again.";
  await setStub(app, "pending", { "integration.remote_mcp_oauth_start": "mcp.betterstack.com does not resolve" });
  await click(app, ".u-sheet", /^Try again$/);
  await toFoot(app);
  await shot(app, "d-error", tag, { ready: `${text(".u-sheet")}.includes(${J(unreached)})`, must: [unreached, "Try again"] });
  await closeSheets(app);
}

async function lower(app, tag) {
  // e: a hosted profile's level lowered from its page: asked first, then signed out by the hub.
  await setStub(app, "pending");
  await app.run(`(__pill.go({ project: null, screen: ${J({ kind: "settings-page", area: "integrations", path: ["notion", "work"] })} }), true)`);
  await app.until(`!!document.querySelector('.us-page #us-t')?.textContent && !!document.querySelector('.us-page .um-int-segrow .u-seg')`, 20_000).catch(() => {});
  // The level's segmented choice: its "Read-only" item, the innermost element that says it, pressed as a person does.
  const pressed = await app.run(`(() => { const seg = document.querySelector('.us-page .um-int-segrow .u-seg'); if (!seg) return false; seg.scrollIntoView({ block: 'center' }); const hits = [...seg.querySelectorAll('*')].filter((e) => (e.textContent || '').trim() === 'Read-only'); const item = hits.find((e) => e.matches('button, [role=radio], [role=tab], [role=option]')) ?? hits.at(-1); if (!item) return false; for (const t of ['pointerdown', 'mousedown', 'pointerup', 'mouseup']) item.dispatchEvent(new PointerEvent(t, { bubbles: true, cancelable: true, isPrimary: true, button: 0 })); item.click(); return true; })()`);
  notes.push(`e-${tag}: Read-only pressed ${pressed}`);
  await shot(app, "e-lower-confirm", tag, { ready: `!!document.querySelector('.u-confirm')`, scope: ".u-confirm", must: ["Lower Work to Read-only?", "Lower"] });
  await app.run(`(() => { globalThis.__rmSignedOut = "Level lowered, sign in again"; return true; })()`);
  await click(app, ".u-confirm", /^Lower$/);
  await app.until(`!document.querySelector('.u-confirm')`, 10_000).catch(() => {});
  await app.run(`(() => { document.getElementById('int-sign-in')?.scrollIntoView({ block: 'start' }); return true; })()`);
  await shot(app, "e-signed-out", tag, { ready: `${text(".us-page")}.includes('Sign in again')`, scope: ".us-page", must: ["Signed out", "Sign in again", "Level lowered, sign in again"] });
}

const VIEWS = [
  ["desktop", 1440, 900, false],
  ["tablet", 834, 1194, true],
  ["phone", 390, 844, true],
].filter(([view]) => !process.env.SHOTS_VIEWS || process.env.SHOTS_VIEWS.split(",").includes(view));
const MODES = ["ink", "paper"].filter((m) => !process.env.SHOTS_MODES || process.env.SHOTS_MODES.split(",").includes(m));

// A hub that catches no return: the wait that one draws is oauth-capture-shots.mjs's.
process.env.PILL_DEMO_HUB_ENV = J({ PILL_HUB_FEATURES: "-oauth_loopback_capture" });
for (const [view, width, height, finger] of VIEWS) {
  const app = await openApp({ width, height, hover: !finger, plugins: true, ...(process.env.SHOTS_DIST ? { dist: process.env.SHOTS_DIST } : {}) });
  try {
    await app.send("Page.addScriptToEvaluateOnNewDocument", { source: MACHINE() });
    await app.send("Page.addScriptToEvaluateOnNewDocument", { source: STUB });
    // A finger's page as the PKCE pictures draw it: a phone's viewport, touch, nothing that hovers.
    await app.send("Emulation.setDeviceMetricsOverride", { width, height, deviceScaleFactor: 0, mobile: finger });
    if (finger) await app.send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 5 });
    if (!(await pointerIs(app, finger))) missed.push(`${view}: not the pointer it stands for`);
    for (const mode of MODES) {
      // A fresh Standard profile for each pass: the last pass lowered and signed out its own.
      seed(app);
      await walk(app, `${view}-${mode === "ink" ? "dark" : "light"}`, mode).catch((e) => missed.push(`${view}-${mode}: ${String(e.message ?? e).slice(0, 300)}`));
      // Put back at Standard for the next pass (the hub signed it out as it was lowered).
      const rows = JSON.parse(execFileSync(HUB, ["get", "rows", J({ kind: "integration_profile" }), "--data", app.hub]).toString()).result.map((r) => r.row);
      const seeded = ["notion", "vanta", "splunk", "intercom", "agent-browser", "uber", "github"];
      for (const p of rows.filter((p) => seeded.includes(p.integration_id))) cmd(app.hub, "integration.profile_remove", { profile: p.id });
      const conns = JSON.parse(execFileSync(HUB, ["get", "rows", J({ kind: "integration_connection" }), "--data", app.hub]).toString()).result.map((r) => r.row);
      for (const c of conns.filter((c) => seeded.includes(c.integration_id))) cmd(app.hub, "integration.disconnect", { connection: c.id });
    }
  } catch (e) {
    missed.push(`${view}: ${String(e.message ?? e).slice(0, 300)}`);
  } finally {
    await app.close();
  }
}

// The pictures last, so a job's newest output holds them whole; then the notes once more.
for (const p of printed) console.log(p);
writeFileSync(join(out, "notes.txt"), `${notes.join("\n")}\n${missed.length ? `\nnot as asked:\n  ${missed.join("\n  ")}\n` : "\nevery picture as asked\n"}`);
console.log(notes.join("\n"));
console.log(`shots: ${taken.length} taken in ${out}`);
console.log(missed.length ? `shots: not as asked:\n  ${missed.join("\n  ")}` : "shots: every picture as asked");
