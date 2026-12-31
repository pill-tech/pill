// itm_01MAHZJ5EFKZC4WVTYHZ6K8HW4 in the real app on a real hub (demo/run.mjs, the realistic seed), at desktop (1440x900,
// a mouse), tablet (834x1194, a finger) and phone (390x844, a finger), Dark and Light, left to right and right to left:
//   queue    every count, time and second line in its own order and on its row's start (or end) edge; the kit's switch;
//   inbox    a phone row's sender 8px from its mark, never beside the time;
//   notice   a notice with a file, opened eight days on: the moment under a finger, the day under a mouse; its words'
//            full stop at their own end;
//   titles   an opened notice's, its sheet's and an open ask's, each wrapped line on the page's start edge;
//   code     a fenced block in a list item, every line from the left whichever way the page reads;
//   sheet    a plain notice's sheet, New project's and Pre-approve's: the head's room turned with the page;
//   prices   "$3 in, $15 out" in that order, a dated price's too; the notes over them; a closed fold pointing the words'
//            way; the date field's scheme Pill's own while the device asks for the other;
//   wiki     a paragraph's full stop at its own end, the paragraph on the page's start edge.
// Left to right is held too, as the control. Needs CHROME and target/release/pill-hub, so CI's browser-free run leaves
// it to `npm test`. RTL_WAVE2_SHOTS=<folder> keeps a picture of every surface (UI Quality Gate, layer 3).

import { test } from "node:test";
import assert from "node:assert/strict";
import { mkdirSync, writeFileSync } from "node:fs";
import { join, resolve } from "node:path";
import { openApp } from "./browser.mjs";
import { cmd, rows, seedDeliverables } from "./deliverables-seed.mjs";
import { TEAM } from "./np-team.mjs";

const J = JSON.stringify;
const SHOTS = process.env.RTL_WAVE2_SHOTS ? resolve(process.env.RTL_WAVE2_SHOTS) : null;
if (SHOTS) mkdirSync(SHOTS, { recursive: true });
const wait = (ms) => new Promise((r) => setTimeout(r, ms));
const VIEWS = [
  { name: "desktop", width: 1440, height: 900, finger: false },
  { name: "tablet", width: 834, height: 1194, finger: true },
  { name: "phone", width: 390, height: 844, finger: true },
];
const MODES = [["dark", "ink"], ["light", "paper"]];
const pointer = (finger, scheme) => [
  { name: "hover", value: finger ? "none" : "hover" },
  { name: "pointer", value: finger ? "coarse" : "fine" },
  { name: "any-hover", value: finger ? "none" : "hover" },
  { name: "any-pointer", value: finger ? "coarse" : "fine" },
  // The device asks for the other scheme than Pill draws, so what follows the device shows.
  { name: "prefers-color-scheme", value: scheme },
];
const WORDS = "Backups finished on all three machines.\n\nThe nightly snapshot took 6m 12s; nothing else to do.\n\n- Copied 14 of 14 volumes.\n- Next run at 02:00.\n- If one fails, run:\n  ```sh\n  cd\n  cargo build --release\n  ```";
const LINKS = [1, 2, 3].map((n) => ({ url: `https://example.com/launch/${n}`, title: `Launch link ${n}` }));
const ASK_TITLE = "Move the nightly backups of all three machines to the new storage, and keep the old copies for another 30 days?";
const SLUG = "rtl/wave-two";
const PAGE = ["## Rolling back", "", "Run `npm run build` once, then deploy v2.4.1 to 3 machines. Each step takes 8 s.", "", "- Keep 2 copies.", "- Check 14 of 20 shards.", "- If one fails, run:", "  ```sh", "  cd", "  cargo build --release", "  ```", "", "| Step | Takes |", "| --- | --- |", "| Build. | 8 s. |"].join("\n");

