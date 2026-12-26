// What `uux-row-alignment-live.test.mjs` and `uux-row-alignment-shots.mjs` share (itm_01MA5ACWNSHNSHREE8HKRKZEK4): the
// four views (the desktop under a mouse; both iPads and the phone under a finger), how a view is opened, the rows a
// screen is measured on, and the probe that measures them in the page.
//
// A row is measured as the eye reads it: the middle of its words' first line (the text's own box, from a Range, so a
// clamp, a wrap or a padded box cannot move it) against the middle of each thing the row ends with (a count, a time, a
// mark, Draft, a Dismiss, a chevron); a text one by its own words' first line too. And where a row is taller than its
// words, the room above them against the room below.

import { PHONE_MAX } from "./browser.mjs";

const J = JSON.stringify;

export const VIEWS = [
  { name: "desktop", width: 1440, height: 900, finger: false },
  { name: "ipad-landscape", width: 1376, height: 1032, finger: true },
  { name: "ipad-portrait", width: 834, height: 1194, finger: true },
  { name: "phone", width: 390, height: 844, finger: true },
];

/** A centre within this of the words' first line's centre is on it (a device pixel at 2x, and a half for rounding). */
export const TOLERANCE = 1.5;

/** Open `hash` (or the app's landing) in `view` and `mode`, the pointer said outright, and wait for `ready`. */
export async function go(app, view, mode, hash = "", ready = "") {
  if ((app.touch ?? false) !== view.finger) {
    // Sent only when it changes: a second `enabled: false` in one Chrome leaves it with no pointer at all.
    await app.send("Emulation.setTouchEmulationEnabled", view.finger ? { enabled: true, maxTouchPoints: 5 } : { enabled: false });
    app.touch = view.finger;
  }
  const m = (hover, pointer) => [
    { name: "hover", value: hover },
    { name: "pointer", value: pointer },
    { name: "any-hover", value: hover },
    { name: "any-pointer", value: pointer },
  ];
  await app.send("Emulation.setEmulatedMedia", { features: view.finger ? m("none", "coarse") : m("hover", "fine") });
  await app.send("Emulation.setDeviceMetricsOverride", { width: view.width, height: view.height, deviceScaleFactor: 2, mobile: view.width <= PHONE_MAX });
  await app.send("Page.navigate", { url: `http://127.0.0.1:${app.port}/?mode=${mode}${hash}` });
  await app.until(`document.documentElement.dataset.mode === ${J(mode)} && !!document.querySelector('.bd .app')`, 30_000);
  if (ready) await app.until(ready, 20_000).catch(() => {});
  await app.run(`document.fonts.ready.then(() => new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(() => r(true)))))`);
  // A mouse resting over a row hides its time for the row's actions: move it away.
  if (!view.finger) await app.send("Input.dispatchMouseEvent", { type: "mouseMoved", x: view.width - 2, y: view.height - 2 });
}

// ---- the probe ------------------------------------------------------------------------------------------------------

