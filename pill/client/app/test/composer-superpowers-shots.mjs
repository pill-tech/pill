// Pictures of the composer superpowers (waves/active #45451) for looking at by eye (the 4-layer UI gate's layer 3), on
// the real app against a real hub: the `/` list open in a project's thread, Smart Paste's chips in the words
// (Log A and Log B) and a paste open in its editor, the same chips in the message once sent and the page loaded again
// (and a paste sent alone, and one under the mouse) and one open to read, the snippets' modal (a sheet on a phone) with one, a few and many, with
// a draft to keep, with none and with none found, a snippet written and changed, each with the keyboard up too and under
// an iPad's trackpad, and `/` at Home and on a new
// discussion, on a desktop (1440 by 900), an iPad on its side
// (1194 by 834, a finger) and upright (834 by 1194, a finger) and a phone (390 by 844, a finger), in Dark and in Light.
// Each picture is checked as it is shot: nothing runs past the screen sideways, under a finger every control drawn is a
// 44px target, and an editor's words keep their own size under a finger. A failed check is named in
// manifest.json and the script exits 1 once every picture is taken.
//
//   CHROME=… node test/composer-superpowers-shots.mjs <folder> [states]
//
// `states`: only these (`snippets-one,snippet-new`), or every one starting so (`snippet*`); left out, all of them.
// Writes <device>-<state>-<mode>.png and manifest.json.

import { mkdirSync, writeFileSync } from "node:fs";
import { join, resolve } from "node:path";
import { TRACKPAD_FLAGS } from "./alx-chips.mjs";
import { openApp, ownThread } from "./browser.mjs";

const J = JSON.stringify;
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const out = resolve(process.argv[2] ?? "composer-superpowers-shots");
mkdirSync(out, { recursive: true });

/** The snippets' modal (waves/active #72710): its list in each state it has, a new one (the draft saved as one), one changed and one refused. */
const SNIPPETS_STATES = ["snippets-one", "snippets-few", "snippets", "snippets-draft", "snippets-empty", "snippets-empty-draft", "snippets-none", "snippets-long", "snippet-new", "snippet-edit", "snippet-edit-long", "snippet-required"];
/** With the keyboard up: the list filtered from, none found, and a new one's words being typed. */
const KB_STATES = ["snippets-kb", "snippets-none-kb", "snippet-new-kb"];
const STATES = ["slash", "paste-inline", "paste-modal", "paste-sent", "paste-sent-alone", "paste-sent-modal", ...SNIPPETS_STATES];
/** A mouse's alone: a sent chip under it. */
const HOVER = "paste-sent-hover";
/** The rest of the inventory (Step 0): `/` in a Home thread and on a new discussion. */
const MORE = ["slash-home", "slash-new"];
const only = (process.argv[3] ?? "").split(",").filter(Boolean);
const wanted = (state) => !only.length || only.some((o) => (o.endsWith("*") ? state.startsWith(o.slice(0, -1)) : state === o));
const DEVICES = [
  { name: "desktop", width: 1440, height: 900, touch: false, mobile: false, states: [...STATES, HOVER, "snippets-hover", ...MORE] },
  { name: "ipad-landscape", width: 1194, height: 834, touch: true, mobile: false, kb: 426, states: [...STATES, ...KB_STATES] },
  // The least an iPad on its side leaves over its keys and their bar (Review 1, P2-3).
  { name: "ipad-landscape-352", width: 1194, height: 834, touch: true, mobile: false, kb: 352, states: KB_STATES },
  { name: "ipad-portrait", width: 834, height: 1194, touch: true, mobile: false, kb: 794, states: [...STATES, ...KB_STATES, ...MORE] },
  { name: "phone", width: 390, height: 844, touch: true, mobile: true, kb: 500, states: [...STATES, ...KB_STATES, ...MORE, "paste-modal-kb"] },
  { name: "phone-375", width: 375, height: 667, touch: true, mobile: true, kb: 407, states: ["snippets-one", "snippet-new", ...KB_STATES] },
  // On its side with the keys up less is left than a card and the foot: all of it scrolls (`side`).
  { name: "phone-side", width: 844, height: 390, touch: true, mobile: true, kb: 190, side: true, states: KB_STATES },
  // A narrow window with a mouse: the phone's frame, no finger.
  { name: "desktop-narrow", width: 560, height: 800, touch: false, mobile: false, states: ["snippets-long", "snippets-hover"] },
  // A tall desktop: the paste editor fits the sheet, its actions on screen (Opus 5.6 polish M1).
  { name: "desktop-tall", width: 1440, height: 1200, touch: false, mobile: false, states: ["paste-modal"] },
];
/** An iPad with a keyboard's trackpad, and a laptop with a touchscreen: a pointer is said at Chrome's launch, so each has a Chrome of its own. */
const TRACKPAD = { name: "ipad-trackpad", width: 1194, height: 834, touch: false, trackpad: true, mobile: false, states: ["snippets-one", "snippets", "snippets-hover", "snippet-edit"] };
const TOUCH_LAPTOP = { name: "laptop-touch", width: 1440, height: 900, touch: false, touchscreen: true, mobile: false, states: ["snippets-few"] };
const TOUCH_LAPTOP_FLAGS = ["--blink-settings=primaryHoverType=2,availableHoverTypes=2,primaryPointerType=4,availablePointerTypes=6"];
const MODES = ["dark", "light"];

