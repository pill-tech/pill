// Pictures of the three states every integration says (itm_01MAF8Q5CRF15PPC2A9WX1FAP8): Connected, Needs attention and
// Disconnected, the reason beside them; the Added list's chevrons on their rows' centre line; and a project's Git
// accounts (itm_01MAF8224A2TYG32RFD7FHEWEE). For looking at by eye, the UI quality gate's Layer 3
// (engineering/ui-quality-gate), and measured: it exits 1 when a check on the drawn page failed.
//
//   CHROME=… node test/integrations-three-states-shots.mjs <folder>     (SHOTS_VIEWS=desktop,tablet,phone)
//
// The real app on the demo's real hub, with a real `pill-node` beside the stand-ins (integrations-live-node.mjs): its
// check finds a custom connection's program well, so that row is Connected because a machine said so, and it reads a
// custom plugin's file (plugins/template-integration), which waits for approval. Each at desktop (1440x900, a mouse), tablet
// (834x1194, a finger) and phone (390x844, a finger), in Dark and Light:
//   1  settings-list-ready      the Settings list while nothing is at fault: "R of N connected"
//   2  settings-list-one        one fault: "Needs attention"
//   3  settings-list-many       several: "N need attention"
//   4  added-tab                every kind of row in the three states, grouped by state, and the two with no page after them
//   5  detail-needs-attention   GitHub signed out
//   6  detail-disconnected      WhatsApp unchecked, Sign in beside Test connection
//   7  profile-needs-attention  GitHub's profile, signed out
//   8  connection-disconnected  a custom connection waiting for approval
//   9  connection-needs-attention  one whose machine was removed
//   10 plugin-disconnected      the custom plugin waiting for approval
//   11 git-needs-attention      a Git account that fails
//   12 project-integrations     a project's Integrations: the Git account no built-in stands for stays listed
//   13 machine-integrations     a machine's "Integrations kept here"
//   14 vault-disconnected       Bitwarden locked, on a hub that offers no unlock per lease
//   15 added-tab-end            the end of the Added list, where the Unlisted and the Retired row are