const LIB = `
  const r1 = (n) => Math.round(n * 10) / 10;
  const seen = (e) => !!e && e.checkVisibility({ visibilityProperty: true, opacityProperty: true }) && e.getBoundingClientRect().width > 1;
  const rtl = getComputedStyle(document.documentElement).direction === 'rtl';
  const nodes = (e) => { const w = document.createTreeWalker(e, NodeFilter.SHOW_TEXT), out = []; for (let n; (n = w.nextNode()); ) if (n.data.trim() && !n.parentElement.closest('.sr')) out.push(n); return out; };
  const chars = (n) => [...n.data].map((c, i) => { const g = document.createRange(); g.setStart(n, i); g.setEnd(n, i + 1); return { c, b: g.getBoundingClientRect() }; }).filter((x) => x.c.trim() && x.b.width > 0);
  /** English words: each character right of the one before it on its line. */
  const ordered = (e) => { const all = nodes(e).flatMap(chars); return all.every((x, i) => !i || Math.abs(x.b.top - all[i - 1].b.top) > 6 || x.b.left >= all[i - 1].b.left - 0.5); };
  const box = (e) => { const g = document.createRange(), ns = nodes(e); g.setStartBefore(ns[0]); g.setEndAfter(ns.at(-1)); return g.getBoundingClientRect(); };
  const inner = (e) => { const b = e.getBoundingClientRect(), s = getComputedStyle(e); return { left: b.left + parseFloat(s.paddingLeft), right: b.right - parseFloat(s.paddingRight) }; };
  /** The lines of the words in e, top to bottom, each its left and right. */
  const lines = (e) => { const out = []; for (const { b } of nodes(e).flatMap(chars)) { const y = (b.top + b.bottom) / 2, l = out.find((o) => Math.abs(o.y - y) < 8); if (l) { l.left = Math.min(l.left, b.left); l.right = Math.max(l.right, b.right); } else out.push({ y, left: b.left, right: b.right }); } return out; };
  /** What is wrong with a sentence: its last mark at its start, or a line of it off the page's start edge. */
  const sentence = (e) => { const bad = [], cs = nodes(e).flatMap(chars), a = cs.at(-2), z = cs.at(-1), says = JSON.stringify(e.textContent.trim().slice(0, 32)); if (a && Math.abs(a.b.top - z.b.top) < 6 && z.b.left < a.b.left) bad.push(says + ': its last mark is at its start'); lines(e).forEach((l, i) => { const off = start(l, inner(e)); if (Math.abs(off) > 5) bad.push(says + ' line ' + (i + 1) + ': ' + r1(off) + 'px off the start edge'); }); return bad; };
  const start = (a, b) => (rtl ? b.right - a.right : a.left - b.left);
  const end = (a, b) => (rtl ? a.left - b.left : b.right - a.right);
`;
const QUEUE = `(() => { ${LIB}
  const bad = [], m = document.querySelector('.main.s10h'), read = { count: 0, second: 0, name: 0 };
  for (const e of [...m.querySelectorAll('.qh > .ct, .qa, .qf, .qw, .qr, .qn > .one, .qhn > .one')].filter((e) => seen(e) && nodes(e).length)) {
    const kind = e.matches('.ct, .qa') ? 'count' : e.matches('.qf, .qw, .qr') ? 'second' : 'name';
    read[kind]++;
    if (e.scrollWidth <= e.clientWidth + 1 && !ordered(e)) bad.push(JSON.stringify(e.textContent) + ': out of order');
    if (kind === 'second' && !e.matches('.qr') && Math.abs(start(box(e), inner(e))) > 1.5) bad.push(JSON.stringify(e.textContent) + ': ' + r1(start(box(e), inner(e))) + 'px off its start');
  }
  // Two lines (a phone, a narrow pane): the second starts under the first's words.
  for (const row of m.querySelectorAll('.qeb')) {
    const one = row.querySelector('.qn > .one'), two = row.querySelector('.qw');
    if (!seen(two) || two.getBoundingClientRect().top < one.getBoundingClientRect().bottom - 4) continue;
    if (Math.abs(start(box(two), box(one))) > 1.5) bad.push(JSON.stringify(two.textContent) + ': ' + r1(start(box(two), box(one))) + 'px off the name over it');
  }
  // A row's copy stands at its end, in the room the row keeps, never over its words.
  for (const c of m.querySelectorAll('.qe > .cpr')) if (seen(c)) {
    const b = c.getBoundingClientRect(), li = c.parentElement.getBoundingClientRect();
    if (end(b, li) > 5 || end(b, li) < -1) bad.push('a copy ' + r1(end(b, li)) + 'px off the row\\'s end');
    if (matchMedia('(pointer: coarse)').matches) for (const w of c.parentElement.querySelectorAll('.one, .qa')) if (nodes(w).length) { const q = box(w); if (Math.min(q.right, w.getBoundingClientRect().right) > b.left + 1 && Math.max(q.left, w.getBoundingClientRect().left) < b.right - 1 && Math.abs((q.top + q.bottom) / 2 - (b.top + b.bottom) / 2) < 22) bad.push('a copy over ' + JSON.stringify(w.textContent)); }
  }
  const s = m.querySelector('[role=switch]'), k = s.querySelector('i').getBoundingClientRect(), t = s.getBoundingClientRect(), on = s.getAttribute('aria-checked') === 'true';
  const gap = on ? end(k, t) : start(k, t);
  if (!s.classList.contains('u-switch') || Math.abs(gap - 3) > 0.6) bad.push('the switch: ' + s.className + ', knob ' + r1(gap) + 'px from its ' + (on ? 'end' : 'start'));
  if (getComputedStyle(s).boxShadow !== 'none' || getComputedStyle(s.querySelector('i')).boxShadow !== 'none') bad.push('the switch casts a shadow');
  return { bad, read };
})()`;
const INBOX = `(() => { ${LIB}
  const bad = [], all = [...document.querySelectorAll('.main.mbi .mbi-r')].filter((r) => seen(r));
  for (const r of all) {
    const who = r.querySelector('.mbi-who'), pi = r.querySelector('.mbi-pi').getBoundingClientRect(), w = who.getBoundingClientRect(), b = box(who);
    const from = rtl ? pi.left - Math.min(b.right, w.right) : Math.max(b.left, w.left) - pi.right;
    if (Math.abs(from - 8) > 1.5) bad.push(JSON.stringify(who.textContent) + ': ' + r1(from) + 'px from its mark');
    for (const e of r.querySelectorAll('.mbi-at, .mbi-att-s')) if (nodes(e).length && !ordered(e)) bad.push(JSON.stringify(e.textContent) + ': out of order');
  }
  return { bad, rows: all.length };
})()`;
/** Each paragraph, item, heading and cell of `sel`: its last character after the one before it, its words on the start edge. */
const PROSE = (sel) => `(() => { ${LIB}
  const bad = [], all = [...document.querySelectorAll(${J(sel)})].flatMap((r) => [...r.querySelectorAll('p, li, h1, h2, h3, th, td')]).filter((e) => seen(e) && nodes(e).length && !e.querySelector('p, li, pre') && !e.closest('pre'));
  for (const e of all) {
    bad.push(...sentence(e));
    if (Math.abs(start(box(e), inner(e))) > 1.5) bad.push(JSON.stringify(e.textContent.slice(0, 24)) + ': ' + r1(start(box(e), inner(e))) + 'px off the start edge');
  }
  return { bad, read: all.length, stops: all.filter((e) => /\\.$/.test(e.textContent.trim())).length };
})()`;
/** Each sentence `sel` names (a title, a note), every line of it; `lines` the most any takes. */
const SAID = (sel) => `(() => { ${LIB}
  const all = [...document.querySelectorAll(${J(sel)})].filter((e) => seen(e) && nodes(e).length);
  return { bad: all.flatMap(sentence), read: all.length, lines: Math.max(0, ...all.map((e) => lines(e).length)) };
})()`;
/** A title on its one line: its first letter drawn, whether it is cut, and, whole, on the page's start edge. */
const CUT = (sel) => `(() => { ${LIB}
  const bad = [], all = [...document.querySelectorAll(${J(sel)})].filter((e) => seen(e) && nodes(e).length);
  let cut = 0;
  for (const e of all) {
    const b = inner(e), cs = nodes(e).flatMap(chars), first = cs[0].b, over = cs.some((x) => x.b.right > b.right + 1.5 || x.b.left < b.left - 1.5);
    if (first.left < b.left - 1.5 || first.right > b.right + 1.5) bad.push(JSON.stringify(e.textContent.trim().slice(0, 32)) + ': cut at its first letters');
    if (over) cut++;
    else bad.push(...sentence(e));
  }
  return { bad, read: all.length, cut };
})()`;
/** A fenced block's lines, each from the left, its numbers aside. */
const CODE = (sel) => `(() => { ${LIB}
  const bad = [], all = [...document.querySelectorAll(${J(`${sel} li pre`)})].filter(seen);
  let read = 0;
  for (const p of all) {
    const rows = [];
    for (const n of nodes(p)) if (!n.parentElement.closest('[data-markdown=line-numbers]')) for (const { b } of chars(n)) { const y = (b.top + b.bottom) / 2, l = rows.find((o) => Math.abs(o.y - y) < 6); if (l) l.left = Math.min(l.left, b.left); else rows.push({ y, left: b.left }); }
    read = Math.max(read, rows.length);
    rows.forEach((l, i) => { if (Math.abs(l.left - rows[0].left) > 1.5) bad.push('code line ' + (i + 1) + ': ' + r1(l.left - rows[0].left) + 'px from where the first line starts'); });
  }
  return { bad, blocks: all.length, lines: read };
})()`;
/** The price editor's folds: which way each drawn mark points, closed and open. */
const FOLDS = `(() => { ${LIB}
  const bad = [], all = [...document.querySelectorAll('.us-page .r5p-ed details.r5p-more')].filter(seen);
  for (const d of all) {
    // The sprite's chevron, drawn pointing right: open it is turned to point down, and right to left mirrored about that.
    const s = getComputedStyle(d.querySelector('summary > .ic')), [, a, b] = /matrix\\(([^,]+),([^,]+)/.exec(s.transform) ?? [0, 1, 0], deg = Math.round((Math.atan2(+b, +a) * 180) / Math.PI);
    const got = deg + ' ' + s.scale, want = (d.open ? 90 : 0) + ' ' + (rtl ? '-1 1' : 'none');
    if (got !== want) bad.push(JSON.stringify(d.querySelector('summary').textContent) + (d.open ? ' open' : ' closed') + ': turned ' + got + ', not ' + want);
  }
  return { bad, open: all.filter((d) => d.open).length, closed: all.filter((d) => !d.open).length };
})()`;
/** The sheet's head: its room before the title and after Close, by the direction, and its Close at the end. */
const HEAD = (sel) => `(() => { ${LIB}
  const h = document.querySelector(${J(sel)}).querySelector('.u-sheet-h'), s = getComputedStyle(h), x = h.querySelector('.u-sheet-x').getBoundingClientRect();
  const pads = [parseFloat(s.paddingLeft), parseFloat(s.paddingRight)];
  return { room: rtl ? pads.reverse() : pads, close: Math.round(end(x, h.getBoundingClientRect())) };
})()`;
const PRICES = `(() => { ${LIB}
  const bad = [], all = [...document.querySelectorAll('.us-page .r5p-sum')].filter(seen);
  for (const e of all) if (!ordered(e)) bad.push(JSON.stringify(e.textContent.trim()) + ': out of order');
  return { bad, read: all.length, own: all.filter((e) => / from /.test(e.textContent)).length };
})()`;

