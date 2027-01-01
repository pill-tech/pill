// Edge to edge (itm_01MABTSTYM6CGM490JPSWHG60V, waves/active #42252 + #42916): a file Expanded (`DeliverablePage`) and a
// pinned Deliverable (`PinnedDeliverableScreen`) take none of the shell's own insets around the pane. Held here:
//   1. `.main.dlv-page` resets board9c's `.main` padding (12px over it, 16px before it), app.css's 24px under it and the
//      iPad's home-indicator room (`--u-safe-b`), and the phone's gutters; an Android tablet or foldable keeps its
//      taskbar's room (48dp) under the pane, as the sidebar's foot does;
//   2. folded on an Expanded file, the window-edge strip (`.sb-pull`) is hidden and leaves no room (16px under a mouse,
//      44px under a finger): the file's own toggle (`.dlv-sb-toggle`) brings the column back. Where there is no toggle (a
//      thread, a pinned Deliverable folded by hand, a file that could not be read) the strip stays;
//      The file page says so on the root (`data-u-dlv-edge`: `toggle` while its toggle is drawn, `opening` while it opens),
//      never a `:has()` on the frame; a phone and a pinned Deliverable say nothing, and leaving Expanded takes it off at
//      once, while the shared surface still waits parked (`HANDOFF_MS`) for its next host;
//   3. Cmd/Ctrl+\ (or the splitter's Home) from inside the column lands the focus on that toggle, else on the strip;
//   4. measured in the live app on an iPad on its side (1376x1032) and upright (834x1194) under a finger, a desktop
//      (1440x900, and 640x900 at the toggle's narrowest), a phone upright (390x844) and on its side (844x390) under a
//      finger, in Dark and in Light: the pane meets the window's start, top and foot, the sheet's tabs sit on the foot,
//      the bar's top meets the sidebar's head, and a phone's foot clears the home indicator; a deck and Compare too.
// The page half needs the demo hub (target/release/pill-hub) and a headless Chrome (CHROME), as the other browser suites.
// With EDGE_SHOTS=<folder> it also writes its pictures there (dlv-edge-<device>-<state>-<mode>.png).