const lines = (n, f) => Array.from({ length: n }, (_, i) => f(i)).join("\n");
const LOG = lines(84, (i) => `2026-12-21T10:${String(Math.floor(i / 60)).padStart(2, "0")}:${String(i % 60).padStart(2, "0")}Z INFO hub::sync: tick ${i} rev=${8291000 + i}`);
const JSON_PASTE = JSON.stringify({ items: Array.from({ length: 18 }, (_, i) => ({ id: `itm_${i}`, state: i % 3 ? "open" : "done" })) }, null, 2);
const pastes = (texts) => texts.map((text, i) => ({ id: `sp_shot${i}`, text, at: 1797878000000 + i }));
/** Two long pastes as chips in the words: Log A and Log B. */
const INLINE_WORDS = "This is Log A: [[pill:paste:sp_shot0]] and this is Log B: [[pill:paste:sp_shot1]]";
const SNIPPETS = [
  { id: "snp_shot_1", title: "Release checklist", slug: "release", body: "Release checklist\n- Version bumped\n- What's New drafted\n- Redpill soak 24h\n- Owner sign-off\n- {{cursor}}", createdAt: 1, updatedAt: 1 },
  { id: "snp_shot_2", title: "Bug report", slug: "bug", body: "Steps:\n1. {{cursor}}\nExpected:\nActual:", createdAt: 2, updatedAt: 2 },
  { id: "snp_shot_3", title: "Review ask", slug: "review", body: "Please review base..head with receipts.", createdAt: 3, updatedAt: 3 },
];
const snippet = (n, title, slug, body) => ({ id: `snp_shot_${n}`, title, slug, body, createdAt: n, updatedAt: n });
/** Enough to filter and to scroll: a long title, a long slug, one with no slug, one line and many. */
const MANY = [
  ...SNIPPETS,
  snippet(4, "Standup", "standup", "Yesterday, today, blockers. Three bullets at most, links over prose."),
  snippet(5, "Interview notes for the platform engineering loop, second round", "interview-notes-platform-second", "Candidate: {{cursor}}\nSignals:\nConcerns:\nRecommendation:"),
  snippet(6, "Summarise this thread for someone who was away", "", "Summarise this thread for someone who was away all week. Lead with what was decided and why, then what is still open and who holds it, then anything that needs an answer from me before Friday."),
  snippet(7, "Migration plan", "migrate", "# Migration plan\n\n- [ ] Freeze writes\n- [ ] Backfill\n- [ ] Compare row counts\n- [ ] Cut over\n- [ ] Watch for an hour"),
  snippet(8, "Weekly update", "weekly", "Shipped:\nNext:\nRisks:"),
];
/** The owner's own case: one, of one line. */
const ONE = [snippet(1, "Test", "test", "Run the full suite and post the receipts here.")];
const KEPT = { "snippets-one": ONE, snippets: MANY, "snippets-none": MANY, "snippets-kb": MANY, "snippets-none-kb": MANY, "snippets-long": [MANY[4], MANY[0]], "snippet-edit-long": MANY.slice(0, 5), "snippets-empty": [], "snippets-empty-draft": [] };
const DRAFT = "Release notes for the hub";
/** The states with a filter: as many as it takes, or the words typed in it. */
const FILTERED = ["snippets", "snippets-none", "snippets-kb", "snippets-none-kb"];

