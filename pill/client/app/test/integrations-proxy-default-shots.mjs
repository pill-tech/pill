// Pictures of "Other machines and sandboxes" on by default (#26009) on a built-in integration's page and on a
// connection from before integrations: GitHub (a tool) on by default, turned off by its owner, and the confirm to turn
// it on again; Docker (a machine's own tool) on, and on while its machine cannot hold a call from elsewhere
// (on-shut-cannot: the caption says why, the switch can still be turned off); Dia (a machine's own MCP server) on, and
// its confirm ("on this machine through Pill", never "held in its sandbox"); Notion (a vendor's server, no switch); and
// a custom connection made before Wave B, its Remote access row; an access request from a thread on another machine
// for an integration whose owner turned other machines off, in its thread and in Inbox (Resend: "Other machines: Off,
// <machine> only" and the switch that turns them on with the grant; GitLab: with "Remote cap: Read-only"); and the setup
// sheet opened from a thread on another machine, its switch on by default. GitLab's request is also pictured with other
// machines on by default (access-default-on-cap: its Remote cap, "Read-only", and no switch). For the UI quality gate's screenshot pack: desktop
// (1440x900, a mouse), tablet (834x1194, a finger) and phone (390x844, a finger), in Ink and Paper, each
// `<surface>-<state>-<viewport>-<theme>.png` in one folder (by default test/shots-out/26009, beside
// custom-plugin-runs-shots.mjs's `plugin-…`). Not a test: it says what it could not reach and goes on.
//
//   CHROME=… node test/integrations-proxy-default-shots.mjs [folder]
//
// SHOTS_ONLY=windows takes instead a Windows machine before its administrator setup, which holds offline calls alone
// (`offline`; #62133 P2-1): Pandoc's page and hledger's setup sheet with the switch, Typst's page and Tectonic's setup
// sheet (each names hosts) with today's sentence. The demo's machine is renamed and its word given; which tool is
// offline is the hub's own.
//
// SHOTS_ONLY=triggers takes instead the confirm of tools whose triggers run outside the sandbox (Uber, Tailscale) beside
// Docker's, which is held whole (itm_01MB00TYSCGKXF821RDPYJYA4J).
//
// SHOTS_ONLY=caption takes instead what is said under the switch on a machine that cannot sandbox: Tailscale, whose
// triggers still run there for other machines while the switch is on, then turned off; and Docker, which has none. Then
// the sheet that connects each, opened from a thread elsewhere and from Settings; and Tailscale's page and sheet in
// Chinese (itm_01MB1D4SPMNHYZ41DW3ZZCGSWE), for which a Chinese font is installed (fonts-noto-cjk).
//
// Seeded as a member makes it, through the hub's own commands (as integrations-wave-b-shots.mjs seeds it): Resend and
// GitLab are kept on a second machine of the member's, and a thread on the Studio asks for each ("show me integrations
// resend", demo/run.mjs), so the requests are the hub's own; then their owner turns other machines off. The
// machine's word on its sandbox is given to the page in the hub's `integration.catalog` answer, as the pass asks
// (`sessionStorage.__pdGate`: open, cannot, offline), as custom-plugin-runs-shots.mjs gives it.

