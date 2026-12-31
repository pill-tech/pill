// Views with badges and icons of their own in the demo hub, for the browser test and the pictures of them
// (`view-badges-browser.test.mjs`, `view-badges-shots.mjs`): each kind of badge and each kind of icon, on one project's
// sidebar, first there in this order, and one hidden View. The first says it has one fewer to decide each time it is
// opened, through `pill.badge` as a View does.

import { cmd, rows } from "./deliverables-seed.mjs";

const page = (lines, script = "") => `<main class="u-page"><ul class="u-list">${lines.map(([k, v]) => `<li class="u-row"><span class="u-main">${k}</span><span class="u-num">${v}</span></li>`).join("")}</ul></main><script>${script}pill.ready();</script>`;

/** A mark a person drew: shapes and plain paints alone. */
export const OWN_SVG = '<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24"><rect x="2" y="2" width="20" height="20" rx="6" fill="#0F766E"/><path d="M7 15l3.5-5 3 3.5L17 8" fill="none" stroke="#FFFFFF" stroke-width="2.25" stroke-linecap="round" stroke-linejoin="round"/></svg>';
/** A small picture: a disc on a ground of another colour, told at a glance from a stroke. */
export const OWN_PNG = "iVBORw0KGgoAAAANSUhEUgAAACAAAAAgCAIAAAD8GO2jAAAAUUlEQVR42mOIsJlGU8QwasGoBaMWEGfBr2sVuBAVLMBjOjF2MFBiNDHWDJwFJJmOxw4GapmOy45RC0YtGLVgwHLysCjs6FEf0KlGG21V0NoCAIEv/Qo99lc7AAAAAElFTkSuQmCC";

export const DECIDE = `pill.badge?.set({ count: 3, label: "Pull requests to decide" }).catch(() => {});`;

export function seedBadges(hub, { project: name = "Cobalt" } = {}) {
  const all = rows(hub, "project");
  const project = all.find((p) => p.name === name)?.id ?? all[0].id;
  const said = [];
  const step = (what, fn) => {
    try {
      return fn();
    } catch (e) {
      said.push(`${what}: ${String(e?.message ?? e).slice(0, 300)}`);
      return null;
    }
  };
  const at = step("keep a picture", () => {
    const up = cmd(hub, "picture.upload", { data: OWN_PNG });
    const kept = up?.result?.output?.at ?? up?.output?.at ?? up?.result?.at;
    if (!kept) throw new Error(`no picture kept: ${JSON.stringify(up)}`);
    return kept;
  });
  const VIEWS = [
    { slug: "open-prs", title: "Open PRs", icon: "git-pull-request", custom_icon: { kind: "brand", brand: "github" }, badge: { count: 4, label: "Pull requests to decide" }, html: page([["Retry failed uploads", "2 d"], ["Fix the time zone", "3 d"], ["Trim the bundle", "5 d"]], DECIDE) },
    { slug: "mentions", title: "Mentions on X", icon: "message", custom_icon: { kind: "brand", brand: "x" }, badge: { tone: "neutral", count: 12, label: "Mentions this week" }, html: page([["Launch thread", "9"], ["Pricing", "3"]]) },
    { slug: "signing", title: "Release signing", icon: "shield", badge: { icon: "check-square", label: "Waiting for your key" }, html: page([["v2.4.0", "Ready"]]) },
    { slug: "alerts", title: "Unacknowledged incidents", icon: "activity", badge: { count: 128, icon: "bug", label: "Alerts nobody has taken" }, html: page([["API latency", "P1"]]) },
    { slug: "growth", title: "Growth", icon: "bar-chart", custom_icon: { kind: "svg", svg: OWN_SVG }, badge: { tone: "neutral", count: 240, label: "Signups today" }, html: page([["Signups", "240"]]) },
    ...(at ? [{ slug: "mascot", title: "Mascot board", icon: "bookmark", custom_icon: { kind: "picture", at }, html: page([["Sketches", "6"]]) }] : []),
    { slug: "budget", title: "Budget", icon: "wallet", html: page([["Left", "$1,180"]]) },
  ];
  const row = (slug) => rows(hub, "sidebar_page").find((v) => v.slug === slug && v.project === project) ?? null;
  for (const { badge, ...v } of VIEWS) {
    step(`publish ${v.slug}`, () => cmd(hub, "sidebar_page.upsert", { project, ...v }));
    const made = row(v.slug);
    if (made && badge) step(`badge ${v.slug}`, () => cmd(hub, "sidebar_page.badge_set", { page: made.id, badge }));
  }
  // First on the sidebar, in this order, whatever the demo pinned before.
  for (const v of [...VIEWS].reverse()) {
    const first = rows(hub, "sidebar_page").filter((r) => r.project === project && r.status === "pinned").sort((a, b) => (a.rank < b.rank ? -1 : 1))[0];
    const mine = row(v.slug);
    if (first && mine && first.id !== mine.id) step(`order ${v.slug}`, () => cmd(hub, "sidebar_page.update_meta", { page: mine.id, before: first.id }));
  }
  // One hidden: with it `All views (N)` is drawn, after every pinned row.
  step("hide old-reports", () => {
    cmd(hub, "sidebar_page.upsert", { project, slug: "old-reports", title: "Old reports", icon: "file-text", html: page([["Q1", "Sent"]]) });
    cmd(hub, "sidebar_page.archive", { page: row("old-reports").id });
  });
  return { project, said, at, id: (slug) => row(slug)?.id ?? null, row };
}
