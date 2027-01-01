// Five things the Film 2 capture ("Turning Pill into your accountant") caught on the real app, held against coming
// back (Unified UX bugfix wave, Film 2):
//
// 1. An ask's origin: the project chip (`.bd .akp`) stands on the line's own baseline, never `middle` (it sat the name
//    1.69px under "Hive in" beside it, on the phone, the desktop and a thread's card).
// 2. A spreadsheet's note marker: its number white on #121311, never the cell's ink on #121311 (`.scr button` outranked
//    `.dlv-marker`), and the cell keeps the marker's corner so the marker never sits over the cell's words. A number's
//    marker rides the left corner, so a noted number stays on its column's right edge; a selected marker's ring is drawn
//    inside the badge, clear of the cell's gridlines (follow-up, Layer 3 craft).
// 3. A toast with an action (seven seconds) the moment an ask is answered: it covers nothing of the next ask's head. It
//    stands at that ask's foot, one line in the room its answer bar makes (kit/toastFoot.ts), so Close or Back, the
//    stepper, the title and its actions each take their press with it up, at every size.
// 4. The ask stepper: Previous and Next are a pair of chevrons (`i-upc`, `i-down`), never a shafted arrow and a chevron.
// 5. Stacked helper and sub-agent cards take the thread column's whole width (no 640px cap since the owner's call on
//    centred cards), so their status words share one right edge.
//
// The page tests run on a real hub and a headless Chrome (CHROME=…), at 1440x900, 834x1194 and 390x844 (a finger, the
// last two), in Ink and Paper. PILL_SHOTS=<folder> keeps a picture of each place for the UI Quality Gate.
// The checks that only read the sources are in film2-ui-polish-source.test.mjs, which CI runs without a browser.

import { test } from "node:test";
import assert from "node:assert/strict";
import { mkdirSync } from "node:fs";
import { join, resolve } from "node:path";
import { openApp } from "./browser.mjs";
import { cmd, rows, seedDeliverables } from "./deliverables-seed.mjs";

const J = JSON.stringify;
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const step = (what) => console.log(`step: ${what}`);
const SHOTS = process.env.PILL_SHOTS ? resolve(process.env.PILL_SHOTS) : null;
if (SHOTS) mkdirSync(SHOTS, { recursive: true });
const shoot = async (app, name) => {
  if (!SHOTS) return;
  await sleep(250);
  await app.shot(join(SHOTS, `${name}.png`));
  console.log(`shot ${name}`);
};

// ------------------------------------------------------------------ the page

/** Ink or Paper, as the app's own toggle sets it. */
const mode = async (app, m) => {
  await app.run(`(() => { document.documentElement.dataset.mode = ${J(m)}; document.querySelectorAll('.scr').forEach((s) => (s.dataset.mode = ${J(m)})); return true; })()`);
  await sleep(200);
};
const finger = async (app, width, height) => {
  await app.send("Emulation.setDeviceMetricsOverride", { width, height, deviceScaleFactor: 2, mobile: true });
  await app.send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 5 });
};
const idOf = (kind, pred, hub) => rows(hub, kind).find(pred)?.id ?? null;

/** A project of its own with a thread that raised two asks, each a plain yes or no. */
function seedAsks(hub, tag) {
  const name = `Larkspur ${tag}`;
  cmd(hub, "project.create", { name });
  const project = idOf("project", (p) => p.name === name, hub);
  assert.ok(project, "the project");
  const title = `Close the books ${tag}`;
  cmd(hub, "thread.create", { project, title, harness: "claude-code" });
  const thread = idOf("thread", (t) => t.title === title, hub);
  assert.ok(thread, "the thread");
  const raise = (t, action) => {
    cmd(hub, "ask.raise", { thread, title: t, context: "The October books are reconciled and ready for the accountant.", parts: [{ kind: "approve", action, does: "Sends it on.", where: "The accountant's folder", undo: "Take it back before Friday." }] }, thread);
    const id = idOf("ask", (a) => a.title === t, hub);
    assert.ok(id, t);
    return id;
  };
  const first = raise(`Send the October ledger ${tag}`, "Send the October ledger");
  const second = raise(`File the VAT return ${tag}`, "File the VAT return");
  // A third, so the stepper still has somewhere to go once the first is answered.
  const third = raise(`Pay the payroll ${tag}`, "Pay the payroll");
  return { project, thread, first, second, third };
}

const view = (id) => `document.querySelector(${J(`.main.akv[data-ask="${id}"]`)})`;
const li = (id) => `document.querySelector(${J(`.main :is(.akrl, .mbi-l) > li[data-ask-id="${id}"]`)})`;
const openGroups = `(() => { for (const b of document.querySelectorAll('.main .gp h2 .fw[aria-expanded=false]')) b.click(); for (const b of document.querySelectorAll('.main .gp .sa')) b.click(); return true; })()`;

/**
 * Every origin chip drawn in `root`, against the line it stands in: a zero-size inline-block's top is its line's
 * baseline, so one put just before the chip (in the line) and one inside the chip's name say where each baseline is.
 */