/** Overflow sideways; under a finger every visible control in the tray, the list and the modal under 44px on a side; an editor's font. */
const CHECK = `(() => {
  const vis = (b) => b.getClientRects().length && getComputedStyle(b).visibility !== 'hidden' && !b.closest('[hidden]');
  // A control's box, with the reach an ::after of its own adds round it (the filter's Clear).
  const reach = (b) => { const r = b.getBoundingClientRect(); const a = getComputedStyle(b, '::after'); if (a.content === 'none' || a.position !== 'absolute') return r; const o = (v) => Math.max(0, -parseFloat(v) || 0); return { width: r.width + o(a.left) + o(a.right), height: r.height + o(a.top) + o(a.bottom) }; };
  const small = [...document.querySelectorAll('.pm-sheet button, .pm-sheet textarea, .slp [role=option], .snp-sheet button, .snp-sheet input, .snp-sheet textarea')]
    .filter(vis)
    .map((b) => { const r = reach(b); return { c: (b.getAttribute('aria-label') || b.textContent.trim() || b.className).toString().slice(0, 40), w: Math.round(r.width), h: Math.round(r.height) }; })
    .filter((r) => r.w < 43.5 || r.h < 43.5);
  const rgb = (c) => { const v = document.createElement('canvas').getContext('2d', { willReadFrequently: true }); v.fillStyle = c; v.fillRect(0, 0, 1, 1); return [...v.getImageData(0, 0, 1, 1).data].slice(0, 3); };
  const chips = [...document.querySelectorAll('.rte .ich[data-type="paste"]')];
  const comp = document.querySelector('.cmp .comp')?.getBoundingClientRect();
  const msgs = document.querySelector('.msgs')?.getBoundingClientRect();
  const pop = document.querySelector('.slp')?.getBoundingClientRect();
  const font = (sel) => (document.querySelector(sel) ? getComputedStyle(document.querySelector(sel)).fontSize : null);
  return {
    overflow: document.documentElement.scrollWidth - innerWidth,
    small,
    coarse: matchMedia('(pointer: coarse)').matches,
    chips: chips.map((c) => c.querySelector('.icht')?.textContent ?? ''),
    chipRadius: chips.map((c) => parseFloat(getComputedStyle(c).borderTopLeftRadius)).filter((r) => r < 10),
    chipBorder: chips.some((c) => parseFloat(getComputedStyle(c).borderTopWidth) > 0),
    chipX44: chips.map((c) => c.querySelector('.icx')).filter(Boolean).map((x) => { const r = x.getBoundingClientRect(); const a = getComputedStyle(x, '::after'); return a.content !== 'none' && a.position === 'absolute' ? Math.max(r.height, 44) : r.height; }).filter((h) => h < 43.5),
    composerW: comp ? Math.round(comp.width) : null,
    transcript: msgs ? Math.round((msgs.height / innerHeight) * 100) / 100 : null,
    popover: pop ? { left: Math.round(pop.left), right: Math.round(pop.right), top: Math.round(pop.top), bottom: Math.round(pop.bottom) } : null,
    pasteFont: font('.pm-sheet .pm-t'),
    pasteFamily: document.querySelector('.pm-sheet .pm-t') ? getComputedStyle(document.querySelector('.pm-sheet .pm-t')).fontFamily : null,
    snippetFont: font('.snp-sheet .snp-b'),
    removeStacked: (() => { const b = document.querySelector('.pm-sheet .pm-rm'); if (!b) return false; const i = b.querySelector('svg, .ic, .u-ic')?.getBoundingClientRect(); const t = b.querySelector('span')?.getBoundingClientRect(); return !!i && !!t && Math.abs((i.top + i.bottom) / 2 - (t.top + t.bottom) / 2) >= 4; })(),
    sliRights: [...document.querySelectorAll('[data-slot=trigger-menu-content][data-open].slp [role=option]:not([hidden]) .sli-e')].map((e) => e.getBoundingClientRect().right),
    pmFit: (() => {
      const sheet = document.querySelector('.pm-sheet');
      if (!sheet) return null;
      const r = sheet.getBoundingClientRect(), save = document.querySelector('.pm-sheet .pm-save')?.getBoundingClientRect();
      const b = sheet.querySelector('.u-sheet-b'), t = sheet.querySelector('.pm-t');
      const lh = t ? parseFloat(getComputedStyle(t).lineHeight) : 0;
      const a = sheet.querySelector('.pm-a')?.getBoundingClientRect();
      return {
        saveInside: !!save && save.top >= r.top - 0.5 && save.bottom <= r.bottom + 0.5 && save.left >= r.left - 0.5 && save.right <= r.right + 0.5,
        bodyOverX: b ? b.scrollWidth - b.clientWidth : 0,
        bodyOverY: b ? b.scrollHeight - b.clientHeight : 0,
        textOverX: t ? t.scrollWidth - t.clientWidth : 0,
        lines: t && lh ? Math.floor(t.clientHeight / lh) : 0,
        actionsBottom: a ? Math.round(a.bottom) : null,
        viewBottom: Math.round(visualViewport?.height ?? innerHeight),
        // The kind and its counts against the sheet's close: their vertical centres (Opus final polish F1).
        headMid: (() => { const n = sheet.querySelector('.pm-n')?.getBoundingClientRect(), x = sheet.querySelector('.u-sheet-x')?.getBoundingClientRect(); return n && x ? [n.top + n.height / 2, x.top + x.height / 2] : null; })(),
      };
    })(),
    slashTitles: [...document.querySelectorAll('[data-slot=trigger-menu-content][data-open].slp [role=option]:not([hidden]) .sli-t')].map((t) => t.textContent),
    ring: [...document.querySelectorAll('.pm-comp, .snp-comp')].some((e) => { const s = getComputedStyle(e); return s.outlineStyle !== 'none' && parseFloat(s.outlineWidth) > 0 || parseFloat(s.borderTopWidth) > 0; }),
    // The snippets' modal: every part on one grid, whole on the screen, its cards soft, its fields 16px under a finger.
    snp: (() => {
      const sheet = document.querySelector('.snp-sheet');
      if (!sheet) return null;
      const box = (e) => { const r = e.getBoundingClientRect(); return { l: Math.round(r.left * 10) / 10, r: Math.round(r.right * 10) / 10, t: Math.round(r.top * 10) / 10, b: Math.round(r.bottom * 10) / 10 }; };
      const all = (sel) => [...sheet.querySelectorAll(sel)].filter(vis);
      const s = box(sheet), cards = all('.snp-ins'), foot = sheet.querySelector('.snp-f'), list = sheet.querySelector('.snp-list'), body = sheet.querySelector('.u-sheet-b');
      const at = document.activeElement;
      return {
        inside: s.l >= -0.5 && s.t >= -0.5 && s.r <= innerWidth + 0.5 && s.b <= innerHeight + 0.5,
        height: Math.round(s.b - s.t),
        cards: cards.map(box),
        cardRadius: [...new Set(cards.map((c) => getComputedStyle(c).borderTopLeftRadius))],
        search: all('.snp-search').map(box)[0] ?? null,
        foot: foot && vis(foot) ? box(foot) : null,
        list: list ? box(list) : null,
        head: all('.snp-k').map(box)[0] ?? null,
        listOverX: list ? list.scrollWidth - list.clientWidth : 0,
        bodyOver: body ? [body.scrollWidth - body.clientWidth, body.scrollHeight - body.clientHeight] : null,
        fonts: all('input, textarea').map((e) => parseFloat(getComputedStyle(e).fontSize)),
        // A name or a slug drawn under Edit and Delete.
        // What each card's title is given of what it needs, beside the most its card has for it.
        titles: [...sheet.querySelectorAll('.snp-row')].map((r) => { const t = r.querySelector('.snp-t'), h = r.querySelector('.snp-hd'); return [t.clientWidth, t.scrollWidth, h.clientWidth]; }),
        // Edit and Delete as they are drawn on each card, and the card's fill under the pointer against one at rest.
        shows: [...sheet.querySelectorAll('.snp-x')].map((x) => parseFloat(getComputedStyle(x).opacity)),
        hovered: [...sheet.querySelectorAll('.snp-row')].findIndex((r) => r.matches(':hover')),
        fills: [...sheet.querySelectorAll('.snp-ins')].map((c) => rgb(getComputedStyle(c).backgroundColor)),
        // The actions whole on the screen, over the keys: the form's Save, the list's New, the filter's Clear.
        seen: Object.fromEntries([['save', '.snp-save'], ['new', '.snp-new'], ['clear', '.snp-clear']].map(([k, sel]) => { const b = sheet.querySelector(sel); if (!b) return [k, null]; const r = b.getBoundingClientRect(), w = body.getBoundingClientRect(); return [k, r.top >= w.top - 1 && r.bottom <= Math.min(w.bottom, innerHeight, visualViewport.height) + 1]; })),
        kb: document.documentElement.hasAttribute('data-u-kb'),
        listCut: list ? list.scrollHeight - list.clientHeight : 0,
        // The number at the end of the slug it gets instead, whole at its label's end.
        willEnd: (() => { const w = sheet.querySelector('.snp-will'), n = w?.querySelector('code > span:last-child'); if (!n) return null; const a = n.getBoundingClientRect(), b = w.getBoundingClientRect(); return a.width > 0 && a.right <= b.right + 0.5 && a.left >= b.left; })(),
        under: [...sheet.querySelectorAll('.snp-row')].filter((r) => { const x = r.querySelector('.snp-x').getBoundingClientRect().left; const from = x + parseFloat(getComputedStyle(r.querySelector('.snp-x')).paddingInlineStart); return [...r.querySelectorAll('.snp-hd > *, .snp-p')].some((e) => e.getBoundingClientRect().right > from + 0.5); }).length,
        previews: all('.snp-p').map((p) => p.textContent),
        // The form's words on one column: a field's, the prompt's and its count's.
        column: (() => { const b = sheet.querySelector('.snp-b'), t = sheet.querySelector('.snp-title input'), n = sheet.querySelector('.snp-a .snp-l'); if (!b || !t) return null; const x = (e) => Math.round((e.getBoundingClientRect().left + parseFloat(getComputedStyle(e).paddingInlineStart)) * 10) / 10; return [x(t), x(b), ...(n ? [x(n)] : [])]; })(),
        will: sheet.querySelector('.snp-will')?.textContent ?? null,
        why: sheet.querySelector('.snp-why')?.textContent ?? null,
        // A lit card (the keyboard's or the pointer's) against the sheet it lies on: never the same tone.
        lit: (() => { const c = sheet.querySelector('.snp-ins:focus-visible, .snp-row:hover > .snp-ins'); return c ? [getComputedStyle(c).backgroundColor, getComputedStyle(sheet).backgroundColor].map(rgb) : null; })(),
        focus: at && sheet.contains(at) ? at.tagName + '.' + String(at.className).split(' ').at(-1) : null,
      };
    })(),
    radius: [...document.querySelectorAll('.pm-sheet .u-btn, .snp-sheet .u-btn, .snp-sheet .u-search, .snp-sheet .u-input')].filter(vis).map((b) => getComputedStyle(b).borderTopLeftRadius).filter((r) => parseFloat(r) < 14).slice(0, 4),
  };
})()`;

