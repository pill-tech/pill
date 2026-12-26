// Views and pinned Deliverables in the demo hub, for the browser runs that look at Sidebar Pages S4 (the shot harness,
// the layout lint's Views pass): Home Views and a project's, a View an agent suggested (`status: "draft"`, from the
// thread's seat), a hidden one, one that never says it is ready (the host's fallback after 5 s), a pinned Deliverable,
// one whose Deliverable was archived after it was pinned, one whose file is not there, and an ask a View raised through
// its own bridge (`Actor::Page`). Everything through the hub's own program, as the member or as the thread.
//
// Publishing: a member's `sidebar_page.upsert` is linted, then smoke checked. The demo's only sandbox provider is a
// stand-in boat.dev (demo/seed.mjs `everyPlace`) whose plugin (`pill-sandbox-boat`) is not on the hub's path, so the
// sandboxed check cannot start and the hub publishes on its static check (`smoke: "static"`), which only asks that the
// page names `pill.ready(`. The View that never gets ready names it in a branch that never runs, so it publishes and
// then times out in the app, as a broken View would. Each step is said, not thrown: a picture names what is missing.

import { join } from "node:path";
import { DatabaseSync } from "node:sqlite";
import { cmd, hubRead, registerKept, rows } from "./deliverables-seed.mjs";

const J = JSON.stringify;

/** A page the kit takes: no colour literal, no h1, no external address, its first view drawn then `pill.ready()`. */
export function viewHtml(title, body, { ready = true } = {}) {
  const items = body.map(([k, v]) => `<li class="u-row"><span>${k}</span><span class="u-num">${v}</span></li>`).join("");
  const script = ready ? "pill.ready();" : 'if (location.hash === "#never-ready") pill.ready();';
  return `<main class="u-page"><ul class="vw-seed">${items}</ul></main><style>.vw-seed{list-style:none;margin:0;padding:0}.vw-seed .u-row{display:flex;justify-content:space-between;border-bottom:1px solid var(--u-rule)}</style><script>${script}</script>`;
}

export const HOME_VIEWS = [
  { slug: "habits", title: "Habits", icon: "check-square", layout: "reading", body: [["Walk", "5 of 7"], ["Read", "3 of 7"], ["Stretch", "6 of 7"]] },
  { slug: "cash-flow", title: "Cash flow", icon: "wallet", body: [["In", "12,400"], ["Out", "9,860"], ["Left", "2,540"]] },
  { slug: "workouts", title: "Workouts", icon: "activity", body: [["Monday", "Run 5 km"], ["Wednesday", "Rows"], ["Friday", "Swim"]] },
];
export const PROJECT_VIEWS = [
  { slug: "release-board", title: "Release board", icon: "kanban", layout: "full", body: [["Ready", "4"], ["In review", "2"], ["Blocked", "1"]] },
  { slug: "open-bugs", title: "Open bugs", icon: "bug", body: [["Crash on start", "P1"], ["Slow sync", "P2"], ["Typo", "P3"]] },
  { slug: "build-times", title: "Build times", icon: "bar-chart", body: [["Mean", "7 min"], ["P95", "12 min"], ["Runs", "182"]] },
  { slug: "pull-requests", title: "Pull requests", icon: "git-pull-request", body: [["Open", "9"], ["Merged today", "3"]] },
];

/** The project's id by name, else the first. */
function projectOf(hub, name) {
  const all = rows(hub, "project");
  return (name ? all.find((p) => p.name === name)?.id : null) ?? all[0]?.id ?? null;
}

/** The row of a View on a sidebar, by its slug. */
const viewRow = (hub, project, slug) => rows(hub, "sidebar_page").find((v) => (v.project ?? null) === (project ?? null) && v.slug === slug) ?? null;

/**
 * Seeds every kind of row the S4 surfaces draw. `project` names the project the project's rows go to (the first when
 * left out); `empty` a project left with none (for All views' empty state). Returns what it made, by slug, and `said`:
 * each step that did not go through, with the hub's words.
 */