const CHIP_BASELINES = (root) => `(() => {
  const out = [];
  for (const chip of ${root}.querySelectorAll('.bd .akp')) {
    const name = chip.querySelector(':scope > .akp-n');
    const line = chip.parentElement;
    if (!name || !chip.getClientRects().length) continue;
    const d = getComputedStyle(line).display;
    const probe = () => { const p = document.createElement('span'); p.style.cssText = 'display:inline-block;width:0;height:0;padding:0;margin:0;border:0'; return p; };
    // A line of inline words: the probe goes in the line, before the chip. A row laid out as flex or grid (the Inbox's
    // "who asked"): the probe goes at the start of the next sibling that holds words, the words the chip stands beside.
    let host = line, before = chip;
    if (/flex|grid/.test(d)) {
      let sib = chip.nextElementSibling;
      while (sib && !(sib.textContent.trim() && sib.getClientRects().length)) sib = sib.nextElementSibling;
      // A project named alone (its Hive asked): the words it stands beside are its row's time, on the same line.
      sib ??= line.closest('li')?.querySelector(':scope > .ar > .akr-at');
      if (!sib) { out.push({ skipped: d, text: line.textContent.trim().slice(0, 60) }); continue; }
      // Words in a row of their own (who asked, in which thread: .ask-from-t): the first of them, as a probe dropped in
      // that row would be an item on its middle and not a word on its line.
      while (/flex|grid/.test(getComputedStyle(sib).display) && sib.firstElementChild) sib = sib.firstElementChild;
      host = sib; before = sib.firstChild;
    }
    const a = probe(), b = probe();
    host.insertBefore(a, before);
    name.insertBefore(b, name.firstChild);
    const lineAt = a.getBoundingClientRect().top, nameAt = b.getBoundingClientRect().top;
    a.remove(); b.remove();
    out.push({ text: line.textContent.trim().slice(0, 60), name: name.textContent, layout: d, off: Math.round((nameAt - lineAt) * 100) / 100, va: getComputedStyle(chip).verticalAlign });
  }
  return out;
})()`;

const R = `const R = (e) => { const r = e.getBoundingClientRect(); return { left: r.left, top: r.top, right: r.right, bottom: r.bottom, w: r.width, h: r.height }; };`;
const meets = (a, b) => a.left < b.right && b.left < a.right && a.top < b.bottom && b.top < a.bottom;

