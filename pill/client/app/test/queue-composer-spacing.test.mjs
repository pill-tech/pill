// The Compact frame's pane edges on desktop (sidebar-ux.css, S2): every pane starts on the sidebar's end, an s10h page
// (Queue, Roles) keeps the pane's 16px gutter on both edges, and a thread's composer keeps 16px under it. The phone
// keeps its own frame (app.css). The stylesheets are read as source; the pages are measured in a real browser when
// CHROME is set.

import { test } from "node:test";
import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { readFileSync, readdirSync } from "node:fs";
import { dirname, join, relative, resolve } from "node:path";
import { fileURLToPath } from "node:url";

// Roles as it was is drawn only on a hub that does not offer the redesigned one (`roles/RolesScreen.tsx`), and a
// thread's own terminal only where the hub has no Terminal of its own (`terminal/offered.ts`): the demo's is told to
// leave both out.
process.env.PILL_DEMO_HUB_ENV = JSON.stringify({ PILL_HUB_FEATURES: "-roles_ux_v2,-terminal" });

const SRC = resolve(dirname(fileURLToPath(import.meta.url)), "../src");
const HUB = resolve(dirname(fileURLToPath(import.meta.url)), "../../../target/release/pill-hub");
const rows = (hub, kind) => JSON.parse(execFileSync(HUB, ["get", "rows", JSON.stringify({ kind }), "--data", hub]).toString()).result.map((r) => r.row);
const source = (path) => readFileSync(resolve(SRC, path), "utf8");
const live = !!process.env.CHROME;
const J = JSON.stringify;
const step = (what) => console.log(`step: ${what}`);
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

// ------------------------------------------------------------------ the stylesheets

