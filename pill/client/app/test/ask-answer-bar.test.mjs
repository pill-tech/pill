// The open ask's answer bar runs its pane end to end and keeps a compact foot (owner, 23 Dec 2026: "reduce spacing here
// and try filling that answer box end to end horizontally"), and so do a secret's own bar and a notice's foot: beside the
// Inbox's list and on a page of its own, on an iPad, a desktop and a phone, in Dark and in Light. The bar's sides and foot
// are the pane's own, its buttons stand in the middle of the page's 752px column and never run past it, what Always grants
// has the bar's foot under it and nothing stacked on that, and nothing scrolls sideways. The column is in the middle of its
// pane, beside the list too, so the bar is even on both sides. All of it holds with a scrollbar that is always shown (a
// long ask, a long secret, a long notice), and an ask on its way out keeps the column and the bar it had.
//
//   CHROME=… node --test test/ask-answer-bar.test.mjs          (needs dist/ and the hub, as browser.mjs does)

import { test } from "node:test";
import assert from "node:assert/strict";
import { openApp } from "./browser.mjs";
import { BAR, CELLS, NOTICE_BAR, SECRET_BAR, SHOWN, dismissed, measure, openAsk, paneOf, scrollTo, seed, setCell } from "./ask-answer-bar-lib.mjs";
import { UUX_EXPR } from "./layout-lint.mjs";

const J = JSON.stringify;
const near = (a, b, by = 1) => Math.abs(a - b) <= by;
/** Every line of its buttons in the middle of the page's column, and all it holds inside that column. */
const middle = (m) => m.mid.length > 0 && m.mid.every((x) => near(x, m.col)) && m.first >= m.body.l - 1 && m.last <= m.body.r + 1;

/** A notice's foot with a reply line in it: the line from the column's start, its actions to the column's end. */
const filled = (m) => near(m.line.l, m.body.l) && near(m.last, m.body.r) && m.first >= m.body.l - 1;
const placed = (m) => (m.line ? filled(m) : middle(m));

/** The quiet words in a bar (Answer in words, or the way back): their ink, the line under them, and their box's distance from the button before them (over them, on a row of their own). */
const WORDS = (id, q) => `(() => {
  const e = [...${paneOf(id)}.querySelectorAll(${J(q)})].find((x) => x.getClientRects().length), s = getComputedStyle(e), r = e.getBoundingClientRect();
  const on = [...e.closest('.akb, .um-secret-bar').querySelectorAll('.btn, .u-btn')].filter((b) => b.getClientRects().length).map((b) => b.getBoundingClientRect());
  const beside = on.filter((b) => b.bottom > r.top && b.top < r.bottom);
  return { ink: s.color, line: s.textDecorationLine, gap: beside.length ? r.left - Math.max(...beside.map((b) => b.right)) : r.top - Math.max(...on.map((b) => b.bottom)) };
})()`;