export function seedViews(hub, { project: projectName = "Cobalt", empty: emptyName = "Field notes" } = {}) {
  const said = [];
  const step = (what, fn) => {
    try {
      return fn();
    } catch (e) {
      said.push(`${what}: ${String(e?.message ?? e).slice(0, 400)}`);
      return null;
    }
  };
  const project = projectOf(hub, projectName);
  const empty = rows(hub, "project").find((p) => p.name === emptyName && p.id !== project)?.id ?? null;
  const out = { project, empty, home: [], views: [], draft: null, hidden: null, crash: null, pin: null, archivedPin: null, unavailablePin: null, deliverable: null, archivedDeliverable: null, loose: null, thread: null, asks: [], said };

  const publish = (v, scope, extra = {}, thread) =>
    step(`publish ${v.slug}`, () => {
      if (viewRow(hub, scope, v.slug)) return v.slug;
      cmd(hub, "sidebar_page.upsert", { ...(thread ? {} : scope ? { project: scope } : { home: true }), slug: v.slug, title: v.title, icon: v.icon, ...(v.layout ? { layout: v.layout } : {}), html: viewHtml(v.title, v.body, extra), ...(v.status ? { status: v.status } : {}) }, thread);
      return viewRow(hub, scope, v.slug) ? v.slug : (said.push(`publish ${v.slug}: no row after the publish`), null);
    });

  // ------------------------------------------------------------------ Home's and the project's Views
  for (const v of HOME_VIEWS) if (publish(v, null)) out.home.push(v.slug);
  if (project) for (const v of PROJECT_VIEWS) if (publish(v, project)) out.views.push(v.slug);

  // ------------------------------------------------------------------ a hidden one, and one that never gets ready
  if (project) {
    const hidden = { slug: "old-roadmap", title: "Old roadmap", icon: "compass", body: [["Q1", "Shipped"], ["Q2", "Moved"]] };
    if (publish(hidden, project)) {
      const row = viewRow(hub, project, hidden.slug);
      if (row && row.status !== "archived") step("hide old-roadmap", () => cmd(hub, "sidebar_page.archive", { page: row.id }));
      out.hidden = hidden.slug;
    }
    // One that worked at v1 and stops getting ready at v2: its fallback offers Roll back to v1, and History has two.
    const crash = { slug: "flaky-tracker", title: "Flaky tracker", icon: "terminal", body: [["Flaky", "3 tests"], ["Quarantined", "1"]] };
    if (publish(crash, project)) {
      const row = viewRow(hub, project, crash.slug);
      if (row && row.version === 1) {
        step("flaky-tracker v1 ready", () => cmd(hub, "sidebar_page.ready_ack", { page: row.id, version: 1 }));
        step("flaky-tracker v2", () => cmd(hub, "sidebar_page.upsert", { project, slug: crash.slug, title: crash.title, icon: crash.icon, html: viewHtml(crash.title, [["Never", "ready"]], { ready: false }), note: "Group by owner" }));
      }
      const now = viewRow(hub, project, crash.slug);
      if (now && now.version >= 2 && now.last_good_version === 1) out.crash = crash.slug;
      else said.push(`flaky-tracker: v${now?.version ?? "?"} with last good ${now?.last_good_version ?? "none"} (wanted v2 with last good 1)`);
    }
    // Open bugs at v2, so History has a version to Revert to.
    const bugs = viewRow(hub, project, "open-bugs");
    if (bugs && bugs.version === 1)
      step("open-bugs v2", () => cmd(hub, "sidebar_page.upsert", { project, slug: "open-bugs", title: "Open bugs", icon: "bug", html: viewHtml("Open bugs", [["Crash on start", "P1"], ["Slow sync", "P2"], ["Typo", "P3"], ["Flaky upload", "P2"]]), note: "Added Flaky upload" }));
  }

  // ------------------------------------------------------------------ a View an agent suggested, from its thread
  if (project) {
    const title = `Views suggestion ${Date.now().toString(36)}`;
    const thread = step("the suggesting thread", () => {
      cmd(hub, "thread.create", { project, title, harness: "claude-code" });
      return rows(hub, "thread").find((t) => t.title === title)?.id ?? null;
    });
    out.thread = thread;
    if (thread) {
      const draft = { slug: "deploy-calendar", title: "Deploy calendar", icon: "calendar", status: "draft", body: [["Tue", "Gateway"], ["Thu", "Hub"]] };
      if (publish(draft, project, {}, thread)) {
        out.draft = draft.slug;
        const row = viewRow(hub, project, draft.slug);
        if (row && !row.created_by_thread) said.push("draft: the row names no created_by_thread (the thread's seat did not count as the thread)");
      }
    }
  }

  // ------------------------------------------------------------------ pinned Deliverables
  if (project) {
    const thread = out.thread;
    const kept = (name, text) =>
      step(`deliverable ${name}`, () => registerKept(hub, { project, thread, name, mime: "text/markdown", bytes: Buffer.from(text, "utf8") }));
    const pin = (deliverable, slug, title) =>
      step(`pin ${slug}`, () => {
        if (!viewRow(hub, project, slug)) cmd(hub, "sidebar_page.upsert", { deliverable, project, slug, title });
        return viewRow(hub, project, slug) ? slug : (said.push(`pin ${slug}: no row after the pin`), null);
      });
    if (thread) {
      const d = kept("Launch plan.md", "# Launch plan\n\n## Dates\n\n- Beta on the 3rd\n- Launch on the 17th\n\n## Owners\n\n| Part | Owner |\n| --- | --- |\n| Site | Maya Lin |\n| Press | Devon Park |\n");
      if (d) {
        out.deliverable = d;
        out.pin = pin(d, "launch-plan", "Launch plan");
      }
      // One that is pinned nowhere: its More offers Pin to sidebar.
      out.loose = kept("Release notes.md", "# Release notes\n\n- Views in the sidebar\n- Pinned Deliverables\n");
      const a = kept("Q3 review.md", "# Q3 review\n\nWhat shipped, what slipped, and why.\n");
      if (a) {
        out.archivedDeliverable = a;
        out.archivedPin = pin(a, "q3-review", "Q3 review");
        // Archived after it was pinned: the pin stays, and opens read-only with Restore and Unpin from sidebar.
        step("archive Q3 review", () => {
          try {
            cmd(hub, "deliverable.archive", { deliverable: a, archived: true });
          } catch {
            cmd(hub, "deliverable.archive", { deliverable: a, archived: true }, thread);
          }
        });
      }
    } else said.push("no thread: no pinned Deliverables");
    // A file on the Studio machine that is not there: its pin says Deliverable unavailable.
    const node = rows(hub, "node").find((n) => /studio/i.test(String(n.name ?? "")))?.id ?? rows(hub, "node").find((n) => !n.revoked)?.id ?? null;
    if (node) {
      const reg = step("register a missing file", () => cmd(hub, "deliverable.register", { project, name: "Missing budget.md", media_type: "text/markdown", source: { kind: "node", node, path: "/nowhere/pill-demo/Missing budget.md" } }));
      const id = reg && (J(reg).match(/"(del_[0-9A-HJKMNP-TV-Z]{26})"/) ?? [])[1];
      if (id) out.unavailablePin = pin(id, "missing-budget", "Missing budget");
    } else said.push("no node: no unavailable pin");
  }

  // ------------------------------------------------------------------ asks a View raised, through its own bridge
  const raise = (scope, slug, title, question) =>
    step(`ask from ${slug}`, () => {
      const row = viewRow(hub, scope, slug);
      if (!row) throw new Error("no such View");
      if (rows(hub, "ask").some((a) => a.title === title && a.state === "open")) return title;
      // The hub answers `sidebar_page.call` only for a member connected through the app (a View's bridge), never the
      // CLI: a harness with a browser raises these from the open app instead (sidebar-views-s4-shots.mjs).
      try {
        hubRead(hub, "sidebar_page.call", { page: row.id, version: row.version, tool: "ask.raise", args: { title, parts: [{ id: "c", kind: "choice", question, options: [{ id: "yes", label: "Yes" }, { id: "no", label: "Not now" }] }] } });
      } catch {
        said.push(`ask from ${slug}: raised from the app, not the CLI (a View's ask needs a connected member)`);
        return null;
      }
      return rows(hub, "ask").some((a) => a.title === title) ? title : (said.push(`ask from ${slug}: not raised`), null);
    });
  if (project && out.views.includes("open-bugs")) {
    const t = raise(project, "open-bugs", "Close the stale bugs?", "Close the three bugs untouched for 90 days?");
    if (t) out.asks.push({ title: t, scope: project, view: "open-bugs" });
  }
  if (out.home.includes("habits")) {
    const t = raise(null, "habits", "Log today's walk?", "Log today's walk in Habits?");
    if (t) out.asks.push({ title: t, scope: null, view: "habits" });
  }
  return out;
}

