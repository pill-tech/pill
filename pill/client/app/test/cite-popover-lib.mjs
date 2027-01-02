// The selection's cite box (`.slm.cit`) on every device: opened as a member does (a passage selected, Cite pressed), its
// comment typed, and what is drawn measured. For composer-notes-ux.test.mjs and composer-notes-ux-shots.mjs.

export const J = JSON.stringify;
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

/** iOS's keys on a 390x844 phone: what they leave of it. */
export const PHONE_KEYS = 336;
export const CITE_DEVICES = [
  { name: "desktop", width: 1440, height: 900, touch: false, mobile: false },
  { name: "tablet-portrait", width: 834, height: 1194, touch: true, mobile: false, keys: 390 },
  { name: "tablet-landscape", width: 1194, height: 834, touch: true, mobile: false, keys: 470 },
  { name: "phone", width: 390, height: 844, touch: true, mobile: true, keys: PHONE_KEYS },
];
/** Windows the keys leave short: a phone on its side (190px of it), and an iPad on its side under its status bar. */
export const SHORT_DEVICES = [
  { name: "phone-side", width: 844, height: 390, touch: true, mobile: true, keys: 200 },
  { name: "tablet-landscape-bar", width: 1194, height: 834, touch: true, mobile: false, keys: 470, bar: 24 },
];
/** Windows between those and a whole one, by what the keys leave seen (`seen`), where a file's comment that records may have
 *  less room than it needs with the message box still under it; and a desktop's own short ones, with no keys. */
export const MID_DEVICES = [
  { name: "phone-side", width: 844, height: 390, touch: true, mobile: true, seen: [260, 300] },
  { name: "phone", width: 390, height: 844, touch: true, mobile: true, seen: [260, 300, 340, 407] },
  { name: "tablet-landscape", width: 1194, height: 834, touch: true, mobile: false, seen: [300, 330, 364, 400] },
  { name: "tablet-portrait", width: 834, height: 1194, touch: true, mobile: false, seen: [300, 330, 400] },
  { name: "desktop", width: 1440, height: 900, touch: false, mobile: false, seen: [360, 320] },
];
/** Three lines typed, the second long enough to wrap in every box. */
export const THREE_LINES = "Is this still true?\nThe gateway restarts on its own after an update now, so the second step may no longer be needed.\nSay where it is written down.";

/** Three lines that wrap nowhere: the pictures' comment. */
export const SHORT_LINES = "Is this still true?\nIt restarts on its own now.\nSay where it is written.";

/** The window as `device` has it, in `theme`, the thread open and at rest. */
export async function openOn(app, device, theme = "dark") {
  await app.send("Emulation.setDeviceMetricsOverride", { width: device.width, height: device.height, deviceScaleFactor: 2, mobile: device.mobile });
  await app.send("Emulation.setTouchEmulationEnabled", device.touch ? { enabled: true, maxTouchPoints: 5 } : { enabled: false });
  await app.run(`(localStorage.setItem("pill.theme", ${J(theme)}), true)`);
  await app.send("Page.reload", {});
  await sleep(500);
  await app.until(`typeof __pill !== 'undefined' && !!document.querySelector('.app')`, 30_000);
  await app.run(`__pill.go({ project: ${J(app.world.projects[0])}, screen: { kind: "thread", id: ${J(app.world.threads[0])} } })`);
  await app.until(`!!document.querySelector('#msg') && ${PASSAGES}.length > 0`, 30_000);
  await sleep(400);
}

const PASSAGES = `[...document.querySelectorAll('.msgs .ag p')].filter((p) => p.textContent.trim().length > 30)`;
/** A button of the menu a selection offers, by its words. */
const menuButton = (words) => `[...(document.querySelector('.slm')?.querySelectorAll('button') ?? [])].find((b) => b.textContent.trim() === ${J(words)})`;

/** Selects a passage (its first `chars` alone, when given), held at `block` of the thread (its top, middle or foot), until
 *  Cite is offered: `offer` is true (the toolbar's button, or the system's menu told it may). */
export async function selectPassage(app, block = "center", chars = 0, offer = `!!${menuButton("Cite")}`) {
  let offered = false;
  for (let i = 0; i < 6 && !offered; i++) {
    // Wheeled first, as a reader does: the thread lets go of its end, and keeps where it is put.
    await app.run(`(() => { const p = ${PASSAGES}[0]; p.closest('.msgs').dispatchEvent(new WheelEvent('wheel', { deltaY: -120, bubbles: true, cancelable: true })); p.scrollIntoView({ block: ${J(block)} }); return true; })()`);
    await sleep(250);
    await app.run(`(() => { const r = document.createRange(); const p = ${PASSAGES}[0]; r.selectNodeContents(p); if (${chars}) { const w = document.createTreeWalker(p, NodeFilter.SHOW_TEXT).nextNode(); r.setStart(w, 0); r.setEnd(w, ${chars}); } getSelection().removeAllRanges(); getSelection().addRange(r); return true; })()`);
    offered = await app.until(offer, 3_000).then(() => true, () => false);
  }
  // A window open over the thread leaves nothing in it to select (its words read as none): said by its name.
  if (!offered) throw new Error(`no Cite on the selection: ${J(await app.run(`({ words: getSelection().toString().slice(0, 60), under: [...document.querySelectorAll('[aria-modal="true"], dialog[open]')].map((e) => e.innerText.slice(0, 60)) })`))}`);
}