for (const cell of CELLS) {
  test(`the foot of an ask and a notice end to end across its pane, its buttons in the middle of the column: ${cell.name} ${cell.width}x${cell.height}`, { skip: !process.env.CHROME && "needs CHROME and a built pill-hub" }, async (t) => {
    const app = await openApp({ width: cell.width, height: cell.height, hover: !cell.finger, signal: t.signal });
    try {
      const s = seed(app.hub);
      for (const mode of ["ink", "paper"]) {
        await setCell(app, cell, mode);
        const foot = Math.max(12, cell.safe);
        for (const which of ["always", "tall", "multi", "notice"]) {
          const bar = which === "notice" ? NOTICE_BAR : BAR;
          await openAsk(app, cell, s, s[which]);
          for (const end of [false, true]) {
            await scrollTo(app, s[which], end);
            const m = await measure(app, s[which], bar);
            const at = `${cell.name} ${mode} ${which} ${end ? "end" : "top"}: ${J(m)}`;
            console.log(`measure ${at}`);
            assert.ok(near(m.bar.l, m.pane.l) && near(m.bar.r, m.pane.r), `the bar's sides are the pane's: ${at}`);
            // The phone's bar ends the ask; the others are docked, on the foot wherever the page is scrolled.
            assert.equal(m.position, cell.phone && which !== "notice" ? "static" : "sticky", at);
            if (!cell.phone || end) assert.ok(near(m.bar.b, m.pane.b), `the bar's foot is the pane's: ${at}`);
            if (!cell.phone || end) assert.deepEqual(m.corners, [true, true], `square to the window's corners: ${at}`);
            assert.ok(placed(m), `its buttons in the middle of the column (a reply line and its actions, from end to end), nothing past it: ${at}`);
            assert.ok(m.body.r - m.body.l <= 753, `the column 752px at most: ${at}`);
            if (m.title) assert.ok(near(m.body.l, m.title.l), `the words where the title starts: ${at}`);
            assert.ok(near(m.col, (m.pane.l + m.pane.r) / 2) && m.body.l - m.pane.l >= 15, `the column in the middle of its pane, 16px in or more: ${at}`);
            assert.ok(m.over <= 0 && m.page <= 0, `nothing runs sideways: ${at}`);
            assert.deepEqual([m.padT, m.padB], [10, foot], `10px over, 12px or the safe area under: ${at}`);
            if (!cell.phone) assert.equal(m.radius, "0px", at);
            if (which === "always") assert.ok(m.under !== null && near(m.under, foot), `the bar's foot alone under what Always grants: ${at}`);
            // The comment is an icon under 700px of column, a field from there: as it was, whatever the bar's own width.
            if (which === "always" || which === "tall") assert.equal(m.folded, m.body.r - m.body.l < 700, `the comment's fold follows the column: ${at}`);
            if (!cell.phone) {
              const said = (await app.run(UUX_EXPR)).filter((f) => f.rule === "uux-edge-clearance");
              assert.deepEqual(said, [], `the lint: ${at}`);
            }
          }
          if (which === "tall") assert.ok((await measure(app, s.tall)).scrolls, `${cell.name}: the tall ask scrolls`);
        }
        // A secret's own bar is the same bar, though it is drawn inside its question: from one ask to the next neither the
        // bar nor the middle of its buttons moves. In words too, whose field is a step off the bar in Light as in Dark.
        await openAsk(app, cell, s, s.always);
        const asked = await app.run(WORDS(s.always, ".akb-acts > .lk"));
        await openAsk(app, cell, s, s.secret, SECRET_BAR);
        for (const words of [false, true]) {
          if (words) {
            await app.run(`[...${paneOf(s.secret)}.querySelectorAll('.um-secret-bar button, .um-secret-lks button')].find((b) => /in words/i.test(b.textContent)).click()`);
            await app.until(`!!${paneOf(s.secret)}.querySelector('.um-secret-bar textarea')`, 10_000);
          }
          await scrollTo(app, s.secret, true);
          const m = await measure(app, s.secret, SECRET_BAR);
          const at = `${cell.name} ${mode} the secret's bar${words ? ", in words" : ""}: ${J(m)}`;
          assert.ok(near(m.bar.l, m.pane.l) && near(m.bar.r, m.pane.r) && near(m.bar.b, m.pane.b), `the pane's sides and foot: ${at}`);
          assert.ok(middle(m), `its buttons in the middle of the column: ${at}`);
          assert.ok(m.over <= 0 && m.page <= 0, `nothing runs sideways: ${at}`);
          assert.deepEqual([m.padT, m.padB], [10, foot], at);
          if (!cell.phone) assert.equal(m.radius, "0px", at);
          // The words beside its button read as the ask's do: the same ink, no line under them, as far from the button.
          const quiet = await app.run(WORDS(s.secret, ".um-secret-lk"));
          assert.deepEqual([quiet.ink, quiet.line], [asked.ink, asked.line], `the bar's words as an ask's: ${J({ quiet, asked })}: ${at}`);
          assert.ok(near(quiet.gap, asked.gap, 0.5), `as far from the button: ${J({ quiet, asked })}: ${at}`);
          if (words) {
            const [bar, field] = await app.run(`['.um-secret-bar', '.um-secret-bar textarea'].map((q) => getComputedStyle(${paneOf(s.secret)}.querySelector(q)).backgroundColor)`);
            assert.notEqual(field, bar, `the words' field is seen on its bar: ${at}`);
          }
        }
        if (cell.phone) {
          // Answer in words on a row of its own: a finger's 44px, clear of the buttons over it, no looser than 16px.
          await openAsk(app, cell, s, s.always);
          await scrollTo(app, s.always, true);
          const g = await app.run(`(() => { const b = ${paneOf(s.always)}.querySelector('.akb'), r = (e) => e.getBoundingClientRect(), k = r(b.querySelector('.akb-acts > .lk')), a = r(b.querySelector('.ask-alw')), low = Math.max(...[...b.querySelectorAll('.akb-acts > .btn')].map((e) => r(e).bottom)); return { h: k.height, over: k.top - low, under: a.top - k.bottom }; })()`);
          assert.ok(g.h >= 44 && near(g.over, 4, 0.5) && near(g.under, 4, 0.5), `${cell.name} ${mode}: Answer in words ${J(g)}`);
        }
      }
      // An ask, a secret and a notice on one column, one foot and one middle, however wide the pane: stepping between them
      // moves none of the three.
      const seen = [];
      for (const [id, bar] of [[s.always, BAR], [s.secret, SECRET_BAR], [s.notice, NOTICE_BAR]]) {
        await openAsk(app, cell, s, id, `${bar} button`);
        await scrollTo(app, id, true);
        const m = await measure(app, id, bar);
        seen.push([m.body.l, m.body.r, m.bar.l, m.bar.r, m.bar.b, m.col, m.padT, m.padB]);
      }
      for (const other of seen.slice(1)) assert.ok(other.every((v, i) => near(v, seen[0][i])), `${cell.name}: an ask, a secret, a notice: ${J(seen)}`);
    } finally {
      await app.close();
    }
  });
}

