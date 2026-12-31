// The Views the Customize runs open (view-customize-browser.test.mjs, view-customize-shots.mjs), on a demo hub: a release
// tracker with every kind of setting, which hears a change of them where it stands; a digest with a few, which does not, so
// it is loaded again; a View with none and several versions; and one with an action, so its bar has Refresh. All through the
// hub's own program as the member, but for what only the hub makes: a built-in lineage, and a second member.

import { join } from "node:path";
import { DatabaseSync } from "node:sqlite";
import { cmd, rows } from "./deliverables-seed.mjs";
import { viewHtml } from "./views-seed.mjs";

const J = JSON.stringify;

/** The reader every stock View has (`skPrefs`, fixtures/stock-kit3/parts.js), as a View's own script would hold it. */
const READER = `var skPrefs=(function(){var el=document.getElementById("pill-customize"),heard=[];var read=function(){var out={};try{var c=JSON.parse(el.textContent),v=c.values||{};c.controls.forEach(function(k){out[k.id]=k.id in v?v[k.id]:k["default"];});}catch(e){}return out;};var p={now:read(),follow:function(fn){heard.push(fn);}};document.addEventListener("pill:customize",function(){p.now=read();heard.forEach(function(fn){fn(p.now);});});return p;})();`;

export const SERVICES = [
  { service: "checkout-api", owner: "Payments", version: "2026.12.3", checks: "12 passed", rollback: "Ready", age: 3 },
  { service: "payments-gateway", owner: "Payments", version: "2026.12.1", checks: "9 passed", rollback: "Ready", age: 9 },
  { service: "search-indexer", owner: "Search", version: "2026.11.8", checks: "1 failed", rollback: "None", age: 22 },
  { service: "notifications", owner: "Messaging", version: "2026.12.2", checks: "7 passed", rollback: "Ready", age: 5 },
  { service: "auth-service", owner: "Identity", version: "2026.12.3", checks: "14 passed", rollback: "Ready", age: 2 },
  { service: "media-store", owner: "Platform", version: "2026.10.4", checks: "3 passed", rollback: "None", age: 41 },
  { service: "billing-export", owner: "Payments", version: "2026.12.2", checks: "6 passed", rollback: "Ready", age: 6 },
];
export const LONG_TITLE = "Accounts by region, stage and customer, the whole year";
const COLUMNS = [["owner", "Owner"], ["version", "Version"], ["checks", "Checks"], ["rollback", "Rollback"]];
const START = { id: "start", at: "show", type: "choice", label: "Opens on", options: [["all", "All"], ["stale", "Stale"]], default: "all" };
const SORT = { id: "sort", at: "layout", type: "choice", label: "Sort", options: [["service", "Service"], ["owner", "Owner"], ["age", "Oldest first"], ["version", "Version"]], default: "service" };
const OWNERS = { id: "owners", at: "show", type: "set", label: "Owners", from: { dataset: "services", field: "owner" }, default: [] };

export const TRACKER = {
  v: 1,
  live: true,
  controls: [
    START,
    OWNERS,
    { id: "stale_days", at: "show", type: "number", label: "Stale after", unit: "days", min: 1, max: 90, default: 14 },
    SORT,
    { id: "columns", at: "layout", type: "set", order: true, label: "Columns", options: COLUMNS, default: COLUMNS.map(([v]) => v) },
    { id: "compact", at: "layout", type: "toggle", label: "Compact rows", default: false },
    { id: "heading", at: "layout", type: "text", label: "Heading", default: "Services" },
    { id: "badge", at: "badge", type: "choice", label: "Counts", options: [["none", "Nothing"], ["stale", "Stale"], ["failed", "Failed"]], default: "none" },
  ],
};
/** A set whose data has nothing, one whose slot no source is given for, one whose dataset is not there, and one with very many. */
export const ODD = {
  v: 1,
  live: true,
  controls: [
    { ...OWNERS, id: "teams", label: "Teams", from: { dataset: "teams", field: "team" } },
    { ...OWNERS, id: "regions", label: "Regions", from: { dataset: "not_filled", field: "region" } },
    { ...OWNERS, id: "stages", label: "Stages", from: { slot: "matrix", field: "stage" } },
    { ...OWNERS, id: "customers", label: "Customers", from: { dataset: "customers", field: "name" } },
    { ...SORT, id: "group", label: "The very longest name a setting may have", options: [["service", "By service"], ["owner", "By the team that owns the service"], ["none", "None"]], default: "none" },
  ],
};