/** The cite box open on a passage, its field focused and empty. */
export async function openCiteBox(app, block, chars) {
  await selectPassage(app, block, chars);
  await app.run(`(${menuButton("Cite")}.click(), true)`);
  await app.until(`document.activeElement?.matches('.slm.cit .slc textarea')`, 5_000);
  await sleep(100);
}

/** The same from the iOS or Android app's own edit menu (selection-menu-lib.mjs `nativeApp`), as its Cite is pressed. */
export async function openCiteFromSystem(app, block) {
  await selectPassage(app, block, 0, `!!window.__told?.at(-1)?.cite`);
  await app.run(`window.__fire('selectionAction', { action: 'cite' })`);
  await app.until(`document.activeElement?.matches('.slm.cit .slc textarea')`, 5_000);
  await sleep(100);
}

export const typeComment = (text) => `(() => { const t = document.querySelector('.slm.cit textarea'); Object.getOwnPropertyDescriptor(HTMLTextAreaElement.prototype, 'value').set.call(t, ${J(text)}); t.dispatchEvent(new InputEvent('input', { bubbles: true })); return true; })()`;

/** The keys up as iOS has them: the visual viewport shortened to `h` and said with its resize (shell/viewport.ts). */
export const keysUp = (h) => `(Object.defineProperty(visualViewport, 'height', { configurable: true, get: () => ${h} }), visualViewport.dispatchEvent(new Event('resize')), true)`;
export const keysDown = `(delete visualViewport.height, visualViewport.dispatchEvent(new Event('resize')), true)`;

/** The cite box as drawn: its parts' edges, what can be seen of the window, its fills and each button's size. */
export const CITE_BOX = `(() => {
  const m = document.querySelector('.slm.cit');
  if (!m) return null;
  const e = (el) => { const r = el.getBoundingClientRect(); return { top: r.top, bottom: r.bottom, left: r.left, right: r.right, w: r.width, h: r.height }; };
  const slc = m.querySelector('.slc'), fld = m.querySelector('.fld'), t = m.querySelector('textarea');
  const f = getComputedStyle(fld), s = getComputedStyle(slc), h = getComputedStyle(t, '::placeholder');
  // The placeholder as painted on the box (the field has no fill), whatever form its colour is written in.
  const c = document.createElement('canvas').getContext('2d', { willReadFrequently: true });
  const paint = (colour, alpha = 1) => { c.globalAlpha = alpha; c.fillStyle = colour; c.fillRect(0, 0, 1, 1); return [...c.getImageData(0, 0, 1, 1).data].slice(0, 3).map((v) => ((v /= 255) <= 0.03928 ? v / 12.92 : ((v + 0.055) / 1.055) ** 2.4)).reduce((n, v, i) => n + v * [0.2126, 0.7152, 0.0722][i], 0) + 0.05; };
  const ground = paint(s.backgroundColor), hint = paint(h.color, Number(h.opacity));
  // The composer's edges: its message box's, or folded away (data-cite-fold) the room it had.
  let comp = document.querySelector('.th>.cmp>.comp');
  comp &&= e(comp);
  if (comp && !comp.w) { const p = document.querySelector('.th>.cmp'), r = e(p), g = getComputedStyle(p), l = parseFloat(g.paddingLeft); comp = { ...r, left: r.left + l, w: r.w - l - parseFloat(g.paddingRight) }; }
  return {
    hint: Math.round((Math.max(ground, hint) / Math.min(ground, hint)) * 100) / 100,
    comp, slot: m.hasAttribute('data-cite-slot'), keys: document.documentElement.hasAttribute('data-u-kb'),
    box: e(m), card: e(slc), quote: e(m.querySelector('.ctq')), field: e(fld), words: e(t),
    seen: Math.min(innerHeight, visualViewport.height), wide: innerWidth,
    sideways: t.scrollWidth - t.clientWidth, more: t.scrollHeight - t.clientHeight, cardMore: slc.scrollHeight - slc.clientHeight, font: getComputedStyle(t).fontSize,
    flat: { card: s.borderTopWidth, field: f.borderTopWidth, bare: f.backgroundColor === 'rgba(0, 0, 0, 0)', cardRound: s.borderTopLeftRadius, fieldRound: f.borderTopLeftRadius },
    buttons: [...m.querySelectorAll('button')].filter((b) => b.getClientRects().length && getComputedStyle(b).visibility !== 'hidden').map((b) => ({ name: b.getAttribute('aria-label') || b.textContent.trim(), ...e(b) })),
    docked: m.classList.contains('slm-dock') || !!document.querySelector('[data-sel-dock]'),
    coarse: matchMedia('(pointer: coarse)').matches,
  };
})()`;