for (const cell of CELLS.filter((c) => !c.phone)) {
  test(`a scrollbar always shown takes nothing from the foot, and an ask leaves from where it stood: ${cell.name} ${cell.width}x${cell.height}`, { skip: !process.env.CHROME && "needs CHROME and a built pill-hub" }, async (t) => {
    const app = await openApp({ width: cell.width, height: cell.height, hover: !cell.finger, signal: t.signal });
    try {
      const s = seed(app.hub, { long: true });
      await app.send("Emulation.setScrollbarsHidden", { hidden: false });
      await setCell(app, cell, "ink");
      const foot = Math.max(12, cell.safe);
      for (const [which, bar] of [["tall", BAR], ["tallSecret", SECRET_BAR], ["tallNotice", NOTICE_BAR]]) {
        await openAsk(app, cell, s, s[which], `${bar} button`);
        for (const end of [false, true]) {
          await scrollTo(app, s[which], end);
          const m = await measure(app, s[which], bar);
          const at = `${cell.name} ${which} ${end ? "end" : "top"}: ${J(m)}`;
          console.log(`scrollbar ${at}`);
          assert.ok(m.scrolls && m.gutter >= 10, `it scrolls, and its scrollbar takes room: ${at}`);
          assert.ok(m.over <= 0 && m.page <= 0, `nothing runs sideways: ${at}`);
          assert.ok(near(m.bar.l, m.pane.l) && near(m.bar.r, m.pane.r), `the bar ends where the scrollbar starts: ${at}`);
          assert.ok(placed(m) && near(m.col, (m.pane.l + m.pane.r) / 2), `its buttons in the middle of what is left: ${at}`);
          // A secret's bar comes into view at the ask's end; the others are docked.
          if (end || which !== "tallSecret") assert.ok(near(m.bar.b, m.pane.b), `on the pane's foot: ${at}`);
          assert.deepEqual([m.padT, m.padB], [10, foot], at);
        }
      }
      // Each ask let go, one after the other, from the Inbox's list or, on a page of its own, in a Quick review.
      const press = async (x, y) => {
        for (const type of ["mouseMoved", "mousePressed", "mouseReleased"]) await app.send("Input.dispatchMouseEvent", { type, x, y, button: type === "mouseMoved" ? "none" : "left", clickCount: type === "mouseMoved" ? 0 : 1 });
      };
      const asks = new Set([s.always, s.multi, s.tall, s.secret, s.tallSecret]);
      // From the list, the next is the one after it, never one before: from the list's first row, to reach them all.
      if (cell.split) await openAsk(app, cell, s, await app.run(`document.querySelector('.main.akn li[data-ask-id]').dataset.askId`), "button");
      else {
        await app.run(`__pill.go({ project: ${J(s.project)}, screen: { kind: "needs" } })`);
        await app.until(`!!document.querySelector('.main.akn .rq-go')`, 20_000);
        await app.run(`document.querySelector('.rq-go').click()`);
      }
      for (let left = asks.size; left > 0; left--) {
        await app.until(`!!${SHOWN}`, 15_000);
        const id = await app.run(SHOWN);
        const which = Object.keys(s).find((k) => s[k] === id);
        assert.ok(asks.delete(id), `${cell.name}: one of the asks raised, each once: ${which}`);
        await app.until(`!!${paneOf(id)}?.querySelector(${J(`${BAR} button, ${SECRET_BAR} button`)})`, 15_000);
        const p = await dismissed(app, press, id);
        const at = `${cell.name} ${which}: ${J(p)}`;
        console.log(`goes on ${at}`);
        assert.equal(p.copies, 0, `one ask in the page, never a copy of the last: ${at}`);
        if (left === 1) continue;
        assert.ok(p.now, `the next is there: ${at}`);
        // A long ask's scrollbar takes its room and a short one has none: the column is in the middle of what is left.
        const room = Math.abs(p.was.gutter - p.now.gutter), middleOf = (x, gutter) => (x.l + x.r + gutter) / 2;
        for (const part of ["head", "body", "bar"]) {
          const [a, b] = [p.was[part], p.now[part]];
          assert.ok(a && b && near(a.l, b.l, 1 + room / 2) && near(a.r, b.r, 1 + room), `the next's ${part} as wide, and where the last's stood: ${at}`);
          assert.ok(near(middleOf(a, p.was.gutter), middleOf(b, p.now.gutter)), `the next's ${part} on the same middle: ${at}`);
        }
        assert.ok(near(p.was.head.t, p.now.head.t), `its head as high: ${at}`);
      }
    } finally {
      await app.close();
    }
  });
}
