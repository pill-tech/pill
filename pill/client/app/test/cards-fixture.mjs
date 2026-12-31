// The stand-in pill.link cards the screenshots draw (PC-3's In-app chat, PC-3b's threads and discussions): nine cards
// of every kind, and a mini-app's page as the hub hands it to the app (its own policy, then its own bridge, both read
// from crates/hub/src/cards/app.rs). Shared by `in-app-cards-shots.mjs` and `thread-cards-shots.mjs`.

import { readFileSync } from "node:fs";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";

export const DAY = 86_400_000;
export const id = (n) => `crd_01JDPC3000000000000000${String(n).padStart(4, "0")}`;
export const now = Date.now();
export const view = (n, kind, subkind, title, more = {}) => ({ id: id(n), url: null, version: 1, project: null, thread: "thr_stand_in", kind, subkind, title, visibility: "in_app_only", og_mode: "rich", password: false, status: "active", created_at: now - DAY, updated_at: now - DAY, expires_at: null, revoked_at: null, ...more });
export const pub = (n, days, more = {}) => ({ visibility: "public_link", url: `https://pill.link/c/0123456789abcdef/stand-in-${n}/`, expires_at: days == null ? null : now + days * DAY - 3_600_000, ...more });
export const pts = (n, start, drift, wobble) => Array.from({ length: n }, (_, i) => [now - (n - i) * 3_600_000, +(start + drift * i + wobble * Math.sin(i * 1.7)).toFixed(2)]);

/** The mini-app's page, as the hub hands it to the app: the bridge first (`cards::app::BRIDGE`, in short), then the page. */
// The hub's own bridge, read from its source (`cards::app::BRIDGE`): what the hub puts first in every card page.
export const BRIDGE = /pub const BRIDGE: &str = r#"([\s\S]*?)"#;/.exec(readFileSync(resolve(dirname(fileURLToPath(import.meta.url)), "../../../crates/hub/src/cards/app.rs"), "utf8"))[1];
// And the policy it puts before the bridge (`cards::app::PAGE_POLICY`), so the shots draw the page exactly as handed.
export const POLICY = /pub const PAGE_POLICY: &str = r#"([\s\S]*?)"#;/.exec(readFileSync(resolve(dirname(fileURLToPath(import.meta.url)), "../../../crates/hub/src/cards/app.rs"), "utf8"))[1];
// And what it puts after both in a page made with `kit: 1` (`cards::app::KIT`): the two files the hub is built with.
const kit = (f) => readFileSync(resolve(dirname(fileURLToPath(import.meta.url)), "../../../crates/hub/src/cards/kit", f), "utf8");
export const KIT = `<style>${kit("kit.css")}</style><script>${kit("kit.js")}</script>`;
/** An agent's own page as the hub hands it to the app when it was made with `kit: 1` (`cards::app::with_bridge`). */
export const withKit = (own, before = "") => `<!doctype html>${POLICY}${BRIDGE}${before}${KIT}${own}`;
export const POLL = `<!doctype html>${POLICY}${BRIDGE}<html><head><meta name="color-scheme" content="light dark"><style>
:root{color-scheme:light dark;--ink:#16160f;--soft:#5a5c54;--well:#efefea;--on:#16160f;--on-ink:#fff}
@media (prefers-color-scheme:dark){:root{--ink:#f4f4f1;--soft:#9fa197;--well:#2a2b27;--on:#f4f4f1;--on-ink:#121311}}
*{box-sizing:border-box;margin:0}body{font:15px/20px -apple-system,system-ui,sans-serif;color:var(--ink);background:transparent;padding:14px}
.q{font-weight:600;margin-bottom:8px}button{display:flex;justify-content:space-between;width:100%;height:40px;margin-top:8px;padding:0 14px;border:0;border-radius:12px;background:var(--well);color:var(--ink);font:inherit;align-items:center}
button b{font-variant-numeric:tabular-nums;color:var(--soft);font-weight:500}button.on{background:var(--on);color:var(--on-ink)}button.on b{color:inherit}
</style></head><body><div class="q">Where for Thursday's team lunch?</div>
<button data-c="Zuma">Zuma <b>4</b></button><button data-c="Tresind">Tresind <b>3</b></button><button data-c="Bait Maryam">Bait Maryam <b>2</b></button>
<script>document.querySelectorAll('button').forEach(function(b){b.onclick=function(){document.querySelectorAll('button').forEach(function(x){x.classList.remove('on')});b.classList.add('on');fetch('action',{method:'POST',body:JSON.stringify({choice:b.dataset.c})})}})</script></body></html>`;

