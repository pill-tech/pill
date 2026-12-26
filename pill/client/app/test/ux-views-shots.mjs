// Before and after pictures of the Views surface, on the real app and a real hub (the realistic workspace), for a UX
// review: the same seed, routes, devices and states shot from whichever built app is named, so two runs pair file by
// file. Desktop 1440x900 (a mouse), Tablet 834x1194 and Phone 390x844 (a finger), Dark and Light.
//
//   CHROME=… node test/ux-views-shots.mjs --out <folder> [--dist <built app>] [--devices desktop,phone]
//     [--modes dark,light] [--surfaces index,view]
//
// Seeded on top of `realistic`: five stock Built-In Views as they ship (their own sample data), a charts View with a
// dataset and an action waiting for its machine's owner, a View with six kept versions, a hidden one, two an agent
// suggested in a thread, one whose newest version fails (its last good one shown), one that never worked, a pinned
// Deliverable and a pinned Wiki doc. Not a test: a state that does not open is still shot, and named in manifest.json.

import { mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { openApp } from "./browser.mjs";
import { cmd, rows } from "./deliverables-seed.mjs";

const J = JSON.stringify;
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const HERE = dirname(fileURLToPath(import.meta.url));
const STOCK = resolve(HERE, "../../../crates/hub/stock_views");
const arg = (name, fallback = "") => {
  const i = process.argv.indexOf(`--${name}`);
  return i > 0 ? process.argv[i + 1] : fallback;
};
const list = (name) => arg(name).split(",").map((x) => x.trim()).filter(Boolean);
const out = resolve(arg("out", "ux-views-shots"));
mkdirSync(out, { recursive: true });
const pick = (all, names) => (names.length ? all.filter((x) => names.includes(x.name)) : all);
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

// ------------------------------------------------------------------------------------------------ the Views
const page = (body, script = "") => `<main class="u-page">${body}</main><script>${script}pill.ready();</script>`;
const DAYS = ["Dec 10", "Dec 11", "Dec 12", "Dec 13", "Dec 14", "Dec 15", "Dec 16", "Dec 17", "Dec 18", "Dec 19", "Dec 20", "Dec 21", "Dec 22", "Dec 23"];
const MEAN = [9.4, 9.1, 9.6, 8.8, 8.9, 8.2, 8.4, 7.9, 7.6, 7.8, 7.3, 7.1, 7.4, 6.9];
const P95 = [16.2, 15.8, 17.1, 15.2, 15.5, 14.1, 14.6, 13.2, 12.9, 13.4, 12.6, 12.1, 12.8, 11.8];
const JOBS = [["hub tests", "6 min 12 s", "214", "3"], ["app build", "2 min 48 s", "231", "0"], ["clippy", "3 min 05 s", "214", "1"], ["layout lint", "1 min 32 s", "118", "4"], ["release sign", "44 s", "12", "0"]];
const BUILD_TIMES = page(
  `<div class="u-grid" data-cols="4"><div class="u-stat"><span class="u-label">Mean</span><span class="u-num">6.9 min</span></div><div class="u-stat"><span class="u-label">P95</span><span class="u-num">11.8 min</span></div><div class="u-stat"><span class="u-label">Runs</span><span class="u-num">231</span></div><div class="u-stat"><span class="u-label">Failed</span><span class="u-num">8</span></div></div>` +
    `<section class="u-sec"><h2>Minutes a run</h2><div id="t"></div></section>` +
    `<section class="u-sec"><h2>Jobs</h2><table class="u-table"><thead><tr><th>Job</th><th class="u-num">Mean</th><th class="u-num">Runs</th><th class="u-num">Failed</th></tr></thead><tbody>${JOBS.map((r) => `<tr><td>${r[0]}</td>${r.slice(1).map((c) => `<td class="u-num">${c}</td>`).join("")}</tr>`).join("")}</tbody></table></section>`,
  `pill.charts.line(document.getElementById("t"),{labels:${J(DAYS)},unit:" min",decimals:1,label:"Minutes a run",height:220,series:[{name:"P95",values:${J(P95)},emphasis:"muted"},{name:"Mean",values:${J(MEAN)},emphasis:"primary"}]});`,
);
const BUGS = [["Crash on start with no network", "P1", "Maya Lin", "2 d"], ["Slow sync after a long sleep", "P2", "Devon Park", "4 d"], ["Upload stalls at 99%", "P2", "Priya Nair", "5 d"], ["Search misses archived docs", "P2", "Maya Lin", "8 d"], ["Wrong time zone in the digest", "P2", "Devon Park", "9 d"], ["Typo in the invite email", "P3", "Priya Nair", "11 d"], ["Dark table header too faint", "P3", "Maya Lin", "14 d"]];
const bugs = (n) => page(`<table class="u-table"><thead><tr><th>Bug</th><th>Priority</th><th data-prio="2">Owner</th><th class="u-num">Open</th></tr></thead><tbody>${BUGS.slice(0, n).map((r) => `<tr><td>${r[0]}</td><td>${r[1]}</td><td data-prio="2">${r[2]}</td><td class="u-num">${r[3]}</td></tr>`).join("")}</tbody></table>`);
// Several numbers a row under headings of one long word and of three short ones, on the page and in a panel: what a
// phone has least room for.
const ADS = [["Autumn launch, returning readers", "$4,820", "12,940", "1,204", "$4.00"], ["Search, brand", "$1,310", "6,482", "918", "$1.43"], ["Newsletter swap", "$640", "2,115", "233", "$2.75"], ["Podcast read, episode 41", "$2,400", "1,876", "142", "$16.90"], ["Student offer", "$980", "3,307", "305", "$3.21"]];
const numbers = (heads, rows) => `<table class="u-table"><thead><tr>${heads.map((h, i) => `<th${i ? ' class="u-num"' : ""}>${h}</th>`).join("")}</tr></thead><tbody>${rows.map((r) => `<tr>${r.map((c, i) => `<td${i ? ' class="u-num"' : ""}>${c}</td>`).join("")}</tr>`).join("")}</tbody></table>`;
const CAMPAIGNS = page(
  `<section class="u-sec"><h2>This month</h2>${numbers(["Campaign", "Spend", "Impressions", "Conversions", "Cost per signup"], ADS)}</section>` +
    `<div class="u-panel"><section class="u-sec"><h2>By channel</h2>${numbers(["Channel", "Conversions", "Subscribers", "Change"], [["Search", "918", "604", "+12%"], ["Newsletter", "233", "190", "+4%"], ["Podcast", "142", "51", "-8%"]])}</section></div>` +
    `<section class="u-sec"><h2>Budget left</h2>${numbers(["Campaign", "Left"], [["Autumn launch, returning readers", "$1,180"], ["Student offer", "$220"]])}</section>`,
);
const facts = (pairs) => page(`<ul class="u-list">${pairs.map(([k, v]) => `<li class="u-row"><span class="u-main">${k}</span><span class="u-num">${v}</span></li>`).join("")}</ul>`);
const NEVER = `<main class="u-page"><p>Starting</p></main><script>if (location.hash === "#never-ready") pill.ready();</script>`;

const stock = (path) => {
  const dir = join(STOCK, path);
  const m = JSON.parse(readFileSync(join(dir, "manifest.json"), "utf8"));
  return { slug: path.split("/")[1].replace(/_/g, "-"), title: m.title, icon: m.icon, layout: m.layout, contracts: m.contracts, html: readFileSync(join(dir, "index.html"), "utf8") };
};

function seed(hub) {
  const said = [];
  const step = (what, fn) => {
    try {
      return fn();
    } catch (e) {
      said.push(`${what}: ${String(e?.message ?? e).slice(0, 400)}`);
      return null;
    }
  };
  const project = rows(hub, "project").find((p) => p.name === "Cobalt")?.id ?? rows(hub, "project")[0].id;
  const empty = rows(hub, "project").find((p) => p.name === "Growth Experiments")?.id ?? null;
  const at = (slug, scope = project) => rows(hub, "sidebar_page").find((v) => v.slug === slug && (v.project ?? null) === scope) ?? null;
  const put = (v, scope = project, thread) =>
    step(`publish ${v.slug}`, () => cmd(hub, "sidebar_page.upsert", { ...(thread ? {} : scope ? { project: scope } : { home: true }), ...v }, thread));

  for (const p of ["software_devops/release_readiness", "software_devops/incident_room", "software_devops/service_catalog", "product_management/feedback_themes", "recruiting_hr/hiring_pipeline"]) put(stock(p));
  for (const p of ["personal_executive/renewals", "personal_executive/trips"]) put(stock(p), null);

  // A charts View an agent keeps filled, and one whose last fill failed. (The stand-in machine runs no View's actions.)
  put({ slug: "build-times", title: "Build times", icon: "bar-chart", layout: "wide", html: BUILD_TIMES, note: "Split mean and P95" });
  put({ slug: "campaigns", title: "Campaigns", icon: "bar-chart", layout: "wide", html: CAMPAIGNS });
  const bt = at("build-times");
  if (bt) step("fill builds", () => cmd(hub, "sidebar_page.dataset_put", { page: bt.id, name: "builds", data: { mean: MEAN, p95: P95 } }));
  const log = at("deploy-log");
  if (log) {
    step("fill deploys", () => cmd(hub, "sidebar_page.dataset_put", { page: log.id, name: "deploys", data: [["Gateway", "Tue 09:14"]] }));
    step("fail deploys", () => cmd(hub, "sidebar_page.dataset_put", { page: log.id, name: "deploys", error: "timed out" }));
  }

  // Six kept versions, each with what changed.
  const NOTES = ["Priority column", "Owner column", "Days open", "Sorted by priority", "Archived bugs left out"];
  NOTES.forEach((note, i) => put({ slug: "open-bugs", title: "Open bugs", icon: "bug", layout: "wide", html: bugs(i + 3), note }));

  // Hidden: two put away.
  for (const [slug, title, icon] of [["old-roadmap", "Old roadmap", "compass"], ["q3-capacity", "Q3 capacity", "users"]]) {
    put({ slug, title, icon, html: facts([["Q1", "Shipped"], ["Q2", "Moved"]]) });
    const row = at(slug);
    if (row) step(`hide ${slug}`, () => cmd(hub, "sidebar_page.archive", { page: row.id }));
  }
  // One whose newest version never gets ready (its last good one is shown), and one that never worked.
  put({ slug: "flaky-tracker", title: "Flaky tracker", icon: "terminal", html: facts([["Flaky", "3 tests"], ["Quarantined", "1"], ["Fixed this week", "5"]]) });
  const flaky = at("flaky-tracker");
  if (flaky && flaky.version === 1) {
    step("flaky ready", () => cmd(hub, "sidebar_page.ready_ack", { page: flaky.id, version: 1 }));
    put({ slug: "flaky-tracker", title: "Flaky tracker", icon: "terminal", html: NEVER, note: "Group by owner" });
  }
  put({ slug: "nightly-digest", title: "Nightly digest", icon: "clock", html: NEVER });

  // Two an agent suggested, in the thread that made them.
  const title = "Plan the December release";
  step("the suggesting thread", () => cmd(hub, "thread.create", { project, title, harness: "claude-code" }));
  const thread = rows(hub, "thread").find((t) => t.title === title)?.id ?? null;
  if (thread) {
    put({ slug: "deploy-calendar", title: "Deploy calendar", icon: "calendar", layout: "wide", status: "draft", html: facts([["Tue 09:00", "Gateway"], ["Wed 14:00", "Search indexer"], ["Thu 16:00", "Hub"]]) }, project, thread);
    put({ ...stock("product_management/research_evidence"), status: "draft" }, project, thread);
  }

  // A pinned Wiki doc.
  const doc = rows(hub, "wiki_page").find((w) => w.project === project && !w.archived);
  if (doc) step("pin a wiki doc", () => cmd(hub, "sidebar_page.upsert", { project, wiki_page: doc.id }));

  // The sidebar's order: what a person would keep on top.
  const top = ["release-readiness", "build-times", "incident-room", "open-bugs", "launch-plan"].map((s) => at(s)?.id).filter(Boolean);
  const first = () => rows(hub, "sidebar_page").filter((v) => v.project === project && v.status === "pinned").sort((a, b) => (a.rank < b.rank ? -1 : 1))[0]?.id;
  for (const id of [...top].reverse()) {
    const head = first();
    if (head && head !== id) step("order", () => cmd(hub, "sidebar_page.update_meta", { page: id, before: head }));
  }
  return { project, empty, thread, said, slugs: rows(hub, "sidebar_page").filter((v) => v.project === project).map((v) => `${v.slug}:${v.status}`) };
}

// ------------------------------------------------------------------------------------------------ the pictures
const manifest = [];
// The hub offers what Redpill does (Data sources, `views_ux_v2`), unless told: `{"PILL_HUB_FEATURES":"stable"}`.
process.env.PILL_DEMO_HUB_ENV ??= J({ PILL_HUB_REDPILL: "1" });
const dist = arg("dist");
const app = await openApp({ width: 1440, height: 900, realistic: true, room: 40, ...(dist ? { dist: resolve(dist) } : {}) });
await app.listen();
try {
  const w = seed(app.hub);
  console.log(`seeded ${J(w)}`);
  await sleep(1500);
  const go = (screen, project = w.project) => app.run(`(__pill.go({ project: ${J(project)}, screen: ${J(screen)} }), true)`);
  const shown = (sel, ms = 15_000) => app.until(`(() => { const e = document.querySelector(${J(sel)}); return !!e && e.getBoundingClientRect().height > 0; })()`, ms).then(() => true, () => false);
  const press = (name, within = "body") =>
    app.run(`(() => {
      const all = [...document.querySelectorAll(${J(`${within} button, ${within} [role=menuitem], ${within} a, ${within} [role=radio], ${within} [role=tab]`)})].filter((b) => b.getBoundingClientRect().height > 0);
      const b = all.find((x) => (x.getAttribute("aria-label") ?? "").trim() === ${J(name)}) ?? all.find((x) => x.textContent.trim() === ${J(name)});
      if (!b) return false;
      b.click();
      return true;
    })()`);
  const type = (sel, text) =>
    app.run(`(() => { const i = document.querySelector(${J(sel)}); if (!i) return false; i.focus(); i.value = ${J(text)}; i.dispatchEvent(new InputEvent("input", { bubbles: true })); return true; })()`);
  const fresh = async () => {
    await app.send("Input.dispatchKeyEvent", { type: "keyDown", key: "Escape", code: "Escape", windowsVirtualKeyCode: 27 });
    await app.send("Input.dispatchKeyEvent", { type: "keyUp", key: "Escape", code: "Escape", windowsVirtualKeyCode: 27 });
    await go({ kind: "none" }, null);
    await sleep(350);
  };
  const index = async (project = w.project) => {
    await fresh();
    await go({ kind: "views" }, project);
    return (await shown(".vw-index")) ? null : "All views did not open";
  };
  const view = async (slug, state = "ready", project = w.project, ms = 20_000) => {
    await fresh();
    await go({ kind: "view", slug }, project);
    const ok = await shown(`.vw-stage[data-state="${state}"]`, ms);
    await sleep(1000);
    return ok ? null : `${slug} was not ${state}`;
  };
  const menu = async (slug) => {
    const miss = await view(slug);
    if (miss) return miss;
    if (!(await press("View actions"))) return "no View actions";
    return (await shown("[role=menuitem]", 5000)) ? null : "no menu";
  };
  const sheet = async (slug, item, sel) => {
    const miss = await menu(slug);
    if (miss) return miss;
    if (!(await press(item, "[role=menu]")) && !(await press(item))) return `no ${item}`;
    const ok = await shown(sel, 8000);
    await sleep(500);
    return ok ? null : `${item} opened nothing`;
  };

  const SURFACES = [
    { name: "index", open: () => index() },
    { name: "index-home", open: () => index(null) },
    { name: "index-empty", open: () => (w.empty ? index(w.empty) : "no project with no View") },
    {
      name: "index-menu",
      open: async () => {
        const miss = await index();
        if (miss) return miss;
        if (!(await press("Actions for Open bugs", ".vw-index"))) return "no row menu";
        return (await shown("[role=menuitem]", 5000)) ? null : "no menu";
      },
    },
    {
      name: "index-search",
      open: async () => {
        const miss = await index();
        if (miss) return miss;
        if (!(await type(".vw-index input", "re"))) return "no field to find a view in";
        await sleep(300);
        return null;
      },
    },
    { name: "view", open: () => view("release-readiness") },
    { name: "view-charts", open: () => view("build-times") },
    { name: "view-numbers", open: () => view("campaigns") },
    { name: "view-data-failed", open: () => view("deploy-log") },
    { name: "view-incident", open: () => view("incident-room") },
    { name: "view-home", open: () => view("renewals", "ready", null) },
    { name: "view-menu", open: () => menu("open-bugs") },
    {
      name: "view-switch",
      open: async () => {
        const miss = await view("release-readiness");
        if (miss) return miss;
        if (!(await press("Switch view"))) return "no way to another view from here";
        return (await shown("[role=menuitem], [role=option]", 5000)) ? null : "the switcher did not open";
      },
    },
    {
      name: "view-edit",
      open: async () => {
        const miss = await menu("open-bugs");
        if (miss) return miss;
        if (!(await press("Edit with agent"))) return "no Edit with agent";
        return (await shown(".vw-pickbar", 5000)) ? null : "no pick bar";
      },
    },
    { name: "view-history", open: () => sheet("open-bugs", "History", ".vw-history") },
    {
      name: "view-preview",
      open: async () => {
        const miss = await sheet("open-bugs", "History", ".vw-history");
        if (miss) return miss;
        if (!(await press("Preview v3", ".vw-history"))) return "no way to look at an earlier version";
        const ok = await shown(".vw-previewing", 10_000);
        await shown('.vw-stage[data-state="ready"]', 10_000);
        await sleep(800);
        return ok ? null : "no preview";
      },
    },
    {
      name: "index-new",
      open: async () => {
        const miss = await index();
        if (miss) return miss;
        if (!(await press("New view", ".vw-index"))) return "no New view";
        await sleep(900);
        return null;
      },
    },
    { name: "view-about", open: () => sheet("build-times", "About this view", ".vw-about") },
    { name: "view-rename", open: () => sheet("open-bugs", "Rename", ".vw-rename") },
    { name: "view-move", open: () => sheet("open-bugs", "Move to…", ".vw-move") },
    { name: "view-sources", open: () => sheet("release-readiness", "Data sources", ".vw-sources") },
    {
      name: "view-fellback",
      open: async () => {
        const miss = await view("flaky-tracker", "ready", w.project, 30_000);
        return miss ?? ((await shown(".vw-fellback", 15_000)) ? null : "no bar over the last good version");
      },
    },
    { name: "view-fault", open: () => view("nightly-digest", "fault", w.project, 20_000) },
    {
      name: "thread-drafts",
      open: async () => {
        if (!w.thread) return "no thread";
        await fresh();
        await go({ kind: "thread", id: w.thread });
        const ok = await shown(".vwd, .vwo", 20_000);
        await app.run(`(document.querySelector(".vwd-list")?.scrollIntoView({ block: "center" }), true)`);
        await sleep(500);
        return ok ? null : "no suggestion";
      },
    },
  ];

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
        let missing = null;
        try {
          missing = (await s.open()) ?? null;
        } catch (e) {
          missing = `failed: ${String(e?.message ?? e).slice(0, 300)}`;
        }
        await sleep(450);
        const facts = await app
          .run(`(() => {
            const vis = (e) => { const r = e.getBoundingClientRect(); const cs = getComputedStyle(e); return r.width > 2 && r.height > 2 && cs.visibility !== "hidden" && r.bottom > 0 && r.top < innerHeight && r.right > 0 && r.left < innerWidth; };
            const finger = matchMedia("(pointer: coarse)").matches;
            const mine = [...document.querySelectorAll(".vw-host button, .vw-host input, .vw-sheet button, .vw-sheet input, .vwd button, .vwo button")].filter(vis).filter((e) => !e.closest("[inert], [aria-hidden=true]"));
            const small = finger ? mine.map((e) => { const r = e.getBoundingClientRect(); return [Math.round(Math.min(r.width, r.height)), (e.getAttribute("aria-label") || e.textContent || "").trim().slice(0, 30)]; }).filter(([n]) => n < 44).slice(0, 6) : [];
            const words = document.body.innerText;
            return { overflowX: Math.max(0, document.documentElement.scrollWidth - innerWidth), small, rawId: (words.match(/\\b(spg|del|thr|prj|ask|nod)_[0-9A-HJKMNP-TV-Z]{20,}\\b/) ?? [null])[0], dots: (([...document.querySelectorAll(".vw-host, .vw-sheet, .vwd-list")].map((e) => e.innerText).join(" ")).match(/\\u00b7/g) ?? []).length };
          })()`)
          .catch((e) => ({ error: String(e?.message ?? e).slice(0, 200) }));
        const file = `${s.name}-${device.name}-${mode.name}.png`;
        await app.shot(join(out, file));
        manifest.push({ file, surface: s.name, device: device.name, mode: mode.name, missing, facts });
        console.log(`${missing ? "MISSING" : "SHOT"} ${file}${missing ? `: ${missing}` : ""} ${J(facts)}`);
      }
    }
  }
} finally {
  writeFileSync(join(out, "manifest.json"), J(manifest, null, 1));
  await app.close();
}
console.log(`${manifest.length} pictures in ${out}; ${manifest.filter((m) => m.missing).length} with something missing`);
process.exit(0);