for (const [width, height, touch] of [[1440, 900, false], [834, 1194, true], [390, 844, true]]) {
  const phone = width <= 600;
  // From INBOX_SPLIT_FROM (src/shell/inboxSplit.ts) the open ask stands beside the Inbox's list, so its head closes it
  // (`.akv-x`); narrower, it takes the list's place: its trail goes up to it, in
  // the phone's bar and in the row over an iPad's title.
  const beside = width >= 1240;
  const pad = !phone && !beside;
  const [away, awayName] = beside ? ["akv-x", "Close"] : ["u-cr-a", "The trail"];
  test(`at ${width}${touch ? " (a finger)" : ""}, Ink and Paper: the origin chip on its line, the stepper's chevrons, and the answer's toast at the next ask's foot, over nothing of its head`, { timeout: 300_000 }, async (t) => {
    const app = await openApp({ width, height, signal: t.signal });
    const view_ = width >= 1024 ? "desktop" : phone ? "phone" : "tablet";
    try {
      if (touch) await finger(app, width, height);
      for (const m of ["ink", "paper"]) {
        const tag = `${width} ${m}`;
        await mode(app, m);
        const s = seedAsks(app.hub, tag);

        // Every chip measured; a check that measured none fails rather than passing on nothing.
        const level = (where, chips) => {
          console.log(`  ${where} chips ${J(chips)}`);
          const measured = chips.filter((c) => !c.skipped);
          assert.ok(measured.length >= 1, `${tag} ${where}: an origin chip measured: ${J(chips)}`);
          for (const c of measured) assert.ok(Math.abs(c.off) <= 0.5, `${tag} ${where}: the chip ${c.off}px off its line's baseline: ${J(c)}`);
          return measured;
        };

        if (!phone) {
          step(`${tag}: Home's Inbox, where each row names its project`);
          await app.run(`__pill.go({ project: null, screen: { kind: "needs" } })`);
          await app.until(`${openGroups} && !!${li(s.first)}?.querySelector('.akp')`, 20_000);
          await mode(app, m);
          level("list", await app.run(CHIP_BASELINES(li(s.first))));
        }

        step(`${tag}: the thread's ask card ("Hive in …")`);
        await app.run(`__pill.go({ project: ${J(s.project)}, screen: { kind: "thread", id: ${J(s.thread)} } })`);
        const CARD = `document.querySelector('.th .ask .ask-from .akp')?.closest('.ask')`;
        await app.until(`(() => { const c = ${CARD}; if (c) return c.scrollIntoView({ block: 'center' }), true; return false; })()`, 20_000).catch(async (e) => {
          const at = await app.run(`({ hash: location.hash, asks: document.querySelectorAll('.th .ask').length, froms: [...document.querySelectorAll('.th .ask-from')].map((p) => p.className + ':' + p.textContent.slice(0, 60)) })`);
          throw new Error(`${e.message}\n${J(at)}`);
        });
        await mode(app, m);
        await sleep(300);
        level("thread card", await app.run(CHIP_BASELINES(CARD)));
        await shoot(app, `${view_}-${m}-thread-ask-card`);

        step(`${tag}: the list`);
        await app.run(`__pill.go({ project: ${J(s.project)}, screen: { kind: "needs" } })`);
        await app.until(`${openGroups} && !!${li(s.first)} && !!${li(s.second)} && !!${li(s.third)}`, 20_000);
        // The list's top row: answered, the next in the list's order opens by itself (the last one goes back to the list,
        // `focusQueue.nextAfter`), so the one opened is the first of the three as the list orders them.
        const ids = [s.first, s.second, s.third];
        const listed = await app.run(`[...document.querySelectorAll('.main :is(.akrl, .mbi-l) > li[data-ask-id]')].map((l) => l.dataset.askId).filter((id) => ${J(ids)}.includes(id))`);
        assert.equal(listed.length, 3, `${tag}: the three asks listed: ${J(listed)}`);
        const [top, ...rest] = listed;
        await mode(app, m);

        step(`${tag}: the open ask`);
        await app.run(`${li(top)}.querySelector(':scope > .ar').click()`);
        await app.until(`!!${view(top)}?.querySelector('.akb .btn.pri')`, 15_000);
        await sleep(300);
        for (const c of level("ask", await app.run(CHIP_BASELINES(view(top))))) assert.equal(c.va, "baseline", `${tag}: ${J(c)}`);
        const icons = await app.run(`[...${view(top)}.querySelectorAll('.akv-sp > .ib use')].map((u) => (u.getAttribute('href') || u.getAttribute('xlink:href') || '').replace(/^.*#/, ''))`);
        assert.deepEqual(icons, ["i-upc", "i-down"], `${tag}: the stepper's icons`);
        await shoot(app, `${view_}-${m}-ask-origin-stepper`);

        {
          step(`${tag}: answered, the next ask opens, the toast at its foot`);
          await app.until(`__pillFocus.pressCounts(${J(`ask:${top}`)}, performance.now())`, 10_000).catch(() => sleep(600));
          await app.run(`${view(top)}.querySelector('.akb .btn.pri').click()`);
          const next = rest[0];
          const opened = (id) => `(location.hash.endsWith(${J(`/inbox/${id}`)}) && !!${view(id)}?.querySelector('.${pad ? "akv-sp" : away}'))`;
          await app.until(opened(next), 15_000).catch(async (e) => {
            throw new Error(`${e.message}\n${J(await app.run(`({ hash: location.hash, views: [...document.querySelectorAll('.main.akv')].map((v) => v.dataset.ask) })`))}`);
          });
          await app.until(`!!document.querySelector('.u-toast-item[data-toast="asks-undo"]:not([data-leaving]) .u-toast-card')`, 10_000);
          await sleep(500); // the stack's move settles
          const at = await app.run(`(() => { ${R}
            const card = document.querySelector('.u-toast-item[data-toast="asks-undo"]:not([data-leaving]) .u-toast-card');
            const v = ${view(next)};
            const heads = [...v.querySelectorAll('nav.u-cr .u-cr-a, .akv-x, .akv-t, .akv-sp, .akv-sp > .ib, .akv-acts button')].filter((e) => e.getClientRects().length).map((e) => {
              const r = R(e), hit = document.elementFromPoint(r.left + r.w / 2, r.top + r.h / 2);
              return { cls: String(e.className), label: e.getAttribute('aria-label') ?? '', ...r, hit: !!hit && e.contains(hit) };
            });
            const bar = [...v.querySelectorAll('.akb')].find((e) => e.getClientRects().length);
            return { dock: card.closest('.u-toast-item').dataset.dock ?? null, act: document.querySelector('.u-toast-stack')?.dataset.act ?? null, card: R(card), bar: bar ? R(bar) : null, heads };
          })()`);
          console.log(`  toast ${J(at)}`);
          assert.equal(at.dock, "bar", `${tag}: the toast in the next ask's answer bar: ${J(at)}`);
          assert.equal(at.act, null, `${tag}: no card up in the corner, so no page makes room for one`);
          assert.ok(at.bar && at.card.top >= at.bar.top - 0.5 && at.card.bottom <= at.bar.bottom + 0.5, `${tag}: inside the bar: ${J({ card: at.card, bar: at.bar })}`);
          assert.ok(at.heads.some((h) => new RegExp(`\\b${away}\\b`).test(h.cls)) && at.heads.some((h) => /akv-t/.test(h.cls)) && at.heads.some((h) => /akv-sp/.test(h.cls)), `${tag}: ${awayName}, the title and the stepper drawn: ${J(at.heads)}`);
          // Named, never "whatever happens to be drawn": what must take its press with an answer's toast up.
          for (const label of ["Previous ask", "Next ask", ...(beside ? ["Open thread", "Snooze", "Copy ask ID", "More"] : [])]) assert.ok(at.heads.some((h) => h.label.startsWith(label)), `${tag}: ${label} drawn: ${J(at.heads)}`);
          for (const h of at.heads) assert.ok(!meets(at.card, h), `${tag}: the toast over ${h.label || h.cls}: ${J({ card: at.card, h })}`);
          for (const h of at.heads.filter((x) => x.label || /u-cr-a/.test(x.cls))) assert.ok(h.hit, `${tag}: ${h.label || h.cls} takes its press with the toast up: ${J(h)}`);
          await shoot(app, `${view_}-${m}-ask-answered-toast`);
          // Taken down, so the next round starts with none.
          await app.run(`(document.querySelector('.u-toast-item[data-toast="asks-undo"]:not([data-leaving]) .u-toast-x')?.click(), true)`);
          await sleep(400);
        }
      }
    } finally {
      await app.close();
    }
  });
}