import { execFileSync } from "node:child_process";
import { chmodSync, copyFileSync, mkdirSync, writeFileSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { openApp } from "./browser.mjs";
import { HUB, cmd, createdId, liveNode, missing, rows, sleep } from "./integrations-live-node.mjs";
import { signInSeeded } from "./integrations-signed-in.mjs";
import { offerQuickBooks } from "./integrations-unlisted-seed.mjs";

const here = dirname(fileURLToPath(import.meta.url));
const J = JSON.stringify;
const OUT = resolve(process.argv[2] ?? "integrations-three-states-shots");
mkdirSync(OUT, { recursive: true });
const WHY = missing();
if (WHY) throw new Error(WHY);

const THREE = ["Connected", "Needs attention", "Disconnected"];
const VIEWS = [
  ["Desktop", 1440, 900, false],
  ["Tablet", 834, 1194, true],
  ["Phone", 390, 844, true],
].filter(([v]) => !process.env.SHOTS_VIEWS || process.env.SHOTS_VIEWS.split(",").includes(v.toLowerCase()));
const MODES = [
  ["ink", "Dark"],
  ["paper", "Light"],
];
const report = { shots: [], checks: [], notes: [], chevrons: {} };
const check = (what, ok, saw) => {
  report.checks.push({ what, ok: !!ok, ...(ok ? {} : { saw }) });
  if (!ok) console.log(`FAIL ${what}: ${J(saw)?.slice(0, 600)}`);
};
const note = (s) => {
  report.notes.push(s);
  console.log(`note: ${s}`);
};
const as = (hub, name, args, ...seat) => {
  try {
    return JSON.parse(execFileSync(HUB, ["cmd", name, J(args), ...seat, "--data", hub], { stdio: ["ignore", "pipe", "pipe"] }).toString());
  } catch (e) {
    try {
      return JSON.parse(String(e.stdout || "{}") || "{}");
    } catch {
      return { ok: false, error: String(e.stderr || e.message).slice(0, 300) };
    }
  }
};
const settle = async (ok, ms = 30_000) => {
  for (let i = 0; i < ms / 200 && !ok(); i++) await sleep(200);
  return ok();
};

/** What outlives a frame: the app, its hub's rows by name, the live node. */
async function seedReady(app, node) {
  const hub = app.hub;
  const must = (what, o) => {
    if (o?.ok === false || o?.result?.ok === false) note(`${what}: refused ${J(o).slice(0, 300)}`);
    return o;
  };
  const own = rows(hub, "node").filter((n) => !n.revoked && !n.sandbox && n.id !== node.id);
  const studio = own.find((n) => /studio/i.test(String(n.name))) ?? own[0];
  const box = own.find((n) => n.id !== studio.id);
  must("github", cmd(hub, "integration.connect", { integration_id: "github", default_node: studio.id }));
  const work = createdId(must("github work", cmd(hub, "integration.profile_add", { integration_id: "github", name: "Work", slug: "work", account_label: "octo-work", capability_tier: "standard" })));
  must("notion", cmd(hub, "integration.connect", { integration_id: "notion" }));
  must("notion team", cmd(hub, "integration.profile_add", { integration_id: "notion", name: "Team", slug: "team", capability_tier: "standard" }));
  must("ffmpeg", cmd(hub, "integration.connect", { integration_id: "ffmpeg", default_node: studio.id }));
  const signed = signInSeeded(HUB, hub);
  if (signed.refused.length) note(`sign in: ${J(signed.refused)}`);
  must("whatsapp", cmd(hub, "integration.connect", { integration_id: "wacli", default_node: studio.id }));
  must("whatsapp phone", cmd(hub, "integration.profile_add", { integration_id: "wacli", name: "Phone", slug: "phone", account_label: "+1 555 0100", node: studio.id }));
  // A password vault this hub offers no unlock for: Disconnected, never counted as ready.
  must("bitwarden", cmd(hub, "integration.connect", { integration_id: "bitwarden", default_node: studio.id }));
  const vault = createdId(must("bitwarden personal", cmd(hub, "integration.profile_add", { integration_id: "bitwarden", name: "Personal", slug: "personal", capability_tier: "standard", node: studio.id, fields: { client_id: "user.example" } })));
  if (vault) must("bitwarden locked", as(hub, "hub.integration_profile_checked", { profile: vault, auth_state: "locked" }, "--as-hub"));
  // Custom connections: one the live node's check finds well, one nothing has checked yet.
  const make = (name, more) => must(name, cmd(hub, "connection.make", { name, declares: { reads: [], things: [], events: [], does: [], needs: [] }, ...more }));
  make("Deploy tool", { runs_on: { on: "node", node: node.id }, backend: { type: "cli", program: "deployctl", health_cmd: ["deployctl", "status"] }, summary: "Ships builds to staging" });
  const con = (name) => rows(hub, "connection").find((c) => c.name === name);
  if (!(await settle(() => con("Deploy tool")?.state?.state === "ok", 90_000))) note(`Deploy tool: ${J(con("Deploy tool")?.state)} ${con("Deploy tool")?.last_reason ?? ""}`);
  // The custom plugin, read by the live node from a real file.
  must("plugin", cmd(hub, "integration.plugin_add", { file: join(node.dir, "example", "pill-plugin.json"), node: node.id }));
  return { studio, box, work, lab: null, con, node };
}

/** One fault: GitHub's profile found signed out. */
const faultOne = (app, w) => as(app.hub, "hub.integration_profile_checked", { profile: w.work, auth_state: "expired", reason: "HTTP 401: Bad credentials" }, "--as-hub");

/** Several: a Git account that fails, a connection whose machine was removed, one no check has passed yet. */
async function faultMany(app, w) {
  const hub = app.hub;
  // Git accounts from before the integrations, on a forge no built-in stands for: one whose tool its machine does not
  // have (the hub finds it failing), one on a machine that has not answered yet.
  const git = (login, host, on) => {
    const o = cmd(hub, "git_account.add", { forge: "other", host, base_url: `https://${host}`, login, sign_in: { kind: "cli", node: on, program: "tea" } });
    if (!createdId(o)) note(`git ${login}: ${J(o).slice(0, 300)}`);
    return createdId(o);
  };
  w.lab = git("lab", "git.example.com", w.node.id);
  git("release-bot", "code.example.org", w.studio.id);
  const account = () => rows(hub, "git_account").find((g) => g.id === w.lab);
  if (!(await settle(() => account()?.state === "failing", 90_000))) note(`lab: ${J(account()?.state)} ${account()?.reason ?? ""}`);
  const none = { reads: [], things: [], events: [], does: [], needs: [] };
  if (w.box) {
    cmd(hub, "connection.make", { name: "Docs server", runs_on: { on: "node", node: w.box.id }, backend: { type: "mcp", server: "docs", health_tool: "search" }, declares: none, summary: "Searches the team docs" });
    cmd(hub, "node.revoke", { node: w.box.id });
    if (!(await settle(() => w.con("Docs server")?.state?.state === "broken"))) note(`Docs server: ${J(w.con("Docs server")?.state)}`);
  }
  const probe = { name: "Status board", runs_on: { on: "node", node: w.studio.id }, backend: { type: "cli", program: "statusctl", health_cmd: ["statusctl", "check"] }, declares: none, summary: "Reads the status board" };
  cmd(hub, "connection.make", probe);
  await settle(() => !!w.con("Status board"), 5_000);
  // One whose built-in has left the catalog, its connection still kept: the one row that says none of the three.
  cmd(hub, "integration.connect", { integration_id: "docusign", default_node: w.studio.id });
  const legal = cmd(hub, "integration.profile_add", { integration_id: "docusign", name: "Legal", slug: "legal", capability_tier: "read_only" });
  if (!createdId(legal)) note(`docusign: ${J(legal).slice(0, 300)}`);
  // And one made before its built-in was held back from the catalog: Unlisted, the other row with no page.
  cmd(hub, "integration.connect", { integration_id: "quickbooks", default_node: w.studio.id });
  const product = cmd(hub, "integration.profile_add", { integration_id: "quickbooks", name: "Product", slug: "product", capability_tier: "read_only" });
  if (!createdId(product)) note(`quickbooks: ${J(product).slice(0, 300)}`);
}

/**
 * A connection as a thread's own check waiting for the member's approval, on the page alone: the record now writes every
 * such check as the member's, so only a record from before holds one (integrations-ui.test.mjs stands it in alike).
 */
const waitingFor = (name) => `(() => { const p = __pill.the(); if (p.__probe) return true; p.__probe = true; const fake = (r) => r && r.name === ${J(name)} ? { ...r, state: { state: 'test' }, reader: { ...r.reader, versions: [...r.reader.versions.slice(0, -1), { ...r.reader.versions.at(-1), by: { kind: 'thread', thread: 'thr_01JQ7Z9X8Y6W5V4T3S2R1Q0P9N' } }] } } : r; const row = p.row.bind(p), watch = p.watchRow.bind(p); p.row = (k, key) => (k === 'connection' ? fake(row(k, key)) : row(k, key)); p.watchRow = (k, key, fn) => watch(k, key, k === 'connection' ? (r, ...x) => fn(fake(r), ...x) : fn); return true; })()`;

const go = (app, screen, project = null) => app.run(`(__pill.go({ project: ${J(project)}, screen: ${J(screen)} }), true)`);
const settings = (...path) => ({ kind: "settings-page", area: "integrations", ...(path.length ? { path } : {}) });
const TITLE = `(document.querySelector('.us-page #us-t')?.textContent.trim() ?? '')`;

/** Every row of the Added tab that opens: its name, its key, its state, its second line or its hover, and its fault colour. */
const ROWS = `[...document.querySelectorAll('.us-page #um-int-shelf[data-tab="connected"] :is(button.us-table-b, .us-rows > li > button.us-row)')].map((b) => {
  const tr = b.closest('tr');
  const v = tr ? tr.querySelector('td.um-int-c-st') : b.querySelector('.us-row-v');
  return { name: b.querySelector('.um-int-name')?.textContent.trim() ?? '', key: b.dataset.detailKey ?? '', state: v?.textContent.trim() ?? '', fault: !!v?.classList.contains('fault'), why: tr ? (tr.getAttribute('title') ?? '') : (b.querySelector('.us-row-s')?.textContent.trim() ?? ''), h: Math.round((tr ?? b).getBoundingClientRect().height * 10) / 10 };
})`;
/** The rows with no page to open, each with its Disconnect: its word, and how many rows stand after it. */
const RETIRED = `[...document.querySelectorAll('.us-page #um-int-shelf[data-tab="connected"] :is(tbody > tr, .us-rows > li)')].flatMap((li, i, all) => { const b = [...li.querySelectorAll('button')].find((x) => x.textContent.trim() === 'Disconnect'); return b ? [{ name: li.querySelector('.um-int-name')?.textContent.trim() ?? '', says: (li.querySelector('.um-int-do-w') ?? li.querySelector('.us-row-s'))?.textContent.trim() ?? '', after: all.length - 1 - i }] : []; })`;
/** The colour a page's or a row's reason is in, against the fault's: never the same. */
const RED = `(() => { const p = document.createElement('i'); p.style.color = 'var(--u-fault)'; document.querySelector('.us-page').append(p); const red = getComputedStyle(p).color; p.remove(); return [...document.querySelectorAll('.us-page .us-row-s')].filter((s) => s.getClientRects().length && getComputedStyle(s).color === red).map((s) => s.textContent.trim().slice(0, 80)); })()`;
/** Each table row's chevron against its icon's and its name's centre line; and the same with the rule taken back out. */
const CHEVRONS = `(() => {
  const mid = (e) => { const r = e.getBoundingClientRect(); return r.top + r.height / 2; };
  const r2 = (n) => Math.round(n * 100) / 100;
  const read = () => [...document.querySelectorAll('.us-table tbody tr')].flatMap((tr) => {
    const ic = tr.querySelector(':scope > td.end > .ic');
    if (!ic) return [];
    const by = tr.querySelector('.um-int-ic, .us-table-b .vt-ic, .us-table-b');
    const name = tr.querySelector('.um-int-name, .us-table-b');
    return [{ row: r2(mid(ic) - mid(tr)), icon: r2(mid(ic) - mid(by)), name: r2(mid(ic) - mid(name)) }];
  });
  const after = read();
  const off = document.createElement('style');
  off.textContent = '.us-table :is(th, td).end > .ic.ic { display: inline; vertical-align: baseline; }';
  document.head.append(off);
  const before = read();
  off.remove();
  const most = (l) => (l.length ? Math.max(...l.flatMap((x) => [Math.abs(x.icon), Math.abs(x.name)])) : null);
  return { rows: after.length, after: most(after), before: most(before), each: after };
})()`;
/** The Custom chip, as it is drawn. */
const CHIP = `(() => { const c = document.querySelector('.um-int-tier-custom'); if (!c) return null; const s = getComputedStyle(c); return { border: s.borderWidth, shadow: s.boxShadow, outline: s.outlineStyle, radius: s.borderRadius, background: s.backgroundColor }; })()`;
/** The Status row of a page: its value, its line, the fault colour. */
const STATUS = `(() => { const li = [...document.querySelectorAll('.us-page .us-rows > li')].find((l) => /^Status$/.test(l.querySelector('.us-row-n')?.textContent.trim() ?? '')); return li ? { word: li.querySelector('.us-row-v')?.textContent.trim() ?? '', line: li.querySelector('.us-row-s')?.textContent.trim() ?? '', fault: !!li.querySelector('.us-row-v')?.classList.contains('fault'), buttons: [...document.querySelectorAll('.us-page .us-sec button')].filter((b) => b.getClientRects().length).map((b) => b.textContent.trim()).filter((t) => /^(Sign in|Test|Try|Approve|Pair|Allow)/.test(t)) } : null; })()`;
const LOOK = `(() => ({ overflow: document.documentElement.scrollWidth > document.documentElement.clientWidth, coarse: matchMedia('(pointer: coarse)').matches, mode: document.documentElement.dataset.mode, small: matchMedia('(pointer: coarse)').matches ? [...document.querySelectorAll('.us-page :is(button.us-row, button.us-table-b, .us-sec button.u-btn)')].filter((b) => { const r = (b.closest('tr') ?? b).getBoundingClientRect(); return r.height && r.height < 44; }).map((b) => b.textContent.trim().slice(0, 40)) : [] }))()`;
const listed = `[...document.querySelectorAll('.us-side .us-side-row, .us-root button.us-row')].filter((b) => b.getClientRects().length && /^Integrations/.test(b.textContent.trim())).map((b) => b.textContent.trim().replace(/^Integrations/, '').trim())`;

offerQuickBooks();
for (const [view, width, height, finger] of VIEWS) {
  const app = await openApp({ width, height, plugins: true, hover: !finger });
  let node = null;
  try {
    if (finger) await app.send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 5 });
    node = await liveNode(app, {
      name: "Build server",
      prepare(marks) {
        const bin = join(marks, "bin");
        mkdirSync(bin, { recursive: true });
        writeFileSync(join(bin, "deployctl"), "#!/bin/sh\necho ok\nexit 0\n");
        chmodSync(join(bin, "deployctl"), 0o755);
        mkdirSync(join(marks, "example"), { recursive: true });
        for (const f of ["pill-plugin.json", "icon.svg"]) copyFileSync(resolve(here, "../../../plugins/template-integration", f), join(marks, "example", f));
        return [bin];
      },
    });
    const w = await seedReady(app, node);
    const open = async (mode) => {
      await app.send("Page.navigate", { url: "about:blank" });
      await sleep(200);
      await app.send("Page.navigate", { url: `http://127.0.0.1:${app.port}/${mode === "paper" ? "?mode=paper" : ""}#/` });
      await app.until(`typeof __pill !== 'undefined' && !!document.querySelector('.col') && document.documentElement.dataset.mode === ${J(mode)}`, 30_000);
      await sleep(400);
    };
    /** Goes there, waits until it is drawn, looks at it, and takes its picture. */
    const shot = async (n, title, theme, screen, ready, { project = null, into = "" } = {}) => {
      const what = `${title} (${view}, ${theme})`;
      await go(app, screen, project);
      try {
        await app.until(ready, 15_000);
      } catch {
        check(`${what}: drawn`, false, (await app.run(`document.body.innerText.slice(0, 300)`)) ?? "");
        return false;
      }
      // From its top, wherever the last picture left the page's column.
      await app.run(`(document.querySelectorAll('.u-body, .us-page, .main').forEach((e) => (e.scrollTop = 0)), true)`);
      if (into) await app.run(`(document.querySelector(${J(into)})?.scrollIntoView({ block: 'center' }), true)`);
      // What Settings says of Integrations goes up as its rows come: pictured once it has stood still.
      for (let was = null, i = 0; i < 10; i++) {
        const is = J(await app.run(listed));
        if (is === was) break;
        was = is;
        await sleep(1000);
      }
      await sleep(500);
      const file = `${String(n).padStart(2, "0")} ${title} - ${view} ${theme}.png`;
      await app.shot(join(OUT, file));
      const look = await app.run(LOOK);
      check(`${what}: nothing sideways`, !look.overflow, look);
      check(`${what}: every row a finger can hit`, !look.small.length, look.small);
      check(`${what}: the pointer and the theme asked for`, look.coarse === finger && look.mode === (theme === "Dark" ? "ink" : "paper"), look);
      if (width > 600 && w.lab) {
        const faults = report.faults?.[view];
        const count = (await app.run(listed)).find((x) => /^\d+$/.test(x));
        // (A tablet may have it folded.)
        if (faults && n !== 8 && (count || !finger)) check(`${what}: the sidebar counts the rows that need attention`, Number(count) === faults, { count, faults });
      }
      report.shots.push({ file, view, theme, title });
      console.log(`shot: ${file}`);
      return true;
    };
    const both = async (f) => {
      for (const [mode, theme] of MODES) {
        await open(mode);
        await f(theme, mode);
      }
    };
    const LIST = { kind: "settings-page" };
    const LISTED = `${listed}.length > 0`;
    /** The phone's list says it in words; the sidebar of a wider screen, only how many wait. */
    const said = (words, count) => `${listed}.some((x) => ${width > 600 ? count : words}.test(x))`;

    // ── the Settings list, in its three sentences ──
    await both(async (theme) => {
      if (await shot(1, "Settings list, some not connected yet", theme, LIST, LISTED)) check(`${view} ${theme}: R of N connected`, await app.run(said("/^\\d+ of \\d+ connected$/", "/^$/")), await app.run(listed));
    });
    faultOne(app, w);
    await both(async (theme) => {
      if (await shot(2, "Settings list, one needs attention", theme, LIST, said("/^Needs attention$/", "/^1$/"))) check(`${view} ${theme}: Needs attention`, true);
    });
    await faultMany(app, w);
    await both(async (theme, mode) => {
      await shot(3, "Settings list, several need attention", theme, LIST, said("/^\\d+ need attention$/", "/^([2-9]|\\d\\d+)$/"));
      const waits = parseInt((await app.run(listed)).find((x) => /^\d+/.test(x)) ?? "", 10);

      // ── the Added tab ──
      if (await shot(4, "Added integrations", theme, settings(), `${TITLE} === 'Integrations' && ${ROWS}.length >= 9 && ${RETIRED}.length > 1`)) {
        const all = await app.run(ROWS);
        report.rows ??= all;
        (report.faults ??= {})[view] = all.filter((r) => r.state === "Needs attention").length;
        check(`${view} ${theme}: only the three states`, all.every((r) => THREE.includes(r.state)), all);
        check(`${view} ${theme}: all three are there`, THREE.every((s) => all.some((r) => r.state === s)), all);
        check(`${view} ${theme}: the fault colour is Needs attention's alone`, all.every((r) => r.fault === (r.state === "Needs attention")), all);
        check(`${view} ${theme}: what is not connected says why`, all.every((r) => r.state === "Connected" || !!r.why), all);
        check(`${view} ${theme}: the Settings list counted the rows that need attention`, waits === all.filter((r) => r.state === "Needs attention").length, { waits });
        const order = all.map((r) => ["Needs attention", "Connected", "Disconnected"].indexOf(r.state));
        check(`${view} ${theme}: grouped by state`, order.every((n, i) => !i || order[i - 1] <= n), all);
        const retired = await app.run(RETIRED);
        report.retired ??= retired;
        check(`${view} ${theme}: the two rows with no page say Unlisted and Retired, after them all`, J(retired) === J([{ name: "QuickBooks", says: "Unlisted", after: 1 }, { name: "Docusign", says: "Retired", after: 0 }]), retired);
        const tab = await app.run(`document.querySelector('#um-int-tab-connected .um-int-tab-t')?.textContent.trim() ?? ''`);
        check(`${view} ${theme}: its tab says Added`, tab === "Added", tab);
        for (const kind of ["int:", "plugin:", "con:", "git:"]) check(`${view} ${theme}: a ${kind} row`, all.some((r) => r.key.startsWith(kind)), all);
        check(`${view} ${theme}: the live connection is Connected`, all.find((r) => r.name === "Deploy tool")?.state === "Connected", all);
        const chip = await app.run(CHIP);
        report.chip ??= chip;
        check(`${view} ${theme}: the Custom chip has no border`, chip?.border === "0px" && chip.shadow === "none" && chip.outline === "none", chip);
        if (width > 600) {
          // A long name's Custom chip may go under it on a tablet; a short one's never, a Disconnect in the list or not.
          check(`${view} ${theme}: one line a row`, all.every((r) => r.h <= 45 || (finger && r.name.length > 14)), all.map((r) => [r.name, r.h]));
          const c = await app.run(CHEVRONS);
          report.chevrons[`Connected, ${view} ${theme}`] = { rows: c.rows, before: c.before, after: c.after };
          check(`${view} ${theme}: each chevron on its row's centre line`, c.rows === all.length && c.after <= 0.5, c);
          // The hover shows from anywhere on the row, the state's cell included: what is under the pointer there.
          const hover = await app.run(`(() => { const td = [...document.querySelectorAll('.us-page td.um-int-c-st.fault')][0]; const r = td.getBoundingClientRect(); const at = document.elementFromPoint(r.left + r.width / 2, r.top + r.height / 2); return { under: at?.className ?? '', title: at?.closest('[title]')?.getAttribute('title') ?? '' }; })()`);
          report.hover ??= hover;
          check(`${view} ${theme}: the reason on hover over the state`, !!hover.title, hover);
        } else {
          const git = all.find((r) => r.key.startsWith("int:") && /GitHub/.test(r.name));
          check(`${view} ${theme}: the reason in the second line, the machine left out`, git?.why === "Work, signed out", git);
        }
      }

      // The end of a list longer than the screen, where the two rows with no page are.
      await shot(15, "Added integrations, the end", theme, settings(), `${TITLE} === 'Integrations' && ${RETIRED}.length > 0`, { into: '.us-page button[aria-label="Disconnect Docusign"]' });

      // ── the pages ──
      const status = async (what, word, line, buttons = []) => {
        const s = await app.run(STATUS);
        check(`${view} ${theme}: ${what} says ${word}, ${line}`, s?.word === word && (line instanceof RegExp ? line.test(s.line) : s.line === line) && s.fault === (word === "Needs attention") && buttons.every((b) => s.buttons.includes(b)), s);
        const seen = await app.run(`(() => { const li = [...document.querySelectorAll('.us-page .us-rows > li')].find((l) => l.querySelector('.us-row-n')?.textContent.trim() === 'Status'); const b = li?.getBoundingClientRect(); return b ? { top: Math.round(b.top), bottom: Math.round(b.bottom), of: innerHeight } : null; })()`);
        check(`${view} ${theme}: ${what}: its Status is in the picture`, !!seen && seen.top >= 0 && seen.bottom <= seen.of - (width > 600 ? 0 : 80), seen);
        const red = await app.run(RED);
        check(`${view} ${theme}: ${what}: no reason in the fault's colour`, !red.length, red);
      };
      const at = (name) => `${TITLE} === ${J(name)} && !!${STATUS}`;
      if (await shot(5, "GitHub, needs attention", theme, settings("github"), at("GitHub"))) {
        await status("GitHub", "Needs attention", "Signed out", ["Sign in again"]);
        const p = await app.run(`(() => { const b = document.querySelector('.us-page [data-detail-key^="intp:"]'); return b ? { line: b.querySelector('.us-row-s')?.textContent.trim(), value: b.querySelector('.us-row-v')?.textContent.trim() } : null; })()`);
        check(`${view} ${theme}: its profile's row`, p?.value === "Needs attention" && p.line === "octo-work, signed out", p);
      }
      if (await shot(6, "WhatsApp, disconnected", theme, settings("wacli"), `${TITLE} !== 'Integrations' && !!${STATUS}`)) await status("WhatsApp", "Disconnected", "Unchecked", ["Sign in", "Test connection"]);
      if (await shot(7, "GitHub profile, needs attention", theme, settings("github", "work"), at("Work"))) await status("GitHub's Work", "Needs attention", "Signed out", ["Sign in again"]);
      if (await shot(14, "Bitwarden, disconnected", theme, settings("bitwarden"), at("Bitwarden"))) await status("a locked vault", "Disconnected", "Locked. Pill cannot unlock it from here yet.");
      const board = w.con("Status board");
      await open(mode);
      await app.run(waitingFor("Status board"));
      if (board && (await shot(8, "Custom connection, disconnected", theme, settings(board.id), at("Status board")))) await status("Status board", "Disconnected", "Waiting for approval");
      // The stand-in goes with its page: left there, the sidebar would count it on every page after.
      await open(mode);
      const docs = w.con("Docs server");
      if (docs && (await shot(9, "Custom connection, needs attention", theme, settings(docs.id), at("Docs server")))) await status("Docs server", "Needs attention", "Its machine was removed", ["Try now"]);
      if (await shot(10, "Custom plugin, disconnected", theme, settings("plugins", "dev.example.integration"), at("Example integration"))) await status("the plugin", "Disconnected", "Waiting for approval");
      if (await shot(11, "Git account, needs attention", theme, settings("git", w.lab), at("lab on git.example.com"))) await status("the Git account", "Needs attention", "tea isn't on Build server");

      // ── a project's and a machine's ──
      const project = app.world.projects[0];
      const PJ = `[...document.querySelectorAll('.pji .us-rows > li')].map((li) => ({ name: li.querySelector('.us-row-n')?.textContent.trim(), line: li.querySelector('.us-row-s')?.textContent.trim() ?? '', value: li.querySelector('.us-row-v')?.textContent.trim() ?? '' }))`;
      if (await shot(12, "Project integrations", theme, { kind: "settings", part: "Project" }, `${PJ}.some((r) => /lab on/.test(r.name))`, { project, into: ".pji" })) {
        const pj = await app.run(PJ);
        report.project ??= pj;
        const by = (n) => pj.find((r) => r.name === n);
        check(`${view} ${theme}: a project's Git rows`, by("lab on git.example.com")?.value === "Needs attention" && by("lab on git.example.com")?.line === "tea isn't on Build server" && by("release-bot on code.example.org")?.value === "Disconnected" && by("release-bot on code.example.org")?.line === "Git, not checked yet", pj);
      }
      const KEPT = `[...document.querySelectorAll('.us-page .us-sec[data-sec-name="Integrations kept here"] .us-rows > li')].map((li) => ({ name: li.querySelector('.us-row-n')?.textContent.trim(), line: li.querySelector('.us-row-s')?.textContent.trim() ?? '', value: li.querySelector('.us-row-v')?.textContent.trim() ?? '' }))`;
      if (await shot(13, "Machine integrations", theme, { kind: "settings-page", area: "places", path: [w.studio.id] }, `${KEPT}.length > 0`, { into: '.us-sec[data-sec-name="Integrations kept here"]' })) {
        const k = await app.run(KEPT);
        report.machine ??= k;
        check(`${view} ${theme}: a machine's rows`, k.every((r) => THREE.includes(r.value)) && k.some((r) => /, signed out$/.test(r.line)), k);
      }

      // ── every other table that ends in a chevron: the rule is the shared one's ──
      if (width > 600)
        for (const area of ["vault", "skills", "places", "updates"]) {
          await go(app, { kind: "settings-page", area });
          await sleep(500);
          const c = await app.run(CHEVRONS).catch(() => null);
          if (!c?.rows) continue;
          report.chevrons[`${area}, ${view} ${theme}`] = { rows: c.rows, before: c.before, after: c.after };
          check(`${view} ${theme}: ${area}'s table chevrons`, c.after <= 0.5, c);
        }
    });
  } finally {
    await node?.stop().catch(() => {});
    await app.close();
  }
}

const failed = report.checks.filter((c) => !c.ok);
writeFileSync(join(OUT, "report.json"), J(report, null, 2));
console.log(`${report.shots.length} pictures, ${report.checks.length - failed.length} of ${report.checks.length} checks passed`);
console.log(`chevrons: ${J(report.chevrons)}`);
console.log(`chip: ${J(report.chip)} hover: ${J(report.hover)}`);
console.log(`rows: ${J(report.rows)}`);
console.log(`retired: ${J(report.retired)}`);
console.log(`project: ${J(report.project)}`);
console.log(`machine: ${J(report.machine)}`);
if (failed.length) {
  console.log(`failed: ${J(failed).slice(0, 6000)}`);
  process.exitCode = 1;
}
