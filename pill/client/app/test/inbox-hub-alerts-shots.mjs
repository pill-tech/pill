// Pictures of the Inbox's Notices with the hub's own alerts in the workspace (#27057), for looking at by eye (UI Quality
// Gate L3), and a check that no phantom "Load more" is drawn. Seeded with 130 of the hub's own operational alerts
// (`Actor::Hub`, not `for_member`), newer than 3 notices an agent posted in Cobalt. The command line cannot post as the
// hub (its demo seat raises a payment ask alone), so each alert is one the record writes itself: a resource with a
// stock running low (`resource.add` with `stock: {amount: 2, low: 1}`, then a thread's `resource.take` of 1), which
// posts "<name> is running low" under `resource-low:<id>` as the hub, the workspace's (Home's). The device starts
// cold (its copy let go), so it takes the working set: the hub's alerts are never in it and never counted in a page
// of notices (`notice_listed`, the app's `listedNotice`), so the Inbox draws `Notices 3` and no "Load more" (before
// #27057: `Load more · 130`, and a press that loaded nothing it lists). Desktop 1440x900, tablet 834x1194 and
// 1194x834 and phone 390x844 (touch,
// coarse pointer), Ink (dark) and Paper (light), at Home's Inbox (every place) and Cobalt's. Each picture's facts (the
// Notices count, the rows drawn, any Load more and its words) go to `facts.json`; it exits 1 if a Load more is drawn
// in the Notices, or the count is not the agent's notices alone.
// CHROME=… node test/inbox-hub-alerts-shots.mjs <folder>