/** A paste chip's words against the line's baseline (a zero-size mark on each), and its fill selected and at rest. */
const CHIP_LINE = `(() => {
  const chip = document.querySelector('.rte .ich[data-type="paste"]');
  const label = chip?.querySelector('.icht');
  if (!chip || !label) return null;
  const mark = () => { const m = document.createElement('span'); m.style.cssText = 'display:inline-block;width:0;height:0;vertical-align:baseline'; return m; };
  const a = mark();
  label.appendChild(a);
  // The words' baseline on the chip's own line: a mark just before the chip, else just after it (a chip wrapped to a
  // new line leaves the one before it on the line above).
  const box = chip.getBoundingClientRect();
  const onLine = (m) => { const t = m.getBoundingClientRect().top; return t >= box.top - 1 && t <= box.bottom + 1; };
  let baseline = null;
  for (const before of [true, false]) {
    const b = mark();
    chip.parentNode.insertBefore(b, before ? chip : chip.nextSibling);
    if (onLine(b)) baseline = Math.abs(a.getBoundingClientRect().top - b.getBoundingClientRect().top);
    b.remove();
    if (baseline !== null) break;
  }
  a.remove();
  if (baseline === null) baseline = -1;
  const rest = getComputedStyle(chip).backgroundColor;
  chip.setAttribute('data-selected', '');
  const sel = getComputedStyle(chip).backgroundColor;
  chip.removeAttribute('data-selected');
  return { baseline: Math.round(baseline * 10) / 10, rest, sel };
})()`;
/** The sent chips: their words, shape, tone over their bubble, place on the line, reach under a finger, and room between them. */
const SENT = `(() => {
  const chips = [...document.querySelectorAll('.th .msgs .me .ech[data-paste]')];
  const mark = () => { const m = document.createElement('span'); m.style.cssText = 'display:inline-block;width:0;height:0;vertical-align:baseline'; return m; };
  const boxes = chips.map((c) => c.getBoundingClientRect());
  return chips.map((c, i) => {
    const s = getComputedStyle(c), r = boxes[i], reach = getComputedStyle(c, '::after'), bubble = c.closest('.me-b');
    const label = c.querySelector('.echt'), a = mark(), b = mark();
    label.appendChild(a);
    c.before(b);
    const [ya, yb] = [a.getBoundingClientRect().top, b.getBoundingClientRect().top];
    a.remove();
    b.remove();
    const br = bubble.getBoundingClientRect();
    return {
      words: c.textContent,
      name: c.getAttribute('aria-label'),
      radius: parseFloat(s.borderTopLeftRadius),
      plain: parseFloat(s.borderTopWidth) === 0 && s.boxShadow === 'none',
      apart: s.backgroundColor !== getComputedStyle(bubble).backgroundColor,
      tone: s.backgroundColor,
      under: getComputedStyle(bubble).backgroundColor,
      only: c.closest('.utx').dataset.only ?? null,
      frame: [r.left - br.left, br.right - r.right, r.top - br.top, br.bottom - r.bottom].map((v) => Math.round(v * 10) / 10),
      inside: r.left >= br.left && r.right <= br.right,
      cut: label.scrollWidth > label.clientWidth + 1,
      // A chip first on its line has no words before it there to measure against.
      baseline: Math.abs(ya - yb) < 14 ? Math.round(Math.abs(ya - yb) * 10) / 10 : null,
      reach: reach.content !== 'none' ? r.height - 2 * Math.min(0, parseFloat(reach.top)) : r.height,
      touching: boxes.some((o, j) => j !== i && r.left < o.right && o.left < r.right && r.top < o.bottom + 1 && o.top < r.bottom + 1),
    };
  });
})()`;
/** The contrast of two colours as the page computes them (`rgb(…)`, or a mix's `color(srgb …)`). */
const contrast = (a, b) => {
  const light = (c) => {
    const n = c.match(/[\d.]+/g).slice(0, 3).map(Number).map((v) => (c.startsWith("color(") ? v : v / 255));
    const [r, g, bl] = n.map((v) => (v <= 0.03928 ? v / 12.92 : ((v + 0.055) / 1.055) ** 2.4));
    return 0.2126 * r + 0.7152 * g + 0.0722 * bl;
  };
  const [x, y] = [light(a), light(b)].sort((p, q) => q - p);
  return (x + 0.05) / (y + 0.05);
};
/**
 * How far a sent chip's tone stands from its bubble's, at least: Light's paper is 1.13:1 there. Held to its own surface and
 * never to its composer chip's tone, which stands on the composer's (composer-next.css).
 */
const SENT_APART = 1.12;
const SENT_PROBLEMS = (chips, touch) => {
  const out = [];
  if (chips.length !== 3) out.push(`sent chips: ${J(chips.map((c) => c.words))}`);
  // Two chips among words, then a paste alone, whose bubble stands as far from it on every side.
  if (J(chips.map((c) => c.only)) !== J([null, null, "pastes"])) out.push(`bubbles of pastes alone: ${J(chips.map((c) => c.only))}`);
  const frame = chips[2]?.frame ?? [];
  if (Math.max(...frame) - Math.min(...frame) > 1) out.push(`a paste alone framed unevenly: ${J(frame)}`);
  for (const c of chips) {
    const say = (what) => out.push(`${c.words}: ${what}`);
    if (!/^(Log|JSON) \d+ lines$/.test(c.words) || !/^Open pasted (Log|JSON), \d+ lines$/.test(c.name)) say(`named ${J(c.name)}`);
    if (c.radius < 10) say(`not a pill (${c.radius}px)`);
    if (!c.plain) say("a border or a shadow");
    if (!c.apart) say("the bubble's own tone");
    else if (contrast(c.tone, c.under) < SENT_APART) say(`${c.tone} is ${contrast(c.tone, c.under).toFixed(3)}:1 on its bubble's ${c.under}`);
    if (!c.inside) say("past its bubble");
    if (c.cut) say("its words cut");
    if (c.baseline > 0.5) say(`${c.baseline}px off the words' baseline`);
    if (touch && c.reach < 43.5) say(`${c.reach}px to a finger`);
    if (c.touching) say("touches another");
  }
  return out;
};
/** The highlighted / row whole inside the list's own scroller. */
const LAST_ROW = `(() => {
  const hl = document.querySelector('[data-slot=trigger-menu-content][data-open].slp [role=option][data-highlighted]');
  const list = document.querySelector('[data-slot=trigger-menu-content][data-open].slp .mnli');
  if (!hl || !list) return { hl: !!hl, list: !!list };
  const r = hl.getBoundingClientRect(), l = list.getBoundingClientRect();
  return r.top >= l.top - 0.5 && r.bottom <= l.bottom + 0.5 ? true : { row: [Math.round(r.top), Math.round(r.bottom)], list: [Math.round(l.top), Math.round(l.bottom)] };
})()`;
/** The keys up as iOS has them (as composer-notes-ux-shots.mjs): the visual viewport shortened, said with its resize. */
const keyboardUp = (h) => `(() => {
  Object.defineProperty(visualViewport, 'height', { configurable: true, get: () => ${h} });
  visualViewport.dispatchEvent(new Event('resize'));
  return true;
})()`;
const keyboardDown = `(() => { delete visualViewport.height; visualViewport.dispatchEvent(new Event('resize')); return true; })()`;