import { execFileSync } from "node:child_process";
import { mkdirSync, writeFileSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { openAppWithRoom as openApp } from "./browser.mjs";
import { signInSeeded } from "./integrations-signed-in.mjs";
import { STUB } from "./integrations-stand-in.mjs";

const here = dirname(fileURLToPath(import.meta.url));
const HUB = resolve(here, "../../../target/release/pill-hub");
const out = resolve(process.argv[2] ?? resolve(here, "shots-out/26009"));
mkdirSync(out, { recursive: true });
const J = JSON.stringify;
const wait = (ms) => new Promise((r) => setTimeout(r, ms));
const missed = [];
const taken = [];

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
const rows = (hub, kind) => JSON.parse(execFileSync(HUB, ["get", "rows", J({ kind }), "--data", hub]).toString()).result.map((r) => r.row);
const said = (o) => (o?.ok === false || o?.result?.ok === false ? `refused: ${J(o).slice(0, 300)}` : "ok");

/** The machine's word on its sandbox in the hub's `integration.catalog` answer, as `sessionStorage.__pdGate` says. */
const GATE = (nodes) => `(() => {
  const nodes = ${J(nodes)};
  const gate = () => { try { return sessionStorage.getItem("__pdGate") || "open"; } catch { return "open"; } };
  const reqs = new Set();
  const Real = globalThis.Worker;
  globalThis.Worker = class extends Real {
    constructor(...a) {
      super(...a);
      this.addEventListener("message", (ev) => {
        try {
          const d = ev.data;
          if (!d || d.op !== "reply" || !reqs.has(d.req)) return;
          reqs.delete(d.req);
          const v = d.value && typeof d.value === "object" ? d.value : null;
          if (v) for (const node of nodes) v.node_capabilities = { ...(v.node_capabilities || {}), [node]: { ...((v.node_capabilities || {})[node] || {}), sandboxes_integrations: gate() === "open", sandboxes_offline_integrations: gate() !== "cannot", ...(gate() === "offline" ? { os: "windows" } : {}), online: true } };
        } catch {}
      });
    }
    postMessage(m, ...rest) {
      try {
        if (m && m.op === "get" && m.ask && m.ask.what === "read" && m.ask.name === "integration.catalog") reqs.add(m.req);
      } catch {}
      return super.postMessage(m, ...rest);
    }
  };
})();`;

/** Seeds what the pictures show, as a member makes it. */
function seed(app) {
  const hub = app.hub;
  const own = rows(hub, "node").filter((n) => !n.revoked && !n.sandbox);
  const studio = own.find((n) => /studio/i.test(String(n.name))) ?? own[0];
  const log = (what, o) => console.log(`seed: ${what}: ${said(o)}`);
  log("legacy connection", cmd(hub, "connection.make", { name: "Deploy tool", runs_on: { on: "node", node: studio?.id }, backend: { type: "cli", program: "deployctl", health_cmd: ["deployctl", "status"] }, summary: "Ships builds to staging", declares: { reads: [], things: [], events: [], does: [], needs: [] } }));
  log("connect github", cmd(hub, "integration.connect", { integration_id: "github", default_node: studio?.id }));
  log("github Work", cmd(hub, "integration.profile_add", { integration_id: "github", name: "Work", account_label: "octo-work", capability_tier: "standard" }));
  log("connect docker", cmd(hub, "integration.connect", { integration_id: "docker", default_node: studio?.id }));
  log("docker profile", cmd(hub, "integration.profile_add", { integration_id: "docker", name: studio?.name ?? "Mac Studio", node: studio?.id, capability_tier: "standard" }));
  log("connect dia", cmd(hub, "integration.connect", { integration_id: "dia", default_node: studio?.id }));
  log("dia profile", cmd(hub, "integration.profile_add", { integration_id: "dia", name: studio?.name ?? "Mac Studio", node: studio?.id, capability_tier: "standard" }));
  log("connect notion", cmd(hub, "integration.connect", { integration_id: "notion" }));
  log("notion profile", cmd(hub, "integration.profile_add", { integration_id: "notion", name: "Northfield", account_label: "Northfield workspace", capability_tier: "read_only" }));
  // Kept on another machine of the member's than the Studio, where the asking threads run: a request from elsewhere.
  const away = own.find((n) => n.id !== studio?.id);
  if (away) {
    for (const id of ["resend", "gitlab"]) {
      log(`connect ${id} on ${away.name}`, cmd(hub, "integration.connect", { integration_id: id, default_node: away.id }));
      log(`${id} profile`, cmd(hub, "integration.profile_add", { integration_id: id, name: "Work", account_label: "octo-work", capability_tier: "standard" }));
    }
    // Signed in: an unchecked profile is used by nothing, so no thread could ask for access to it.
    console.log(`seed: resend and gitlab signed in: ${J(signInSeeded(HUB, hub, (p) => ["resend", "gitlab"].includes(p.integration_id)))}`);
  } else console.log("seed: no second machine: no request from elsewhere");
  log("signed in", signInSeeded(HUB, hub));
  const conns = rows(hub, "integration_connection");
  const k = (id) => conns.find((c) => c.integration_id === id)?.id;
  return { studio, away, conn: { github: k("github"), docker: k("docker"), dia: k("dia"), resend: k("resend"), gitlab: k("gitlab") }, legacy: rows(hub, "connection").find((c) => c.name === "Deploy tool")?.id };
}

/**
 * A thread on the Studio asks for `id` (demo/run.mjs plays the agent's call), then its owner turns other machines off:
 * `{ thread, request }`, or nothing where the hub made no request.
 */
async function requestFromElsewhere(app, w, id) {
  if (!w.away || !w.conn[id]) return {};
  const made = cmd(app.hub, "thread.create", { project: null, title: `Release notes (${id})`, harness: "claude-code" });
  const thread = made?.result?.output?.row?.id ?? made?.output?.row?.id ?? made?.result?.row?.id ?? null;
  if (!thread) return console.log(`seed: no thread for ${id}: ${said(made)}`), {};
  console.log(`seed: ask ${id}: ${said(cmd(app.hub, "thread.send", { thread, text: `show me integrations ${id}` }))}`);
  const of = () => rows(app.hub, "integration_access_request").find((r) => r.integration_id === id && r.thread === thread);
  for (let i = 0; i < 60 && !of(); i++) await wait(500);
  console.log(`seed: ${id} request: ${of()?.id ?? "none"}; off: ${said(cmd(app.hub, "integration.update", { connection: w.conn[id], proxy_allowed: false }))}`);
  return { thread, request: of()?.id };
}

const go = (app, screen) => app.run(`__pill.go({ project: null, screen: ${J(screen)} })`);
const settings = (app, area, ...path) => go(app, { kind: "settings-page", area, ...(path.length ? { path } : {}) });
const press = (app, scope, words) =>
  app.run(`(() => { const b = [...document.querySelectorAll(${J(`${scope} button`)})].find((b) => b.textContent.trim() === ${J(words)}); if (!b) return false; b.click(); return true; })()`);
const scrollTo = (app, sel) => app.run(`(() => { const e = document.querySelector(${J(sel)}); if (!e) return false; e.scrollIntoView({ block: 'start' }); scrollBy(0, -72); return true; })()`);
const closeSheets = async (app) => {
  if (!(await press(app, ".u-sheet", "Cancel"))) await app.run(`(() => { for (const b of document.querySelectorAll('.u-sheet .u-sheet-x')) b.click(); return true; })()`);
  await app.until(`!document.querySelector('.u-sheet')`, 5000).catch(() => {});
};

// A section's id is its heading's (LSection): the section is the one it labels.
const HOST = "section[aria-labelledby=int-host]";
const RUNS = "section[aria-labelledby=int-runs]";
const SWITCH = `document.querySelector('${HOST} [role=switch], ${HOST} .u-switch')`;
const switchOn = `(() => { const s = ${SWITCH}; return !!s && (s.getAttribute('aria-checked') === 'true' || s.dataset.state === 'checked' || s.hasAttribute('data-checked')); })()`;
const switchShut = `(() => { const s = ${SWITCH}; return !s || s.disabled === true || s.getAttribute('aria-disabled') === 'true' || s.hasAttribute('data-disabled'); })()`;
const caption = `(document.querySelector('${HOST} .um-int-say')?.textContent ?? '')`;
const SHEET_TEXT = `(document.querySelector('.u-sheet')?.textContent ?? '')`;

async function shot(app, name, ready, tag) {
  try {
    if (ready) await app.until(ready, 12_000);
    await wait(450);
    const file = join(out, `${name}-${tag}.png`);
    await app.shot(file);
    taken.push(file);
  } catch (e) {
    missed.push(`${name}-${tag}: ${String(e.message ?? e).slice(0, 200)}`);
  }
}

/** Loads the app afresh in `mode` with its machine's word on its sandbox as `gate` says. */
async function reload(app, mode, gate) {
  await app.run(`sessionStorage.setItem('__pdGate', ${J(gate)})`).catch(() => {});
  await app.send("Page.navigate", { url: "about:blank" });
  await wait(300);
  await app.send("Page.navigate", { url: `http://127.0.0.1:${app.port}/${mode === "paper" ? "?mode=paper" : ""}#/` });
  await wait(300);
  await app.until(`typeof __pill !== 'undefined' && !!document.querySelector('.col') && document.documentElement.dataset.mode === ${J(mode)}`, 30_000);
  await app.run(`sessionStorage.setItem('__pdGate', ${J(gate)})`);
  await wait(400);
}

/** One integration's Runs on, scrolled to. */
async function runsOn(app, id) {
  await settings(app, "integrations", id);
  await app.until(`!!document.querySelector('${HOST}')`, 12_000).catch(() => {});
  await scrollTo(app, HOST);
}

async function walk(app, tag, mode, w) {
  const set = (id, on) => w.conn[id] && cmd(app.hub, "integration.update", { connection: w.conn[id], proxy_allowed: on });
  for (const id of ["github", "docker", "dia"]) set(id, true);
  await reload(app, mode, "open");

  // GitHub, a tool: on by default; off as its owner turns it; the confirm to turn it on again.
  await runsOn(app, "github");
  await shot(app, "detail-github-on", `${switchOn} && ${caption}.startsWith('Agents on other machines')`, tag);
  await app.run(`${SWITCH}?.click()`);
  await shot(app, "detail-github-off", `!${switchOn} && ${caption}.startsWith('Only threads on')`, tag);
  await app.run(`${SWITCH}?.click()`);
  await shot(app, "detail-github-confirm", `${SHEET_TEXT}.includes('Let other machines use GitHub?')`, tag);
  await closeSheets(app);
  set("github", true);

  // Docker, a machine's own tool: on, as any other.
  await runsOn(app, "docker");
  await shot(app, "detail-docker-on", `${switchOn} && ${caption}.startsWith('Agents on other machines')`, tag);

  // Dia, a machine's own MCP server: on; turned off, its confirm says it runs on this machine through Pill.
  await runsOn(app, "dia");
  await shot(app, "detail-dia-on", `${switchOn} && ${caption}.startsWith('Agents on other machines')`, tag);
  await app.run(`${SWITCH}?.click()`);
  // Off written (the switch no longer busy), so the next press asks rather than being dropped; pressed again once.
  const idle = `(!${switchOn} && ${SWITCH}?.getAttribute('aria-busy') !== 'true')`;
  await app.until(idle, 10_000).catch(() => {});
  const diaAsks = `${SHEET_TEXT}.includes('on this machine through Pill')`;
  await app.run(`${SWITCH}?.click()`);
  if (!(await app.until(diaAsks, 8000).then(() => true, () => false))) {
    await app.until(idle, 10_000).catch(() => {});
    await app.run(`${SWITCH}?.click()`);
  }
  await shot(app, "detail-dia-confirm", `${diaAsks} && !${SHEET_TEXT}.includes('held in its sandbox')`, tag);
  await closeSheets(app);
  set("dia", true);

  // Notion, a vendor's own server: no Runs on and no switch, the hub calls it for every machine; What runs says where.
  await settings(app, "integrations", "notion");
  await app.until(`!!document.querySelector('${RUNS}')`, 12_000).catch(() => {});
  await scrollTo(app, RUNS);
  await shot(app, "detail-notion-hosted", `!document.querySelector('${HOST}') && !${SWITCH} && document.querySelector('${RUNS}')?.textContent.includes('Sign-in kept on')`, tag);

  // A connection from before integrations: Remote access, host machine only.
  if (w.legacy) {
    await settings(app, "integrations", w.legacy);
    const row = `[...document.querySelectorAll('.us-page .us-row')].find((r) => r.textContent.includes('Remote access'))`;
    await app.until(`!!${row}`, 12_000).catch(() => {});
    await app.run(`${row}?.scrollIntoView({ block: 'center' })`);
    await shot(app, "connection-legacy-remote-access", `!!${row} && ${row}.textContent.includes('Host machine only') && ${row}.textContent.includes('Reconnect under Integrations')`, tag);
  } else missed.push(`connection-legacy-remote-access-${tag}: no Deploy tool`);

  // The setup sheet from a thread on another machine: "Other machines and sandboxes" on by default.
  await settings(app, "integrations", "duckdb");
  await app.until(`!!document.querySelector('.us-page #us-t')?.textContent`, 12_000).catch(() => {});
  await app.run(`__pill.integrations.openSetup({ integration: "duckdb", remote: true, node: ${J(w.studio?.id)} })`);
  const toggle = `[...document.querySelectorAll('.u-sheet .u-toggle')].find((t) => /Other machines and sandboxes/.test(t.textContent))`;
  await app.until(`!!${toggle}`, 12_000).catch(() => {});
  await app.run(`${toggle}?.scrollIntoView({ block: 'center' })`);
  await shot(app, "setup-remote-switch-on", `!!${toggle} && ${toggle}.querySelector('[role=switch]')?.getAttribute('aria-checked') === 'true'`, tag);
  await closeSheets(app);

  // Access requests from a thread elsewhere: GitLab with other machines on by default (nothing said on its
  // connection), its Remote cap said all the same (P2-4); then Resend and GitLab with their owner's off, in the thread
  // (the card) and in Inbox (its page).
  const facts = (scope) => `(document.querySelector(${J(`${scope} .um-int-asked`)})?.textContent ?? '')`;
  const capSaid = (scope) => `${facts(scope)}.includes('Remote cap') && ${facts(scope)}.includes('Read-only')`;
  if (w.conn.gitlab) console.log(`${tag}: GitLab back to its default: ${said(cmd(app.hub, "integration.update", { connection: w.conn.gitlab, clear: ["proxy_allowed"] }))}`);
  const cases = [
    ["gitlab", "access-default-on-cap", (scope) => `${capSaid(scope)} && !${facts(scope)}.includes('Other machines') && !document.querySelector(${J(`${scope} .um-int-only`)})`, false],
    ["resend", "access-owner-off", (scope) => `${facts(scope)}.includes('Off,') && !!document.querySelector(${J(`${scope} .um-int-only .u-toggle`)})`, true],
    ["gitlab", "access-owner-off-cap", (scope) => `${facts(scope)}.includes('Off,') && !!document.querySelector(${J(`${scope} .um-int-only .u-toggle`)}) && ${capSaid(scope)}`, true],
  ];
  for (const [id, state, ready, off] of cases) {
    const q = w.asks?.[id];
    if (!q?.request) {
      missed.push(`${state}-*-${tag}: no request for ${id}`);
      continue;
    }
    if (off && w.conn[id]) cmd(app.hub, "integration.update", { connection: w.conn[id], proxy_allowed: false });
    const card = `details.um-int-card[data-id=${J(q.request)}]`;
    await go(app, { kind: "thread", id: q.thread });
    await app.until(`!!document.querySelector(${J(card)})`, 15_000).catch(() => {});
    await app.run(`document.querySelector(${J(`${card} .um-int-asked`)})?.scrollIntoView({ block: 'center' })`);
    await shot(app, `${state}-thread`, ready(card), tag);
    await app.run(`location.hash = ${J(`#/inbox/${q.request}`)}`);
    const page = `.um-int-rqp[data-ask=${J(q.request)}]`;
    await app.until(`!!document.querySelector(${J(page)})`, 15_000).catch(() => {});
    await app.run(`document.querySelector(${J(`${page} .um-int-asked`)})?.scrollIntoView({ block: 'center' })`);
    await shot(app, `${state}-inbox`, ready(page), tag);
  }

  // Docker on while its machine cannot hold a call from elsewhere: the caption says why; on can still be turned off.
  await reload(app, mode, "cannot");
  await runsOn(app, "docker");
  await shot(app, "detail-docker-on-shut-cannot", `${switchOn} && !document.querySelector('${HOST} [role=switch][aria-disabled=true], ${HOST} [role=switch]:disabled') && ${caption}.includes('cannot hold calls from other machines')`, tag);
  await app.run(`sessionStorage.setItem('__pdGate', 'open')`);
}

/** A Windows machine before its administrator setup: the switch for a tool that reaches no network, no other. */
async function walkWindows(app, tag, mode, w) {
  await reload(app, mode, "offline");
  await runsOn(app, "pandoc");
  await shot(app, "windows-detail-pandoc-switch", `${switchOn} && ${caption}.startsWith('Agents on other machines')`, tag);
  await runsOn(app, "typst");
  await shot(app, "windows-detail-typst-cannot", `${caption}.includes('cannot hold calls from other machines')`, tag);
  const text = `[...document.querySelectorAll('.u-sheet .um-int-say')].find((p) => /cannot hold calls from other machines/.test(p.textContent))`;
  const toggle = `[...document.querySelectorAll('.u-sheet .u-toggle')].find((t) => /Other machines and sandboxes/.test(t.textContent))`;
  for (const [id, name, want, not] of [["hledger", "windows-setup-hledger-switch", toggle, text], ["tectonic", "windows-setup-tectonic-cannot", text, toggle]]) {
    await settings(app, "integrations", id);
    await app.until(`!!document.querySelector('.us-page #us-t')?.textContent`, 12_000).catch(() => {});
    await app.run(`__pill.integrations.openSetup({ integration: ${J(id)}, remote: true, node: ${J(w.studio?.id)} })`);
    await app.until(`!!${want}`, 12_000).catch(() => {});
    await app.run(`${want}?.scrollIntoView({ block: 'center' })`);
    await shot(app, name, `!!${want} && !${not}`, tag);
    await closeSheets(app);
  }
}

/** The confirm to let other machines use a tool again: what of it its machine's sandbox does not hold. */
async function walkTriggers(app, tag, mode, w) {
  await reload(app, mode, "open");
  for (const [id, want] of [["uber", "sandboxed except for its triggers."], ["tailscale", "sandboxed except for its triggers."], ["docker", "held in its sandbox."]]) {
    if (!w.conn[id]) {
      missed.push(`detail-${id}-confirm-${tag}: not connected`);
      continue;
    }
    cmd(app.hub, "integration.update", { connection: w.conn[id], proxy_allowed: false });
    await runsOn(app, id);
    // Off, it cannot be turned on until its machine says its sandbox holds a call from elsewhere: the first page after a
    // load may show before that is heard, and a press then does nothing.
    await app.until(`!!${SWITCH} && !${switchOn} && ${SWITCH}.getAttribute('aria-busy') !== 'true' && !${switchShut}`, 12_000).catch((e) => console.log(`${tag} ${id}: ${String(e.message ?? e).slice(0, 200)}`));
    await app.run(`${SWITCH}?.click()`);
    await shot(app, `detail-${id}-confirm`, `${SHEET_TEXT}.includes(${J(want)})`, tag);
    await closeSheets(app);
  }
}

/** Under the switch where its machine cannot sandbox: triggers that run outside the sandbox still run while it is on. */
async function walkCaption(app, tag, mode, w) {
  await reload(app, mode, "cannot");
  const no = `${w.studio?.name} cannot hold calls from other machines in its own sandbox yet.`;
  const only = `${no} Only threads on ${w.studio?.name} can use it.`;
  for (const [id, on, want] of [["tailscale", true, `${no} Threads elsewhere can use only Tailscale's triggers, which are not sandboxed.`], ["tailscale", false, only], ["docker", true, only]]) {
    const name = `detail-${id}-cannot-${on ? "on" : "off"}`;
    if (!w.conn[id]) {
      missed.push(`${name}-${tag}: not connected`);
      continue;
    }
    cmd(app.hub, "integration.update", { connection: w.conn[id], proxy_allowed: on });
    await runsOn(app, id);
    // On, it can still be turned off; off, it cannot be turned on there.
    await shot(app, name, `${on ? `${switchOn} && !${switchShut}` : `!${switchOn} && ${switchShut}`} && ${caption} === ${J(want)}`, tag);
  }

  // The sheet that connects it. `remote`: from a thread on another machine, which the switch would be offered to; else
  // from Settings, where the hint under Runs on says it.
  const sheetNo = `${w.studio?.name} cannot hold calls from other machines in a sandbox of its own, so`;
  const from = async (id, remote) => {
    await settings(app, "integrations", id);
    await app.until(`!!document.querySelector('${HOST}')`, 12_000).catch(() => {});
    await app.run(`__pill.integrations.openSetup({ integration: ${J(id)}, remote: ${remote}, node: ${J(w.studio?.id)} })`);
    await app.until(`!!document.querySelector('.u-sheet .um-int-f[data-k=on]')`, 12_000).catch(() => {});
    await app.run(`(document.querySelector('.u-sheet .um-int-f[data-k=on] ~ .um-int-say') ?? document.querySelector('.u-sheet .um-int-f[data-k=on]'))?.scrollIntoView({ block: 'center' })`);
  };
  const lone = "Only threads on that machine can use it.";
  if (w.conn.tailscale) cmd(app.hub, "integration.update", { connection: w.conn.tailscale, proxy_allowed: true });
  for (const [name, id, remote, says, never] of [
    ["sheet-tailscale-elsewhere", "tailscale", true, `${sheetNo} threads elsewhere can use only Tailscale's triggers, which are not sandboxed.`, lone],
    ["sheet-tailscale-settings", "tailscale", false, "Threads elsewhere can use only Tailscale's triggers, which are not sandboxed.", lone],
    ["sheet-uber-elsewhere", "uber", true, `${sheetNo} threads elsewhere can use only Uber's triggers, which are not sandboxed.`, lone],
    ["sheet-docker-elsewhere", "docker", true, `${sheetNo} only threads on it can use Docker.`, lone],
  ]) {
    await from(id, remote);
    await shot(app, name, `${SHEET_TEXT}.includes(${J(says)}) && !${SHEET_TEXT}.includes(${J(never)})`, tag);
    await closeSheets(app);
  }

  // With no Chinese font each character is the same empty box: such a picture shows nothing, so none is taken.
  const drawn = `(() => { const px = (c) => { const e = document.createElement('canvas'); e.width = e.height = 40; const g = e.getContext('2d'); g.font = '32px ui-sans-serif, sans-serif'; g.fillText(c, 2, 34); return e.toDataURL(); }; return px('触') !== px('发') && px('觸') !== px('發'); })()`;
  if (!(await app.run(drawn))) return void missed.push(`${tag}: no Chinese font installed, so nothing in Chinese`);
  for (const [locale, lang, page, sheet] of [
    ["zh-CN", "zh-Hans", "处理来自其他机器的调用。别处的会话只能使用 Tailscale 的触发器，而触发器不在沙箱中运行。", `${w.studio?.name} 无法在单独的沙箱中处理来自其他机器的调用，因此别处的会话只能使用 Tailscale 的触发器，而触发器不在沙箱中运行。`],
    ["zh-TW", "zh-Hant", "處理來自其他機器的呼叫。別處的對話串只能使用 Tailscale 的觸發器，而觸發器不在沙箱中執行。", `${w.studio?.name} 無法在單獨的沙箱中處理來自其他機器的呼叫，因此別處的對話串只能使用 Tailscale 的觸發器，而觸發器不在沙箱中執行。`],
  ]) {
    const set = said(cmd(app.hub, "member.set_ui_prefs", { locale }));
    await app.until(`document.documentElement.lang === ${J(lang)}`, 20_000).catch(() => missed.push(`${tag}: the app does not speak ${locale} (${set})`));
    await runsOn(app, "tailscale");
    await shot(app, `detail-tailscale-cannot-on-${locale}`, `${switchOn} && ${caption}.endsWith(${J(page)})`, tag);
    await from("tailscale", true);
    await shot(app, `sheet-tailscale-elsewhere-${locale}`, `${SHEET_TEXT}.includes(${J(sheet)})`, tag);
    await app.run(`(() => { for (const b of document.querySelectorAll('.u-sheet .u-sheet-x')) b.click(); return true; })()`);
    await app.until(`!document.querySelector('.u-sheet')`, 5000).catch(() => {});
  }
  cmd(app.hub, "member.set_ui_prefs", { locale: "en" });
  await app.until(`document.documentElement.lang === "en"`, 20_000).catch(() => {});
}

const WINDOWS = process.env.SHOTS_ONLY === "windows";
const TRIGGERS = process.env.SHOTS_ONLY === "triggers";
const CAPTION = process.env.SHOTS_ONLY === "caption";
// The app speaks Chinese only where its hub offers it.
if (CAPTION) process.env.PILL_DEMO_HUB_ENV = J({ PILL_HUB_FEATURES: "i18n_chinese" });
const VIEWS = [
  ["desktop", 1440, 900, false],
  ["tablet", 834, 1194, true],
  ["phone", 390, 844, true],
].filter(([view]) => !process.env.SHOTS_VIEWS || process.env.SHOTS_VIEWS.split(",").includes(view));

for (const [view, width, height, finger] of VIEWS) {
  const app = await openApp({ width, height, plugins: true, ...(process.env.SHOTS_DIST ? { dist: process.env.SHOTS_DIST } : {}) });
  try {
    const w = seed(app);
    if (WINDOWS) {
      console.log(`seed: rename: ${said(cmd(app.hub, "node.rename", { node: w.studio?.id, name: "Office PC" }))}`);
      for (const id of ["pandoc", "typst"]) console.log(`seed: ${id}: ${said(cmd(app.hub, "integration.connect", { integration_id: id, default_node: w.studio?.id }))}`);
    } else if (TRIGGERS || CAPTION) {
      for (const id of ["uber", "tailscale"]) {
        console.log(`seed: ${id}: ${said(cmd(app.hub, "integration.connect", { integration_id: id, default_node: w.studio?.id }))}`);
        w.conn[id] = rows(app.hub, "integration_connection").find((c) => c.integration_id === id)?.id;
      }
    } else w.asks = { resend: await requestFromElsewhere(app, w, "resend"), gitlab: await requestFromElsewhere(app, w, "gitlab") };
    console.log(`seed: on ${w.studio?.name} (${w.studio?.id}), connections ${J(w.conn)}, legacy ${w.legacy}`);
    await app.send("Page.addScriptToEvaluateOnNewDocument", { source: STUB({ here: w.studio?.id }) });
    // The Studio and the machine Resend and GitLab are kept on both say their sandbox holds a call from elsewhere.
    await app.send("Page.addScriptToEvaluateOnNewDocument", { source: GATE([w.studio?.id, w.away?.id].filter(Boolean)) });
    if (finger) await app.send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 5 });
    for (const mode of ["ink", "paper"]) {
      const tag = `${view}-${mode === "ink" ? "dark" : "light"}`;
      await (WINDOWS ? walkWindows : TRIGGERS ? walkTriggers : CAPTION ? walkCaption : walk)(app, tag, mode, w).catch((e) => missed.push(`${tag}: ${String(e.message ?? e).slice(0, 300)}`));
    }
  } catch (e) {
    missed.push(`${view}: ${String(e.message ?? e).slice(0, 300)}`);
  } finally {
    await app.close();
  }
}

writeFileSync(join(out, "detail-manifest.json"), J({ taken: taken.map((f) => f.slice(out.length + 1)), missed }, null, 1));
console.log(`shots: ${taken.length} taken in ${out}`);
if (missed.length) console.log(`shots: not taken:\n  ${missed.join("\n  ")}`);