/** The thread `seedAboutViews`' growth board was made in: a name long enough to wrap in About this view. */
export const ABOUT_THREAD = "Cutover Handoff & v1.0.0 pill.dev Go-Live Coordination";
/** One whose name fits on one line, for the target it leaves a finger (`seedAboutViews`' `short`). */
export const ABOUT_SHORT_THREAD = "Launch week";
export const ABOUT_ACTIONS = [
  { name: "refresh-growth-metrics", dataset: "growth-metrics", node: "Studio server", approved: true },
  { name: "sync-signups", dataset: "signups-by-channel", node: "Studio server", approved: true },
  { name: "publish-weekly-summary", dataset: null, node: "Home server", approved: false },
];

const [MIN, HOUR] = [60_000, 3_600_000];
/** `seedAboutViews`' `data`: its datasets by name, as About this view says each. `sync-quotas`' machine never connects. */
export const ABOUT_DATA = [
  { name: "deals", state: "Up to date", ago: 5 * MIN, age: "Updated 5 min ago", stale_after_ms: HOUR },
  { name: "forecast", state: "Out of date", ago: 26 * HOUR, age: "Updated yesterday", stale_after_ms: HOUR },
  { name: "invoices", state: "Refresh failed", ago: 3 * HOUR, age: "Updated 3 h ago", error: "timed out" },
  { name: "regional-quotas", state: "Waits for its machine", age: "No data yet" },
];
const ABOUT_DATA_ACTIONS = [
  { name: "refresh-deals", dataset: "deals", node: "Studio server", approved: true },
  { name: "rebuild-forecast", dataset: "forecast", node: "Studio server", approved: true },
  { name: "sync-quotas", dataset: "regional-quotas", node: "Field laptop", approved: true },
];