const manifest = [];
let failed = 0;
// On a hub told to offer it (`src/features.ts`): by default the part is unfinished there, and not said.
process.env.PILL_DEMO_HUB_ENV = J({ PILL_HUB_FEATURES: "composer_superpowers,sent_paste_chips" });
async function run(devices, opts) {
  if (!devices.some((d) => d.states.some(wanted))) return;
  const app = await openApp({ width: 1440, height: 900, threads: 1, ...opts });
  try {
    await shootAll(app, devices);
  } finally {
    await app.close();
  }
}
async function shootAll(app, devices) {
  const project = app.world.projects[0];
  const thread = app.world.threads[0];
  /** The screen a state is shot on: the project's thread, a new thread at Home, or the project's new discussion. */
  const open = async (state) => {
    await app.send("Page.reload", { ignoreCache: false });
    await sleep(500);
    await app.until("typeof __pill !== 'undefined' && !!document.querySelector('.col')", 30_000);
    const to = state === "slash-home" ? { project: null, screen: { kind: "new" } } : state === "slash-new" ? { project, screen: { kind: "new" } } : state.startsWith("paste-sent") ? { project: sentIn.project, screen: { kind: "thread", id: sentIn.id } } : { project, screen: { kind: "thread", id: thread } };
    await app.run(`__pill.go(${J(to)})`);
    await app.until(`!!document.querySelector('#msg')`, 30_000);
    await app.until(`(__pill.the().status.features ?? []).includes("feat:composer_superpowers")`, 30_000);
    if (to.screen.kind === "thread") await app.until(`[...document.querySelectorAll('.msgs .ag p')].length > 0`, 30_000).catch(() => {});
    await sleep(400);
  };
  const seed = (state) =>
    app.run(`(() => {
      localStorage.setItem(${J(`pill:snippets:${project}`)}, ${J(J(KEPT[state] ?? SNIPPETS))});
      // No draft left over from a state shot before (a / typed on a new discussion).
      for (const k of [${J(`pill:draft:new:${project}`)}, "pill:draft:new:home"]) localStorage.removeItem(k);
      const k = ${J(`pill:pastes:${thread}`)};
      const inline = ${J(state)}.startsWith('paste') && !${J(state)}.startsWith('paste-sent');
      if (inline) {
        localStorage.setItem(k, ${J(J(pastes([LOG, JSON_PASTE])))});
        localStorage.setItem(${J(`pill:draft:${thread}`)}, ${J(INLINE_WORDS)});
      } else {
        localStorage.removeItem(k);
        localStorage.removeItem(${J(`pill:draft:${thread}`)});
      }
      return true;
    })()`);
  const type = async (words) => {
    await app.run(`(() => { const t = document.querySelector('#msg'); t.focus(); t.value = ''; t.dispatchEvent(new InputEvent('input', { bubbles: true, inputType: 'deleteContentBackward' })); return true; })()`);
    await app.send("Input.insertText", { text: words });
  };
  const press = async (key, code) => {
    await app.send("Input.dispatchKeyEvent", { type: "rawKeyDown", key, code: key, windowsVirtualKeyCode: code, nativeVirtualKeyCode: code });
    await app.send("Input.dispatchKeyEvent", { type: "keyUp", key, code: key, windowsVirtualKeyCode: code, nativeVirtualKeyCode: code });
  };
  const escape = () => press("Escape", 27);
  const enter = async () => {
    await app.send("Input.dispatchKeyEvent", { type: "rawKeyDown", key: "Enter", code: "Enter", windowsVirtualKeyCode: 13, nativeVirtualKeyCode: 13 });
    await app.send("Input.dispatchKeyEvent", { type: "keyUp", key: "Enter", code: "Enter", windowsVirtualKeyCode: 13, nativeVirtualKeyCode: 13 });
  };
  const shoot = async (file, device, state, more = []) => {
    await sleep(450);
    await app.shot(join(out, file));
    const c = await app.run(CHECK);
    const problems = [];
    if (c.overflow > 0) problems.push(`runs ${c.overflow}px past the screen`);
    if ((device.touch || device.trackpad) && !c.coarse) problems.push("not a coarse pointer");
    if ((device.touch || device.trackpad) && c.small.length) problems.push(`under 44px: ${J(c.small)}`);
    if (state.startsWith("paste") && !state.startsWith("paste-sent") && c.chips.length !== 2) problems.push(`chips in the words: ${J(c.chips)}`);
    if (c.chipRadius.length) problems.push(`a paste chip not a pill: ${J(c.chipRadius)}`);
    if (c.chipBorder) problems.push("a paste chip drawn with a border");
    if (device.touch && c.chipX44.length) problems.push(`a paste chip's x under 44px to a finger: ${J(c.chipX44)}`);
    if (state === "paste-modal" && !c.pasteFont) problems.push("no paste editor");
    if (c.pasteFamily && !/mono/i.test(c.pasteFamily)) problems.push(`the paste editor not in the code face: ${c.pasteFamily}`);
    if (device.touch && c.pasteFont && c.pasteFont !== "13px") problems.push(`paste editor font ${c.pasteFont}`);
    if (device.touch && c.snippetFont && c.snippetFont !== "15px") problems.push(`snippet editor font ${c.snippetFont}`);
    if (state.startsWith("slash") && !c.popover) problems.push("no / list");
    if (state === "slash-home" && !c.slashTitles.includes("Switch model & effort")) problems.push(`Home's / list has no Switch model & effort: ${J(c.slashTitles)}`);
    if (state === "slash-new" && (!c.slashTitles.includes("Settle idle threads") || c.slashTitles.includes("Pin thread"))) problems.push(`a new discussion's / list: ${J(c.slashTitles)}`);
    if (state === "snippet-new" && !c.snippetFont) problems.push("no snippet form");
    if (c.snp) {
      const s = c.snp;
      if (!s.inside) problems.push("the snippets run off the screen");
      if (s.listOverX > 0 || (s.bodyOver && s.bodyOver[0] > 0)) problems.push(`the snippets scroll sideways: ${J([s.listOverX, s.bodyOver])}`);
      if (s.cards.length) {
        const edges = [...s.cards, ...(s.search ? [s.search] : []), ...(s.foot ? [s.foot] : [])];
        if (new Set(edges.map((e) => e.l)).size > 1 || new Set(edges.map((e) => e.r)).size > 1) problems.push(`the cards, the filter and the foot not on one grid: ${J(edges.map((e) => [e.l, e.r]))}`);
        if (s.head && Math.abs(s.head.l - s.cards[0].l) > 0.5) problems.push(`the title off the cards' edge: ${J([s.head.l, s.cards[0].l])}`);
        if (s.cardRadius.some((r) => parseFloat(r) < 12)) problems.push(`square cards: ${J(s.cardRadius)}`);
        if (s.previews.some((p) => !p.trim() || p.includes("{{cursor}}"))) problems.push(`a card's words: ${J(s.previews)}`);
      }
      if (s.titles.some(([has, needs, most]) => has < Math.min(needs, most) - 1)) problems.push(`a title cut short of its card: ${J(s.titles)}`);
      const upright = !(device.side && state.endsWith("-kb"));
      if (state.endsWith("-kb") && !s.kb) problems.push("the keyboard not read as up");
      if (upright && s.bodyOver && s.bodyOver[1] > 1) problems.push(`the sheet scrolls ${s.bodyOver[1]}px, its foot out of view`);
      if (upright) for (const [what, ok] of Object.entries(s.seen)) if (ok === false) problems.push(`${what} out of view`);
      if (!upright && s.listCut > 1) problems.push(`the list clipped by ${s.listCut}px where all of it scrolls`);
      if (state === "snippets-hover") {
        // The last card: neither under the pointer nor, whatever has the focus, the first.
        const rest = s.fills.at(-1);
        if (s.hovered !== 1) problems.push(`no card under the pointer: ${s.hovered}`);
        else if (J(s.fills[1]) === J(rest)) problems.push("a card does not answer the pointer");
        if (s.shows[1] !== 1) problems.push("Edit and Delete not shown on the card under the pointer");
        if (!device.trackpad && s.shows.some((o, i) => i !== 1 && o !== 0)) problems.push(`Edit and Delete shown on another card: ${J(s.shows)}`);
      } else if (state.startsWith("snippets") && s.lit) problems.push("a card looks chosen as the list opens");
      if ((device.touch || device.trackpad || device.touchscreen) && s.shows.some((o) => o !== 1)) problems.push(`Delete there unseen under a finger: ${J(s.shows)}`);
      if (s.under) problems.push(`${s.under} cards with words under Edit and Delete`);
      if ((device.touch || device.trackpad) && s.fonts.some((f) => f < 16)) problems.push(`a snippet field under 16px: ${J(s.fonts)}`);
      if (device.touch && /^(INPUT|TEXTAREA)/.test(s.focus ?? "") && !["snippet-new", "snippet-required"].includes(state) && !state.endsWith("-kb")) problems.push(`the keyboard raised by ${s.focus}`);
      if (s.lit && Math.max(...s.lit[0].map((v, i) => Math.abs(v - s.lit[1][i]))) < 8) problems.push(`a lit card lost on the sheet: ${J(s.lit)}`);
      if (s.column && new Set(s.column).size > 1) problems.push(`the form's words not on one column: ${J(s.column)}`);
      if (!s.focus) problems.push("the focus left the snippets");
      if (!!s.search !== FILTERED.includes(state)) problems.push(s.search ? "a filter over a few" : "no filter over many");
      if (state === "snippet-edit" && s.will !== "Saves as /release-2") problems.push(`the slug it gets instead: ${J(s.will)}`);
      if (state === "snippet-edit-long" && s.will !== "Saves as /interview-notes-platform-secon-2") problems.push(`the long slug it gets instead: ${J(s.will)}`);
      if (s.willEnd === false) problems.push("the slug's number cut off");
      if (state === "snippet-required" && s.why !== "Prompt required") problems.push(`an empty prompt: ${J(s.why)}`);
    } else if (state.startsWith("snippet")) problems.push("no snippets modal");
    if (c.popover && (c.popover.left < 0 || c.popover.right > device.width || c.popover.top < 0)) problems.push(`the / list off the screen ${J(c.popover)}`);
    if (c.radius.length) problems.push(`square controls: ${J(c.radius)}`);
    if (c.removeStacked) problems.push("Remove's icon and word are not on one line");
    if (c.ring) problems.push("an editor drawn with a ring or a border");
    if (c.sliRights.length > 1 && Math.max(...c.sliRights) - Math.min(...c.sliRights) > 1) problems.push(`the / list's tokens not on one edge: ${J(c.sliRights.map(Math.round))}`);
    if (state === "paste-sent-modal") {
      const f = c.pmFit;
      if (!f) problems.push("no viewer");
      else if (f.bodyOverX > 1 || f.textOverX > 1 || f.bodyOverY > 1 || f.lines < 10) problems.push(`the viewer does not fit its sheet: ${J(f)}`);
      if (f && (!f.headMid || Math.abs(f.headMid[0] - f.headMid[1]) > 1)) problems.push(`the viewer's title off the close's centre: ${J(f.headMid)}`);
    }
    if (state.startsWith("paste-modal") && c.pmFit) {
      const f = c.pmFit;
      if (!f.saveInside) problems.push("Save outside the paste editor's sheet");
      if (f.bodyOverX > 1 || f.textOverX > 1) problems.push(`the paste editor scrolls sideways: ${J(f)}`);
      if (f.bodyOverY > 1) problems.push(`the paste editor's sheet scrolls: ${J(f)}`);
      if (f.lines < 3) problems.push(`the paste editor shows ${f.lines} lines`);
      if (f.actionsBottom !== null && f.actionsBottom > f.viewBottom + 0.5) problems.push(`the paste editor's actions under the keyboard: ${J(f)}`);
      if (!f.headMid) problems.push("no paste title or close");
      else if (Math.abs(f.headMid[0] - f.headMid[1]) > 1) problems.push(`the paste title off the close's centre: ${J(f.headMid.map((v) => Math.round(v * 10) / 10))}`);
    }
    problems.push(...more);
    if (problems.length) failed++;
    manifest.push({ file, device: device.name, state, ...c, problems });
    console.log(`${file}: ${problems.length ? `FAIL ${problems.join("; ")}` : "ok"} ${J({ chips: c.chips, transcript: c.transcript, popover: c.popover })}`);
  };

  // Sent from the composer, as anyone sends them: Log A and Log B in one message, then a paste alone. Read back from the
  // hub's transcript by every picture (`open` loads the page again).
  await app.until(`(__pill.the().status.features ?? []).includes("feat:composer_superpowers")`, 30_000);
  const sends = devices.some((d) => d.states.some((state) => state.startsWith("paste-sent") && wanted(state)));
  const sentIn = sends ? await ownThread(app, "Sync engine logs", project) : null;
  const paste = (text) => app.run(`(() => { const t = document.querySelector('#msg'); t.focus(); const d = new DataTransfer(); d.setData('text/plain', ${J(text)}); t.dispatchEvent(new ClipboardEvent('paste', { clipboardData: d, bubbles: true, cancelable: true })); return true; })()`);
  const inField = (n) => app.until(`document.querySelectorAll('.rte .ich[data-type="paste"]').length === ${n}`, 10_000);
  const landed = (n) => app.until(`document.querySelectorAll('.th .msgs article.me[data-k] .ech[data-paste]').length === ${n}`, 90_000);
  /**
   * The `n`th sent chip brought to the middle of the thread as a reader does, with the wheel (the thread holds its end
   * against a scroll no one made), until it stays there; where it is drawn, or null when it never does.
   */
  const bring = async (n) => {
    const look = `(() => {
      const c = document.querySelectorAll('.th .msgs .me .ech[data-paste]')[${n}], m = document.querySelector('.th .msgs')?.getBoundingClientRect();
      if (!c || !m) return null;
      const r = c.getBoundingClientRect(), x = r.left + r.width / 2, y = r.top + r.height / 2;
      return { x, y, seen: c.contains(document.elementFromPoint(x, y)), mx: m.left + m.width / 2, my: m.top + m.height / 2 };
    })()`;
    let was = null;
    for (let i = 0; i < 60; i++) {
      const at = await app.run(look);
      if (at?.seen && was && Math.abs(was.y - at.y) < 0.5) return at;
      if (at && !at.seen) await app.send("Input.dispatchMouseEvent", { type: "mouseWheel", x: at.mx, y: at.my, deltaX: 0, deltaY: Math.round(at.y - at.my) });
      was = at;
      await sleep(350);
    }
    return null;
  };
  if (sends) {
    await type("This is Log A: ");
    await paste(LOG);
    await inField(1);
    await app.send("Input.insertText", { text: "and this is Log B: " });
    await paste(JSON_PASTE);
    await inField(2);
    await enter();
    await landed(2);
    await app.until(`!['running', 'queued'].includes(__pill.the().row('thread', ${J(sentIn.id)})?.state)`, 90_000);
    await paste(LOG);
    await inField(1);
    await enter();
    await landed(3);
    await app.until(`!['running', 'queued'].includes(__pill.the().row('thread', ${J(sentIn.id)})?.state)`, 90_000);
  }

  for (const device of devices) {
    await app.send("Emulation.setDeviceMetricsOverride", { width: device.width, height: device.height, deviceScaleFactor: 2, mobile: device.mobile });
    await app.send("Emulation.setTouchEmulationEnabled", device.touch ? { enabled: true, maxTouchPoints: 5 } : { enabled: false });
    for (const mode of MODES) {
      await app.run(`(localStorage.setItem("pill.theme", ${J(mode)}), true)`);
      for (const state of device.states.filter(wanted)) {
        await seed(state);
        await open(state);
        if (state.startsWith("slash")) {
          await type("/");
          await app.until(`!!document.querySelector('[data-slot=trigger-menu-content][data-open].slp')`, 8_000).catch(() => console.log(`${device.name}-${state}-${mode}: no / list`));
        } else if (state === "paste-inline") {
          await app.until(`document.querySelectorAll('.rte .ich[data-type="paste"]').length === 2`, 10_000).catch(() => console.log(`${device.name}-${state}-${mode}: no chips`));
          // The chip's words on the line's baseline, and its selected fill its own (measured, then taken back).
          await sleep(300);
          const m = await app.run(CHIP_LINE);
          const more = [];
          if (!m) more.push("no chip to measure");
          else {
            if (m.baseline < 0) more.push("no words on a paste chip's line to measure its baseline against");
            else if (m.baseline > 0.5) more.push(`a paste chip ${m.baseline}px off the words' baseline`);
            if (m.rest === m.sel) more.push("a selected paste chip has no fill of its own");
          }
          await shoot(`${device.name}-${state}-${mode}.png`, device, state, more);
          await escape();
          continue;
        } else if (state === "paste-modal-kb") {
          await app.until(`!!document.querySelector('.rte .ich[data-type="paste"]')`, 10_000);
          await app.run(`document.querySelector('.rte .ich[data-type="paste"]').click()`);
          await app.until(`!!document.querySelector('.pm-sheet .pm-t')`, 5_000).catch(() => console.log(`${device.name}-${state}-${mode}: no paste editor`));
          await app.run(`(document.querySelector('.pm-sheet .pm-t').focus(), true)`);
          await app.run(keyboardUp(500));
          await sleep(400);
          await shoot(`${device.name}-${state}-${mode}.png`, device, state);
          await app.run(keyboardDown);
          await escape();
          continue;
        } else if (state.startsWith("paste-sent")) {
          await landed(3).catch(() => console.log(`${device.name}-${state}-${mode}: no sent chips`));
          const more = SENT_PROBLEMS(await app.run(SENT), device.touch);
          await app.run(`(document.activeElement?.blur(), true)`);
          const at = await bring(state === "paste-sent-alone" ? 2 : 0);
          if (!at) more.push("the sent chip is not on the screen");
          if (state === HOVER && at) {
            // Under the mouse it steps on from its rest, and never into the bubble's tone.
            const [rest] = await app.run(SENT);
            await app.send("Input.dispatchMouseEvent", { type: "mouseMoved", x: at.x, y: at.y });
            await sleep(250);
            const [over] = await app.run(SENT);
            if (contrast(over.tone, rest.tone) < 1.1 || contrast(over.tone, over.under) < 1.1) more.push(`hovered ${over.tone}: ${contrast(over.tone, rest.tone).toFixed(2)}:1 on its rest, ${contrast(over.tone, over.under).toFixed(2)}:1 on the bubble`);
          }
          if (state === "paste-sent-modal" && at) {
            // Pressed where it is drawn, by a finger or a mouse: the chip under the press is the one that opens.
            const point = { x: at.x, y: at.y };
            if (device.touch) {
              await app.send("Input.dispatchTouchEvent", { type: "touchStart", touchPoints: [point] });
              await app.send("Input.dispatchTouchEvent", { type: "touchEnd", touchPoints: [] });
            } else for (const type of ["mousePressed", "mouseReleased"]) await app.send("Input.dispatchMouseEvent", { type, ...point, button: "left", clickCount: 1 });
            await app.until(`document.querySelector('.pm-sheet pre.pm-t')?.textContent === ${J(LOG)}`, 5_000).catch(() => more.push("the pressed chip's paste is not open"));
            await sleep(400);
            // Pressing its words raises no keyboard: nothing in the sheet takes typing.
            if (device.touch) {
              await app.send("Input.dispatchTouchEvent", { type: "touchStart", touchPoints: [{ x: device.width / 2, y: device.height / 2 }] });
              await app.send("Input.dispatchTouchEvent", { type: "touchEnd", touchPoints: [] });
              await sleep(150);
            }
            // The words' scroller stands inside the container's round corners, and a phone's sheet frames it evenly.
            const v = await app.run(`(() => {
              const [s, b, t] = ['.pm-sheet', '.pm-sheet .pm-comp', '.pm-sheet .pm-t'].map((q) => document.querySelector(q)?.getBoundingClientRect());
              return s && b && t ? { inset: [t.top - b.top, b.bottom - t.bottom, b.right - t.right], sides: [b.left - s.left, s.right - b.right, s.bottom - b.bottom] } : null;
            })()`);
            if (!v || Math.min(...v.inset) < 7.5) more.push(`the viewer's words run into its corners: ${J(v)}`);
            if (device.mobile && v && Math.max(...v.sides) - Math.min(...v.sides) > 1) more.push(`the viewer framed unevenly: ${J(v.sides)}`);
            if (await app.run(`!!document.activeElement?.matches('input, textarea, [contenteditable]') || !!document.querySelector('.pm-sheet :is(input, textarea, [contenteditable])')`)) more.push("a field in the viewer, or the focus in one");
          }
          await shoot(`${device.name}-${state}-${mode}.png`, device, state, more);
          if (state === HOVER) await app.send("Input.dispatchMouseEvent", { type: "mouseMoved", x: 1, y: 1 });
          await escape();
          continue;
        } else if (state === "paste-modal") {
          await app.until(`!!document.querySelector('.rte .ich[data-type="paste"]')`, 10_000);
          await app.run(`document.querySelector('.rte .ich[data-type="paste"]').click()`);
          await app.until(`!!document.querySelector('.pm-sheet .pm-t')`, 5_000).catch(() => console.log(`${device.name}-${state}-${mode}: no paste editor`));
        } else if (state === "snippet-new" || state === "snippet-new-kb") {
          await type(`${DRAFT} /snip`);
          await app.until(`!!document.querySelector('[data-slot=trigger-menu-content][data-open].slp [role=option]:not([hidden])')`, 8_000).catch(() => {});
          await enter();
          await app.until(`!!document.querySelector('.snp-sheet .snp-b')`, 8_000).catch(() => console.log(`${device.name}-${state}-${mode}: no snippet form`));
        } else if (state.startsWith("snippet")) {
          await type(`${state.endsWith("-draft") ? `${DRAFT} ` : ""}/manage`);
          await app.until(`!!document.querySelector('[data-slot=trigger-menu-content][data-open].slp [role=option]:not([hidden])')`, 8_000).catch(() => {});
          await enter();
          await app.until(`!!document.querySelector('.snp-sheet .snp-list-v')`, 8_000).catch(() => console.log(`${device.name}-${state}-${mode}: no snippets modal`));
          if (state.startsWith("snippets-none")) {
            await app.run(`(document.querySelector('.snp-search input').focus(), true)`);
            await app.send("Input.insertText", { text: "invoice" });
            await app.until(`!!document.querySelector('.snp-sheet .snp-clear')`, 5_000).catch(() => {});
            await app.run(`(${J(device.touch && !state.endsWith("-kb"))} && document.querySelector('.snp-sheet .u-sheet-x').focus(), true)`);
          } else if (state === "snippets-hover") {
            // Once the sheet has risen: a card is where it stays.
            await sleep(500);
            const at = await app.run(`(() => { const r = document.querySelectorAll('.snp-sheet .snp-ins')[1].getBoundingClientRect(); return { x: r.left + r.width / 3, y: r.top + r.height / 2 }; })()`);
            await app.send("Input.dispatchMouseEvent", { type: "mouseMoved", ...at });
          } else if (state.startsWith("snippet-edit")) {
            // One changed to a slug another has.
            await app.run(`document.querySelector('.snp-sheet .snp-row[data-snp="snp_shot_2"] .snp-ed').click()`);
            await app.until(`!!document.querySelector('.snp-sheet .snp-slugf input')`, 5_000).catch(() => {});
            await app.run(`(() => { const i = document.querySelector('.snp-sheet .snp-slugf input'); Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, 'value').set.call(i, ${J(state === "snippet-edit-long" ? "interview-notes-platform-second" : "release")}); i.dispatchEvent(new InputEvent('input', { bubbles: true })); return true; })()`);
          } else if (state === "snippet-required") {
            await app.run(`document.querySelector('.snp-sheet .snp-new').click()`);
            await app.until(`!!document.querySelector('.snp-sheet .snp-save')`, 5_000).catch(() => {});
            await app.run(`document.querySelector('.snp-sheet .snp-save').click()`);
          }
        }
        // The keys up over the field a member types in: the filter, or the prompt.
        const keys = state.startsWith("snippet") && state.endsWith("-kb");
        if (keys) {
          await app.run(`(document.querySelector('.snp-sheet :is(.snp-search input, .snp-b)')?.focus(), true)`);
          await app.run(keyboardUp(device.kb));
          await sleep(400);
        }
        await shoot(`${device.name}-${state}-${mode}.png`, device, state);
        // A phone on its side: what is under the keys is reached by scrolling, whole.
        if (keys && device.side) {
          const end = await app.run(`(() => { const b = document.querySelector('.snp-sheet .u-sheet-b'); b.scrollTop = b.scrollHeight; const e = document.querySelector('.snp-sheet :is(.snp-save, .snp-f .snp-new)').getBoundingClientRect(), w = b.getBoundingClientRect(); return { scrolls: b.scrollTop > 0, whole: e.top >= w.top - 1 && e.bottom <= Math.min(w.bottom, visualViewport.height) + 1, room: Math.round(w.height) }; })()`);
          if (!end.scrolls || !end.whole) {
            failed++;
            manifest[manifest.length - 1].problems.push(`the last action not reached by scrolling: ${J(end)}`);
            console.log(`${device.name}-${state}-${mode}: FAIL last action ${J(end)}`);
          }
          await sleep(200);
          await app.shot(join(out, `${device.name}-${state}-end-${mode}.png`));
        }
        if (keys) await app.run(keyboardDown);
        if (state === "snippets-hover") await app.send("Input.dispatchMouseEvent", { type: "mouseMoved", x: 2, y: 2 });
        // The / list: the last row reached by the keys is whole in the list (its scroller moved to the list itself).
        if (state.startsWith("slash")) {
          const n = await app.run(`document.querySelectorAll('[data-slot=trigger-menu-content][data-open].slp [role=option]:not([hidden])').length`);
          for (let i = 1; i < n; i++) await press("ArrowDown", 40);
          await sleep(250);
          const seen = await app.run(LAST_ROW);
          if (seen !== true) {
            failed++;
            manifest[manifest.length - 1].problems.push(`the last / row not whole after ArrowDown: ${J(seen)}`);
            console.log(`${device.name}-${state}-${mode}: FAIL last row ${J(seen)}`);
          }
        }
        // Many snippets: the last one is whole in the list once it is scrolled to its end, over the foot and clear of the fade.
        if (state === "snippets") {
          const end = await app.run(`(() => { const l = document.querySelector('.snp-sheet .snp-list'); if (!l) return null; l.scrollTop = l.scrollHeight; const c = [...l.querySelectorAll('.snp-ins')].at(-1).getBoundingClientRect(), b = l.getBoundingClientRect(); return { scrolls: l.scrollHeight > l.clientHeight, card: Math.round(c.bottom), clear: Math.round(b.bottom - 16) }; })()`);
          if (!end?.scrolls || end.card > end.clear + 1) {
            failed++;
            manifest[manifest.length - 1].problems.push(`the last snippet not whole at the list's end: ${J(end)}`);
            console.log(`${device.name}-${state}-${mode}: FAIL last snippet ${J(end)}`);
          }
          await sleep(200);
          await app.shot(join(out, `${device.name}-${state}-end-${mode}.png`));
        }
        // Whatever is open is let go before the next state: the list, the modal.
        await escape();
      }
    }
  }
}
try {
  await run(DEVICES, { hover: true });
  await run([TRACKPAD], { chrome: TRACKPAD_FLAGS });
  await run([TOUCH_LAPTOP], { chrome: TOUCH_LAPTOP_FLAGS });
} finally {
  writeFileSync(join(out, "manifest.json"), JSON.stringify({ failed, shots: manifest }, null, 2));
}
console.log(`${manifest.length} pictures, ${failed} with problems: ${out}`);
if (failed) process.exit(1);