/** In-page helpers: where an element's first line of words is, and its box's middle. */
const HELPERS = `
  const shown = (el) => !!el && el.getClientRects().length > 0 && getComputedStyle(el).visibility !== 'hidden' && el.getBoundingClientRect().width > 0;
  const box = (el) => el.getBoundingClientRect();
  const mid = (el) => { const b = box(el); return b.top + b.height / 2; };
  /** The first line of an element's words: the union of its text's line boxes that start on the first one. */
  const line1 = (el) => {
    const r = document.createRange();
    r.selectNodeContents(el);
    const rects = [...r.getClientRects()].filter((x) => x.width > 0 && x.height > 0);
    if (!rects.length) return { mid: mid(el), lines: 0 };
    const top = Math.min(...rects.map((x) => x.top));
    const first = rects.filter((x) => x.top < top + 6);
    const t = Math.min(...first.map((x) => x.top)), b = Math.max(...first.map((x) => x.bottom));
    // A line is 20px: a 16px glyph box is one, a second line's box ends ~36px under the first's top.
    return { mid: (t + b) / 2, lines: Math.max(1, Math.round((Math.max(...rects.map((x) => x.bottom)) - top) / 20)) };
  };
  /** Its words' first line if it has words, else its box (a mark, an icon). */
  const at = (el) => (el.textContent.trim() ? line1(el).mid : mid(el));
  const r1 = (n) => Math.round(n * 10) / 10;
  /** The phone's frame (.app.phn): it draws its own Inbox and routines, so no desktop fixture is mounted there. */
  const phone = !!document.querySelector('.bd .app.phn') || innerWidth <= 600;
  /** A measure taken on a mounted copy says so in its kind, apart from the rows the app drew. */
  const fx = (where, made, more) => (made ? where + ' (fixture' + (more ? ', ' + more : '') + ')' : where);
  const out = [];
  /** One thing a row ends with, against the row's first line. */
  const pair = (where, rowEl, wordsEl, endEl, extra = {}) => {
    if (!shown(wordsEl) || !shown(endEl)) return;
    const l = line1(wordsEl);
    out.push({ where, row: (wordsEl.textContent || '').trim().slice(0, 36), end: String(endEl.getAttribute('class') || endEl.tagName).split(' ').slice(0, 2).join('.'), delta: r1(at(endEl) - l.mid), lines: l.lines, ...extra });
  };
  /** The room above a row's contents against the room below, where the row is taller than they are. */
  const room = (where, rowEl, partsSel, label) => {
    if (!shown(rowEl)) return;
    const b = box(rowEl);
    const cs = getComputedStyle(rowEl);
    const parts = [...rowEl.querySelectorAll(partsSel)].filter(shown).map(box);
    if (!parts.length) return;
    const top = Math.min(...parts.map((p) => p.top)) - b.top - parseFloat(cs.borderTopWidth);
    const bottom = b.bottom - Math.max(...parts.map((p) => p.bottom)) - parseFloat(cs.borderBottomWidth);
    out.push({ where, row: (label || rowEl.textContent || '').trim().slice(0, 36), end: 'room', delta: r1(top - bottom), top: r1(top), bottom: r1(bottom), h: r1(b.height) });
  };
`;

const LONG = "Reconcile the payout batches against the bank files and list every unmatched line";

/**
 * The sidebar's rows as drawn, and four more made from them so every kind is there whatever the seed holds (each a
 * copy of a real row, its classes kept, put beside it and taken away after): a nav row's count on a wrapped name, a
 * thread's time on a wrapped title, a running thread (the mark where the time was) one-line and wrapped, and Draft.
 */
export const SIDEBAR = `(() => {
  ${HELPERS}
  document.querySelectorAll('[data-uux-align]').forEach((e) => e.remove());
  const col = [...document.querySelectorAll('.bd .app .col')].find(shown);
  if (!col) return { out, made: 0, note: 'no sidebar column on screen' };
  const rows = () => [...col.querySelectorAll('li')].filter((li) => shown(li.querySelector(':scope>.row>.one')));
  let made = 0;
  const copy = (li, edit) => { const c = li.cloneNode(true); c.setAttribute('data-uux-align', ''); c.removeAttribute('data-thread-id'); c.removeAttribute('data-row-id'); edit(c); li.after(c); made++; return c; };
  const words = (c, t) => { const one = c.querySelector(':scope>.row>.one'); [...one.childNodes].filter((n) => n.nodeType === 3).forEach((n) => n.remove()); one.append(t); };
  const nav = rows().find((li) => !li.matches('.trw') && li.querySelector(':scope>.row>:is(.rc,.np)'));
  if (nav) copy(nav, (c) => words(c, 'Routines that ' + ${J(LONG)}));
  const thread = rows().find((li) => li.matches('.trw') && li.querySelector(':scope>.tr-at'));
  if (thread) {
    copy(thread, (c) => words(c, ${J(LONG)}));
    const running = (c) => { c.querySelector(':scope>.tr-at')?.remove(); c.querySelector(':scope>.row>.mk')?.remove(); const mk = document.createElement('span'); mk.className = 'mk'; mk.title = 'Running'; mk.innerHTML = '<span class="run mv"><i></i></span>'; c.querySelector(':scope>.row').append(mk); };
    copy(thread, (c) => { running(c); words(c, 'Running, one line'); });
    copy(thread, (c) => { running(c); words(c, 'Running: ' + ${J(LONG)}); });
    copy(thread, (c) => { const d = document.createElement('span'); d.className = 'dft'; d.textContent = 'Draft'; c.querySelector(':scope>.row>.one').after(d); words(c, 'With a draft'); });
  }
  for (const li of rows()) {
    const row = li.querySelector(':scope>.row');
    const one = row.querySelector(':scope>.one');
    const kind = li.matches('.trw') ? 'discussion' : li.matches('.ndr') ? 'draft' : li.closest('ol.ord') ? 'outcome' : 'nav';
    const made = li.hasAttribute('data-uux-align');
    for (const e of [...row.querySelectorAll(':scope>:is(.rc,.np,.mk,.dft)'), ...li.querySelectorAll(':scope>:is(.tr-at,.wk)')]) pair(fx('sidebar ' + kind, made), row, one, e);
    if (line1(one).lines === 1) room(fx('sidebar ' + kind, made), row, ':scope>.one', one.textContent);
  }
  return { out, made };
})()`;

