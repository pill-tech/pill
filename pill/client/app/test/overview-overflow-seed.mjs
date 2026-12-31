// The overviews (Home's and a project's) full to the brim, for the runs that hold them to the screen's width:
// overview-overflow.test.mjs (Chrome) and overview-overflow-webkit.mjs (Playwright's WebKit, the iPhone's and iPad's
// engine). What is seeded, how a page is opened on it, what is measured, and what must hold, once for both.
//
// Two projects: one that reads as real work does (long titles, an answer too long for its button and two more after
// it, an outcome with 100 of 250 tasks active and 12 stuck, one put off for later and stuck), and one whose every
// title, line and answer is a single unbroken token (a link, a path, a slug), its own name too. The asks, notices and
// outcomes are the hub's own rows. The threads at work and the 250 tasks are laid over the page's copy (`OVERLAY`): a
// stand-in turn ends in seconds, and what is measured is how the page draws them.

import { cmd, rows } from "./deliverables-seed.mjs";

const J = JSON.stringify;
const made = (o) => o?.result?.output?.row?.id ?? o?.output?.row?.id ?? o?.result?.row?.id ?? o?.row?.id ?? null;

const LINK = "https://github.com/example/harbor/actions/runs/18446744073709551615/job/52518460133?check_suite_focus=true#step:14:2210";
const PATH = "bench/suites/long-horizon-refactor/fixtures/expected-output-cross-family-baseline.json";
const LONG_ANSWER = "4-arm cross-family baseline + Track A (~$1,400–$2,500 across three weeks of runs)";
const PLAIN = "Model evaluations, billing reconciliation & partner reporting";
const TOKEN = "harbor_evaluations_long_horizon_refactor_cross_family_baseline_ledger";

export function seedOverviews(hub) {
  const make = (name, args, thread) => {
    const id = made(cmd(hub, name, args, thread));
    if (!id) throw new Error(`${name}: no row made for ${J(args).slice(0, 200)}`);
    return id;
  };
  if (!rows(hub, "harness").some((h) => h.name === "claude-code")) cmd(hub, "harness.add", { name: "claude-code", version: "1" });
  const choice = (question, label) => ({ kind: "choice", question, options: [{ id: "a", label, consequence: "Runs this week" }, { id: "b", label: "Wait a week", consequence: "Nothing is spent" }], recommended: "a" });
  const context = "The next round of runs waits on this answer, and the numbers it gives go in the partner report on Friday.";
  const wake = Date.now() + 7 * 24 * 3600_000;
  const project = (name, spec) => {
    const id = make("project.create", { name });
    const threads = spec.threads.map(([title, line]) => ({ id: make("thread.create", { project: id, title, harness: "claude-code" }), line }));
    const from = threads[0].id;
    spec.notices.forEach((text, i) => cmd(hub, "notice.post", { project: id, thread: from, text, key: `overview-${i}` }, from));
    const outcomes = spec.outcomes.map(([title, later, tally]) => {
      cmd(hub, "outcome.create", { project: id, title });
      const o = rows(hub, "outcome").find((r) => r.project === id && r.title === title)?.id;
      if (!o) throw new Error(`outcome.create: ${title} not made`);
      if (later) cmd(hub, "outcome.park", { outcome: o, wake });
      return { id: o, tally };
    });
    // Each ask is about a task two others wait on, so its title is followed by "2 behind".
    const file = (title, more = {}) => cmd(hub, "item.file", { project: id, outcome: outcomes[0].id, title, closes_on: { kind: "manual" }, ...more }).result.output.item;
    for (const [title, parts] of spec.asks) {
      const item = file(`Answer: ${title}`);
      for (const n of [1, 2]) file(`After it, ${n}: ${title}`, { waits_on: [{ on: { kind: "item", item } }] });
      cmd(hub, "ask.raise", { thread: from, item, title, context, parts });
    }
    return { id, name, threads, outcomes };
  };
  const plain = project(PLAIN, {
    threads: [
      ["Reconcile the September invoices against the ledger export and flag every line that moved", "Reading bench/suites/long-horizon-refactor/fixtures/expected-output-cross-family-baseline.json."],
      ["Partner report: three weeks of runs", "Checking the twelve tables against last week's figures, newest first, before the report goes out."],
    ],
    asks: [
      ["Which evaluation plan should the next three weeks of runs follow?", [choice("Which plan?", LONG_ANSWER), choice("Which judge?", "Two judges, blind"), choice("Which report?", "Weekly digest")]],
      ["Approve the partner report's cover note before Friday, with the three corrections the bank asked for and the new totals by region", [{ kind: "approve", action: "Use the cover note as drafted", does: "Puts the note on the report's first page.", where: "This project", undo: "Take the note off again.", recommended: "yes" }]],
    ],
    notices: [
      "Nightly export finished: every shard of the cold-storage migration in the second region, with no gaps and no retries at all\n\nThe restore drill read back all twelve tables, newest first.",
    ],
    outcomes: [
      ["Every invoice reconciles to the cent across all currencies, regions and partners before the quarter closes", false, { open: 250, active: 100, stuck: 12 }],
      ["Partner reporting runs itself", false, { open: 9, active: 2, stuck: 0 }],
      ["Move the evaluation archive to the new region without a gap in the nightly runs", true, { open: 18, active: 3, stuck: 12 }],
    ],
  });
  const token = project(TOKEN, {
    threads: [[LINK, `Read ${PATH}`]],
    asks: [
      [LINK, [choice("Which file?", PATH), choice("Which run?", LINK)]],
      [PATH, [{ kind: "text", question: LINK }]],
    ],
    notices: [`${LINK}\n\n${PATH}`],
    outcomes: [
      [LINK, false, { open: 250, active: 100, stuck: 12 }],
      [PATH, true, { open: 128, active: 100, stuck: 28 }],
    ],
  });
  return { plain, token };
}