test("sidebar-ux.css: the pane starts on the sidebar's end, s10h pages keep the gutter, the composer keeps its floor", () => {
  const css = source("design/sidebar-ux.css");
  const s2Start = css.indexOf("S2: the Compact frame");
  const s2End = css.indexOf("S1: the sidebar,");
  assert.ok(s2Start >= 0 && s2End > s2Start, "the Compact frame's section");
  const s2 = css.slice(s2Start, s2End);
  assert.match(s2, /\.bd \.app\.r27:not\(\.phn\)>:is\(\.main,\.th\)\{margin-inline-start:0\}/);
  assert.match(s2, /\.bd \.app\.r27:not\(\.phn\)>\.main\.s10h:not\(\.fill\)\{padding-inline:var\(--u-gutter,16px\)\}/);
  assert.match(s2, /\.bd \.app\.r27:not\(\.phn\)>\.main\.s10h\.fill\{padding-inline:max\(var\(--u-gutter,16px\),calc\(\(100% - 768px\) \/ 2\)\)\}/);
  // The composer's foot: the gutter, and an iPad's home indicator (its safe area) under it.
  assert.match(s2, /\.bd \.app\.r27:not\(\.phn\)>\.th>\.cmp\{padding-bottom:calc\(var\(--u-gutter,16px\) \+ var\(--u-safe-b,0px\)\)\}/);
  // A short window and a window the on-screen keyboard shortens keep the gutter alone (no safe area stacked under it),
  // and with the Terminal open there the foot is 0: the Terminal keeps its 160px floor and the turns are already down to
  // their own padding (about 31px), so any foot put the composer under the window's edge.
  assert.match(s2, /@media \(max-height:500px\)\{\s*\.bd \.app\.r27:not\(\.phn\)>\.th>\.cmp\{padding-bottom:var\(--u-gutter,16px\)\}\s*\.bd \.app\.r27:not\(\.phn\)>\.th>\.term~\.cmp\{padding-bottom:0\}\s*\}/);
  // The keys and an iPad's Shortcuts Bar alike (data-u-kb-bar: Undo, Redo, Paste over the home indicator) fold it.
  assert.match(s2, /^html:is\(\[data-u-kb\],\[data-u-kb-bar\]\) \.bd \.app\.r27:not\(\.phn\)>\.th>\.cmp\{padding-bottom:var\(--u-gutter,16px\)\}$/m);
  assert.match(s2, /^html:is\(\[data-u-kb\],\[data-u-kb-bar\]\) \.bd \.app\.r27:not\(\.phn\)>\.th>\.term~\.cmp\{padding-bottom:0\}$/m);
  // The short window's rules come after the gutter's own (the same 0,6,0 for the plain one: the later wins).
  assert.ok(s2.indexOf("@media (max-height:500px)") > s2.indexOf(".bd .app.r27:not(.phn)>.th>.cmp{padding-bottom:calc("), "the short window's foot after the gutter's");
  assert.match(source("design/canvas.css"), /\.term\s*\{[^}]*min-height:\s*160px/);
  // Roles' More, which the gutter shows sooner, is a finger's 44 on the desktop frame too.
  assert.match(s2, /@media \(pointer:coarse\)\{\.bd \.app\.r27:not\(\.phn\)>\.main\.rlp \.rl-more\{min-width:44px;min-height:44px;text-align:start\}\}/);
  // The thread's column keeps the gutter from the pane's edges, and from the lineage panel beside it.
  assert.match(s2, /\.bd \.app\.r27:not\(\.phn\)>\.th\{padding-inline:max\(var\(--u-gutter,16px\),calc\(\(100% - 768px\) \/ 2\)\)\}/);
  assert.match(s2, /\.bd \.app\.r27:not\(\.phn\)>\.th\.pane\[data-lin="beside"\]\{padding-inline:max\(var\(--u-gutter,16px\),calc\(\(100% - var\(--u-ctx,320px\) - 768px\) \/ 2\)\) calc\(var\(--u-ctx,320px\) \+ max\(var\(--u-gutter,16px\),calc\(\(100% - var\(--u-ctx,320px\) - 768px\) \/ 2\)\)\)\}/);
  // The token and the width the panel is drawn at (ThreadLayout's inline width, lineage.ts) are one number.
  const ctx = source("design/unified.css").match(/--u-ctx: (\d+)px;/)?.[1];
  assert.equal(ctx, source("thread/lineage.ts").match(/export const PANEL_WIDTH = (\d+);/)?.[1], "--u-ctx is the panel's PANEL_WIDTH");
  // ... and outranks the column rules it floors: board9a's `.th` and the lineage's beside rule (0,5,0).
  assert.match(source("design/board9a.css"), /\.th\{position:relative;min-width:0;display:flex;flex-direction:column;padding:18px max\(0px,calc\(\(100% - 768px\)\/2\)\) 0\}/);
  assert.match(source("thread/thread-lineage.css"), /^\.app\.r27>\.th\.pane\[data-lin="beside"\]\{padding-inline:/m);
  // The composer stands on the column's two edges (board9a's 8px on its start edge gone), and the queued messages are its
  // own top (composer-next.css): as wide as it is, no strip set in over it.
  assert.match(s2, /^\.bd \.app\.r27:not\(\.phn\)>\.th>\.cmp>\.comp\{margin-left:0\}$/m);
  assert.doesNotMatch(s2, /\.cmp>\.qs\{margin/);
  assert.match(source("design/composer-next.css"), /\.cmp\.cmp-one\.cmp-one>:is\(\.qs,\.brc,\.acs,\.cmp-up,\.cmp-ed\)\{box-sizing:border-box;width:auto;margin:0;/);
  // Each new rule is the desktop's alone: none reaches the phone.
  const desktopRules = s2.match(/^\.bd \.app\.r27[^{]*\{(?:margin-(?:left|inline-start):0|padding-inline:[^}]*|padding-bottom:calc\(var\(--u-gutter[^}]*)\}$/gm) ?? [];
  assert.ok(desktopRules.length >= 5, J(desktopRules));
  for (const rule of desktopRules) {
    assert.match(rule, /^\.bd \.app\.r27:not\(\.phn\)>/, rule);
  }
  // The phone's composer foot and pane are app.css's, untouched.
  const app = source("design/app.css");
  assert.match(app, /\.bd \.app\.r27\.phn>\.th>\.cmp\{flex:none;padding:8px var\(--phx\) calc\(12px \+ var\(--u-safe-b\)\);background:var\(--ground\)\}/);
  assert.match(app, /\.bd \.app\.r27\.phn>\.main\{margin-inline:0;padding:0 var\(--phx\) 16px\}/);
});

/** Every `.tsx` under src, by its path from there. */
const tsx = (dir = SRC) => readdirSync(dir, { withFileTypes: true }).flatMap((e) => (e.isDirectory() ? tsx(join(dir, e.name)) : e.name.endsWith(".tsx") ? [relative(SRC, join(dir, e.name))] : []));
/** The class lists an element is given in a file: `class="a b"` and `class={{ a: true, b: cond }}` alike. */
const classLists = (text) => [
  ...[...text.matchAll(/\bclass="([^"]*)"/g)].map((m) => m[1].split(/\s+/).filter(Boolean)),
  ...[...text.matchAll(/\bclass=\{\{([^}]*)\}\}/g)].map((m) => [...m[1].matchAll(/(?:^|[,{\s])"?([\w-]+)"?\s*:/g)].map((k) => k[1])),
];

test("the s10h panes are Queue and Roles, as it was and redesigned: no other `.main` in src is s10h, and none is a full-bleed `.fill` page", () => {
  const panes = tsx()
    .map((f) => [f.split("\\").join("/"), classLists(source(f)).filter((c) => c.includes("main") && c.includes("s10h"))])
    .filter(([, lists]) => lists.length);
  assert.deepEqual(panes.map(([f]) => f).sort(), ["queue/Queue.tsx", "roles/Roles.tsx", "roles/RolesLedger.tsx"], J(panes));
  for (const [f, lists] of panes) for (const c of lists) assert.ok(!c.includes("fill"), `${f}: ${c.join(" ")}`);
});

test("the thread's composer is the pane's own child: no split wrapper stands between `.app` and `.th`", () => {
  const thread = source("thread/Thread.tsx");
  assert.match(thread, /<section\s+(?:\/\/[^\n]*\s+)*class="th pane"/);
  // The Composer, the Desk that measures it and the lineage panel are all drawn inside the section.
  const sec = thread.slice(thread.indexOf('"th pane"'));
  assert.ok(sec.indexOf("<Composer") > 0 && sec.indexOf("<LineageFrame") > sec.indexOf("<Composer"));
  assert.match(source("thread/Composer.tsx"), /<div class=\{\["cmp cmp-one", editing\(\) \? "cmp-editing" : "", [^\n]* data-more=/);
  // The Desk reads the composer where it is drawn, so the composer's new floor moves the owner with it.
  assert.match(source("thread/Desk.tsx"), /querySelector<HTMLElement>\(":scope>\.cmp \.comp"\)/);
  const app = source("App.tsx");
  assert.match(app, /<section class="th pane fresh"/);
  // A split's second pane (shell/SplitWorkspace.tsx) is the first's sibling under `.app`, not a wrapper: the first pane is
  // told only its split's context.
  assert.match(app, /<Show when=\{threadsOpened\(\)\}>\s*<ThreadPane id=\{shownThread\(\)\} \/>\s*<\/Show>/);
  const split = source("shell/SplitWorkspace.tsx");
  // ... and the threads kept out of sight beside it are its siblings there too: nothing wraps them.
  assert.match(split, /return <For each=\{kept\(\)\.order\}>\{\(id\) => <ThreadPane id=\{id\} parked=\{\(\) => active\(\) !== id\} split=\{active\(\) === id && splitShown\(\) \? primarySplit : undefined\} \/>\}<\/For>;/);
  assert.match(split, /<Show when=\{shownSecondary\(\)\?\.id\} keyed fallback=\{<PickSlot \/>\}>\s*\{\(id\) => <ThreadPane id=\{id\} split=\{secondarySplit\} \/>\}/);
  // ... and SplitWorkspace returns a bare fragment around it: wrapping it in an element would stand between `.app` and `.th`.
  assert.match(split, /export function SplitWorkspace\([^)]*\)[^{]*\{[\s\S]*?\n  return \(\n    <>\n[\s\S]*?<Show when=\{splitShown\(\)\}>\s*<SplitDivider \/>\s*<Show when=\{shownSecondary\(\)\?\.id\}[\s\S]*?\n    <\/>\n  \);\n\}/);
});

// ------------------------------------------------------------------ in the app

/** A pane's facts: its box, margin, paddings and what it holds, inset from its own edges. */
const PANE = (sel) => `(() => {
  const p = document.querySelector(${J(sel)});
  if (!p) return null;
  const s = getComputedStyle(p);
  const r = p.getBoundingClientRect();
  const bl = parseFloat(s.borderLeftWidth);
  const kids = [...p.children].filter((c) => { const cs = getComputedStyle(c); const cr = c.getBoundingClientRect(); return cs.position !== 'absolute' && cs.position !== 'fixed' && cr.width > 0 && cr.height > 0; });
  return {
    left: r.left, right: r.right, width: r.width, vw: document.documentElement.clientWidth,
    ml: parseFloat(s.marginLeft), pl: parseFloat(s.paddingLeft), pr: parseFloat(s.paddingRight), pt: parseFloat(s.paddingTop), pb: parseFloat(s.paddingBottom),
    inL: kids.length ? Math.min(...kids.map((c) => c.getBoundingClientRect().left - r.left - bl)) : null,
    inR: kids.length ? Math.min(...kids.map((c) => r.right - c.getBoundingClientRect().right)) : null,
    kids: kids.length,
  };
})()`;
/** The thread pane's composer: its foot and the form's clearance from the window's bottom. */
const COMPOSER = `(() => {
  const c = document.querySelector('.app>.th>.cmp');
  const f = c?.querySelector('.comp');
  if (!c || !f) return null;
  const s = getComputedStyle(c);
  const pane = c.parentElement.getBoundingClientRect();
  const fr = f.getBoundingClientRect();
  const desk = [...document.querySelectorAll('.app>.th .desk :is(.desk-own,.desk-side,.desk-intro)')].map((d) => d.getBoundingClientRect()).filter((d) => d.height > 0);
  return {
    pb: parseFloat(s.paddingBottom), pl: parseFloat(s.paddingLeft), pt: parseFloat(s.paddingTop),
    cmpBottom: c.getBoundingClientRect().bottom, gap: innerHeight - f.getBoundingClientRect().bottom, h: innerHeight,
    left: fr.left - pane.left - parseFloat(getComputedStyle(c.parentElement).borderLeftWidth), right: innerWidth - fr.right,
    deskOut: desk.filter((d) => d.bottom > innerHeight + 0.5).length,
  };
})()`;

async function at(app, project, screen, ready, ms = 15_000) {
  await app.run(`__pill.go({ project: ${J(project)}, screen: ${J(screen)} })`);
  return app.until(ready, ms);
}

/** A thread whose composer is drawn (a thread that can be messaged), of those the demo seeds. */
async function composerThread(app) {
  const all = rows(app.hub, "thread");
  const seeded = new Set(app.world.threads ?? []);
  for (const t of [...all.filter((r) => seeded.has(r.id)), ...all.filter((r) => !seeded.has(r.id))].slice(0, 12)) {
    const { id, project = null } = t;
    await app.run(`__pill.go({ project: ${J(project)}, screen: { kind: "thread", id: ${J(id)} } })`);
    if (await app.until(`!!document.querySelector('.app>.th>.cmp .comp')`, 6_000).catch(() => false)) return id;
  }
  return null;
}

for (const [width, height] of [
  [1440, 900],
  [1024, 768],
]) {
  test(`desktop ${width}x${height}, Dark and Light: Queue and Roles on the sidebar's end with 16px gutters, the composer 16px off the floor`, { skip: !live && "CHROME is not set" }, async (t) => {
    const { openApp } = await import("./browser.mjs");
    const app = await openApp({ width, height, signal: t.signal });
    try {
      const project = app.world.projects[0];
      for (const mode of ["ink", "paper"]) {
        step(`${width} ${mode}`);
        await app.send("Page.navigate", { url: `http://127.0.0.1:${app.port}/${mode === "paper" ? "?mode=paper" : ""}#/` });
        await app.until(`typeof __pill !== 'undefined' && document.documentElement.dataset.mode === ${J(mode)} && !!document.querySelector('.app.r27:not(.phn)')`, 30_000);

        // Where every other pane starts: Runs, a plain `.main`.
        const runs = await at(app, null, { kind: "runs" }, PANE(".app>.main.rt-host"));
        assert.equal(runs.ml, 0);

        const queue = await at(app, project, { kind: "queue" }, PANE(".app>.main.s10h:not(.rlp)"));
        assert.equal(queue.ml, 0, `${mode}: Queue's pane is not set in`);
        assert.equal(Math.round(queue.left), Math.round(runs.left), `${mode}: Queue's rule stands where every pane's does`);
        assert.ok(Math.abs(queue.right - queue.vw) <= 0.5, `${mode}: Queue runs to the window's edge`);
        assert.ok(queue.pl >= 16 && queue.pr >= 16, `${mode}: Queue's gutters ${J(queue)}`);
        assert.equal(queue.pt, 0, `${mode}: Queue's head stays on the bar's line`);
        assert.equal(queue.pb, 24, `${mode}: Queue's foot`);
        assert.ok(queue.kids > 0 && queue.inL >= 16 - 0.5 && queue.inR >= 16 - 0.5, `${mode}: Queue's head and groups inset ${J(queue)}`);

        const roles = await at(app, project, { kind: "roles" }, PANE(".app>.main.rlp.s10h"));
        assert.equal(roles.ml, 0, `${mode}: Roles' pane is not set in`);
        assert.equal(Math.round(roles.left), Math.round(runs.left), `${mode}: Roles' rule stands where every pane's does`);
        assert.ok(roles.pl >= 16 && roles.pr >= 16, `${mode}: Roles' gutters ${J(roles)}`);
        assert.ok(roles.kids > 0 && roles.inR >= 16 - 0.5, `${mode}: Roles' content keeps off the window's edge ${J(roles)}`);

        // New discussion, nothing said yet: one composition in the middle of the pane, its composer on the column a
        // thread's stands on (measured below); the first message takes it to the floor.
        const fresh = await at(app, project, { kind: "new" }, `!!document.querySelector('.app>.th.fresh>.cmp .comp') && ${COMPOSER}`);
        assert.ok(fresh.gap > fresh.h / 5 && fresh.gap < fresh.h / 2, `${mode}: New discussion's composer stands mid-pane ${J(fresh)}`);

        const id = await composerThread(app);
        assert.ok(id, "a seeded thread with a composer");
        await sleep(300);
        const th = await app.until(COMPOSER);
        assert.ok(th.pb >= 16, `${mode}: a thread's composer foot ${J(th)}`);
        assert.ok(th.gap >= 16 - 0.5 && th.gap <= 24, `${mode}: a thread's composer clears the floor by 16 ${J(th)}`);
        assert.ok(th.left >= 16 - 0.5 && th.right >= 16 - 0.5, `${mode}: a thread's composer keeps the gutter from the pane's edges ${J(th)}`);
        assert.ok(Math.abs(fresh.left - th.left) <= 1 && Math.abs(fresh.right - th.right) <= 1, `${mode}: New discussion's composer on a thread's own column ${J([fresh, th])}`);
        assert.ok(Math.abs(th.cmpBottom - th.h) <= 1, `${mode}: a thread's composer band ends on the window's floor ${J(th)}`);
        assert.equal(th.deskOut, 0, `${mode}: the Desk's owner stands inside the window ${J(th)}`);

        // Home's threads, with Home's own composer under them.
        const home = await at(app, null, { kind: "none" }, `!!document.querySelector('.app>.th.home-th>.cmp .comp') && ${COMPOSER}`);
        assert.ok(home.pb >= 16, `${mode}: Home's composer foot ${J(home)}`);
        assert.ok(home.gap >= 16 - 0.5 && home.gap <= 24, `${mode}: Home's composer clears the floor by 16 ${J(home)}`);
        assert.ok(home.left >= 16 - 0.5 && home.right >= 16 - 0.5, `${mode}: Home's composer keeps the gutter from the pane's edges ${J(home)}`);
        assert.ok(Math.abs(home.cmpBottom - home.h) <= 1, `${mode}: Home's composer band ends on the window's floor ${J(home)}`);
      }

      // The sidebar folded: the pane starts where every folded pane does, Queue keeps its gutters.
      step(`${width} folded`);
      await app.run(`__pill.go({ project: null, screen: { kind: "runs" } })`);
      await app.run(`window.dispatchEvent(new KeyboardEvent('keydown', { key: '\\\\', metaKey: true, bubbles: true }))`);
      await app.until(`document.querySelector('.app.r27').classList.contains('sb-off')`);
      const runsOff = await app.until(PANE(".app>.main.rt-host"));
      const queueOff = await at(app, project, { kind: "queue" }, PANE(".app>.main.s10h:not(.rlp)"));
      assert.equal(queueOff.ml, 0);
      assert.equal(Math.round(queueOff.left), Math.round(runsOff.left), "folded, Queue starts where every pane does");
      assert.ok(queueOff.pl >= 16 && queueOff.pr >= 16, J(queueOff));
      await app.run(`window.dispatchEvent(new KeyboardEvent('keydown', { key: '\\\\', metaKey: true, bubbles: true }))`);
      await app.until(`!document.querySelector('.app.r27').classList.contains('sb-off')`);
    } finally {
      await app.close();
    }
  });
}

test("desktop 1280x800 with the lineage beside the pane: the column keeps the gutter from the pane's rule and from the panel", { skip: !live && "CHROME is not set" }, async (t) => {
  const { openApp } = await import("./browser.mjs");
  const app = await openApp({ width: 1280, height: 800, signal: t.signal });
  try {
    const id = await composerThread(app);
    assert.ok(id, "a seeded thread with a composer");
    const project = rows(app.hub, "thread").find((t) => t.id === id)?.project ?? null;
    for (const mode of ["ink", "paper"]) {
      step(`1280 lineage beside, ${mode}`);
      await app.send("Page.navigate", { url: `http://127.0.0.1:${app.port}/${mode === "paper" ? "?mode=paper" : ""}#/` });
      await app.until(`typeof __pill !== 'undefined' && document.documentElement.dataset.mode === ${J(mode)} && !!document.querySelector('.app.r27:not(.phn)')`, 30_000);
      // Opened for this visit by its address: beside, the pane being at least 900 wide.
      await app.run(`__pill.go(${J({ project, screen: { kind: "thread", id, lineage: true } })})`);
      const at1280 = await app.until(`(() => {
        const th = document.querySelector('.app>.th.pane[data-lin="beside"]');
        const lnp = th?.querySelector(':scope>.lnp');
        const f = th?.querySelector(':scope>.cmp .comp');
        const m = th?.querySelector(':scope>.msgs');
        if (!th || !lnp || !f || !m) return null;
        const s = getComputedStyle(th), r = th.getBoundingClientRect(), pr = lnp.getBoundingClientRect(), fr = f.getBoundingClientRect(), mr = m.getBoundingClientRect(), ms = getComputedStyle(m);
        return { pane: Math.round(r.width), pe: parseFloat(s.paddingInlineEnd), lnp: Math.round(pr.width),
          left: fr.left - r.left - parseFloat(s.borderLeftWidth), right: pr.left - fr.right, gap: innerHeight - fr.bottom,
          turns: { start: mr.left - r.left - parseFloat(s.borderLeftWidth), end: pr.left - mr.right, padS: parseFloat(ms.paddingInlineStart), padE: parseFloat(ms.paddingInlineEnd) } };
      })()`, 15_000);
      // Where the floor matters: the centred column would have no room at all at this pane's width.
      assert.ok((at1280.pane - at1280.lnp - 768) / 2 < 16, `the floor is what holds the column here ${J(at1280)}`);
      // The pane keeps the panel's room at its end; the column's gutters stand in what is in it (UX-16, app.css `--th-x`):
      // the turns' scroller runs from the pane's rule to the panel (its bar on the panel's edge), its words a gutter in.
      assert.ok(at1280.pe >= at1280.lnp, `the pane's end keeps the panel's room ${J(at1280)}`);
      assert.ok(Math.abs(at1280.turns.start) <= 0.5 && Math.abs(at1280.turns.end) <= 0.5, `the turns' scroller spans the pane up to the panel ${J(at1280)}`);
      assert.ok(at1280.turns.padS >= 16 && at1280.turns.padE >= 16, `the turns keep the gutter inside it ${J(at1280)}`);
      assert.ok(at1280.left >= 16 - 0.5 && at1280.right >= 16 - 0.5, `the composer keeps off the rule and the panel ${J(at1280)}`);
      assert.ok(at1280.gap >= 16 - 0.5 && at1280.gap <= 24, `the composer clears the floor by 16 ${J(at1280)}`);
    }
  } finally {
    await app.close();
  }
});

test("tablet 834x1194 to a finger: the composer keeps the gutter on every side, Queue its gutters; Roles' More a finger's 44 at 640", { skip: !live && "CHROME is not set" }, async (t) => {
  const { openApp } = await import("./browser.mjs");
  const app = await openApp({ width: 834, height: 1194, signal: t.signal });
  try {
    const project = app.world.projects[0];
    await app.send("Emulation.setDeviceMetricsOverride", { width: 834, height: 1194, deviceScaleFactor: 2, mobile: true });
    await app.send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 5 });
    await app.until(`!!document.querySelector('.app.r27:not(.phn)') && matchMedia('(pointer: coarse)').matches`, 10_000);
    const queue = await at(app, project, { kind: "queue" }, PANE(".app>.main.s10h:not(.rlp)"));
    assert.equal(queue.ml, 0);
    assert.ok(queue.pl >= 16 && queue.pr >= 16 && queue.inL >= 16 - 0.5 && queue.inR >= 16 - 0.5, J(queue));
    const roles = await at(app, project, { kind: "roles" }, PANE(".app>.main.rlp.s10h"));
    assert.ok(roles.pl >= 16 && roles.pr >= 16 && roles.inR >= 16 - 0.5, J(roles));
    const fresh = await at(app, project, { kind: "new" }, `!!document.querySelector('.app>.th.fresh>.cmp .comp') && ${COMPOSER}`);
    assert.ok(fresh.gap > fresh.h / 5 && fresh.gap < fresh.h / 2, `the composer stands mid-pane ${J(fresh)}`);
    assert.ok(fresh.left >= 16 - 0.5 && fresh.right >= 16 - 0.5, `the composer keeps the gutter from the pane's edges ${J(fresh)}`);
    const home = await at(app, null, { kind: "none" }, `!!document.querySelector('.app>.th.home-th>.cmp .comp') && ${COMPOSER}`);
    assert.ok(home.gap >= 16 - 0.5 && home.gap <= 24 && home.left >= 16 - 0.5 && home.right >= 16 - 0.5, `Home's composer ${J(home)}`);

    // At 640 to a finger (the layout lint's split-view width) Roles' "when to use" cuts to two lines and shows More:
    // each is a finger's 44, nothing over its middle. A stacked row's description runs the row's whole width, so one
    // is made long enough to cut there whatever the demo's own say.
    const hive = rows(app.hub, "role").find((r) => r.project_role === "hive" && r.scope?.project === project);
    if (hive) execFileSync(HUB, ["cmd", "role.update", JSON.stringify({ role: hive.id, text: "Coordinates the project: writes the specs, starts and reviews the other roles' threads, audits every change and merges verified work. ".repeat(3).trim() }), "--data", app.hub]);
    await app.send("Emulation.setDeviceMetricsOverride", { width: 640, height: 900, deviceScaleFactor: 2, mobile: true });
    await app.until(`innerWidth === 640 && !!document.querySelector('.app.r27:not(.phn)')`, 10_000);
    await at(app, project, { kind: "roles" }, PANE(".app>.main.rlp.s10h"));
    const more = await app.until(`(() => { const m = [...document.querySelectorAll('.app>.main.rlp .rl-more')].map((b) => { b.scrollIntoView({ block: 'center' }); const r = b.getBoundingClientRect(); const hit = document.elementFromPoint(r.left + r.width / 2, r.top + r.height / 2); return [Math.round(r.width), Math.round(r.height), !!hit && (hit === b || b.contains(hit))]; }).filter(([w, h]) => w > 0 && h > 0); return m.length ? m : null; })()`, 10_000).catch(() => []);
    assert.ok(more.length > 0, "at least one clamped role's More drawn at 640 to a finger");
    assert.ok(more.every(([w, h, hit]) => w >= 44 && h >= 44 && hit), J(more));
  } finally {
    await app.close();
  }
});

/** The queued messages against the composer under them: how far each edge stands from the composer's, the gap between, and their grounds. */
const STRIP = `(() => {
  const q = document.querySelector('.app.r27>.th>.cmp>.qs');
  const f = document.querySelector('.app.r27>.th>.cmp>.comp');
  if (!q || !f) return null;
  const qr = q.getBoundingClientRect(), fr = f.getBoundingClientRect();
  const c = getComputedStyle(q), d = getComputedStyle(f);
  return { L: Math.round((qr.left - fr.left) * 10) / 10, R: Math.round((fr.right - qr.right) * 10) / 10, gap: Math.round((fr.top - qr.bottom) * 10) / 10,
    ground: c.backgroundColor === d.backgroundColor, top: [c.borderTopLeftRadius, d.borderTopLeftRadius], foot: [c.borderBottomLeftRadius, d.borderBottomLeftRadius], edge: [c.borderTopWidth, d.borderTopWidth, c.boxShadow, d.boxShadow] };
})()`;

for (const [width, height, finger] of [[1440, 900, false], [834, 1194, true]]) {
  test(`${width}x${height}${finger ? " to a finger" : ""}: the queued messages are the composer's own top, one shape with it`, { skip: !live && "CHROME is not set" }, async (t) => {
    const { openApp } = await import("./browser.mjs");
    const app = await openApp({ width, height, signal: t.signal });
    try {
      if (finger) {
        await app.send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 5 });
        await app.send("Emulation.setEmulatedMedia", { features: [{ name: "pointer", value: "coarse" }, { name: "hover", value: "none" }] });
        await app.until(`!!document.querySelector('.app.r27:not(.phn)') && matchMedia('(pointer: coarse)').matches`, 10_000);
      }
      // The demo's load test waits behind its model, what was sent to it in its queue.
      let t = null;
      for (let i = 0; i < 120 && !t; i++) {
        t = rows(app.hub, "thread").find((r) => r.title === "Build queue load test" && (r.queued ?? []).length > 0) ?? null;
        if (!t) await sleep(250);
      }
      assert.ok(t, "the load test, with a message in its queue");
      for (const mode of ["ink", "paper"]) {
        await app.run(`(() => { document.documentElement.dataset.mode = ${J(mode)}; document.querySelector('.scr.pd.app')?.setAttribute('data-mode', ${J(mode)}); return true; })()`);
        const strip = await at(app, t.project, { kind: "thread", id: t.id }, STRIP, 20_000);
        assert.ok(Math.abs(strip.L) <= 0.5 && Math.abs(strip.R) <= 0.5 && Math.abs(strip.gap) <= 0.5, `${width} ${mode}: as wide as the composer and on it ${J(strip)}`);
        assert.ok(strip.ground, `${width} ${mode}: on its tone ${J(strip)}`);
        // One round-cornered shape: the queue has its top's corners, the words its foot's.
        assert.deepEqual([strip.top, strip.foot], [["16px", "0px"], ["0px", "16px"]], `${width} ${mode}: ${J(strip)}`);
        assert.deepEqual(strip.edge, ["0px", "0px", "none", "none"], `${width} ${mode}: no outline or shadow ${J(strip)}`);
      }
    } finally {
      await app.close();
    }
  });
}

/** A long thread's history told in full (demo/run.mjs `--long`), so the Terminal opens beside real turns. */
async function longThread(app) {
  const long = app.world.long[0];
  for (let i = 0; ; i++) {
    const t = rows(app.hub, "thread").find((x) => x.id === long);
    if (t && Number(t.last_seq ?? 0) > 150 && !t.turn && t.state !== "running") break;
    if (i > 400) throw new Error("the long history was not told in time");
    await sleep(500);
  }
  return long;
}
/** The composer against the shell and the pane: where its band and its form end, its foot, and the safe area now. */
const FIT = `(() => { const th = document.querySelector('.app.r27>.th'); const c = th.querySelector(':scope>.cmp'); const f = c.querySelector('.comp'); const p = th.getBoundingClientRect(), cr = c.getBoundingClientRect(), fr = f.getBoundingClientRect();
  const probe = document.createElement('div'); probe.style.cssText = 'position:fixed;visibility:hidden;padding-bottom:var(--u-safe-b,0px)'; document.querySelector('.bd').appendChild(probe); const safe = parseFloat(getComputedStyle(probe).paddingBottom); probe.remove();
  return { H: innerHeight, pane: Math.round(p.bottom), cmp: Math.round(cr.bottom), comp: Math.round(fr.bottom), pb: parseFloat(getComputedStyle(c).paddingBottom), safe, kb: 'uKb' in document.documentElement.dataset, term: !!th.querySelector(':scope>.term') }; })()`;
const openTerminal = async (app) => {
  await app.run(`document.querySelector('.app.r27>.th>.thh [aria-label=More]').click()`);
  await app.until(`[...document.querySelectorAll('[data-slot=menu-content]:popover-open .mi')].some((m) => m.textContent.trim() === 'Terminal')`, 8_000);
  await app.run(`[...document.querySelectorAll('[data-slot=menu-content]:popover-open .mi')].find((m) => m.textContent.trim() === 'Terminal').click()`);
  await app.until(`!!document.querySelector('.app.r27>.th>.term .tri input')`, 8_000);
  await sleep(300);
};
const closeTerminal = async (app) => {
  await app.run(`document.querySelector('.term button[aria-label="Close the terminal"]').click()`);
  await app.until(`!document.querySelector('.app.r27>.th>.term')`, 8_000);
  await sleep(200);
};
/** The bottom safe area a device reports (`viewport-fit=cover`: an iPhone's or an iPad's home indicator). */
const safeArea = (app, bottom) => app.send("Emulation.setSafeAreaInsetsOverride", { insets: { top: 0, left: 0, right: 0, bottom, bottomMax: bottom } });

test("short landscape 844x390 to a finger, with no safe area and with an iPhone's 21px: the gutter alone with the Terminal closed, 0 with it open, the composer inside the window", { skip: !live && "CHROME is not set" }, async (t) => {
  const { openApp } = await import("./browser.mjs");
  const app = await openApp({ width: 1440, height: 900, long: 1, entries: 40, signal: t.signal });
  try {
    const long = await longThread(app);
    await app.send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 5 });
    await app.send("Emulation.setDeviceMetricsOverride", { width: 844, height: 390, deviceScaleFactor: 2, mobile: true });
    // A phone on its side: the phone's frame (UX-01), its composer held to the same short-window foot.
    await app.until(`innerHeight === 390 && matchMedia('(pointer: coarse)').matches && !!document.querySelector('.app.r27.phn')`, 10_000);
    await app.run(`__pill.go({ project: __pill.the().row('thread', ${J(long)})?.project ?? null, screen: { kind: "thread", id: ${J(long)} } })`);
    await app.until(`!!document.querySelector('.app.r27>.th>.msgs [data-k]') && !!document.querySelector('.app.r27>.th>.cmp .comp')`, 15_000);
    for (const inset of [0, 21]) {
      step(`844x390, ${inset}px of safe area`);
      await safeArea(app, inset);
      await sleep(400);
      const closed = await app.run(FIT);
      assert.equal(closed.safe, inset, `the safe area the device reports is the shell's ${J(closed)}`);
      assert.ok(!closed.term && closed.pb === 16, `${inset}: the Terminal closed: the gutter alone, no safe area stacked ${J(closed)}`);
      assert.ok(closed.cmp <= closed.H + 0.5 && closed.cmp <= closed.pane + 0.5 && Math.abs(closed.H - closed.comp - 16) <= 0.5, `${inset}: the Terminal closed: the composer inside the window, 16 off its floor ${J(closed)}`);
      await openTerminal(app);
      const open = await app.run(FIT);
      assert.ok(open.term && open.pb === 0, `${inset}: the Terminal open: no foot ${J(open)}`);
      assert.ok(open.cmp <= open.H + 0.5 && open.cmp <= open.pane + 0.5 && open.comp <= open.H + 0.5, `${inset}: the Terminal open: the composer inside the window and the pane ${J(open)}`);
      await closeTerminal(app);
      const again = await app.run(FIT);
      assert.ok(again.pb === 16 && again.cmp <= again.H + 0.5, `${inset}: the Terminal closed again: the gutter back ${J(again)}`);
    }

    // An iPad (834x1194, its 20px home indicator): the gutter and the safe area under the composer; with the keys up
    // (data-u-kb, as shell/viewport.ts says it) the gutter alone, and with the Terminal open then, no foot.
    step("834x1194, 20px of safe area, the keyboard up and down");
    await app.send("Emulation.setDeviceMetricsOverride", { width: 834, height: 1194, deviceScaleFactor: 2, mobile: true });
    await safeArea(app, 20);
    await app.until(`innerHeight === 1194 && !!document.querySelector('.app.r27:not(.phn)>.th>.cmp .comp')`, 10_000);
    await sleep(400);
    // This is a CSS probe. A real viewport event can clear a synthetic
    // marker between commands, so set it and read layout in one browser task.
    const fitWith = (key) => app.run(`(() => {
      const d = document.documentElement.dataset;
      delete d.uKb;
      delete d.uKbBar;
      ${key ? `d.${key} = '';` : ""}
      return ${FIT};
    })()`);
    const tall = await app.run(FIT);
    assert.ok(!tall.kb && tall.safe === 20 && tall.pb === 36, `the keys down: the gutter and the home indicator ${J(tall)}`);
    const keys = await fitWith("uKb");
    assert.ok(keys.kb && keys.pb === 16, `the keys up: the gutter alone, not 36 ${J(keys)}`);
    await openTerminal(app);
    const keysTerm = await fitWith("uKb");
    assert.ok(keysTerm.kb && keysTerm.term && keysTerm.pb === 0, `the keys up, the Terminal open: no foot ${J(keysTerm)}`);
    const tallTerm = await fitWith();
    assert.ok(!tallTerm.kb && tallTerm.term && tallTerm.pb === 36, `the keys down, the Terminal open in a tall window: the gutter and the home indicator ${J(tallTerm)}`);
    // An iPad's Shortcuts Bar alone (data-u-kb-bar, a keyboard's case with something to paste): folded as for the keys.
    const barTerm = await fitWith("uKbBar");
    assert.ok(!barTerm.kb && barTerm.term && barTerm.pb === 0, `the Shortcuts Bar, the Terminal open: no foot ${J(barTerm)}`);
    await closeTerminal(app);
    const bar = await fitWith("uKbBar");
    assert.ok(!bar.kb && bar.pb === 16, `the Shortcuts Bar: the gutter alone, not 36 ${J(bar)}`);
    await fitWith();
    await safeArea(app, 0);
  } finally {
    await app.close();
  }
});