/** Routines' list: each routine's columns on its name's first line, and its contents in the row's middle. */
export const ROUTINES = `(() => {
  ${HELPERS}
  for (const row of document.querySelectorAll('.rt-row')) {
    const name = row.querySelector('.rt-n .rn');
    for (const e of row.querySelectorAll(':scope>.rt-c2>.rt-steps, :scope>.rt-c3>span:first-child, :scope>.rt-c4>span:first-child, :scope>.rt-c5>span:first-child')) if (e.textContent.trim()) pair('routines row', row, name, e);
    room('routines row', row, ':scope>*>*', name?.textContent);
  }
  return { out };
})()`;

/**
 * A routine's runs: when, how it went, the chevron, on one line; and the room above and below. A routine the seed never
 * ran has none, so a ledger is mounted in its pane as Runs.tsx draws one (`.rt-led > li button.rt-run`), one run with
 * a one-line outcome and one whose outcome wraps.
 */
export const RUNS = `(() => {
  ${HELPERS}
  document.querySelectorAll('[data-uux-align]').forEach((e) => e.remove());
  let made = 0;
  if (!phone && ![...document.querySelectorAll('.rt-run')].some(shown)) {
    const host = [...document.querySelectorAll('.rt-pane')].find(shown) ?? [...document.querySelectorAll('.main')].find(shown);
    if (host) {
      const ic = '<svg class="u-ic" viewBox="0 0 16 16" width="16" height="16"></svg>';
      const run = (when, line, by) => '<li><button type="button" class="rt-run"><span class="rt-rw num">' + when + '</span><span class="rt-ro">' + ic + '<span>' + line + '</span></span><span class="rt-rs">' + by + '</span><svg class="u-ic rt-chev" viewBox="0 0 16 16" width="16" height="16"></svg></button></li>';
      const ul = document.createElement('ul');
      ul.className = 'rt-led';
      ul.setAttribute('data-uux-align', '');
      // The pane's own measures (runs2.css .rt-pane), said again in case the pane is not where it is mounted.
      ul.style.cssText = '--rt-when:44px;--rt-ic:24px;margin:0;padding:0;list-style:none';
      ul.innerHTML = run('Today 09:00', 'Finished', 'Its schedule') + run('Yesterday 09:00', 'Finished with 3 unmatched payouts listed for the finance team to reconcile against the bank files', 'Its schedule');
      host.prepend(ul);
      made = 2;
    }
  }
  for (const row of document.querySelectorAll('.rt-run')) {
    const when = row.querySelector('.rt-rw');
    const m = row.closest('[data-uux-align]') !== null;
    for (const e of row.querySelectorAll(':scope>.rt-ro, :scope>.rt-rs, :scope>.rt-chev')) pair(fx('routine run', m), row, when, e.matches('.rt-ro') ? (e.querySelector(':scope>span') ?? e) : e);
    room(fx('routine run', m), row, ':scope>*', when?.textContent);
  }
  return { out, made };
})()`;

/**
 * Inbox notices: the mark and Dismiss on the title's first line. Where the seed's notices are not listed (they wait for
 * their posting threads), a list is mounted in the Inbox's own column (`.akn-l`, the `um-needs` container whose width
 * picks the one-line or two-line row) as NeedsYou.tsx's NoticeRow draws it: a one-line title and one with a preview.
 */
