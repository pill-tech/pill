// Pictures for the 4-layer UI gate: the Deliverables screen as a hub that pages it lists it (every project's, one
// project's over its days, a kind chosen, no match, and what could not be read), and the offline bar on New discussion
// and on an ordinary thread, on a desktop, a tablet and a phone, Dark and Light, and a tablet on its side. Not a test.
// The real app on a hub, over the realistic workspace: names of every length, from many projects and threads, delivered
// over two months (their times are set in the demo's own record, since the hub stamps each as it is made).
//
//   CHROME=… node test/deliverables-paged-shots.mjs <folder>

import { mkdirSync } from "node:fs";
import { join, resolve } from "node:path";
import { DatabaseSync } from "node:sqlite";
import { openApp } from "./browser.mjs";
import { cmd, registerKept, rows, workbook } from "./deliverables-seed.mjs";

const J = JSON.stringify;
const out = resolve(process.argv[2] ?? "deliverables-paged-shots");
mkdirSync(out, { recursive: true });
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const [MIN, HOUR, DAY] = [60_000, 3_600_000, 86_400_000];
process.env.PILL_DEMO_HUB_ENV = J({ PILL_HUB_REDPILL: "1" });

const XLSX = "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet";
const PNG = Buffer.from("iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNk+M9QDwADhgGAWjR9awAAAABJRU5ErkJggg==", "base64");
const text = (name, mime = "text/markdown") => ({ name, mime, bytes: Buffer.from(`${name}\n`) });
/** What was delivered, newest first: a page (`kind`, `revs`) or a file (`mime`, `bytes`). */
const NEWEST = [
  { title: "Invoice layout, three samples side by side", kind: "html", revs: 4 },
  { name: "Q4 usage by region.xlsx", mime: XLSX, bytes: workbook([["Region", "Usage"], ["Gulf", 40000]]) },
  { title: "Dunning emails for a failed card: first notice, reminder and last notice, with subject lines", revs: 3 },
  text("cursor-pagination.diff", "text/plain"),
  { title: "Purge latency: why some edges take a minute" },
  { name: "Onboarding checklist, empty state.png", mime: "image/png", bytes: PNG },
  { title: "Partner sandbox guide", revs: 2 },
  text("incident-timeline-2026-12.csv", "text/csv"),
  { title: "Identity checks under two minutes: what the last forty failed uploads had in common, by device and file type", revs: 6 },
  { title: "Release readiness board", kind: "html" },
  text("backup-restore-runbook.md"),
];
const TOPICS = ["Credit notes", "Tax rates", "Usage metering", "Spacing scale", "Alert routing", "Rate limits", "Warehouse loads", "Edge failover", "Document uploads", "Partner keys", "Trial length", "On-call handover"];
const FORMS = ["summary", "decision note", "test plan", "comparison", "risk review", "rollout plan", "weekly status", "open questions", "interview notes", "draft announcement"];

