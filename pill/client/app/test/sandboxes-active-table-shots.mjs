// Pictures and measures of a cloud sandbox provider's Active table (itm_01M9Z0R46H5N9GYVJD7SW1V888) for the UI Quality
// Gate's Step 3: Settings, Places, Cloud sandboxes, a provider's page (Provider with its Priority, Active, Warm bases)
// and a sandbox's own page, at the desktop (1440x900, a mouse), a tablet (834x1194, a finger) and a phone (390x844, a
// finger), each in Ink (dark) and Paper (light). Against a real hub and a stand-in plugin whose list is a mix as a live
// boat.dev one is: threads' sandboxes (running, asleep, starting; long titles), heavy jobs' sandboxes the hub's ledger
// holds (named by command), one boat.dev named for a thread (`pill-thr_…`), a friendly name, and bare ones, over one
// page of ten. Each view's geometry is measured too (nothing past the screen, the pager one row, 10px or more from the
// section's hairline to the search, no name cell over the next, 44px targets under a finger, no "now ago", no raw id):
// it exits 1 when any is wrong.
// CHROME=… node test/sandboxes-active-table-shots.mjs <folder>

import { execFileSync } from "node:child_process";
import { chmodSync, mkdirSync, mkdtempSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join, resolve, dirname } from "node:path";
import { fileURLToPath } from "node:url";
import { DatabaseSync } from "node:sqlite";
import { openApp } from "./browser.mjs";

const here = dirname(fileURLToPath(import.meta.url));
const HUB = resolve(here, "../../../target/release/pill-hub");
const out = resolve(process.argv[2] ?? "shots");
mkdirSync(out, { recursive: true });
const wait = (ms) => new Promise((r) => setTimeout(r, ms));
const J = JSON.stringify;
const cmd = (hub, name, args) => {
  try {
    return JSON.parse(execFileSync(HUB, ["cmd", name, J(args), "--data", hub]).toString());
  } catch (e) {
    return JSON.parse(String(e.stdout || "{}") || "{}");
  }
};
const madeId = (o) => o?.result?.output?.row?.id ?? o?.output?.row?.id ?? null;
const rows = (hub, kind) => {
  const o = JSON.parse(execFileSync(HUB, ["get", "rows", J({ kind }), "--data", hub]).toString());
  return (Array.isArray(o) ? o : (o?.result ?? [])).map((r) => r?.row ?? r);
};

// The stand-in: its list, count and warm bases are files the harness writes beside it.
const PLUGIN = `#!/bin/sh
here=$(dirname "$0")
case "$1" in
  describe) printf '%s\\n' '{"api":1,"name":"Mock Cloud","secrets":[],"create":["project","ttl"],"fields":{"active_count":true,"live_sandboxes":true,"stop_action":true,"resources":true,"warm_bases":true,"image":true,"age":true},"capabilities":{"endpoint":true,"resume":true}}' ;;
  list) cat "$here/items.json" ;;
  count) cat "$here/count.json" ;;
  warm) cat "$here/warm.json" ;;
  status) printf '{"id":"%s","state":"running"}\\n' "$3" ;;
  resume) printf '{"id":"%s","state":"running"}\\n' "$3" ;;
  create) printf '%s\\n' '{"error":{"code":"unavailable","message":"no room now"}}'; exit 1 ;;
  endpoint) printf '%s\\n' '{"error":{"code":"unavailable","message":"not reachable from here"}}'; exit 1 ;;
  *) printf '%s\\n' '{"error":{"code":"unsupported"}}'; exit 3 ;;
esac
`;
const JOBS = `#!/bin/sh
case "$1" in describe) echo '{"api":1,"name":"Job Pool","fields":{"active_count":true}}' ;; count) echo '{"active":0}' ;; *) echo '{"error":{"code":"unsupported"}}'; exit 3 ;; esac
`;