/** A made-up landing hero, drawn (no one's file). */
export const HERO = `data:image/svg+xml;base64,${Buffer.from(
  `<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 800 450"><defs><linearGradient id="g" x1="0" y1="0" x2="1" y2="1"><stop offset="0" stop-color="#1e2a3a"/><stop offset="1" stop-color="#3e6a8a"/></linearGradient></defs><rect width="800" height="450" fill="url(#g)"/><rect x="60" y="70" width="380" height="34" rx="6" fill="#f4f4f1" opacity=".92"/><rect x="60" y="122" width="300" height="16" rx="5" fill="#f4f4f1" opacity=".55"/><rect x="60" y="148" width="250" height="16" rx="5" fill="#f4f4f1" opacity=".55"/><rect x="60" y="196" width="140" height="40" rx="20" fill="#f4f4f1"/><rect x="480" y="60" width="260" height="330" rx="22" fill="#121311" opacity=".55"/><rect x="500" y="90" width="220" height="120" rx="12" fill="#22894b" opacity=".75"/><rect x="500" y="226" width="160" height="12" rx="4" fill="#f4f4f1" opacity=".6"/><rect x="500" y="248" width="200" height="12" rx="4" fill="#f4f4f1" opacity=".4"/></svg>`,
).toString("base64")}`;

/** The nine cards, of `project` (none: of no project) and made by `thread` (the In-app chat's stand-in by default). */
export function cards(project = null, thread = "thr_stand_in") {
  const made = (c) => ({ ...c, card: { ...c.card, project: c.card.project ?? project, thread } });
  return [
    {
      card: view(1, "structured", "price", "ENBD share price", pub(1, 6, { password: true, project })),
      content: { kind: "structured", template: "price", title: "ENBD share price", subtitle: "Dubai Financial Market", data: { value: 22.85, currency: "AED", decimals: 2, range: "1M", series: { "1D": { points: pts(12, 22.4, 0.04, 0.05), prev: 22.5 }, "1M": { points: pts(30, 21.2, 0.055, 0.25) }, "1Y": { points: pts(52, 17.5, 0.1, 0.6) } }, rows: [{ label: "Market cap", value: "AED 144.3B" }, { label: "P/E", value: "6.8" }, { label: "Dividend", value: "4.4%", tone: "up" }] } },
    },
    {
      card: view(2, "structured", "stat", "Weight", pub(2, 7, { project })),
      content: { kind: "structured", template: "stat", title: "Weight", subtitle: "", summary: "", data: { value: 81.4, unit: "kg", decimals: 1, change: -1.2, change_note: "vs last month", points: [83.1, 82.9, 82.6, 82.8, 82.3, 82.0, 81.9, 81.7, 81.8, 81.4], stats: [{ label: "Low", value: "81.2" }, { label: "High", value: "83.4" }, { label: "Goal", value: "78.0" }] } },
    },
    {
      card: view(3, "structured", "compare", "Flats in Dubai Marina"),
      content: { kind: "structured", template: "compare", title: "Flats in Dubai Marina", data: { best_by: "Rent", best_label: "Best value", verdict: "Lowest rent with a short commute", options: [{ name: "Marina Gate 2", values: { Rent: "AED 9,500", Size: "84 m2", Commute: "18 min" } }, { name: "Silverene B", values: { Rent: "AED 8,200", Size: "78 m2", Commute: "22 min" }, note: "Pool view, 12th floor" }, { name: "Bay Central", values: { Rent: "AED 8,900", Size: "80 m2", Commute: "15 min" } }] } },
    },
    {
      card: view(4, "structured", "list", "Groceries for Friday"),
      content: { kind: "structured", template: "list", title: "Groceries for Friday", data: { items: [{ text: "Labneh", done: true }, { text: "Za'atar bread", done: true, value: "AED 9" }, { text: "Medjool dates", value: "AED 32" }, { text: "Cucumbers", note: "Small Persian ones" }, { text: "Halloumi" }, { text: "Mint" }, { text: "Pomegranate" }] } },
    },
    {
      card: view(5, "structured", "timeline", "Visa renewal", pub(5, null, { project })),
      content: { kind: "structured", template: "timeline", title: "Visa renewal", data: { events: [{ when: "2 Dec", text: "Medical test", state: "done" }, { when: "6 Dec", text: "Emirates ID biometrics", state: "done" }, { when: "Today", text: "Application in review", state: "now", note: "Usually 3 to 5 working days" }, { when: "~18 Dec", text: "Visa stamped" }, { when: "~20 Dec", text: "New Emirates ID couriered" }] } },
    },
    {
      card: view(6, "structured", "breakdown", "December spend", pub(6, 2, { project })),
      content: { kind: "structured", template: "breakdown", title: "December spend", data: { kind: "donut", currency: "AED", decimals: 0, total_label: "Spent so far", items: [{ label: "Rent", value: 9500 }, { label: "Groceries", value: 2140 }, { label: "Dining", value: 1385 }, { label: "Transport", value: 910 }, { label: "Other", value: 640 }] } },
    },
    {
      card: view(7, "interactive_html", null, "Team lunch poll"),
      content: { kind: "interactive_html", title: "Team lunch poll", caption: "Team lunch poll", subcaption: "9 votes", summary: "Closes Wednesday 18:00", page: POLL },
    },
    {
      card: view(8, "preview", "image", "Landing hero, v3", pub(8, 7, { project })),
      content: { kind: "preview", preview: "image", title: "Landing hero, v3", description: "New headline and the darker field", picture: HERO, media_type: "image/svg+xml", size: 2140, source: { kind: "attachment", attachment: "att_01JDPC30000000000000000001" } },
    },
    {
      card: view(9, "preview", "accounting", "Q4 P&L, draft"),
      content: { kind: "preview", preview: "accounting", title: "Q4 P&L, draft", description: "AED, unaudited", table: { columns: ["Line", "Oct", "Nov", "Dec"], rows: [["Revenue", 128400, 131950, 142300], ["Cost of sales", -51200, -52780, -55010], ["Gross profit", 77200, 79170, 87290], ["Operating costs", -40310, -41120, -44800], ["Net", 36890, 38050, 42490]], total: 5 } },
    },
  ].map(made);
}
