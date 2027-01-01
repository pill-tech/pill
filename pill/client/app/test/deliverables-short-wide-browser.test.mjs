// A short, wide surface (a phone on its side, a low split of a window; surfaceModel.ts `isShortWide`) draws one bar
// (waves/active #58701): measured in Chrome on the demo hub with the File Format Showcase seeded.
//
//   - 932×430 under a finger: every file's tools stand in the top bar and no bar is at the foot; a slide is 290px tall
//     or more at rest and 253px or more with a note waiting to send, its strip still a 128px column beside it.
//   - Find in file there is the bar, over none of the file and moving none of it, for a deck, a document, a workbook,
//     Markdown, code and a PDF; an Office file's Replace is in the same bar. Nothing scrolls sideways, every press in
//     the bar is 44px.
//   - Every line of chrome there is 44px and every face drawn in it 32px, whichever file it is; Present, Send, All and
//     the formula's field end on one edge. The field the keys are in, and a button they are on, stand a step up; an empty
//     field's word reads at 4.5:1, in Dark and in Light.
//   - 667×375: the Replace folds behind a chevron, and unfolds as the keys reach its field.
//   - Turned upright with Find open, the Replace row stands at the foot as on any phone held upright, and back.
//   - An older revision or a proposal in view (932×430, 844×390 and 667×375, with a notch's insets and without): the name
//     is whole or 90px and more, and Back, `Rev N ▾`, the proposals' pill and Edit Rev H end before the first tool, for a
//     document, a workbook and a deck, whose Some parts view only is its eye.
//   - Save failed on an edited workbook, its Undo and Redo in the bar, a proposal waiting and a long name (640×360 and
//     up): the word is read out and the line under the bar says it, the pill drawn, the name 90px and more, and two
//     tools' room (88px) kept. Conflict in its place, the same. With no such line the word is drawn, clear of the rest; and
//     how far an upload has come is drawn too, Undo and Redo put away for it at 640px.
//     A file with one revision keeps 8px either side of its plain `Rev 1`. The line under the bar that says it is one row,
//     Retry beside the words, its face ending where the formula's field does; a name with no space in it breaks there, and
//     none of it is behind Retry. Right to left, the same.
//   - That name breaks inside the line on every other surface too (390×844, 834×1194, 1440×900), in a workbook, Markdown
//     and a PDF. Back points back along the way the page reads there.
//   - New slide's rule stands between its + and its chevron, whichever way the page reads.
//   - A signed deck is View only as a whole: its words stay beside the eye in the bar (`data-cap-scope`), and it opens why.
//   - Slides' tool row fades at an end with more past it, either direction of writing, and its band is never masked. Its
//     strip of slides runs nowhere sideways right to left, and the ring round the slide in view is clear of its scrollbar.
//   - A phone turned with a text's, code's or PDF's Find open keeps the field, the keys in it and Escape.
//   - A PDF's chosen tool stays in sight as it is chosen and as the surface changes size; a strip pulled along since is
//     left where it is by an edit and its save, however wide the revision beside it grows, and by a mark chosen, let go
//     or deleted. Another tool of the same group brings it back to the group's button.
//   - 390×844 is as it was: the tools at the foot, Find over the Replace row. 1194×834 is no short surface.
//   - 1280×380 with a mouse (Expanded): Find is the bar too, and Escape gives the keys back.
//
// Skipped where there is no built hub or no Chrome, but for the pictures' script's flags, which need neither.