import { mkdirSync, writeFileSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { execFileSync } from "node:child_process";
import { fileURLToPath } from "node:url";
import { openApp } from "./browser.mjs";
import { reloadCold } from "./cold-device.mjs";

const HUB = resolve(dirname(fileURLToPath(import.meta.url)), "../../../target/release/pill-hub");
const J = JSON.stringify;
const cmd = (hub, name, args, as = []) => {
  try {
    return JSON.parse(execFileSync(HUB, ["cmd", name, J(args), ...as, "--data", hub], { stdio: ["ignore", "pipe", "pipe"], timeout: 20_000 }).toString());
  } catch (e) {
    // What the hub said: its refusal is on stderr (or stdout, as JSON), never only "Command failed".
    throw new Error(`${name} ${as.join(" ")}: ${String(e.stderr ?? "").trim().slice(0, 400)} ${String(e.stdout ?? "").trim().slice(0, 400)}`);
  }
};
const rows = (hub, kind) => JSON.parse(execFileSync(HUB, ["get", "rows", J({ kind }), "--data", hub]).toString()).result.map((r) => r.row);
const made = (out) => out?.result?.output?.row?.id ?? out?.output?.row?.id ?? null;
const out = resolve(process.argv[2] ?? "shots/inbox-hub-alerts");
mkdirSync(out, { recursive: true });
const notes = [];
const facts = [];
const wait = (ms = 600) => new Promise((r) => setTimeout(r, ms));
const DEVICES = { desktop: [1440, 900], tablet: [834, 1194], "tablet-wide": [1194, 834], phone: [390, 844] };
const devices = (process.env.SHOT_DEVICES ?? Object.keys(DEVICES).join(",")).split(",");

const ALERTS = 130;
const AGENT = 3;

function seed(hub) {
  const cobalt = rows(hub, "project").find((p) => p.name === "Cobalt")?.id;
  const poster = made(cmd(hub, "thread.create", { project: cobalt, title: "Juniper exports", harness: "claude-code" }));
  for (let i = 0; i < AGENT; i++) cmd(hub, "notice.post", { project: cobalt, thread: poster, text: `Juniper export ${i + 1} is ready for a look`, key: `juniper-${i}` }, ["--as-thread-id", poster]);
  // The taker: a thread of no project (a workspace resource reaches it).
  const taker = made(cmd(hub, "thread.create", { title: "Supply runs", harness: "claude-code" }));
  for (let i = 0; i < ALERTS; i++) {
    const resource = made(cmd(hub, "resource.add", { name: `Sandbox credits ${String(i + 1).padStart(3, "0")}`, at_once: 5, stock: { amount: 2, unit: "credits", low: 1 } }));
    cmd(hub, "resource.take", { resource, by: { kind: "thread", thread: taker }, amount: 1 });
  }
  const every = rows(hub, "notice");
  const all = every.filter((n) => !n.past);
  // As the app's `listedNotice`: not past, and anyone's but the hub's, or the hub's for the member.
  const listed = all.filter((n) => n.from?.kind !== "hub" || n.for_member === true);
  const ours = all.filter((n) => /^Sandbox credits \d+ is running low$/.test(String(n.text)));
  notes.push(`seed: ${every.length} notices held by the hub, ${all.length} not past, ${listed.length} listed, ${ours.length} of the hub's seeded alerts`);
  if (ours.length !== ALERTS || ours.some((n) => n.from?.kind !== "hub" || n.for_member === true)) throw new Error(`seeded ${ours.length} hub alerts, not ${ALERTS}, or some not the hub's operational alerts: ${J(ours.slice(0, 2))}`);
  // A notice's place as the Inbox files it: its own project, else that of the thread that posted it.
  const threadProject = new Map(rows(hub, "thread").map((t) => [t.id, t.project ?? null]));
  const placeOf = (n) => n.project ?? threadProject.get(n.from?.thread) ?? null;
  return { cobalt, listed: listed.length, cobaltListed: listed.filter((n) => placeOf(n) === cobalt).length };
}

/** What a picture shows of the Notices: their count, the rows drawn, and any Load more with its words. */
const factsOf = `(() => {
  const vis = (e) => { const r = e.getBoundingClientRect(); return r.width > 0 && r.height > 0; };
  const group = [...document.querySelectorAll('[data-group]')].find((g) => vis(g) && /notice/i.test(g.dataset.group)) ?? document.querySelector('.mbi');
  const more = group ? [...group.querySelectorAll('button')].filter((e) => vis(e) && /^Load more/.test(e.textContent.trim())).map((e) => e.textContent.trim()) : [];
  const count = document.querySelector('#g-notices-h .q')?.textContent?.trim() ?? null;
  const tab = [...document.querySelectorAll('.mbi [role=tab]')].map((t) => t.getAttribute('aria-label') ?? t.textContent.trim());
  const doc = document.documentElement;
  return { count, tab, rows: document.querySelectorAll('[data-notice-id]').length, more, overflowX: doc.scrollWidth > doc.clientWidth + 1, ws: !!window.__pill?.the?.().workingSetActive };
})()`;

let failed = false;
for (const device of devices) {
  const [width, height] = DEVICES[device];
  const app = await openApp({ width, height });
  const touch = device !== "desktop";
  try {
    const s = seed(app.hub);
    if (touch) await app.send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 5 });
    // Start cold: the copy this device kept is let go, so the hub sends it the working set, not every row.
    await reloadCold(app);
    await app.until(`!!window.__pill?.the?.().status?.caughtUp`, 30_000);
    notes.push(`${device}: workingSetActive=${await app.run(`window.__pill.the().workingSetActive`)}`);
    for (const [scope, project, want] of [["home", null, s.listed], ["cobalt", s.cobalt, s.cobaltListed]]) {
      await app.run(`__pill.go({ project: ${J(project)}, screen: { kind: "needs" } })`);
      await wait(2500);
      await app.run(`(() => { const tab = [...document.querySelectorAll('.mbi [role=tab]')].find((t) => /Notices/.test(t.textContent)); tab?.click(); return !!tab; })()`);
      await wait(800);
      for (const mode of ["ink", "paper"]) {
        await app.run(`(() => { const s = document.querySelector('.scr.app'); if (s) s.dataset.mode = ${J(mode)}; document.documentElement.dataset.mode = ${J(mode)}; })()`);
        await wait(400);
        const file = join(out, `inbox-hub-alerts-${device}-${scope}-${mode}.png`);
        await app.shot(file);
        const f = { device, scope, mode, want, ...(await app.run(factsOf)) };
        facts.push(f);
        const counted = f.count !== null ? Number(f.count) : Number((f.tab.find((t) => /Notices/.test(t)) ?? "").match(/\d+/)?.[0] ?? NaN);
        if (f.more.length > 0 || counted !== want) {
          failed = true;
          notes.push(`${device} ${scope} ${mode}: FAIL count=${counted} want=${want} more=${J(f.more)}`);
        }
      }
    }
  } catch (e) {
    failed = true;
    notes.push(`${device}: ${String(e.message ?? e).slice(0, 400)}`);
  } finally {
    await app.close();
  }
}
writeFileSync(join(out, "facts.json"), J({ facts, notes }, null, 1));
console.log(J({ shots: facts.length, failed, notes }));
process.exit(failed ? 1 : 0);