/**
 * Two Views with actions for About this view (`view-about` alone has none): a growth board made in a thread with a long
 * name, two datasets and three actions (two approved, one waiting), and one with as many actions as a View may hold, their
 * names as long as they may be. Published while the workspace asks before commands, so nothing is approved by its publish
 * and no machine is asked anything; then the approved ones are, by the member. `short` adds a third, made in a thread whose
 * name takes one line, and `data` one whose datasets are filled (`ABOUT_DATA`), each last filled as long ago as it says:
 * put in the hub, then dated in its record's own file, as nothing fills one in the past. Its last waits for a machine once
 * `awaitQuotas` asks. Left out, the sidebar holds the two. Returns their slugs, or null with why in `said`.
 */
export function seedAboutViews(hub, project, { short = false, data = false } = {}) {
  const said = [];
  const out = { growth: null, many: null, short: null, data: null, thread: null, said };
  const node = (name) => rows(hub, "node").find((n) => n.name === name && !n.revoked)?.id ?? rows(hub, "node").find((n) => !n.revoked)?.id;
  const publish = (slug, title, icon, actions, thread) => {
    if (!viewRow(hub, project, slug)) {
      const sent = actions.map((a) => ({ name: a.name, interpreter: "sh", script: `echo '{"action":"${a.name}"}'\n`, target_node: node(a.node), ...(a.dataset ? { dataset: a.dataset } : {}) }));
      cmd(hub, "sidebar_page.upsert", { ...(thread ? {} : { project }), slug, title, icon, html: viewHtml(title, [["Signups", "1,284"], ["Activated", "61%"], ["Paid", "312"]]), actions: sent }, thread);
    }
    const row = viewRow(hub, project, slug);
    for (const a of actions.filter((x) => x.approved)) cmd(hub, "sidebar_page.action_approve", { page: row.id, action: a.name });
    return slug;
  };
  try {
    cmd(hub, "workspace.set_asks_first", { asks_first: "commands" });
    const threadOf = (title) => {
      if (!rows(hub, "thread").some((t) => t.title === title)) cmd(hub, "thread.create", { project, title, harness: "claude-code" });
      return rows(hub, "thread").find((t) => t.title === title)?.id ?? null;
    };
    out.thread = threadOf(ABOUT_THREAD);
    out.growth = publish("growth", "Growth", "bar-chart", ABOUT_ACTIONS, out.thread);
    const many = Array.from({ length: 16 }, (_, i) => ({ name: `rebuild-regional-activation-cohorts-${String(i + 1).padStart(4, "0")}`, dataset: `regional-activation-cohorts-by-week-${String(i + 1).padStart(4, "0")}`, node: "Studio server", approved: i % 2 === 0 }));
    out.many = publish("cohorts", "Cohorts", "activity", many, null);
    if (short) out.short = publish("launch-week", "Launch week", "calendar", ABOUT_ACTIONS.slice(0, 2), threadOf(ABOUT_SHORT_THREAD));
    if (data) {
      if (!rows(hub, "node").some((n) => n.name === "Field laptop")) cmd(hub, "node.pair", { name: "Field laptop", public_key: `sha256:${"7a".repeat(32)}` });
      const slug = publish("pipeline", "Pipeline", "activity", ABOUT_DATA_ACTIONS, out.thread);
      const page = viewRow(hub, project, slug).id;
      const filled = ABOUT_DATA.filter((d) => d.ago);
      for (const d of filled) {
        cmd(hub, "sidebar_page.dataset_put", { page, name: d.name, data: { n: 1 }, ...(d.stale_after_ms ? { stale_after_ms: d.stale_after_ms } : {}) });
        if (d.error) cmd(hub, "sidebar_page.dataset_put", { page, name: d.name, error: d.error });
      }
      const db = new DatabaseSync(join(hub, "record.db"));
      try {
        db.exec("PRAGMA busy_timeout = 10000");
        // An integer, as the hub's own times are: a number bound here is a REAL, and the hub reads no entry with one.
        const date = db.prepare("UPDATE r_sidebar_page_entry SET body = json_set(body, '$.dataset.last_good.at', CAST(? AS INTEGER)) WHERE page = ? AND kind = 'dataset' AND key = ?");
        for (const d of filled) if (Number(date.run(Date.now() - d.ago, page, d.name).changes) !== 1) throw new Error(`${d.name} was not dated`);
      } finally {
        db.close();
      }
      const read = hubRead(hub, "sidebar_page.read", { page }).datasets ?? [];
      for (const d of filled) if (!read.some((r) => r.name === d.name && r.last_good?.at)) throw new Error(`${d.name} is not read back: ${J(read).slice(0, 300)}`);
      out.data = slug;
    }
  } catch (e) {
    said.push(String(e?.message ?? e).slice(0, 600));
  } finally {
    try {
      cmd(hub, "workspace.set_asks_first", { asks_first: "nothing" });
    } catch (e) {
      said.push(String(e?.message ?? e).slice(0, 300));
    }
  }
  return out;
}

/** Asks `seedAboutViews`' `data` View for the dataset whose machine is away, from the open app `run` evaluates in: it waits. */
export async function awaitQuotas(run, hub, project) {
  const page = viewRow(hub, project, "pipeline").id;
  const got = await run(`__pill.the().read("sidebar_page.action_run", ${J({ page, action: "sync-quotas" })}).then((x) => x, (e) => ({ error: String(e?.message ?? e) }))`);
  if (got?.state !== "waiting") throw new Error(`sync-quotas does not wait: ${J(got).slice(0, 400)}`);
}
