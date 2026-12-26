// Pictures of every surface Sidebar Pages S4 touches (`itm_01M9MXR1VX7FWDVYJDFZZ1SSGA`), for looking at by eye (the
// 4-layer UI gate's layer 3): the project's and Home's sidebars with pinned Views and a pinned Deliverable inline (the
// phone's drawer among them), All views populated and empty, a View on its own screen with its menu open and each of
// its sheets (History, About this view, Rename, Move to…), the host's fallback for a View that never says it is ready,
// a pinned Deliverable Expanded, archived and unavailable, the Deliverable Surface's and Files' Pin to sidebar, an
// agent's suggested View in its thread, and an ask a View raised in the Inbox. On a desktop (1440 by 900, a mouse), a
// tablet (834 by 1194 and, as `landscape`, 1180 by 820, a finger) and a phone (390 by 844, a finger), in Dark and in Light. Not a test: a view that does
// not open is still shot, and named in manifest.json with what was missing.
//
//   CHROME=… [SHOT_DEVICES=desktop,phone] [SHOT_SURFACES=view-menu,view-about] node test/sidebar-views-s4-shots.mjs <folder>
//
// Besides each 2x PNG, a 1x WebP (`<name>.webp`, CSS pixels, quality SHOT_WEBP_Q or 80) small enough to hand on in a
// sandbox job's log for the visual audit. Each picture's facts: the bar's height, the nearest a control comes to the
// window's edge (`edge`, >= 8), the smallest finger target on a finger (`target`, >= 44), any status dot or orange
// drawn, and any raw id or retired word (`Sidebar page`, `Node`) in the words on screen.

