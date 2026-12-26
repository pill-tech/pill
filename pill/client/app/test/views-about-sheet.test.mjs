// About this view and its sibling sheets, held to their layout (itm_01MAQ3B5WBKEX2DJYXXTYBMYH9): the owner's "misaligned,
// cramped and messy". A long `Made in` name was centred (a button's own `text-align`), the space over a heading or a line in
// a View's sheet was taken off by the kit's reset (`.u-sheet h3`, 0,1,1, over a lone `.vw-h3`, 0,1,0), and labels took
// 148px of a 480px sheet.
//
// The static half reads the sources; the live half (CHROME and a built pill-hub) measures the real sheet on a desktop, an
// iPad on its side and a phone, left to right and right to left.

import { test } from "node:test";
import assert from "node:assert/strict";
import { existsSync, readFileSync } from "node:fs";
import { openApp } from "./browser.mjs";
import { HUB, cmd, rows } from "./deliverables-seed.mjs";
import { ABOUT_ACTIONS, ABOUT_DATA, ABOUT_SHORT_THREAD, ABOUT_THREAD, awaitQuotas, seedAboutViews } from "./views-seed.mjs";

const J = JSON.stringify;
const css = readFileSync(new URL("../src/design/views.css", import.meta.url), "utf8").replace(/\/\*[\s\S]*?\*\//g, "").replace(/\s+/g, " ");
const rule = (sel) => [...css.matchAll(/([^{}]+)\{([^{}]*)\}/g)].filter(([, s]) => s.split(",").some((x) => x.trim() === sel)).map(([, , b]) => b).join(" ");

test("a View's sheet names itself where it spaces a heading or a paragraph, so the kit's reset never wins", () => {
  for (const part of [".vw-h3", ".vw-quiet", ".vw-why"]) {
    assert.match(rule(`.vw-sheet ${part}`), /margin: /, `.vw-sheet ${part} keeps its margin`);
    assert.doesNotMatch(rule(part), /margin/, `${part} alone loses to .u-sheet's reset`);
  }
});

test("quiet words are quiet outside a sheet too (All views' No views found)", () => {
  assert.match(rule(".vw-quiet"), /color: var\(--u-text-2\)/);
});

test("About's dataset names share no class with the age of a View's data in its bar", () => {
  const about = readFileSync(new URL("../src/views/AboutSheet.tsx", import.meta.url), "utf8");
  assert.match(about, /class="vw-names"/);
  assert.doesNotMatch(about, /class="vw-data"/);
  assert.doesNotMatch(css, /\.vw-about[^{}]*\.vw-data\b/);
});

test("a link that is a button takes its line's alignment, never a button's centre", () => {
  assert.match(rule(".vw-link"), /text-align: inherit/);
});

const live = !!process.env.CHROME && existsSync(HUB);
const DEVICES = [
  { name: "desktop", width: 1440, height: 900, touch: false, mobile: false },
  { name: "iPad on its side", width: 1180, height: 820, touch: true, mobile: false },
  { name: "phone", width: 390, height: 844, touch: true, mobile: true },
];

/** What the open sheet measures, its start edges read from the side the page starts on. */
const MEASURE = `(() => {
  const sheet = document.querySelector(".vw-about");
  const rtl = getComputedStyle(sheet).direction === "rtl";
  const start = (r) => Math.round(rtl ? innerWidth - r.right : r.left);
  const end = (r) => Math.round(rtl ? innerWidth - r.left : r.right);
  const box = (e) => e.getBoundingClientRect();
  // The words' own boxes, one a line: an element's box says nothing of where its words stand.
  const lines = (e) => {
    const all = [];
    for (const w = document.createTreeWalker(e, NodeFilter.SHOW_TEXT); w.nextNode(); ) {
      const g = document.createRange();
      g.selectNodeContents(w.currentNode);
      for (const r of g.getClientRects()) if (r.width > 1 && !all.some((x) => Math.abs(x.top - r.top) < 4)) all.push(r);
    }
    return all;
  };
  const facts = [...sheet.querySelectorAll(".u-facts > div")].map((d) => {
    const [dt, dd] = [d.querySelector("dt"), d.querySelector("dd")];
    return { h: Math.round(box(d).height), k: dt.textContent.trim(), v: dd.textContent.trim(), kStart: start(lines(dt)[0]), kEnd: end(lines(dt)[0]), kTop: Math.round(lines(dt)[0].top), vTop: Math.round(lines(dd)[0].top), vStarts: [...new Set(lines(dd).map(start))], n: lines(dd).length };
  });
  const link = sheet.querySelector(".vw-link");
  const sets = [...sheet.querySelectorAll(".vw-set")];
  const ledger = (label) => [...sheet.querySelectorAll('.vw-ledger[aria-label="' + label + '"] > li')].map((li) => {
    const [name, chip, sub] = [li.querySelector(".vw-ln"), li.querySelector(".u-chip"), li.querySelector(".vw-ls")];
    return { name: name.textContent.trim(), sub: sub?.textContent.trim() ?? null, code: !!name.querySelector("code"), nameStart: start(lines(name)[0]), state: chip.textContent.trim(), mark: chip.querySelector("svg > use")?.getAttribute("href") ?? null, markInk: chip.querySelector("svg") && getComputedStyle(chip.querySelector("svg")).color, h: Math.round(box(li).height), ink: getComputedStyle(chip).color, clear: end(box(name)) <= start(box(chip)), chipEnd: end(box(chip)), bg: getComputedStyle(chip).backgroundColor, r: parseFloat(getComputedStyle(chip).borderRadius), rule: getComputedStyle(li).borderTopWidth };
  });
  const body = sheet.querySelector(".u-sheet-b");
  // The words of the rows beside the thread's name that its target covers, in px: none.
  const mine = link?.closest(".u-facts > div");
  const covered = link && Math.max(0, ...[mine.previousElementSibling, mine.nextElementSibling].filter(Boolean).flatMap((d) => lines(d)).map((r) => Math.min(r.bottom, box(link).bottom) - Math.max(r.top, box(link).top)));
  // What a press just inside the target's top and bottom edges lands on, at its start, middle and end: the link itself.
  const says = (e) => (e ? e.tagName.toLowerCase() + (e.className ? "." + e.className : "") : "nothing");
  const hits = link && ["top", "bottom"].flatMap((edge) => [0.1, 0.5, 0.9].map((x) => {
    const r = box(link);
    const at = document.elementFromPoint(r.left + r.width * x, edge === "top" ? r.top + 1 : r.bottom - 1);
    return { edge, x, on: link.contains(at) ? "link" : says(at) };
  }));
  // From a line to the next: within a dataset's name that wraps, and from one dataset to the next.
  const names = [...sheet.querySelectorAll(".vw-names > li")].map((li) => lines(li).map((r) => r.top));
  const steps = { within: Math.max(0, ...names.flatMap((n) => n.slice(1).map((y, i) => y - n[i]))), between: Math.min(...names.slice(1).map((n, i) => n[0] - names[i].at(-1))) };
  return {
    rtl, facts,
    link: link && { h: Math.round(box(link).height), align: getComputedStyle(link).textAlign, covered, hits },
    steps,
    // The groups' end edge, and Copy ID's.
    ends: [...sets, sheet.querySelector(".u-sheet-f > .u-btn")].map((e) => end(box(e))),
    heads: [...sheet.querySelectorAll(".vw-h3")].map((h) => ({ words: h.textContent.replace(/\\s+/g, " ").trim(), above: Math.round(box(h).top - box(h.previousElementSibling).bottom), below: Math.round(box(h.nextElementSibling).top - box(h).bottom) })),
    sets: sets.map((s) => ({ bg: getComputedStyle(s).backgroundColor, r: parseFloat(getComputedStyle(s).borderRadius), border: getComputedStyle(s).borderTopWidth })),
    sheetBg: getComputedStyle(sheet).backgroundColor,
    data: ledger("Data"),
    actions: ledger("Actions"),
    over: body.scrollWidth - body.clientWidth,
    under: body.scrollHeight - body.clientHeight,
  };
})()`;

/** The app with the demo's Cobalt seeded for About, and how to open a View's About and to stand on a device. */
async function open(t, seed) {
  const app = await openApp({ width: 1440, height: 900, signal: t.signal });
  t.after(() => app.close());
  const project = rows(app.hub, "project").find((p) => p.name === "Cobalt")?.id;
  assert.ok(project, "the demo's Cobalt");
  const seeded = seedAboutViews(app.hub, project, seed);
  const press = (name) => app.run(`(() => { const b = [...document.querySelectorAll("button, [role=menuitem]")].find((x) => (x.getAttribute("aria-label") ?? x.textContent).trim() === ${J(name)}); b?.click(); return !!b; })()`);
  const about = async (slug, there = ".vw-about .vw-ledger") => {
    await app.run(`(__pill.go({ project: null, screen: { kind: "none" } }), true)`);
    await app.run(`(__pill.go({ project: ${J(project)}, screen: { kind: "view", slug: ${J(slug)} } }), true)`);
    await app.until(`!!document.querySelector('.vw-screen [aria-label="View actions"]')`, 20_000);
    assert.ok(await press("View actions"), "the View's menu");
    await app.until(`[...document.querySelectorAll("[role=menuitem]")].some((x) => x.textContent.trim() === "About this view")`, 10_000);
    assert.ok(await press("About this view"));
    await app.until(`!!document.querySelector(${J(there)}) && document.querySelector(".vw-about").getAnimations().length === 0`, 10_000);
  };
  const stand = async (d, dir) => {
    await app.send("Emulation.setDeviceMetricsOverride", { width: d.width, height: d.height, deviceScaleFactor: 0, mobile: d.mobile });
    await app.send("Emulation.setTouchEmulationEnabled", d.touch ? { enabled: true, maxTouchPoints: 5 } : { enabled: false });
    // The page left behind still answers until the new one stands: marked, so it is never the one measured.
    await app.run("(window.__left = true)");
    await app.send("Page.reload", {});
    await app.until("!window.__left && typeof __pill !== 'undefined' && !!document.querySelector('.col')", 30_000);
    await app.run(`(document.documentElement.dir = ${J(dir)}, true)`);
  };
  return { app, project, seeded, about, stand };
}

test("About this view, measured", { skip: !live && "needs CHROME and target/release/pill-hub", timeout: 300_000 }, async (t) => {
  const { app, seeded, about, stand } = await open(t, { short: true });
  assert.ok(seeded.growth && seeded.many && seeded.short, seeded.said.join("; "));

  for (const d of DEVICES)
    for (const dir of ["ltr", "rtl"])
      await t.test(`${d.name}, ${dir}`, async () => {
        await stand(d, dir);
        await about("growth");
        const m = await app.run(MEASURE);
        const said = J(m);
        assert.equal(m.rtl, dir === "rtl");
        const of = (k) => m.facts.find((f) => f.k === k);
        assert.equal(of("Made in").v, ABOUT_THREAD);
        assert.ok(of("Made in").n > 1, `the long name wraps: ${said}`);
        assert.equal(of("Data").n, 2, `a dataset a line: ${said}`);
        // One rail of labels and one of values: every line of every value starts on it, on its label's first line.
        assert.equal(new Set(m.facts.map((f) => f.kStart)).size, 1, `labels on one edge: ${said}`);
        const rail = new Set(m.facts.flatMap((f) => f.vStarts));
        assert.ok(Math.max(...rail) - Math.min(...rail) <= 1, `values on one edge: ${said}`);
        for (const f of m.facts) {
          assert.ok(f.kEnd + 8 <= Math.min(...rail), `${f.k} is clear of its value: ${said}`);
          assert.ok(Math.abs(f.kTop - f.vTop) <= 2, `${f.k} is on its value's first line: ${said}`);
        }
        assert.ok(m.link.h >= (d.touch ? 44 : 28), `the thread's name is a whole target: ${said}`);
        assert.ok(m.link.covered <= 0, `and lies over no other row's words: ${said}`);
        assert.deepEqual(m.link.hits.filter((h) => h.on !== "link"), [], `and is pressed at both its edges: ${said}`);
        // One rhythm for a mouse and a finger: facts are read, not pressed.
        for (const f of m.facts.filter((x) => x.n === 1)) assert.equal(f.h, 32, `${f.k} is a 32px row: ${said}`);
        for (const a of m.actions) assert.equal(a.h, 48, `${a.name} is a 48px row: ${said}`);
        // Two flat groups a tone over the sheet, the heading standing nearer what it names.
        assert.deepEqual(m.heads.map((h) => h.words), [`Actions ${ABOUT_ACTIONS.length}`]);
        const head = m.heads[0];
        assert.ok(head.above >= 16 && head.below >= 6 && head.above > head.below, `the heading's room: ${said}`);
        for (const s of m.sets) {
          assert.notEqual(s.bg, m.sheetBg, `a tone over the sheet: ${said}`);
          assert.equal(s.border, "0px");
          assert.equal(s.r, 12);
        }
        assert.deepEqual(m.actions.map((a) => [a.name, a.state]), ABOUT_ACTIONS.map((a) => [a.name, a.approved ? "Approved" : "Waits for approval"]));
        assert.equal(new Set(m.actions.map((a) => a.chipEnd)).size, 1, `states on one end edge: ${said}`);
        assert.equal(new Set(m.ends).size, 1, `the groups end where Copy ID does: ${said}`);
        const ink = (state) => m.actions.find((a) => a.state === state).ink;
        assert.notEqual(ink("Waits for approval"), ink("Approved"), `what waits stands out: ${said}`);
        for (const a of m.actions) {
          assert.ok(a.clear, `${a.name} is clear of its state: ${said}`);
          assert.ok(a.r >= 12 && a.rule === "0px" && a.bg !== m.sets[1].bg, `a pill on its group, no hairline: ${said}`);
        }
        assert.ok(m.over <= 0, `nothing runs off its side: ${said}`);
        assert.ok(m.under <= 0, `three actions fit unscrolled, the last group whole over the foot: ${said}`);

        // A name on one line, its target at its smallest: by a finger 44px, all of it the link's and none its neighbours'.
        await about("launch-week");
        const one = await app.run(MEASURE);
        const made = one.facts.find((f) => f.k === "Made in");
        assert.deepEqual([made.v, made.n, made.h], [ABOUT_SHORT_THREAD, 1, 32], J(one));
        assert.ok(one.link.h >= (d.touch ? 44 : 32), `one line is a whole target: ${J(one.link)}`);
        assert.ok(one.link.covered <= 0, `and lies over no other row's words: ${J(one.link)}`);
        assert.deepEqual(one.link.hits.filter((h) => h.on !== "link"), [], `and is pressed at both its edges: ${J(one.link)}`);

        // As many actions as a View may hold, each name as long as it may be: whole, and clear of its state.
        await about("cohorts");
        const all = await app.run(MEASURE);
        assert.equal(all.actions.length, 16);
        assert.equal(all.facts.some((f) => f.k === "Made in"), false, "made by the member: no thread to name");
        assert.ok(all.over <= 0 && all.actions.every((a) => a.clear), J(all));
        assert.ok(all.under > 0, "more than the sheet holds: it scrolls");
        assert.equal(new Set(all.ends).size, 1, `a scrollbar moves no group off Copy ID's edge: ${J(all.ends)}`);
        assert.ok(all.steps.between >= all.steps.within + 6, `two datasets stand further apart than one name's lines: ${J(all.steps)}`);
      });
});

test("About this view with its datasets filled: they stand as its actions do", { skip: !live && "needs CHROME and target/release/pill-hub", timeout: 300_000 }, async (t) => {
  // How each dataset stands is said only by a hub that offers `views_ux_v2`, as Redpill's does.
  const had = process.env.PILL_DEMO_HUB_ENV;
  process.env.PILL_DEMO_HUB_ENV = J({ PILL_HUB_REDPILL: "1" });
  let on;
  try {
    on = await open(t, { data: true });
  } finally {
    if (had === undefined) delete process.env.PILL_DEMO_HUB_ENV;
    else process.env.PILL_DEMO_HUB_ENV = had;
  }
  const { app, project, seeded, about, stand } = on;
  assert.ok(seeded.data, seeded.said.join("; "));
  await app.until("typeof __pill !== 'undefined' && __pill.the().status.caughtUp === true", 30_000);
  await awaitQuotas(app.run, app.hub, project);
  // Two of the names as long as they may be, one of them failed: the widest a row gets.
  const cohorts = rows(app.hub, "sidebar_page").find((v) => v.slug === "cohorts").id;
  const long = (n) => `regional-activation-cohorts-by-week-${String(n).padStart(4, "0")}`;
  cmd(app.hub, "sidebar_page.dataset_put", { page: cohorts, name: long(1), data: { n: 1 } });
  cmd(app.hub, "sidebar_page.dataset_put", { page: cohorts, name: long(2), error: "timed out" });

  for (const d of DEVICES)
    for (const dir of ["ltr", "rtl"])
      await t.test(`${d.name}, ${dir}`, async () => {
        await stand(d, dir);
        await about("pipeline", ".vw-about .vw-ledger[aria-label=Data]");
        const m = await app.run(MEASURE);
        const said = J(m);
        // Said once: in their own group, so no longer among the facts.
        assert.equal(m.facts.some((f) => f.k === "Data"), false, said);
        assert.deepEqual(m.heads.map((h) => h.words), [`Data ${ABOUT_DATA.length}`, "Actions 3"]);
        const byName = (a, b) => (a[0] < b[0] ? -1 : 1);
        assert.deepEqual(m.data.map((x) => [x.name, x.state, x.sub]).sort(byName), ABOUT_DATA.map((x) => [x.name, x.state, x.age]).sort(byName));
        // Only what failed carries the mark its bar's fact does, in the same ink.
        const bar = await app.run(`(() => { const i = document.querySelector(".vw-data > svg"); return i && { mark: i.querySelector("use").getAttribute("href"), markInk: getComputedStyle(i).color }; })()`);
        assert.equal(bar?.mark, "#i-fault", said);
        for (const x of m.data) assert.deepEqual([x.mark, x.markInk], x.state === "Refresh failed" ? [bar.mark, bar.markInk] : [null, null], `${x.name}: ${said}`);
        // One grammar for both: a group's tone and corners, the headings' room, the rows, the names and the states.
        assert.equal(new Set(m.sets.map(J)).size, 1, said);
        assert.equal(m.sets.length, 3);
        assert.notEqual(m.sets[0].bg, m.sheetBg, said);
        assert.equal(new Set(m.heads.map((h) => J([h.above, h.below]))).size, 1, said);
        const both = [...m.data, ...m.actions];
        assert.ok(both.every((x) => x.code && x.clear && x.h === 48 && x.rule === "0px" && x.r >= 12 && x.bg !== m.sets[0].bg), said);
        for (const k of ["nameStart", "chipEnd"]) assert.equal(new Set(both.map((x) => x[k])).size, 1, `${k} on one edge: ${said}`);
        assert.equal(new Set(m.ends).size, 1, `the groups end where Copy ID does: ${said}`);
        // Quiet while nothing is wrong with it, as Approved is; in full ink once something is.
        const quiet = m.actions.find((a) => a.state === "Approved").ink;
        for (const x of m.data) assert.equal(x.ink === quiet, x.state === "Up to date", `${x.name}: ${said}`);
        assert.ok(m.over <= 0, `nothing runs off its side: ${said}`);

        await about("cohorts", ".vw-about .vw-ledger[aria-label=Data]");
        const all = await app.run(MEASURE);
        assert.deepEqual(all.data.map((x) => [x.name, x.state, x.sub]).sort(byName), [[long(1), "Up to date", all.data.find((x) => x.name === long(1)).sub], [long(2), "Refresh failed", "No data yet"]]);
        assert.ok(all.over <= 0 && all.data.every((x) => x.clear), `a long name is whole and clear of its state: ${J(all.data)}`);
      });

  await t.test("one that failed and whose next refresh waits for its machine says so, and keeps the mark its bar shows", async () => {
    const pipeline = rows(app.hub, "sidebar_page").find((v) => v.slug === "pipeline").id;
    cmd(app.hub, "sidebar_page.dataset_put", { page: pipeline, name: "regional-quotas", error: "timed out" });
    await awaitQuotas(app.run, app.hub, project);
    await stand(DEVICES[0], "ltr");
    await about("pipeline", ".vw-about .vw-ledger[aria-label=Data]");
    const { data } = await app.run(MEASURE);
    const quotas = data.find((x) => x.name === "regional-quotas");
    assert.deepEqual([quotas.state, quotas.sub, quotas.mark], ["Waits for its machine", "No data yet", "#i-fault"], J(data));
  });
});