export const NOTICES = `(() => {
  ${HELPERS}
  document.querySelectorAll('[data-uux-align]').forEach((e) => e.remove());
  if (phone) {
    // The phone's Inbox (MobileInbox.tsx): each row's first line (.mbi-m) is its project's mark, who, the time and, on a
    // notice, Dismiss; all on who's line. Measured as the app drew them, never a fixture.
    for (const li of document.querySelectorAll('.mbi .mbi-r')) {
      const m = li.querySelector(':scope>.mbi-m'), who = m?.querySelector(':scope>.mbi-who');
      if (!who) continue;
      const kind = li.matches('.mbi-no') ? 'inbox notice (phone)' : 'inbox ask (phone)';
      for (const e of m.querySelectorAll(':scope>:is(.mbi-pi,.mbi-at,.mbi-dx)')) pair(kind, m, who, e);
    }
    return { out, made: 0, note: JSON.stringify({ tabs: [...document.querySelectorAll('.mbi-tab')].map((t) => t.textContent.trim()), rows: document.querySelectorAll('.mbi .mbi-r').length }) };
  }
  const seen = { akn: !!document.querySelector('.akn'), list: !!document.querySelector('.akn-l'), group: !!document.querySelector('.akno-g'), rows: document.querySelectorAll('ul.al.akrl>li.akno').length, nil: document.querySelector('.akn .nil')?.textContent ?? null };
  let made = 0;
  if (![...document.querySelectorAll('ul.al.akrl>li.akno')].some(shown)) {
    // Inside the Inbox's column, the um-needs container itself, so its width picks the one-line (900 and up) or the
    // two-line row as it does for the app's own rows.
    const host = [...document.querySelectorAll('.akn .akn-l')].find(shown);
    if (host) {
      const ic = '<svg class="ic s" viewBox="0 0 16 16" width="16" height="16"></svg>';
      const row = (t, pv) => '<li class="akr akno"><button type="button" class="ar akno-face"><span class="akr-pi" aria-hidden="true">' + ic + '</span><span class="akno-w"><span class="akno-t">' + t + '</span>' + (pv ? '<span class="akno-pv">' + pv + '</span>' : '') + '</span><span class="l2"><span class="akr-who">Payouts</span></span><span class="akr-at num">2h</span></button><button type="button" class="u-ib ib akno-x" aria-label="Dismiss">' + ic + '</button></li>';
      const ul = document.createElement('ul');
      ul.className = 'al akrl akno-l';
      ul.setAttribute('data-uux-align', '');
      ul.innerHTML = row('Nightly QA run passed', '') + row('Batch 4471 failed at the bank', 'The bank refused 3 payouts; they are queued for the next window.');
      host.prepend(ul);
      made = 2;
    }
  }
  for (const li of document.querySelectorAll('ul.al.akrl>li.akno')) {
    const face = li.querySelector(':scope>.akno-face');
    const t = face?.querySelector('.akno-t');
    if (!t) continue;
    const wide = getComputedStyle(face).gridTemplateAreas.split('"').filter((s) => s.trim()).length === 1;
    const kind = li.closest('[data-uux-align]') ? fx('inbox notice', true, wide ? 'wide' : 'narrow') : 'inbox notice' + (wide ? ' (wide)' : ' (narrow)');
    pair(kind, face, t, li.querySelector(':scope>.akno-x'));
    pair(kind, face, t, face.querySelector(':scope>.akr-pi'));
    if (wide) pair(kind, face, t, face.querySelector(':scope>.akr-at'));
  }
  // Each row's height, with what it holds: a wide row stays compact (desktop-notices-e2e: 64 at most, 96 with a file).
  const heights = [...document.querySelectorAll('ul.al.akrl>li.akno>.akno-face')].filter(shown).map((f) => ({ wide: getComputedStyle(f).gridTemplateAreas.split('"').filter((x) => x.trim()).length === 1, pv: shown(f.querySelector('.akno-pv')), att: shown(f.querySelector('.akno-att')), h: r1(box(f).height) }));
  return { out, made, heights, note: JSON.stringify(seen) };
})()`;

/** An ask's options: the mark on the option's first line, and the room above and below. */
export const OPTIONS = `(() => {
  ${HELPERS}
  for (const o of document.querySelectorAll('.aop .aop-o')) {
    const b = o.querySelector('.aop-l>b');
    const m = o.querySelector('.aop-m'), l = o.querySelector('.aop-l');
    pair('ask option', o, b, m, b && m && l ? { font: getComputedStyle(b).font, lh: getComputedStyle(l).lineHeight, lH: r1(box(l).height), bTop: r1(box(b).top - box(o).top), mTop: r1(box(m).top - box(o).top), host: o.closest('.akq') ? 'akq' : (o.closest('[class]')?.className ?? '') } : {});
    room('ask option', o, ':scope>:not(input)', b?.textContent);
  }
  return { out };
})()`;

/** The phone's machines: the state, the mark and (with no facts under the name) the chevron and More on the name. */
export const PLACES = `(() => {
  ${HELPERS}
  for (const p of document.querySelectorAll('.plc2 .pls-nodes li.ndr-p .pnm-p')) {
    const an = p.querySelector(':scope>.an');
    const name = an?.querySelector('.pnm-h>.one');
    if (!name) continue;
    const facts = shown(an.querySelector('.pmeta'));
    pair('places machine', an, name, an.querySelector(':scope>.pnm-ic'), { facts });
    pair('places machine', an, name, an.querySelector(':scope>.pst-w'), { facts });
    if (!facts) {
      pair('places machine', an, name, an.querySelector(':scope>.cv'), { facts });
      pair('places machine', an, name, p.querySelector(':scope>.us-more'), { facts });
      room('places machine', an, ':scope>*', name.textContent);
    }
  }
  return { out };
})()`;