import { mkdirSync, writeFileSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { openApp } from "./browser.mjs";
import { cmd, rows } from "./deliverables-seed.mjs";
import { awaitQuotas, seedAboutViews, seedViews, viewHtml } from "./views-seed.mjs";

const J = JSON.stringify;
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const out = resolve(process.argv[2] ?? "sidebar-views-s4-shots");
mkdirSync(out, { recursive: true });

const DEVICES = [
  { name: "desktop", width: 1440, height: 900, touch: false, mobile: false },
  { name: "tablet", width: 834, height: 1194, touch: true, mobile: false },
  { name: "landscape", width: 1180, height: 820, touch: true, mobile: false },
  { name: "phone", width: 390, height: 844, touch: true, mobile: true },
];
const only = (process.env.SHOT_DEVICES ?? "").split(",").map((x) => x.trim()).filter(Boolean);
if (only.length) DEVICES.splice(0, DEVICES.length, ...DEVICES.filter((d) => only.includes(d.name)));
const WEBP_Q = Number(process.env.SHOT_WEBP_Q ?? 80);
const ONLY_SURFACES = (process.env.SHOT_SURFACES ?? "").split(",").map((x) => x.trim()).filter(Boolean);
const MODES = [
  { name: "dark", theme: "dark" },
  { name: "light", theme: "light" },
];
/** SHOT_MODES names the modes to shoot (both when left out); SHOT_IMG=1 prints each WebP as an `IMG <name> <base64>` line. */
const ONLY_MODES = (process.env.SHOT_MODES ?? "").split(",").map((x) => x.trim()).filter(Boolean);
if (ONLY_MODES.length) MODES.splice(0, MODES.length, ...MODES.filter((m) => ONLY_MODES.includes(m.name)));
const PRINT_IMG = process.env.SHOT_IMG === "1";

const manifest = [];
// A real 2x screen (openApp's launch scale, browser.mjs DSF; each device's size emulated, its scale never): Chrome lays
// a View's out-of-process frame out at its width divided by an emulated device scale, which no real screen does
// (job_01MA1G89MD97TZ13258ES9H6TF).
const app = await openApp({ width: 1440, height: 900 });
await app.listen();
try {
  const w = seedViews(app.hub);
  // A View that never worked (no last good version to show instead): the full fallback. Flaky tracker (v2 failing, v1
  // good) shows v1 under the bar.
  const NEVER = "nightly-digest";
  try {
    if (!rows(app.hub, "sidebar_page").some((r) => r.slug === NEVER && r.project === w.project))
      cmd(app.hub, "sidebar_page.upsert", { project: w.project, slug: NEVER, title: "Nightly digest", icon: "terminal", html: viewHtml("Nightly digest", [["Never", "ready"]], { ready: false }) });
  } catch (e) {
    w.said.push(`${NEVER}: ${String(e?.message ?? e).slice(0, 300)}`);
  }
  const about = w.project ? seedAboutViews(app.hub, w.project, { data: true }) : { said: ["no project"] };
  console.log(`seeded ${J(w)} ${J(about)}`);
  // The Studio machine's Film folder (demo/run.mjs writes it), for Files' row menu.
  const node = rows(app.hub, "node").find((n) => /studio/i.test(String(n.name ?? "")))?.id ?? rows(app.hub, "node").find((n) => !n.revoked)?.id ?? null;
  const film = join(dirname(app.hub), "files", "Film");
  const askOf = (title) => rows(app.hub, "ask").find((a) => a.title === title)?.id ?? null;
  await sleep(800);
  if (about.data) await awaitQuotas(app.run, app.hub, w.project).catch((e) => about.said.push(String(e?.message ?? e)));
  // Asks a View raises go through its bridge as the member viewing it (`sidebar_page.call` reaches the hub's own way
  // only from a client), so they are raised from the app, as a mounted View would.
  if (!w.asks.length) {
    for (const [scope, slug, title, question] of [
      [w.project, "open-bugs", "Close the stale bugs?", "Close the three bugs untouched for 90 days?"],
      [null, "habits", "Log today's walk?", "Log today's walk in Habits?"],
    ]) {
      const row = rows(app.hub, "sidebar_page").find((r) => r.slug === slug && (r.project ?? null) === scope);
      if (!row) continue;
      const said = await app
        .run(`__pill.the().read("sidebar_page.call", ${J({ page: row.id, version: row.version, tool: "ask.raise", args: { title, context: `${question} Yes does it now; Not now leaves it as it is.`, parts: [{ id: "c", kind: "choice", question, options: [{ id: "yes", label: "Yes", consequence: "Done now, from the view." }, { id: "no", label: "Not now", consequence: "Nothing changes." }] }] } })}).then(() => "ok", (e) => String(e?.message ?? e))`)
        .catch((e) => String(e?.message ?? e));
      if (askOf(title)) w.asks.push({ title, scope, view: slug });
      else w.said.push(`ask from ${slug} (app): ${String(said).slice(0, 300)}`);
    }
    console.log(`asks ${J(w.asks)} ${J(w.said.filter((s) => s.includes("ask")))}`);
  }

  const go = (screen, project = w.project) => app.run(`(__pill.go({ project: ${J(project)}, screen: ${J(screen)} }), true)`);
  const wait = (sel, ms = 30_000) => app.until(`!!document.querySelector(${J(sel)})`, ms).then(() => true, () => false);
  const shown = (sel, ms = 30_000) => app.until(`(() => { const e = document.querySelector(${J(sel)}); return !!e && e.getBoundingClientRect().height > 0; })()`, ms).then(() => true, () => false);
  const reload = async () => {
    await app.send("Page.reload", { ignoreCache: false });
    await sleep(500);
    await app.until("typeof __pill !== 'undefined' && !!document.querySelector('.col')", 30_000);
    await sleep(300);
  };
  /** Leaves what is open (a menu, a sheet) by going somewhere else first: each surface starts clean. */
  const fresh = async () => {
    await go({ kind: "none" }, null);
    await sleep(250);
  };
  /** Presses the control a person would: by its name, among the buttons and menu items on screen. */
  const press = (name, within = "body") =>
    app.run(`(() => {
      const all = [...document.querySelectorAll(${J(`${within} button, ${within} [role=menuitem], ${within} a`)})];
      const b = all.find((x) => (x.getAttribute("aria-label") ?? "").trim() === ${J(name)}) ?? all.find((x) => x.textContent.trim() === ${J(name)});
      if (!b) return false;
      b.click();
      return true;
    })()`);
  /** A View on its screen, its frame in. */
  const openView = async (slug, project = w.project) => {
    await go({ kind: "view", slug }, project);
    return shown(".vw-screen");
  };
  /** The View's ⋯ menu, open. */
  const viewMenu = async () => {
    if (!(await press("View actions"))) return false;
    return shown("[role=menu] [role=menuitem], [role=menuitem]", 5_000);
  };
  /** A sheet from the View's menu. */
  const viewSheet = async (slug, item, sel) => {
    await fresh();
    if (!(await openView(slug))) return `${slug} did not open`;
    await sleep(600);
    if (!(await viewMenu())) return "no View actions menu";
    if (!(await press(item, "[role=menu]")) && !(await press(item))) return `no "${item}" in the menu`;
    return (await shown(sel, 8_000)) ? null : `"${item}" opened no ${sel}`;
  };

  const SURFACES = [
    {
      name: "project-sidebar",
      async open() {
        if (!w.views.length) return `no project View: ${w.said.join("; ")}`;
        await fresh();
        await go({ kind: "none" }, w.project);
        return (await shown(".col li.vw-li > button.vw-row[data-view]")) ? null : "no pinned row in the project's column";
      },
    },
    {
      name: "home-sidebar",
      async open() {
        if (!w.home.length) return `no Home View: ${w.said.join("; ")}`;
        await go({ kind: "none" }, null);
        // On a phone Home with no screen is its column: the pinned rows directly under Home.
        return (await shown(".col li.vw-li > button.vw-row[data-view]")) ? null : "no pinned row in Home's column";
      },
    },
    {
      name: "project-sidebar-open-view",
      async open() {
        // The open-item invariant: the last pinned row open, kept in sight past the cap.
        const last = w.views[w.views.length - 1];
        if (!last) return "no project View";
        await fresh();
        const onPhone = await app.run(`matchMedia("(max-width: 600px)").matches`);
        // On a desktop or an iPad: the sixth pinned row, a Deliverable past the cap of five (Launch plan), open.
        if (!onPhone) {
          if (!w.pin) return `no pinned Deliverable: ${w.said.join("; ")}`;
          await go({ kind: "view", slug: w.pin });
          if (!(await shown("section.dlv", 20_000))) return `${w.pin} did not open`;
        }
        if (onPhone) {
          // On a phone the column is the drawer. A View opened by its address (no screen it was opened from) steps out to
          // the drawer on Back, with the View still the place shown.
          await app.run(`(location.replace(${J(`#/p/${encodeURIComponent(w.project)}/view/`)} + ${J(encodeURIComponent(last))}), true)`);
          if (!(await shown(".vw-screen"))) return `${last} did not open`;
          await press("Back");
        }
        return (await shown(".col li.vw-li > button.vw-row[aria-current=page]", 8_000)) ? null : "the open View's row is not marked in the column";
      },
    },
    {
      name: "views-index",
      async open() {
        await fresh();
        await go({ kind: "views" }, w.project);
        return (await shown(".vw-index")) ? null : "All views did not open";
      },
    },
    {
      name: "views-index-home",
      async open() {
        await fresh();
        await go({ kind: "views" }, null);
        return (await shown(".vw-index")) ? null : "Home's All views did not open";
      },
    },
    {
      name: "views-index-empty",
      async open() {
        if (!w.empty) return "no project left without Views";
        await fresh();
        await go({ kind: "views" }, w.empty);
        return (await shown(".vw-index")) ? null : "the empty All views did not open";
      },
    },
    {
      name: "view-screen",
      async open() {
        if (!w.views.includes("release-board")) return "no release-board View";
        await fresh();
        if (!(await openView("release-board"))) return "the View did not open";
        return (await shown(".vw-canvas iframe", 10_000)) ? (await sleep(800), null) : "no frame in the canvas";
      },
    },
    {
      name: "view-menu",
      async open() {
        await fresh();
        if (!(await openView("open-bugs"))) return "the View did not open";
        await sleep(600);
        return (await viewMenu()) ? null : "no View actions menu";
      },
    },
    { name: "view-history", open: () => viewSheet("open-bugs", "History", ".vw-history") },
    { name: "view-about", open: () => viewSheet("open-bugs", "About this view", ".vw-about") },
    // With datasets and actions, made in a thread with a long name; and with all the actions a View may hold.
    { name: "view-about-actions", open: () => (about.growth ? viewSheet("growth", "About this view", ".vw-about .vw-ledger") : `no growth View: ${about.said.join("; ")}`) },
    { name: "view-about-many", open: () => (about.many ? viewSheet("cohorts", "About this view", ".vw-about .vw-ledger") : `no cohorts View: ${about.said.join("; ")}`) },
    {
      name: "view-about-many-end",
      async open() {
        if (!about.many) return `no cohorts View: ${about.said.join("; ")}`;
        const missing = await viewSheet("cohorts", "About this view", ".vw-about .vw-ledger");
        await app.run(`(() => { const b = document.querySelector(".vw-about .u-sheet-b"); if (b) b.scrollTop = b.scrollHeight; return true; })()`);
        return missing;
      },
    },
    // With its datasets filled, and how each stands: only a hub that offers `views_ux_v2` says so
    // (PILL_DEMO_HUB_ENV='{"PILL_HUB_REDPILL":"1"}').
    { name: "view-about-data", open: () => (about.data ? viewSheet("pipeline", "About this view", ".vw-about ul[aria-label=Data]") : `no pipeline View: ${about.said.join("; ")}`) },
    {
      name: "view-about-data-end",
      async open() {
        if (!about.data) return `no pipeline View: ${about.said.join("; ")}`;
        const missing = await viewSheet("pipeline", "About this view", ".vw-about ul[aria-label=Data]");
        await app.run(`(document.querySelector(".vw-about ul[aria-label=Actions] > li:last-child")?.scrollIntoView({ block: "end" }), true)`);
        return missing;
      },
    },
    { name: "view-rename", open: () => viewSheet("open-bugs", "Rename", ".vw-rename") },
    { name: "view-move", open: () => viewSheet("open-bugs", "Move to…", ".vw-move") },
    {
      name: "view-fellback",
      async open() {
        if (!w.crash) return `no View that worked at v1 and fails at v2: ${w.said.join("; ")}`;
        await fresh();
        if (!(await openView(w.crash))) return "the View did not open";
        // Past the runtime's 5 s for `pill.ready()`, then v1 read and mounted under the bar.
        return (await shown(".vw-stage[data-state=ready] .vw-fellback", 25_000)) ? (await sleep(600), null) : "no last good version under a bar after 25 s";
      },
    },
    {
      name: "view-fault",
      async open() {
        await fresh();
        if (!(await openView(NEVER))) return "the View did not open";
        // Past the runtime's 5 s for `pill.ready()`, with no version that worked to show instead.
        return (await shown(".vw-fault", 15_000)) ? null : "no fallback after 15 s";
      },
    },
    {
      name: "pin-expanded",
      async open() {
        if (!w.pin) return `no pinned Deliverable: ${w.said.join("; ")}`;
        await fresh();
        await go({ kind: "view", slug: w.pin });
        return (await shown("section.dlv", 20_000)) ? (await sleep(800), null) : "the pinned Deliverable did not open";
      },
    },
    {
      name: "pin-archived",
      async open() {
        if (!w.archivedPin) return `no archived pin: ${w.said.join("; ")}`;
        await fresh();
        await go({ kind: "view", slug: w.archivedPin });
        return (await shown(".dlv-archived", 20_000)) ? null : "no Archived banner";
      },
    },
    {
      name: "pin-unavailable",
      async open() {
        if (!w.unavailablePin) return `no unavailable pin: ${w.said.join("; ")}`;
        await fresh();
        await go({ kind: "view", slug: w.unavailablePin });
        return (await shown(".vw-unavail", 20_000)) ? null : "no Deliverable unavailable state";
      },
    },
    {
      name: "deliverable-more-pin",
      async open() {
        // A Deliverable pinned nowhere: its More offers Pin to sidebar.
        if (!w.loose) return "no unpinned Deliverable";
        await fresh();
        await go({ kind: "deliverable", id: w.loose });
        if (!(await shown("section.dlv", 20_000))) return "the Deliverable did not open";
        await sleep(500);
        if (!(await press("More", "section.dlv"))) return "no More in the surface";
        if (!(await shown("[role=menuitem]", 5_000))) return "More opened no menu";
        const has = await app.run(`[...document.querySelectorAll('[role=menuitem]')].some((x) => x.textContent.trim() === "Pin to sidebar")`);
        return has ? null : "no Pin to sidebar in More";
      },
    },
    {
      name: "files-row-pin",
      async open() {
        if (!node) return "no machine to browse";
        await fresh();
        // A phone lists files with a row menu each; the desktop's table has none, and its way to Pin is the reader's More.
        if (!(await app.run(`matchMedia("(max-width: 600px)").matches`))) {
          await go({ kind: "files", node, path: join(film, "Shot list.txt") }, null);
          if (!(await shown("section.dlv [aria-label=More]", 20_000))) return "the file did not open beside the list";
          await sleep(500);
          await press("More", "section.dlv");
          if (!(await shown("[role=menuitem]", 5_000))) return "the reader's More did not open";
          const has = await app.run(`[...document.querySelectorAll('[role=menuitem]')].some((x) => /^(Pin to sidebar|Unpin from sidebar)$/.test(x.textContent.trim()))`);
          return has ? null : "no Pin to sidebar in the reader's More";
        }
        await go({ kind: "files", node, path: film }, null);
        if (!(await shown('[aria-label="More for Shot list.txt"]', 20_000))) return "no row menu for Shot list.txt";
        await press("More for Shot list.txt");
        if (!(await shown("[role=menuitem]", 5_000))) return "the row menu did not open";
        const has = await app.run(`[...document.querySelectorAll('[role=menuitem]')].some((x) => /^(Pin to sidebar|Unpin from sidebar)$/.test(x.textContent.trim()))`);
        return has ? null : "no Pin to sidebar in the row menu";
      },
    },
    {
      name: "thread-draft-card",
      async open() {
        if (!w.thread || !w.draft) return `no suggested View: ${w.said.join("; ")}`;
        await fresh();
        await go({ kind: "thread", id: w.thread });
        if (!(await shown(".vwd", 20_000))) return "no suggestion card in the thread";
        await app.run(`document.querySelector('.vwd')?.scrollIntoView({ block: "center" })`);
        await sleep(300);
        return null;
      },
    },
    {
      name: "inbox-ask-from-view",
      async open() {
        if (!w.asks.length) return `no ask a View raised: ${w.said.join("; ")}`;
        await fresh();
        await go({ kind: "needs" }, w.asks[0].scope);
        await sleep(800);
        // A View's ask never blocks: its group may be folded. Opened, its row says who asked: the View.
        await app.run(`(() => { for (const b of document.querySelectorAll('[aria-expanded="false"]')) if (/^Non-blocking/.test(b.textContent.trim())) b.click(); return true; })()`);
        await sleep(400);
        await app.run(`(() => { for (const b of document.querySelectorAll("button")) if (/^Show \\d+ more$/.test(b.textContent.trim())) b.click(); return true; })()`);
        const said = `[...document.querySelectorAll(".akr-who, .mbi-who, .ask-from-v")].some((e) => /via view/.test(e.textContent) && e.getBoundingClientRect().height > 0)`;
        if (!(await app.until(said, 20_000).then(() => true, () => false))) return "no via view attribution in the Inbox";
        // The View's row in sight, on a phone and a tablet too.
        await app.run(`(() => { const e = [...document.querySelectorAll(".akr-who, .mbi-who, .ask-from-v")].find((e) => /via view/.test(e.textContent)); (e.closest("li, .ar, .mbi") ?? e).scrollIntoView({ block: "center" }); return true; })()`);
        await sleep(400);
        return null;
      },
    },
    {
      name: "ask-from-view-open",
      async open() {
        const a = w.asks[0] && askOf(w.asks[0].title);
        if (!a) return "no ask a View raised";
        await fresh();
        await go({ kind: "needs", ask: a }, w.asks[0].scope);
        return (await shown(".ask-from-v", 20_000)) ? null : "the open ask names no View";
      },
    },
    {
      name: "ask-from-home-view",
      async open() {
        const h = w.asks.find((x) => x.scope === null);
        const a = h && askOf(h.title);
        if (!a) return "no ask a Home View raised";
        await fresh();
        await go({ kind: "needs", ask: a }, null);
        if (!(await shown(".ask-from-v", 20_000))) return "the open ask names no View";
        return (await shown(".ask-from-note", 3_000)) ? null : "no owner note on a Home View's ask";
      },
    },
  ];

  for (const device of DEVICES) {
    await app.send("Emulation.setDeviceMetricsOverride", { width: device.width, height: device.height, deviceScaleFactor: 0, mobile: device.mobile });
    await app.send("Emulation.setTouchEmulationEnabled", device.touch ? { enabled: true, maxTouchPoints: 5 } : { enabled: false });
    for (const mode of MODES) {
      await app.run(`(localStorage.setItem("pill.theme", ${J(mode.theme)}), true)`);
      await reload();
      for (const s of SURFACES) {
        if (ONLY_SURFACES.length && !ONLY_SURFACES.includes(s.name)) continue;
        const file = `${s.name}-${device.name}-${mode.name}.png`;
        let missing = null;
        try {
          missing = await s.open();
        } catch (e) {
          missing = `failed: ${String(e?.message ?? e).slice(0, 300)}`;
        }
        await sleep(400);
        const facts = await app
          .run(`(() => {
            const vis = (e) => { const r = e.getBoundingClientRect(); const cs = getComputedStyle(e); return r.width > 0 && r.height > 0 && cs.visibility !== "hidden" && cs.display !== "none"; };
            const finger = matchMedia("(pointer: coarse)").matches;
            const controls = [...document.querySelectorAll("button, a[href], [role=menuitem], input, select, textarea")].filter(vis).filter((e) => !e.closest("[inert], [aria-hidden=true]"));
            let edge = Infinity, target = Infinity, small = null, near = null;
            for (const c of controls) {
              const r = c.getBoundingClientRect();
              // On screen and drawn (a visually hidden 1px label is no control a finger meets); a pane's bar runs edge to
              // edge by design (layout-lint's bar exemption), and a View's frame is its own page.
              if (r.right <= 0 || r.left >= innerWidth || r.bottom <= 0 || r.top >= innerHeight || r.width <= 2 || r.height <= 2) continue;
              // A phone's kit list runs edge to edge with its words on the gutter (unified.css): its rows are edge to edge by design.
              const inBar = !!c.closest(".u-bar, .dlv-bar, iframe") || (innerWidth <= 600 && !!c.closest(".u-col > .u-list, .u-col > .u-sec > .u-list"));
              const e = Math.min(r.left, innerWidth - r.right);
              if (!inBar && e < edge) { edge = e; near = (c.getAttribute("aria-label") || c.textContent || c.tagName).trim().slice(0, 40); }
              const t = Math.min(r.width, r.height);
              if (finger && t < target) { target = t; small = (c.getAttribute("aria-label") || c.textContent || "").trim().slice(0, 40); }
            }
            const bar = document.querySelector(".vw-screen .u-bar, .vw-index .u-bar");
            const words = document.body.innerText;
            const orange = [...document.querySelectorAll("body *")].filter(vis).some((e) => { const m = /rgb\\((\\d+), (\\d+), (\\d+)\\)/.exec(getComputedStyle(e).color); return m && +m[1] > 200 && +m[2] > 90 && +m[2] < 170 && +m[3] < 80 && !e.closest(".lkp, .wmk, svg"); });
            return {
              bar: bar ? Math.round(bar.getBoundingClientRect().height) : null,
              edge: Number.isFinite(edge) ? Math.round(edge) : null,
              near,
              target: finger && Number.isFinite(target) ? Math.round(target) : null,
              small: finger ? small : null,
              pinnedRows: document.querySelectorAll(".col li.vw-li:not(.vw-all)").length,
              allViews: document.querySelector(".col li.vw-all")?.textContent.trim() ?? null,
              orange,
              rawId: (words.match(/\\b(spg|del|thr|prj|ask|nod)_[0-9A-HJKMNP-TV-Z]{20,}\\b/) ?? [null])[0],
              retired: (words.match(/Sidebar page|\\bNode\\b/) ?? [null])[0],
              dock: !!document.querySelector(".u-dock") && getComputedStyle(document.querySelector(".u-dock")).display !== "none",
            };
          })()`)
          .catch((e) => ({ error: String(e?.message ?? e).slice(0, 200) }));
        await app.shot(join(out, file));
        try {
          const g = await app.send("Page.captureScreenshot", { format: "webp", quality: WEBP_Q, clip: { x: 0, y: 0, width: device.width, height: device.height, scale: 0.5 } });
          writeFileSync(join(out, file.replace(/\.png$/, ".webp")), Buffer.from(g.data, "base64"));
          if (PRINT_IMG) console.log(`IMG ${file.replace(/\.png$/, ".webp")} ${g.data}`);
        } catch (e) {
          console.log(`no WebP for ${file}: ${String(e?.message ?? e).slice(0, 200)}`);
        }
        manifest.push({ file, surface: s.name, device: device.name, mode: mode.name, missing, facts });
        console.log(`${missing ? "SHOT (missing)" : "SHOT"} ${file}${missing ? `: ${missing}` : ""} ${J(facts)}`);
      }
    }
  }
} finally {
  writeFileSync(join(out, "manifest.json"), J(manifest, null, 1));
  await app.close();
}
const missed = manifest.filter((m) => m.missing);
console.log(`${manifest.length} pictures in ${out}; ${missed.length} with something missing`);
// What each picture says against the craft floors, said (never failing the run: a picture is still looked at).
for (const m of manifest) {
  const f = m.facts ?? {};
  const bad = [];
  if (f.edge !== null && f.edge !== undefined && f.edge < 8) bad.push(`a control ${f.edge}px from the window's edge (${f.near})`);
  if (f.target !== null && f.target !== undefined && f.target < 44) bad.push(`a ${f.target}px finger target (${f.small})`);
  if (f.orange) bad.push("orange outside the logo");
  if (f.rawId) bad.push(`raw id ${f.rawId}`);
  if (f.retired) bad.push(`retired word "${f.retired}"`);
  if (/^view-(screen|menu|history|about[a-z-]*|rename|move|fault)$|^pin-/.test(m.surface) && m.device === "phone" && f.dock) bad.push("the dock is up over a View");
  if (bad.length) console.log(`CHECK ${m.file}: ${bad.join("; ")}`);
}