import { describe, test } from "node:test";
import assert from "node:assert/strict";
import { existsSync, mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";

const HERE = dirname(fileURLToPath(import.meta.url));
const SRC = resolve(HERE, "../src");
const read = (p) => readFileSync(resolve(SRC, p), "utf8");
const noComments = (t) => t.replace(/\/\*[\s\S]*?\*\//g, "");
const code = (t) => t.replace(/\/\*[\s\S]*?\*\//g, "").replace(/(^|[^:"'`\\])\/\/[^\n]*/g, "$1");
const J = JSON.stringify;

// ------------------------------------------------------------------------------------------------- the rules

describe("the rules", () => {
  const css = noComments(read("deliverables/deliverables.css"));
  const ux = noComments(read("design/sidebar-ux.css"));

  test("the pane takes none of the shell's insets around a file; an Android tablet keeps its taskbar's room", () => {
    assert.ok(
      css.includes(".bd .app.r27>.main.dlv-page{display:grid;grid-template-columns:minmax(0,1fr);grid-template-rows:minmax(0,1fr);gap:0;align-content:stretch;height:100%;min-width:0;min-height:0;padding:0;margin:0;overflow:hidden}"),
      "the wide frame's pane",
    );
    assert.ok(css.includes(".bd .app.r27.phn>.main.dlv-page{flex:1 1 auto;align-self:stretch;min-height:0;padding:0;margin:0;overflow:hidden}"), "the phone's pane");
    assert.ok(css.includes('html[data-u-platform="android"] .bd .app.r27:not(.phn)>.main.dlv-page{padding-bottom:var(--u-safe-b,0px)}'), "Android's taskbar");
    // As specific as the shell's own rules (board9c `.main`, app.css `.app.r27>.main` and the phone's `.bd .app.r27.phn>.main`):
    // never a :where, which any of them would outrank.
    assert.doesNotMatch(css, /:where\([^)]*\)>\.main\.dlv-page/);
  });

  test("folded on an Expanded file the strip goes, and its room, after the finger's rule; only beside the file's toggle", () => {
    // Said on the root by the file page (`data-u-dlv-edge`, deliverables/dlvEdgeRoot.ts): never a `:has()` on the frame.
    const pad = ":root[data-u-dlv-edge] .bd .app.r27.sb-off{padding-inline-start:var(--u-safe-start)}";
    const hide = ":root[data-u-dlv-edge=toggle]:not([data-resizing=sidebar]) .bd .app.r27.sb-off>.sb-pull{display:none}";
    assert.ok(ux.includes(pad), "no strip's room, while it opens and once its toggle is drawn");
    assert.ok(ux.includes(hide), "no strip, only beside the toggle");
    const coarse = ux.indexOf(".bd .app.r27.sb-off{padding-inline-start:calc(44px + var(--u-safe-start))}");
    const fine = ux.indexOf(".bd .app.r27.sb-off{grid-template-columns:minmax(0,1fr);");
    assert.ok(coarse > 0 && fine > 0 && ux.indexOf(pad) > coarse && ux.indexOf(pad) > fine, "after both the mouse's (16px) and the finger's (44px) room");
    assert.ok(ux.indexOf(hide) > coarse && ux.indexOf(hide) > fine);
    // No frame `:has()` left for it (css-has-perf.test.mjs): every one re-tested on any change in the app.
    assert.equal(ux.split(":has(>.main.dlv-page").length - 1, 0, "no `:has(>.main.dlv-page` left in sidebar-ux.css");
    assert.doesNotMatch(ux, /\.sb-off:has\(/);
    // Only the two rules read it: the strip is hidden on `toggle` alone, never while the file has not drawn its toggle.
    assert.equal((ux.match(/data-u-dlv-edge/g) ?? []).length, 2);
    assert.doesNotMatch(ux, /\[data-u-dlv-edge(=opening)?\][^{]*>\.sb-pull\{display:none\}/, "the strip is never hidden over a file that has not drawn its toggle");
  });

  test("Cmd/Ctrl+\\ from the column lands on the file's toggle while it is drawn, else on the strip", () => {
    const sidebar = code(read("shell/SidebarResize.tsx"));
    assert.match(sidebar, /const DLV_TOGGLE = "\.app\.r27 > :is\(\.main, \.th\):not\(\[data-parked\]\) \.dlv-sb-toggle";/);
    assert.match(sidebar, /const toggle = document\.querySelector<HTMLElement>\(DLV_TOGGLE\);\s*if \(toggle && getComputedStyle\(toggle\)\.display !== "none" && toggle\.getClientRects\(\)\.length > 0\) toggle\.focus\(\);\s*else document\.querySelector<HTMLElement>\("\.sb-pull"\)\?\.focus\(\);/);
    assert.match(sidebar, /function fold\(\): void \{[\s\S]*?if \(lose\) focusAfterFold\(\);\s*\}/);
    // A pinned Deliverable never hands its bar the app's sidebar (canvas-focus-parity holds the same).
    assert.doesNotMatch(read("views/PinnedDeliverableScreen.tsx"), /appSidebar=/);
  });
});

// ---------------------------------------------------------------------------------------------- the live app

const HUB = resolve(HERE, "../../../target/release/pill-hub");
const ready = existsSync(HUB) && !!process.env.CHROME;
const SHOTS = process.env.EDGE_SHOTS ? resolve(process.env.EDGE_SHOTS) : "";

/** Insets as each device's shell gives them to the page (a headless Chrome has none of its own). */
const DEVICES = [
  { name: "ipad-land", width: 1376, height: 1032, touch: true, mobile: false, safe: { t: 0, b: 20, l: 0, r: 0 } },
  { name: "ipad-port", width: 834, height: 1194, touch: true, mobile: false, safe: { t: 0, b: 20, l: 0, r: 0 } },
  { name: "desktop", width: 1440, height: 900, touch: false, mobile: false, safe: { t: 0, b: 0, l: 0, r: 0 } },
  // The narrowest frame that is not a phone's: folded, the pane is over 600px and the file's toggle still shows.
  { name: "desktop-narrow", width: 640, height: 900, touch: false, mobile: false, safe: { t: 0, b: 0, l: 0, r: 0 }, only: "dark" },
  { name: "phone-port", width: 390, height: 844, touch: true, mobile: true, safe: { t: 47, b: 34, l: 0, r: 0 } },
  { name: "phone-land", width: 844, height: 390, touch: true, mobile: true, safe: { t: 0, b: 21, l: 47, r: 47 } },
];

const MAIN = "section.dlv:not([data-placement=inline])";
const READY = { xlsx: ".dlv-grid td", docx: ":is(.dlv-office-doc .dlv-para, .dlv-pages-page)", pptx: ".dlv-od-slide img" };

const MEASURE = `(() => {
  const R = (v) => Math.round(v * 10) / 10;
  const r = (e) => { if (!e) return null; const b = e.getBoundingClientRect(); return { l: R(b.left), t: R(b.top), r: R(b.right), b: R(b.bottom), w: R(b.width), h: R(b.height) }; };
  const shown = (e) => !!e && getComputedStyle(e).display !== 'none' && e.getClientRects().length > 0;
  const app = document.querySelector('.app.r27');
  const main = document.querySelector('.app.r27 > .main');
  const dlv = document.querySelector(${J(MAIN)});
  const cs = main && getComputedStyle(main);
  const foot = dlv?.querySelector('.dlv-sheet-foot');
  const bottom = dlv?.querySelector(':scope > .dlv-bottom');
  const toggle = document.querySelector('.dlv-sb-toggle');
  const pull = document.querySelector('.app.r27 > .sb-pull');
  const sh = document.querySelector('.app.r27 > .sh');
  const a = document.activeElement;
  return {
    vw: innerWidth, vh: innerHeight, off: app.classList.contains('sb-off'), phn: app.classList.contains('phn'),
    app: r(app), main: r(main), dlvPage: !!main?.classList.contains('dlv-page'), pin: !!main?.classList.contains('vw-pin'),
    pad: cs ? [cs.paddingTop, cs.paddingRight, cs.paddingBottom, cs.paddingLeft].join(' ') : null,
    dlv: r(dlv), placement: dlv?.dataset.placement ?? null, dlvPad: dlv ? [getComputedStyle(dlv).paddingBottom, getComputedStyle(dlv).paddingLeft, getComputedStyle(dlv).paddingRight].map(parseFloat) : null,
    bar: r(dlv?.querySelector('.dlv-bar')), sh: shown(sh) ? r(sh) : null,
    toggle: shown(toggle) ? r(toggle) : null, pressed: toggle?.getAttribute('aria-pressed') ?? null, pull: shown(pull) ? r(pull) : null,
    foot: shown(foot) ? r(foot) : null,
    bottom: shown(bottom) ? { ...r(bottom), padB: parseFloat(getComputedStyle(bottom).paddingBottom) } : null,
    steer: dlv ? dlv.querySelectorAll('[class*="steer" i]').length : null,
    focus: a === toggle ? 'toggle' : a === pull ? 'pull' : a ? (a.className || a.tagName) : null,
    edge: document.documentElement.getAttribute('data-u-dlv-edge'),
  };
})()`;

test("edge to edge in the live app: iPad, desktop, phone, PWA insets, Android, pinned, keys, Dark and Light", { skip: !ready && "needs target/release/pill-hub and CHROME", timeout: 1_800_000 }, async (t) => {
  const { openApp } = await import("./browser.mjs");
  const { seedShowcase } = await import("../demo/deliverables-showcase.mjs");
  const { createHash } = await import("node:crypto");
  const { cmd, hubRead, registerKept, rows, uploadKept } = await import("./deliverables-seed.mjs");
  const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
  if (SHOTS) mkdirSync(SHOTS, { recursive: true });
  const app = await openApp({ width: 1440, height: 900, signal: t.signal });
  const shots = [];
  try {
    const w = await seedShowcase(app.hub, { log: () => {} });
    await sleep(600);
    // A pinned Deliverable: the workbook on its project's sidebar.
    cmd(app.hub, "sidebar_page.upsert", { deliverable: w.files.xlsx.deliverable, ...(w.project ? { project: w.project } : {}) });
    let slug = null;
    for (let i = 0; i < 40 && !slug; i++) {
      slug = rows(app.hub, "sidebar_page").find((x) => x.deliverable === w.files.xlsx.deliverable)?.slug ?? null;
      if (!slug) await sleep(250);
    }
    assert.ok(slug, "the pin was made");
    const html = (n) => Buffer.from(`<!doctype html><title>Report</title><h1>Report ${n}</h1><p>Doors at ten.</p>`);
    const pageId = registerKept(app.hub, { project: w.project, thread: w.thread, name: "report.html", mime: "text/html", bytes: html(1) });
    cmd(app.hub, "deliverable.commit_revision", { deliverable: pageId, content_ref: { kind: "attachment", attachment: uploadKept(app.hub, "report.html", "text/html", html(2)) }, sha256: createHash("sha256").update(html(2)).digest("hex"), byte_size: html(2).length, summary: "Second", expect_head: hubRead(app.hub, "deliverables.get", { deliverable: pageId }).deliverable.head_revision }, w.thread);

    const go = (screen, project = w.project) => app.run(`(__pill.go({ project: ${J(project)}, screen: ${J(screen)} }), true)`);
    const frames = () => app.run(`new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(() => r(true))))`);
    const measure = async () => {
      await frames();
      return app.run(MEASURE);
    };
    const shot = async (name) => {
      if (!SHOTS) return;
      await app.run(`document.fonts.ready.then(() => true)`);
      await frames();
      const g = await app.send("Page.captureScreenshot", { format: "png" });
      const file = join(SHOTS, `${name}.png`);
      writeFileSync(file, Buffer.from(g.data, "base64"));
      shots.push(file);
    };
    let touch = false;
    const device = async (d) => {
      if (touch !== d.touch) {
        await app.send("Emulation.setTouchEmulationEnabled", d.touch ? { enabled: true, maxTouchPoints: 5 } : { enabled: false });
        touch = d.touch;
      }
      const m = (hover, pointer) => ["hover", "any-hover"].map((name) => ({ name, value: hover })).concat(["pointer", "any-pointer"].map((name) => ({ name, value: pointer })));
      await app.send("Emulation.setEmulatedMedia", { features: d.touch ? m("none", "coarse") : m("hover", "fine") });
      await app.send("Emulation.setDeviceMetricsOverride", { width: d.width, height: d.height, deviceScaleFactor: 0, mobile: d.mobile });
      await app.run(`(() => { const s = document.documentElement.style; ${Object.entries(d.safe).map(([k, v]) => `s.setProperty('--u-safe-${k}', '${v}px');`).join(" ")} return true; })()`);
      await sleep(400);
    };
    const EDGE = `document.documentElement.getAttribute('data-u-dlv-edge')`;
    // sharedSurface.tsx's HANDOFF_MS: how long the surface waits, parked, for the next host once a page lets it go.
    const HANDOFF_MS = Number(read("deliverables/sharedSurface.tsx").match(/export const HANDOFF_MS = (\d+);/)[1]);
    /**
     * Away to the Needs screen, the root's edge read the moment the page has gone (one turn of the app, inside the shared
     * surface's `HANDOFF_MS` park): never left for whatever is shown next. Left from an Expanded file, the surface is
     * still parked as it is read, so the edge went with the page and not with the surface.
     */
    const leave = async (what) => {
      const r = await app.run(`new Promise((done) => { const was = !!document.querySelector('.app.r27 > .main.dlv-page:not(.vw-pin)'); const t0 = performance.now(); __pill.go({ project: null, screen: { kind: "needs" } }); setTimeout(() => done({ was, edge: ${EDGE}, page: !!document.querySelector('.app.r27 > .main.dlv-page'), parked: !!document.querySelector('.dlv-park section.dlv'), ms: Math.round(performance.now() - t0) }), 30); })`);
      console.log(`  ${what}: left ${J(r)}`);
      assert.equal(r.page, false, `${what}: the file page has gone: ${J(r)}`);
      assert.equal(r.edge, null, `${what}: no edge left on the root the moment the page goes: ${J(r)}`);
      if (r.was && r.ms < HANDOFF_MS - 100) assert.ok(r.parked, `${what}: read while the surface still waits parked: ${J(r)}`);
      return r;
    };
    /** A file Expanded afresh (Full screen on a phone): away from any file first, or the shared surface takes it up again. */
    const open = async (key, d) => {
      await leave(`${d?.name ?? ""} before ${key}`);
      await app.until(`!document.querySelector(${J(MAIN)})`, 15_000).catch(() => {});
      await sleep(650);
      // Just asked: still opening (or drawn already), never nothing on a wide frame; a phone says nothing at all.
      const early = await app.run(`new Promise((done) => { __pill.go({ project: ${J(w.project)}, screen: ${J({ kind: "deliverable", id: w.files[key].deliverable })} }); setTimeout(() => done(${EDGE}), 30); })`);
      if (d) assert.ok(d.mobile ? early === null : early === "opening" || early === "toggle", `${d.name}: ${key} as it opens, the root says ${J(early)}`);
      await app.until(`!!document.querySelector(${J(`${MAIN} ${READY[key]}`)})`, 45_000);
      await sleep(900);
    };
    /** A web page with two revisions, Expanded or in Compare. */
    const openPage = async (d, view) => {
      await leave(`${d.name} before a web page`);
      await app.until(`!document.querySelector(${J(MAIN)})`, 15_000).catch(() => {});
      await sleep(650);
      await go({ kind: "deliverable", id: pageId, ...(view ? { view } : {}) });
      await app.until(`document.querySelector(${J(MAIN)})?.dataset.placement === ${J(view ?? "fullpage")} && !!document.querySelector(${J(`${MAIN} .dla-html-live iframe.vfr`)})`, 45_000);
      await sleep(900);
    };
    /** Where a web page ends, its surface too, and how tall the line under it is (0: not drawn, the bar has the zoom). */
    const PAGE_END = `(() => { const s = document.querySelector(${J(MAIN)}), f = s.querySelector(".dla-page-foot").getBoundingClientRect(), p = s.querySelector(".dla-html-live .vpw").getBoundingClientRect(), d = s.getBoundingClientRect(); return { b: Math.round(p.bottom * 10) / 10, h: Math.round(f.height * 10) / 10, dlvB: Math.round(d.bottom * 10) / 10, vh: innerHeight }; })()`;
    /** The room each side's line keeps under itself (Compare's wide bar has the zoom, so the line itself may not be drawn). */
    const PAGE_PAD = `[...new Set([...document.querySelectorAll(${J(`${MAIN} .dla-page-foot`)})].map((e) => getComputedStyle(e).paddingBottom))]`;
    const keys = async (key, code, vk, modifiers) => {
      for (const type of ["rawKeyDown", "keyUp"]) await app.send("Input.dispatchKeyEvent", { type, key, code, windowsVirtualKeyCode: vk, modifiers });
      await sleep(400);
    };
    const toggleKeys = () => keys("\\", "Backslash", 220, 2);
    const close = (a, b, what, tol = 0.6) => assert.ok(Math.abs(a - b) <= tol, `${what}: ${a} vs ${b}`);

    for (const mode of ["dark", "light"]) {
      await app.run(`(localStorage.setItem("pill.theme", ${J(mode)}), localStorage.removeItem("pill.sidebar.collapsed.v1"), true)`);
      await app.send("Page.reload", { ignoreCache: false });
      await sleep(500);
      await app.until("typeof __pill !== 'undefined' && __pill.whole !== false && !!document.querySelector('.app.r27')", 30_000);
      for (const d of DEVICES) {
        if (d.only && d.only !== mode) continue;
        await device(d);
        const at = (what) => `${d.name} ${mode}: ${what}`;
        const tag = (state) => `dlv-edge-${d.name}-${state}-${mode}`;
        const { t: safeT, b: safeB, l: safeL, r: safeR } = d.safe;

        // ── Expanded `.xlsx`, the sidebar folded for focus ───────────────────────────────────────────────────────
        await open("xlsx", d);
        let m = await measure();
        console.log(`  ${at("xlsx")} ${J(m)}`);
        assert.equal(m.steer, 0, at("no Steer bar"));
        if (!d.mobile) {
          assert.ok(!m.phn && m.off && m.dlvPage, at(`the wide frame, folded for focus: ${J(m)}`));
          assert.equal(m.pad, "0px 0px 0px 0px", at("the pane keeps no inset of its own"));
          assert.ok(m.toggle && m.pressed === "false", at(`the file's toggle is drawn: ${J(m.toggle)}`));
          assert.equal(m.edge, "toggle", at("the root says the file's toggle is drawn (data-u-dlv-edge)"));
          assert.equal(m.pull, null, at("no strip on the window's edge"));
          close(m.main.l, safeL, at("the pane starts on the window's edge"));
          close(m.main.t, safeT, at("the pane's top is the frame's"));
          close(m.main.b, m.app.b, at("the pane ends on the frame's foot"));
          close(m.app.b, m.vh, at("and that is the window's"));
          close(m.dlv.b, m.vh, at("the surface reaches the foot"));
          close(m.bar.t, m.main.t, at("the bar sits on the pane's top"));
          assert.ok(m.foot, at("the sheet's tabs are drawn"));
          // The sheet's tabs on the foot, no band under them; or, where the file keeps tools under its canvas, on them.
          if (m.bottom) close(m.foot.b, m.bottom.t, at(`the sheet's tabs sit on the bottom tools: ${J(m.foot)} ${J(m.bottom)}`));
          close(m.bottom ? m.bottom.b : m.foot.b, m.vh, at(`nothing under the foot: ${J(m.foot)} ${J(m.bottom)}`));
        } else {
          assert.ok(m.phn && m.placement === "mobile", at(`a phone's Full screen: ${J(m)}`));
          assert.equal(m.toggle, null, at("a phone keeps its drawer: no toggle"));
          assert.equal(m.edge, null, at("a phone says no edge on the root"));
          close(m.dlv.t, 0, at("the surface starts on the screen's top"));
          close(m.dlv.b, m.vh, at("and ends on its foot"));
          assert.ok(m.bar.t >= safeT - 0.6, at(`the bar clears the status bar: ${J(m.bar)}`));
          assert.ok(m.bar.l >= safeL - 0.6 && m.bar.r <= m.vw - safeR + 0.6, at(`the bar clears the notch's room: ${J(m.bar)}`));
          // Whatever ends the surface stands over the home indicator.
          if (m.bottom) assert.ok(m.bottom.padB >= safeB - 0.6 && m.bottom.b - m.bottom.padB <= m.vh - safeB + 0.6, at(`the bottom tools clear the home indicator: ${J(m.bottom)}`));
          else if (m.foot) assert.ok(m.foot.b <= m.vh - safeB + 0.6, at(`the sheet's tabs clear the home indicator: ${J(m.foot)}`));
          if (m.foot) assert.ok(m.foot.b <= m.vh - safeB + 0.6, at(`the sheet's tabs never under the home indicator: ${J(m.foot)}`));
        }
        await shot(tag("xlsx"));

        // ── A phone's read-only workbook (its proposal): nothing at the foot, the tabs still clear the home bar ──────
        if (d.mobile) {
          await app.run(`(document.querySelector(${J(`${MAIN} .dlv-bar .dlv-rev-btn`)})?.click(), true)`);
          const menu = await app.until(`!!document.querySelector('[role=menu][aria-label="Version history"] .dlv-rev-row')`, 8_000).then(() => true, () => false);
          if (menu) {
            await app.run(`(() => { const r = [...document.querySelectorAll('[role=menu][aria-label="Version history"] .dlv-rev-row')].find((x) => /Proposed/.test(x.querySelector(".dlv-rev-tag")?.textContent ?? "")); r?.click(); return !!r; })()`);
            await app.until(`!!document.querySelector(${J(`${MAIN} [data-readonly-chrome="true"]`)}) && !!document.querySelector(${J(`${MAIN} .dlv-grid td`)})`, 30_000);
            await app.run(`(document.activeElement?.blur?.(), true)`);
            await sleep(700);
            m = await measure();
            console.log(`  ${at("xlsx read only")} ${J(m)}`);
            if (m.foot) assert.ok(m.foot.b <= m.vh - safeB + 0.6, at(`read only, the sheet's tabs clear the home indicator: ${J(m.foot)} ${J(m.dlvPad)}`));
            if (m.bottom) assert.ok(m.bottom.b - m.bottom.padB <= m.vh - safeB + 0.6, at(`read only, the bottom tools too: ${J(m.bottom)}`));
            await shot(tag("xlsx-readonly"));
          } else console.log(`  ${at("no Version history on the phone's bar: read only not reached")}`);
          continue;
        }

        // ── The sidebar out from the file's toggle: the bar's top meets the sidebar's head ───────────────────────────
        await app.run(`(document.querySelector('.dlv-sb-toggle').click(), true)`);
        await app.until(`!document.querySelector('.app.r27').classList.contains('sb-off')`, 5_000);
        await sleep(400);
        m = await measure();
        console.log(`  ${at("xlsx sidebar open")} ${J(m)}`);
        assert.ok(m.sh, at("the sidebar's head is drawn"));
        assert.equal(m.edge, "toggle", at("the column out, the toggle still drawn: the root still says it (read only folded)"));
        close(m.bar.t, m.sh.t, at("the bar's top is the sidebar head's"));
        assert.ok(m.main.l >= m.sh.r - 0.6, at(`the pane starts past the column: ${J(m.main)} ${J(m.sh)}`));
        assert.equal(m.pad, "0px 0px 0px 0px", at("still no inset"));
        close(m.main.b, m.vh, at("still on the foot"));
        await shot(tag("xlsx-sidebar-open"));

        // ── The same toggle puts it away again: pressed off, the focus kept on it, edge to edge, no strip ─────────────
        if (m.toggle) {
          await app.run(`(document.querySelector('.dlv-sb-toggle').focus(), document.querySelector('.dlv-sb-toggle').click(), true)`);
          await app.until(`document.querySelector('.app.r27').classList.contains('sb-off')`, 5_000);
          await sleep(300);
          m = await measure();
          assert.equal(m.pressed, "false", at("the toggle is no longer pressed"));
          assert.equal(m.focus, "toggle", at(`the focus stays on the toggle: ${J(m.focus)}`));
          assert.equal(m.pull, null, at("put away: no strip"));
          close(m.main.l, safeL, at("put away: edge to edge"));
          // Out again for the keys' fold below.
          await app.run(`(document.querySelector('.dlv-sb-toggle').click(), true)`);
          await app.until(`!document.querySelector('.app.r27').classList.contains('sb-off')`, 5_000);
          await sleep(300);
        } else {
          // Under 600px of surface (an iPad upright with the column out) the toggle hides: the keys bring it back.
          console.log(`  ${at(`the toggle hides beside the column (surface ${m.dlv.w}px): closed by the keys below`)}`);
        }

        // ── Cmd/Ctrl+\ from inside the column: folded, the focus on the file's toggle ──────────────────────────────
        await app.run(`(document.querySelector('.app.r27 > .sb-split')?.focus(), true)`);
        await toggleKeys();
        await app.until(`document.querySelector('.app.r27').classList.contains('sb-off')`, 5_000);
        await sleep(300);
        m = await measure();
        assert.equal(m.focus, "toggle", at(`the focus lands on the file's toggle: ${J(m.focus)}`));
        assert.equal(m.pull, null, at("no strip"));
        close(m.main.l, safeL, at("edge to edge again"));
        await app.run(`(document.activeElement?.blur?.(), true)`);
        if (d.name === "desktop-narrow") continue;

        // ── A deck Expanded, and the workbook's Compare: edge to edge as the sheet is ─────────────────────────────
        if (d.name === "ipad-land" || d.name === "desktop") {
          const edge = (what) => {
            assert.equal(m.steer, 0, at(`${what}: no Steer bar`));
            assert.ok(m.off && m.dlvPage, at(`${what}: folded for focus: ${J(m)}`));
            assert.equal(m.pad, "0px 0px 0px 0px", at(`${what}: no inset`));
            assert.ok(m.toggle, at(`${what}: the file's toggle is drawn`));
            assert.equal(m.edge, "toggle", at(`${what}: the root says so`));
            assert.equal(m.pull, null, at(`${what}: no strip`));
            close(m.main.l, safeL, at(`${what}: the pane starts on the window's edge`));
            close(m.main.t, safeT, at(`${what}: the pane's top is the frame's`));
            close(m.dlv.b, m.vh, at(`${what}: the surface reaches the foot`));
          };
          await open("pptx", d);
          m = await measure();
          console.log(`  ${at("pptx")} ${J(m)}`);
          edge("pptx");
          await shot(tag("pptx"));

          await leave(at("pptx, before compare"));
          await app.until(`!document.querySelector(${J(MAIN)})`, 15_000).catch(() => {});
          await sleep(650);
          await go({ kind: "deliverable", id: w.files.xlsx.deliverable, view: "compare" });
          await app.until(`!!document.querySelector('section.dlv[data-placement=compare] .dlv-grid td')`, 45_000);
          await sleep(900);
          m = await measure();
          console.log(`  ${at("compare")} ${J(m)}`);
          assert.equal(m.placement, "compare", at("Compare is drawn"));
          edge("compare");
          await shot(tag("compare"));
        }

        // ── A document Expanded: its foot on the window's foot too ──────────────────────────────────────────────
        if (d.name === "ipad-land") {
          await open("docx", d);
          m = await measure();
          console.log(`  ${at("docx")} ${J(m)}`);
          assert.ok(m.off && !m.pull && m.toggle, at("folded, the toggle, no strip"));
          close(m.main.l, safeL, at("the document's pane starts on the window's edge"));
          close(m.dlv.b, m.vh, at("the document reaches the foot"));
          await shot(tag("docx"));

          // An iPad: the page runs to the glass, no line under it (its zoom is in the bar). In Compare the line, where a
          // narrow side draws it, keeps clear of the home bar itself.
          await openPage(d);
          const own = await app.run(PAGE_END);
          console.log(`  ${at("a web page")} ${J(own)}`);
          assert.equal(own.h, 0, at("a web page has no line under it"));
          close(own.b, own.vh, at("the page itself is on the foot"));
          await openPage(d, "compare");
          assert.deepEqual(await app.run(PAGE_PAD), [`${safeB}px`], at("and in Compare"));

          // An Android tablet or foldable: its taskbar's 48dp stays under the pane.
          const was = await app.run(`document.documentElement.dataset.uPlatform ?? null`);
          await app.run(`(document.documentElement.dataset.uPlatform = "android", document.documentElement.style.setProperty('--u-safe-b', '48px'), true)`);
          await open("xlsx", d);
          m = await measure();
          console.log(`  ${at("android tablet")} ${J(m)}`);
          assert.equal(m.pad, "0px 0px 48px 0px", at("the taskbar's room under the pane"));
          close(m.dlv.b, m.vh - 48, at("the file ends over the taskbar"));
          close(m.main.l, safeL, at("and still starts on the window's edge"));
          // A web page: the room is kept once, by the pane, Expanded and in Compare.
          await openPage(d);
          const line = await app.run(PAGE_END);
          console.log(`  ${at("android tablet, a web page")} ${J(line)}`);
          close(line.dlvB, line.vh - 48, at("the page's surface ends over the taskbar"));
          assert.equal(line.h, 0, at("no line under it there either"));
          close(line.b, line.dlvB, at("the page is the last of it: no empty band"));
          await shot(tag("android-page"));
          await openPage(d, "compare");
          assert.deepEqual(await app.run(PAGE_PAD), ["0px"], at("nor any in Compare"));
          await app.run(`(${was === null ? "delete document.documentElement.dataset.uPlatform" : `document.documentElement.dataset.uPlatform = ${J(was)}`}, document.documentElement.style.setProperty('--u-safe-b', '${safeB}px'), true)`);
        }

        // ── A pinned Deliverable: open (the sidebar as kept), then folded by hand: the strip stays ─────────────────
        if (d.name === "ipad-land" || d.name === "desktop") {
          await leave(at("before pinned"));
          await sleep(650);
          await go({ kind: "view", slug });
          await app.until(`!!document.querySelector('.vw-pin section.dlv .dlv-grid td')`, 45_000);
          await sleep(900);
          m = await measure();
          console.log(`  ${at("pinned")} ${J(m)}`);
          assert.ok(m.pin && !m.off, at(`a pinned Deliverable, the sidebar open: ${J(m)}`));
          assert.equal(m.edge, null, at("pinned: no edge on the root"));
          assert.equal(m.pad, "0px 0px 0px 0px", at("pinned: no inset"));
          close(m.main.t, safeT, at("pinned: the pane's top is the frame's"));
          close(m.main.b, m.vh, at("pinned: on the foot"));
          if (m.sh) close(m.bar.t, m.sh.t, at("pinned: the bar's top is the sidebar head's"));
          await shot(tag("pinned"));
          await app.run(`(document.activeElement?.blur?.(), true)`);
          await toggleKeys();
          await app.until(`document.querySelector('.app.r27').classList.contains('sb-off')`, 5_000);
          await sleep(400);
          m = await measure();
          console.log(`  ${at("pinned folded")} ${J(m)}`);
          assert.equal(m.toggle, null, at("pinned: no toggle of its own"));
          assert.equal(m.edge, null, at("pinned folded: no edge on the root, so the strip and its room stay"));
          assert.ok(m.pull, at("pinned and folded by hand: the strip stays, the column never out of reach"));
          assert.equal(m.pad, "0px 0px 0px 0px", at("pinned folded: no inset"));
          close(m.main.l, (d.touch ? 44 : 16) + safeL, at("pinned folded: the pane starts past the strip"));
          await shot(tag("pinned-folded"));
          // Put back as the member kept it.
          await toggleKeys();
          await app.until(`!document.querySelector('.app.r27').classList.contains('sb-off')`, 5_000);
        }
      }
    }
  } finally {
    if (SHOTS) writeFileSync(join(SHOTS, "shots.json"), J(shots.map((f) => f.split("/").pop()), null, 1));
    await app.close();
  }
});