/** The threads at work and each outcome's tasks, laid over the page's copy: run once a page is up, before it is moved. */
export function OVERLAY(s) {
  const now = Date.now();
  const threads = {};
  const items = {};
  const listed = {};
  for (const p of [s.plain, s.token]) {
    p.threads.forEach((t, i) => (threads[t.id] = { state: "running", running_since: now - (i + 1) * 47 * 60_000, last_line: t.line }));
    listed[p.id] = [];
    for (const { id: outcome, tally } of p.outcomes)
      for (let i = 0; i < tally.open; i++) {
        const id = `itm_overview_${listed[p.id].length}_${p.id}`;
        listed[p.id].push(id);
        items[id] = { id, project: p.id, outcome, title: `Task ${i + 1}`, state: "open", holder: { kind: "agent" }, ...(i < tally.active ? { claim: { thread: p.threads[0].id } } : i < tally.active + tally.stuck ? { stuck: { reason: "Waits on the bank" } } : {}) };
      }
  }
  return `(() => {
    if (window.__overviews) return true;
    window.__overviews = true;
    const p = __pill.the(), threads = ${J(threads)}, items = ${J(items)}, listed = ${J(listed)};
    const over = (kind, k, r) => (kind === 'item' && items[k] ? items[k] : kind === 'thread' && r && threads[k] ? { ...r, ...threads[k] } : r);
    const more = (s) => {
      const w = s?.where ?? {};
      // The page's own list (a project's every task); the sidebar's "Other" asks for those in no outcome.
      if (s?.kind === 'item' && listed[w.project] && Object.keys(w).length === 1) return listed[w.project];
      if (s?.kind === 'thread' && w.state === 'running') return Object.keys(threads).filter((id) => !w.project || ${J({ [s.plain.id]: s.plain.threads.map((t) => t.id), [s.token.id]: s.token.threads.map((t) => t.id) })}[w.project]?.includes(id));
      return [];
    };
    const join = (s, keys) => { const m = more(s); return m.length ? [...new Set([...(keys ?? []), ...m])] : keys; };
    const row = p.row.bind(p), watchRow = p.watchRow.bind(p), list = p.list.bind(p), watchList = p.watchList.bind(p);
    p.row = (kind, k) => over(kind, k, kind === 'item' && items[k] ? null : row(kind, k));
    p.watchRow = (kind, k, fn) => {
      if (kind === 'item' && items[k]) { queueMicrotask(() => fn(items[k])); return () => {}; }
      return watchRow(kind, k, (r) => fn(over(kind, k, r)));
    };
    p.list = (s) => join(s, list(s));
    p.watchList = (s, fn) => watchList(s, (keys) => fn(join(s, keys)));
    return true;
  })()`;
}

/** The overviews opened in turn: Home's, then each project's. `count`: the rows each must have drawn to be measured. */
export const SCREENS = (s, phone) => [
  { name: "project", go: { project: s.plain.id, screen: { kind: phone ? "overview" : "none" } }, asks: 2, outcomes: 3 },
  { name: "project-tokens", go: { project: s.token.id, screen: { kind: phone ? "overview" : "none" } }, asks: 2, outcomes: 2 },
  { name: "home", go: { project: null, screen: { kind: phone ? "overview" : "none" } }, asks: 3, outcomes: 0 },
];

