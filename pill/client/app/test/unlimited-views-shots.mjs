// Pictures of a sidebar that holds as many Views as the member pins, on the running app and a real hub, for looking at
// by eye: a project's (fourteen pinned, Views and a Deliverable, badges and icons of their own, and `All views (N)` for
// its hidden and suggested ones) from its top, scrolled to its last and with its last open; Home's (nine); and All views
// of both, with every pinned row On the sidebar, and a row's menu there. Desktop 1440x900 (a mouse), Tablet 834x1194 and
// Phone 390x844 (a finger), Dark and Light. Not a test: a state that does not open is still shot and named.
//
//   CHROME=… node test/unlimited-views-shots.mjs --out <folder> [--devices desktop,phone] [--modes dark] [--surfaces index]

import { mkdirSync, writeFileSync } from "node:fs";
import { join, resolve } from "node:path";
import { openApp } from "./browser.mjs";
import { cmd, rows } from "./deliverables-seed.mjs";
import { seedBadges } from "./view-badges-seed.mjs";
import { viewHtml } from "./views-seed.mjs";

const J = JSON.stringify;
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const arg = (name, fallback = "") => {
  const i = process.argv.indexOf(`--${name}`);
  return i > 0 ? process.argv[i + 1] : fallback;
};
const list = (name) => arg(name).split(",").map((x) => x.trim()).filter(Boolean);
const pick = (all, names) => (names.length ? all.filter((x) => names.includes(x.name)) : all);
const out = resolve(arg("out", "unlimited-views-shots"));
mkdirSync(out, { recursive: true });
const DEVICES = pick(
  [
    { name: "desktop", width: 1440, height: 900, touch: false, mobile: false },
    { name: "tablet", width: 834, height: 1194, touch: true, mobile: false },
    { name: "phone", width: 390, height: 844, touch: true, mobile: true },
  ],
  list("devices"),
);
const MODES = pick([{ name: "dark" }, { name: "light" }], list("modes"));
const ONLY = list("surfaces");
const HOME = [
  { slug: "meal-plan", title: "Meal plan", icon: "calendar", body: [["Tuesday", "Dal"], ["Wednesday", "Pasta"]] },
  { slug: "flights", title: "Flights", icon: "compass", body: [["Lisbon", "14 Jan"], ["Tallinn", "2 Feb"]] },
  { slug: "bills", title: "Bills due", icon: "wallet", body: [["Power", "Friday"], ["Internet", "Monday"]] },
  { slug: "books", title: "Books", icon: "bookmark", body: [["Reading", "2"], ["Next", "5"]] },
  { slug: "sleep", title: "Sleep", icon: "activity", body: [["Last night", "7 h 10 min"], ["This week", "6 h 50 min"]] },
];