/** A Settings code line, mounted in the page as Form.tsx's LCode draws it (Copy is the kit's), one line and wrapped. */
export const CODE = `(() => {
  ${HELPERS}
  document.querySelectorAll('[data-uux-align]').forEach((e) => e.remove());
  const host = [...document.querySelectorAll('.us-page, .main')].find(shown) ?? document.body;
  const box2 = document.createElement('div');
  box2.setAttribute('data-uux-align', '');
  box2.style.cssText = 'display:grid;gap:8px;max-width:360px;margin:8px 0';
  const copyBtn = '<button type="button" class="u-ib u-copy" aria-label="Copy"><svg class="u-ic" viewBox="0 0 16 16" width="16" height="16"></svg></button>';
  box2.innerHTML = '<div class="us-code" role="group" aria-label="One line"><code>pill skill add ~/skills/payouts</code>' + copyBtn + '</div>' +
    '<div class="us-code" role="group" aria-label="Wrapped"><code>pill skill add ~/skills/payouts/reconcile-the-batches-against-the-bank-files-and-list-unmatched</code>' + copyBtn + '</div>';
  host.prepend(box2);
  for (const c of box2.querySelectorAll('.us-code')) pair('settings code (fixture)', c, c.querySelector('code'), c.querySelector('.u-copy'));
  return { out };
})()`;

export const CLEAN = `(() => { document.querySelectorAll('[data-uux-align]').forEach((e) => e.remove()); return true; })()`;

/** The screens, in the order they are opened: each one's hash, what says it is drawn, and its probe. */
export const SCREENS = [
  { name: "sidebar", hash: "", ready: `!!document.querySelector('.col li.trw .tr-at') || !!document.querySelector('.col li .row .rc')`, probe: SIDEBAR },
  { name: "routines", hash: "#/runs", ready: `!!document.querySelector('.rt-row') || !!document.querySelector('.rt-phl')`, probe: ROUTINES },
  { name: "inbox", hash: "#/inbox", ready: `!!document.querySelector('.akno-g, ul.al.akrl>li, .mbi .mbi-r')`, probe: NOTICES },
  { name: "places", hash: "#/settings/places", ready: `!!document.querySelector('.plc2')`, probe: PLACES, phone: true },
  { name: "settings-code", hash: "#/settings/general", ready: `!!document.querySelector('.us-page')`, probe: CODE },
];

/** Open the first routine (from its list) and wait for its runs; true when a run is drawn. */
export const OPEN_ROUTINE = `(() => { const a = document.querySelector('.rt-row, .rt-phl a, .rt-phl [role=link], .rt-phl button'); a?.click(); return !!a; })()`;
/** The phone's Inbox on its Notices tab; true when the tab is there and was not already chosen. */
export const OPEN_PHONE_NOTICES = `(() => { const t = [...document.querySelectorAll('.mbi-tab')].find((b) => /Notices/.test(b.textContent)); if (!t || t.getAttribute('aria-selected') === 'true') return false; t.click(); return true; })()`;
/** The Inbox's Notices fold, opened where it is folded; true when the fold is there. */
export const OPEN_NOTICES = `(() => { const b = document.querySelector('.akno-g .fw[aria-controls="g-notices"]'); if (b && b.getAttribute('aria-expanded') === 'false') b.click(); return !!b; })()`;
/** The rich seed's asks with a choice (demo/rich.mjs), by their titles. */
const CHOICES = ["Retry window for failed payouts?", "Round FX fees per payout?", "Which currencies batch first?", "Which tone for the refund page?", "Book Wednesday 08:30?"];
/** Open an ask with a choice by its address (`#/inbox/<ask>`); true when one is listed. */
export const OPEN_ASK = `(() => {
  const rows = [...document.querySelectorAll('li[data-ask-id]')];
  const li = rows.find((l) => ${JSON.stringify(CHOICES)}.some((t) => l.textContent.includes(t))) ?? rows[0];
  if (!li) return false;
  location.hash = '#/inbox/' + encodeURIComponent(li.dataset.askId);
  return true;
})()`;