/** What of the thread's foot shows round the cite box over the keys: the Desk, the fade over it, Jump to latest. */
export const FOOT_FADE = `(() => {
  const d = document.querySelector('.th>.desk'), dn = d?.querySelector('.desk-dn'), f = d && getComputedStyle(d, '::before');
  return { desk: d && getComputedStyle(d).visibility, fade: f && f.content !== 'none' && parseFloat(f.height) > 0 ? f.visibility : null, jump: dn ? getComputedStyle(dn).visibility : 'hidden' };
})()`;

/** Where the cite box stands to a composer that records: how far over it and over the recording's bar in it, whether the
 *  message box is folded away, and whether what stops the recording can be pressed. */
export const OVER_RECORDER = `(() => {
  const m = document.querySelector('.slm.cit'), c = document.querySelector('.th>.cmp');
  const b = m.getBoundingClientRect(), r = c.getBoundingClientRect();
  const hit = (sel) => { const e = c.querySelector(sel); if (!e) return null; const q = e.getBoundingClientRect(); return e.contains(document.elementFromPoint(q.left + q.width / 2, q.top + q.height / 2)); };
  return { gap: r.top - b.bottom, bar: c.querySelector('.vcb').getBoundingClientRect().top - b.bottom, folded: !c.querySelector(':scope>.comp').getClientRects().length, top: b.top, lift: m.style.getPropertyValue('--slm-lift'), slot: m.hasAttribute('data-cite-slot'), cancel: hit('.vcb-cancel'), done: hit('.vcb-done'), at: [c.parentElement, c, c.querySelector('.vcb')].map((x) => { const q = x.getBoundingClientRect(); return [Math.round(q.top), Math.round(q.bottom)]; }) };
})()`;
/** `short`: a window with no room for the box over the whole composer, where it may cover all but the recording's bar.
 *  `folds`: one where a longer draft leaves none, and the message box may be folded away. */
export const recorderFaults = (o, { short = false, folds = short } = {}) => [
  ...(o.gap < -1 && !short ? [`the box lies ${-o.gap}px over the composer that records`] : []),
  ...(o.bar < -1 ? [`the box lies ${-o.bar}px over the recording's bar`] : []),
  // Its card is 8px in from the composer's own top: the 8px seen between the two.
  ...(o.gap > 1 ? [`the box stands ${o.gap}px off the composer that records`] : []),
  ...(o.folded && !folds ? ["the message box is folded away with room for it"] : []),
  ...(o.top < 0 ? ["the box runs off the top"] : []),
  ...(o.slot ? [] : ["not level with the composer's edges"]),
  ...(o.cancel ? [] : ["the recording's Cancel cannot be pressed"]),
  ...(o.done ? [] : ["the recording's Done cannot be pressed"]),
];

/** A comment changed in place (`.nec`) in `host`, a quote's popover or an opened chip: its field, and the placeholder as
 *  painted on the host (the field has no fill). */