const TITLES = [
  "Build the landing page",
  "Write release notes for the December update with every change grouped by area and linked to its pull request",
  "Fix the flaky sandbox wake test",
  "Audit the onboarding copy",
  "Draft the launch email",
  "Investigate slow Files indexing on large external volumes",
];
const COMMANDS = ["set -euo pipefail\ncd pill && cargo nextest run -p pill-hub sandboxes", "# the app\ncd pill/client/app && npm ci && npm run build && node --test test/sandboxes-list.test.mjs test/sandbox-lifecycle-ui.test.mjs test/uux-wave5-c/sandboxes.mjs"];
const IDS = /\b(?:pill-)?(?:thr|job|sbx|bx|prj|plc|nod)_[0-9A-Z]{6,}|\bsb-[a-z0-9]+\b/;

function bind(hub, thread, provider, sandbox, state, at) {
  const db = new DatabaseSync(join(hub, "sandbox_threads.db"));
  db.exec("PRAGMA busy_timeout = 5000");
  const link = `nod_01JD00000000000000000000${String(Math.floor(Math.random() * 90) + 10)}`;
  db.prepare(
    "INSERT OR REPLACE INTO thread_sandboxes (thread_id, provider_id, sandbox_id, link_id, state, isolated, inbound, last_active_at, created_at, secret_key, closed, fresh) VALUES (?, ?, ?, ?, ?, 1, 'default', ?, ?, ?, 0, 0)",
  ).run(thread, provider, sandbox, link, state, at, at, `sandbox_thread:${thread}`);
  db.close();
}

const VIEWS = [
  ["desktop", 1440, 900, false],
  ["tablet", 834, 1194, true],
  ["phone", 390, 844, true],
];

let failed = 0;
const results = [];
const check = (what, ok, got) => {
  console.log(`${ok ? "ok" : "FAIL"} ${what}${got === undefined ? "" : `: ${J(got)}`}`);
  results.push({ what, ok: !!ok, got });
  if (!ok) failed++;
};

async function shoot(app, name) {
  await wait(400);
  const { data } = await app.send("Page.captureScreenshot", { format: "png", captureBeyondViewport: false });
  writeFileSync(join(out, `${name}.png`), Buffer.from(data, "base64"));
  console.log(`shot ${name}`);
}
async function mode(app, m) {
  await app.run(`(() => { document.documentElement.dataset.mode = ${J(m)}; document.querySelectorAll('.scr').forEach((s) => (s.dataset.mode = ${J(m)})); return true; })()`);
  await wait(250);
}
async function openSettings(app, ...path) {
  await app.run(`__pill.go({ project: null, screen: { kind: "settings-page", area: "places", path: ${J(path)} } })`);
  await app.until(`!!document.querySelector('.us-page #us-t')?.textContent`, 15_000);
}
const row = (name) => `[...document.querySelectorAll('.us-page .us-rows > li')].find((li) => li.querySelector('.us-row-n')?.textContent.trim() === ${J(name)})`;
const rowValue = (app, name) => app.run(`(${row(name)})?.querySelector('.us-row-v')?.textContent.trim() ?? ''`);
const ACTIVE = `document.querySelector('.us-page section.us-sec[data-sec-name="Active"]')`;