// One app a size: a browser that once emulated a finger keeps no mouse. Each size is a test of its own, so they can run
// side by side (`--test-name-pattern desktop`).
for (const v of VIEWS) test(`right to left and left to right, every surface of the wave, ${v.name}, Dark and Light`, { timeout: 600_000 }, async (t) => {
  const app = await openApp({ realistic: true, width: v.width, height: v.height, hover: !v.finger, signal: t.signal });
  const failures = [];
  const measured = {};
  let pictures = 0;
  try {
    const world = seedDeliverables(app.hub);
    const { project, thread } = world;
    const post = (text, key) => {
      cmd(app.hub, "notice.post", { project, thread, text, key }, thread);
      const n = rows(app.hub, "notice").find((x) => x.text === text);
      assert.ok(n, `${key} posted`);
      return n.id;
    };
    const plain = post(WORDS, "rtl2-plain");
    const filed = post(`${WORDS}\n\nThe file has the rest.`, "rtl2-file");
    cmd(app.hub, "deliverable.pin", { notice: filed, deliverables: [{ deliverable: world.deliverable }] }, thread);
    cmd(app.hub, "notice.post", { project, thread, text: "Launch links for Friday", key: "rtl2-links", links: LINKS }, thread);
    cmd(app.hub, "ask.raise", { thread, title: ASK_TITLE, context: "The old storage is full, so the nightly backups need a new home before Friday.", parts: [{ kind: "approve", action: "Move the backups", does: "Copies every backup to the new storage", where: "All three machines", undo: "Point the job back" }] }, thread);
    const ask = rows(app.hub, "ask").find((a) => a.title === ASK_TITLE)?.id;
    assert.ok(ask, "the ask was raised");
    cmd(app.hub, "wiki.write", { project, slug: SLUG, title: "Wave two", summary: "Rolling back in 3 steps.", body: PAGE, expected_version: 0, change_summary: "New doc" });

    const shot = async (name) => {
      if (!SHOTS) return;
      await app.shot(join(SHOTS, `${name}.png`));
      pictures++;
    };
    const go = async (place) => {
      await app.run(`(window.__pill.go(${J(place)}), true)`);
      await wait(700);
    };
    const escape = async (gone) => {
      await app.run(`document.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true, cancelable: true })), true`);
      if (await app.run(`!!document.querySelector(${J(gone)})`)) await app.run(`document.querySelector(${J(`${gone} .u-sheet-x`)})?.click(), true`);
      await app.until(`!document.querySelector(${J(gone)})`, 8_000);
    };
      for (const [theme, mode] of MODES) {
        const phone = v.name === "phone";
        await app.send("Emulation.setTouchEmulationEnabled", v.finger ? { enabled: true, maxTouchPoints: 5 } : { enabled: false });
        await app.send("Emulation.setEmulatedMedia", { features: pointer(v.finger, mode === "ink" ? "light" : "dark") });
        await app.send("Emulation.setDeviceMetricsOverride", { width: v.width, height: v.height, deviceScaleFactor: 0, mobile: phone });
        await app.send("Page.navigate", { url: "about:blank" });
        await app.send("Page.navigate", { url: `http://127.0.0.1:${app.port}/?mode=${mode}` });
        await app.until(`typeof __pill !== 'undefined' && document.documentElement.dataset.mode === ${J(mode)} && !!document.querySelector('.col, .main') && __pill.the().status.caughtUp`, 40_000);
        /** `read(tag, dir)` and a picture, left to right and then right to left, on what `open` drew. */
        const both = async (surface, open, read, close) => {
          const where = `${surface}-${v.name}-${theme}`;
          try {
            await open();
            for (const dir of ["ltr", "rtl"]) {
              await app.run(`(${dir === "rtl" ? "document.documentElement.dir = 'rtl'" : "document.documentElement.removeAttribute('dir')"}, document.activeElement?.blur?.(), true)`);
              await wait(450);
              const tag = `${where}-${dir}`;
              const got = await read(tag, dir);
              measured[tag] = got;
              for (const b of got?.bad ?? []) failures.push(`${tag}: ${b}`);
              await shot(tag);
              console.log(`read ${tag} ${J({ ...got, bad: got?.bad?.length ?? 0 })}`);
            }
          } catch (e) {
            failures.push(`${where}: ${String(e.message ?? e).slice(0, 400)}`);
          } finally {
            await app.run(`(document.documentElement.removeAttribute('dir'), true)`);
            await close?.().catch((e) => failures.push(`${where} closing: ${String(e.message ?? e).slice(0, 200)}`));
          }
        };
        const need = (ok, what, got) => ok || failures.push(`${what}: ${J(got)}`);

        const everywhere = `document.querySelector('.main.s10h .mhs [role=switch]')`;
        const queue = async (on) => {
          await go({ project: null, screen: { kind: "queue" } });
          await app.until(`!!${everywhere}`, 20_000);
          if ((await app.run(`${everywhere}.getAttribute('aria-checked')`)) !== String(on)) await app.run(`(${everywhere}.click(), true)`);
          await wait(500);
        };
        await both("queue-all", async () => (await queue(true), await app.until(`document.querySelectorAll('.main.s10h .qe').length > 1 && document.querySelectorAll('.main.s10h .qh > .ct').length > 1`, 30_000)), async (tag) => {
          const got = await app.run(QUEUE);
          need(got.read.count > 1 && got.read.name > 1 && got.read.second > 1, `${tag}: too little read`, got);
          return got;
        });
        await both("queue-home", () => queue(false), () => app.run(QUEUE));

        if (phone)
          await both("inbox-notices", async () => {
            await go({ project: null, screen: { kind: "needs" } });
            await app.until(`!!document.querySelector('.main.mbi #mbi-tab-notices')`, 20_000);
            await app.run(`(document.querySelector('.main.mbi #mbi-tab-notices').click(), true)`);
            await app.until(`!!document.querySelector('.main.mbi li[data-notice-id=${J(filed)}] .mbi-att-s')`, 20_000);
          }, async (tag) => {
            const got = await app.run(INBOX);
            need(got.rows > 1, `${tag}: rows`, got);
            return got;
          });
        if (phone)
          await both("inbox-asks", async () => {
            await go({ project: null, screen: { kind: "needs" } });
            await app.run(`(document.querySelector('.main.mbi #mbi-tab-asks')?.click(), true)`);
            await app.until(`!!document.querySelector('.main.mbi .mbi-ask')`, 20_000);
          }, () => app.run(INBOX));

        // Eight days on, by the page's clock alone: the notice is an older one.
        const later = () => app.run(`(() => { globalThis.__now ??= Date.now; Date.now = () => globalThis.__now.call(Date) + 8 * 864e5; return true; })()`);
        const back = () => app.run(`(() => { if (globalThis.__now) Date.now = globalThis.__now; return true; })()`);
        const openFiled = async () => {
          await later();
          await go({ project: null, screen: { kind: "needs", notice: filed } });
          await app.until(`!!document.querySelector('.akn-focus .akv-m time') && !!document.querySelector('.akn-focus .akn-words p')`, 30_000);
          await wait(1200);
        };
        /** Presses the title `sel` names, unless it already shows whole. */
        const whole = async (sel) => {
          await app.run(`([...document.querySelectorAll(${J(sel)})].filter((e) => e.getClientRects().length && !('whole' in e.dataset)).forEach((e) => e.click()), true)`);
          await app.until(`[...document.querySelectorAll(${J(sel)})].some((e) => e.getClientRects().length && 'whole' in e.dataset)`, 10_000);
        };
        await both("notice-file", openFiled, async (tag) => {
          const got = await app.run(PROSE(".akn-focus .akn-words"));
          const when = await app.run(`(() => { ${LIB} const t = document.querySelector('.akn-focus .akv-m time'); return { said: t.textContent.trim(), ordered: ordered(t) }; })()`);
          need((v.finger ? /^\d{1,2} [A-Z][a-z]{2}( \d{4})?, \d{2}:\d{2}$/ : /^\d{1,2} [A-Z][a-z]{2}( \d{4})?$/).test(when.said) && when.ordered, `${tag}: when`, when);
          need(got.read >= 4 && got.stops >= 3, `${tag}: words read`, got);
          const code = await app.run(CODE(".akn-focus .akn-words"));
          need(code.blocks >= 1 && code.lines === 2, `${tag}: code read`, code);
          const title = await app.run(CUT(".akn-focus .akv-t"));
          need(title.read === 1, `${tag}: title read`, title);
          return { ...got, bad: [...got.bad, ...code.bad, ...title.bad], when, code, title };
        }, back);
        await both("notice-whole", async () => (await openFiled(), await whole(".akn-focus .akv-t")), async (tag) => {
          const got = await app.run(SAID(".akn-focus .akv-t"));
          need(got.read === 1 && got.lines >= 1, `${tag}: title read`, got);
          return got;
        }, back);
        // An ask's title is one line, a phone's under its trail: cut at its own end, whole once pressed.
        const openAsk = async () => {
          await go({ project: null, screen: { kind: "needs", ask } });
          await app.until(`[...document.querySelectorAll('.main.akv .akv-t')].some((e) => e.getClientRects().length && e.textContent.trim().startsWith('Move the nightly'))`, 20_000);
        };
        await both("ask-title", openAsk, async (tag) => {
          const got = await app.run(CUT(".main.akv .akv-t"));
          need(got.read === 1 && (v.width > 1000 || got.cut === 1), `${tag}: title read`, got);
          const part = await app.run(SAID(".main.akv .akq-h > .akv-q"));
          need(part.read === 1, `${tag}: the part's heading read`, part);
          return { ...got, bad: [...got.bad, ...part.bad], part };
        });
        await both("ask-whole", async () => (await openAsk(), await whole(".main.akv .akv-t")), async (tag) => {
          const got = await app.run(SAID(".main.akv .akv-t"));
          need(got.read === 1 && (v.width > 1000 || got.lines > 1), `${tag}: title read`, got);
          return got;
        });
        if (!phone)
          await both("inbox-list", async () => {
            await go({ project: null, screen: { kind: "needs" } });
            await app.until(`[...document.querySelectorAll('.main.akn .akno-att-s')].some((e) => e.textContent.trim() === '+2 more')`, 20_000);
            await app.run(`([...document.querySelectorAll('.main.akn .akno-att-s')].find((e) => e.textContent.trim() === '+2 more').scrollIntoView({ block: 'center' }), true)`);
          }, async (tag) => {
            const got = await app.run(`(() => { ${LIB} const all = [...document.querySelectorAll('.main.akn .akno-att-s')].filter((e) => seen(e) && nodes(e).length); return { bad: all.filter((e) => !ordered(e)).map((e) => JSON.stringify(e.textContent) + ': out of order'), read: all.length }; })()`);
            // One line on a desktop, two (never cut at its first words) on a narrower list.
            const previews = await app.run(CUT(".main.akn .akno-pv"));
            need(previews.read >= 1 && (v.width < 1000 || previews.cut >= 1), `${tag}: previews read`, previews);
            return { ...got, bad: [...got.bad, ...(v.width < 1000 ? [] : previews.bad)], previews };
          });

        const row = phone ? `document.querySelector('.main.mbi li[data-notice-id=${J(plain)}] > .mbi-face')` : `document.querySelector('.main.akn li.akno[data-notice-id=${J(plain)}] > .akno-face')`;
        // Where the Inbox opens a notice beside its list (a wide window), a narrower one draws the sheet.
        if (!phone && v.width >= 1240) await app.send("Emulation.setDeviceMetricsOverride", { width: 1200, height: v.height, deviceScaleFactor: 0, mobile: false });
        await both("notice-sheet", async () => {
          await go({ project: null, screen: { kind: "needs" } });
          if (phone) await app.run(`(document.querySelector('.main.mbi #mbi-tab-notices').click(), true)`);
          await app.until(`!!${row}`, 20_000);
          await app.run(`(${row}.click(), true)`);
          await app.until(`!!document.querySelector('.u-sheet.mbi-sheet .mbi-words p')`, 10_000);
        }, async (tag) => {
          const head = await app.run(HEAD(".u-sheet.mbi-sheet"));
          need(J(head) === J(phone ? { room: [16, 4], close: 4 } : { room: [20, 12], close: 12 }), `${tag}: the head's room`, head);
          const got = await app.run(PROSE(".u-sheet.mbi-sheet .mbi-words"));
          const code = await app.run(CODE(".u-sheet.mbi-sheet .mbi-words"));
          need(code.blocks >= 1 && code.lines === 2, `${tag}: code read`, code);
          const title = await app.run(SAID(".u-sheet.mbi-sheet .u-sheet-h > h2"));
          need(title.read === 1, `${tag}: title read`, title);
          return { ...got, bad: [...got.bad, ...code.bad, ...title.bad], head, code, title };
        }, () => escape(".u-sheet.mbi-sheet"));
        await app.send("Emulation.setDeviceMetricsOverride", { width: v.width, height: v.height, deviceScaleFactor: 0, mobile: phone });

        await both("new-project-sheet", async () => {
          await go({ project: null, screen: { kind: "overview" } });
          await app.run(`(document.querySelector('.rail button.npr') ? document.querySelector('.rail button.npr').click() : window.__pillNewProject?.open(), true)`);
          await app.until(`${TEAM} && document.querySelectorAll('.u-sheet.np-sh .np-role').length === 2`, 15_000);
        }, async (tag) => {
          const head = await app.run(HEAD(".u-sheet.np-sh"));
          need(J(head.room) === J(phone ? [16, 4] : [20, 12]), `${tag}: the head's room`, head);
          const help = await app.run(SAID(".np-sh .np-role-h"));
          need(help.read >= 2, `${tag}: role words read`, help);
          return { bad: help.bad, head, help };
        }, () => escape(".u-sheet.np-sh"));

        await both("preapprove-sheet", async () => {
          await go({ project: null, screen: { kind: "assistant", tab: "requests" } });
          await app.until(`[...document.querySelectorAll('.asx .apreb')].some((b) => b.getClientRects().length)`, 20_000);
          await app.run(`([...document.querySelectorAll('.asx .apreb')].find((b) => b.getClientRects().length).click(), true)`);
          await app.until(`!!document.querySelector('.apd .u-sheet-x')`, 10_000);
        }, async (tag) => {
          const head = await app.run(HEAD(".apd"));
          need(J(head.room) === J(phone ? [16, 10] : [20, 12]), `${tag}: the head's room`, head);
          return { ...(await app.run(SAID(".apd .u-sheet-h > h2"))), head };
        }, () => escape(".apd"));

        const list = `document.querySelector('.us-page .r5p')`;
        const editor = `document.querySelector('.us-page .r5p form.r5p-ed')`;
        const prices = async () => {
          await app.run(`(location.hash = '#/settings/models/prices', true)`);
          await app.until(`(${list}?.querySelectorAll('.r5p-pick').length ?? 0) > 1`, 25_000);
        };
        /** A price of the member's own, dated twice: its row says from when, and is cut on a phone. */
        const ownPrice = async () => {
          const model = await app.run(`__pill.the().usageSettings().then((s) => s.models.find((m) => Array.isArray(m) && m[0])[0])`);
          for (const [from, usd_in] of [["2020-01-01", 3], ["2026-06-01", 5]]) await app.run(`__pill.the().usageSettings(${J({ op: "price", model, tier: 0, from, usd_in, usd_out: usd_in * 5 })}).then(() => true)`);
          await app.run(`(location.hash = '#/settings/models', true)`);
          await wait(500);
          await prices();
          await app.until(`!!${list}.querySelector('.r5p-row:has(.r5p-own) .r5p-pick')`, 20_000);
        };
        await both("prices", ownPrice, async (tag) => {
          const got = await app.run(PRICES);
          const cut = await app.run(CUT(".us-page .r5p-sum .u-set-v"));
          need(got.read > 1 && got.own >= 1 && cut.read === got.read && (!phone || cut.cut >= 1), `${tag}: prices read`, { got, cut });
          const notes = await app.run(SAID(".us-page .u-set-lead, .us-page .u-set-none"));
          need(notes.read >= 1, `${tag}: notes read`, notes);
          return { ...got, bad: [...got.bad, ...cut.bad, ...notes.bad], cut: cut.cut, notes };
        });
        await both("price-dated", async () => {
          await ownPrice();
          await app.run(`(${list}.querySelector('.r5p-row:has(.r5p-own) .r5p-pick').click(), true)`);
          await app.until(`${editor}?.querySelectorAll('.r5p-dated .r5p-dr').length === 2 && !!${editor}.querySelector('details.r5p-more:not([open])')`, 15_000);
          await app.run(`(${editor}.querySelector('.r5p-dated').scrollIntoView({ block: 'center' }), true)`);
        }, async (tag) => {
          const got = await app.run(`(() => { ${LIB} const all = [...document.querySelectorAll('.us-page .r5p-dated .r5p-dr')].filter(seen); return { bad: all.filter((e) => !ordered(e)).map((e) => JSON.stringify(e.textContent) + ': out of order'), read: all.length }; })()`);
          const folds = await app.run(FOLDS);
          need(got.read === 2 && folds.open >= 1 && folds.closed >= 1, `${tag}: dated prices and folds read`, { got, folds });
          return { ...got, bad: [...got.bad, ...folds.bad], folds };
        });
        await both("price-date", async () => {
          await prices();
          // The step before leaves its editor open, and a press on an open row closes it.
          if (!(await app.run(`!!${editor}`))) await app.run(`(${list}.querySelector('.r5p-pick').click(), true)`);
          await app.until(`!!${editor}?.querySelector('input[type=date]')`, 10_000);
          await app.run(`(${editor}.scrollIntoView({ block: 'center' }), true)`);
        }, async (tag) => {
          const got = await app.run(`(() => { const s = [...${editor}.querySelectorAll('input[type=date]')].map((i) => getComputedStyle(i).colorScheme); return { scheme: s, device: matchMedia('(prefers-color-scheme: dark)').matches ? 'dark' : 'light' }; })()`);
          const want = mode === "ink" ? "dark" : "light";
          need(got.device !== want && got.scheme.length > 0 && got.scheme.every((s) => s === want), `${tag}: the date field's scheme`, got);
          return got;
        });

        await both("wiki", async () => {
          await go({ project, screen: { kind: "wiki", slug: SLUG } });
          await app.until(`document.querySelectorAll('.wk-md p, .wk-md li').length >= 3`, 30_000);
        }, async (tag) => {
          const got = await app.run(PROSE(".wk-md"));
          need(got.read >= 6 && got.stops >= 3, `${tag}: words read`, got);
          const code = await app.run(CODE(".wk-md"));
          need(code.blocks >= 1 && code.lines === 2, `${tag}: code read`, code);
          return { ...got, bad: [...got.bad, ...code.bad], code };
        });
      }
  } finally {
    await app.close();
    if (SHOTS) writeFileSync(join(SHOTS, `measured-${v.name}.json`), J({ pictures, failures, measured }, null, 2));
  }
  console.log(`pictures ${pictures}`);
  for (const f of failures) console.log(`MISS ${f}`);
  assert.deepEqual(failures, []);
});