const block = (b) => `<script type="application/json" id="pill-customize">\n${J(b)}\n</script>\n`;

/** The tracker's page: every setting of it changes what is drawn. `boots` counts its own loads, so a run can tell a reload. */
export function trackerHtml(settings = TRACKER) {
  return `${settings ? block(settings) : ""}<main class="u-page"><section class="u-sec"><h2 id="h"></h2><table class="u-table"><thead><tr id="hd"></tr></thead><tbody id="b"></tbody></table></section></main>
<style>.tight td{padding-block:4px}.tall{height:1400px}</style>
<script>
${READER}
var ROWS=${J(SERVICES)},NAMES=${J(Object.fromEntries(COLUMNS))};
window.boot=Math.random();
var cell=function(tag,words){var e=document.createElement(tag);e.textContent=words;return e;};
var draw=function(){
  var p=skPrefs.now,cols=p.columns||${J(COLUMNS.map(([v]) => v))};
  var rows=ROWS.filter(function(r){return (p.start!=="stale"||r.age>=(p.stale_days||14))&&(!(p.owners||[]).length||p.owners.indexOf(r.owner)>=0);});
  rows.sort(function(a,b){return p.sort==="age"?b.age-a.age:String(a[p.sort||"service"]).localeCompare(String(b[p.sort||"service"]));});
  document.getElementById("h").textContent=p.heading||"Services";
  var hd=document.getElementById("hd"),b=document.getElementById("b");
  hd.replaceChildren(cell("th","Service"));cols.forEach(function(c){hd.append(cell("th",NAMES[c]));});
  b.replaceChildren.apply(b,rows.map(function(r){var tr=document.createElement("tr");tr.append(cell("td",r.service));cols.forEach(function(c){tr.append(cell("td",r[c]));});return tr;}));
  b.parentElement.classList.toggle("tight",!!p.compact);
};
skPrefs.follow(draw);draw();pill.ready();
</script>`;
}

/** A page that hears no change of its settings: loaded again for one. Tall, so where it was scrolled to can be told. */
export function digestHtml() {
  return `${block({ v: 1, controls: [START, { ...SORT, id: "period", label: "Period", options: [["day", "Day"], ["week", "Week"]], default: "week" }] })}<main class="u-page"><h2 id="h"></h2><div class="tall"></div><input class="u-input" id="note" aria-label="Note"></main><style>.tall{height:1600px}</style>
<script>${READER}
window.boot=Math.random();document.getElementById("h").textContent="Digest by the "+(skPrefs.now.period||"week");pill.ready();</script>`;
}

/** A View whose one setting is called `id`, and was called `was` before: for what is kept under both. */
export const renamedHtml = (id, was = []) => `${block({ v: 1, live: true, controls: [{ id, at: "show", type: "choice", label: "Opens on", options: [["alpha", "Alpha"], ["beta", "Beta"], ["gamma", "Gamma"]], default: "alpha", ...(was.length ? { was } : {}) }] })}<main class="u-page"><h2 id="h"></h2></main>
<script>${READER}
var draw=function(){document.getElementById("h").textContent=skPrefs.now[${J(id)}];};skPrefs.follow(draw);window.boot=Math.random();draw();pill.ready();</script>`;

export const SECOND_MEMBER = "mem_01KDEM0SEC0ND0MEMBER000000";

const edit = (hub, fn) => {
  const db = new DatabaseSync(join(hub, "record.db"));
  try {
    db.exec("PRAGMA busy_timeout = 10000");
    return fn(db);
  } finally {
    db.close();
  }
};

/** A second person in the workspace, as one signed in to the hub would be. The hub is started again to read them. */
export async function addMember(app) {
  edit(app.hub, (db) => {
    const mine = db.prepare("SELECT * FROM r_member LIMIT 1").get();
    const theirs = { ...mine, id: SECOND_MEMBER, body: J({ ...JSON.parse(mine.body), id: SECOND_MEMBER, name: "Robin Example", role: "member" }) };
    const columns = Object.keys(theirs);
    db.prepare(`INSERT OR REPLACE INTO r_member (${columns.map((c) => `"${c}"`).join(", ")}) VALUES (${columns.map(() => "?").join(", ")})`).run(...Object.values(theirs));
  });
  await app.restartHub();
  // Named by the hub, so the row reaches a page that holds a copy from before it.
  cmd(app.hub, "member.rename", { member: SECOND_MEMBER, name: "Robin Lane" });
}