export const noteField = (host) => `(() => {
  const o = document.querySelector(${J(host)}), t = o.querySelector('.nec-t');
  const f = getComputedStyle(t), s = getComputedStyle(o), h = getComputedStyle(t, '::placeholder');
  const c = document.createElement('canvas').getContext('2d', { willReadFrequently: true });
  const paint = (colour, alpha = 1) => { c.globalAlpha = alpha; c.fillStyle = colour; c.fillRect(0, 0, 1, 1); return [...c.getImageData(0, 0, 1, 1).data].slice(0, 3).map((v) => ((v /= 255) <= 0.03928 ? v / 12.92 : ((v + 0.055) / 1.055) ** 2.4)).reduce((n, v, i) => n + v * [0.2126, 0.7152, 0.0722][i], 0) + 0.05; };
  const ground = paint(s.backgroundColor), hint = paint(h.color, Number(h.opacity));
  const e = o.getBoundingClientRect(), w = t.getBoundingClientRect();
  return {
    edge: f.borderTopWidth, fill: f.backgroundColor, inset: f.paddingLeft, around: s.borderTopWidth, host: s.backgroundColor,
    hint: Math.round((Math.max(ground, hint) / Math.min(ground, hint)) * 100) / 100,
    level: (() => { const q = o.querySelector('.nec-q, .nec-at'); return Math.abs(q.getBoundingClientRect().left + parseFloat(getComputedStyle(q).borderLeftWidth) + parseFloat(getComputedStyle(q).paddingLeft) - w.left) <= 1; })(),
    in: [Math.round(w.left - e.left), Math.round(e.right - w.right)],
    row: new Set([...o.querySelectorAll('.nec-a>:is(.vb,.btn)')].map((b) => { const r = b.getBoundingClientRect(); return Math.round((r.top + r.bottom) / 2); })).size === 1,
    round: [...o.querySelectorAll('.nec-a>.btn')].every((b) => parseFloat(getComputedStyle(b).borderTopLeftRadius) >= b.getBoundingClientRect().height / 2),
  };
})()`;
export const noteFaults = (n) => [
  ...(n.edge === "0px" && n.fill === "rgba(0, 0, 0, 0)" && n.inset === "0px" ? [] : [`the field is a box of its own: ${J(n)}`]),
  ...(n.around === "0px" && n.host !== "rgba(0, 0, 0, 0)" ? [] : [`its container is not one flat fill: ${J(n)}`]),
  ...(n.in[0] === 12 && n.in[1] === 12 ? [] : [`the words are ${J(n.in)}px in, not 12`]),
  ...(n.level ? [] : ["what it is on is not level with the words"]),
  ...(n.hint >= 4.5 ? [] : [`the placeholder is ${n.hint}:1`]),
  ...(n.row ? [] : ["the actions do not fit on one row"]),
  ...(n.round ? [] : ["an action is not a pill"]),
];

/** What is wrong with a cite box as measured (`CITE_BOX`), in words: none when it holds. `lines`: its comment runs on. */
export function citeFaults(b, { touch, lines = true } = {}) {
  if (!b) return ["the cite box is not open"];
  const out = [];
  const say = (bad, what) => bad && out.push(what);
  say(b.words.bottom > b.field.bottom + 1 || b.words.top < b.field.top - 1, `the words run out of the field: ${J({ words: b.words, field: b.field })}`);
  say(b.field.bottom > b.card.bottom + 1, `the field runs out of the box: ${J({ field: b.field, card: b.card })}`);
  say(b.cardMore > 1, `the box itself scrolls: ${b.cardMore}px`);
  say(lines && b.field.h <= 60, `the field did not grow: ${b.field.h}`);
  say(!lines && Math.abs(b.field.h - (touch ? 44 : 40)) > 1, `one line is ${b.field.h} tall`);
  say(b.sideways > 0, `the words run ${b.sideways}px sideways`);
  say(b.box.top < 0 || b.box.bottom > b.seen + 0.5 || b.box.left < 0 || b.box.right > b.wide, `not whole on the screen (${b.seen} seen): ${J(b.box)}`);
  say(b.field.top - b.quote.bottom < 6 || Math.abs(b.field.left - b.quote.left) > 2, `the field is not level below its quote: ${J({ quote: b.quote, field: b.field })}`);
  say(b.flat.card !== "0px" || b.flat.field !== "0px" || !b.flat.bare || b.flat.cardRound !== "16px" || b.flat.fieldRound !== "0px", `not one flat container: ${J(b.flat)}`);
  say(b.docked, "drawn as the docked toolbar, or the row that stood in for still hidden");
  // The composer's own reading type under a mouse and a finger alike: what grows for a finger is what it presses.
  say(b.font !== "15px", `the comment's words are ${b.font}, not the composer's 15px`);
  say(b.hint < 4.5, `the placeholder is ${b.hint}:1 on the box`);
  say(b.more > 1 && b.field.h < 119, `${b.more}px of the words are cut off, the field ${b.field.h} tall`);
  say(b.keys && b.slot && (Math.abs(b.box.left - b.comp.left) > 1 || Math.abs(b.box.w - b.comp.w) > 1), `not in the composer's place over the keys: ${J({ box: b.box, comp: b.comp })}`);
  say(!["Cancel", "Attach"].every((n) => b.buttons.some((x) => x.name === n)), `no Cancel or Attach: ${J(b.buttons.map((x) => x.name))}`);
  say(touch !== b.coarse, `a ${b.coarse ? "coarse" : "fine"} pointer`);
  if (touch) {
    const small = b.buttons.filter((x) => x.w < 43.5 || x.h < 43.5);
    say(small.length > 0, `under 44px: ${J(small)}`);
  }
  // No two targets over one another, nor over the field.
  const all = [...b.buttons, { name: "the field", ...b.field }];
  for (const [i, x] of all.entries()) for (const y of all.slice(i + 1)) say(Math.min(x.right, y.right) - Math.max(x.left, y.left) > 1 && Math.min(x.bottom, y.bottom) - Math.max(x.top, y.top) > 1, `${x.name} lies over ${y.name}`);
  return out;
}
