// Recruiting, HR & People Ops stock Views (`itm_01MACW162E619R3GHXDT9C76B9`, wiki `niches/views-pass3-group-c`,
// `niches/recruiting-hr`): Hiring Pipeline, Open Roles, Interview Debrief and Onboarding, each a package under
// `crates/hub/stock_views/recruiting_hr/<slug>/` (manifest.json, index.html, sample.json).
//
// Held here, with no browser: each manifest's closed keys and values (spec 2, kit 2, project scope, `project_store`
// fallbacks, starter-catalog contracts, a page icon); the sample embedded in the bundle between its markers is
// sample.json exactly; the kit's lint passes; the sample's rows are shaped as their contracts list them, with
// aliases only (no names, contact details, pay or scores of applicants or joiners).
//
// Then, in real Chromium (`CHROME`, as the browser lane runs), each bundle on the real kit (kit.css, `makeUi`) and in
// the app's own faces, as its frame has them (`frameFonts`: without them its widths are the machine's fonts'), under a
// scripted host: it says `pill.ready()`, draws its sample, falls back to the sample unless `list` answers with
// items, writes through its contract only once bound (with a key and the row's revision), keeps sample edits as
// local working state, opens a discussion with a brief inside the bridge's caps, and on a phone fits its filter tabs
// and 44px targets with no sideways overflow.