import { test } from "node:test";
import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { existsSync, mkdtempSync, readdirSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { fileURLToPath } from "node:url";
import { HUB, hubRead } from "./deliverables-seed.mjs";
import { DEVICES, FAILED, FAILED_WORDS, FILM, MAIN, QUERY, openShowcase } from "./deliverables-short-wide-probe.mjs";

const J = JSON.stringify;
const skip = !(existsSync(HUB) && process.env.CHROME) && "needs target/release/pill-hub and CHROME";
const OFFICE = new Set(["pptx", "docx", "xlsx"]);
/** Every shape of phone on its side the name's slot is held to, each with its notch's insets (px, both sides). */
const SIDES = [
  { ...DEVICES.side, name: "932×430, 59px insets", inset: 59 },
  { ...DEVICES.side, name: "932×430, no insets", inset: 0 },
  { name: "844×390, 47px insets", width: 844, height: 390, touch: true, mobile: true, inset: 47 },
  { ...DEVICES.low, name: "667×375, no insets", inset: 0 },
];
/** In the page: the bar's name slot, each control in it that is drawn, in order, and the first tool after it. */
const SLOT = `(() => {
  const R = (v) => Math.round(v * 10) / 10, s = document.querySelector("section.dlv:not([data-placement=inline])"), left = s.querySelector(".dlv-bar-slot[data-slot=left]"), center = s.querySelector(".dlv-bar-slot[data-slot=center]");
  const drawn = (e) => e.getClientRects().length > 0 && e.getBoundingClientRect().width > 2, box = (e) => { const b = e.getBoundingClientRect(); return { l: R(b.left), r: R(b.right), w: R(b.width), h: R(b.height) }; };
  const stem = s.querySelector(".dlv-title-stem"), tools = [...center.querySelectorAll("button")].filter(drawn), head = left.querySelector(".dlv-head-btn"), save = s.querySelector(".dlv-save"), bar = s.querySelector(".dlv-bar");
  return {
    shortWide: s.dataset.shortWide ?? null, title: box(s.querySelector(".dlv-title")), cut: stem.scrollWidth > stem.clientWidth + 1, bar: box(bar), center: box(center), first: tools[0] ? box(tools[0]) : null, tools: tools.length,
    held: [...left.children].filter(drawn).map((e) => ({ is: e.className.split(" ").at(-1), press: e.matches("button"), ...box(e) })),
    rev: s.querySelector(".dlv-rev")?.innerText.trim() ?? null, revCut: (() => { const e = s.querySelector(".dlv-rev"); return !!e && e.scrollWidth > e.clientWidth + 1; })(),
    head: head && { label: head.getAttribute("aria-label"), words: head.querySelector(".dlv-head-word").getBoundingClientRect().width > 2 }, save: { said: save.textContent.trim(), drawn: drawn(save) },
    eye: (() => { const e = center.querySelector(".dlv-cap-pill"); return e && { label: e.getAttribute("aria-label"), words: drawn(e.querySelector(".dlv-cap-word")), scope: e.dataset.capScope ?? null, ...box(e) }; })(),
    history: [...s.querySelectorAll(".dlv-nav-history button")].filter(drawn).map((e) => ({ is: e.getAttribute("aria-label"), ...box(e) })), saveBox: box(save), saveCut: save.scrollWidth > save.clientWidth + 1,
    right: box(s.querySelector(".dlv-bar-slot[data-slot=right]")), overflowX: Math.max(document.documentElement.scrollWidth - innerWidth, bar.scrollWidth - bar.clientWidth),
  };
})()`;
/** In the page: the line that says a save failed or met a conflict, marked as one (`dlv-save-notice`) or, `on` false, not. */
const MARK = (on) => `(() => { const n = [...document.querySelectorAll(${on ? '"[data-was-marked]"' : '".dlv-save-notice"'})]; n.forEach((e) => { e.classList.toggle("dlv-save-notice", ${on}); e.toggleAttribute("data-was-marked", ${!on}); }); return n.length; })()`;
const near = (a, b, what) => assert.ok(Math.abs(a - b) <= 0.6, `${what}: ${a}, not ${b}`);

test("the pictures' script refuses `--flag=value`, a flag given twice and one it does not know, and makes no folder", () => {
  const dir = mkdtempSync(join(tmpdir(), "short-wide-shots-")), script = fileURLToPath(new URL("./deliverables-short-wide-shots.mjs", import.meta.url));
  // (No Chrome: a call that is let through stops at once, and not with a 2.)
  const run = (...args) => spawnSync(process.execPath, [script, ...args], { cwd: dir, encoding: "utf8", env: { ...process.env, CHROME: "" }, timeout: 60_000 });
  try {
    for (const [args, named] of [
      [["out", "--match=sheet-failed"], "--match=sheet-failed"],
      [["--match=sheet-failed"], "--match=sheet-failed"],
      [["out", "--match", "sheet", "--match", "pptx"], "--match"],
      [["out", "--mode", "dark", "--every"], "--every"],
      [["out", "--match"], "--match"],
    ]) {
      const r = run(...args);
      assert.equal(r.status, 2, `${args.join(" ")}: ${r.stderr}`);
      assert.ok(r.stderr.startsWith(`${named} `) || r.stderr.startsWith(`${named}:`), `${args.join(" ")}: it names what it refuses (${r.stderr})`);
      assert.deepEqual(readdirSync(dir), [], `${args.join(" ")}: no folder made`);
    }
    // Each flag it knows, once: past the flags, to a name no picture has.
    const r = run("out", "--dist", "none", "--only", "932", "--set", "residuals", "--match", "no-such-picture", "--mode", "dark");
    assert.match(r.stderr, /^no picture is both/, r.stderr);
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
});

test("short and wide in the live app: one bar, any Find in it, the file's height given back", { skip, timeout: 1_500_000 }, async (t) => {
  const s = await openShowcase({ signal: t.signal });
  try {
    await t.test("932×430: the tools in the bar, none at the foot", async () => {
      await s.device(DEVICES.side);
      for (const kind of ["pptx", "docx", "xlsx", "md", "ts", "pdf", "mp4"]) {
        await s.open(kind);
        const m = await s.measure(kind);
        const at = (what) => `932×430 · ${kind}: ${what} (${J(m)})`;
        console.log(`# rest ${kind} ${J(m)}`);
        assert.equal(m.placement, "mobile", at("a phone's Full screen"));
        assert.equal(m.coarse, true, at("under a finger"));
        assert.equal(m.shortWide, "true", at("short and wide"));
        assert.equal(m.bottom, null, at("no bar at the foot"));
        assert.ok(m.bar.h <= 45.5, at("one bar, 44px and its rule"));
        assert.ok(m.overflowX <= 1, at("nothing scrolls sideways"));
        assert.deepEqual(m.past, [], at("nothing past the bar's edges"));
        assert.deepEqual(m.small, [], at("every press in the bar is a finger's"));
        assert.ok(!m.cut || m.title.w >= 90, at("the name can be read"));
        if (["pptx", "docx", "xlsx", "md", "ts"].includes(kind)) {
          assert.ok(m.tools > 0 && m.center.t >= m.bar.t && m.center.b <= m.bar.b, at("the tools stand in the bar"));
          assert.ok(m.first.l >= m.center.l - 0.6, at("a row of tools longer than its room starts at its first"));
          assert.ok(m.center.l >= m.title.r - 0.6, at("clear of the name"));
        }
        if (kind === "pptx") {
          assert.ok(m.slide.h >= 290, at("the slide has the height"));
          assert.equal(m.film.as, "grid", at("the strip is a column"));
          near(m.film.w, 128, at("of 128px"));
          assert.ok(m.film.r <= m.slide.l, at("beside the slide"));
          near(m.slide.w / m.slide.h, 16 / 9, at("the slide whole"));
        }
      }
    });

    await t.test("932×430: a note waiting to send takes one line", async () => {
      await s.open("pptx");
      const done = await s.waiting("pptx");
      const m = await s.measure("pptx");
      console.log(`# waiting ${J(m)}`);
      assert.ok(m.foot && m.foot.h <= 45.5, `one 44px line and its rule (${J(m)})`);
      assert.ok(m.send && m.send.h >= 43.9 && m.send.b <= 430.5 && m.send.t >= m.foot.t, `Send is whole, a finger's (${J(m)})`);
      assert.ok(m.slide.h >= 253, `the slide is 253px or more (${J(m)})`);
      assert.equal(m.film.as, "grid");
      near(m.film.w, 128, "the strip's column");
      await s.find(QUERY.pptx);
      const f = await s.measure("pptx");
      assert.equal(f.onFile, 0, `Find never over the slide (${J(f)})`);
      near(f.slide.h, m.slide.h, "nor taking from it");
      await s.closeFind();
      await done();
    });

    await t.test("932×430: Find in file is the bar, over none of the file", async () => {
      for (const kind of ["pptx", "docx", "xlsx", "md", "ts", "pdf"]) {
        await s.open(kind);
        const was = await s.measure(kind);
        await s.find(QUERY[kind]);
        const m = await s.measure(kind);
        const at = (what) => `932×430 · ${kind}, Find: ${what} (${J(m)})`;
        console.log(`# find ${kind} ${J(m)}`);
        assert.equal(m.finds, 1, at("one Find"));
        assert.equal(m.findInBar, true, at("in the bar"));
        assert.equal(m.onFile, 0, at("0px over the file"));
        assert.equal(m.row?.t === undefined || m.row.t === was.row?.t, true, at("no row of its own"));
        near(m.bar.h, was.bar.h, at("the bar as tall as it was"));
        near(m.body.t, was.body.t, at("the file where it was"));
        near(m.body.h, was.body.h, at("and as tall"));
        assert.equal(m.bottom, null, at("no bar at the foot"));
        assert.equal(m.center, null, at("the bar's own slots give way"));
        assert.ok(m.overflowX <= 1, at("nothing scrolls sideways"));
        assert.deepEqual(m.past, [], at("nothing past the bar's edges"));
        assert.deepEqual(m.small, [], at("every press is a finger's"));
        assert.match(m.count, /\d/, at("the count"));
        if (OFFICE.has(kind)) {
          assert.ok(m.field.w >= 120 && m.replace.w >= 160, at("two fields wide enough to type in"));
          assert.equal(m.acts.length, 2, at("Replace and All"));
          assert.equal(m.more, null, at("nothing folded"));
        } else assert.ok(m.field.w >= 400, at("the field takes the bar"));
        await s.closeFind();
        const after = await s.measure(kind);
        assert.ok(after.center === null ? was.center === null : after.center.w === was.center.w, `${kind}: the bar as it was (${J(after)})`);
        assert.notEqual(after.focus, "body", `${kind}: the keys never left on the body`);
      }
    });

    await t.test("932×430: a PDF's editor stands in the bar, its tools and the chosen one's on one line", async () => {
      await s.open("pdf");
      const was = await s.measure("pdf");
      await s.editPdf();
      const m = await s.measure("pdf");
      console.log(`# pdf edit ${J(m)}`);
      assert.ok(m.pdfBar && m.pdfBar.t >= m.bar.t && m.pdfBar.b <= m.bar.b, `in the bar (${J(m)})`);
      assert.ok(m.pdfRows.length === 2 && Math.abs(m.pdfRows[0].t - m.pdfRows[1].t) <= 1 && m.pdfRows.every((r) => r.w >= 120), `one line of two rows that scroll (${J(m)})`);
      near(m.bar.h, was.bar.h, "the bar as tall as it was");
      assert.ok(!m.bottom && m.overflowX <= 1 && !m.past.length && (!m.cut || m.title.w >= 90), J(m));
      // Its text size is bare in the stepper's pill, never the browser's own box: over and under it, a finger's clear edge.
      const size = await s.app.run(`(() => { const e = document.querySelector(".dlv-bar .pdfe-size-pick select"); if (!e) return null; const c = getComputedStyle(e); return { look: c.appearance, edge: c.borderLeftWidth, clear: c.borderTopColor, clip: c.backgroundClip, ground: c.backgroundColor }; })()`);
      assert.deepEqual(size, { look: "none", edge: "0px", clear: "rgba(0, 0, 0, 0)", clip: "padding-box", ground: "rgba(0, 0, 0, 0)" });
    });

    const on844 = { ...DEVICES.side, name: "844×390", width: 844, height: 390 };
    await t.test("a PDF's chosen tool stays in sight beside its own settings", async () => {
      for (const d of [DEVICES.side, on844, DEVICES.low]) {
        await s.device(d);
        await s.open("pdf");
        await s.editPdf();
        const names = await s.app.run(`[...document.querySelectorAll(${J(`.dlv-bar .pdfe-groups [aria-label="Tools"] .pdfe-tool`)})].filter((b) => !b.disabled).map((b) => b.getAttribute("aria-label"))`);
        assert.ok(names.length >= 5, J(names));
        // (Sign opens its pad over the page.)
        for (const name of names.filter((n) => !/sign/i.test(n))) {
          await s.app.run(`(document.querySelector(${J(`.dlv-bar .pdfe-groups .pdfe-tool[aria-label="${name}"]`)}).click(), true)`);
          await new Promise((r) => setTimeout(r, 200));
          await s.drawn();
          const m = await s.app.run(`(() => { const row = document.querySelector(".dlv-bar .pdfe-groups"), r = row.getBoundingClientRect(), b = row.querySelector('[aria-label="Tools"] [aria-pressed="true"]')?.getBoundingClientRect(); return b && { on: row.querySelector('[aria-label="Tools"] [aria-pressed="true"]').getAttribute("aria-label"), l: b.left - r.left, r: r.right - b.right, w: r.width }; })()`);
          assert.ok(m && m.l >= -0.6 && m.r >= -0.6, `${d.name}: ${name} chosen, and in sight (${J(m)})`);
        }
      }
      await s.device(DEVICES.side);
    });

    await t.test("a PDF's chosen tool stays in sight as the surface changes size under it, and a person's own scroll is left alone", async () => {
      const row = `document.querySelector(".dlv-bar .pdfe-groups")`;
      const read = () => s.app.run(`(() => { const row = ${row}, on = row?.querySelector('[data-cluster="tools"] [aria-pressed="true"]'); if (!on) return null; const r = row.getBoundingClientRect(), b = on.getBoundingClientRect(); return { on: on.getAttribute("aria-label"), l: b.left - r.left, r: r.right - b.right, w: r.width, at: row.scrollLeft, run: row.scrollWidth - row.clientWidth }; })()`);
      const settled = async () => { await new Promise((r) => setTimeout(r, 400)); await s.drawn(); };
      const tool = (name) => `[...document.querySelectorAll(".pdfe-groups .pdfe-tool")].find((b) => b.getAttribute("aria-label") === ${J(name)} && !b.disabled)`;
      for (const [from, to] of [[DEVICES.phone, on844], [DEVICES.side, DEVICES.low]]) {
        for (const name of ["Draw", "Text box"]) {
          const at = `${name}, ${from.name} to ${to.name}`;
          await s.device(from);
          await s.open("pdf");
          await s.press(`document.querySelector(${J(`${MAIN} .pdfe-toggle`)})`);
          await s.app.until(`!!(${tool(name)})`, 40_000);
          await s.app.run(`(${tool(name)}.click(), true)`);
          await settled();
          await s.turn(to);
          await s.app.until(`!!${row}`, 20_000);
          await settled();
          const m = await read();
          assert.ok(m && m.on === name && m.l >= -0.6 && m.r >= -0.6, `${at}: chosen, and in sight (${J(m)})`);
          // Pulled along to its far end by hand: it stays there.
          await s.app.run(`(${row}.scrollLeft = 9999, true)`);
          await settled();
          const far = await read();
          assert.ok(far.run > 40 && Math.abs(far.at - far.run) <= 1, `${at}: left where it was pulled (${J(far)})`);
          // The surface another width under it, the row the same one: the tool is shown again.
          await s.turn(DEVICES.side);
          await settled();
          const back = await read();
          assert.ok(back && back.on === name && back.l >= -0.6 && back.r >= -0.6, `${at}, then ${DEVICES.side.name}: in sight again (${J(back)})`);
        }
      }
      await s.device(DEVICES.side);
    });

    await t.test("a PDF's page turned and saved leaves the strip under the finger", async () => {
      const row = `document.querySelector(".dlv-bar .pdfe-groups")`;
      const tool = (name) => `[...document.querySelectorAll(".dlv-bar .pdfe-groups .pdfe-tool")].find((b) => b.getAttribute("aria-label") === ${J(name)} && !b.disabled)`;
      const TURN = "Turn page right";
      const settled = async () => { await new Promise((r) => setTimeout(r, 900)); await s.drawn(); };
      const read = () => s.app.run(`(() => { const row = ${row}, b = (${tool(TURN)}).getBoundingClientRect(); return { on: row.querySelector('[data-cluster="tools"] [aria-pressed="true"]')?.getAttribute("aria-label"), at: row.scrollLeft, w: row.clientWidth, x: b.left + b.width / 2, y: b.top + b.height / 2, rev: document.querySelector(${J(`${MAIN} .dlv-rev`)})?.innerText.trim() }; })()`);
      const under = (p) => s.app.run(`document.elementFromPoint(${p.x}, ${p.y})?.closest("button")?.getAttribute("aria-label") ?? null`);
      const stored = () => hubRead(s.app.hub, "deliverables.get", { deliverable: s.w.files.own.deliverable }).head.sha256;
      const moved = [];
      for (const d of [on844, DEVICES.side, DEVICES.low]) {
        // The pointer, as the editor opens; and a tool whose settings take half the line.
        for (const name of [null, "Draw"]) {
          const at = `${d.name}, ${name ?? "the pointer"}`;
          await s.device(d);
          await s.fresh("pdf");
          await s.open("pdf", "own");
          await s.press(`document.querySelector(${J(`${MAIN} .pdfe-toggle`)})`);
          await s.app.until(`!!(${tool(TURN)})`, 40_000);
          if (name) await s.app.run(`(${tool(name)}.click(), true)`);
          await settled();
          await s.app.run(`(() => { const row = ${row}, r = row.getBoundingClientRect(), b = (${tool(TURN)}).getBoundingClientRect(); row.scrollLeft += b.left + b.width / 2 - r.left - r.width / 2; return true; })()`);
          await settled();
          const was = await read();
          assert.equal(was.rev, "Rev 1", `${at}: its first revision (${J(was)})`);
          assert.ok(was.at > 40, `${at}: pulled along (${J(was)})`);
          assert.equal(await under(was), TURN, `${at}: in reach (${J(was)})`);
          // The first save makes Rev 2; one soon after it is kept as Rev 2 too, so it is the file stored that says it landed.
          for (const n of [1, 2]) {
            const before = stored();
            await s.press(tool(TURN));
            for (const end = Date.now() + 30_000; stored() === before; ) {
              assert.ok(Date.now() < end, `${at}, turn ${n}: saved in time`);
              await new Promise((r) => setTimeout(r, 100));
            }
            await s.app.until(`document.querySelector(${J(`${MAIN} .dlv-rev`)})?.innerText.trim() === "Rev 2"`, 30_000);
            await settled();
            const now = await read(), hit = await under(was);
            console.log(`# turned ${at}, turn ${n}: ${J({ was: was.at, now: now.at, w: [was.w, now.w], on: now.on, hit })}`);
            if (Math.abs(now.at - was.at) <= 1 && hit === TURN) continue;
            // Slid away, or another button where it was: said, and on to the next size.
            moved.push(`${at}, turn ${n}: from ${was.at} to ${now.at}, ${hit} under the finger`);
            break;
          }
        }
      }
      assert.deepEqual(moved, [], "held at every size");
      await s.device(DEVICES.side);
    });

    await t.test("a PDF's strip pulled along: another tool of the group brings it back, a mark chosen, let go or deleted does not", async () => {
      const row = `document.querySelector(".dlv-bar .pdfe-groups")`;
      const tool = (name) => `[...document.querySelectorAll(".dlv-bar .pdfe-groups .pdfe-tool")].find((b) => b.getAttribute("aria-label") === ${J(name)} && !b.disabled)`;
      const settled = async () => { await new Promise((r) => setTimeout(r, 600)); await s.drawn(); };
      const read = () => s.app.run(`(() => { const row = ${row}, r = row.getBoundingClientRect(), on = row.querySelector('[data-cluster="tools"] [aria-pressed="true"]'), b = on.getBoundingClientRect(); return { on: on.getAttribute("aria-label"), l: b.left - r.left, r: r.right - b.right, w: row.clientWidth, at: row.scrollLeft, run: row.scrollWidth - row.clientWidth, sub: !!document.querySelector(".dlv-bar .pdfe-sub"), marks: document.querySelectorAll(".pdfe-obj").length, chosen: document.querySelectorAll(".pdfe-obj[data-selected]").length }; })()`);
      const inSight = (m) => m.l >= -0.6 && m.r >= -0.6;
      /** A point of the page for a finger (`s.press`): so far across, so far down what is seen of it between the bar and the tray under the file. Not drawn when something else is there. */
      const onPage = (x, y) => `(() => { const page = document.querySelector(".dla-pdf-page"), p = page.getBoundingClientRect(), top = Math.max(p.top, document.querySelector(".dlv-bar").getBoundingClientRect().bottom), end = Math.min(p.bottom, page.closest(".dlv-body").getBoundingClientRect().bottom), left = p.left + p.width * ${x} - 1, at = top + (end - top) * ${y} - 1; return page.contains(document.elementFromPoint(left + 1, at + 1)) && { getBoundingClientRect: () => ({ left, top: at, width: 2, height: 2 }) }; })()`;
      const jumped = [];
      for (const d of [on844, DEVICES.side, DEVICES.low]) {
        await s.device(d);
        await s.fresh("pdf");
        await s.open("pdf", "own");
        await s.press(`document.querySelector(${J(`${MAIN} .pdfe-toggle`)})`);
        await s.app.until(`!!(${tool("Mark text")})`, 40_000);

        // Pulled to its end, then another tool of the group already chosen: its button is shown again.
        for (const [group, other] of [["Mark text", "Underline"], ["Draw", "Box"]]) {
          const at = `${d.name}, ${group} to ${other}`;
          await s.app.run(`(${tool(group)}.click(), true)`);
          await settled();
          await s.app.run(`(${row}.scrollLeft = 9999, true)`);
          await settled();
          const far = await read();
          assert.ok(far.on === group && !inSight(far), `${at}: pulled out of sight (${J(far)})`);
          await s.app.run(`(document.querySelector(${J(`.dlv-bar .pdfe-sub .pdfe-chip[aria-label="${other}"]`)}).click(), true)`);
          await settled();
          const m = await read();
          console.log(`# within ${at}: ${J({ was: far.at, now: m.at, l: m.l, r: m.r })}`);
          if (!(m.on === group && inSight(m))) jumped.push(`${at}: left out of sight (${J(m)})`);
        }

        // A stamp put down is chosen, in Select; let go, its settings close.
        await s.app.run(`(${tool("Stamp")}.click(), true)`);
        await settled();
        await s.press(onPage(0.5, 0.5));
        await s.app.until(`!!document.querySelector(".pdfe-obj[data-selected]") && !!document.querySelector(".dlv-bar .pdfe-sub")`, 20_000);
        // Saved, its tray is under the file: only then does the page stay where it is for the next tap.
        await s.app.until(`!!document.querySelector(".dlv-tray-foot")`, 20_000);
        await settled();
        await s.press(onPage(0.06, 0.9));
        await s.app.until(`!document.querySelector(".pdfe-obj[data-selected]") && !document.querySelector(".dlv-bar .pdfe-sub")`, 10_000);
        await settled();
        // The strip pulled along by hand with nothing chosen: each of these opens or closes the settings beside it.
        await s.app.run(`(${row}.scrollLeft = 9999, true)`);
        await settled();
        const was = await read();
        assert.ok(was.on === "Select" && !was.sub && was.at > 100 && !inSight(was), `${d.name}: pulled along (${J(was)})`);
        for (const [what, act, want] of [
          ["chosen", () => s.press(`document.querySelector(".pdfe-obj")`), { sub: true, marks: 1, chosen: 1 }],
          ["let go", () => s.press(onPage(0.06, 0.9)), { sub: false, marks: 1, chosen: 0 }],
          ["chosen again", () => s.press(`document.querySelector(".pdfe-obj")`), { sub: true, marks: 1, chosen: 1 }],
          ["deleted", () => s.app.run(`(${tool("Delete selected")}.click(), true)`), { sub: false, marks: 0, chosen: 0 }],
        ]) {
          await act();
          await settled();
          const m = await read();
          console.log(`# a mark ${what}, ${d.name}: ${J({ was: was.at, now: m.at, w: [was.w, m.w], on: m.on })}`);
          assert.deepEqual({ on: m.on, sub: m.sub, marks: m.marks, chosen: m.chosen }, { on: "Select", ...want }, `${d.name}: the mark ${what} (${J(m)})`);
          if (Math.abs(m.at - was.at) <= 1) continue;
          jumped.push(`${d.name}, a mark ${what}: from ${was.at} to ${m.at}`);
          await s.app.run(`(${row}.scrollLeft = ${was.at}, true)`);
          await settled();
        }
      }
      assert.deepEqual(jumped, [], "at every size");
      await s.device(DEVICES.side);
    });

    await t.test("932×430: every line 44px, every face in it 32px, the last on one edge", async () => {
      const held = (lines, what) => {
        console.log(`# lines ${what} ${J(lines)}`);
        for (const [k, l] of Object.entries(lines)) {
          if (k !== "strip") near(l.h, 44, `${what}, ${k}: the line`);
          for (const h of l.faces) near(h, 32, `${what}, ${k}: a face (${J(l)})`);
        }
      };
      for (const kind of ["pptx", "xlsx", "docx", "pdf"]) {
        await s.open(kind);
        const lines = await s.lines();
        held(lines, kind);
        if (kind === "pptx") near(lines.deck.end, 14, "Present's end");
        if (kind === "xlsx") near(lines.formula.end, 14, "the formula's field's end");
      }
      await s.editPdf();
      held(await s.lines(), "pdf, edited");
      await s.open("pptx");
      const done = await s.waiting("pptx");
      const foot = await s.lines();
      held(foot, "a note waiting");
      near(foot.foot.end, 14, "Send's end");
      await s.find(QUERY.pptx);
      const find = await s.lines();
      held(find, "Find");
      near(find.bar.end, 14, "All's end");
      await s.closeFind();
      await done();
    });

    for (const mode of ["dark", "light"]) {
      await t.test(`932×430, ${mode}: where the keys are shows, and an empty field's word reads`, async () => {
        await s.device(DEVICES.side, mode);
        await s.open("docx");
        await s.find(QUERY.docx);
        const read = () => s.app.run(`(() => {
          const rgb = (c) => { const n = (c.match(/[\\d.]+/g) ?? []).map(Number); return c.startsWith("color(") ? n.slice(0, 3).map((v) => v * 255) : n.slice(0, 3); };
          const lum = (c) => { const [r, g, b] = c.map((v) => (v /= 255) <= 0.04045 ? v / 12.92 : ((v + 0.055) / 1.055) ** 2.4); return 0.2126 * r + 0.7152 * g + 0.0722 * b; };
          const q = (x) => document.querySelector(".dlv-mfind-top " + x), bg = (e) => rgb(getComputedStyle(e).backgroundColor), by = q(".dlv-mfind-by"), acts = [...document.querySelectorAll(".dlv-mfind-top .dlv-mfind-act")];
          const [hi, lo] = [lum(rgb(getComputedStyle(by, "::placeholder").color)), lum(bg(by))].sort((a, b) => b - a);
          return { find: bg(q(".dlv-mfind-field")), by: bg(by), one: bg(acts[0]), all: bg(acts[1]), word: (hi + 0.05) / (lo + 0.05), on: document.activeElement?.className ?? "" };
        })()`);
        const apart = (a, b) => Math.max(...a.map((v, i) => Math.abs(v - b[i])));
        let m = await read();
        console.log(`# keys ${mode} ${J(m)}`);
        assert.ok(apart(m.find, m.by) >= 6, `the field typed in is told from the other (${J(m)})`);
        assert.ok(m.word >= 4.5, `Replace with, empty: ${m.word.toFixed(2)}:1`);
        await s.app.run(`(document.querySelector(".dlv-mfind-top .dlv-mfind-by").focus(), true)`);
        m = await read();
        assert.ok(apart(m.by, m.find) >= 6, `and the other way about (${J(m)})`);
        await s.key("Tab", "Tab", 9);
        m = await read();
        assert.match(m.on, /dlv-mfind-act/, `Tab goes on to Replace (${J(m)})`);
        assert.ok(apart(m.one, m.all) >= 6, `Replace with the keys on it is told from All (${J(m)})`);
        await s.closeFind();
      });
    }

    await t.test("667×375: the Replace folds, and the keys unfold it", async () => {
      await s.device(DEVICES.low);
      await s.open("docx");
      const rest = await s.measure("docx");
      assert.equal(rest.shortWide, "true", J(rest));
      assert.equal(rest.bottom, null, J(rest));
      assert.ok(rest.overflowX <= 1 && !rest.past.length, J(rest));
      await s.find(QUERY.docx);
      let m = await s.measure("docx");
      console.log(`# folded ${J(m)}`);
      assert.ok(m.findInBar && m.onFile === 0 && m.overflowX <= 1, J(m));
      assert.ok(m.more, `the chevron (${J(m)})`);
      assert.equal(m.acts.length, 0, `Replace and All put away (${J(m)})`);
      assert.ok(m.field.w >= 250, `the field has the room (${J(m)})`);
      await s.press(`document.querySelector(".dlv-mfind-more")`);
      m = await s.measure("docx");
      console.log(`# unfolded ${J(m)}`);
      assert.ok(m.acts.length === 2 && m.replace.w >= 100 && m.overflowX <= 1 && !m.past.length, J(m));
      await s.press(`document.querySelector(".dlv-mfind-more")`);
      assert.equal((await s.measure("docx")).acts.length, 0, "folded again");
      await s.app.run(`(document.querySelector(".dlv-mfind-by").focus(), true)`);
      m = await s.measure("docx");
      assert.ok(m.acts.length === 2 && m.focus === "Replace with", `the keys in its field unfold it (${J(m)})`);
      // Right to left the bar is mirrored whole, All's face as far from its edge, and the count still reads `2 / 8`.
      await s.app.run(`(document.documentElement.dir = "rtl", true)`);
      await s.drawn();
      const rtl = await s.app.run(`(() => { const n = document.querySelector(".dlv-mfind-top .dlv-mfind-n"), t = document.createTreeWalker(n, NodeFilter.SHOW_TEXT), at = []; for (let x; (x = t.nextNode()); ) for (let i = 0; i < x.data.length; i++) if (/\\d/.test(x.data[i])) { const r = document.createRange(); r.setStart(x, i); r.setEnd(x, i + 1); at.push(r.getBoundingClientRect().left); } const all = [...document.querySelectorAll(".dlv-mfind-top .dlv-mfind-act")].at(-1); return { first: at[0], last: at.at(-1), all: all.getBoundingClientRect().left + parseFloat(getComputedStyle(all).borderLeftWidth) }; })()`);
      await s.app.run(`(document.documentElement.removeAttribute("dir"), true)`);
      assert.ok(rtl.first < rtl.last, `the count in its own order (${J(rtl)})`);
      near(rtl.all, 14, "All's face, right to left");
      await s.closeFind();
    });

    await t.test("667×375: folding the Replace with the keys in it gives them to Find", async () => {
      await s.open("docx");
      await s.find(QUERY.docx);
      await s.app.run(`(document.querySelector(".dlv-mfind-by").focus(), true)`);
      assert.equal((await s.measure("docx")).acts.length, 2, "unfolded");
      // `click()` moves no focus, as Safari's press on a button does not.
      await s.app.run(`(document.querySelector(".dlv-mfind-more").click(), true)`);
      const m = await s.measure("docx");
      assert.equal(m.acts.length, 0, `folded (${J(m)})`);
      assert.equal(m.focus, "Find", `the keys in the field that is left (${J(m)})`);
      await s.closeFind();
    });

    const inset = (v) => s.app.send("Emulation.setSafeAreaInsetsOverride", { insets: { left: v, leftMax: v, right: v, rightMax: v } });
    await t.test("on its side, an older revision or a proposal: the name can be read and nothing beside it is under a tool", async () => {
      await s.decks();
      const { docx, xlsx, deck, deckProposed } = s.w.files;
      const VIEWS = [
        ["docx, an older revision", "docx", docx.revs[0], { rev: "Rev 1 of 2", head: true, held: 4 }],
        ["xlsx, an older revision and a proposal", "xlsx", xlsx.revs[0], { rev: /^Rev 1 of \d$/, head: true, held: 5 }],
        ["xlsx, its proposal in view", "xlsx", xlsx.proposal, { rev: "Proposed rev 3", head: false, held: 3 }],
        ["xlsx, its head and a proposal", "xlsx", null, { rev: "Rev 2", head: false, held: 4 }],
        // A deck's few tools are no strip; its first is always the eye (every deck holds parts that are view only).
        ["pptx, an older revision", "deck", deck.revs[0], { rev: "Rev 1 of 2", head: true, held: 4, eye: true }],
        ["pptx, an older revision and a proposal", "deckProposed", deckProposed.revs[0], { rev: /^Rev 1 of \d$/, head: true, held: 5, eye: true }],
        ["pptx, its proposal in view", "deckProposed", deckProposed.proposal, { rev: "Proposed rev 3", head: false, held: 3, eye: true }],
        ["pptx, its head and a proposal", "deckProposed", null, { rev: "Rev 2", head: false, held: 4, eye: true }],
      ];
      const holds = (m, at, eye) => {
        assert.equal(m.shortWide, "true", at("short and wide"));
        assert.ok(!m.cut || m.title.w >= 90, at("the name whole, or 90px and more"));
        assert.ok(m.first && m.tools > 0, at("the tools in the bar"));
        const last = m.held.at(-1);
        assert.ok(last.r < m.first.l && last.r <= m.center.l, at("the last control ends before the first tool"));
        m.held.forEach((h, i) => i && assert.ok(h.l >= m.held[i - 1].r - 0.6, at(`${h.is} clear of ${m.held[i - 1].is}`)));
        for (const h of m.held) if (h.press) assert.ok(Math.min(h.w, h.h) >= 43.9, at(`${h.is} is a finger's`));
        assert.equal(m.revCut, false, at("the revision's words whole"));
        // Room to work in: two of the strip's own targets at the least, and the rest a scroll away.
        if (!eye) assert.ok(m.center.w >= 88, at("room for tools"));
        else assert.ok(m.eye && !m.eye.words && m.eye.scope === "partial" && m.eye.w <= 44.1 && m.eye.l >= m.center.l - 0.6 && m.eye.r <= m.center.r + 0.6 && /^Some parts view only/.test(m.eye.label), at("Some parts view only is its eye, whole, and named"));
        assert.ok(m.right.l >= m.center.r - 0.6 && m.right.r <= m.bar.r + 0.5 && m.overflowX <= 1, at("the file's actions whole, nothing sideways"));
      };
      try {
        for (const d of SIDES) {
          await inset(d.inset);
          await s.device(d);
          for (const [name, kind, rev, want] of VIEWS) {
            await s.open(kind);
            if (rev) {
              await s.app.run(`(__pill.go({ project: ${J(s.w.project)}, screen: { kind: "deliverable", id: ${J(s.w.files[kind].deliverable)}, rev: ${J(rev)} } }), true)`);
              await s.app.until(`/${want.head ? "Rev 1 of" : "Proposed"}/.test(document.querySelector(".dlv-rev")?.textContent ?? "") && !!document.querySelector(".dlv-bar-slot[data-slot=center] button")`, 20_000);
              await new Promise((r) => setTimeout(r, 1200));
              await s.drawn();
            }
            const m = await s.app.run(SLOT), at = (what) => `${d.name} · ${name}: ${what} (${J(m)})`;
            console.log(`# slot ${d.name} · ${name} ${J(m)}`);
            near(m.bar.w, d.width - 2 * d.inset, at("the notch's insets are kept"));
            holds(m, at, want.eye);
            assert.ok(typeof want.rev === "string" ? m.rev === want.rev : want.rev.test(m.rev), at("the revision said"));
            // (On the smallest, beside the way back to the head, the proposals' pill gives its room to the tools: Version history lists it.)
            const folds = want.head && want.held === 5 && m.bar.w <= 720;
            assert.equal(m.held.length, want.held - (folds ? 1 : 0), at("Close and the steps, the name, the revision, and what goes with it"));
            assert.deepEqual(m.head, want.head ? { label: m.head?.label, words: false } : null, at("Edit Rev H is its glyph"));
            if (want.head) assert.match(m.head.label, /Rev 2/, at("and its words its name"));
            if (rev) assert.deepEqual(m.save, { said: "Read-only", drawn: false }, at("the word at rest is read out, not drawn"));
            // A long name is cut, never under 90px, and still pushes nothing under a tool.
            await s.app.run(`((e) => { window.__stem = e.firstChild.data; e.firstChild.data = "Regional launch review, the second draft for the board ".repeat(4).trim(); return true; })(document.querySelector(".dlv-title-stem"))`);
            const long = await s.app.run(SLOT), said = (what) => `${d.name} · ${name}, a long name: ${what} (${J(long)})`;
            await s.app.run(`(document.querySelector(".dlv-title-stem").firstChild.data = window.__stem, true)`);
            assert.ok(long.cut && long.title.w >= 90, said("cut, and read"));
            holds(long, said, want.eye);
            // A word that needs the member is drawn, with the same room round it.
            if (!rev) {
              for (const [cls, word] of [["is-conflict", "Conflict"], ["is-error", "Save failed"]]) {
                await s.app.run(`((e) => { e.dataset.was = e.className; e.className = "dlv-save ${cls}"; e.append("${word}"); return true; })(document.querySelector(".dlv-save"))`);
                const w = await s.app.run(SLOT);
                await s.app.run(`((e) => { e.className = e.dataset.was; delete e.dataset.was; e.lastChild.remove(); return true; })(document.querySelector(".dlv-save"))`);
                const say = (what) => `${d.name} · ${name}, ${word}: ${what} (${J(w)})`;
                assert.equal(w.save.drawn, true, say("drawn"));
                holds(w, say, want.eye);
              }
            }
          }
        }
      } finally {
        await inset(0);
      }
    });

    const SMALL = { ...DEVICES.small, name: "640×360, no insets", inset: 0 };
    /**
     * `saveFailed` on `d`, on a file of its own, with nothing kept of the one before it (`forgetEdits`), whose edit would
     * hold the old file open and have it measured: so the file on the screen is held to be the new one.
     */
    const failOn = async (d, how) => {
      await s.forgetEdits();
      await s.device(d);
      const { deliverable, name } = await s.saveFailed(how);
      assert.ok((await s.app.run("location.hash")).includes(deliverable), `${d.name}: the new file is the one open`);
      return name;
    };

    await t.test("on its side, a save that failed with its Undo and Redo, a proposal and a long name: every one seen, and room for the tools", async () => {
      try {
        for (const d of [...SIDES, SMALL]) {
          await inset(d.inset);
          await failOn(d);
          const f = await s.app.run(FAILED), line = (what) => `${d.name}, the failed save's line: ${what} (${J(f)})`;
          console.log(`# notice ${d.name} ${J(f)}`);
          assert.ok(f && f.row.h <= 48.5, line("one row"));
          assert.ok(f.retry.h >= 43.9 && f.retry.w >= 43.9, line("Retry is a finger's"));
          near(f.face, 32, line("its face as tall as the bar's"));
          assert.ok(f.retry.l >= f.words.r && f.retry.t >= f.row.t - 0.6 && f.retry.b <= f.row.b + 0.6 && f.retry.r <= f.row.r, line("beside the words, in the row"));
          assert.ok(f.words.t >= f.row.t - 0.6 && f.words.b <= f.row.b + 0.6 && f.over <= 1, line("the words in it whole, nothing sideways"));
          for (const word of ["Save failed", "Conflict"]) {
            // (In a conflict Undo and Redo are gone, so its word beside them is the bar at its fullest.)
            if (word === "Conflict") await s.app.run(`((e) => { e.className = "dlv-save is-conflict"; e.textContent = "Conflict"; return true; })(document.querySelector(".dlv-save"))`);
            const m = await s.app.run(SLOT), at = (what) => `${d.name} · ${word}: ${what} (${J(m)})`;
            console.log(`# failed ${d.name} · ${word} ${J(m)}`);
            assert.equal(m.shortWide, "true", at("short and wide"));
            assert.deepEqual(m.history.map((h) => h.is), ["Undo", "Redo"], at("Undo and Redo in the bar"));
            assert.equal(m.held.length, 4, at("Back, the name, the revision and the proposal"));
            assert.equal(m.held.at(-1).is, "dlv-proposal-pill", at("the proposal's pill"));
            assert.deepEqual(m.save, { said: word, drawn: false }, at("the word read out: the line under the bar says it"));
            assert.ok(m.center.w >= 88, at("room for two tools"));
            assert.ok(m.cut && m.title.w >= 90, at("the name cut, and read"));
            assert.equal(m.revCut, false, at("the revision's words whole"));
            m.held.forEach((h, i) => i && assert.ok(h.l >= m.held[i - 1].r - 0.6, at(`${h.is} clear of ${m.held[i - 1].is}`)));
            assert.ok(m.held.at(-1).r <= m.center.l && m.held.at(-1).r < m.first.l, at("the pill ends before the first tool"));
            for (const h of [...m.held.filter((x) => x.press), ...m.history]) assert.ok(Math.min(h.w, h.h) >= 43.9, at(`${h.is} is a finger's`));
            assert.ok(m.history[1].l >= m.history[0].r - 0.6 && m.history[0].l >= m.center.r - 0.6, at("Undo and Redo clear of the tools and of each other"));
            assert.ok(m.right.l >= m.center.r - 0.6 && m.right.r <= m.bar.r + 0.5 && m.overflowX <= 1, at("the file's actions whole, nothing sideways"));
            // With no such line (an editor that draws none), the bar says it, whole and clear of what is beside it.
            assert.equal(await s.app.run(MARK(false)), 1, at("one line marked"));
            const b = await s.app.run(SLOT), bare = (what) => `${d.name} · ${word}, no line under the bar: ${what} (${J(b)})`;
            assert.equal(await s.app.run(MARK(true)), 1, bare("marked again"));
            assert.deepEqual([b.save, b.saveCut, b.held.length], [{ said: word, drawn: true }, false, 5], bare("the word drawn, whole"));
            b.held.forEach((h, i) => i && assert.ok(h.l >= b.held[i - 1].r - 0.6, bare(`${h.is} clear of ${b.held[i - 1].is}`)));
            assert.ok(b.held.at(-1).r <= b.center.l && b.overflowX <= 1, bare("before the tools, nothing sideways"));
          }
          // An upload's progress is drawn whatever the line says; on the smallest, Undo and Redo give way to it.
          await s.app.run(`((e) => { e.className = "dlv-save is-saving is-uploading"; e.textContent = "Uploading 100%"; return true; })(document.querySelector(".dlv-save"))`);
          const u = await s.app.run(SLOT), up = (what) => `${d.name} · an upload: ${what} (${J(u)})`;
          console.log(`# uploading ${d.name} ${J(u)}`);
          assert.deepEqual([u.save, u.saveCut], [{ said: "Uploading 100%", drawn: true }, false], up("drawn, whole"));
          assert.deepEqual(u.history.map((h) => h.is), d.width - 2 * d.inset <= 720 ? [] : ["Undo", "Redo"], up("Undo and Redo put away on the smallest"));
          assert.ok(u.held.some((h) => h.is === "dlv-proposal-pill"), up("the proposal's pill"));
          u.held.forEach((h, i) => i && assert.ok(h.l >= u.held[i - 1].r - 0.6, up(`${h.is} clear of ${u.held[i - 1].is}`)));
          assert.ok(u.held.at(-1).r <= u.center.l + 0.6 && u.right.l >= u.center.r - 0.6 && u.right.r <= u.bar.r + 0.5 && u.overflowX <= 1, up("clear of the tools, nothing sideways"));
        }
      } finally {
        await inset(0);
        await s.letGo(DEVICES.side);
      }
    });

    /** The failed save's line, left to right and right to left: `name` said whole, on lines inside it, clear of Retry. */
    const breaks = async (d, what, name) => {
      const out = [];
      for (const dir of ["ltr", "rtl"]) {
        await s.app.run(`(document.documentElement.dir = ${J(dir)}, true)`);
        await s.drawn();
        const m = await s.app.run(FAILED_WORDS), at = (words) => `${d.name}, ${what}, ${dir}, a name with no space: ${words} (${J(m)})`;
        console.log(`# unbroken ${d.name} ${what} ${dir} ${J(m)}`);
        assert.equal(m.dir, dir, at("the line reads that way"));
        assert.ok(m.says.includes(name), at("said whole"));
        assert.equal(m.over, 0, at("none of it behind Retry"));
        assert.ok(m.overflowX <= 1, at("nothing sideways"));
        assert.ok(m.l >= -0.6 && m.r >= -0.6 && m.t >= -0.6 && m.b >= -0.6, at("all of it in the line"));
        assert.ok(m.retry.inRow && (!d.touch || (m.retry.h >= 43.9 && m.retry.w >= 43.9)), at("Retry in it too, a finger's under a finger"));
        out.push(m);
      }
      return out;
    };

    await t.test("on its side, an edit refused after a failed save: its words and the failure's on three lines, clear of the row's edges", async () => {
      try {
        await failOn(SMALL);
        await s.app.run(`([...document.querySelectorAll(${J(`${MAIN} .dlv-sheet-foot [role=tab]`)})].find((e) => e.textContent.trim() === "Headcount").click(), true)`);
        await s.app.until(`document.querySelector(${J(`${MAIN} .dlv-grid td[data-cell="0:0"]`)})?.textContent.trim() === "Team"`, 10_000);
        // A sheet just opened has no cell chosen, and Sort waits for one.
        await s.press(`document.querySelector(${J(`${MAIN} .dlv-grid td[data-cell="1:1"]`)})`);
        const sort = `document.querySelector(${J(`${MAIN} [aria-label="Sort A to Z"]:not(:disabled)`)})`;
        await s.app.until(`!!${sort}`, 10_000);
        await s.app.run(`(${sort}.click(), true)`);
        await s.app.until(`/^Rows formatted differently/.test((${FAILED_WORDS})?.says ?? "")`, 10_000);
        for (const dir of ["ltr", "rtl"]) {
          await s.app.run(`(document.documentElement.dir = ${J(dir)}, true)`);
          await s.drawn();
          const m = await s.app.run(FAILED_WORDS), at = (what) => `${SMALL.name}, ${dir}, refused after a failed save: ${what} (${J(m)})`;
          console.log(`# refused ${SMALL.name} ${dir} ${J(m)}`);
          assert.ok(m.dir === dir && m.lines >= 3 && / Couldn't upload .+\.xlsx\. Your edits are kept here\.$/.test(m.says), at("both said, on three lines or more"));
          assert.ok(m.t >= 4.4 && m.b >= 4.4 && Math.abs(m.t - m.b) <= 1.6, at("as far from the row's top as from its rule"));
          assert.ok(m.row.h <= 63.6 && m.over === 0 && m.overflowX <= 1, at("no taller than its three lines, none of them behind Retry"));
          assert.ok(m.retry.inRow && m.retry.h >= 43.9 && m.retry.w >= 43.9, at("Retry a finger's, in the row"));
        }
      } finally {
        await s.letGo(DEVICES.side);
      }
    });

    await t.test("on its side, a save that failed on a name with no space in it: the name breaks, and none of it is behind Retry", async () => {
      try {
        for (const d of [SMALL, DEVICES.low]) {
          const name = await failOn(d, { long: true });
          assert.equal(name.length, 96);
          for (const m of await breaks(d, "sheet", name)) assert.ok(m.lines > 1, `${d.name}: on more lines than one (${J(m)})`);
        }
      } finally {
        await s.letGo(DEVICES.side);
      }
    });

    await t.test("held upright, on a tablet and on a desktop, the same name in a workbook's, Markdown's and a PDF's failed save: it breaks inside the line", async () => {
      try {
        for (const d of [DEVICES.phone, DEVICES.upright, DEVICES.desk]) {
          for (const kind of ["sheet", "md", "pdf"]) {
            const name = await failOn(d, { kind, long: true });
            for (const m of await breaks(d, kind, name)) if (d === DEVICES.phone) assert.ok(m.lines > 1, `${d.name}, ${kind}: on more lines than one (${J(m)})`);
          }
        }
      } finally {
        await s.letGo(DEVICES.side);
      }
    });

    await t.test("Close stands on the gutter at the bar's start, left to right and right to left, and no trail beside it", async () => {
      for (const d of [DEVICES.phone, DEVICES.upright, DEVICES.desk]) {
        await s.device(d);
        await s.open("md");
        try {
          for (const dir of ["ltr", "rtl"]) {
            await s.app.run(`(document.documentElement.dir = ${J(dir)}, true)`);
            await s.drawn();
            const m = await s.app.run(`(() => { const bar = document.querySelector(".dlv-bar"), b = bar.getBoundingClientRect(), g = bar.querySelector(".dlv-close .ic").getBoundingClientRect(), t = bar.querySelector(".dlv-title").getBoundingClientRect(), rtl = getComputedStyle(bar).direction === "rtl"; return { trail: bar.querySelectorAll(".u-cr").length, first: !bar.querySelector(".dlv-sb-toggle")?.getClientRects().length, inset: Math.round(rtl ? b.right - g.right : g.left - b.left), before: rtl ? g.left >= t.right : g.right <= t.left }; })()`);
            console.log(`# close ${d.name} ${dir} ${J(m)}`);
            assert.ok(m.trail === 0 && m.before && (!m.first || (m.inset >= 14 && m.inset <= 18)), `${d.name}, ${dir}: ${J(m)}`);
          }
        } finally {
          await s.app.run(`(document.documentElement.removeAttribute("dir"), true)`);
        }
      }
      await s.device(DEVICES.side);
    });

    await t.test("on its side, a failed save's Retry ends on the edge the formula's field does, left to right and right to left", async () => {
      try {
        for (const d of [SMALL, { ...DEVICES.low, inset: 0 }, SIDES[0]]) {
          await inset(d.inset);
          await failOn(d);
          for (const dir of ["ltr", "rtl"]) {
            await s.app.run(`(document.documentElement.dir = ${J(dir)}, true)`);
            await s.drawn();
            const m = await s.app.run(`(() => {
              const n = document.querySelector(".dlv-office-failed"), retry = n.querySelector(".dlv-retry"), row = n.getBoundingClientRect(), b = retry.getBoundingClientRect(), surface = document.querySelector("section.dlv:not([data-placement=inline])");
              // How far a face (a finger's clear edge left out) ends from the row's end, whichever side that is.
              const end = (e) => { const x = e.getBoundingClientRect(), c = getComputedStyle(e), clear = (v) => (c.backgroundClip === "padding-box" ? parseFloat(v) || 0 : 0); return ${J(dir)} === "rtl" ? x.left + clear(c.borderLeftWidth) - row.left : row.right - x.right + clear(c.borderRightWidth); };
              const c = getComputedStyle(retry);
              return { dir: getComputedStyle(n).direction, retry: end(retry), formula: end(document.querySelector(".dlv-formula input")), target: { w: b.width, h: b.height, inRow: b.left >= row.left - 0.6 && b.right <= row.right + 0.6 }, face: b.height - parseFloat(c.borderTopWidth) - parseFloat(c.borderBottomWidth), row: { l: row.left, r: row.right },
                overflowX: Math.max(document.documentElement.scrollWidth - innerWidth, surface.scrollWidth - surface.clientWidth, n.scrollWidth - n.clientWidth) };
            })()`), at = (what) => `${d.name}, ${dir}, Retry: ${what} (${J(m)})`;
            console.log(`# retry ${d.name} ${dir} ${J(m)}`);
            assert.equal(m.dir, dir, at("the line reads that way"));
            near(m.retry, 14, at("its face from the edge"));
            near(m.retry, m.formula, at("as the formula's field's"));
            near(m.face, 32, at("its face"));
            assert.ok(m.target.w >= 43.9 && m.target.h >= 43.9 && m.target.inRow, at("a finger's target, in the row"));
            assert.ok(m.overflowX <= 1, at("nothing sideways"));
          }
        }
      } finally {
        await inset(0);
        await s.letGo(DEVICES.side);
      }
    });

    await t.test("on its side, a save that failed on a file with one revision: its plain Rev 1 stands clear of the name, and of the word where the bar says it", async () => {
      try {
        for (const d of [DEVICES.low, DEVICES.small]) {
          await failOn(d, { one: true });
          for (const word of ["Save failed", "Conflict"]) {
            if (word === "Conflict") await s.app.run(`((e) => { e.className = "dlv-save is-conflict"; e.textContent = "Conflict"; return true; })(document.querySelector(".dlv-save"))`);
            const m = await s.app.run(SLOT), at = (what) => `${d.name} · one revision, ${word}: ${what} (${J(m)})`;
            console.log(`# one ${d.name} · ${word} ${J(m)}`);
            assert.equal(m.rev, "Rev 1", at("the revision said"));
            assert.equal(m.held.length, 3, at("Back, the name and the revision"));
            const [, title, rev] = m.held;
            assert.deepEqual([rev.is, rev.press], ["dlv-rev", false], at("a plain chip, no button"));
            assert.ok(rev.l - title.r >= 7.9, at("8px from the name to the chip"));
            assert.deepEqual(m.save, { said: word, drawn: false }, at("the word read out: the line under the bar says it"));
            assert.ok(m.cut && m.title.w >= 90 && !m.revCut, at("the name read, the rest whole"));
            assert.ok(m.center.w >= 88, at("room for two tools"));
            assert.equal(await s.app.run(MARK(false)), 1, at("one line marked"));
            const b = await s.app.run(SLOT), said = b.held.at(-1), bare = (what) => `${d.name} · one revision, ${word}, no line under the bar: ${what} (${J(b)})`;
            await s.app.run(MARK(true));
            assert.deepEqual([b.save, b.saveCut, b.held.length], [{ said: word, drawn: true }, false, 4], bare("the word drawn, whole"));
            assert.ok(said.l - b.held.at(-2).r >= 7.9, bare("8px from the chip to the word"));
            assert.ok(said.r <= b.center.l && b.overflowX <= 1, bare("before the tools, nothing sideways"));
            assert.ok(rev.r <= m.center.l && rev.r < m.first.l && m.right.l >= m.center.r - 0.6 && m.right.r <= m.bar.r + 0.5 && m.overflowX <= 1, at("nothing under a tool, nothing sideways"));
          }
        }
      } finally {
        await s.letGo(DEVICES.side);
      }
    });

    await t.test("on its side, a signed deck: View only says so in words, whole, and opens why", async () => {
      await s.decks();
      try {
        for (const d of [...SIDES, SMALL]) {
          await inset(d.inset);
          await s.device(d);
          await s.open("signed");
          for (const long of [false, true]) {
            if (long) await s.app.run(`((e) => { e.firstChild.data = "Regional launch review, the second draft for the board ".repeat(4).trim(); return true; })(document.querySelector(".dlv-title-stem"))`);
            const m = await s.app.run(SLOT), at = (what) => `${d.name}, ${long ? "a long name" : "its own name"}: ${what} (${J(m)})`;
            console.log(`# signed ${d.name} ${long ? "long" : "short"} ${J(m)}`);
            assert.equal(m.shortWide, "true", at("short and wide"));
            assert.ok(m.eye && m.eye.scope === "whole" && /^View only/.test(m.eye.label), at("the file as a whole"));
            assert.equal(m.eye.words, true, at("in words"));
            assert.ok(m.eye.l >= m.center.l - 0.6 && m.eye.r <= m.center.r + 0.6 && m.eye.h >= 43.9, at("whole, a finger's"));
            assert.ok(!m.cut || m.title.w >= 90, at("the name whole, or 90px and more"));
            m.held.forEach((h, i) => i && assert.ok(h.l >= m.held[i - 1].r - 0.6, at(`${h.is} clear of ${m.held[i - 1].is}`)));
            assert.ok(m.held.at(-1).r <= m.eye.l + 0.6 && m.right.l >= m.eye.r - 0.6 && m.right.r <= m.bar.r + 0.5 && m.overflowX <= 1, at("clear of what is beside it, nothing sideways"));
          }
          await s.press(`document.querySelector(".dlv-bar .dlv-cap-pill")`);
          await s.app.until(`!!document.querySelector(".dlv-cap-pop")?.getClientRects().length`, 5_000);
          await new Promise((r) => setTimeout(r, 400));
          const p = await s.app.run(`(() => { const e = document.querySelector(".dlv-cap-pop"), b = e.getBoundingClientRect(); return { head: e.querySelector(".dlv-cap-head").textContent.trim(), why: e.querySelector(".dlv-cap-lead").textContent.trim(), kept: e.querySelector(".dlv-cap-list")?.textContent ?? "", counts: [...e.querySelectorAll(".dlv-cap-n")].map((n) => { const r = document.createRange(); r.selectNodeContents(n.parentElement); r.setEndBefore(n); const w = [...r.getClientRects()].at(-1), c = n.getBoundingClientRect(); return { says: n.textContent.trim(), down: c.top - w.top, on: c.left - w.right }; }), l: b.left, t: b.top, r: b.right, b: b.bottom }; })()`);
          assert.equal(p.head, "View only", J(p));
          assert.equal(p.why, "This file is protected, so it opens read-only.", J(p));
          assert.match(p.kept, /Signed: editing would invalidate the signature/, `and what protects it (${J(p)})`);
          assert.ok(p.counts.length > 0 && p.counts.every((c) => /^\(\d+\)$/.test(c.says) && Math.abs(c.down) <= 2 && c.on >= -0.6 && c.on < 12), `${d.name}: how many, on its label's own line (${J(p.counts)})`);
          assert.ok(p.l >= 0 && p.t >= 0 && p.r <= d.width + 0.5 && p.b <= d.height + 0.5, `${d.name}: on the screen (${J(p)})`);
          await s.key("Escape", "Escape", 27);
          await s.app.until(`!document.querySelector(".dlv-cap-pop")?.getClientRects().length`, 5_000);
        }
      } finally {
        await inset(0);
      }
    });

    await t.test("Slides' tools fade at an end with more past it, left to right and right to left, and their band never does", async () => {
      const ROW = `document.querySelector(".dlv-office-deck .dlv-office-tools")`;
      const held = (f, at) => {
        assert.deepEqual([f.scrolled, f.more], [f.at > 1, f.run - f.at > 1], at("the ends marked as they are"));
        assert.equal(f.mask.includes("32px"), f.more, at("the far end's fade"));
        assert.equal(f.mask.includes("24px"), f.scrolled, at("the near end's"));
        assert.equal(f.bandMask, "none", at("the band is never masked"));
        assert.ok(f.bandGround === f.panel && f.ground === "rgba(0, 0, 0, 0)", at("the panel is the band's, the row has none"));
        assert.ok(f.band.l <= f.row.l && f.band.r >= f.row.r && f.band.t <= f.row.t && f.band.b >= f.row.b, at("and stands behind all of it"));
      };
      for (const d of [DEVICES.low, DEVICES.small]) {
        await s.device(d);
        await s.open("pptx");
        try {
          for (const dir of ["ltr", "rtl"]) {
            if (dir === "rtl") await s.app.run(`(document.documentElement.dir = "rtl", true)`);
            for (const [where, to] of [["at rest", 0], ["part way", 0.5], ["at its end", 1]]) {
              await s.slideTools(to);
              const f = await s.fade(), at = (what) => `${d.name}, ${dir}, ${where}: ${what} (${J(f)})`;
              console.log(`# fade ${d.name} ${dir} ${where} ${J(f)}`);
              assert.ok(f.run > 40, at("more tools than room"));
              assert.deepEqual([f.scrolled, f.more], [to > 0, to < 1], at("which ends have more"));
              assert.match(f.mask, dir === "rtl" ? /to left/ : /to right/, at("mirrored with the page"));
              held(f, at);
            }
            const film = await s.app.run(FILM), strip = (what) => `${d.name}, ${dir}, the strip of slides: ${what} (${J(film)})`;
            console.log(`# film ${d.name} ${dir} ${J(film)}`);
            assert.equal(film.as, "grid", strip("beside the slide"));
            assert.ok(film.over <= 0, strip("nothing sideways, so no bar at its foot"));
            assert.ok(film.ring >= 8, strip("the ring round the slide in view is clear of the scrollbar"));
            assert.deepEqual(film.line, { start: 26, end: 4 }, strip("a dragged slide's line under the pictures, past the numbers"));
            // A tool the keys take is brought in clear of the fade, first to last and back.
            await s.slideTools(0);
            const under = await s.app.run(`(() => {
              const row = ${ROW}, rtl = getComputedStyle(row).direction === "rtl", out = [], all = [...row.querySelectorAll("button:not(:disabled)")].filter((b) => b.getClientRects().length);
              for (const b of [...all, ...all.toReversed()]) {
                b.focus();
                const r = row.getBoundingClientRect(), t = b.getBoundingClientRect(), run = row.scrollWidth - row.clientWidth, at = Math.abs(row.scrollLeft);
                const near = at > 1 ? 24 : 0, far = run - at > 1 ? 32 : 0, start = rtl ? r.right - t.right : t.left - r.left, end = rtl ? t.left - r.left : r.right - t.right;
                if (start < near - 1 || end < far - 1) out.push([b.getAttribute("aria-label") ?? b.textContent.trim(), start, end]);
              }
              document.activeElement.blur();
              return { of: all.length, out };
            })()`);
            assert.ok(under.of > 3, J(under));
            assert.deepEqual(under.out, [], `${d.name}, ${dir}: every tool the keys take is clear of the fades`);
          }
        } finally {
          await s.app.run(`(document.documentElement.removeAttribute("dir"), true)`);
        }
      }
      // Where every tool fits, nothing fades: a phone on its longer side, a desktop.
      for (const d of [DEVICES.side, DEVICES.desk]) {
        await s.device(d);
        await s.open("pptx");
        const f = await s.fade();
        console.log(`# fade ${d.name} ${J(f)}`);
        held(f, (what) => `${d.name}: ${what} (${J(f)})`);
      }
      await s.device(DEVICES.side);
    });

    await t.test("New slide's rule stands between its + and its chevron, left to right and right to left", async () => {
      for (const d of [DEVICES.low, DEVICES.small, DEVICES.phone, DEVICES.upright, DEVICES.desk]) {
        await s.device(d);
        await s.open("pptx");
        try {
          for (const dir of ["ltr", "rtl"]) {
            await s.app.run(`(document.documentElement.dir = ${J(dir)}, true)`);
            await s.drawn();
            const m = await s.app.run(`(() => { const [add, menu] = ["add", "menu"].map((k) => document.querySelector(".dlv-sp-new-" + k)), box = (e) => { const b = e.getBoundingClientRect(); return { l: b.left, r: b.right }; }; return { add: box(add), menu: box(menu), rule: getComputedStyle(menu).boxShadow }; })()`), at = (what) => `${d.name}, ${dir}, New slide: ${what} (${J(m)})`;
            console.log(`# new slide ${d.name} ${dir} ${J(m)}`);
            // An inset shadow set off by 1px is drawn on the left edge, by -1px on the right: the one the + is on.
            const [side, x] = dir === "rtl" ? ["r", "-1px"] : ["l", "1px"];
            near(m.menu[side], m.add[side === "r" ? "l" : "r"], at("the chevron beside the +"));
            assert.match(m.rule, new RegExp(`(?:^|[ )])${x} 0px 0px 0px inset$`), at("one rule, on the edge they share"));
          }
        } finally {
          await s.app.run(`(document.documentElement.removeAttribute("dir"), true)`);
        }
      }
      await s.device(DEVICES.side);
    });

    await t.test("932×430: a deck's eye opens its list, its words at the head", async () => {
      await s.device(DEVICES.side);
      await s.open("pptx");
      await s.press(`document.querySelector(".dlv-bar .dlv-cap-pill")`);
      await s.app.until(`!!document.querySelector(".dlv-cap-pop")?.getClientRects().length`, 5_000);
      await new Promise((r) => setTimeout(r, 400));
      const p = await s.app.run(`(() => { const e = document.querySelector(".dlv-cap-pop"), b = e.getBoundingClientRect(); return { head: e.querySelector(".dlv-cap-head").textContent.trim(), kept: e.querySelectorAll("li").length, l: b.left, t: b.top, r: b.right, b: b.bottom }; })()`);
      assert.ok(p.head === "Some parts view only" && p.kept > 0 && p.l >= 0 && p.t >= 0 && p.r <= 932.5 && p.b <= 430.5, J(p));
      await s.key("Escape", "Escape", 27);
      await s.app.until(`!document.querySelector(".dlv-cap-pop")?.getClientRects().length`, 5_000);
    });

    await t.test("turned with a text's, code's or PDF's Find open: the same field, the keys in it, Escape", async () => {
      const field = `(() => { const f = document.querySelector(".dlv-find-input"), a = document.activeElement; return { same: !!f && f === window.__field, on: a === f, value: f?.value ?? null, at: f?.getBoundingClientRect().top ?? null, name: document.querySelector(".dlv-title")?.getBoundingClientRect().bottom ?? 0 }; })()`;
      for (const [from, to] of [[DEVICES.side, DEVICES.phone], [DEVICES.phone, DEVICES.side]]) {
        await s.device(from);
        for (const kind of ["md", "ts", "pdf"]) {
          await s.open(kind);
          await s.find(QUERY[kind]);
          await s.app.run(`(window.__field = document.activeElement, true)`);
          for (const d of [to, from, to]) {
            await s.turn(d);
            const f = await s.app.run(field), m = await s.measure(kind), at = (what) => `${from.name} to ${d.name} · ${kind}: ${what} (${J(f)}, ${J(m)})`;
            assert.ok(f.same && f.on, at("the field the keys were in, and still are"));
            assert.equal(f.value, QUERY[kind], at("its words kept"));
            assert.equal(m.finds, 1, at("one Find"));
            assert.match(m.count, /\d/, at("its count kept"));
            assert.ok(m.overflowX <= 1 && !m.past.length && m.onFile === 0, at("in its place, over none of the file"));
            if (d === DEVICES.phone) assert.ok((kind === "pdf" || m.bottom) && f.name > 0 && f.at >= f.name, at("a line under the name, the tools at the foot (a PDF only read has none)"));
            else assert.ok(!m.bottom && f.name === 0 && m.bar.h <= 45.5, at("the bar whole"));
          }
          await s.key("Escape", "Escape", 27);
          await s.app.until(`!document.querySelector(".dlv-find-input")`, 5_000);
          await s.drawn();
          assert.notEqual((await s.measure(kind)).focus, "body", `${kind}: the keys never left on the body`);
        }
      }
      await s.device(DEVICES.side);
    });

    await t.test("turned upright and back with Find open", async () => {
      await s.device(DEVICES.side);
      await s.open("docx");
      await s.find(QUERY.docx);
      await s.turn(DEVICES.phone);
      let m = await s.measure("docx");
      console.log(`# turned upright ${J(m)}`);
      assert.ok(m.findInBar && m.finds === 1 && m.footReplace && !m.replace && m.overflowX <= 1, J(m));
      await s.turn(DEVICES.side);
      m = await s.measure("docx");
      assert.ok(m.findInBar && m.finds === 1 && !m.footReplace && m.replace && m.overflowX <= 1, J(m));
      await s.closeFind();
      m = await s.measure("docx");
      assert.ok(!m.bottom && m.tools > 0, `the tools back in the bar (${J(m)})`);
    });

    await t.test("390×844: a phone held upright is as it was", async () => {
      await s.device(DEVICES.phone);
      for (const kind of ["pptx", "docx", "xlsx", "md"]) {
        await s.open(kind);
        const was = await s.measure(kind);
        const at = (m, what) => `390×844 · ${kind}: ${what} (${J(m)})`;
        assert.equal(was.shortWide, null, at(was, "not short"));
        assert.ok(was.bottom, at(was, "the tools at the foot"));
        assert.equal(was.tools, 0, at(was, "none in the bar"));
        near(was.bar.h, 51, at(was, "the bar as tall as it was"));
        await s.find(QUERY[kind]);
        const m = await s.measure(kind);
        console.log(`# upright ${kind} ${J(m)}`);
        assert.equal(m.onFile, 0, at(m, "0px over the file"));
        if (OFFICE.has(kind)) {
          assert.ok(m.findInBar, at(m, "Find in the bar"));
          assert.ok(m.footReplace, at(m, "the Replace row at the foot"));
          assert.ok(!m.replace && !m.more, at(m, "and none in the bar"));
        } else {
          // The bar's own second line, 52px with its rule, under the name's: as tall as the row it was.
          assert.ok(m.bottom && m.field.t >= m.title.b, at(m, "the surface's Find under the name, the tools at the foot"));
          near(m.bar.h, was.bar.h + 52, at(m, "one line more"));
        }
        await s.closeFind();
      }
    });

    await t.test("1194×834, a tablet on its side: no short surface, its Find where it was", async () => {
      await s.device(DEVICES.tablet);
      await s.open("docx");
      await s.find(QUERY.docx);
      const m = await s.measure("docx");
      assert.equal(m.shortWide, null, J(m));
      assert.equal(m.findInBar, false, J(m));
      await s.closeFind();
    });

    await t.test("1280×380 with a mouse, Expanded: Find is the bar, and Escape gives the keys back", async () => {
      await s.device(DEVICES.split);
      for (const kind of ["docx", "md"]) {
        await s.open(kind);
        const was = await s.measure(kind);
        assert.equal(was.placement, "fullpage", J(was));
        assert.equal(was.shortWide, "true", J(was));
        await s.press(`document.querySelector(".dlv-find-btn")`);
        await s.app.until(`!!document.querySelector(".dlv-bar-find input")`, 5_000);
        await s.app.send("Input.insertText", { text: QUERY[kind] });
        await new Promise((r) => setTimeout(r, 600));
        const m = await s.measure(kind);
        console.log(`# split ${kind} ${J(m)}`);
        assert.ok(m.findInBar && m.finds === 1 && m.onFile === 0 && m.overflowX <= 1 && !m.past.length, J(m));
        near(m.bar.h, was.bar.h, "the bar as tall as it was");
        near(m.body.t, was.body.t, "the file where it was");
        await s.closeFind();
        const after = await s.measure(kind);
        assert.equal(after.focus, "Find in file", `the keys back on the bar's Find (${J(after)})`);
      }
    });
  } finally {
    await s.close();
  }
});