process.env.PILL_DEMO_HUB_ENV ??= J({ PILL_HUB_REDPILL: "1" });
const app = await openApp({ width: 1440, height: 900, realistic: true, room: 40 });
await app.listen();
const manifest = [];
try {
  const w = seedBadges(app.hub);
  for (const v of HOME) cmd(app.hub, "sidebar_page.upsert", { home: true, slug: v.slug, title: v.title, icon: v.icon, html: viewHtml(v.title, v.body) });
  try {
    const title = "Triage the December backlog";
    cmd(app.hub, "thread.create", { project: w.project, title, harness: "claude-code" });
    const thread = rows(app.hub, "thread").find((t) => t.title === title).id;
    cmd(app.hub, "sidebar_page.upsert", { slug: "backlog-triage", title: "Backlog triage", icon: "kanban", status: "draft", html: viewHtml("Backlog triage", [["To sort", "31"]]) }, thread);
  } catch (e) {
    w.said.push(`suggest: ${String(e?.message ?? e).slice(0, 300)}`);
  }
  const pinned = (scope) => rows(app.hub, "sidebar_page").filter((v) => (v.project ?? null) === scope && v.status === "pinned").sort((a, b) => (a.rank < b.rank ? -1 : 1));
  console.log(`seeded ${J({ project: pinned(w.project).map((v) => v.title), home: pinned(null).map((v) => v.title), said: w.said })}`);
  await sleep(1500);
  const go = (screen, project = w.project) => app.run(`(__pill.go({ project: ${J(project)}, screen: ${J(screen)} }), true)`);
  const shown = (sel, ms = 15_000) => app.until(`(() => { const e = document.querySelector(${J(sel)}); return !!e && e.getBoundingClientRect().height > 0; })()`, ms).then(() => true, () => false);
  const fresh = async () => {
    for (const type of ["keyDown", "keyUp"]) await app.send("Input.dispatchKeyEvent", { type, key: "Escape", code: "Escape", windowsVirtualKeyCode: 27 });
    await go({ kind: "none" }, null);
    await sleep(350);
  };
  const ROWS = ".col li.vw-li:not(.vw-all) > .vw-row[data-view]";
  /** A scope's column with every pinned row drawn; beside it, off a phone, one of its Views open. */
  const column = async (device, scope, at = "top") => {
    await fresh();
    const want = pinned(scope);
    const beside = at === "open" ? want.at(-1) : want.find((v) => !v.deliverable && !v.wiki_page);
    if (device.name !== "phone" || at === "open") {
      await go({ kind: "view", slug: beside.slug }, scope);
      await shown('.vw-stage[data-state="ready"], section.dlv', 20_000);
      await sleep(600);
      // A phone's column is the drawer: stepped out to, the View still the place shown.
      if (device.name === "phone") {
        await fresh();
        await app.run(`(location.replace(${J(`#${scope ? `/p/${encodeURIComponent(scope)}` : ""}/view/${encodeURIComponent(beside.slug)}`)}), true)`);
        await sleep(900);
        await app.run("(__pillRoute.back(), true)");
      }
    } else await go({ kind: "none" }, scope);
    const all = await app.until(`document.querySelectorAll(${J(ROWS)}).length === ${want.length} && document.querySelector('.col').clientHeight > 0`, 15_000).then(() => true, () => false);
    await app.run(at === "top" ? "(document.querySelector('.col').scrollTop = 0, true)" : `([...document.querySelectorAll('.col li.vw-li')].at(-1)?.scrollIntoView({ block: "center" }), true)`);
    return all ? null : `not every pinned row drawn (${want.length} wanted)`;
  };
  const index = async (scope) => {
    await fresh();
    await go({ kind: "views" }, scope);
    return (await shown(".vw-index .vw-open")) ? null : "All views did not open";
  };
  const SURFACES = [
    { name: "project-sidebar", open: (d) => column(d, w.project) },
    { name: "project-sidebar-end", open: (d) => column(d, w.project, "end") },
    { name: "project-sidebar-last-open", open: (d) => column(d, w.project, "open") },
    { name: "home-sidebar", open: (d) => column(d, null) },
    { name: "index", open: () => index(w.project) },
    {
      name: "index-end",
      open: async () => {
        const miss = await index(w.project);
        await app.run(`([...document.querySelectorAll('.vw-index .vw-irow')].at(-1)?.scrollIntoView({ block: "end" }), true)`);
        return miss;
      },
    },
    {
      name: "index-menu",
      open: async () => {
        const miss = await index(w.project);
        if (miss) return miss;
        await app.run(`(document.querySelectorAll('.vw-index .vw-irow .vw-le button[aria-haspopup]')[5]?.click(), true)`);
        return (await shown("[role=menuitem]", 5000)) ? null : "no row menu";
      },
    },
    { name: "index-home", open: () => index(null) },
  ];
  const facts = () =>
    app.run(`(() => {
      const c = document.querySelector('.col'), rs = [...document.querySelectorAll(${J(ROWS)})];
      const within = (e) => { const r = e.getBoundingClientRect(), b = c.getBoundingClientRect(); return r.height > 0 && r.top >= b.top - 1 && r.bottom <= Math.min(b.bottom, innerHeight) + 1; };
      return { drawn: rs.length, inSight: rs.filter(within).length, all: document.querySelector('.col li.vw-all .one')?.textContent ?? null, open: document.querySelector('.col li.vw-li > [aria-current=page] .one')?.textContent ?? null, rowH: rs[0] ? Math.round(rs[0].getBoundingClientRect().height) : null, groups: [...document.querySelectorAll('.vw-index .vw-group > h2')].map((h) => h.textContent.trim()), menu: [...document.querySelectorAll('[role=menuitem]')].map((m) => m.textContent.trim()), sideways: Math.max(0, document.documentElement.scrollWidth - innerWidth, c.scrollWidth - c.clientWidth) };
    })()`);
  for (const device of DEVICES) {
    await app.send("Emulation.setDeviceMetricsOverride", { width: device.width, height: device.height, deviceScaleFactor: 0, mobile: device.mobile });
    await app.send("Emulation.setTouchEmulationEnabled", device.touch ? { enabled: true, maxTouchPoints: 5 } : { enabled: false });
    for (const mode of MODES) {
      await app.run(`(localStorage.setItem("pill.theme", ${J(mode.name)}), true)`);
      await app.send("Page.reload", { ignoreCache: false });
      await sleep(600);
      await app.until("typeof __pill !== 'undefined' && !!document.querySelector('.col, .vw-host, .main')", 30_000);
      await sleep(600);
      for (const s of SURFACES) {
        if (ONLY.length && !ONLY.includes(s.name)) continue;
        const missing = (await Promise.resolve(s.open(device)).catch((e) => `failed: ${String(e?.message ?? e).slice(0, 300)}`)) ?? null;
        await sleep(500);
        const file = `${s.name}-${device.name}-${mode.name}.png`;
        const f = await facts().catch((e) => ({ error: String(e?.message ?? e).slice(0, 200) }));
        await app.shot(join(out, file));
        manifest.push({ file, missing, facts: f });
        console.log(`${missing ? "MISSING" : "SHOT"} ${file}${missing ? `: ${missing}` : ""} ${J(f)}`);
      }
    }
  }
} finally {
  writeFileSync(join(out, "manifest.json"), J(manifest, null, 1));
  await app.close();
}
console.log(`${manifest.length} pictures in ${out}; ${manifest.filter((m) => m.missing).length} with something missing`);
process.exit(0);