/** Everything delivered, made in the realistic workspace and set back over two months; the busiest project's id. */
function deliver(hub) {
  const threads = rows(hub, "thread").filter((t) => t.project && t.title && t.state !== "archived");
  const byProject = new Map();
  for (const t of threads) byProject.set(t.project, [...(byProject.get(t.project) ?? []), t]);
  const places = [...byProject.entries()].sort((a, b) => b[1].length - a[1].length || (a[0] < b[0] ? -1 : 1));
  const all = [...NEWEST, ...FORMS.flatMap((form, f) => TOPICS.map((topic, t) => ({ title: `${topic}: ${form}`, revs: (f + t) % 5 === 0 ? 2 : 1 })))];
  const now = Date.now();
  const db = new DatabaseSync(join(hub, "record.db"));
  db.exec("PRAGMA busy_timeout = 10000");
  // What the workspace came with was all stamped as the demo started: set back past the rest.
  for (const { id, n } of db.prepare("SELECT id, row_number() OVER (ORDER BY id) AS n FROM r_page").all()) db.prepare("UPDATE r_page SET body = json_set(body, '$.versions[#-1].at', ?) WHERE id = ?").run(BigInt(now - 80 * DAY - Number(n) * HOUR), id);
  for (const { id, n } of db.prepare("SELECT id, row_number() OVER (ORDER BY id) AS n FROM r_deliverable").all()) {
    const at = BigInt(now - 78 * DAY - Number(n) * HOUR);
    db.prepare("UPDATE r_deliverable SET updated_at = ?, body = json_set(body, '$.updated_at', ?) WHERE id = ?").run(at, at, id);
  }
  // Four of five are the busiest project's, so its own list runs over a page too.
  all.forEach((d, i) => {
    const [project, own] = i % 5 ? places[0] : places[1 + (i / 5) % (places.length - 1)];
    const thread = own[i % own.length].id;
    // As whole numbers: a plain one is bound as a float, which the hub reads as no time at all.
    const at = BigInt(now - Math.round(i < 5 ? 4 * MIN + i * 47 * MIN : i < 24 ? DAY + (i - 5) * 6.6 * HOUR : 7 * DAY + (i - 24) * 13 * HOUR));
    if (d.title) {
      const made = cmd(hub, "page.create", { project, thread, title: d.title, kind: d.kind ?? "markdown", content: d.kind === "html" ? `<h1>${d.title}</h1>` : `# ${d.title}\n` });
      const page = J(made).match(/"(pag_[0-9A-HJKMNP-TV-Z]{26})"/)[1];
      for (let n = 1; n < (d.revs ?? 1); n++) cmd(hub, "page.add_version", { page, content: `# ${d.title}\n\nRevision ${n + 1}\n` });
      db.prepare("UPDATE r_page SET body = json_set(body, '$.versions[#-1].at', ?) WHERE id = ?").run(at, page);
    } else {
      const id = registerKept(hub, { project, thread, name: d.name, mime: d.mime, bytes: d.bytes });
      db.prepare("UPDATE r_deliverable SET updated_at = ?, body = json_set(body, '$.updated_at', ?) WHERE id = ?").run(at, at, id);
    }
  });
  db.close();
  return { project: places[0][0], thread: (places[0][1].find((t) => t.title !== "Project setup") ?? places[0][1][0]).id };
}