test("phone 390x844: Queue and the composer keep the phone's own frame", { skip: !live && "CHROME is not set" }, async (t) => {
  const { openApp } = await import("./browser.mjs");
  const app = await openApp({ width: 390, height: 844, signal: t.signal });
  try {
    const project = app.world.projects[0];
    await app.until(`!!document.querySelector('.app.r27.phn')`, 30_000);
    const phx = await app.run(`parseFloat(getComputedStyle(document.querySelector('.app.r27.phn')).getPropertyValue('--phx'))`);
    assert.ok(phx > 0, "the phone's inset");
    const queue = await at(app, project, { kind: "queue" }, PANE(".app>.main.s10h"));
    assert.equal(queue.ml, 0);
    assert.equal(queue.pl, phx, `Queue's start is the phone's ${J(queue)}`);
    assert.equal(queue.pr, phx, `Queue's end is the phone's ${J(queue)}`);
    assert.equal(queue.pb, 16, "Queue's foot is the phone's");
    assert.ok(await composerThread(app), "a seeded thread with a composer");
    const th = await app.until(COMPOSER);
    assert.equal(th.pt, 8, J(th));
    assert.equal(th.pl, phx, J(th));
    // 12px and the safe area, none in a headless window.
    assert.equal(th.pb, 12, `the phone's composer foot ${J(th)}`);
  } finally {
    await app.close();
  }
});