for (const [width, height] of [[1440, 900], [834, 1194], [390, 844]]) {
  const phone = width <= 600, touch = width < 1024;
  const where = phone ? "phone" : touch ? "tablet" : "desktop";
  test(`at ${width}${touch ? " (a finger)" : ""}, Ink and Paper: a spreadsheet's note marker reads white on #121311, clear of its cell's words`, { timeout: 300_000 }, async (t) => {
    const app = await openApp({ width, height, signal: t.signal });
    try {
      if (touch) await finger(app, width, height);
      const w = seedDeliverables(app.hub);
      // A note on Summary!B2, a number right-aligned against the marker's corner (rev 2: 42000).
      cmd(app.hub, "deliverable.note_add", { deliverable: w.deliverable, revision: w.head, selector: { kind: "cells", sheet_name: "Summary", range: "B2" }, body: "Check this against the October actuals.", send: true }, w.thread);
      await sleep(500);
      await app.run(`__pill.go({ project: ${J(w.project)}, screen: { kind: "deliverable", id: ${J(w.deliverable)} } })`);
      await app.until(`!!document.querySelector('section.dlv .dlv-grid td.has-note .dlv-marker')`, 40_000);
      for (const m of ["ink", "paper"]) {
        await mode(app, m);
        const got = await app.run(`(() => { ${R}
          const out = [];
          for (const b of document.querySelectorAll('section.dlv .dlv-grid td.has-note .dlv-marker')) {
            const td = b.closest('td'), cs = getComputedStyle(b);
            const text = [...(td.querySelector('.dlv-cell-v') ?? td).childNodes].find((n) => n.nodeType === 3 && n.textContent.trim());
            const range = document.createRange();
            if (text) range.selectNodeContents(text);
            const words = text ? R(range) : null;
            // The cell's padding box (inside its gridlines), and the numbers under and over it in its column: their words'
            // right edges, to hold the noted one's against.
            const tcs = getComputedStyle(td), cell = R(td);
            const inner = { left: cell.left + parseFloat(tcs.borderLeftWidth), right: cell.right - parseFloat(tcs.borderRightWidth), top: cell.top + parseFloat(tcs.borderTopWidth), bottom: cell.bottom - parseFloat(tcs.borderBottomWidth) };
            const col = td.dataset.cell?.split(':')[1];
            const column = td.classList.contains('is-num') && col != null ? [...td.closest('table').querySelectorAll('td.is-num:not(.has-note)')].filter((o) => o.dataset.cell?.split(':')[1] === col).map((o) => {
              const t = [...(o.querySelector('.dlv-cell-v') ?? o).childNodes].find((n) => n.nodeType === 3 && n.textContent.trim());
              if (!t) return null; const r = document.createRange(); r.selectNodeContents(t); return { cell: o.dataset.cell, text: t.textContent, right: r.getBoundingClientRect().right };
            }).filter(Boolean) : null;
            out.push({ n: b.textContent, num: td.classList.contains('is-num'), color: cs.color, bg: cs.backgroundColor, marker: R(b), cell, inner, words, text: text?.textContent ?? '', column });
          }
          return out;
        })()`);
        console.log(`  ${m} markers ${J(got)}`);
        assert.ok(got.length >= 1, `${m}: a marker in a cell`);
        for (const g of got) {
          assert.equal(g.color, "rgb(255, 255, 255)", `${m}: the marker's number: ${J(g)}`);
          assert.equal(g.bg, "rgb(18, 19, 17)", `${m}: the marker's ground: ${J(g)}`);
          assert.ok(g.marker.top >= g.cell.top && g.marker.bottom <= g.cell.bottom + 0.5 && g.marker.right <= g.cell.right, `${m}: the marker inside its cell: ${J(g)}`);
          // A number's marker at the left corner, its words to the right of it; any other's at the end, the words before.
          if (g.words && g.num) assert.ok(g.words.left >= g.marker.right + 2, `${m}: the number runs under the marker: ${J(g)}`);
          else if (g.words) assert.ok(g.words.right <= g.marker.left - 2, `${m}: the cell's words run under the marker: ${J(g)}`);
          if (g.num) {
            assert.ok(g.marker.left - g.inner.left <= 4, `${m}: a number's marker at the left corner: ${J(g)}`);
            assert.ok(g.column.length >= 1, `${m}: a number beside the noted one in its column: ${J(g)}`);
            for (const o of g.column) assert.ok(Math.abs(o.right - g.words.right) <= 0.5, `${m}: the noted ${g.text} off its column's right edge (${o.cell} ${o.text}): ${J(g)}`);
          }
        }
        // The states and edges the cascade decides, on the real marker in its real cell, put back after: a selected
        // draft takes the selected ring (Review 1 P2-1); a draft alone its hollow ring; a three-digit number still
        // clear of the cell's words (M4); right to left, the marker rides the other corner (M3).
        const states = await app.run(`(() => { ${R}
          const b = document.querySelector('section.dlv .dlv-grid td.has-note .dlv-marker'), td = b.closest('td');
          const text = [...(td.querySelector('.dlv-cell-v') ?? td).childNodes].find((n) => n.nodeType === 3 && n.textContent.trim());
          const words = () => { const r = document.createRange(); r.selectNodeContents(text); return R(r); };
          const ring = () => { const c = getComputedStyle(b); return { color: c.outlineColor, width: c.outlineWidth, offset: c.outlineOffset, style: c.outlineStyle, bg: c.backgroundColor, ink: c.color, shadow: c.boxShadow }; };
          // How far the selected ring's outer edge stands inside the noted cell's own ring (\`td.is-noted\`: an outline's
          // inner edge is its offset in from the cell's box, its outer edge its width out from there), on the sent marker of
          // the selected (noted) cell (Review 1 P2-3), read from the styles in force: a cell with the file's own borders
          // draws its ring further in.
          const clearance = () => { const c = getComputedStyle(b), grow = Math.max(0, parseFloat(c.outlineWidth) + parseFloat(c.outlineOffset)), r = R(b), cr = R(td), ring = -parseFloat(getComputedStyle(td).outlineOffset);
            return { ring, top: r.top - grow - (cr.top + ring), bottom: cr.bottom - ring - (r.bottom + grow), left: r.left - grow - (cr.left + ring), right: cr.right - ring - (r.right + grow) }; };
          // The same cell with the file's own borders (thin, then medium), as \`cellStyle\` writes them: noted, noted and
          // picked, picked alone, open.
          const ruled = (px) => {
            const had = td.getAttribute('style'), cls = td.className, sel = td.getAttribute('aria-selected');
            for (const s of ['t', 'r', 'b', 'l']) td.style.setProperty('--cb-' + s, px + 'px solid #000000');
            const offset = (noted, picked, open) => { td.classList.toggle('is-noted', noted); td.classList.toggle('is-editing', open); td.setAttribute('aria-selected', String(picked)); const c = getComputedStyle(td); return c.outlineWidth + ' ' + c.outlineOffset; };
            try { const out = { noted: offset(true, false, false), clear: clearance(), both: offset(true, true, false), bothClear: clearance(), picked: (offset(false, true, false), getComputedStyle(td).outlineStyle), open: offset(true, true, true) }; return out; }
            finally { td.className = cls; td.setAttribute('aria-selected', sel); had === null ? td.removeAttribute('style') : td.setAttribute('style', had); }
          };
          // A list rule on this noted number (Review 1 P2-1, M4): the cell's own class and a list button as the editor
          // draws it (sheet-po2b.css), taken out after; where the digits, the button and the marker stand.
          const listed = () => {
            const had = td.classList.contains('has-list');
            const btn = document.createElement('button');
            btn.type = 'button'; btn.className = 'dlv-list-btn'; btn.tabIndex = -1;
            td.classList.add('has-list'); td.append(btn);
            try {
              const tc = getComputedStyle(td), rtl = getComputedStyle(td).direction === 'rtl';
              return { rtl, padEnd: parseFloat(rtl ? tc.paddingLeft : tc.paddingRight), padStart: parseFloat(rtl ? tc.paddingRight : tc.paddingLeft), words: words(), btn: R(btn), marker: R(b), cell: R(td) };
            } finally { btn.remove(); if (!had) td.classList.remove('has-list'); }
          };
          const cls = b.className, n = b.textContent, dir = td.getAttribute('dir');
          b.blur();
          try {
            const noted = td.classList.contains('is-noted');
            td.classList.add('is-noted'); b.classList.add('is-selected'); const selected = { ...ring(), clear: clearance(), thin: ruled(1), medium: ruled(2) };
            if (!noted) td.classList.remove('is-noted');
            b.classList.add('is-draft'); const selectedDraft = ring();
            b.classList.remove('is-selected'); const draft = ring();
            b.classList.remove('is-draft');
            const list = listed();
            b.textContent = '7'; const one = R(b);
            b.textContent = '123'; const three = { marker: R(b), words: words() };
            td.setAttribute('dir', 'rtl'); const rtl = { marker: R(b), cell: R(td), words: words() };
            b.textContent = n; const rtlList = listed();
            return { selected, selectedDraft, draft, one, three, rtl, list, rtlList, num: td.classList.contains('is-num') };
          } finally {
            b.className = cls; b.textContent = n; dir === null ? td.removeAttribute('dir') : td.setAttribute('dir', dir);
          }
        })()`);
        console.log(`  ${m} marker states ${J(states)}`);
        assert.deepEqual(
          { color: states.selectedDraft.color, width: states.selectedDraft.width, offset: states.selectedDraft.offset, bg: states.selectedDraft.bg },
          { color: "rgb(58, 109, 184)", width: "2px", offset: "-2px", bg: "rgb(255, 255, 255)" },
          `${m}: a selected draft: the selected ring on the draft's hollow face`,
        );
        // A selected marker: the ring inside its badge, a finger's with a white rim between it and the face, so its outer edge is the
        // badge's own and stands inside the cell's gridlines on every side (Layer 3 craft: 3px out, it reached them).
        assert.equal(states.selected.offset, "-2px", `${m}: ${J(states.selected)}`);
        // The white rim is a finger's 28px badge's alone: in a mouse's 18px it ran into the digits (Design Master D1).
        if (touch) assert.match(states.selected.shadow, /rgb\(255, 255, 255\) 0px 0px 0px 3px inset/, `${m}: ${J(states.selected)}`);
        else assert.equal(states.selected.shadow, "none", `${m}: ${J(states.selected)}`);
        const { ring: plainRing, ...plainClear } = states.selected.clear;
        assert.equal(plainRing, 2, `${m}: a noted cell's own ring, read from its style: ${J(states.selected)}`);
        for (const [side, v] of Object.entries(plainClear)) assert.ok(v >= 1 - 0.01, `${m}: the selected ring ${v}px from the noted cell's own ring at its ${side}: ${J(states.selected)}`);
        // With the file's own borders the ring stands inside them (3px in), and the marker still 1px or more inside it.
        for (const [weight, x] of [["thin", states.selected.thin], ["medium", states.selected.medium]]) {
          assert.deepEqual([x.noted, x.both, x.picked, x.open], ["2px -3px", "2px -3px", "none", "2px -2px"], `${m}: ${weight} borders, noted, noted and picked, picked (its ring is an element of its own), open: ${J(x)}`);
          for (const { ring, ...sides } of [x.clear, x.bothClear]) for (const [side, v] of Object.entries(sides)) assert.ok(ring === 3 && v >= 1 - 0.01, `${m}: ${weight} borders: the marker ${v}px from the ring at its ${side}: ${J(x)}`);
        }
        // A noted number with a list rule: the list button's 24px kept at the end, the digits clear of the button and the
        // marker (P2-1); right to left the button rides the left and the marker steps in past it (M4).
        if (states.num) {
          const L = states.list, Q = states.rtlList;
          assert.ok(L.padEnd >= 24 - 0.01, `${m}: a noted list number keeps the button's corner: ${J(L)}`);
          assert.ok(L.words.right <= L.btn.left + 0.5 && L.words.left >= L.marker.right, `${m}: the digits clear of the list button and the marker: ${J(L)}`);
          // 3px in (sheet-po2b.css), clear of the selection's ring, and the gridline's 1px where the cell draws it there.
          assert.ok(Q.rtl && Q.btn.left - Q.cell.left >= 2.99 && Q.btn.left - Q.cell.left <= 4.01, `${m}: right to left, the list button at the left: ${J(Q)}`);
          assert.ok(Q.marker.left >= Q.btn.right + 2 && Q.words.left >= Q.marker.right && Q.words.right <= Q.cell.right, `${m}: right to left, marker past the list button, the digits clear of both: ${J(Q)}`);
        }
        // A draft alone: hollow, its own inset ring (1.5px as written; Chrome snaps a computed outline width under 2px to
        // whole pixels, so 1px here), never the selected ring.
        const dw = parseFloat(states.draft.width), doff = parseFloat(states.draft.offset);
        assert.deepEqual(
          { color: states.draft.color, style: states.draft.style, bg: states.draft.bg, ink: states.draft.ink },
          { color: "rgb(18, 19, 17)", style: "solid", bg: "rgb(255, 255, 255)", ink: "rgb(18, 19, 17)" },
          `${m}: a draft: hollow, its own ring: ${J(states.draft)}`,
        );
        assert.ok(dw >= 1 && dw <= 1.5 && doff === -dw, `${m}: a draft's ring is inset, 1 to 1.5px: ${J(states.draft)}`);
        // A three-digit marker clears a noted number by 1px or more, left to right and right to left (itm_…XKVR8K: at
        // 1440 right to left it ran 0.8px over 42000), and stays the 18px circle (a finger's 28px) with one digit.
        if (states.num) assert.ok(states.three.words.left >= states.three.marker.right + 1, `${m}: a three-digit marker clear of the number: ${J(states.three)}`);
        else assert.ok(states.three.words.right <= states.three.marker.left + 1, `${m}: a three-digit marker over the cell's words: ${J(states.three)}`);
        assert.ok(states.rtl.marker.left - states.rtl.cell.left <= 4 && states.rtl.words.left >= states.rtl.marker.right - 0.5, `${m}: right to left, the marker at the start corner, clear of the words: ${J(states.rtl)}`);
        if (states.num) assert.ok(states.rtl.words.left >= states.rtl.marker.right + 1, `${m}: right to left, a three-digit marker 1px or more clear of the number: ${J(states.rtl)}`);
        assert.deepEqual([Math.round(states.one.w * 10) / 10, Math.round(states.one.h * 10) / 10], touch ? [28, 28] : [18, 18], `${m}: a one-digit marker is a circle: ${J(states.one)}`);
        // Focused from the keyboard (a key pressed, then the focus moved: Chrome draws :focus-visible), the selected and
        // the draft rings keep their offsets inside the badge (Review 1 P2-2: `.scr :focus-visible` gave them +2px).
        const focusOf = async (selected, draft) => {
          await app.run(`(() => { const b = document.querySelector('section.dlv .dlv-grid td.has-note .dlv-marker'); b.blur(); b.classList.toggle('is-selected', ${selected}); b.classList.toggle('is-draft', ${draft}); return true; })()`);
          await app.send("Input.dispatchKeyEvent", { type: "rawKeyDown", key: "Shift", code: "ShiftLeft", windowsVirtualKeyCode: 16 });
          await app.send("Input.dispatchKeyEvent", { type: "keyUp", key: "Shift", code: "ShiftLeft", windowsVirtualKeyCode: 16 });
          return app.run(`(() => { const b = document.querySelector('section.dlv .dlv-grid td.has-note .dlv-marker'); b.focus(); const c = getComputedStyle(b);
            const out = { visible: b.matches(':focus-visible'), offset: c.outlineOffset, width: c.outlineWidth, color: c.outlineColor };
            b.blur(); b.classList.remove('is-draft'); return out; })()`);
        };
        const focused = { selected: await focusOf(true, false), draft: await focusOf(true, true), hollow: await focusOf(false, true) };
        await app.run(`(() => { const b = document.querySelector('section.dlv .dlv-grid td.has-note .dlv-marker'); b.classList.remove('is-selected'); return true; })()`);
        console.log(`  ${m} marker focused ${J(focused)}`);
        assert.equal(focused.selected.visible, true, `${m}: the marker takes :focus-visible: ${J(focused)}`);
        assert.equal(focused.selected.offset, "-2px", `${m}: a selected marker focused from the keyboard keeps its ring inside: ${J(focused)}`);
        assert.equal(focused.selected.color, "rgb(58, 109, 184)", `${m}: ${J(focused)}`);
        assert.equal(focused.draft.color, "rgb(58, 109, 184)", `${m}: a selected draft focused keeps the selected ring: ${J(focused)}`);
        assert.equal(focused.draft.offset, "-2px", `${m}: a selected draft focused: the selected ring's offset: ${J(focused)}`);
        assert.equal(focused.hollow.offset, "-1.5px", `${m}: a draft focused keeps its own inset ring: ${J(focused)}`);
        await shoot(app, `${where}-${m}-sheet-note-marker`);
        // The marker selected, as a press on it leaves it, in the picture too.
        await app.run(`(document.querySelector('section.dlv .dlv-grid td.has-note .dlv-marker')?.click(), true)`);
        await sleep(300);
        await shoot(app, `${where}-${m}-sheet-note-marker-selected`);
      }
    } finally {
      await app.close();
    }
  });
}