/** Redesigned (`feat:project_overview_v2`), a project's has one list of now at a time, what waits first, and its outcomes in rows of their own. */
export const DRAWN = (screen) =>
  `(() => { const n = (q) => document.querySelectorAll('.app.r27 .gl ' + q).length; if (document.querySelector('.po')) return n('[data-ask-id]') >= ${screen.asks} && n('.gl-do[data-long]') >= 1 && n('.led-go') >= ${screen.outcomes || 1e9} && n('.led-r .gl-st') >= 1 && !document.querySelector('.po .gl-d[data-known=no]'); return n('[data-ask-id]') >= ${screen.asks} && n('.gl-do[data-long]') >= 1 && n('.gl-k') >= ${screen.asks} && n('.gl-a') >= 2 && n('.gl-oc') ${screen.outcomes ? `>= ${screen.outcomes} && n('.gl-st') >= 2` : "== 0"}; })()`;

/** The side a page's words start on, and the sidebar's width that leaves the pane `pane` wide (0: as it opens). */
export const SHAPE = (dir, pane) =>
  `(() => { document.documentElement.dir = ${J(dir)}; const a = document.querySelector('.app.r27'); ${pane ? `a.style.setProperty('--col-w', (innerWidth - 52 - ${pane}) + 'px');` : ""} return document.fonts.ready.then(() => new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(() => r(true))))); })()`;

/**
 * The overview on screen, measured. Every box's own scrollWidth against its clientWidth (what it clips is counted all
 * the same), the page's and the scroller's pushed sideways by hand, and, since a scrollWidth counts nothing past a
 * box's start edge, every element's edges against the pane's.
 */