/** Publishes them on a project's sidebar; answers their rows by slug, read as they are asked for. */
export function seedCustomize(hub, project) {
  const row = (slug) => rows(hub, "sidebar_page").find((r) => r.slug === slug && (r.project ?? null) === project);
  const put = (v) => cmd(hub, "sidebar_page.upsert", { project, ...v });
  const fill = (slug, name, data) => cmd(hub, "sidebar_page.dataset_put", { page: row(slug).id, name, data });
  put({ slug: "release-tracker", title: "Release tracker", icon: "table", layout: "full", html: trackerHtml(), note: "Services by owner" });
  fill("release-tracker", "services", SERVICES);
  // As the hub's own registry makes one: the row then put again by the hub, so every device reads it.
  edit(hub, (db) => {
    const { id } = row("release-tracker");
    const body = JSON.parse(db.prepare("SELECT body FROM r_sidebar_page WHERE id = ?").get(id).body);
    body.origin = { template_id: "software_devops.release_readiness", template_version: "2.0.0", base_sha256: body.bundle_sha256, state: "built_in" };
    db.prepare("UPDATE r_sidebar_page SET body = ? WHERE id = ?").run(J(body), id);
  });
  cmd(hub, "sidebar_page.update_meta", { page: row("release-tracker").id, title: "Release readiness" });
  put({ slug: "two-menus", title: "Release calendar", icon: "calendar", layout: "wide", html: `${block({ v: 1, controls: [{ ...SORT, id: "group", label: "Group" }, SORT, { ...START, id: "period", label: "Period", options: [["day", "Every day"], ["week", "Every week"], ["month", "Every month"]], default: "week" }] })}<main class="u-page"><h2>Releases</h2></main><script>pill.ready();</script>` });
  put({ slug: "weekly-digest", title: "Weekly digest", icon: "calendar", layout: "wide", html: digestHtml() });
  put({ slug: "odd-settings", title: "Accounts by region", icon: "users", layout: "wide", html: trackerHtml(ODD), contracts: [{ slot: "matrix", contract: "work.items@1", mode: "read_only", optional: true }] });
  // As long a name as a member may give one: a publish holds its own to fewer.
  cmd(hub, "sidebar_page.update_meta", { page: row("odd-settings").id, title: LONG_TITLE });
  fill("odd-settings", "teams", []);
  fill("odd-settings", "customers", Array.from({ length: 60 }, (_, i) => ({ name: `${["Northwind", "Contoso", "Fabrikam", "Initech", "Globex", "Umbrella"][i % 6]} ${["Retail", "Labs", "Energy", "Foods", "Freight", "Studios", "Health", "Media", "Rail", "Paper"][Math.floor(i / 6)]}` })));
  // None of its own, and four versions.
  for (const [n, note] of [[2, null], [3, "Owner column"], [5, "Days open"], [7, "Sorted by priority"]]) put({ slug: "plain-view", title: "Open bugs", icon: "bug", layout: "wide", html: viewHtml("Open bugs", [["Crash on start with no network", "P1"], ["Slow sync after a long sleep", "P2"], ["Upload stalls at 99%", "P2"], ["Search misses archived docs", "P2"], ["Wrong time zone in the digest", "P2"], ["Typo in the invite email", "P3"], ["Dark table header too faint", "P3"]].slice(0, n)), ...(note ? { note } : {}) });
  const node = rows(hub, "node").find((n) => !n.revoked).id;
  // Published while the workspace asks before commands, so no machine is asked anything and its action waits for approval.
  cmd(hub, "workspace.set_asks_first", { asks_first: "commands" });
  put({ slug: "with-refresh", title: "Release readiness", icon: "activity", layout: "full", html: trackerHtml(), actions: [{ name: "refresh-services", interpreter: "sh", script: "echo '[]'\n", target_node: node, dataset: "services" }] });
  cmd(hub, "workspace.set_asks_first", { asks_first: "nothing" });
  fill("with-refresh", "services", SERVICES);
  return row;
}