/** Stand-ins in the page for a thread's state (running since) and the helper lines of a turn, as subagent-cards does. */
const STAND_INS = `(() => {
  const p = __pill.the();
  const over = (window.__over = {}), inject = (window.__inject = {});
  const wrap = (kind, k, r) => (kind === 'thread' && r && over[k] ? { ...r, ...over[k] } : r);
  const row = p.row.bind(p); p.row = (kind, k) => wrap(kind, k, row(kind, k));
  const watchRow = p.watchRow.bind(p); p.watchRow = (kind, k, fn) => watchRow(kind, k, (r) => fn(wrap(kind, k, r)));
  const add = (w) => (w && inject[w.thread] ? { ...w, pieces: [...w.pieces, ...inject[w.thread]] } : w);
  const thread = p.thread.bind(p); p.thread = (t) => add(thread(t));
  const watchThread = p.watchThread.bind(p); p.watchThread = (t, fn, l) => watchThread(t, (w) => fn(add(w)), l);
  return true;
})()`;
const synced = (id) => `((p, id) => { const w = (window.__synced ??= {}); if (!w[id]) { const e = (w[id] = { row: null }); e.stop = p.watchRow('thread', id, (r) => { e.row = r; }); } return !!w[id].row; })(__pill.the(), ${J(id)})`;