export const MEASURE = `(() => {
  const gl = document.querySelector('.app.r27 .gl'), li = [...gl.querySelectorAll('.gl-r, .led-r')];
  const v2 = !!gl.closest('.po');
  const pane = gl.closest('.main, .th'), scroller = gl.closest('.pj-gl, .home-msgs');
  const scrollers = [...new Set([document.documentElement, pane, scroller, gl.closest('.home-msgs')].filter(Boolean))];
  const name = (e) => e.tagName.toLowerCase() + (typeof e.className === 'string' && e.className ? '.' + e.className.trim().split(/\\s+/).join('.') : '');
  const seen = (e) => { const r = e.getBoundingClientRect(); return r.width > 0 && r.height > 0 && getComputedStyle(e).clipPath === 'none' && !e.closest('.sr'); };
  const words = (e) => { const r = document.createRange(); r.selectNodeContents(e); return r.getBoundingClientRect(); };
  const wide = [];
  const widths = (es) => { for (const e of es) if (e.scrollWidth > e.clientWidth) wide.push(name(e) + ' ' + e.scrollWidth + '>' + e.clientWidth + ' ' + (e.closest('.gl-r')?.textContent ?? '').slice(0, 40)); };
  widths([...scrollers, gl]);
  // On a wide pane Copy ID stands beside its row, in the overview's own padding (held by the two above, and by "out"
  // below): a row and its list are measured without it.
  const copy = [...gl.querySelectorAll('.cpr')];
  for (const c of copy) c.style.display = 'none';
  widths([...gl.querySelectorAll('.gl-l, .led-l, .nb-seg'), ...li]);
  for (const c of copy) c.style.display = '';
  const pushed = [];
  for (const e of scrollers) for (const x of [9999, -9999]) { const was = e.scrollLeft; e.scrollLeft = x; if (Math.abs(e.scrollLeft) >= 1) pushed.push(name(e) + ' ' + e.scrollLeft); e.scrollLeft = was; }
  const pr = pane.getBoundingClientRect(), out = [];
  const head = pane.querySelector(':scope > :is(.pgh, .mh, .thh)');
  for (const e of [head, ...head.querySelectorAll('*'), ...gl.querySelectorAll('*')]) {
    if (!seen(e) || e.closest('svg') !== null && e.tagName !== 'svg') continue;
    // A summary's words run on under the ellipsis of the one line that cuts them: that line is measured, here and above.
    // Where the summary wraps (a narrow list), its words fit the pane too.
    if (e.matches('.gl-s>bdi') && getComputedStyle(e.parentElement).whiteSpace === 'nowrap' && getComputedStyle(e.parentElement).overflowX !== 'visible') continue;
    const r = e.getBoundingClientRect();
    if (r.left < pr.left - 0.5 || r.right > pr.right + 0.5) out.push(name(e) + ' ' + Math.round(r.left - pr.left) + '..' + Math.round(r.right - pr.right));
  }
  // Two cells of one row whose words run into each other.
  const met = [];
  for (const r of li) {
    const cells = [...r.querySelectorAll('.gl-t, .gl-tag, .gl-of, .gl-st, .gl-n, .gl-e, .gl-a, .gl-k, .gl-d, .gl-do, .led-t, .led-n, .led-grip, .led-c')].filter((e) => seen(e)).map((e) => {
      const box = e.getBoundingClientRect(), w = e.matches('.gl-d, .gl-do, .led-t, .led-grip, .led-c') ? box : words(e), cut = getComputedStyle(e).overflowX !== 'visible';
      return { e, l: cut ? Math.max(w.left, box.left) : w.left, r: cut ? Math.min(w.right, box.right) : w.right, t: cut ? Math.max(w.top, box.top) : w.top, b: cut ? Math.min(w.bottom, box.bottom) : w.bottom };
    });
    cells.forEach((a, i) => cells.slice(i + 1).forEach((b) => {
      if (Math.min(a.r, b.r) - Math.max(a.l, b.l) > 0.5 && Math.min(a.b, b.b) - Math.max(a.t, b.t) > 0.5) met.push(name(a.e) + ' × ' + name(b.e) + ' "' + b.e.textContent + '"');
    }));
  }
  // An answer under its words starts and ends where they may: inset the same from both edges of the row's column.
  const rtl = getComputedStyle(gl).direction === 'rtl', gr = gl.getBoundingClientRect(), gs = getComputedStyle(gl);
  const from = gr.left + gl.clientLeft + parseFloat(gs.paddingLeft), to = gr.left + gl.clientLeft + gl.clientWidth - parseFloat(gs.paddingRight);
  const answers = [...gl.querySelectorAll('.gl-do[data-long]')].map((b) => {
    const r = b.getBoundingClientRect(), row = b.closest('.gl-r'), w = row.querySelector('.gl-w').getBoundingClientRect(), x = b.querySelector('.gl-x');
    const start = (q) => (rtl ? to - q.right : q.left - from), end = (q) => (rtl ? q.left - from : to - q.right);
    return { under: r.top >= w.bottom - 0.5, start: start(r), words: start(w), end: end(r), wordsEnd: end(w), cut: b.querySelector('.one').scrollWidth > b.querySelector('.one').clientWidth, more: x ? { cut: x.scrollWidth > Math.ceil(x.getBoundingClientRect().width), lines: Math.round(x.getBoundingClientRect().height / parseFloat(getComputedStyle(x).lineHeight)) } : null };
  });
  // A row's Copy ID stands clear of its words, whichever side they start on.
  const copies = [...gl.querySelectorAll('.cpr, ol.led-l .led-c')].filter(seen).map((c) => { const r = c.getBoundingClientRect(), row = c.closest('.gl-r, .led-r'); return [...row.querySelectorAll('.gl-t, .led-t, .led-n, .gl-tag, .gl-d, .gl-of, .gl-st')].filter((e) => seen(e)).some((e) => { const w = e.matches('.gl-d, .led-t') ? e.getBoundingClientRect() : words(e), b = e.getBoundingClientRect(); return Math.min(r.right, w.right, b.right) - Math.max(r.left, w.left, b.left) > 0.5 && Math.min(r.bottom, b.bottom) - Math.max(r.top, b.top) > 0.5; }); });
  // Room a row keeps at its end for a Copy ID it never shows (a phone's layout, a finger alone).
  const kept = [...gl.querySelectorAll('.gl-ro')].filter((r) => ![...r.querySelectorAll('.cpr')].some(seen) && (parseFloat(getComputedStyle(r.querySelector('.gl-oc')).paddingInlineEnd) > 8 || parseFloat(getComputedStyle(r.querySelector('.gl-on')).marginInlineEnd) > 0)).length;
  // What an outcome's row flags ends where every other row does; where titles wrap, a mark and a time stand on the first line.
  const endsAt = (e) => { const w = words(e); return Math.round(rtl ? w.left - from : to - w.right); };
  // Redesigned, so it does on one line with no handle after it (a mouse's, 720 and wider); else it follows the count.
  const flags = v2 && (matchMedia('(pointer:coarse)').matches || to - from < 720) ? [] : [...gl.querySelectorAll('.gl-st')].filter(seen).map(endsAt);
  const middle = (r) => (r.top + r.bottom) / 2;
  const low = [...gl.querySelectorAll('.gl-o')].flatMap((o) => { const first = document.createRange(); first.selectNodeContents(o.querySelector('.gl-t')); const y = middle(first.getClientRects()[0]); return [...o.querySelectorAll('.gl-m, .gl-a')].filter(seen).map((e) => Math.round(Math.abs(middle(e.matches('.gl-m') ? e.getBoundingClientRect() : words(e)) - y))); }).filter((d) => d > 1).length;
  // What waits on an ask ("2 behind") is always there to read, and starts a line where the words start. Its number stands
  // before its word on a page of either direction: one box around both says nothing of a number torn from its word.
  const torn = (e) => {
    const walk = document.createTreeWalker(e, NodeFilter.SHOW_TEXT), texts = [];
    while (walk.nextNode()) if (walk.currentNode.data.trim()) texts.push(walk.currentNode);
    const at = (n, i) => { const r = document.createRange(); r.setStart(n, i); r.setEnd(n, i + 1); return r.getBoundingClientRect(); };
    const last = texts.at(-1);
    return at(texts[0], 0).left >= at(last, last.data.trimEnd().length - 1).left;
  };
  const counts = [...gl.querySelectorAll('[data-ask-id]')].map((r) => {
    const w = r.querySelector('.gl-w').getBoundingClientRect();
    const read = [...r.querySelectorAll('.gl-k')].filter(seen).map((e) => ({ k: words(e), torn: torn(e), box: e.closest('.gl-tl, .gl-s').getBoundingClientRect() })).filter(({ k, box }) => k.bottom <= box.bottom + 2 && k.left >= box.left - 0.5 && k.right <= box.right + 0.5);
    const off = read.map(({ k }) => (rtl ? w.right - k.right : k.left - w.left));
    return { read: read.length, off: off[0] ?? null, torn: read.some((c) => c.torn) };
  });
  return { pane: Math.round(pr.width), list: Math.round(to - from), hover: matchMedia('(any-hover:hover)').matches, coarse: matchMedia('(pointer:coarse)').matches, phone: !!gl.closest('.phn'), v2, wide, pushed, out: out.slice(0, 12), met: met.slice(0, 12), answers, copies: copies.length, covered: copies.filter(Boolean).length, kept, counts, flags, low };
})()`;