/** The Active section's geometry, measured in the page. */
const MEASURE = `(() => {
  const sec = ${ACTIVE};
  if (!sec) return null;
  const r = (e) => e && e.getBoundingClientRect();
  const head = r(sec.querySelector('.us-sec-h'));
  const bar = sec.querySelector('.sbxf');
  const search = bar?.querySelector('.fld.srch');
  const select = bar?.querySelector('.sel select');
  const pager = sec.querySelector('.ppg');
  const presses = pager ? [...pager.querySelectorAll('.ppn, .ppi')].filter((e) => e.getClientRects().length) : [];
  const tops = presses.map((e) => Math.round(r(e).top));
  const cells = [];
  for (const tr of sec.querySelectorAll('table.us-table tbody tr')) {
    const kids = [...tr.children].filter((c) => !c.classList.contains('end'));
    const b = tr.querySelector('th .us-table-b');
    cells.push({
      name: b?.textContent.trim(),
      over: kids.slice(0, -1).some((c, i) => r(c).right > r(kids[i + 1]).left + 0.5),
      past: b ? r(b).right > r(kids[0]).right + 0.5 : false,
      cut: b ? b.scrollWidth > b.clientWidth : false,
      ellipsis: b ? getComputedStyle(b).textOverflow : '',
      title: b?.title ?? '',
    });
  }
  const pri = document.querySelector('.us-page .us-rows > li:has(select)');
  // The choice as drawn: its pill, or on the phone (where the whole row is the control, the native select laid over
  // the row on purpose: Form.tsx LChoice) the choice in words.
  const shownV = pri?.querySelector('.us-pick-v');
  const priSel = shownV && shownV.getClientRects().length && getComputedStyle(shownV).display !== 'none' ? shownV : pri?.querySelector('select');
  return {
    docOver: document.documentElement.scrollWidth - innerWidth,
    clearance: head && bar ? Math.round(r(bar).top - head.bottom) : null,
    searchH: search ? Math.round(r(search).height) : null,
    selectH: select ? Math.round(r(select).height) : null,
    pagerShown: !!pager,
    pagerH: pager ? Math.round(r(pager).height) : null,
    pagerRows: new Set(tops).size,
    pressMin: presses.length ? Math.min(...presses.map((e) => Math.round(Math.min(r(e).height, r(e).width)))) : null,
    pagerDisplay: pager ? getComputedStyle(pager).display : '',
    cells,
    priTop: pri && priSel ? Math.round(r(priSel).top - r(pri).top) : null,
    priBottom: pri && priSel ? Math.round(r(pri).bottom - r(priSel).bottom) : null,
    text: document.querySelector('.us-page').textContent,
    activeText: sec.textContent,
    note: sec.querySelector('.us-sec-note')?.textContent.trim() ?? '',
    noteParts: [...sec.querySelectorAll('.us-sec-note .sbx-part')].map((e) => e.textContent.trim()),
    // The phone's rows: each name on one line (cut with an ellipsis, never wrapped).
    rowNames: [...sec.querySelectorAll('.us-rows > li .us-row-n')].map((n) => ({ name: n.textContent.trim(), h: Math.round(r(n).height), ws: getComputedStyle(n).whiteSpace, to: getComputedStyle(n).textOverflow })),
    pageOf: pager?.querySelector('.ppc')?.textContent.trim() ?? '',
  };
})()`;

/** Every scroller back at its top: a page's head in sight, as a person lands on it. */
const TOP = `(() => { for (const e of [document.scrollingElement, ...document.querySelectorAll('*')]) if (e && e.scrollTop) e.scrollTop = 0; return true; })()`;

/** The pager's geometry alone (a long list's, on a middle page). */
const PAGER = `(() => {
  const pager = ${ACTIVE}?.querySelector('.ppg');
  if (!pager) return null;
  const r = (e) => e.getBoundingClientRect();
  const shown = [...pager.querySelectorAll('.ppn, .ppi, .ppe, .ppc, :scope > .q')].filter((e) => e.getClientRects().length && getComputedStyle(e).display !== 'none');
  const presses = shown.filter((e) => e.matches('.ppn, .ppi'));
  return {
    h: Math.round(r(pager).height),
    rows: new Set(shown.map((e) => Math.round(r(e).top + r(e).height / 2))).size,
    right: Math.round(Math.max(...shown.map((e) => r(e).right))),
    pagerRight: Math.round(r(pager).right),
    pressMin: presses.length ? Math.min(...presses.map((e) => Math.round(Math.min(r(e).height, r(e).width)))) : null,
    pageOf: pager.querySelector('.ppc')?.textContent.trim() ?? '',
    current: pager.querySelector('.ppi[aria-current="page"]')?.textContent.trim() ?? '',
    words: shown.map((e) => e.textContent.trim()).join(' | '),
  };
})()`;