for (const [view, width, height, touch] of [["desktop", 1440, 900, false], ["tablet", 834, 1194, true], ["phone", 390, 844, true]]) {
test(`at ${width}${touch ? " (a finger)" : ""}, Ink and Paper: stacked helper cards share one width${width > 600 ? " and one right edge for their status" : ""}, nothing spills`, { timeout: 300_000 }, async (t) => {
  const app = await openApp({ width, height, signal: t.signal });
  try {
    if (touch) await finger(app, width, height);
    await app.run(STAND_INS);
    const made = await app.run(`__pill.the().send("thread.create", { project: null, title: "Month-end close", harness: "claude-code" }).answer`);
    assert.equal(made.ok, true, J(made));
    const D = made.output.row.id;
    const mk = (title) => {
      const out = cmd(app.hub, "thread.create", { project: null, title, harness: "claude-code", parent: { thread: D, as: "helper" } });
      const id = out?.result?.output?.row?.id ?? out?.output?.row?.id ?? idOf("thread", (t) => t.title === title, app.hub);
      assert.ok(id, `${title}: ${J(out)}`);
      return id;
    };
    // Names of three lengths: each card shrink-wrapped to its words put "Running 1 min" at three places.
    const helpers = [mk("Tax pack"), mk("Reconcile the October ledger"), mk("Receipts")];
    const now = Date.now();
    const over = Object.fromEntries(helpers.map((h, i) => [h, { state: "running", running_since: now - 60_000 - i * 1000, turn: `trn_${i}`, last_line: ["Sorting receipts", "Matching bank lines to invoices", "Reading"][i] }]));
    const at = now - 2 * 60_000;
    const pieces = [
      { seq: 910001, at, block: 910001, turn: { mark: "started", harness: "claude-code", model: "claude-opus-5-5" } },
      ...helpers.map((h, i) => ({ seq: 910002 + i, at, block: 910002 + i, entry: { kind: "helper", thread: h, state: "running" } })),
      { seq: 910010, at: at + 1000, block: 910010, turn: { mark: "ended", outcome: "done" } },
    ];
    await app.run(`(Object.assign(window.__over, ${J(over)}), window.__inject[${J(D)}] = ${J(pieces)}, true)`);
    await app.until(synced(helpers[2]), 15_000);
    await app.run(`__pill.go({ project: null, screen: { kind: "thread", id: ${J(D)} } })`);
    // One card for the three, a row each with its status, on every screen (CrewCard.tsx).
    await app.until(`document.querySelectorAll(".th .crw-r .crw-s").length >= 3`, 20_000);
    for (const m of ["ink", "paper"]) {
      await mode(app, m);
      const got = await app.run(`(() => { ${R}
        const cards = [...document.querySelectorAll('.th .crw-r')].map((c) => { const t = c.querySelector('.crw-s'); return { name: (c.querySelector('.crw-n')?.textContent ?? '').trim(), card: R(c), status: t ? R(t) : null, spill: c.scrollWidth - c.clientWidth, col: R(c.parentElement), colIn: ((p) => { const s = getComputedStyle(p); return p.clientWidth - parseFloat(s.paddingLeft) - parseFloat(s.paddingRight); })(c.parentElement) }; });
        return { cards, page: document.scrollingElement.scrollWidth - innerWidth };
      })()`);
      const cards = got.cards, tag = `${width} ${m}`;
      console.log(`  ${tag} cards ${J(cards.map((c) => ({ name: c.name, w: c.card.w, left: c.card.left, right: c.card.right, status: c.status?.right ?? null, spill: c.spill })))} page ${got.page}`);
      assert.ok(cards.length >= 3, J(cards));
      assert.ok(got.page <= 1, `${tag}: the page runs ${got.page}px past the screen`);
      const w0 = cards[0].card.w;
      for (const c of cards) {
        assert.ok(Math.abs(c.card.w - w0) <= 0.5, `${tag}: one width for every card: ${J(cards.map((x) => [x.name, x.card.w]))}`);
        assert.ok(Math.abs(c.card.w - c.colIn) <= 1, `${tag}: the column's whole width: ${J(c)}`);
        assert.ok(c.spill <= 1, `${tag}: ${c.name} spills ${c.spill}px past its own box`);
        assert.ok(c.card.left >= 0 && c.card.right <= width, `${tag}: ${c.name} inside the screen: ${J(c.card)}`);
        assert.ok(c.status && Math.abs(c.status.right - cards[0].status.right) <= 0.5, `${tag}: one right edge for the status: ${J(cards.map((x) => [x.name, x.status?.right]))}`);
      }
      await shoot(app, `${view}-${m}-helper-cards`);
    }
  } finally {
    await app.close();
  }
});
}