/** What is wrong with one measure, in words; none when the overview holds. */
export function wrongs(m) {
  const near = (a, b) => Math.abs(a - b) <= 1;
  const found = [];
  for (const w of m.wide) found.push(`wider than itself: ${w}`);
  for (const w of m.pushed) found.push(`scrolls sideways: ${w}`);
  for (const w of m.out) found.push(`past the pane's edge: ${w}`);
  for (const w of m.met) found.push(`run into each other: ${w}`);
  if (m.covered) found.push(`${m.covered} Copy ID buttons over their row's words`);
  const lost = m.counts.filter((c) => c.read !== 1).length;
  if (lost) found.push(`${lost} of ${m.counts.length} asks not saying once what waits on them`);
  for (const c of m.counts) if (c.off > 0.5 && c.off <= 12) found.push(`"behind" starts a line ${c.off}px in from the words`);
  const torn = m.counts.filter((c) => c.torn).length;
  if (torn) found.push(`${torn} of ${m.counts.length} asks with the number after its word ("behind … 2")`);
  // Under 440 a row with a Copy ID keeps its room at the row's end (glance.css). A pane's own scrollbar may come in after.
  if (m.list > 440 || m.phone || !m.hover) for (const f of m.flags) if (Math.abs(f) > 1) found.push(`"stuck" ends ${f}px short of the other rows' edge`);
  if (m.list <= 424 && m.low) found.push(`${m.low} marks or times off their title's first line`);
  if (m.kept) found.push(`${m.kept} rows with room for a Copy ID they never show`);
  for (const a of m.answers) {
    if (a.more?.cut || a.more?.lines > 1) found.push(`an answer's +N cut or wrapped: ${J(a)}`);
    if (a.end < -0.5) found.push(`an answer past the words' end edge: ${J(a)}`);
    if (!a.under) continue;
    if (!near(a.start, a.words)) found.push(`an answer off its words' start edge: ${J(a)}`);
    if (a.cut && !(near(a.end, 0) && near(a.end, a.wordsEnd))) found.push(`a cut answer off its words' end edge: ${J(a)}`);
  }
  // Under 440 the answer goes below. A pane's own scrollbar (up to 16px) may come in after that was settled: not held there.
  if (m.list <= 424 && !m.answers.every((a) => a.under)) found.push("a long answer beside its words in a narrow list");
  return found;
}