const DEVICES = [
  ["desktop", 1440, 900, false],
  ["tablet", 834, 1194, true],
  ["phone", 390, 844, true],
  ["tablet-wide", 1194, 834, true],
];
const only = process.env.SHOT_DEVICES?.split(",");
for (const [device, width, height, finger] of DEVICES.filter(([name]) => !only || only.includes(name))) {
  const app = await openApp({ width, height, hover: !finger, realistic: true });
  try {
    if (finger) {
      await app.send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 5 });
      await app.send("Emulation.setEmulatedMedia", { features: [{ name: "hover", value: "none" }, { name: "any-hover", value: "none" }, { name: "pointer", value: "coarse" }, { name: "any-pointer", value: "coarse" }] });
    }
    // Mid-afternoon where it is read, whenever it is taken, so Today holds more than a minute of rows.
    const ahead = Math.max(-12, Math.min(14, 15 - new Date().getUTCHours()));
    await app.send("Emulation.setTimezoneOverride", { timezoneId: ahead === 0 ? "Etc/GMT" : `Etc/GMT${ahead > 0 ? "-" : "+"}${Math.abs(ahead)}` });
    for (let i = 0; i < 90 && !/realistic: settled/.test(app.demoLog()); i++) await sleep(1000);
    const { project, thread } = deliver(app.hub);
    for (const mode of ["dark", "light"]) {
      await app.run(`(localStorage.setItem("pill.theme", ${J(mode)}), localStorage.setItem("pill.deliverables.view", "list"), location.reload(), true)`).catch(() => {});
      await sleep(1500);
      await app.until(`window.__pill?.the?.().status.caughtUp`, 60_000);
      const shot = async (what) => {
        await app.run(`__pill.toasts.dismissAll().then(() => true)`);
        await sleep(700);
        await app.shot(join(out, `${what}-${device}-${mode}.png`));
        console.log(`SHOT ${what}-${device}-${mode}`);
      };
      const go = (project, screen) => app.run(`(__pill.go({ project: ${J(project)}, screen: ${J(screen)} }), true)`);
      const deliverables = async (project) => {
        await go(project, { kind: "none" });
        await sleep(300);
        await go(project, { kind: "deliverables" });
        await app.until(`document.querySelectorAll('.dlx .dlx-r').length === 100`, 30_000);
        await app.until(`document.querySelectorAll('.dlx .dlx-f').length === 100`, 15_000);
      };
      const choose = (kind) => app.run(`([...document.querySelectorAll('.dlx .dlx-k > button')].find((b) => b.textContent.trim() === ${J(kind)}).click(), true)`);
      const refuse = (on) =>
        app.run(`(() => { const c = __pill.the(); c.__read ??= c.read.bind(c); c.read = (name, args) => (${on} && name === 'deliverables.list' && args?.include_pages ? Promise.reject(new Error('refused')) : c.__read(name, args)); return true; })()`);

      if (device !== "tablet-wide") {
        await deliverables(null);
        await shot("deliverables-every-project");
        await choose("Web");
        await app.until(`(() => { const n = document.querySelectorAll('.dlx .dlx-r').length; return n >= 2 && n < 20; })()`, 10_000);
        await shot("deliverables-kind-web");
        await choose("All");
        await app.run(`(() => { const i = document.querySelector('.dlx .dlx-q input'); i.value = 'offsite venue'; i.dispatchEvent(new InputEvent('input', { bubbles: true })); return true; })()`);
        await app.until(`document.querySelector('.dlx .nil')?.textContent === 'No match'`, 10_000);
        await shot("deliverables-no-match");

        await deliverables(project);
        await app.run(`([...document.querySelectorAll('.dlx .dlx-g > h2')].find((h) => h.textContent === 'Earlier').scrollIntoView({ block: 'center' }), true)`);
        await shot("deliverables-project-days");
        await refuse(true);
        await app.run(`(document.querySelector('.dlx .dlx-more .u-btn').click(), true)`);
        await app.until(`!!document.querySelector('.dlx .dlx-more [role=status]')`, 10_000);
        await app.run(`(document.querySelector('.dlx .dlx-more').scrollIntoView({ block: 'end' }), true)`);
        await shot("deliverables-load-more-failed");
        await app.run(`(document.querySelector('.dlx .dlx-q').scrollIntoView({ block: 'center' }), true)`);
        await choose("Documents");
        await app.until(`[...document.querySelectorAll('.dlx .dlx-note')].some((n) => n.textContent.trim() === "Couldn't refresh this list")`, 10_000);
        await shot("deliverables-refresh-failed");
        await refuse(false);
      }

      // Offline: with a toast that stays (New discussion), and under an ordinary thread's header.
      const offline = async (what) => {
        await app.run(`__pill.showSync({ phase: "offline", initial: false }).then(() => (__pill.showUpdate("9.9.9"), true))`);
        await app.until(`!!document.querySelector('.sy-off:not([hidden])') && !!document.querySelector('.u-toast-item')`, 10_000);
        await sleep(700);
        await app.shot(join(out, `${what}-${device}-${mode}.png`));
        console.log(`SHOT ${what}-${device}-${mode}`);
        await app.run(`__pill.showSync(null).then(() => (__pill.showUpdate(null), true))`);
      };
      await app.run(`__pill.toasts.dismissAll().then(() => true)`);
      await go(project, { kind: "thread", id: thread });
      await app.until(`!!document.querySelector('.app>.th .cmp .comp') && !document.querySelector('.app>.th.fresh')`, 20_000);
      await sleep(1000);
      await offline("thread-offline");
      await go(project, { kind: "new" });
      await app.until(`!!document.querySelector('.app>.th.fresh>.cmp .comp')`, 15_000);
      await offline("new-discussion-offline");
      if (width > 1000) {
        await app.run(`(document.activeElement?.blur?.(), window.dispatchEvent(new KeyboardEvent('keydown', { key: '\\\\', code: 'Backslash', bubbles: true, ctrlKey: true })), true)`);
        await app.until(`document.querySelector('.scr.app').classList.contains('sb-off')`, 5_000);
        await app.run(`__pill.sessions.fixture("ios", { thread: ${J(thread)}, other: ${J(thread)}, frames: 4 }).then(() => true)`);
        await app.until(`!!document.querySelector('.th.fresh>.thh .scp')`, 10_000);
        // The toast stands under the sessions' pill, which the bar moves down.
        await offline("new-discussion-offline-folded");
        await app.run(`__pill.sessions.clear().then(() => true)`);
        await app.run(`(window.dispatchEvent(new KeyboardEvent('keydown', { key: '\\\\', code: 'Backslash', bubbles: true, ctrlKey: true })), true)`);
        await app.until(`!document.querySelector('.scr.app').classList.contains('sb-off')`, 5_000);
      }
    }
  } finally {
    await app.close();
  }
}
process.exit(0);