import { test, before, after } from "node:test";
import assert from "node:assert/strict";
import { readFileSync, readdirSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { load } from "./ts.mjs";
import { SAMPLE_NOW } from "./stock-view-harness.mjs";

const HERE = dirname(fileURLToPath(import.meta.url));
const ROOT = resolve(HERE, "../../../crates/hub/stock_views/recruiting_hr");
const VIEWS = ["hiring_pipeline", "interview_debrief", "onboarding", "open_roles"];
const KEYS = ["contracts", "icon", "kit", "layout", "niche", "scope", "spec", "summary", "template_id", "template_version", "title", "workflow_id"];
const STARTER = ["work.items@1", "crm.pipeline@1", "security.findings@1", "accounting.ledger@1", "storage.table@1", "storage.kv@1", "media.assets@1", "comms.inbox@1"];
const WORK_STATES = ["open", "in_progress", "blocked", "done"];
const pkg = (slug) => ({
  manifest: JSON.parse(readFileSync(join(ROOT, slug, "manifest.json"), "utf8")),
  html: readFileSync(join(ROOT, slug, "index.html"), "utf8"),
  sample: JSON.parse(readFileSync(join(ROOT, slug, "sample.json"), "utf8")),
});
const embedded = (html) => {
  const m = /\/\*sample:begin\*\/([\s\S]*?)\/\*sample:end\*\//.exec(html);
  assert.ok(m, "the sample markers");
  return JSON.parse(m[1]);
};

const { lintPage } = await load("sidebar-pages/lint");
const { ICON_NAMES } = await load("sidebar-pages/icons");

test("the niche folder holds exactly the four Views, one snake_case folder each", () => {
  assert.deepEqual(readdirSync(ROOT).sort(), VIEWS);
  for (const slug of VIEWS) assert.deepEqual(readdirSync(join(ROOT, slug)).sort(), ["customize.ids.json", "index.html", "manifest.json", "sample.json"], slug);
});

test("each manifest has the 12 closed keys: spec 2, kit 3, a project View on project_store, starter contracts only", () => {
  const titles = { hiring_pipeline: "Hiring Pipeline", open_roles: "Open Roles", interview_debrief: "Interview Debrief", onboarding: "Onboarding" };
  const contracts = { hiring_pipeline: ["storage.table@1", "work.items@1"], open_roles: ["storage.table@1", "work.items@1"], interview_debrief: ["storage.table@1"], onboarding: ["work.items@1", "storage.table@1"] };
  for (const slug of VIEWS) {
    const { manifest: m } = pkg(slug);
    assert.deepEqual(Object.keys(m).sort(), KEYS, slug);
    assert.equal(m.spec, 2);
    assert.equal(m.kit, 3);
    assert.equal(m.template_version, "2.0.0");
    assert.equal(m.template_id, `recruiting_hr.${slug}`);
    assert.match(m.template_id, /^[a-z][a-z0-9_]*\.[a-z][a-z0-9_]*$/);
    assert.match(m.template_version, /^\d+\.\d+\.\d+$/);
    assert.equal(m.niche, "recruiting_hr");
    assert.equal(m.title, titles[slug]);
    assert.equal(m.scope, "project");
    assert.ok(["reading", "wide", "full"].includes(m.layout));
    assert.ok(ICON_NAMES.includes(m.icon), `${slug}: ${m.icon} is a page icon`);
    assert.match(m.workflow_id, /^recruiting_hr\.[a-z][a-z0-9_]*$/);
    assert.ok(m.summary.length > 20 && m.summary.length <= 200 && !/\n/.test(m.summary));
    assert.deepEqual(m.contracts.map((c) => c.contract), contracts[slug], slug);
    for (const c of m.contracts) {
      assert.deepEqual(Object.keys(c).sort(), ["contract", "fallback", "mode", "optional", "slot"]);
      assert.ok(STARTER.includes(c.contract), c.contract);
      assert.match(c.slot, /^[a-z][a-z0-9_]{0,31}$/);
      assert.ok(["read_only", "read_write"].includes(c.mode));
      assert.equal(typeof c.optional, "boolean");
      assert.equal(c.fallback, "project_store");
    }
    assert.equal(new Set(m.contracts.map((c) => c.slot)).size, m.contracts.length, "slots unique");
  }
});

test("each bundle embeds sample.json exactly, passes the kit's lint and stays one self-contained page", () => {
  for (const slug of VIEWS) {
    const { html, sample } = pkg(slug);
    assert.deepEqual(embedded(html), sample, slug);
    assert.deepEqual(lintPage(html, { kit: 3 }), [], slug);
    assert.ok(Buffer.byteLength(html) < 256 * 1024, `${slug} under 256 KiB`);
    assert.equal((html.match(/<script>/g) ?? []).length, 1, "one script");
    assert.equal((html.match(/<script\b/g) ?? []).length, 2, "and its settings, which are data");
    assert.equal((html.match(/<style\b/g) ?? []).length, 1, "one style");
    assert.doesNotMatch(html, /<h1|box-shadow|gradient|#[0-9a-f]{3,8}\b|rgba?\(|https?:|position:\s*fixed|100vh|innerHTML|localStorage/i, slug);
    assert.match(html, /var q = \{ limit: 100 \}; if \(cursor\) q\.cursor = cursor;/, "reads its slots 100 a page");
    assert.doesNotMatch(html, /limit: (?:[2-9]\d\d|1\d[1-9]|10[1-9])\b/, "never asks more than 100");
    assert.match(html, /pill\.call\("record\.rows", args\)/, "finds its links through record.rows");
    assert.match(html, /pill\.discuss\(/);
    assert.match(html, /pill\.ready\(\)/);
  }
});

test("each sample is shaped as its slots list it: ids, revisions and every field the contract needs", () => {
  for (const slug of VIEWS) {
    const { manifest, sample } = pkg(slug);
    assert.match(sample.as_of, /^\d{4}-\d{2}-\d{2}$/);
    for (const c of manifest.contracts) {
      const items = sample[c.slot];
      assert.ok(Array.isArray(items) && items.length, `${slug}.${c.slot} has rows`);
      assert.equal(new Set(items.map((i) => i.id)).size, items.length, "ids unique");
      for (const it of items) {
        assert.match(it.id, /^[A-Za-z0-9_-]{1,64}$/);
        assert.match(it.rev, /^\d+$/);
        if (c.contract === "work.items@1") {
          assert.equal(typeof it.title, "string");
          assert.ok(WORK_STATES.includes(it.state), it.state);
          assert.match(it.title, /^[A-Z]{1,4}-\d{2,4} \u00b7 .+/, "a work item names its subject first");
        }
        if (c.contract === "crm.pipeline@1") {
          assert.ok(it.title.length > 0 && it.title.length <= 512);
          assert.match(it.stage_id, /^[A-Za-z0-9._:/-]{1,256}$/);
        }
        if (c.contract === "storage.table@1") {
          const cells = Object.entries(it.cells);
          assert.ok(cells.length <= 64);
          for (const [k, v] of cells) {
            assert.match(k, /^[a-z][a-z0-9_]{0,31}$/);
            assert.ok(v === null || ["string", "number", "boolean"].includes(typeof v), `${k} scalar`);
            if (typeof v === "string") assert.ok(v.length <= 4096);
          }
        }
      }
    }
  }
});

test("samples hold aliases, never people's details: no names, contacts, pay, scores or ranks of applicants or joiners", () => {
  for (const slug of VIEWS) {
    const text = JSON.stringify(pkg(slug).sample);
    assert.doesNotMatch(text, /@[a-z0-9-]+\.[a-z]|\+\d[\d ()-]{7,}\d|salary|compensation|equity|bonus|"pay"|\bscores?\b|\brank(?:ed|ing)?\b|\brating\b|"name":|gender|\bage\b|date_of_birth|health|medical|nationality/i, slug);
  }
  const hp = pkg("hiring_pipeline").sample;
  assert.equal(hp.applications.length, 48);
  assert.equal(hp.roles.length, 4);
  assert.equal(new Set(hp.applications.map((a) => a.cells.person)).size, 46, "46 people, two of them on two applications");
  assert.equal(hp.applications.filter((a) => a.cells.contact === "opted_out").length, 1);
  assert.equal(hp.applications.filter((a) => !a.cells.contact).length, 1, "one application whose contact is not recorded");
  const stages = new Set(["applied", "screen", "interview", "debrief", "offer"]);
  for (const a of hp.applications) assert.ok(stages.has(a.cells.stage), a.cells.stage);
  const or = pkg("open_roles").sample;
  assert.equal(or.seats.length, 16);
  for (const s of or.seats) assert.equal(s.cells.postings, s.cells.requisitions ? s.cells.requisitions.split("; ").length : 0, `${s.cells.seat} postings counted from its requisitions`);
  const db = pkg("interview_debrief").sample;
  assert.equal(new Set(db.observations.map((o) => o.cells.application)).size, 1, "one application at a time");
  assert.deepEqual([...new Set(db.observations.map((o) => o.cells.criterion))], db.criteria);
  const ob = pkg("onboarding").sample;
  for (const j of ob.joiners) assert.equal(new Set(ob.milestones.filter((m) => m.title.startsWith(j.cells.alias + " \u00b7 ")).map((m) => m.title)).size, 7, `${j.cells.alias} has every milestone`);
  assert.equal(ob.milestones.length, ob.joiners.length * 7);
  // Templates (stage maps, milestone plans) belong to the Views, never to the sample they would leak from.
  assert.equal(hp.stages, undefined);
  assert.equal(ob.plan, undefined);
});

/* ---- real Chromium: each bundle on the real kit, under a scripted host ---- */

const LIVE = !!(process.env.CHROME || process.env.PLAYWRIGHT_DIR);
let browser = null;
let harness = "";
/** The faces a View's frame is given (views/fonts.ts), read from the app's own files where the app fetches them. */
async function faces() {
  const { frameFonts } = await load("views/fonts");
  const real = globalThis.fetch;
  globalThis.fetch = async (path) => new Response(readFileSync(join(HERE, "../public", path)));
  try {
    return await frameFonts();
  } finally {
    globalThis.fetch = real;
  }
}
before(async () => {
  if (!LIVE) return;
  const { launchBrowser } = await import("./playwright-launch.mjs");
  const { makeUi, makeUi3 } = await load("sidebar-pages/ui");
  const { defineIcons, ICONS } = await load("sidebar-pages/icons");
  const kit = readFileSync(resolve(HERE, "../src/sidebar-pages/kit.css"), "utf8");
  harness = `<style>${await faces()}${kit}</style><script>
window.__log = { ready: 0, calls: [], briefs: [], toasts: [], store: null, stores: [], csv: null, menus: [], selects: [] };
window.__subs = {}; window.__storeFail = false; window.__storeInit = null;
window.__live = null; window.__pick = null; window.__select = null; window.__write = null; window.__listFail = null;
(${defineIcons.toString()})(${JSON.stringify(ICONS)}, window);
window.pill = {
  ui: ((base) => Object.assign({}, base, (${makeUi3.toString()})(base)))((${makeUi.toString()})()),
  ready: () => { __log.ready++; },
  store: { get: (k, o) => Promise.resolve(__storeInit ? { value: __storeInit } : null), set: (k, v, o) => { __log.store = { k, v, o }; __log.stores.push({ k, o }); return Promise.resolve(!__storeFail); } },
  contract: {
    call: (slot, op, input, opts) => {
      __log.calls.push({ slot, op, input, opts });
      if (op === "list") {
        if (!input || !(input.limit >= 1 && input.limit <= 100)) { __log.refused = (__log.refused || 0) + 1; return Promise.resolve({ ok: false, code: "invalid" }); }
        const fail = __listFail && (typeof __listFail === "string" ? __listFail : __listFail[slot]);
        if (fail) return Promise.resolve({ ok: false, code: fail });
        const all = (__live && __live[slot]) || [];
        const at = input.cursor ? Number(input.cursor) : 0;
        const items = all.slice(at, at + input.limit);
        return Promise.resolve({ ok: true, data: { items, next: at + input.limit < all.length ? String(at + input.limit) : null }, rev: "9" });
      }
      if (__write) return Promise.resolve(__write);
      return Promise.resolve({ ok: true, data: null, rev: String(Number(opts.expectedRev) + 1) });
    },
    subscribe: (slot, cb) => { (__subs[slot] = __subs[slot] || []).push(cb); return () => {}; },
  },
  data: { list: () => Promise.resolve([]) },
  call: (tool, args) => {
    __log.calls.push({ tool, args });
    if (tool !== "record.rows") return Promise.resolve(null);
    const all = args.collection === "threads" ? (window.__threads || []) : [];
    const at = args.cursor ? Number(args.cursor) : 0;
    const rows = all.slice(at, at + args.limit).map((r) => Object.fromEntries(args.fields.map((f) => [f, r[f]])));
    return Promise.resolve({ tool, read: true, answer: { rows, next_cursor: at + args.limit < all.length ? String(at + args.limit) : null } });
  },
  discuss: (b) => { __log.briefs.push(b); return Promise.resolve(true); },
  toast: (t) => { __log.toasts.push(t); },
  menu: ({ items, anchor }) => { __log.menus.push(items); __log.anchor = anchor; return Promise.resolve(__pick); },
  select: (o) => { __log.selects.push(o); return Promise.resolve(__select); },
  confirm: () => window.__confirmDefer ? new Promise((res) => { window.__confirmResolve = res; }) : Promise.resolve(true),
  export: { csv: (x) => { __log.csv = x; return Promise.resolve(true); } },
  clipboard: { write: () => Promise.resolve(true) },
  open: (t) => { __log.opened = t; return Promise.resolve(true); },
};
</script>`;
  browser = await launchBrowser();
});
after(async () => { await browser?.close(); });

/** A row, whoever draws it: the kit's list, or a matrix's own. */
const ROW = ":is(.u-wrow[data-key], .rv-row)";
const row = (id) => `:is(.u-wrow[data-key="${id}"], .rv-row[data-id="${id}"])`;
/** A page of `slug` at a size, `frame` "desk" or "phone"; `live` fills slots before the View reads them. */
async function mount(slug, { width = 1440, height = 900, frame = "desk", mode = "dark", live = null, threads = null, storeInit = null, listFail = null } = {}) {
  const page = await browser.newPage({ viewport: { width, height }, hasTouch: frame === "phone" });
  await page.clock.setFixedTime(SAMPLE_NOW); // its dated rows read the same on any day; its timers run as ever
  const { html } = pkg(slug);
  const pre = (live ? `<script>window.__live = ${JSON.stringify(live)};</script>` : "") + (threads ? `<script>window.__threads = ${JSON.stringify(threads)};</script>` : "") + (storeInit ? `<script>window.__storeInit = ${JSON.stringify(storeInit)};</script>` : "") + (listFail ? `<script>window.__listFail = ${JSON.stringify(listFail)};</script>` : "");
  await page.setContent(`<!doctype html><html data-kit="3" data-frame="${frame}" data-mode="${mode}"${frame === "phone" ? ' data-pointer="coarse"' : ""}><head>${harness}${pre}</head><body>${html}</body></html>`);
  await page.waitForFunction(() => window.__log.ready === 1 && document.querySelectorAll(".u-wrow[data-key], .rv-row").length > 0);
  const loaded = await page.evaluate(async () => { await document.fonts.ready; return [...document.fonts].filter((f) => f.status === "loaded").map((f) => f.family.replace(/"/g, "")); });
  assert.ok(loaded.includes("Instrument Sans"), `${slug} is drawn in the app's own face, not the machine's`);
  await page.waitForTimeout(150);
  return page;
}
const facts = (page) =>
  page.evaluate(() => {
    const vis = (e) => { const r = e.getBoundingClientRect(); return r.width > 0 && r.height > 0 && getComputedStyle(e).visibility !== "hidden"; };
    const tabs = [...document.querySelectorAll('#rv-tabs [role="tab"]')].filter(vis);
    const bar = document.getElementById("rv-tabs");
    return {
      rows: document.querySelectorAll(".u-wrow[data-key], .rv-row").length,
      src: document.getElementById("rv-src").textContent,
      h1: document.querySelectorAll("h1").length,
      overflowX: Math.max(0, document.documentElement.scrollWidth - document.documentElement.clientWidth),
// The tabs are all in sight, or their strip goes sideways by itself: none is out of reach.
      tabsFit: !!bar && tabs.length > 0 && (bar.scrollWidth <= bar.clientWidth + 1 || /auto|scroll/.test(getComputedStyle(bar).overflowX)) && bar.getBoundingClientRect().right <= innerWidth + 0.5,
      dangling: [...document.querySelectorAll(".sk-f, .rv-lab, .sk-t, .u-wrow-t, #rv-title")].some((e) => /^\s*\u00b7|\u00b7\s*$|\u00b7\s*\u00b7/.test([...e.childNodes].filter((n) => !n.classList?.contains("sk-dot")).map((n) => n.textContent).join("")) || !e.textContent.replace(/[\s\u00b7]/g, "")),
      dots: [...document.querySelectorAll("body *")].filter(vis).filter((e) => { const r = e.getBoundingClientRect(); const cs = getComputedStyle(e); return r.width <= 10 && r.height <= 10 && Math.abs(r.width - r.height) < 1 && parseFloat(cs.borderRadius) >= r.width / 2 - 0.5 && cs.backgroundColor !== "rgba(0, 0, 0, 0)"; }).length,
      insp: document.getElementById("rv-title")?.textContent || null,
      // A Workbench keeps its tasks and its history behind tabs; a Matrix has them down one panel.
      sections: [...document.querySelectorAll('#rv-insp .u-isec-t, #rv-dtabs [role="tab"]')].map((e) => e.textContent.replace(/\d+$/, "")),
      words: document.body.innerText,
    };
  });
/** What the bar's menu counts under a name: a filter that is no tab. */
const counted = async (page, name) => {
  await page.click("#rv-sort");
  return page.evaluate((n) => __log.menus.at(-1).find((i) => i.label === n)?.hint, name);
};
/** An action behind the detail's ⋯, by its name: where a Workbench keeps all but its first two. */
const more = async (page, name) => {
  await page.evaluate(() => { window.__pick = null; });
  await page.click("#rv-more");
  const id = await page.evaluate((n) => __log.menus.at(-1).find((i) => i.label === n).id, name);
  await page.evaluate((i) => { window.__pick = i; }, id);
  await page.click("#rv-more");
};
const ROWS = { hiring_pipeline: 48, open_roles: 16, interview_debrief: 6, onboarding: 6 };

test("browser: each View says ready, draws its sample with its inspector, and nothing overflows, dots or dangles", { skip: !LIVE && "set CHROME for the browser lane" }, async () => {
  for (const slug of VIEWS) {
    for (const mode of ["dark", "light"]) {
      const page = await mount(slug, { mode });
      const f = await facts(page);
      assert.equal(f.rows, ROWS[slug], slug);
      assert.match(f.src, /^Sample\S/, slug);
      assert.equal(f.h1, 0);
      assert.equal(f.overflowX, 0, `${slug} ${mode} overflow`);
      assert.equal(f.dots, 0, `${slug} dot-like marks`);
      assert.equal(f.dangling, false, `${slug} a dangling middot`);
      assert.ok(f.insp, `${slug} inspector drawn`);
      assert.ok(f.sections.includes("Details") && f.sections.includes("History"), `${slug} sections ${f.sections}`);
      assert.doesNotMatch(f.words, /undefined|NaN|\[object/, slug);
      // Pill geometry and flat tone steps (rul_01MACWFTBZBF11Q0BDW97AMY11): no box outlines anywhere on the page, every
      // control, filter tab and KPI is a capsule, and no word is a badge: a signal is its ink alone, never on a fill.
      const shape = await page.evaluate(() => {
        const vis = (e) => { const r = e.getBoundingClientRect(); return r.width > 0 && r.height > 0 && getComputedStyle(e).display !== "none"; };
        const seen = (c) => !/rgba\(\d+, \d+, \d+, 0\)|transparent/.test(c);
        const boxed = [...document.querySelectorAll(".rv *")].filter(vis).filter((e) => !e.matches("kbd")).filter((e) => { const cs = getComputedStyle(e); return ["Top", "Right", "Bottom", "Left"].every((s) => parseFloat(cs["border" + s + "Width"]) > 0 && cs["border" + s + "Style"] !== "none" && seen(cs["border" + s + "Color"])); }).map((e) => e.className || e.tagName);
        const square = [...document.querySelectorAll(".rv button, .rv [role=tab], .rv .u-input")].filter(vis).filter((e) => !e.matches(".rv-line, .u-insp-link, .rv-row, .u-split-sep, .sk-attn-go")).filter((e) => { const r = e.getBoundingClientRect(); return parseFloat(getComputedStyle(e).borderTopLeftRadius) < r.height / 2 - 0.5; }).map((e) => (e.className || e.tagName) + ":" + e.textContent.trim().slice(0, 20));
        // A word is on no fill but two: the chip that says the rows are made up, and a matrix's cell that needs a look.
        const badges = [...document.querySelectorAll(".rv .sk-w, .rv .rv-c, .rv .sk-f, .rv .sk-f > *, .rv .sk-attn .sk-t, .rv .sk-call *:not(.sk-acts *), .rv .rv-level, .rv .u-wrow-t")].filter(vis).filter((e) => seen(getComputedStyle(e).backgroundColor)).map((e) => (e.className || e.tagName) + ":" + e.textContent.trim().slice(0, 20));
        const top = document.querySelector("#rv-list > .u-bar"), mid = (e) => { const b = e.getBoundingClientRect(); return b.top + b.height / 2; }, src = document.getElementById("rv-src").lastElementChild;
        const oneLine = [...top.querySelectorAll('[role="tab"], button')].filter(vis).every((e) => Math.abs(mid(e) - mid(top)) < 3) && src.scrollWidth <= src.clientWidth;
        const edges = [...new Set([...document.querySelectorAll("#rv-list :is(.u-wrow-t, .rv-row .sk-t, .rv-gh > :first-child)")].filter(vis).map((e) => Math.round(e.getBoundingClientRect().left)))];
        return { boxed, square, badges, oneLine, edges };
      });
      assert.deepEqual(shape.boxed, [], `${slug} outlined boxes`);
      const faultFills = await page.evaluate(() => { const probe = document.createElement("i"); probe.style.color = "var(--u-fault)"; document.body.append(probe); const fault = getComputedStyle(probe).color; probe.remove(); return [...document.querySelectorAll(".rv *")].filter((e) => { const bg = getComputedStyle(e).backgroundColor; return bg === fault; }).map((e) => e.className); });
      assert.deepEqual(faultFills, [], `${slug} --u-fault only on a word, never a fill`);
      assert.deepEqual(shape.square, [], `${slug} controls that are not pills`);
      for (const b of shape.badges) assert.match(b, /ob-c:(Blocked|Late)$/, `${slug} words on a fill: ${b}`);
      assert.ok(shape.oneLine, `${slug} its header is one line, whole`);
      assert.equal(shape.edges.length, 1, `${slug} one left text edge: ${shape.edges}`);
      // Discuss: a brief inside the bridge's caps, never sent.
      await page.click("#rv-acts .u-btn.pri");
      const brief = await page.evaluate(() => __log.briefs.at(-1));
      assert.ok(brief.title.length <= 120 && brief.subject.length <= 120 && brief.kind.length <= 40 && brief.instruction.length <= 1000 && (brief.context ?? "").length <= 8000, slug);
      assert.ok(brief.facts.length <= 12 && brief.facts.every(([k, v]) => typeof k === "string" && typeof v === "string" && k.length <= 160 && v.length <= 160), `${slug} facts`);
      await page.close();
    }
  }
});

test("browser: a phone shows the register alone, its tabs fit, its targets are 44px, and a row opens with its own Back", { skip: !LIVE && "set CHROME for the browser lane" }, async () => {
  for (const slug of VIEWS) {
    // A tablet beside the app's sidebar gives a View about 500px: it holds everything a phone does, clipping nothing.
    const slim = await mount(slug, { width: 512, height: 1100 });
    const s = await facts(slim);
    assert.equal(s.overflowX, 0, `${slug} tablet overflow`);
    assert.ok(s.tabsFit, `${slug} tabs fit the tablet`);
    assert.deepEqual(await slim.evaluate(() => [...document.querySelectorAll("#rv-src > :last-child, .sk-attn .sk-t, .sk-attn .sk-f, .u-wrow-t, .rv-row .sk-t, .sk-w")].filter((e) => e.getBoundingClientRect().width > 0 && e.scrollWidth > e.clientWidth + 1 && getComputedStyle(e).display !== "inline").map((e) => e.textContent)), [], `${slug} words cut on a tablet`);
    await slim.close();
    const page = await mount(slug, { width: 390, height: 844, frame: "phone" });
    const f = await facts(page);
    assert.equal(f.overflowX, 0, `${slug} phone overflow`);
    assert.ok(f.tabsFit, `${slug} tabs fit the phone`);
    const small = await page.evaluate(() => [...document.querySelectorAll("button")].filter((b) => { const r = b.getBoundingClientRect(); return r.width > 0 && r.height > 0 && b.closest(".u-bar, .sk-attn") && r.height < 43.5; }).map((b) => b.textContent));
    assert.deepEqual(small, [], `${slug} small targets`);
    await page.tap(ROW);
    await page.waitForTimeout(100);
    const opened = await page.evaluate(() => ({ show: document.getElementById("rv-split").getAttribute("data-show"), back: document.querySelector("#rv-back")?.getAttribute("aria-label"), foot: [...document.querySelectorAll("#rv-foot .u-acts .u-btn")].filter((b) => b.getClientRects().length).map((b) => Math.round(b.getBoundingClientRect().height)) }));
    assert.equal(opened.show, "detail", slug);
    assert.match(opened.back, /^Back to all /);
    assert.ok(opened.foot.length && opened.foot.every((h) => h >= 44), `${slug} foot ${opened.foot}`);
    await page.click("#rv-back");
    assert.equal(await page.evaluate(() => document.getElementById("rv-split").getAttribute("data-show")), "list");
    await page.close();
  }
});

test("browser: Hiring Pipeline keeps a sample move as a local proposal, flags the stale one, and writes through move once bound", { skip: !LIVE && "set CHROME for the browser lane" }, async () => {
  const threads = Array.from({ length: 130 }, (_, i) => ({ id: `thr_${i}`, title: `Thread ${i}`, statement: "x".repeat(400) })).concat([{ id: "thr_x", title: "weekly hiring review" }]);
  let page = await mount("hiring_pipeline", { threads });
  let f = await facts(page);
  assert.match(f.words, /Proposal outdated/);
  // Linked in Pill: the discussion found by its title in the project, opened by Pill; no id baked into the bundle.
  await page.waitForSelector(".u-insp-links .u-insp-link");
  assert.match(await page.textContent(".u-insp-links"), /Discussion\s*weekly hiring review/);
  await page.click(".u-insp-links .u-insp-link");
  assert.deepEqual(await page.evaluate(() => __log.opened), { kind: "thread", id: "thr_x" });
  const reads = await page.evaluate(() => __log.calls.filter((c) => c.tool === "record.rows" && c.args.collection === "threads").map((c) => c.args));
  assert.deepEqual(reads[0], { collection: "threads", fields: ["id", "title"], limit: 100 });
  assert.equal(reads[1].cursor, "100", "found on its second page");
  assert.match(f.src, /4 roles \u00b7 48 applications/);
  // The stale proposal: kept aside, and its row no longer out of date.
  await page.click(row("app-a-113"));
  assert.match(await page.textContent(".sk-call"), /Proposed[\s\S]*rev 4[\s\S]*At source[\s\S]*rev 5/);
  await page.click(".sk-call .sk-acts .u-btn >> nth=0");
  assert.equal(await page.locator(`${row("app-a-113")} [data-tone="warn"]`).count(), 0);
  // A move on the sample is a proposal in the View's store; nothing goes through the contract.
  await page.click(row("app-a-101"));
  await page.evaluate(() => { window.__pick = "screen"; });
  await page.click('#rv-acts .u-btn:has-text("Move")');
  await page.waitForTimeout(50);
  assert.deepEqual(await page.evaluate(() => __log.calls.filter((c) => c.op && c.op !== "list")), []);
  assert.equal(await page.evaluate(() => __log.store.v.patch["app-a-101"].proposal.to), "screen");
  // Sibling applications stay separate: one person, two rows, each its own.
  await page.click(row("app-a-104"));
  assert.match(await page.textContent("#rv-insp"), /Same person[\s\S]*A-148/);
  await page.close();
  // Bound: its rows replace the sample, and Move writes `move` with a key and the row's revision.
  const live = { applications: [{ id: "app-x1", rev: "7", cells: { alias: "A-901", role: "Support Lead", stage: "screen" } }], next_steps: [] };
  page = await mount("hiring_pipeline", { live });
  await page.waitForFunction(() => document.getElementById("rv-src").textContent.startsWith("Live"));
  f = await facts(page);
  assert.equal(f.rows, 1);
  await page.evaluate(() => { window.__pick = "interview"; });
  await page.click('#rv-acts .u-btn:has-text("Move")');
  await page.waitForFunction(() => __log.calls.some((c) => c.op === "patch"));
  const move = await page.evaluate(() => __log.calls.find((c) => c.op === "patch"));
  assert.equal(move.slot, "applications", "its own table, never the project-wide pipeline");
  assert.equal(move.input.id, "app-x1");
  assert.equal(move.input.cells.stage, "interview");
  assert.match(move.input.cells.entered, /^\d{4}-\d{2}-\d{2}$/);
  assert.equal(move.opts.expectedRev, "7");
  assert.ok(move.opts.key.length >= 16 && !move.opts.key.includes("app-x1"), "a fresh key, never the row id");
  await page.close();
});

test("browser: Open Roles counts postings once per seat and Interview Debrief never averages", { skip: !LIVE && "set CHROME for the browser lane" }, async () => {
  let page = await mount("open_roles");
  let f = await facts(page);
  assert.match(f.src, /16 seats \u00b7 13 open \u00b7 10 postings/);
  await page.click(row("seat-eng-14"));
  assert.match(await page.textContent(".sk-call"), /3 postings for one seat[\s\S]*Counted once/);
  assert.match(f.words, /Unposted/);
  await page.close();
  page = await mount("interview_debrief");
  f = await facts(page);
  assert.match(f.src, /A-114 \u00b7 Rubric R3 \u00b7 4 interviewers/);
  assert.match(await page.textContent(".sk-lead"), /^A-114 \u00b7 Senior Backend Engineer \u00b7 Rubric R3$/);
  assert.match(f.words, /No average taken/);
  assert.doesNotMatch(f.words, /average:|\bmean\b|overall|recommend|\bhire\b|\b\d(\.\d+)?\s*\/\s*[45]\b/i);
  await page.evaluate(() => { window.__select = "How would the design handle a payment provider timeout?"; });
  await page.click('#rv-acts .u-btn:has-text("Follow-up")');
  await page.waitForTimeout(50);
  assert.match(await page.textContent("#rv-insp"), /payment provider timeout/);
  await page.close();
});

test("browser: Onboarding previews a moved start, moves only open handoffs, and sets a milestone through its contract once bound", { skip: !LIVE && "set CHROME for the browser lane" }, async () => {
  let page = await mount("onboarding");
  await page.click(row("joiner-j-204"));
  assert.match(await page.textContent(".sk-call"), /Start moved[\s\S]*Jan 6 \u2192 Jan 13[\s\S]*Accounts requested[\s\S]*Jan 1[\s\S]*\u2192 Jan 8/);
  const doneBefore = await page.textContent('#rv-insp .rv-line:has-text("Equipment shipped")');
  await page.click('.sk-call .sk-acts .u-btn:has-text("Show new dates")');
  await page.waitForTimeout(50);
  assert.equal(await page.locator(".sk-call").count(), 0, "applied");
  assert.match(await page.textContent('#rv-insp .rv-line:has-text("Accounts requested")'), /Jan 8/);
  assert.match(await page.textContent("#rv-insp .u-timeline"), /Due Dec 27\s*Equipment shipped\s*Done, IT/, "a due date in History says it is one");
  assert.equal(await page.textContent('#rv-insp .rv-line:has-text("Equipment shipped")'), doneBefore, "done work keeps its state and its date");
  assert.deepEqual(await page.evaluate(() => __log.calls.filter((c) => c.op && c.op !== "list")), []);
  await page.close();
  const live = { milestones: [{ id: "m1", rev: "3", title: "J-901 \u00b7 Equipment shipped", state: "open" }], joiners: [{ id: "j1", rev: "1", cells: { alias: "J-901", role: "Designer", team: "Design", start: "2027-02-01" } }] };
  page = await mount("onboarding", { live });
  await page.waitForFunction(() => document.getElementById("rv-src").textContent.startsWith("Live"));
  await page.evaluate(() => { window.__pick = "done"; });
  await page.click('#rv-insp .rv-line:has-text("Equipment shipped")');
  await page.waitForFunction(() => __log.calls.some((c) => c.op === "set_state"));
  const w = await page.evaluate(() => __log.calls.find((c) => c.op === "set_state"));
  assert.deepEqual(w.input, { id: "m1", state: "done" });
  assert.equal(w.opts.expectedRev, "3");
  await page.close();
});

test("browser: every sample record's Discuss brief is inside the bridge's caps (DISCUSS_MOST), no empty fact", { skip: !LIVE && "set CHROME for the browser lane" }, async () => {
  for (const slug of VIEWS) {
    const page = await mount(slug);
    const ids = await page.evaluate(() => [...document.querySelectorAll(".u-wrow[data-key], .rv-row")].map((r) => r.getAttribute("data-key") ?? r.getAttribute("data-id")));
    assert.equal(ids.length, ROWS[slug]);
    for (const id of ids) {
      await page.click(row(id));
      await page.click("#rv-acts .u-btn.pri");
    }
    const briefs = await page.evaluate(() => __log.briefs);
    assert.equal(briefs.length, ids.length);
    for (const b of briefs) {
      assert.ok(b.title && b.title.length <= 120 && (!b.subject || b.subject.length <= 120) && (!b.kind || b.kind.length <= 40), `${slug} ${b.title}`);
      assert.ok((!b.instruction || b.instruction.length <= 1000) && (!b.prompt || b.prompt.length <= 200) && (!b.context || b.context.length <= 8000), `${slug} ${b.title}`);
      assert.ok(b.facts.length >= 1 && b.facts.length <= 12 && b.facts.every(([k, v]) => k && v && k.length <= 160 && v.length <= 160), `${slug} ${b.title} facts`);
    }
    await page.close();
  }
});

test("browser: bound slots are read 100 a page to the end, a write names its id with a fresh key, and live mode sticks", { skip: !LIVE && "set CHROME for the browser lane" }, async () => {
  const stages = ["applied", "screen", "interview", "debrief", "offer"];
  const apps = Array.from({ length: 230 }, (_, i) => ({ id: `app-${i}`, rev: "3", cells: { alias: `A-${1000 + i}`, role: "Support Lead", stage: stages[i % 5] } }));
  // An application in a stage this View does not map is shown as Other stage, counted, never dropped.
  apps.push({ id: "app-other", rev: "1", cells: { alias: "A-1999", role: "Support Lead", stage: "proposal" } });
  const page = await mount("hiring_pipeline", { live: { applications: apps, next_steps: [] } });
  await page.waitForFunction(() => document.getElementById("rv-src").textContent.startsWith("Live"));
  const lists = await page.evaluate(() => __log.calls.filter((c) => c.op === "list" && c.slot === "applications").map((c) => c.input));
  assert.deepEqual(lists.slice(0, 3), [{ limit: 100 }, { limit: 100, cursor: "100" }, { limit: 100, cursor: "200" }]);
  assert.equal(await page.evaluate(() => __log.refused || 0), 0, "never asks more than 100");
  assert.equal((await facts(page)).rows, 231, "every page, the Other stage one included");
  assert.equal(await counted(page, "Other stage"), "1");
  // No sample leaks into live: no proposal, no sample alias.
  assert.doesNotMatch((await facts(page)).words, /\bA-113\b|\bA-1\d\d \u00b7 Senior|Proposal outdated|\bSample\b|M\. Chen/);
  // Write shape: the row's id in the input, a fresh key each time (never the id), its revision.
  await page.click(row("app-0"));
  for (const to of ["screen", "interview"]) {
    await page.evaluate((t) => { window.__pick = t; }, to);
    await page.click('#rv-acts .u-btn:has-text("Move")');
    await page.waitForFunction((n) => __log.calls.filter((c) => c.op === "patch").length === n, to === "screen" ? 1 : 2);
  }
  const moves = await page.evaluate(() => __log.calls.filter((c) => c.op === "patch"));
  assert.equal(moves[0].input.id, "app-0");
  assert.equal(moves[0].input.cells.stage, "screen");
  assert.equal(moves[0].opts.expectedRev, "3");
  assert.equal(moves[1].opts.expectedRev, "4", "the next write names the revision the first one made");
  assert.notEqual(moves[0].opts.key, moves[1].opts.key);
  for (const m of moves) assert.ok(!m.opts.key.includes("app-0") && m.opts.key.length >= 16, m.opts.key);
  // conflict: says so, reads again, keeps the selection; unknown_outcome: never "not saved", reads again; denied: no history line.
  for (const [code, said] of [["conflict", /Changed at its source/], ["unknown_outcome", /May have saved/], ["denied", /Not allowed/]]) {
    const before = await page.evaluate(() => ({ lists: __log.calls.filter((c) => c.op === "list").length, toasts: __log.toasts.length, history: [...document.querySelectorAll("#rv-insp .u-tl-ev")].filter((e) => /Moved to/.test(e.textContent)).length }));
    await page.evaluate((c) => { window.__write = { ok: false, code: c }; window.__pick = "debrief"; }, code);
    await page.click('#rv-acts .u-btn:has-text("Move")');
    await page.waitForFunction((n) => __log.toasts.length > n, before.toasts);
    await page.waitForTimeout(100);
    const after = await page.evaluate(() => ({ lists: __log.calls.filter((c) => c.op === "list").length, toast: __log.toasts.at(-1), sel: document.querySelector('.u-wrow[aria-selected="true"]')?.getAttribute("data-key"), history: [...document.querySelectorAll("#rv-insp .u-tl-ev")].filter((e) => /Moved to/.test(e.textContent)).length }));
    assert.match(after.toast, said, code);
    assert.doesNotMatch(after.toast, /not saved|failed/i, code);
    assert.equal(after.history, before.history, `${code}: no history line for a write not done`);
    if (code !== "denied") { assert.ok(after.lists > before.lists, `${code} reads again`); assert.equal(after.sel, "app-0", `${code} keeps the selection`); }
  }
  // Sticky: a later read that fails never brings the sample back.
  await page.evaluate(() => { window.__listFail = "unavailable"; window.__write = { ok: false, code: "conflict" }; window.__pick = "offer"; });
  await page.click('#rv-acts .u-btn:has-text("Move")');
  await page.waitForTimeout(200);
  const f = await facts(page);
  assert.match(f.src, /^Live/);
  assert.equal(f.rows, 231);
  await page.close();
});

test("browser: a View goes live on its own rows only, a failed slot keeps its last rows, and an unavailable slot is read again later", { skip: !LIVE && "set CHROME for the browser lane" }, async () => {
  // Shared project slots alone (work items other Views and agents keep) never make a View live.
  let page = await mount("hiring_pipeline", { live: { next_steps: [{ id: "w1", rev: "1", title: "INC-7 \u00b7 Roll back the gateway", state: "open" }] } });
  await page.waitForTimeout(300);
  assert.match((await facts(page)).src, /^Sample/);
  assert.equal((await facts(page)).rows, 48);
  await page.close();
  page = await mount("onboarding", { live: { milestones: [{ id: "m1", rev: "1", title: "J-901 \u00b7 Equipment shipped", state: "open" }] } });
  await page.waitForTimeout(300);
  assert.match((await facts(page)).src, /^Sample/);
  await page.close();
  // Live on its own rows; then a secondary slot fails: its last rows stay, the primary still refreshes.
  const live = {
    applications: [{ id: "a1", rev: "1", cells: { alias: "A-901", role: "Support Lead", stage: "screen" } }],
    next_steps: [{ id: "s1", rev: "1", title: "A-901 \u00b7 Send screen slots", state: "open", due: "2027-01-05" }],
  };
  page = await mount("hiring_pipeline", { live });
  await page.waitForFunction(() => document.getElementById("rv-src").textContent.startsWith("Live"));
  await page.click(row("a1"));
  assert.match(await page.textContent("#rv-insp"), /Send screen slots/);
  await page.evaluate(() => { window.__listFail = { next_steps: "unavailable" }; window.__live.applications.push({ id: "a2", rev: "1", cells: { alias: "A-902", role: "Support Lead", stage: "applied" } }); window.__write = { ok: false, code: "conflict" }; window.__pick = "interview"; });
  await page.click('#rv-acts .u-btn:has-text("Move")');
  await page.waitForFunction(() => document.querySelectorAll(".u-wrow[data-key]").length === 2);
  // The conflict re-reads the written slot alone; the bound next_steps slot is read on its own feed, and fails.
  await page.evaluate(() => window.__subs.next_steps.forEach((cb) => cb({ seq: 9, kind: "invalidate" })));
  await page.waitForTimeout(150);
  assert.match(await page.textContent("#rv-insp"), /Send screen slots/, "the failed slot keeps its last rows");
  assert.match((await facts(page)).src, /^Live/);
  // And it is read again later, with nobody asking.
  const before = await page.evaluate(() => __log.calls.filter((c) => c.op === "list" && c.slot === "next_steps").length);
  await page.waitForTimeout(1600);
  const after = await page.evaluate(() => __log.calls.filter((c) => c.op === "list" && c.slot === "next_steps").length);
  assert.ok(after > before, "an unavailable slot is retried with backoff");
  await page.close();
});


/* ---- Step 4 regressions (Review 1 #47210, Step 3 #47360) ---- */

const obsRow = (id, app, rubric, criterion, interviewer, level, released, excerpt) => ({ id, rev: "1", cells: { application: app, role: "Support Lead", rubric, panel: "2026-12-01", released, criterion, anchor: "Shows it", interviewer, level, excerpt, question: "Q", submitted: "2026-12-01" } });

test("browser P1-1: Interview Debrief shows one packet at a time, never pools applications, and never reads an unreleased row", { skip: !LIVE && "set CHROME for the browser lane" }, async () => {
  const live = { observations: [
    obsRow("o1", "A-401", "R2", "System design", "R. Ortiz", "above", "2026-12-10", "Older packet strong."),
    obsRow("o2", "A-401", "R2", "System design", "T. Mansour", "below", "2026-12-10", "Older packet weak."),
    obsRow("o3", "A-402", "R3", "System design", "K. Osei", "at", "2026-12-18", "Newer packet at anchor."),
    obsRow("o4", "A-402", "R3", "System design", "L. Fischer", "below", "", "SECRET UNRELEASED EXCERPT"),
  ] };
  const page = await mount("interview_debrief", { live });
  await page.waitForFunction(() => document.getElementById("rv-src").textContent.startsWith("Live"));
  let f = await facts(page);
  assert.match(f.src, /A-402/, "the newest release first");
  assert.equal(await counted(page, "Waiting for release"), "1", "counted once, in the bar's menu");
  assert.match(f.src, /2 packets/);
  assert.equal(f.rows, 1);
  assert.doesNotMatch(f.words, /SECRET UNRELEASED EXCERPT|Older packet|A-401/, "no other packet and no unreleased excerpt");
  assert.doesNotMatch(await page.textContent("#rv-list .u-pane-body"), /Differ/, "never compared across packets");
  assert.match(await page.textContent("#rv-insp"), /1 waiting for release/);
  // Its brief and CSV stay neutral: no interviewer, level or excerpt, and no context.
  await page.click("#rv-acts .u-btn.pri");
  const b = await page.evaluate(() => __log.briefs.at(-1));
  assert.equal(b.context, undefined);
  assert.doesNotMatch(JSON.stringify(b), /Osei|Fischer|at anchor|below anchor|Newer packet|SECRET/i);
  await page.click("#rv-csv");
  const csv = await page.evaluate(() => __log.csv);
  assert.doesNotMatch(JSON.stringify(csv), /Osei|Fischer|anchor|SECRET/i);
  // The other packet, by its own key; what is marked on one never shows on the other.
  await page.evaluate(() => { window.__select = "A-401\u0001R2"; });
  await page.click('#rv-bar2 .u-btn');
  await page.waitForFunction(() => document.getElementById("rv-src").textContent.includes("A-401"));
  f = await facts(page);
  assert.match(await page.textContent("#rv-list .u-pane-body"), /Differ/);
  assert.doesNotMatch(f.words, /SECRET|Newer packet/);
  await page.click('#rv-acts .u-btn:has-text("Mark discussed")');
  await page.evaluate(() => { window.__select = "A-402\u0001R3"; });
  await page.click('#rv-bar2 .u-btn');
  await page.waitForFunction(() => document.getElementById("rv-src").textContent.includes("A-402"));
  assert.doesNotMatch(await page.textContent("#rv-list .u-pane-body"), /Discussed/, "A-401's mark stays on A-401");
  const ids = await page.evaluate(() => [...document.querySelectorAll(".u-wrow[data-key], .rv-row")].map((r) => r.getAttribute("data-key") ?? r.getAttribute("data-id")));
  assert.ok(ids.every((id) => /^c[0-9a-z]+$/.test(id)));
  await page.close();
});

test("browser P1-2: Hiring Pipeline never says a contact is allowed when its row does not say so", { skip: !LIVE && "set CHROME for the browser lane" }, async () => {
  const live = { applications: [
    { id: "u1", rev: "1", cells: { alias: "A-701", role: "Support Lead", stage: "screen" } },
    { id: "u2", rev: "1", cells: { alias: "A-702", role: "Support Lead", stage: "screen", contact: "opted_out" } },
  ] };
  const page = await mount("hiring_pipeline", { live });
  await page.waitForFunction(() => document.getElementById("rv-src").textContent.startsWith("Live"));
  await page.click(row("u1"));
  const insp = await page.textContent("#rv-insp");
  assert.match(insp, /Contact\s*Check at source/);
  assert.doesNotMatch(insp, /Allowed/);
  await page.click("#rv-acts .u-btn.pri");
  const b = await page.evaluate(() => __log.briefs.at(-1));
  assert.deepEqual(b.facts.find((x) => x[0] === "Contact"), ["Contact", "Check at source"]);
  assert.doesNotMatch(JSON.stringify(b), /Allowed/);
  await page.click("#rv-csv");
  const csv = await page.evaluate(() => __log.csv.rows);
  const at = csv[0].indexOf("Contact");
  assert.equal(csv.find((r) => r[0] === "A-701")[at], "", "unknown contact is a blank cell");
  assert.equal(csv.find((r) => r[0] === "A-702")[at], "Opted out");
  await page.click(row("u2"));
  assert.match(await page.textContent(".sk-call"), /No contact[\s\S]*Opted out/);
  await page.close();
});

test("browser P2-1/P2-2: an unbound slot is never polled, a sample edit after a failed read shows, rate_limited is retried, focus stays", { skip: !LIVE && "set CHROME for the browser lane" }, async () => {
  // Preview: every slot unbound. One read, no polling, and an edit shows at once.
  let page = await mount("hiring_pipeline", { listFail: "unavailable" });
  await page.waitForTimeout(2600);
  const reads = await page.evaluate(() => __log.calls.filter((c) => c.op === "list").length);
  assert.ok(reads <= 2, `no polling of slots that never answered (${reads} reads)`);
  await page.click(row("app-a-101"));
  await page.evaluate(() => { window.__select = "Review portfolio link"; });
  await more(page, "Next step");
  await page.waitForTimeout(100);
  assert.match(await page.textContent("#rv-insp"), /Next step\s*Review portfolio link/);
  assert.match(await page.textContent(row("app-a-101")), /Review portfolio link/);
  await page.close();
  // Live with a rate-limited secondary slot at the flip: read again later. An unbound optional slot: never polled.
  const live = { applications: [{ id: "a1", rev: "1", cells: { alias: "A-901", role: "Support Lead", stage: "screen" } }], next_steps: [] };
  page = await mount("hiring_pipeline", { live });
  await page.waitForFunction(() => document.getElementById("rv-src").textContent.startsWith("Live"));
  await page.evaluate(() => { window.__listFail = { next_steps: "rate_limited" }; window.__subs.next_steps.forEach((cb) => cb({ seq: 1, kind: "invalidate" })); });
  const before = await page.evaluate(() => __log.calls.filter((c) => c.op === "list" && c.slot === "next_steps").length);
  await page.waitForTimeout(1700);
  const after = await page.evaluate(() => __log.calls.filter((c) => c.op === "list" && c.slot === "next_steps").length);
  assert.ok(after > before, "rate_limited is read again");
  const apps = await page.evaluate(() => __log.calls.filter((c) => c.op === "list" && c.slot === "applications").length);
  assert.equal(apps, 1, "only the failed slot is read again");
  // A background read that changes nothing leaves the inspector and the focused row as they were.
  await page.evaluate(() => { window.__listFail = null; document.querySelector("#rv-overview .sk-lead").setAttribute("data-mark", "kept"); });
  await page.focus(row("a1"));
  await page.evaluate(() => window.__subs.applications.forEach((cb) => cb({ seq: 2, kind: "invalidate" })));
  await page.waitForTimeout(300);
  assert.equal(await page.evaluate(() => document.querySelector("#rv-overview .sk-lead")?.getAttribute("data-mark")), "kept");
  assert.equal(await page.evaluate(() => document.activeElement?.getAttribute("data-key")), "a1");
  await page.close();
  // A never-bound optional slot next to a bound one: read once, then left alone until its feed says so.
  page = await mount("hiring_pipeline", { live, listFail: { next_steps: "unavailable" } });
  await page.waitForFunction(() => document.getElementById("rv-src").textContent.startsWith("Live"));
  await page.waitForTimeout(2200);
  assert.ok(await page.evaluate(() => __log.calls.filter((c) => c.op === "list" && c.slot === "next_steps").length) <= 1);
  await page.close();
});

test("browser P2-3: the store keeps only rows present, stays under its budget, and says when a save fails; sample edits are the member's", { skip: !LIVE && "set CHROME for the browser lane" }, async () => {
  let page = await mount("hiring_pipeline", {});
  await page.click(row("app-a-101"));
  await page.evaluate(() => { window.__select = "Review portfolio link"; });
  await more(page, "Next step");
  await page.waitForTimeout(100);
  assert.deepEqual(await page.evaluate(() => __log.stores.at(-1).o), { scope: "member" });
  await page.evaluate(() => { window.__storeFail = true; window.__select = "Review application"; });
  await more(page, "Next step");
  await page.waitForTimeout(150);
  assert.ok(await page.evaluate(() => __log.toasts.some((t) => /Not saved/.test(t))));
  await page.close();
  const ghost = { patch: { ghost: { owner: "X" }, a1: { next: "Old", _b: { next: "s-gone@1" } } }, log: { ghost: Array.from({ length: 50 }, (_, i) => ({ id: "g" + i, at: "2026-12-0" + ((i % 9) + 1) + "T00:00:00Z", title: "x".repeat(900), detail: "" })) } };
  page = await mount("hiring_pipeline", { live: { applications: [{ id: "a1", rev: "1", cells: { alias: "A-901", role: "Support Lead", stage: "screen", owner: "D. Park" } }], next_steps: [] }, storeInit: ghost });
  await page.waitForFunction(() => document.getElementById("rv-src").textContent.startsWith("Live"));
  await page.evaluate(() => { window.__select = "Send screen slots"; });
  await more(page, "Next step");
  await page.waitForTimeout(150);
  const saved = await page.evaluate(() => __log.store);
  assert.deepEqual(Object.keys(saved.v.patch), ["a1"], "only rows present");
  assert.deepEqual(Object.keys(saved.v.log), ["a1"]);
  assert.ok(new TextEncoder().encode(JSON.stringify(saved.v)).length < 64 * 1024);
  assert.equal(saved.o, undefined, "live working state is the View's shared store");
  await page.close();
});

test("browser P2-4: a local override gives way when what it replaced changes at its source", { skip: !LIVE && "set CHROME for the browser lane" }, async () => {
  const live = {
    applications: [{ id: "a1", rev: "1", cells: { alias: "A-901", role: "Support Lead", stage: "debrief" } }],
    next_steps: [{ id: "s1", rev: "1", title: "A-901 \u00b7 Release scorecards for debrief", state: "open", due: "2027-01-05" }],
  };
  let page = await mount("hiring_pipeline", { live });
  await page.waitForFunction(() => document.getElementById("rv-src").textContent.startsWith("Live"));
  await page.evaluate(() => { window.__select = "Hold debrief"; });
  await more(page, "Next step");
  await page.waitForTimeout(100);
  assert.match(await page.textContent("#rv-insp"), /Next step\s*Hold debrief/);
  await page.evaluate(() => {
    window.__live.next_steps = [{ id: "s1", rev: "2", title: "A-901 \u00b7 Release scorecards for debrief", state: "done" }, { id: "s2", rev: "1", title: "A-901 \u00b7 Verify level and band reference", state: "open", due: "2027-01-07" }];
    window.__subs.next_steps.forEach((cb) => cb({ seq: 3, kind: "invalidate" }));
  });
  await page.waitForFunction(() => /Verify level and band reference/.test(document.querySelector("#rv-insp").textContent));
  assert.doesNotMatch(await page.textContent(row("a1")), /Hold debrief/);
  await page.close();
  // Onboarding: dates shown for one start never hide a second move.
  const ob = { milestones: [{ id: "m1", rev: "1", title: "J-901 \u00b7 Accounts requested", state: "open" }], joiners: [{ id: "j1", rev: "1", cells: { alias: "J-901", role: "Designer", team: "Design", start: "2027-01-13", start_was: "2027-01-06" } }] };
  page = await mount("onboarding", { live: ob });
  await page.waitForFunction(() => document.getElementById("rv-src").textContent.startsWith("Live"));
  await page.click('.sk-call .sk-acts .u-btn:has-text("Show new dates")');
  await page.waitForTimeout(100);
  assert.equal(await page.locator(".sk-call").count(), 0);
  await page.evaluate(() => {
    window.__live.joiners = [{ id: "j1", rev: "2", cells: { alias: "J-901", role: "Designer", team: "Design", start: "2027-01-20", start_was: "2027-01-13" } }];
    window.__subs.joiners.forEach((cb) => cb({ seq: 4, kind: "invalidate" }));
  });
  await page.waitForFunction(() => /Start moved/.test(document.querySelector("#rv-insp").textContent));
  assert.match(await page.textContent(".sk-call"), /Jan 13 \u2192 Jan 20/);
  await page.close();
});

test("browser P2-5: Onboarding keeps every milestone column, with a placeholder and a count for each one without a Task", { skip: !LIVE && "set CHROME for the browser lane" }, async () => {
  const live = { milestones: [{ id: "m1", rev: "1", title: "J-901 \u00b7 Equipment shipped", state: "done" }, { id: "m5", rev: "1", title: "J-901 \u00b7 Access verified", state: "blocked" }], joiners: [{ id: "j1", rev: "1", cells: { alias: "J-901", role: "Designer", team: "Design", start: "2027-02-01" } }] };
  const page = await mount("onboarding", { live });
  await page.waitForFunction(() => document.getElementById("rv-src").textContent.startsWith("Live"));
  const cells = await page.evaluate(() => [...document.querySelectorAll('.rv-row[data-id="j1"] .ob-c')].map((c) => c.textContent));
  assert.equal(cells.length, 7);
  assert.equal(cells[0], "Done");
  assert.equal(cells[4], "Blocked", "Access verified stays under D+1");
  assert.deepEqual([cells[1], cells[2], cells[3], cells[5], cells[6]], ["\u2014", "\u2014", "\u2014", "\u2014", "\u2014"]);
  assert.match((await facts(page)).src, /5 milestones without a Task/);
  assert.match(await page.textContent("#rv-insp"), /No Task yet\s*5/);
  await page.close();
});

test("browser P2-6/P2-7: Open Roles writes the filled and approved dates, and gates Approved, Recruiting and Filled on an approval reference", { skip: !LIVE && "set CHROME for the browser lane" }, async () => {
  const seat = (id, approval, state) => ({ id, rev: "4", cells: { seat: id.toUpperCase(), role: "Designer", team: "Design", target: "2027-03", state, approval, owner: "P. Nair", postings: 1, requisitions: "REQ-1 Careers page 2027-01-02" } });
  const page = await mount("open_roles", { live: { seats: [seat("s-1", "", "requested"), seat("s-2", "HC-9", "recruiting")], tasks: [] } });
  await page.waitForFunction(() => document.getElementById("rv-src").textContent.startsWith("Live"));
  await page.click(row("s-1"));
  await page.evaluate(() => { window.__pick = null; });
  await page.click('#rv-acts .u-btn:has-text("State")');
  await page.waitForTimeout(50);
  const items = await page.evaluate(() => __log.menus.at(-1));
  for (const id of ["approved", "recruiting", "filled"]) assert.equal(items.find((i) => i.id === id).disabled, true, `${id} needs a reference`);
  await page.click(row("s-2"));
  await page.evaluate(() => { window.__pick = "filled"; });
  await page.click('#rv-acts .u-btn:has-text("State")');
  await page.waitForFunction(() => __log.calls.some((c) => c.op === "patch"));
  const w = await page.evaluate(() => __log.calls.find((c) => c.op === "patch"));
  assert.equal(w.input.cells.state, "filled");
  assert.match(w.input.cells.filled, /^\d{4}-\d{2}-\d{2}$/);
  await page.close();
});

test("browser P2-8/Minors: follow-ups for any criterion, distinct ids for any script, a __proto__ row, and 'of … seen'", { skip: !LIVE && "set CHROME for the browser lane" }, async () => {
  const live = { observations: [
    obsRow("o1", "A-501", "R1", "Customer empathy", "R. Ortiz", "at", "2026-12-10", "Listened first."),
    obsRow("o2", "A-501", "R1", "Коммуникация", "R. Ortiz", "at", "2026-12-10", "Clear."),
    obsRow("o3", "A-501", "R1", "Лидерство", "R. Ortiz", "near", "2026-12-10", "Some."),
  ] };
  let page = await mount("interview_debrief", { live });
  await page.waitForFunction(() => document.getElementById("rv-src").textContent.startsWith("Live"));
  const ids = await page.evaluate(() => [...document.querySelectorAll(".u-wrow[data-key], .rv-row")].map((r) => r.getAttribute("data-key") ?? r.getAttribute("data-id")));
  assert.equal(new Set(ids).size, 3, "non-Latin names keep their own ids");
  await page.click(`${ROW}:has-text("Customer empathy")`);
  await page.evaluate(() => { window.__select = null; });
  await page.click('#rv-acts .u-btn:has-text("Follow-up")');
  await page.waitForTimeout(50);
  const o = await page.evaluate(() => __log.selects.at(-1));
  assert.ok(o && o.options.length >= 3, "criterion-agnostic questions are offered");
  await page.close();
  // Its columns say who has seen what; where there are none, the row does.
  page = await mount("interview_debrief", { live, width: 600 });
  await page.waitForFunction(() => document.getElementById("rv-src").textContent.startsWith("Live"));
  assert.match(await page.textContent("#rv-list .u-pane-body"), /1 of 1 seen/);
  await page.close();
  page = await mount("hiring_pipeline", { live: { applications: [{ id: "__proto__", rev: "1", cells: { alias: "A-990", role: "Support Lead", stage: "screen" } }, { id: "b2", rev: "1", cells: { alias: "A-991", role: "Support Lead", stage: "applied" } }] } });
  await page.waitForFunction(() => document.getElementById("rv-src").textContent.startsWith("Live"));
  await page.click(row("__proto__"));
  assert.match(await page.textContent("#rv-insp .u-bar-t"), /A-990/);
  // Live with no stage dates and no owners: no invented age, and Assign says so.
  assert.doesNotMatch((await facts(page)).words, /oldest 0 days/);
  await page.evaluate(() => { window.__select = null; });
  await more(page, "Assign");
  await page.waitForTimeout(50);
  assert.ok(await page.evaluate(() => __log.toasts.some((t) => /No owners/.test(t))));
  await page.close();
});

test("browser Inv 7: --u-fault colours only a single-word process signal, never a fill, never a judgment of a person", { skip: !LIVE && "set CHROME for the browser lane" }, async () => {
  for (const slug of VIEWS) for (const mode of ["dark", "light"]) {
    const page = await mount(slug, { mode });
    const out = await page.evaluate(() => {
      const probe = document.createElement("i"); probe.style.color = "var(--u-fault)"; document.body.append(probe); const fault = getComputedStyle(probe).color; probe.remove();
      const all = [...document.querySelectorAll(".rv *")].filter((e) => e.getBoundingClientRect().width > 0);
      return { words: all.filter((e) => getComputedStyle(e).color === fault && e.children.length === 0 && !e.closest("pill-icon")).map((e) => e.textContent.trim()),
        // An icon in that ink names the same, by itself or in the words it stands before.
        icons: all.filter((e) => e.localName === "pill-icon" && getComputedStyle(e).color === fault).map((e) => e.getAttribute("label") || e.parentElement.textContent.trim()), fills: all.filter((e) => getComputedStyle(e).backgroundColor === fault).length };
    });
    assert.equal(out.fills, 0, `${slug} ${mode} fault fills`);
    for (const w of out.words) assert.match(w, /^(Outdated|Unposted|Differ|Blocked)$/, `${slug} ${mode}: ${w}`);
    for (const w of out.icons) assert.match(w, /\b(?:Outdated|Unposted|Differ|Blocked)\b/i, `${slug} ${mode} icon: ${w}`);
    await page.close();
  }
});

/* ---- Step 4b regressions (Review 2 #48139) ---- */

test("browser R2-P1: a write sends the revision its action was taken on; a newer one read since answers as a conflict, unsent", { skip: !LIVE && "set CHROME for the browser lane" }, async () => {
  const live = { applications: [{ id: "a1", rev: "1", cells: { alias: "A-901", role: "Support Lead", stage: "screen" } }], next_steps: [] };
  const page = await mount("hiring_pipeline", { live });
  await page.waitForFunction(() => document.getElementById("rv-src").textContent.startsWith("Live"));
  await page.evaluate(() => { window.__pick = "interview"; window.__confirmDefer = true; });
  await page.click('#rv-acts .u-btn:has-text("Move")');
  await page.waitForFunction(() => typeof window.__confirmResolve === "function");
  // While the confirm is open, someone else moves it: rev 2 at Debrief, heard through the slot's feed.
  await page.evaluate(() => {
    window.__live.applications = [{ id: "a1", rev: "2", cells: { alias: "A-901", role: "Support Lead", stage: "debrief" } }];
    window.__subs.applications.forEach((cb) => cb({ seq: 1, kind: "invalidate" }));
  });
  await page.waitForFunction(() => /Debrief/.test(document.querySelector(`.u-wrow[data-key="a1"]`).textContent));
  await page.evaluate(() => window.__confirmResolve(true));
  await page.waitForFunction(() => __log.toasts.some((t) => /Changed at its source/.test(t)));
  assert.deepEqual(await page.evaluate(() => __log.calls.filter((c) => c.op === "patch")), [], "nothing sent over the newer revision");
  assert.match(await page.textContent(row("a1")), /Debrief/, "the source's move stands");
  await page.close();
});

test("browser R2-P2-1: a background read that changes only a section (a milestone's state) redraws the inspector", { skip: !LIVE && "set CHROME for the browser lane" }, async () => {
  const live = { milestones: [{ id: "m1", rev: "1", title: "J-901 \u00b7 Equipment shipped", state: "open" }, { id: "m2", rev: "1", title: "J-901 \u00b7 Accounts requested", state: "open" }], joiners: [{ id: "j1", rev: "1", cells: { alias: "J-901", role: "Designer", team: "Design", start: "2027-02-01" } }] };
  const page = await mount("onboarding", { live });
  await page.waitForFunction(() => document.getElementById("rv-src").textContent.startsWith("Live"));
  assert.match(await page.textContent('#rv-insp .rv-line:has-text("Accounts requested")'), /Open/);
  await page.evaluate(() => {
    window.__live.milestones[1] = { id: "m2", rev: "2", title: "J-901 \u00b7 Accounts requested", state: "in_progress" };
    window.__subs.milestones.forEach((cb) => cb({ seq: 2, kind: "invalidate" }));
  });
  await page.waitForFunction(() => /Started/.test(document.querySelectorAll("#rv-insp .rv-line")[1]?.textContent || ""));
  assert.match(await page.textContent('#rv-insp .rv-line:has-text("Accounts requested")'), /Started/);
  await page.close();
});

test("browser R2-P2-2: Interview Debrief keeps each packet's marks and history while another packet is on screen", { skip: !LIVE && "set CHROME for the browser lane" }, async () => {
  const live = { observations: [
    obsRow("o1", "A-501", "R1", "System design", "R. Ortiz", "at", "2026-12-10", "x"),
    obsRow("o2", "A-502", "R1", "System design", "K. Osei", "at", "2026-12-18", "y"),
  ] };
  const page = await mount("interview_debrief", { live });
  await page.waitForFunction(() => document.getElementById("rv-src").textContent.startsWith("Live"));
  const go = async (key, app) => {
    await page.evaluate((k) => { window.__select = k; }, key);
    await page.click('#rv-bar2 .u-btn');
    await page.waitForFunction((a) => document.getElementById("rv-src").textContent.includes(a), app);
  };
  assert.match((await facts(page)).src, /A-502/);
  await page.click('#rv-acts .u-btn:has-text("Mark discussed")');
  await go("A-501\u0001R1", "A-501");
  await page.click('#rv-acts .u-btn:has-text("Mark discussed")');
  await go("A-502\u0001R1", "A-502");
  assert.match(await page.textContent("#rv-list .u-pane-body"), /Discussed/, "A-502's mark survives A-501's save");
  assert.match(await page.textContent("#rv-insp"), /Marked discussed/, "and its history");
  const saved = await page.evaluate(() => Object.keys(__log.store.v.patch).length);
  assert.equal(saved, 2, "both packets' marks are in the store");
  await page.close();
});

/* ---- Opus 5.6 craft polish: what is drawn, and the two folded items ---- */

test("browser: an observation changed at its source, its question, date or revision alone, redraws the open inspector", { skip: !LIVE && "set CHROME for the browser lane" }, async () => {
  const live = { observations: [obsRow("o1", "A-601", "R1", "System design", "R. Ortiz", "at", "2026-12-10", "Same words.")] };
  const page = await mount("interview_debrief", { live });
  await page.waitForFunction(() => document.getElementById("rv-src").textContent.startsWith("Live"));
  assert.match(await page.textContent("#rv-insp"), /Asked: Q\s*Same words\./, "what was asked, then what was seen");
  const push = async (rev, cells) => {
    await page.evaluate(([rv, c]) => {
      document.querySelector("#rv-overview .sk-lead").setAttribute("data-mark", "old");
      const o = window.__live.observations[0]; window.__live.observations[0] = { ...o, rev: rv, cells: { ...o.cells, ...c } };
      window.__subs.observations.forEach((cb) => cb({ seq: Number(rv), kind: "invalidate" }));
    }, [rev, cells]);
    await page.waitForFunction(() => !document.querySelector("#rv-overview .sk-lead").hasAttribute("data-mark"));
  };
  await push("2", { question: "Walk through a failed payment." });
  assert.match(await page.textContent("#rv-insp"), /Asked: Walk through a failed payment\./);
  await push("3", { submitted: "2026-12-04" });
  assert.match(await page.textContent("#rv-insp"), /Dec 4/);
  await push("4", { anchor: "Names each failure mode" });
  assert.match(await page.textContent('#rv-insp .u-isec[aria-label="Anchor"] .u-prose'), /Names each failure mode/);
  await push("5", {});
  await page.close();
});

test("browser: Hiring Pipeline says why a row is up once, over its rows, and in words on the row when nothing else says it", { skip: !LIVE && "set CHROME for the browser lane" }, async () => {
  const page = await mount("hiring_pipeline");
  const heads = () => page.evaluate(() => [...document.querySelectorAll("#rv-rows .u-group-h")].map((g) => [g.querySelector(".u-group-t").textContent.replace(/\d+$/, ""), Number(g.querySelector(".u-group-n").textContent)]));
  const got = await heads();
  assert.deepEqual(got.map((g) => g[0]), ["Decide", "Follow-ups", "Stalled", "Later"]);
  assert.equal(got.reduce((n, g) => n + g[1], 0), 48, "every application under one heading");
  const says = () => page.evaluate(() => [...document.querySelectorAll('.u-wrow[data-key] .u-wrow-m [data-tone]')].filter((e) => e.textContent === "Decide").length);
  assert.equal(await says(), 0);
  await page.evaluate(() => { window.__pick = "s:age"; });
  await page.click("#rv-sort");
  await page.waitForFunction(() => document.querySelectorAll("#rv-rows .u-group-h").length === 1);
  assert.ok((await says()) > 0, "said on the row once no heading says it");
  await page.close();
});

test("browser: the matrices keep a column to an interviewer and a milestone, and say the same in words where they do not fit", { skip: !LIVE && "set CHROME for the browser lane" }, async () => {
  for (const [slug, n] of [["interview_debrief", 4], ["onboarding", 7]]) {
    let page = await mount(slug);
    const cols = await page.evaluate(() => [...document.querySelectorAll(".rv-head, .rv-row")].map((t) => [...t.querySelectorAll(".rv-c")].map((c) => Math.round(c.getBoundingClientRect().left))));
    assert.equal(cols.length, 7, `${slug} a header and six rows`);
    for (const c of cols) assert.deepEqual(c, cols[0], `${slug} columns line up`);
    assert.equal(cols[0].length, n);
    // Its columns' names are only seen: each row says itself whole to a screen reader.
    const said = await page.evaluate(() => [...document.querySelectorAll(".rv-row")].map((r) => r.getAttribute("aria-label")));
    assert.match(said[slug === "onboarding" ? 1 : 0], slug === "onboarding" ? /^J-202, Support Specialist, 2 of 7 done, Equipment shipped blocked, / : /^System design, Differ, R\. Ortiz at anchor, T\. Mansour below anchor$/);
    const clipped = await page.evaluate(() => [...document.querySelectorAll(".rv-c")].filter((c) => c.scrollWidth > c.clientWidth + 1).map((c) => c.textContent));
    assert.deepEqual(clipped, [], `${slug} every word fits its column`);
    await page.close();
    page = await mount(slug, { width: 390, height: 844, frame: "phone" });
    assert.equal(await page.evaluate(() => [...document.querySelectorAll(".rv-head, .rv-row")].filter((e) => e.getBoundingClientRect().width > 0).length), 0);
    assert.match((await facts(page)).words, slug === "onboarding" ? /Equipment shipped / : /R\. Ortiz at anchor/);
    await page.close();
  }
  // More interviewers than fit: no columns, each said in words on its row.
  const live = { observations: ["R. Ortiz", "T. Mansour", "K. Osei", "L. Fischer", "S. Ahmed", "J. Reyes"].map((who, i) => obsRow("o" + i, "A-701", "R1", "System design", who, "at", "2026-12-10", "x")) };
  const page = await mount("interview_debrief", { live });
  await page.waitForFunction(() => document.getElementById("rv-src").textContent.startsWith("Live"));
  const f = await facts(page);
  assert.match(f.words, /J\. Reyes at anchor/);
  assert.equal(f.overflowX, 0);
  await page.close();
});

/** A matrix as it is drawn, in pixels: how far any row strays from the header's columns, and what runs into what. */
const geometry = () => {
  const box = (e) => e.getBoundingClientRect();
  const shown = (e) => box(e).width > 0 && box(e).height > 0;
  const words = (e) => { const g = document.createRange(); g.selectNodeContents(e); return g.getBoundingClientRect(); };
  const head = document.querySelector(".rv-head");
  const out = { shown: !!head && shown(head), rows: 0, columns: 0, drift: 0, spills: [], touching: [], wrapped: 0, ragged: 0 };
  // The name's name starts on one line too, row to row.
  const second = [...document.querySelectorAll("#rv-list .u-wrow-t")].filter(shown).map((e) => box(e).left);
  if (second.length) out.ragged = Math.max(...second) - Math.min(...second);
  if (!out.shown) return out;
  const cells = (row) => [...row.querySelectorAll(".rv-c")];
  // A row is its icon, its name, its cells and what it comes to.
  const lines = (row) => [box(row.children[1]).left, ...cells(row).map((c) => box(c).left), box(row.lastElementChild).right];
  const want = lines(head); out.columns = want.length;
  for (const row of [head, ...document.querySelectorAll(".rv-row")]) {
    if (row !== head) out.rows++;
    lines(row).forEach((x, i) => { out.drift = Math.max(out.drift, Math.abs(x - want[i])); });
    const cs = cells(row), side = row.lastElementChild;
    // Its name's words as drawn: up to where their own column ends.
    const name = row.children[1], own = [{ right: Math.min(words(name).right, box(name).right) }];
    // Every cell on the row's first line: a template short of columns would wrap them, each still under a column.
    const mid = (e) => (box(e).top + box(e).bottom) / 2;
    for (const e of [...cs, side]) if (box(e).height && Math.abs(mid(e) - mid(cs[0])) > 1) out.wrapped++;
    for (const o of own) if (o.right > words(cs[0]).left - 6) out.spills.push(row.textContent.slice(0, 24));
    cs.forEach((c, i) => { const next = cs[i + 1] ? words(cs[i + 1]).left : words(side).width ? words(side).left : box(side).right; if (words(c).width && words(c).right > next - 6) out.touching.push(c.textContent); });
  }
  return out;
};

test("browser: a matrix is one grid: header and rows on the same lines at every width, and column one keeps to itself", { skip: !LIVE && "set CHROME for the browser lane" }, async () => {
  // A View's own widths: 1100 is a 1440px window beside the app's sidebar, 760 a 1100px one (the register alone), 1600 a wide one;
  // Interview Debrief's is alone at 940 and just beside its inspector at 1010.
  for (const [slug, columns, rows] of [["onboarding", 9, 6], ["interview_debrief", 6, 6]]) for (const width of slug === "interview_debrief" ? [760, 940, 1010, 1100, 1240, 1600] : [760, 1100, 1240, 1600]) {
    const page = await mount(slug, { width });
    const g = await page.evaluate(geometry);
    assert.deepEqual({ shown: g.shown, rows: g.rows, columns: g.columns }, { shown: true, rows, columns }, `${slug} at ${width}`);
    assert.ok(g.drift < 0.05, `${slug} at ${width}: columns drift ${g.drift}px`);
    assert.equal(g.wrapped, 0, `${slug} at ${width}: cells off their row's line`);
    assert.deepEqual(g.spills, [], `${slug} at ${width}: column one runs under another`);
    assert.deepEqual(g.touching, [], `${slug} at ${width}: words touch`);
    assert.equal((await facts(page)).overflowX, 0);
    await page.close();
  }
  // Its rows are of one height but where a name wraps, and a column with a heading has a word or a dash in every row.
  for (const slug of ["onboarding", "interview_debrief"]) {
    const page = await mount(slug, { width: 1100 });
    const h = await page.evaluate(() => ({ heights: [...new Set([...document.querySelectorAll(".rv-row")].map((r) => Math.round(r.getBoundingClientRect().height)))], holes: [...document.querySelectorAll(".rv-row")].filter((r) => [...r.querySelectorAll(".rv-c"), r.lastElementChild].some((c) => !c.innerText.trim())).length }));
    if (slug === "onboarding") assert.equal(h.heights.length, 1, `rows of ${h.heights}`);
    assert.equal(h.holes, 0, `${slug} cells with nothing in them`);
    await page.close();
  }
  // The header and the strip say all they have at a View's every width, a narrow desktop's too.
  for (const slug of VIEWS) for (const width of [512, 760, 850, 940, 1100]) {
    const page = await mount(slug, { width });
    const cut = await page.evaluate(() => [...document.querySelectorAll("#rv-src > :last-child, .sk-attn .sk-t, .sk-attn .sk-f")].filter((e) => e.scrollWidth > e.clientWidth + 1).map((e) => e.id || e.className));
    assert.deepEqual(cut, [], `${slug} at ${width}: words cut in its header`);
    assert.equal((await facts(page)).overflowX, 0, `${slug} at ${width}`);
    await page.close();
  }
  // No room for the columns beside the inspector: words, never a squeezed grid. Seven milestones ask for the page itself sooner.
  for (const [slug, width] of [["onboarding", 640], ["interview_debrief", 640]]) {
    const page = await mount(slug, { width });
    assert.equal((await page.evaluate(geometry)).shown, false, slug);
    assert.equal((await facts(page)).overflowX, 0);
    await page.close();
  }
  // Long names stay in their column, and a full panel of five still fits.
  const joiners = [{ id: "j1", rev: "1", cells: { alias: "J-901", role: "Principal Infrastructure Reliability Engineer", team: "Platform Engineering", start: "2027-02-01", manager: "A. Constantinopoulos" } }];
  let page = await mount("onboarding", { width: 1100, live: { joiners, milestones: [{ id: "m1", rev: "1", title: "J-901 \u00b7 Equipment shipped", state: "blocked", note: "Laptop on backorder" }] } });
  await page.waitForFunction(() => document.getElementById("rv-src").textContent.startsWith("Live"));
  let g = await page.evaluate(geometry);
  assert.deepEqual([g.shown, g.wrapped, g.spills, g.touching], [true, 0, [], []]); assert.ok(g.drift < 0.05);
  await page.close();
  page = await mount("interview_debrief", { width: 1100, live: { observations: ["R. Ortiz", "T. Mansour", "K. Osei", "L. Fischer", "S. Ahmed"].map((who, i) => obsRow("o" + i, "A-701", "R1", i % 2 ? "System design" : "Ownership", who, "at", "2026-12-10", "x")) } });
  await page.waitForFunction(() => document.getElementById("rv-src").textContent.startsWith("Live"));
  g = await page.evaluate(geometry);
  assert.deepEqual([g.shown, g.columns, g.wrapped, g.spills, g.touching], [true, 7, 0, [], []]); assert.ok(g.drift < 0.05);
  // An interviewer with nothing released there is a dash that says no more than that, waiting or not.
  assert.deepEqual(await page.evaluate(() => [...new Set([...document.querySelectorAll('.rv-c[data-c="none"]')].map((c) => c.textContent + "|" + c.title))]), ["\u2014|No released observation"]);
  assert.equal((await facts(page)).overflowX, 0);
  await page.close();
  page = await mount("hiring_pipeline", { width: 1100 });
  assert.ok((await page.evaluate(geometry)).ragged < 0.05, "a name starts on one line down the register");
  await page.close();
});

/** What holds the keyboard: a row's id, else what it says of itself. */
const holder = (page) => page.evaluate(() => { const e = document.activeElement; return e.dataset.id ?? e.dataset.key ?? `${e.getAttribute("role") ?? e.tagName} ${e.textContent.trim().slice(0, 30)}`; });

test("browser: Enter opens the matrix row that has the keyboard, and Back gives it back to that row, never to a tab", { skip: !LIVE && "set CHROME for the browser lane" }, async () => {
  for (const slug of ["interview_debrief", "onboarding"]) {
    // One pane at a tablet's width, nothing chosen yet: Tab stops on the first row, and Enter opens that one.
    let page = await mount(slug, { width: 834, height: 1100 });
    const ids = await page.evaluate(() => [...document.querySelectorAll(".rv-row")].map((r) => r.dataset.id));
    const chosen = () => page.evaluate(() => [...document.querySelectorAll('.rv-row[aria-selected="true"], .u-wrow[aria-selected="true"]')].map((r) => r.dataset.id ?? r.dataset.key));
    const showing = () => page.evaluate(() => document.getElementById("rv-split").dataset.show);
    assert.equal(await page.evaluate(() => document.querySelector('.rv-row[tabindex="0"]').dataset.id), (await chosen())[0] ?? ids[0], slug);
    for (const id of [ids[0], ids[3], ids[1]]) {
      await page.focus(row(id));
      await page.keyboard.press("Enter");
      assert.deepEqual([await showing(), await chosen()], ["detail", [id]], `${slug}: Enter on ${id}`);
      assert.doesNotMatch(await page.textContent("#rv-title"), /^Pick a/, `${slug}: ${id} is what the detail shows`);
      assert.equal(await page.evaluate(() => document.activeElement.id), "rv-back");
      await page.keyboard.press("Enter");
      await page.waitForTimeout(80);
      assert.deepEqual([await showing(), await holder(page)], ["list", id], `${slug}: Back from ${id}`);
    }
    // The window made narrower with a row open: the matrix goes out of sight, and Back is to the list's own row.
    await page.focus(row(ids[2]));
    await page.keyboard.press("Enter");
    await page.setViewportSize({ width: 600, height: 1100 });
    await page.waitForTimeout(120);
    await page.focus("#rv-back");
    await page.keyboard.press("Enter");
    await page.waitForTimeout(120);
    assert.deepEqual([await showing(), await holder(page), await page.evaluate(() => document.activeElement.matches(".u-wrow"))], ["list", ids[2], true], `${slug}: Back once the window is narrower`);
    await page.close();
    // A phone's rows are the kit's own.
    page = await mount(slug, { width: 390, height: 844, frame: "phone" });
    const key = await page.evaluate(() => [...document.querySelectorAll(".u-wrow[data-key]")][2].dataset.key);
    await page.tap(row(key));
    await page.click("#rv-back");
    await page.waitForTimeout(80);
    assert.deepEqual([await showing(), await holder(page)], ["list", key], `${slug}: Back on a phone`);
    await page.close();
  }
});

test("browser: a matrix follows the separator: a list once it is 640px or less, a matrix again past that, its keys and its mark with it", { skip: !LIVE && "set CHROME for the browser lane" }, async () => {
  for (const slug of ["interview_debrief", "onboarding"]) {
    const page = await mount(slug, { width: 1180 });
    const drawn = () => page.evaluate(() => { const seen = (q) => [...document.querySelectorAll(q)].filter((e) => e.getClientRects().length); return { wide: document.getElementById("rv-list").clientWidth > 640, matrix: seen(".rv-row").length, list: seen(".u-wrow[data-key]").length, chosen: seen('.rv-row[aria-selected="true"], .u-wrow[aria-selected="true"]').map((r) => r.dataset.id ?? r.dataset.key) }; });
    const drag = async (by) => { const s = await page.locator(".u-split-sep").boundingBox(), x = Math.floor(s.x); await page.mouse.move(x, 400); await page.mouse.down(); await page.mouse.move(x + by / 2, 400); await page.mouse.move(x + by, 400); await page.mouse.up(); await page.waitForTimeout(120); };
    let d = await drawn();
    assert.ok(d.wide && d.matrix === 6 && d.list === 0, `${slug} at first: ${JSON.stringify(d)}`);
    await drag(-260);
    d = await drawn();
    assert.ok(!d.wide && d.matrix === 0 && d.list > 0, `${slug} dragged narrow: ${JSON.stringify(d)}`);
    // The row pressed is the one marked, and the arrows move that mark.
    const keys = await page.evaluate(() => [...document.querySelectorAll(".u-wrow[data-key]")].map((r) => r.dataset.key));
    await page.click(`${row(keys[1])} >> visible=true`);
    assert.deepEqual((await drawn()).chosen, [keys[1]], slug);
    // Past a group's heading, where one stands between.
    for (let i = 0; i < 2 && (await holder(page)) !== keys[2]; i++) await page.keyboard.press("ArrowDown");
    await page.waitForTimeout(400);
    assert.deepEqual([(await drawn()).chosen, await holder(page)], [[keys[2]], keys[2]], `${slug}: an arrow after the drag`);
    await drag(260);
    d = await drawn();
    assert.ok(d.wide && d.matrix === 6 && d.list === 0, `${slug} dragged wide: ${JSON.stringify(d)}`);
    assert.deepEqual(d.chosen, [keys[2]], slug);
    await page.close();
  }
});

test("browser: an anchor in Interview Debrief's matrix takes the lines it needs, none cut", { skip: !LIVE && "set CHROME for the browser lane" }, async () => {
  for (const width of [1180, 1194, 834]) {
    const page = await mount("interview_debrief", { width });
    const lines = await page.evaluate(() => [...document.querySelectorAll(".rv-row .sk-m")].map((m) => { const g = document.createRange(); g.selectNodeContents(m); return { tall: Math.round(g.getBoundingClientRect().height), room: Math.round(m.getBoundingClientRect().height), cut: m.scrollHeight > m.clientHeight + 1 || [...m.querySelectorAll("*")].some((e) => e.scrollHeight > e.clientHeight + 1 && getComputedStyle(e).display !== "inline") }; }));
    assert.equal(lines.length, 6);
    assert.ok(lines.every((l) => !l.cut && l.tall <= l.room + 1), `at ${width}: ${JSON.stringify(lines)}`);
    if (width < 1190) assert.ok(lines.some((l) => l.room > 20), `at ${width}: one wraps, or this proves nothing: ${JSON.stringify(lines)}`);
    await page.close();
  }
});

test("browser: on a phone every action is reachable: the first at the foot, the rest under More", { skip: !LIVE && "set CHROME for the browser lane" }, async () => {
  const page = await mount("hiring_pipeline", { width: 390, height: 844, frame: "phone" });
  await page.tap(row("app-a-101"));
  await page.evaluate(() => { window.__pick = "act-0"; window.__select = "Review portfolio link"; });
  await page.tap("#rv-more");
  await page.waitForFunction(() => __log.selects.length === 1);
  assert.deepEqual(await page.evaluate(() => __log.menus.at(-1).filter((i) => i !== "-").map((i) => i.label)), ["Next step", "Assign", "Copy summary", "Export this application"]);
  assert.match(await page.textContent("#rv-insp"), /Next step\s*Review portfolio link/);
  await page.close();
});
