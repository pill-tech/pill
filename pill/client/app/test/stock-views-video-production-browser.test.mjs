// The Video Production Views in a split pane narrower than a desk's (`itm_01MAEWPA9H4KW9VAZTD632N1RK`), measured in
// Chrome in the real app on a real hub, its split 920 px wide (about the least that stands side by side beside the
// app's own sidebar; 880 inside the gutters it had before Kit 3; Delivery's matrix keeps the whole pane there), 1010
// (just past where that stacks; a split is found to 1 px) and a desk's 1100, and on an iPad's 1194×834 (coarse, where
// it stacks): a shot's words keep their room beside its takes, Delivery's search keeps its own beside Close and over
// its setup buttons (the sample's one and a set up matrix's three), each delivery's state ends inside its own cell
// (six languages go sideways, the matrix alone) or, where its list is 640 px or less and so no matrix, in its own
// row, and a two-line caption is shown whole where an engine has no `field-sizing`.
//
//   CHROME=… [SHOTS=<folder>] node --test test/stock-views-video-production-browser.test.mjs
//
// With SHOTS, each View at each width is also kept as a picture, Dark and Light. Skipped where there is no built hub or
// no browser, as the other suites measured in a page are.

import { test } from "node:test";
import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { existsSync, mkdirSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { packages } from "./stock-views-shots.mjs";
import { evalInSession } from "./browser.mjs";

const J = JSON.stringify;
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const HUB = resolve(dirname(fileURLToPath(import.meta.url)), "../../../target/release/pill-hub");
const skip = !(existsSync(HUB) && process.env.CHROME) && "needs target/release/pill-hub and CHROME";
const SHOTS = process.env.SHOTS ? resolve(process.env.SHOTS) : null;
/** The id of what a command made. */
const cmdId = (made) => J(made).match(/"(thr_[0-9A-HJKMNP-TV-Z]{26})"/)[1];
/** The View's split this wide (the app's window found for it), or a device's window as it is. */
const SIZES = [
  { name: "pane920", split: 920, height: 900, touch: false, matrix: true },
  { name: "pane1010", split: 1010, height: 900, touch: false },
  { name: "pane1100", split: 1100, height: 900, touch: false, matrix: true },
  { name: "ipad-landscape", width: 1194, height: 834, touch: true, matrix: true },
];
/** The least split each stands in side by side; under it, one pane. */
const STACK = { "selects-board": 860, "caption-timing": 860, "delivery-matrix": 1000 };
/** The narrowest of them where Delivery is a matrix beside its inspector. */
const MATRIX = SIZES.find((s) => s.matrix && s.split >= STACK["delivery-matrix"]);

test("in Chrome: from 920 to 1100 px the shots keep their words, Delivery its search, and a caption both its lines", { skip, timeout: 900_000 }, async (t) => {
  const { openApp } = await import("./browser.mjs");
  const { cmd, HUB: hubProgram, hubRead, rows } = await import("./deliverables-seed.mjs");
  if (SHOTS) mkdirSync(SHOTS, { recursive: true });
  const app = await openApp({ width: 1440, height: 900, signal: t.signal });
  await app.listen();
  try {
    const project = rows(app.hub, "project")[0].id;
    const views = packages().filter((p) => p.niche === "video_production");
    const slugOf = (p) => p.manifest.template_id.replace(/[._]/g, "-");
    for (const p of views) cmd(app.hub, "sidebar_page.upsert", { project, slug: slugOf(p), title: p.manifest.title, icon: p.manifest.icon, layout: p.manifest.layout, html: p.html, contracts: p.manifest.contracts });
    const inFrame = async (expression) => {
      const { targetInfos } = await app.cdp("Target.getTargets", {});
      const t = targetInfos.find((x) => x.type === "iframe" && /\/sandbox\/frame\.html/.test(x.url));
      assert.ok(t, "the View's frame");
      const { sessionId } = await app.cdp("Target.attachToTarget", { targetId: t.targetId, flatten: true });
      try {
        return await evalInSession(app.cdp, sessionId, expression);
      } finally {
        await app.cdp("Target.detachFromTarget", { sessionId }).catch(() => {});
      }
    };
    const window_ = (width, height) => app.send("Emulation.setDeviceMetricsOverride", { width, height, deviceScaleFactor: 0, mobile: false });
    const go = async (slug) => {
      await app.run(`(__pill.go({ project: ${J(project)}, screen: { kind: "none" } }), true)`);
      await sleep(250);
      await app.run(`(__pill.go({ project: ${J(project)}, screen: ${J({ kind: "view", slug: `video-production-${slug}` })} }), true)`);
      await app.until(`!!document.querySelector('.vw-stage[data-state="ready"] iframe')`, 30_000);
      await sleep(1_000);
    };
    const open = async (slug, size) => {
      await go(slug);
      // The app's own sidebar follows the window's width, so the window is moved until the split is as wide as asked, and
      // the View opened again there: it reads its width as it starts.
      for (let i = 0; size.split && i < 10; i++) {
        const off = size.split - (await inFrame(`Math.round(document.querySelector(".u-split").getBoundingClientRect().width)`));
        if (Math.abs(off) <= 1) break;
        await window_((await app.run("innerWidth")) + off, size.height);
        await sleep(400);
        await go(slug);
      }
      const at = await inFrame(`({ frame: innerWidth, split: Math.round(document.querySelector(".u-split").getBoundingClientRect().width), stacked: !!document.querySelector(".u-split[data-stack]"), list: document.querySelector(".u-split-list").clientWidth, over: document.documentElement.scrollWidth - innerWidth })`);
      if (size.split) assert.ok(Math.abs(at.split - size.split) <= 1 && at.stacked === (size.split < STACK[slug]), `${slug} ${size.name}: ${J(at)}`);
      assert.ok(at.over <= 0, `${slug} ${size.name}: nothing sideways`);
      return at;
    };
    const shot = async (slug, size, mode, what = "") => { if (SHOTS) await app.shot(join(SHOTS, `${slug}-${size.name}${what}-${mode}.png`)); };
    /** Words typed in the View's search as a person's are, once its button opened it in the tabs' place. */
    const find = (q) => inFrame(`(async () => { const open = document.getElementById("dm-search"); if (open.getAttribute("aria-expanded") !== "true") open.click(); const i = document.querySelector("#dm-find > .u-input"); i.value = ${J(q)}; i.dispatchEvent(new Event("input", { bubbles: true })); await new Promise((r) => setTimeout(r, 600)); return true; })()`);
    // The search and what shares its bar: each one's box, none over another.
    const BAR = `(() => { const box = (e) => { const r = e.getBoundingClientRect(); return { l: r.left, r: r.right, t: r.top, b: r.bottom, w: r.width }; };
      const q = box(document.querySelector("#dm-find")), list = document.querySelector(".u-split-list").getBoundingClientRect();
      const rest = [...document.querySelectorAll("#dm-search, .dm-setup > .u-btn")].filter((e) => e.getBoundingClientRect().width > 0).map(box);
      const all = [q, ...rest];
      return { search: q.w, buttons: rest.length, over: all.some((a, i) => all.some((b, j) => j > i && a.l < b.r - 0.5 && b.l < a.r - 0.5 && a.t < b.b - 0.5 && b.t < a.b - 0.5)), out: all.some((a) => a.l < list.left - 0.5 || a.r > list.right + 0.5) }; })()`;

    // Each cell's words against the cell's own box, and the matrix: how far it goes sideways, never down inside the list;
    // `end`, once it is scrolled there, whether its last column is all in sight.
    const CELLS = `(() => { const g = document.querySelector("#dm-grid"), cells = [...g.querySelectorAll(".dm-cell")];
      const cut = cells.flatMap((c) => { const b = c.getBoundingClientRect(); return [...c.querySelectorAll("b, .dm-cs")].filter((e) => { const r = document.createRange(); r.selectNodeContents(e); const w = r.getBoundingClientRect(); return w.width > 0 && (w.right > b.right - 4 || w.left < b.left); }).map((e) => c.dataset.id + " " + e.textContent); });
      const broken = cells.filter((c) => { const e = c.querySelector(".dm-cs[data-none]"); return e && e.getBoundingClientRect().height > 20; }).map((c) => c.dataset.id);
      const side = g.scrollWidth - g.clientWidth, down = g.scrollHeight - g.clientHeight; g.scrollLeft = side;
      const box = g.getBoundingClientRect(), end = cells.every((c) => c.getBoundingClientRect().right <= box.right + 0.5), kept = side < 1 || [...g.querySelectorAll("tbody th")].every((d) => Math.abs(d.getBoundingClientRect().left - box.left) <= 0.5); g.scrollLeft = 0;
      const first = g.querySelector("tbody th").getBoundingClientRect().width;
      return { cells: cells.length, cut, broken, kept, side, down, end, first, langs: [...g.querySelectorAll("thead th[data-lang]")].map((h) => Math.round(h.getBoundingClientRect().width)) }; })()`;
    const heldCells = (c, who, sideways) => {
      assert.ok(c.cells > 0, `${who}: its deliveries`);
      assert.deepEqual(c.cut, [], `${who}: words past their cell`);
      assert.deepEqual(c.broken, [], `${who}: No file or No check on two lines`);
      assert.ok(c.kept, `${who}: a destination stays as its languages go sideways`);
      assert.ok(c.down <= 1 && c.end && (sideways ? c.side > 0 : c.side <= 1), `${who}: ${J(c)}`);
    };
    // Where it is a list, each delivery's words against its own row, and the list: nothing in it goes sideways.
    const ROWS = `(() => { const l = document.querySelector("#dm-rows"), rows = [...l.querySelectorAll(".u-wrow")];
      const cut = rows.flatMap((w) => { const b = w.getBoundingClientRect(); return [...w.querySelectorAll(".u-wrow-t, .u-wrow-m")].filter((e) => { const r = document.createRange(); r.selectNodeContents(e); const x = r.getBoundingClientRect(); return e.scrollWidth > e.clientWidth || x.width <= 0 || x.right > b.right - 4 || x.left < b.left; }).map((e) => w.dataset.key + " " + e.textContent); });
      return { rows: rows.length, cut, side: l.scrollWidth - l.clientWidth }; })()`;
    /** Its deliveries held where they stand at this size: each in its cell, or in its row. */
    const heldAt = async (size, who) => {
      const mode = await inFrame(`document.querySelector("#dm-list").dataset.mode`);
      assert.equal(mode, size.matrix ? "matrix" : "list", `${who}: a matrix only where its list is over 640 px`);
      const c = await inFrame(size.matrix ? CELLS : ROWS);
      console.log(`MEASURE delivery-matrix-${mode} ${who} ${J(c)}`);
      if (size.matrix) return heldCells(c, who, false);
      assert.ok(c.rows > 0, `${who}: its deliveries`);
      assert.deepEqual(c.cut, [], `${who}: words past their row`);
      assert.ok(c.side <= 0, `${who}: ${J(c)}`);
    };
    /** The app at a size, in a mode, started afresh. */
    const dress = async (mode, size) => {
      await app.send("Emulation.setTouchEmulationEnabled", size.touch ? { enabled: true, maxTouchPoints: 5 } : { enabled: false });
      await window_(size.width ?? 1200, size.height);
      await app.run(`(localStorage.setItem("pill.theme", ${J(mode)}), true)`);
      await app.send("Page.reload", { ignoreCache: false });
      await sleep(500);
      await app.until("typeof __pill !== 'undefined' && !!document.querySelector('.col')", 30_000);
    };
    const MODES = SHOTS ? ["dark", "light"] : ["dark"];

    for (const mode of MODES) {
      for (const size of SIZES) {
        await dress(mode, size);

        const sb = await open("selects-board", size);
        const beat = await inFrame(`(() => { const w = [...document.querySelectorAll(".sb-rm")].map((e) => e.getBoundingClientRect().width);
          const hit = [...document.querySelectorAll(".sb-row")].filter((r) => { const a = r.querySelector(".sb-rm").getBoundingClientRect(), b = r.querySelector(".sb-strip").getBoundingClientRect(); return a.left < b.right && b.left < a.right && a.top < b.bottom && b.top < a.bottom; }).length;
          return { rows: w.length, least: Math.min(...w), hit }; })()`);
        console.log(`MEASURE selects-board ${size.name} ${mode} ${J({ ...sb, ...beat })}`);
        assert.ok(beat.rows > 0, `${size.name}: its shots`);
        assert.ok(beat.least >= 180, `${size.name}: a shot's words have ${beat.least}px`);
        assert.equal(beat.hit, 0, `${size.name}: takes over the words`);
        await shot("selects-board", size, mode);

        const dm = await open("delivery-matrix", size);
        await heldAt(size, `${size.name} ${mode}`);
        await shot("delivery-matrix", size, mode);
        await find("a");
        const bar = await inFrame(BAR);
        console.log(`MEASURE delivery-matrix ${size.name} ${mode} ${J({ ...dm, ...bar })}`);
        assert.ok(bar.buttons >= 2, `${size.name}: Close and the setup button both show`);
        assert.ok(bar.search >= 180 && !bar.over && !bar.out, `${size.name}: ${J(bar)}`);
        await shot("delivery-matrix", size, mode, "-search");

        await open("caption-timing", size);
        await inFrame(`(() => { document.querySelector(".ct-row[data-id]").click(); return true; })()`);
        await shot("caption-timing", size, mode);
      }
    }

    // `field-sizing` taken away: a caption is as tall as its lines as they are typed, and when its cue is opened again.
    await open("caption-timing", SIZES[0]);
    const cue = await inFrame(`(async () => {
      const row = (i) => document.querySelectorAll(".ct-row[data-id]")[i];
      const pick = async (i) => { row(i).click(); await new Promise((r) => setTimeout(r, 200)); };
      const field = () => { const t = document.querySelector(".ct-line textarea"); t.style.setProperty("field-sizing", "fixed"); return t; };
      const seen = (t) => ({ lines: t.value.split("\\n").length, rows: t.rows, clip: t.scrollHeight - t.clientHeight, height: t.clientHeight });
      const type = async (t, more) => { t.focus(); t.value += more; t.dispatchEvent(new Event("input", { bubbles: true })); await new Promise((r) => setTimeout(r, 200)); };
      await pick(0);
      const t = field(), one = seen(t);
      await type(t, "\\nTwo"); const two = seen(t);
      await type(t, "\\nThree"); const three = seen(t);
      t.dispatchEvent(new Event("change", { bubbles: true })); t.blur();
      await pick(1); await pick(0);
      const next = field();
      return { one, two, three, again: { ...seen(next), rebuilt: next !== t } };
    })()`);
    console.log(`MEASURE caption-timing ${J(cue)}`);
    for (const [k, lines] of [["one", 1], ["two", 2], ["three", 3], ["again", 3]]) assert.ok(cue[k].lines === lines && cue[k].rows === lines && cue[k].clip <= 1, `${k}: ${J(cue[k])}`);
    assert.ok(cue.again.rebuilt && cue.three.height > cue.two.height, J(cue));

    // Set up for the project as a person does, through its own buttons and forms, Delivery has three buttons there: the
    // widest its bar gets. Its pictures are taken once what each save said has gone.
    await dress(MODES[0], SIZES[0]);
    await open("delivery-matrix", SIZES[0]);
    const press = (name, words = []) => inFrame(`(async () => {
      const setup = document.querySelector(".dm-setup"), by = (t) => [...setup.querySelectorAll(".u-btn")].find((x) => x.textContent.trim() === t);
      by(${J(name)}).click();
      const words = ${J(words)};
      if (words.length) { [...setup.querySelectorAll("input")].slice(0, words.length).forEach((f, i) => { f.value = words[i]; }); (by("Add") || by("Set")).click(); }
      for (let i = 0; i < 100 && (setup.querySelector(".dm-form") || !by("Language")); i++) await new Promise((r) => setTimeout(r, 100));
      return !setup.querySelector(".dm-form") && !!by("Language");
    })()`);
    assert.ok(await press("Set up for this project"), "set up");
    assert.ok(await press("Set master", ["m1"]), "a master");
    for (const l of ["EN", "FR", "DE", "AR"]) assert.ok(await press("Language", [l]), l);
    for (const d of ["Instagram Reels", "Broadcast", "Festival screener"]) assert.ok(await press("Destination", [d]), d);
    // The picked delivery's actions, each whole on one line inside the inspector; Export is in More where it has no room.
    const ACTS = `(() => { const a = document.querySelector("#dm-acts"), box = a.getBoundingClientRect(), all = [...a.querySelectorAll(".u-btn")].map((b) => [b.textContent.trim(), b.getBoundingClientRect()]).filter(([, r]) => r.width > 0);
      return { room: Math.round(box.width), used: Math.round(Math.max(...all.map(([, r]) => r.right)) - box.left), lines: new Set(all.map(([, r]) => Math.round(r.top))).size, shown: all.map(([w]) => w), next: a.querySelector(".dm-do")?.textContent.trim() }; })()`;
    const quiet = () => app.until(`!document.querySelector(".u-toasts .u-toast-item")`, 30_000);
    for (const mode of MODES) {
      for (const s of SIZES) {
        await dress(mode, s);
        await open("delivery-matrix", s);
        await find("a");
        await quiet();
        const bar = await inFrame(BAR);
        console.log(`MEASURE delivery-matrix-live ${s.name} ${mode} ${J(bar)}`);
        assert.equal(bar.buttons, 4, `${s.name}: Close, Destination, Language and the master`);
        assert.ok(bar.search >= 180 && !bar.over && !bar.out, `${s.name}: ${J(bar)}`);
        await heldAt(s, `${s.name} ${mode}, set up`);
        if (s.split) {
          // On one pane its actions are behind the delivery: opened as a person does, and Back again.
          const one = s.split < STACK["delivery-matrix"];
          if (one) await inFrame(`(async () => { (document.querySelector('.dm-cell[aria-current="true"]') ?? document.querySelector(".dm-cell")).click(); await new Promise((r) => setTimeout(r, 300)); return document.querySelector(".u-split").dataset.show; })()`);
          const acts = await inFrame(ACTS);
          if (one) await inFrame(`(async () => { document.getElementById("dm-back").click(); await new Promise((r) => setTimeout(r, 300)); return true; })()`);
          console.log(`MEASURE delivery-matrix-acts ${s.name} ${mode} ${J(acts)}`);
          assert.ok(acts.lines === 1 && acts.used <= acts.room && acts.shown.length >= 3, `${s.name}: ${J(acts)}`);
          assert.match(acts.next, /^Link output/, `${s.name}: a missing file is what is linked next`);
        }
        await shot("delivery-matrix", s, mode, "-live");
      }
    }
    // Every delivery unchecked, the widest a row of four gets: still nothing sideways, and a thin bar where there is one.
    // Each has its file (a row the project's agent keeps, the slot bound to them) and no check yet, as the View's own
    // store names them.
    const page = rows(app.hub, "sidebar_page").find((v) => v.project === project && v.slug === "video-production-delivery-matrix").id;
    const KEY = "delivery_matrix_v1:live";
    const kept = hubRead(app.hub, "sidebar_page.store_get", { page, key: KEY }).value;
    const { destinations, languages, master } = kept.matrix;
    const cells = destinations.flatMap((d) => languages.map((lang) => ({ dest: d.id, lang, output: `out-${d.id}-${lang.toLowerCase()}`, check: null, checked_on: null, measured: null, receipt: null })));
    const agent = cmdId(cmd(app.hub, "thread.create", { project, title: "Delivers the teaser" }));
    for (const c of cells) {
      const row = { contract: "media.assets@1", id: c.output, data: { title: `night-ferry_${c.dest}_${c.lang.toLowerCase()}_${master.current}.mp4`, mime: "video/mp4" } };
      execFileSync(hubProgram, ["read", "sidebar_page.contract_store_upsert", J(row), "--as-thread-id", agent, "--data", app.hub], { stdio: ["ignore", "pipe", "pipe"], timeout: 20_000 });
    }
    const outputs = hubRead(app.hub, "view_contract.bindings_list", { page }).slots.find((s) => s.slot === "outputs");
    const inPill = outputs.choices.find((c) => c.label === "Kept in Pill");
    if (inPill) hubRead(app.hub, "view_contract.bind", { page, slot: "outputs", choice: inPill.choice, mode: "read_only" });
    cmd(app.hub, "sidebar_page.store_set", { page, key: KEY, value: { ...kept, matrix: { ...kept.matrix, cells } } });
    await dress(MODES[0], MATRIX);
    await open("delivery-matrix", MATRIX);
    const unchecked = await inFrame(`(() => { const g = document.querySelector("#dm-grid"), said = (q) => [...new Set([...g.querySelectorAll(q)].map((e) => e.textContent))];
      const kpi = [...document.querySelectorAll('#dm-tabs [role="tab"]')].find((k) => k.textContent.startsWith("Unchecked")), mx = getComputedStyle(g.querySelector(".dm-mx"));
      return { cells: g.querySelectorAll(".dm-cell").length, states: said(".dm-cell b"), under: said(".dm-cs"), kpi: kpi.querySelector(".u-group-n").textContent, side: g.scrollWidth - g.clientWidth, room: g.clientWidth, bar: getComputedStyle(g).scrollbarWidth, gaps: mx.borderSpacing.split(" "), split: [...g.querySelectorAll(".dm-dn")].filter((e) => e.scrollWidth > e.clientWidth).length }; })()`);
    console.log(`MEASURE delivery-matrix-unchecked ${J(unchecked)}`);
    assert.deepEqual([unchecked.states, unchecked.under, unchecked.kpi], [["Unchecked"], ["No check"], String(cells.length)], "each cell and the count say the same");
    assert.ok(unchecked.cells === cells.length && unchecked.side <= 0 && unchecked.bar === "thin", J(unchecked));
    assert.equal(unchecked.gaps[0], unchecked.gaps.at(-1), "its cells stand as far apart across as down");
    const checkNext = await inFrame(ACTS);
    assert.ok(checkNext.lines === 1 && /^Link check/.test(checkNext.next), `a file with no check: ${J(checkNext)}`);
    await shot("delivery-matrix", MATRIX, MODES[0], "-unchecked");
    cmd(app.hub, "sidebar_page.store_set", { page, key: KEY, value: kept });
    // Six languages are more than the narrow list holds: it goes sideways to the last, and nothing is cut.
    await dress(MODES[0], MATRIX);
    await open("delivery-matrix", MATRIX);
    for (const l of ["PT", "ES"]) assert.ok(await press("Language", [l]), l);
    await quiet();
    const six = await inFrame(CELLS);
    console.log(`MEASURE delivery-matrix-six ${MATRIX.name} ${J(six)}`);
    assert.equal(six.langs.length, 6);
    heldCells(six, "six languages", true);
    // A cell gone to is in sight: clear of the languages over it (its cells at a finger's 44 px) and of the destinations
    // beside it, the matrix being a scroller of its own (given room for a row and a half here, so it goes both ways).
    const seen = await inFrame(`(async () => {
      document.documentElement.style.setProperty("--u-tap", "44px");
      const g = document.querySelector("#dm-grid"), rest = () => new Promise((r) => setTimeout(r, 150)), head = () => g.querySelector("thead th").getBoundingClientRect(), beside = () => g.querySelector("tbody th").getBoundingClientRect();
      await rest();
      g.style.maxHeight = Math.round(head().height + beside().height * 1.5) + "px"; await rest();
      g.scrollTop = g.scrollHeight; g.scrollLeft = g.scrollWidth; await rest();
      const cell = g.querySelector(".dm-cell"), was = cell.getBoundingClientRect(), hid = was.top < head().bottom && was.left < beside().right;
      cell.focus({ preventScroll: true }); cell.scrollIntoView({ block: "nearest", inline: "nearest" }); await rest();
      const c = cell.getBoundingClientRect(), seen = { hid, tall: g.clientHeight, under: c.top - head().bottom, beside: c.left - beside().right };
      g.style.maxHeight = ""; document.documentElement.style.removeProperty("--u-tap");
      return seen;
    })()`);
    console.log(`MEASURE delivery-matrix-goto ${J(seen)}`);
    assert.ok(seen.hid && seen.under >= 0 && seen.beside >= 0, J(seen));
    await shot("delivery-matrix", MATRIX, MODES[0], "-six");
  } finally {
    await app.close();
  }
});