const dir = mkdtempSync(join(tmpdir(), "pill-sbx-active-"));
const plugin = join(dir, "cloud", "pill-sandbox-mock");
mkdirSync(dirname(plugin), { recursive: true });
writeFileSync(plugin, PLUGIN);
chmodSync(plugin, 0o755);
// A long list on a provider of its own: 250 sandboxes, 25 pages.
const big = join(dir, "big", "pill-sandbox-big");
mkdirSync(dirname(big), { recursive: true });
writeFileSync(big, PLUGIN);
chmodSync(big, 0o755);
writeFileSync(join(dirname(big), "items.json"), J({ sandboxes: Array.from({ length: 250 }, (_, i) => ({ id: `bx_big${String(i + 1).padStart(3, "0")}`, name: `batch-${String(i + 1).padStart(3, "0")}`, vcpu: 2, mem_gb: 4 })), next: null }));
writeFileSync(join(dirname(big), "count.json"), J({ active: 250 }));
writeFileSync(join(dirname(big), "warm.json"), J({ bases: [], next: null }));
const jobs = join(dir, "jobs", "pill-sandbox-jobs");
mkdirSync(dirname(jobs), { recursive: true });
writeFileSync(jobs, JOBS);
chmodSync(jobs, 0o755);

for (const [view, width, height, finger] of VIEWS) {
  const app = await openApp({ width, height, hover: !finger, scale: 1 });
  try {
    await app.send("Emulation.setDeviceMetricsOverride", { width, height, deviceScaleFactor: 0, mobile: finger });
    if (finger) await app.send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 5 });
    for (const [name, path] of [["Mock Cloud", plugin], ["Job Pool", jobs], ["Big Pool", big]]) {
      const added = cmd(app.hub, "sandbox_provider.add", { kind: "custom", name, plugin: path });
      if (added.ok !== true) throw new Error(`${name} not added: ${J(added)}`);
    }
    const cloud = rows(app.hub, "workspace")[0].sandbox_providers.find((p) => p.name === "Mock Cloud");
    const project = madeId(cmd(app.hub, "project.create", { name: "Launch site" }));
    const T = TITLES.map((title) => madeId(cmd(app.hub, "thread.create", { title, harness: "claude-code", project })));
    if (!project || T.some((t) => !t)) throw new Error(`seed: ${J({ project, T })}`);
    const now = Date.now();
    // Heavy jobs' sandboxes: Job rows the record took (their sandbox could not be made here, so each failed), noted in
    // the hub's ledger as a running job's sandbox is.
    const jobIds = COMMANDS.map((command) => madeId(cmd(app.hub, "job.start", { thread: T[5], command, sandbox: { provider: cloud.id } })));
    check(`${view} job rows made`, jobIds.every(Boolean), jobIds);
    const ledger = jobIds.map((job, i) => ({ provider: cloud.id, sandbox: `bx_job${i + 1}`, job })).filter((l) => l.job);
    writeFileSync(join(app.hub, "sandbox-jobs.json"), J(ledger));
    const size = (i) => ({ vcpu: [2, 4, 8][i % 3], mem_gb: [4, 8, 16][i % 3], image: "ubuntu-24.04", up_s: 300 + i * 420 });
    const items = [
      { id: "bx_t0", name: `pill-${T[0]}`, ...size(0) },
      { id: "bx_t1", name: `pill-${T[1]}`, ...size(1) },
      { id: "bx_job1", name: `pill-${T[5]}`, ...size(2) },
      { id: "bx_job2", name: `pill-${T[5]}`, ...size(1) },
      { id: "bx_n1", name: `pill-${T[4]}`, ...size(0) },
      { id: "bx_nb", name: "nightly-build", ...size(2) },
      ...Array.from({ length: 6 }, (_, i) => ({ id: `bx_${String.fromCharCode(97 + i)}${i}x`, ...size(i) })),
    ];
    writeFileSync(join(dirname(plugin), "items.json"), J({ sandboxes: items, next: null }));
    writeFileSync(join(dirname(plugin), "count.json"), J({ active: items.length }));
    writeFileSync(join(dirname(plugin), "warm.json"), J({ bases: [{ name: "node-24", state: "ready", gb: 3.5, saved_at: now - 5_000 }], next: null }));
    bind(app.hub, T[0], cloud.id, "bx_t0", "running", now - 5_000);
    bind(app.hub, T[1], cloud.id, "bx_t1", "running", now - 120_000);
    bind(app.hub, T[2], cloud.id, "bx_t2", "sleeping", now - 3_600_000);
    bind(app.hub, T[3], cloud.id, "bx_t3", "creating", now - 30_000);

    await openSettings(app, "sandboxes", cloud.id);
    await app.until(`document.querySelector('.us-page #us-t')?.textContent === 'Mock Cloud'`, 20_000);
    const tableOrRows = `(${ACTIVE}?.querySelectorAll('table.us-table tbody tr, .us-rows > li').length ?? 0)`;
    await app.until(`${tableOrRows} === 10`, 30_000);
    await app.until(`!!${ACTIVE}?.querySelector('.ppg')`, 10_000);

    for (const m of ["ink", "paper"]) {
      await mode(app, m);
      const g = await app.run(MEASURE);
      const tag = `${view} ${m}`;
      check(`${tag} nothing past the screen`, g.docOver <= 1, g.docOver);
      check(`${tag} 10px or more from Active's hairline to the search`, g.clearance >= 10, g.clearance);
      check(`${tag} the pager shown, one row`, g.pagerShown && g.pagerRows === 1 && g.pagerDisplay === "flex", { rows: g.pagerRows, display: g.pagerDisplay, h: g.pagerH });
      check(`${tag} the pager no taller than its presses`, g.pagerH <= (finger ? 44 : 32) + 12 + 2, g.pagerH);
      check(`${tag} search and project filter one height`, g.selectH === null || Math.abs(g.searchH - g.selectH) <= 1, [g.searchH, g.selectH]);
      if (finger) {
        check(`${tag} pager presses 44 or more`, g.pressMin >= 44, g.pressMin);
        check(`${tag} search 44 tall`, g.searchH >= 44, g.searchH);
      }
      // A mouse's rows are settings-lineless.css's @media (pointer: fine) padding-block: 7px; a finger keeps the kit's 8.
      const priMin = finger ? 8 : 7;
      check(`${tag} Priority clear of its row's ${finger ? "hairlines" : "edges"} (${priMin}px)`, g.priTop === null || (g.priTop >= priMin && g.priBottom >= priMin), [g.priTop, g.priBottom]);
      check(`${tag} no "now ago"`, !/now ago/.test(g.text));
      check(`${tag} no raw id in Active`, !IDS.test(g.activeText), (g.activeText.match(IDS) ?? [])[0]);
      // A phone's rows part their facts with one (design-system-and-ux §1); a table has its columns.
      if (view !== "phone") check(`${tag} no mid-dot anywhere on the page`, !/·/.test(g.text), (g.text.match(/.{0,20}·.{0,20}/) ?? [])[0]);
      // N-1: what the provider lists as running, then those neither a thread's nor a job's, apart (no mid-dot).
      check(`${tag} Active says how many run and how many are outside Pill`, g.note === "12 running, 7 outside Pill" && J(g.noteParts) === J(["12 running", "7 outside Pill"]), [g.note, g.noteParts]);
      if (finger) check(`${tag} a finger's pager says the page it is on`, g.pageOf === "Page 1 of 2", g.pageOf);
      if (view === "phone") {
        check(`${tag} each row's name on one line, cut with an ellipsis`, g.rowNames.length === 10 && g.rowNames.every((n) => n.h <= 24 && n.ws === "nowrap" && n.to === "ellipsis"), g.rowNames.filter((n) => n.h > 24 || n.ws !== "nowrap"));
      }
      if (view !== "phone") {
        check(`${tag} no cell over the next`, g.cells.every((c) => !c.over && !c.past), g.cells.filter((c) => c.over || c.past));
        check(`${tag} a long name cut with an ellipsis, whole on hover`, g.cells.some((c) => c.cut && c.ellipsis === "ellipsis" && c.title === c.name), g.cells.filter((c) => c.cut));
        if (m === "ink") {
          const names = g.cells.map((c) => c.name);
          console.log(`${view} names: ${J(names)}`);
          check(`${view} threads by title, jobs by command`, names.includes(TITLES[0]) && names.includes(TITLES[1]) && names.some((n) => /^cargo nextest run/.test(n)) && names.includes(TITLES[4]) && names.includes("nightly-build"), names);
          const heads = await app.run(`[...${ACTIVE}.querySelectorAll('thead th')].map((t) => t.textContent.trim())`);
          check(`${view} columns`, J(heads) === J(["Name", "Type", "State", "CPU", "RAM"]), heads);
        }
      }
      await app.run(TOP);
      await shoot(app, `${view}-${m}-provider`);
      await app.run(`${ACTIVE}.scrollIntoView({ block: 'start' }); true`);
      await shoot(app, `${view}-${m}-active`);
      await app.run(`${ACTIVE}.querySelector('.ppg').scrollIntoView({ block: 'center' }); true`);
      await shoot(app, `${view}-${m}-pager`);
      // Page 2: the one starting and the one asleep, after every running one.
      await app.run(`[...${ACTIVE}.querySelectorAll('.ppg .ppn')].at(-1).click(); true`);
      await app.until(`/Sleeping/.test(${ACTIVE}?.textContent ?? '') && /Starting/.test(${ACTIVE}?.textContent ?? '')`, 15_000);
      check(`${tag} page 2 holds the starting and the sleeping, after the running`, true);
      await app.run(`${ACTIVE}.scrollIntoView({ block: 'start' }); true`);
      await shoot(app, `${view}-${m}-active-p2`);
      await app.run(`[...${ACTIVE}.querySelectorAll('.ppg .ppn')][0].click(); true`);
      await app.until(`${tableOrRows} === 10 && !/Sleeping/.test(${ACTIVE}?.textContent ?? '')`, 15_000);
    }

    // A thread's sandbox's page: every fact the table left out.
    const open = async (label) => {
      await app.run(`(() => { const s = ${ACTIVE}; const b = [...s.querySelectorAll('th .us-table-b, .us-rows > li button.us-row')].find((b) => (b.querySelector('.us-row-n') ?? b).textContent.trim().startsWith(${J(label)})); b.click(); return true; })()`);
      await app.until(`document.querySelector('.us-page #us-t')?.textContent.startsWith(${J(label)})`, 15_000);
      await app.until(`!!(${row("State")})?.querySelector('.us-row-v')?.textContent.trim()`, 15_000);
      await wait(300);
    };
    await open(TITLES[0]);
    const facts = {};
    for (const k of ["State", "Type", "Project", "Image", "Up", "Last active", "CPU", "RAM"]) facts[k] = await rowValue(app, k);
    facts.Thread = await app.run(`(${row("Thread")})?.querySelector('.sbxt')?.textContent.trim() ?? ''`);
    const LINK = `(() => { const li = (${row("Thread")}); const a = li?.querySelector('.sbxt'); const j = (${row("Job")}) ?? (${row("Type")}); if (!a) return null; const cs = getComputedStyle(a); a.scrollIntoView({ block: 'center' }); const ar = a.getBoundingClientRect(); const cx = (ar.left + ar.right) / 2; const hits = (y) => { const e = document.elementFromPoint(cx, y); return !!e && (e === a || a.contains(e)); }; return { h: Math.round(ar.height), row: Math.round(li.getBoundingClientRect().height), other: j ? Math.round(j.getBoundingClientRect().height) : null, ws: cs.whiteSpace, to: cs.textOverflow, cut: a.scrollWidth > a.clientWidth, right: Math.round(ar.right), edge: Math.round(li.getBoundingClientRect().right), hitTop: hits(ar.top + 2), hitBottom: hits(ar.bottom - 2), over: document.documentElement.scrollWidth - innerWidth }; })()`;
    const link = await app.run(LINK);
    check(`${view} a thread's link on one line, its row as tall as the next`, link && link.ws === "nowrap" && link.to === "ellipsis" && link.right <= link.edge + 1 && Math.abs(link.row - link.other) <= 1 && (!finger || link.h >= 44), link);
    check(`${view} a thread's link takes a press over its whole height, nothing past the screen`, link && link.hitTop && link.hitBottom && link.over <= 1, link);
    check(`${view} a thread's page says every fact`, facts.Type === "Thread" && facts.Project === "Launch site" && facts.Image === "ubuntu-24.04" && !!facts.Up && facts["Last active"] === "Just now" && !!facts.CPU && !!facts.RAM && facts.Thread === TITLES[0], facts);
    for (const m of ["ink", "paper"]) {
      await mode(app, m);
      check(`${view} ${m} sandbox page nothing past the screen`, (await app.run(`document.documentElement.scrollWidth - innerWidth`)) <= 1);
      await shoot(app, `${view}-${m}-sandbox-thread`);
    }
    await openSettings(app, "sandboxes", cloud.id);
    await app.until(`${tableOrRows} === 10`, 30_000);
    await open("cargo nextest run");
    const job = { Type: await rowValue(app, "Type"), Job: await rowValue(app, "Job"), "Last active": await rowValue(app, "Last active"), Thread: await app.run(`(${row("Thread")})?.querySelector('.sbxt')?.textContent.trim() ?? ''`) };
    check(`${view} a job's page says its command, its thread and its last use`, job.Type === "Job" && /^cargo nextest run -p pill-hub sandboxes$/.test(job.Job) && job.Thread === TITLES[5] && /^(Just now|\d+ min ago)$/.test(job["Last active"]), job);
    const jobLink = await app.run(LINK);
    check(`${view} the job's thread link on one line, its row as tall as the Job row`, jobLink && jobLink.ws === "nowrap" && jobLink.to === "ellipsis" && jobLink.right <= jobLink.edge + 1 && Math.abs(jobLink.row - jobLink.other) <= 1 && (!finger || jobLink.h >= 44), jobLink);
    check(`${view} the job's thread link takes a press over its whole height, its words still cut, nothing past the screen`, jobLink && jobLink.hitTop && jobLink.hitBottom && (!finger || jobLink.cut) && jobLink.over <= 1, jobLink);
    for (const m of ["ink", "paper"]) {
      await mode(app, m);
      check(`${view} ${m} job page nothing past the screen`, (await app.run(`document.documentElement.scrollWidth - innerWidth`)) <= 1);
      await shoot(app, `${view}-${m}-sandbox-job`);
    }

    // A long list (25 pages): its pager stays one row on a middle page, on every frame.
    const bigId = rows(app.hub, "workspace")[0].sandbox_providers.find((p) => p.name === "Big Pool").id;
    await openSettings(app, "sandboxes", bigId);
    await app.until(`document.querySelector('.us-page #us-t')?.textContent === 'Big Pool'`, 20_000);
    await app.until(`${tableOrRows} === 10 && !!${ACTIVE}?.querySelector('.ppg .ppc')`, 30_000);
    for (let k = 2; k <= 12; k++) {
      await app.run(`[...${ACTIVE}.querySelectorAll('.ppg .ppn')].at(-1).click(); true`);
      await app.until(`${ACTIVE}?.querySelector('.ppg .ppc')?.textContent.trim() === ${J(`Page ${k} of 25`)} && ${tableOrRows} === 10`, 15_000);
    }
    for (const m of ["ink", "paper"]) {
      await mode(app, m);
      const pg = await app.run(PAGER);
      check(`${view} ${m} page 12 of 25: the pager one row, inside its column`, pg && pg.rows === 1 && pg.h <= (finger ? 44 : 32) + 12 + 2 && pg.right <= pg.pagerRight + 1 && (!finger || pg.pressMin >= 44), pg);
      if (finger) check(`${view} ${m} a finger's pager: where it stands, Previous and Next`, pg.pageOf === "Page 12 of 25" && pg.words === "Page 12 of 25 | Previous | Next", pg);
      else check(`${view} ${m} the page shown is pressed in`, pg.current === "12", pg);
      await app.run(`${ACTIVE}.querySelector('.ppg').scrollIntoView({ block: 'center' }); true`);
      await shoot(app, `${view}-${m}-pager-many`);
    }
  } catch (e) {
    failed++;
    console.log(`FAIL ${view}: ${String(e.stack || e.message).slice(0, 600)}`);
  } finally {
    await app.close();
  }
}
writeFileSync(join(out, "checks.json"), J(results, null, 1));
console.log(failed ? `${failed} failed` : "all ok");
process.exit(failed ? 1 : 0);
