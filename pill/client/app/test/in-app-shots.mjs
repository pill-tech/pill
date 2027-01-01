// Pictures for the Step 3 visual audit of waves/active #27865 (In-app assistant channel, Open on, New thread's place)
// and #36874 (Home's In-app entry, a card under Home's title on every frame):
// at a computer's 1440x900 with a mouse, an iPad's 834x1194 and a phone's 390x844 with a finger, in Ink (dark) and
// Paper (light). The chat runs on a stand-in conversation (`__pill.inApp.standIn`) and the Assistant's channel page on
// its stand-in (`__pill.assistant.fixture({ inApp: true })`), so no hub of this branch is needed behind them.
//
//   home-zero        Home's column with nothing unread (the owner's live state): the In-app card right under Home.
//   home             The same with the assistant's 2 unread: the count before the chevron.
//                    Both also on a phone on its side (`phone-land`, 844x390 with a finger), and nothing else there.
//   home-pinned      The phone: Home with pinned Views, listed below the card.
//   home-rtl         Desktop and phone, right to left: the card mirrored, its chevron turned.
//   home-narrow      Desktop: a 180px sidebar and a long name, cut with an ellipsis inside the card.
//   in-app           The chat (beside it on a desktop or a tablet, Home's card open, `aria-current`): stamps, runs, a photo, tapbacks, a reply's quote, Read and Delivered, the three dots.
//   in-app-send      The same with words typed: Send's arrow white on the blue, as it is (dimmed) with nothing to send.
//   in-app-long      A longer conversation scrolled up: its messages pass right under the head, no strip between.
//   in-app-offline   The same offline: the bar's row flush under the chat's head, the transcript flush under it.
//   in-app-find      Beside the sidebar: its search open, flush under the head.
//   fit-*            The narrowest computer's window (`narrow`, 604x900 with a mouse), each left to right and right to
//                    left (`-rtl`): the chat (`chat`), a reply with files and long words (`busy`), paused, recording,
//                    offline, its search open. Send stays inside the pane by the composer's edge, nothing in the foot
//                    runs past its sides, and the pane's rows meet (no strip under the head); 640 and 700 wide measured too.
//                    A reply's quote, on each side, stays inside its message; a long draft (`draft`) scrolls by the
//                    wheel and by the caret, with no bar drawn.
//   in-app-react     The desktop's tapback bar over a bubble (a finger: the sheet of the assistant's message the member liked).
//   in-app-sheet-keys  A finger with a keyboard (an iPad's, a phone's): the sheet's tapbacks walked by Tab and an arrow,
//                    the focus tinted on a tapback not in force (#37162 P2-B, m-c).
//   in-app-keys      m3: the keyboard on a message: the bar opened by Enter with the focus in it; a finger's tint.
//   in-app-keys-top  #41843 R-2 (desktop): a message at the log's top edge; Enter's bar scrolled so its focused tapback shows.
//                    R-1 (Escape from React after a pointer's click) and R-3 (whitespace alone draws nothing) are read too.
//   open-on          Settings, General: This device's Open on row; then `open-on-menu` with its menu open.
//   new-thread       A new thread with words typed and its place pill; then `new-thread-picker` with the list open.
//   lines-in-app     The Assistant's channels with the In-app channel's page.
//
// Each picture's page is read for what it must show; anything found is noted in notes.json and the script exits 1.
// SHOTS_DEVICES=desktop,phone and SHOTS_MODES=ink take only those.
// CHROME=… node test/in-app-shots.mjs <folder>

import { mkdirSync, writeFileSync } from "node:fs";
import { join, resolve } from "node:path";
import { openApp } from "./browser.mjs";
import { seedViews } from "./views-seed.mjs";

const out = resolve(process.argv[2] ?? "in-app-shots");
mkdirSync(join(out, "webp"), { recursive: true });
const J = JSON.stringify;
const wait = (ms = 500) => new Promise((r) => setTimeout(r, ms));
const notes = [];
const screens = [];

const ONLY = (process.env.SHOTS_DEVICES ?? "").split(",").filter(Boolean);
const MODES = (process.env.SHOTS_MODES ?? "ink,paper").split(",").filter(Boolean);
const DEVICES = [
  { name: "desktop", width: 1440, height: 900, finger: false },
  { name: "tablet", width: 834, height: 1194, finger: true },
  { name: "phone", width: 390, height: 844, finger: true },
  // The narrowest computer's window: the chat alone (`fit-*`).
  { name: "narrow", width: 604, height: 900, finger: false, chatOnly: true },
  // A phone on its side: Home's card alone (`home-zero`, `home`), measured as the phone's.
  { name: "phone-land", width: 844, height: 390, finger: true, mobile: true, homeOnly: true },
].filter((d) => !ONLY.length || ONLY.includes(d.name));

/** A phone's frame, upright or on its side (route.ts `phone()`: a finger on a phone's screen). */
const isPhone = (d) => d.name === "phone" || d.name === "phone-land";

const SIDEWAYS = `(() => { const d = document.documentElement; return d.scrollWidth > innerWidth + 1 ? ['page ' + d.scrollWidth + '>' + innerWidth] : []; })()`;

/** A made-up photo: a morning table by a window, drawn (no file of anyone's). */
const PHOTO = `data:image/svg+xml;base64,${Buffer.from(
  `<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 536 392"><defs><linearGradient id="s" x1="0" y1="0" x2="0" y2="1"><stop offset="0" stop-color="#e9d8bf"/><stop offset="1" stop-color="#b98f63"/></linearGradient><linearGradient id="t" x1="0" y1="0" x2="1" y2="1"><stop offset="0" stop-color="#6b4a2e"/><stop offset="1" stop-color="#3b281a"/></linearGradient></defs><rect width="536" height="392" fill="url(#s)"/><rect x="40" y="30" width="200" height="170" rx="6" fill="#f6efe2" opacity=".75"/><rect x="290" y="30" width="200" height="170" rx="6" fill="#f6efe2" opacity=".6"/><rect y="230" width="536" height="162" fill="url(#t)"/><ellipse cx="200" cy="290" rx="74" ry="26" fill="#efe6d6"/><ellipse cx="200" cy="282" rx="46" ry="17" fill="#5a3a22"/><ellipse cx="200" cy="280" rx="38" ry="12" fill="#c8a27a"/><rect x="330" y="250" width="120" height="78" rx="8" fill="#e8dcc6"/><circle cx="470" cy="300" r="22" fill="#7f9b6b"/></svg>`,
).toString("base64")}`;

/** A long stand-in conversation (#41843 R-2): room to put a message at the top edge of the log. */
function longFeed() {
  const now = Date.now();
  const messages = Array.from({ length: 30 }, (_, i) => ({ message_id: `l${i}`, side: i % 2 ? "in" : "out", text: `Line ${i}: the plan for Thursday, the table at Alserkal and who comes along.`, at: now - (30 - i) * 60_000 }));
  return { rev: 8, thread: "thr_stand_in", typing: false, messages, reactions: {} };
}

/** A longer conversation, for the pictures scrolled up (`in-app-long`): its messages reach the head. */
function dayFeed() {
  const said = [
    ["out", "What does Thursday look like?"],
    ["in", "Two things: the dentist at 10:00 and Tariq at 15:00. The evening is free."],
    ["out", "Can you find a table for four around 19:30, somewhere quiet?"],
    ["in", "Three places have one: the courtyard in Alserkal, the grill by the marina and the noodle bar in Satwa."],
    ["out", "The courtyard. Sam liked it last time"],
    ["in", "Booked for four at 19:30, inside by the window. They hold it for fifteen minutes."],
    ["out", "Perfect. Tell Sam and Lena"],
    ["in", "Sent to both. Lena is in, and Sam asks whether to bring the prints from the last shoot."],
    ["out", "Yes please, all of them"],
    ["in", "Told Sam. I also moved your gym slot to Friday morning so Thursday is not a rush."],
    ["out", "Good thinking. Anything I should prepare for Tariq?"],
    ["in", "Tariq asked for the budget and the March dates. Both are in your notes, with a short summary at the top."],
    ["out", "Read it, looks right"],
    ["in", "Then you are set. I will remind you at 14:30 with the address."],
    ["out", "Is the car back from the garage?"],
    ["in", "Not yet. They fitted the new tyres this morning and finish the wash at five."],
    ["out", "Can someone drop it at home?"],
    ["in", "Yes, a driver brings it between 17:30 and 18:00. The keys go to the desk downstairs."],
    ["out", "Great, thank you"],
    ["in", "Done. One more thing: the library book is due on Friday. Shall I renew it?"],
    ["out", "Renew it, I am only halfway"],
    ["in", "Renewed until the end of January."],
    ["out", "And the plants?"],
    ["in", "Watered on Monday, next on Thursday. The one by the kitchen window has a new leaf."],
    ["out", "Lovely. What is left for today?"],
    ["in", "Only the call with Lena at 18:15. I will put her notes on your screen before it."],
    ["out", "Move it to 18:30 please"],
    ["in", "Moved to 18:30, and Lena said yes."],
  ];
  const at = (i) => Date.now() - (said.length - i) * 4 * 60_000;
  return { rev: 9, thread: "thr_stand_in", in_app_read_at: Date.now() + 60_000, typing: false, reactions: {}, messages: said.map(([side, text], i) => ({ message_id: `d${i}`, side, text, at: at(i), ...(side === "out" ? { read_at: at(i) + 20_000 } : {}) })) };
}

/** The stand-in conversation, its times from now. */
function feed(zero = false) {
  const now = Date.now();
  const at = (min) => now - min * 60_000;
  return {
    rev: 7,
    thread: "thr_stand_in",
    // Read up to ten minutes ago (the member's synced mark, IM-2): the assistant's two messages since are the row's count.
    in_app_read_at: zero ? now + 60_000 : at(10),
    typing: true,
    messages: [
      { message_id: "m1", side: "out", text: "Morning! Can you move my 2pm with Tariq to Thursday afternoon?", at: at(9), read_at: at(8.5) },
      { message_id: "m2", side: "in", text: "Done. Moved to Thursday 15:00, and Tariq confirmed.", at: at(8) },
      { message_id: "m3", side: "out", text: "", at: at(6), read_at: at(5.5), attachments: [{ id: "att_photo", name: "Alserkal table.jpg", media_type: "image/jpeg", image: true, src: PHOTO }] },
      { message_id: "m4", side: "out", text: "Save this spot in Alserkal for next time Sam visits", at: at(5.9), read_at: at(5.5) },
      { message_id: "m5", side: "in", text: "Saved to your Dubai spots note with the photo. Want me to text Sam your afternoon slots too?", at: at(5), reply_to: "m4" },
      // #41843 R-3: whitespace alone, nothing attached: no bubble, no empty group the keyboard stops on.
      { message_id: "mw", side: "in", text: "  \n ", at: at(3) },
      // A reply from each side, both to more words than a quote holds: neither quote may run past its message.
      { message_id: "m6", side: "out", text: "Yes, send him 16:00 or 17:00", at: at(1), reply_to: "m5" },
    ],
    reactions: {
      m2: [{ emoji: "like", by: "member", at: at(7.5) }],
      m3: [{ emoji: "love", by: "assistant", at: at(5.4) }],
    },
  };
}

async function setup(app, d) {
  await app.send("Emulation.setDeviceMetricsOverride", { width: d.width, height: d.height, deviceScaleFactor: 2, mobile: d.mobile ?? d.width <= 600 });
  if (d.finger) await app.send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 5 });
}
async function load(app, d, mode, hash = "#/", { zero = false } = {}) {
  await app.send("Page.navigate", { url: `http://127.0.0.1:${app.port}/?mode=${mode}${hash}` });
  await app.until(`typeof __pill !== 'undefined' && !!__pill.inApp && document.documentElement.dataset.mode === ${J(mode)}`, 30_000);
  if (d.finger) await app.send("Emulation.setEmulatedMedia", { features: [{ name: "hover", value: "none" }, { name: "pointer", value: "coarse" }, { name: "any-hover", value: "none" }, { name: "any-pointer", value: "coarse" }] });
  // Read up to ten minutes ago (the member's synced mark, IM-2): the assistant's two messages since are the row's
  // count. `zero`: read just now, so nothing is unread (the owner's live state, `home-zero`).
  await app.run(`__pill.inApp.standIn(${J({ feed: feed(zero) })})`);
  await wait(300);
}
async function shot(app, d, mode, scene, check) {
  const file = `${d.name}-${mode === "ink" ? "dark" : "light"}-${scene}.png`;
  await wait(500);
  await app.shot(join(out, file));
  // Beside each PNG, a small WebP of the same frame (`webp/`), to hand off from a sandbox that keeps only its output.
  const g = await app.send("Page.captureScreenshot", { format: "webp", quality: 70, clip: { x: 0, y: 0, width: d.width, height: d.height, scale: Number(process.env.SHOTS_SCALE ?? (isPhone(d) || d.chatOnly ? 1 : 0.6)) } });
  writeFileSync(join(out, "webp", file.replace(/\.png$/, ".webp")), Buffer.from(g.data, "base64"));
  const found = (await app.run(SIDEWAYS)).map((x) => `sideways: ${x}`);
  const seen = check ? await check(found) : {};
  screens.push({ file, ...seen, found });
  if (found.length) notes.push(`${file}: ${found.join("; ")}`);
}
const go = (app, place) => app.run(`__pill.go(${J(place)})`);

/** Home's In-app card, measured: its box against Home's title, the column and the first row; what follows it; its marks. */
const ENTRY = `(() => {
  const c = document.querySelector('.col .ia-card[data-in-app]');
  if (!c) return null;
  const col = c.closest('.col'), pj = col.querySelector(':scope > .pj'), pjn = pj.querySelector('.pjn'), wrap = c.parentElement, next = wrap.nextElementSibling;
  const box = (e) => e ? e.getBoundingClientRect() : null;
  const r = box(c), cr = box(col), pr = box(pj), nr = box(next);
  const range = document.createRange(); range.selectNodeContents(pjn); const hr = range.getBoundingClientRect();
  const first = col.querySelector(':scope > ul > li > :is(.row, button)');
  const cs = getComputedStyle(c), name = c.querySelector('.ia-name');
  const pad = parseFloat(getComputedStyle(col).paddingRight) || 0;
  return {
    renders: document.querySelectorAll('.ia-card').length, wrapParent: wrap.parentElement === col, afterHome: wrap.previousElementSibling === pj,
    text: c.innerText.trim(), count: c.querySelector('.np')?.firstChild?.textContent ?? null,
    left: r.left, right: r.right, height: r.height, top: r.top, bottom: r.bottom,
    colLeft: cr.left, colEnd: cr.right - pad, homeText: hr.left, homeBox: pr.left, homeBottom: pr.bottom,
    next: next ? next.tagName.toLowerCase() + (next.className ? '.' + String(next.className).split(' ')[0] : '') : null, nextTop: nr ? nr.top : null,
    rowLeft: first ? box(first).left : null,
    shadow: cs.boxShadow, current: c.getAttribute('aria-current'), chev: getComputedStyle(c.querySelector('.ia-chev')).transform,
    mark: box(c.querySelector('.ia-mark')).width, clipped: name.scrollWidth > name.clientWidth + 1, ellipsis: getComputedStyle(name).textOverflow,
    order: ['.ia-mark', '.ia-name', '.np', '.ia-chev'].map((s) => (c.querySelector(s) ? Math.round(box(c.querySelector(s)).left) : null)).filter((x) => x !== null),
    dots: c.querySelectorAll('[class*="dot"]').length,
  };
})()`;
const near = (a, b, by = 1.5) => a != null && b != null && Math.abs(a - b) <= by;
/** What the card must be on this frame (waves/active #36874 §2.2): the spec's measures, held. */
function entryFound(d, e, found, { count, current = null, rtl = false } = {}) {
  if (!e) return void found.push("no In-app card");
  if (e.renders !== 1) found.push(`${e.renders} cards`);
  if (!e.wrapParent || !e.afterHome) found.push("the card is not right under Home's title");
  if (/In-app|Online|Chat with|\u00b7/.test(e.text)) found.push(`a caption: ${J(e.text)}`);
  if (e.count !== count) found.push(`count ${J(e.count)}, wanted ${J(count)}`);
  if (e.current !== current) found.push(`aria-current ${J(e.current)}`);
  if (e.dots) found.push("a dot");
  // Flat tone steps: no hairline, no ring, no shadow, open or not.
  if (e.shadow !== "none") found.push(`shadow ${J(e.shadow)}`);
  const phone = isPhone(d);
  const tall = phone ? 48 : d.finger ? 44 : 36;
  if (e.height < tall - 0.5) found.push(`height ${e.height} < ${tall}`);
  const well = d.finger ? 28 : 24;
  if (!near(e.mark, well, 0.5)) found.push(`well ${e.mark}, wanted ${well}`);
  if (e.right > e.colEnd + 0.5) found.push(`past the column's end: ${e.right} > ${e.colEnd}`);
  if (phone) {
    // On the reading column: the card's edge where Home's words start, and as far in from the column's other edge.
    if (!rtl && !near(e.left, e.homeText)) found.push(`left ${e.left}, Home's words at ${e.homeText}`);
    if (!near(e.left - e.colLeft, e.colEnd - e.right)) found.push(`insets ${e.left - e.colLeft} and ${e.colEnd - e.right}`);
    if (!near(e.top - e.homeBottom, 12)) found.push(`gap under Home ${e.top - e.homeBottom}, wanted 12`);
    if (e.nextTop != null && !near(e.nextTop - e.bottom, 8)) found.push(`gap to ${e.next} ${e.nextTop - e.bottom}, wanted 8`);
  } else {
    if (!rtl && !near(e.left, e.homeBox)) found.push(`left ${e.left}, Home's box at ${e.homeBox}`);
    if (!rtl && e.rowLeft != null && !near(e.left, e.rowLeft)) found.push(`left ${e.left}, the first row at ${e.rowLeft}`);
    if (!near(e.top - e.homeBottom, 10)) found.push(`gap under Home ${e.top - e.homeBottom}, wanted 10`);
    if (e.nextTop != null && !near(e.nextTop - e.bottom, 12)) found.push(`gap to ${e.next} ${e.nextTop - e.bottom}, wanted 12`);
  }
  const ltr = e.order.every((x, i, a) => !i || a[i - 1] < x);
  const rtlOrder = e.order.every((x, i, a) => !i || a[i - 1] > x);
  if (rtl ? !rtlOrder : !ltr) found.push(`order ${J(e.order)}`);
  const flipped = /^matrix\(-1, 0, 0, 1,/.test(e.chev);
  if (rtl !== flipped) found.push(`chevron ${e.chev}`);
}

/** The In-app chat's pane, measured: Send's room to the pane's end (while it records, the recording bar's Done, which
 *  stands in Send's place), what in its foot runs past the foot's sides, the room between its rows (the head, the
 *  offline bar, the search, the transcript, the foot), and each reply's quote against its message and the log's column. */
const FIT = `(() => {
  const pane = document.querySelector('.main.iac'), foot = pane.querySelector('.iac-foot'), pr = pane.getBoundingClientRect(), cs = getComputedStyle(foot);
  const shown = (e) => !!e && e.getClientRects().length > 0 && e.checkVisibility({ visibilityProperty: true });
  const rtl = getComputedStyle(pane).direction === 'rtl', r1 = (x) => Math.round(x * 10) / 10;
  const recording = !!foot.querySelector('.iac-field.vcb-rec'), end = [...foot.querySelectorAll(recording ? '.iac-field > .vcb .vcb-done' : '.iac-field > .iac-send')].find(shown) ?? null;
  const last = [...foot.querySelectorAll('.iac-field button')].filter(shown).at(-1) ?? null, lr = (end ?? foot).getBoundingClientRect();
  const log = pane.querySelector('.iac-log'), gs = getComputedStyle(log), g0 = log.getBoundingClientRect().left + log.clientLeft + parseFloat(gs.paddingLeft), g1 = log.getBoundingClientRect().left + log.clientLeft + log.clientWidth - parseFloat(gs.paddingRight);
  const quotes = [...log.querySelectorAll('.iac-b > .iac-q')].filter(shown).map((q) => { const r = q.getBoundingClientRect(), m = q.parentElement.getBoundingClientRect(), w = q.querySelector('span'); return { side: q.closest('.iac-run').classList.contains('out') ? 'out' : 'in', width: r1(r.width), cut: w.scrollWidth > w.clientWidth, inside: r.left >= Math.max(m.left, g0) - 0.5 && r.right <= Math.min(m.right, g1) + 0.5, at: [r1(r.left), r1(r.right)], message: [r1(m.left), r1(m.right)], column: [r1(g0), r1(g1)] }; });
  const from = pr.left + parseFloat(cs.paddingLeft), to = pr.right - parseFloat(cs.paddingRight);
  const past = [...foot.querySelectorAll('*')].filter((e) => shown(e) && !e.matches('.sr, .u-sr')).flatMap((e) => { const r = e.getBoundingClientRect(); return r.left < from - 0.5 || r.right > to + 0.5 ? [(e.className?.baseVal ?? e.className ?? e.tagName) + ' ' + r1(r.left) + '..' + r1(r.right) + ' in ' + r1(from) + '..' + r1(to)] : []; });
  const rows = [':scope > .iac-h', ':scope > .sy-off:not([hidden])', ':scope > .iac-find', ':scope > .iac-log', ':scope > .iac-foot'].map((q) => [q.slice(9), pane.querySelector(q)]).filter(([, e]) => shown(e)).map(([q, e]) => [q, e.getBoundingClientRect()]);
  return { rtl, pane: [r1(pr.left), r1(pr.right)], recording, end: end?.className ?? null, endSays: end?.getAttribute('aria-label') ?? null, endLast: !!end && end === last, endAt: [r1(lr.left), r1(lr.right)], room: r1(rtl ? lr.left - pr.left : pr.right - lr.right), edge: parseFloat(cs.paddingInlineEnd), past, quotes, rows: rows.map(([q]) => q), gaps: rows.slice(1).map(([q, r], i) => [rows[i][0] + ' to ' + q, r1(r.top - rows[i][1].bottom)]) };
})()`;
/** What the pane must be on every frame. `rows`: those that must be on screen besides the head, transcript and foot.
 *  `quotes`: the sides that must show a reply's quote. */
function fitFound(s, found, { rtl = false, rows = [], recording = false, quotes = ["in", "out"] } = {}) {
  if (s.rtl !== rtl) found.push(`the pane reads ${s.rtl ? "right to left" : "left to right"}`);
  // What is measured is Send (the recording bar's Done while it records), the field's last button: never the mic, with
  // Send gone from the screen.
  const [end, says] = recording ? ["Done", "Stop and transcribe"] : ["Send", "Send"];
  if (s.recording !== recording) found.push(`recording: ${s.recording}, wanted ${recording}`);
  if (!s.end || s.endSays !== says) found.push(`no ${end} on screen: ${J([s.end, s.endSays])}`);
  else if (!s.endLast) found.push(`${end} is not the field's last button`);
  // The field ends on the foot's edge, Send 5px in.
  if (s.room < s.edge + 4.5) found.push(`${end} ${s.room}px from the pane's end, wanted ${s.edge + 5}: ${J(s.endAt)} in ${J(s.pane)}`);
  if (s.past.length) found.push(`past the foot's sides: ${J(s.past.slice(0, 4))}`);
  for (const side of quotes) if (!s.quotes.some((q) => q.side === side)) found.push(`no quote on the ${side} side`);
  for (const q of s.quotes) if (!q.inside || q.width > 320.5) found.push(`the ${q.side} side's quote runs past its message: ${J(q)}`);
  for (const want of ["iac-h", ...rows, "iac-log", "iac-foot"]) if (!s.rows.some((q) => q.startsWith(`.${want}`))) found.push(`no ${want} on screen: ${J(s.rows)}`);
  for (const [between, gap] of s.gaps) if (Math.abs(gap) > 0.5) found.push(`${gap}px from ${between}`);
}
/** Send as drawn: its arrow's ink, the blue under it and the contrast of the two, at full strength and dimmed. */
const SEND = `(() => {
  const b = document.querySelector('.iac-field > .iac-send'), svg = b.querySelector('svg'), cs = getComputedStyle(b), gs = getComputedStyle(svg);
  const rgb = (c) => (c.match(/[\\d.]+/g) ?? []).slice(0, 3).map(Number);
  const light = (c) => { const [r, g, l] = rgb(c).map((x) => ((x /= 255) <= 0.04045 ? x / 12.92 : ((x + 0.055) / 1.055) ** 2.4)); return 0.2126 * r + 0.7152 * g + 0.0722 * l; };
  const [hi, lo] = [light(gs.color), light(cs.backgroundColor)].sort((a, b) => b - a);
  return { mode: document.documentElement.dataset.mode, disabled: b.disabled, color: cs.color, arrow: gs.color, paint: [gs.stroke, gs.fill].filter((x) => x !== 'none'), page: getComputedStyle(b.closest('.scr')).color, blue: cs.backgroundColor, contrast: Math.round(((hi + 0.05) / (lo + 0.05)) * 100) / 100, opacity: cs.opacity };
})()`;
/** White on the blue in Ink and Paper, with something to send or not (then dimmed whole). */
function sendFound(s, found, { disabled }) {
  const state = disabled ? "with nothing to send" : "with words to send";
  if (s.disabled !== disabled) found.push(`Send ${state} is ${s.disabled ? "off" : "on"}`);
  const inks = [s.color, s.arrow, ...s.paint];
  if (!s.paint.length || inks.some((c) => c !== "rgb(255, 255, 255)")) found.push(`Send's arrow ${state} is not white: ${J(inks)}`);
  if (s.contrast < 4.5) found.push(`Send's arrow ${state} is ${s.contrast}:1 on ${s.blue}`);
  if (s.opacity !== (disabled ? "0.38" : "1")) found.push(`Send ${state} at opacity ${s.opacity}`);
}
/** Words in the message box, as the keyboard leaves them. */
const typeIn = (app, words) => app.run(`(() => { const t = document.querySelector('#iac-msg'); t.value = ${J(words)}; t.dispatchEvent(new Event('input', { bubbles: true })); return true; })()`);
/** Send with nothing to send (read alone: every other picture shows it), then with words (`in-app-send`). */
async function sendScene(app, d, mode) {
  await typeIn(app, "");
  await app.until(`document.querySelector('.iac-send').disabled`, 5_000);
  await wait(300);
  const off = await app.run(SEND);
  await typeIn(app, "See you at 16:00");
  await app.until(`!document.querySelector('.iac-send').disabled`, 5_000);
  await shot(app, d, mode, "in-app-send", async (found) => {
    const on = await app.run(SEND);
    sendFound(off, found, { disabled: true });
    sendFound(on, found, { disabled: false });
    return { send: { off, on } };
  });
  await typeIn(app, "");
  await app.until(`document.querySelector('.iac-send').disabled`, 5_000);
}
const offline = (app, on) => app.run(`__pill.showSync(${on ? J({ phase: "offline", initial: false }) : "null"}).then(() => true)`);
const OFF_BAR = `!!document.querySelector('.main.iac > .sy-off:not([hidden])')`;
const FIND = `document.querySelector('.iac-h [aria-label="Search messages"]')`;

/** A long draft in the message box, by a real wheel and real keys: it scrolls both ways, and no bar takes its room. */
async function draftScrolls(app, found) {
  const BOX = `document.querySelector('#iac-msg')`;
  // `spare`: what may stay scrolled away past the caret's line: the box's padding, and the line's room over its letters.
  const read = () => app.run(`(() => { const t = ${BOX}, r = t.getBoundingClientRect(), cs = getComputedStyle(t); return { spare: parseFloat(cs.paddingBottom) + (parseFloat(cs.lineHeight) - parseFloat(cs.fontSize)) / 2, top: Math.round(t.scrollTop), most: t.scrollHeight - t.clientHeight, bar: t.offsetWidth - t.clientWidth, caret: t.selectionStart, x: r.left + r.width / 2, y: r.top + r.height / 2 }; })()`);
  const key = async (k, vk, times = 1) => {
    for (let n = times; n--; ) for (const type of ["rawKeyDown", "keyUp"]) await app.send("Input.dispatchKeyEvent", { type, key: k, code: k, windowsVirtualKeyCode: vk });
    await wait(250);
  };
  const wheel = async (at, deltaY) => (await app.send("Input.dispatchMouseEvent", { type: "mouseWheel", x: at.x, y: at.y, deltaX: 0, deltaY }), await wait(500));
  await app.run(`(() => { const t = ${BOX}; t.focus(); t.setSelectionRange(0, 0); t.scrollTop = 0; return true; })()`);
  await wait(250);
  const start = await read();
  await wheel(start, 90);
  const down = await read();
  await wheel(down, -400);
  const up = await read();
  await key("ArrowDown", 40, 40);
  const last = await read();
  await key("ArrowUp", 38, 40);
  const first = await read();
  if (start.most < 40) found.push(`the draft is too short to scroll: ${J(start)}`);
  if (start.bar) found.push(`a bar takes ${start.bar}px of the message box`);
  if (!(down.top > start.top)) found.push(`the wheel did not scroll the draft down: ${start.top} to ${down.top}`);
  if (up.top !== 0) found.push(`the wheel did not scroll the draft back up: ${up.top}`);
  if (last.top < last.most - last.spare) found.push(`the caret at the end is not in view: ${J(last)}`);
  if (first.top > first.spare) found.push(`the caret at the start is not in view: ${J(first)}`);
  return { most: start.most, bar: start.bar, wheelDown: down.top, wheelUp: up.top, caretEnd: last.top, caretStart: first.top };
}

/** The narrowest computer's window: the chat's foot and rows in each state, both ways the words read (`fit-*`). */
async function fitScenes(app, d, mode) {
  const MIC = `document.querySelector('.iac-field [data-mic]')?.dataset.mic`;
  const type = (words) => typeIn(app, words);
  const states = [
    { name: "chat" },
    {
      name: "busy",
      on: async () => {
        await app.run(`(() => { [...document.querySelectorAll('.iac-run.in .iac-act[aria-label="Reply"]')].at(-1).click(); const dt = new DataTransfer(); dt.items.add(new File([new Uint8Array(8)], 'Alserkal table by the window, first light.jpg', { type: 'image/jpeg' })); dt.items.add(new File(['a'], 'Thursday afternoon plan and seating.pdf', { type: 'application/pdf' })); const i = document.querySelector('.iac-comp input[type=file]'); i.files = dt.files; i.dispatchEvent(new Event('change', { bubbles: true })); return true; })()`);
        await type("Yes, 16:00 works. Ask whether Sam would rather sit inside: https://example.com/alserkal/tables/by-the-window");
        await app.until(`!!document.querySelector('.iac-replying') && document.querySelectorAll('.iac-chip').length === 2`, 5_000);
      },
      off: async () => {
        await app.run(`document.querySelector('.iac-replying button').click(); true`);
        for (let n = 2; n--; ) await app.run(`document.querySelector('.iac-chip button').click(); true`), await wait(100);
        await type("");
      },
    },
    {
      name: "draft",
      on: () => type(Array.from({ length: 12 }, (_, i) => `${i + 1}. A line for Sam about Thursday`).join("\n")),
      check: draftScrolls,
      off: async () => (await type(""), await app.run(`document.querySelector('#iac-msg').blur(); true`)),
    },
    {
      name: "paused",
      on: async () => {
        await app.run(`__pill.inApp.standIn(${J({ channel: { line: { paused: true } }, feed: feed() })})`);
        await app.until(`!!document.querySelector('.iac-paused')`, 5_000);
      },
      off: () => app.run(`__pill.inApp.standIn(${J({ feed: feed() })})`),
    },
    {
      name: "recording",
      recording: true,
      on: async () => {
        await app.run(`__pill.dictation.stage('recording', { who: ${MIC}, since: Date.now() - 42000, levels: 'demo' }).then(() => true)`);
        await app.until(`!!document.querySelector('.iac-field.vcb-rec > .vcb')`, 5_000);
      },
      off: () => app.run(`__pill.dictation.stage(null, { who: ${MIC}, levels: null }).then(() => true)`),
    },
    { name: "offline", rows: ["sy-off"], on: async () => (await offline(app, true), await app.until(OFF_BAR, 5_000)), off: () => offline(app, false) },
    { name: "find", rows: ["iac-find"], on: async () => (await app.run(`${FIND}.click(); true`), await app.until(`!!document.querySelector('.iac-find')`, 5_000)), off: () => app.run(`${FIND}.click(); true`) },
  ];
  await go(app, { project: null, screen: { kind: "in-app" } });
  await app.until(`document.querySelectorAll('.iac .iac-b').length >= 6`, 15_000);
  await app.run(`(() => { const l = document.querySelector('.iac-log'); l.scrollTop = l.scrollHeight; return true; })()`);
  await sendScene(app, d, mode);
  for (const rtl of [false, true]) {
    await app.run(`document.documentElement.setAttribute('dir', ${J(rtl ? "rtl" : "ltr")}); true`);
    for (const s of states) {
      await s.on?.();
      await app.run(`(() => { const l = document.querySelector('.iac-log'); l.scrollTop = l.scrollHeight; return true; })()`);
      await shot(app, d, mode, `fit-${s.name}${rtl ? "-rtl" : ""}`, async (found) => {
        const fit = await app.run(FIT);
        fitFound(fit, found, { rtl, rows: s.rows, recording: !!s.recording });
        return { fit, ...(s.check ? { draft: await s.check(app, found) } : {}) };
      });
      // The widths between it and a full window: measured, no pictures.
      for (const width of [640, 700]) {
        await app.send("Emulation.setDeviceMetricsOverride", { width, height: d.height, deviceScaleFactor: 2, mobile: false });
        await wait(150);
        const found = [];
        const fit = await app.run(FIT);
        fitFound(fit, found, { rtl, rows: s.rows, recording: !!s.recording });
        screens.push({ file: `${width}-${mode}-fit-${s.name}${rtl ? "-rtl" : ""}`, fit, found });
        if (found.length) notes.push(`${width} ${mode} fit-${s.name}${rtl ? "-rtl" : ""}: ${found.join("; ")}`);
      }
      await setup(app, d);
      await s.off?.();
      await wait(200);
    }
  }
  await app.run(`document.documentElement.setAttribute('dir', 'ltr'); true`);
}

for (const d of DEVICES) {
  const app = await openApp({ width: d.width, height: d.height, hover: !d.finger });
  try {
    await setup(app, d);
    for (const mode of MODES) {
      try {
        if (d.chatOnly) {
          await load(app, d, mode);
          await fitScenes(app, d, mode);
          continue;
        }
        // Home's column (on the phone, Home is the list itself): first with nothing unread, as the owner sees it now.
        await load(app, d, mode, "#/", { zero: true });
        await go(app, { project: null, screen: { kind: "none" } });
        await app.until(`!!document.querySelector('.col .ia-card[data-in-app]')`, 15_000);
        await shot(app, d, mode, "home-zero", async (found) => {
          const entry = await app.run(ENTRY);
          entryFound(d, entry, found, { count: null });
          return { entry };
        });
        await load(app, d, mode);
        await go(app, { project: null, screen: { kind: "none" } });
        await app.until(`!!document.querySelector('.col .ia-card[data-in-app] .np')`, 15_000);
        await shot(app, d, mode, "home", async (found) => {
          const entry = await app.run(ENTRY);
          entryFound(d, entry, found, { count: "2" });
          return { entry };
        });
        // A phone on its side: Home's card alone.
        if (d.homeOnly) continue;

        // Right to left (Dark only, a desktop and a phone): the card mirrored, its chevron turned.
        if (mode === MODES[0] && d.name !== "tablet") {
          await app.run(`document.documentElement.setAttribute('dir', 'rtl'); true`);
          await shot(app, d, mode, "home-rtl", async (found) => {
            const entry = await app.run(ENTRY);
            entryFound(d, entry, found, { count: "2", rtl: true });
            return { entry };
          });
          await app.run(`document.documentElement.setAttribute('dir', 'ltr'); true`);
        }

        const key = async (k, code, vk) => {
          await app.send("Input.dispatchKeyEvent", { type: "keyDown", key: k, code, windowsVirtualKeyCode: vk });
          await app.send("Input.dispatchKeyEvent", { type: "keyUp", key: k, code, windowsVirtualKeyCode: vk });
        };
        /** A mouse's click (a real one: `detail` 1) at the middle of what `sel` finds last. */
        const mouse = async (sel) => {
          const at = await app.run(`(() => { const r = [...document.querySelectorAll(${J(sel)})].at(-1).getBoundingClientRect(); return { x: r.left + r.width / 2, y: r.top + r.height / 2 }; })()`);
          await app.send("Input.dispatchMouseEvent", { type: "mouseMoved", x: at.x, y: at.y });
          await app.send("Input.dispatchMouseEvent", { type: "mousePressed", x: at.x, y: at.y, button: "left", clickCount: 1 });
          await app.send("Input.dispatchMouseEvent", { type: "mouseReleased", x: at.x, y: at.y, button: "left", clickCount: 1 });
        };

        // The chat.
        await go(app, { project: null, screen: { kind: "in-app" } });
        await app.until(`document.querySelectorAll('.iac .iac-b').length >= 6`, 15_000);
        await app.run(`(() => { const l = document.querySelector('.iac-log'); l.scrollTop = l.scrollHeight; return true; })()`);
        await shot(app, d, mode, "in-app", async (found) => {
          const s = await app.run(`({
            dock: !!document.querySelector('.u-dock:not([hidden])') && getComputedStyle(document.querySelector('.u-dock')).display !== 'none',
            back: !!document.querySelector('.iac-h > .u-cr'),
            taps: document.querySelectorAll('.iac-tap').length,
            emoji: /[\\u{1F300}-\\u{1FAFF}]/u.test(document.querySelector('.iac').innerText),
            cue: [...document.querySelectorAll('.iac-cue')].map((c) => c.textContent),
            blue: getComputedStyle(document.querySelector('.iac-run.out .iac-bub')).backgroundColor,
            typing: !!document.querySelector('.iac-typing'),
            // #37162 m-a: the photo alone (m3) is described by its photo; a run is no named group (the name said once).
            photoOnly: (() => {
              const b = document.querySelector('[data-mid="m3"] > .iac-bw');
              const ph = b?.querySelector('.iac-photo, .iac-file');
              return { describedBy: b?.getAttribute('aria-describedby') ?? null, photoId: ph?.id ?? null, said: ph?.getAttribute('aria-label') ?? ph?.textContent ?? null };
            })(),
            runGroups: document.querySelectorAll('.iac-run[role], .iac-run[aria-label]').length,
            // #41843 R-3: the whitespace-only message draws nothing; no message is an empty group.
            blank: !!document.querySelector('[data-mid="mw"]'),
            empty: [...document.querySelectorAll('.iac-bw')].filter((b) => !b.querySelector('.iac-bub, .iac-photo, .iac-file')).length,
          })`);
          if (s.blank) found.push("R-3: the whitespace-only message is drawn");
          if (s.empty) found.push(`R-3: ${s.empty} empty message group(s)`);
          if (!s.photoOnly.photoId || s.photoOnly.describedBy !== s.photoOnly.photoId) found.push(`m-a: a photo alone is not described by it: ${J(s.photoOnly)}`);
          if (s.runGroups) found.push(`a run named as a group: ${s.runGroups}`);
          if (isPhone(d) && s.dock) found.push("the dock shows over the chat");
          // The phone: Back to Home in the bar. A tablet keeps the sidebar beside it, as the desktop does.
          if (isPhone(d) && !s.back) found.push("no trail to Home");
          if (s.taps !== 2) found.push(`tapbacks ${s.taps}`);
          // Beside the chat on a desktop or a tablet, Home's card is the open one (the phone's chat fills the screen).
          if (!isPhone(d)) {
            const entry = await app.run(ENTRY);
            if (entry?.current !== "true") found.push(`Home's card not current: ${J(entry?.current)}`);
            Object.assign(s, { entry });
          }
          if (s.emoji) found.push("an emoji character on screen");
          if (!s.cue.includes("Delivered")) found.push(`cues ${J(s.cue)}`);
          if (!s.typing) found.push("no typing dots");
          const fit = await app.run(FIT);
          fitFound(fit, found);
          return { ...s, fit };
        });
        await sendScene(app, d, mode);
        // Offline, and (beside the sidebar) its search open: each row flush under the one before.
        await offline(app, true);
        await app.until(OFF_BAR, 5_000);
        await shot(app, d, mode, "in-app-offline", async (found) => {
          const fit = await app.run(FIT);
          fitFound(fit, found, { rows: ["sy-off"] });
          return { fit };
        });
        await offline(app, false);
        if (!isPhone(d)) {
          await app.run(`${FIND}.click(); true`);
          await app.until(`!!document.querySelector('.iac-find')`, 5_000);
          await shot(app, d, mode, "in-app-find", async (found) => {
            const fit = await app.run(FIT);
            fitFound(fit, found, { rows: ["iac-find"] });
            return { fit };
          });
          await app.run(`${FIND}.click(); true`);
          await app.until(`!document.querySelector('.iac-find')`, 5_000);
        }
        // A longer conversation scrolled up: a message is cut by the log's top edge, which is the head's bottom one.
        await app.run(`__pill.inApp.standIn(${J({ feed: dayFeed() })})`);
        await app.until(`!!document.querySelector('[data-mid="d27"]')`, 10_000);
        await wait(500);
        await app.run(`(() => { const l = document.querySelector('.iac-log'), b = [...l.querySelectorAll('.iac-bub')].find((x) => x.getBoundingClientRect().bottom - l.getBoundingClientRect().top + l.scrollTop > 140); l.scrollTop += b.getBoundingClientRect().top - l.getBoundingClientRect().top + 14; return true; })()`);
        await shot(app, d, mode, "in-app-long", async (found) => {
          const fit = await app.run(FIT);
          fitFound(fit, found, { quotes: [] });
          const cut = await app.run(`(() => { const l = document.querySelector('.iac-log'), top = l.getBoundingClientRect().top, head = document.querySelector('.iac-h').getBoundingClientRect().bottom; return { scrolls: l.scrollHeight - l.clientHeight, top: Math.round(l.scrollTop), underHead: [...l.querySelectorAll('.iac-bub')].some((b) => { const r = b.getBoundingClientRect(); return r.top < top - 1 && r.bottom > top + 1; }), strip: top - head }; })()`);
          if (!cut.underHead) found.push(`no message passes under the head, so the picture shows nothing: ${J(cut)}`);
          return { fit, cut };
        });
        await app.run(`__pill.inApp.standIn(${J({ feed: feed() })})`);
        await app.until(`!!document.querySelector('[data-mid="m6"]')`, 10_000);
        await app.run(`(() => { const l = document.querySelector('.iac-log'); l.scrollTop = l.scrollHeight; return true; })()`);
        await wait(300);

        // A bubble's tapbacks: the desktop's bar, a finger's sheet.
        if (d.finger) {
          // m2: the assistant's message the member liked, so the sheet opens with a tapback in force.
          await app.run(`document.querySelector('[data-mid="m2"] .iac-bub').click()`);
          await app.until(`!!document.querySelector('.iac-sheet .iac-sh-taps')`, 5_000);
          const OPTS = `[...document.querySelectorAll('.iac-sheet .iac-sh-taps .iac-opt')]`;
          await shot(app, d, mode, "in-app-react", async (found) => {
            // #37162 m-c: one tab stop, on the tapback in force (Like, the second) as the sheet opens.
            const s = await app.run(`({ stops: ${OPTS}.filter((o) => o.tabIndex === 0).length, from: ${OPTS}.findIndex((o) => o.tabIndex === 0), picked: ${OPTS}.findIndex((o) => o.classList.contains('picked')) })`);
            if (s.stops !== 1) found.push(`m-c: the sheet's toolbar has ${s.stops} tab stops, not one`);
            if (s.from !== 1 || s.picked !== 1) found.push(`m-c: the sheet's stop is not on the tapback in force: ${J(s)}`);
            return { sheet: s };
          });
          // A keyboard (an iPad's, a phone's): Tab from Close lands on the stop; an arrow walks it; Tab leaves the row.
          await app.run(`document.querySelector('.iac-sheet .u-sheet-x').focus(); true`);
          await key("Tab", "Tab", 9);
          const tabbedIn = await app.run(`${OPTS}.indexOf(document.activeElement)`);
          await key("ArrowRight", "ArrowRight", 39);
          await app.until(`${OPTS}[2]?.tabIndex === 0`, 2_000).catch(() => {});
          await shot(app, d, mode, "in-app-sheet-keys", async (found) => {
            const s = await app.run(`(() => {
              const a = document.activeElement, all = ${OPTS};
              return { at: all.indexOf(a), stop: all.findIndex((o) => o.tabIndex === 0), focusVisible: !!a?.matches(':focus-visible'), fill: a ? getComputedStyle(a).backgroundColor : null, rest: getComputedStyle(all[3]).backgroundColor, ring: a ? getComputedStyle(a).outlineStyle : null };
            })()`);
            if (tabbedIn !== 1) found.push(`m-c: Tab from Close landed on ${tabbedIn}, not the stop (1)`);
            if (s.at !== 2 || s.stop !== 2) found.push(`m-c: ArrowRight from 1 went to ${J({ at: s.at, stop: s.stop })}`);
            if (!s.focusVisible) found.push("the tapback the keyboard is on is not :focus-visible");
            if (!s.fill || s.fill === s.rest || /rgba\(0, 0, 0, 0\)|transparent/.test(s.fill)) found.push(`P2-B: no focus tint on the sheet's tapback: ${s.fill} (at rest ${s.rest})`);
            if (s.ring && s.ring !== "none") found.push(`a focus ring: ${s.ring}`);
            await key("Tab", "Tab", 9);
            const out = await app.run(`({ inRow: !!document.activeElement?.closest('.iac-sh-taps'), text: document.activeElement?.textContent?.trim() ?? null })`);
            if (out.inRow || !/Reply/.test(out.text ?? "")) found.push(`m-c: Tab from the row went to ${J(out)}, not Reply`);
            // m-d: the stop follows a focus put on a tapback (a screen reader's cursor), read after Solid's flush.
            await app.run(`${OPTS}[4].focus(); true`);
            await app.until(`${OPTS}[4]?.tabIndex === 0`, 2_000).catch(() => {});
            const synced = await app.run(`${OPTS}.findIndex((o) => o.tabIndex === 0)`);
            if (synced !== 4) found.push(`m-d: the sheet's tab stop did not follow the focus: ${synced}`);
            return { sheet: { tabbedIn, ...s, out, synced } };
          });
          await app.run(`document.querySelector('.iac-sheet .u-sheet-x')?.click()`);
          await app.until(`!document.querySelector('.iac-sheet')`, 5_000).catch(() => {});
        } else {
          await app.run(`[...document.querySelectorAll('.iac-run.in .iac-act[aria-label="React"]')].at(-1).click()`);
          await app.until(`!!document.querySelector('.iac-bar')`, 5_000);
          await shot(app, d, mode, "in-app-react");
          await app.run(`document.dispatchEvent(new PointerEvent('pointerdown', { bubbles: true })); true`);
        }

        // m3: the keyboard on the assistant's last message. A mouse: Enter opens the tapback bar over it with the focus
        // in the bar (its tapback in force), and Escape gives the message the focus back. A finger (a tablet's
        // keyboard): the message tinted where React and Reply never show.
        await key("Shift", "ShiftLeft", 16);
        await app.run(`(() => { const b = [...document.querySelectorAll('.iac-run.in .iac-bw')].at(-1); b.scrollIntoView({ block: 'center' }); b.focus(); return true; })()`);
        if (!d.finger) {
          await key("Enter", "Enter", 13);
          await app.until(`!!document.activeElement?.closest('.iac-bar')`, 5_000).catch(() => {});
        }
        await shot(app, d, mode, "in-app-keys", async (found) => {
          const s = await app.run(`(() => {
            const b = [...document.querySelectorAll('.iac-run.in .iac-bw')].at(-1);
            const bar = b.parentElement.querySelector('.iac-bar');
            const a = document.activeElement;
            const fill = (el) => (el ? getComputedStyle(el).backgroundColor : null);
            const tint = fill(b.querySelector('.iac-bub'));
            const rest = fill([...document.querySelectorAll('.iac-run.in .iac-bw')].find((x) => x !== b && x.querySelector('.iac-bub'))?.querySelector('.iac-bub'));
            return {
              focusVisible: b.matches(':focus-visible'),
              tint,
              rest,
              ring: getComputedStyle(b).outlineStyle,
              bar: !!bar,
              inBar: !!a?.closest('.iac-bar'),
              focused: a?.getAttribute('aria-label') ?? null,
              barAbove: bar ? bar.getBoundingClientRect().bottom <= b.getBoundingClientRect().top + 1 : null,
              afterInOrder: bar ? !!(b.compareDocumentPosition(bar) & Node.DOCUMENT_POSITION_FOLLOWING) : null,
              name: b.getAttribute('aria-label'),
              hidden: b.querySelector('.iac-w')?.getAttribute('aria-hidden') ?? null,
              wordsId: b.querySelector('.iac-w')?.id ?? null,
              describedBy: b.getAttribute('aria-describedby'),
              words: b.querySelector('.iac-w')?.textContent?.trim() ?? '',
              stops: bar ? bar.querySelectorAll('.iac-opt[tabindex="0"]').length : null,
              stopFocused: bar ? a?.getAttribute('tabindex') === '0' && !!a?.closest('.iac-bar') : null,
              // #37162 P2-B: the tapback the keyboard is on is tinted (a fill, never a ring).
              optFill: a?.closest('.iac-bar') ? getComputedStyle(a).backgroundColor : null,
              optRest: bar ? getComputedStyle([...bar.querySelectorAll('.iac-opt')].find((o) => o !== a && !o.classList.contains('picked'))).backgroundColor : null,
              optVisible: !!a?.matches(':focus-visible'),
            };
          })()`);
          if (d.finger) {
            if (!s.focusVisible) found.push("the message is not keyboard-focused");
            if (!s.tint || s.tint === s.rest) found.push(`no focus tint on a coarse pointer: ${s.tint} (at rest ${s.rest})`);
          } else {
            if (!s.bar || !s.inBar) found.push(`Enter left the focus out of the bar (${J(s.focused)})`);
            if (s.barAbove === false) found.push("the bar is drawn under the message");
            if (s.afterInOrder === false) found.push("the bar comes before the message in the keyboard's order");
            // m-2: the bar is one tab stop, and the focus is on it.
            if (s.stops !== 1) found.push(`the bar has ${s.stops} tab stops, not one`);
            if (!s.stopFocused) found.push("the focus is not on the bar's tab stop");
            if (!s.optVisible) found.push("the bar's tab stop is not :focus-visible");
            if (!s.optFill || s.optFill === s.optRest || /rgba\(0, 0, 0, 0\)|transparent/.test(s.optFill)) found.push(`P2-B: no focus tint on the bar's tapback: ${s.optFill} (at rest ${s.optRest})`);
          }
          if (s.ring !== "none") found.push(`a focus ring: ${s.ring}`);
          // P2-1: the words read as text; the name is who said it, never the words again; they describe the message.
          if (s.hidden !== null) found.push("the message's words are hidden from a screen reader");
          if (!s.wordsId || s.describedBy !== s.wordsId) found.push(`aria-describedby ${J(s.describedBy)} is not the words' id ${J(s.wordsId)}`);
          if (s.words && s.name?.includes(s.words.slice(0, 24))) found.push(`the name repeats the words: ${J(s.name)}`);
          return s;
        });
        if (!d.finger) {
          await key("Escape", "Escape", 27);
          await app.until(`!document.querySelector('.iac-bar') && document.activeElement?.classList.contains('iac-bw')`, 5_000).catch(() => notes.push(`${d.name} ${mode}: Escape did not give the message the focus back`));

          // #37162 m-d: the bar's tab stop follows the focus put on a tapback (a screen reader's cursor). m-b: a Firefox
          // screen reader's click says `detail` 1, as a mouse's: the message still takes the focus back, never the page.
          const LAST = `[...document.querySelectorAll('.iac-run.in .iac-bw')].at(-1)`;
          await key("Enter", "Enter", 13);
          await app.until(`!!document.activeElement?.closest('.iac-bar')`, 5_000).catch(() => {});
          // Solid writes the DOM a microtask after the focus moved: read it in a later script, as the sheet's check does.
          await app.run(`document.querySelectorAll('.iac-bar .iac-opt')[3].focus(); true`);
          await app.until(`document.querySelectorAll('.iac-bar .iac-opt')[3]?.tabIndex === 0`, 2_000).catch(() => {});
          const synced = await app.run(`[...document.querySelectorAll('.iac-bar .iac-opt')].findIndex((x) => x.tabIndex === 0)`);
          if (synced !== 3) notes.push(`${d.name} ${mode}: m-d: the bar's tab stop did not follow the focus (${synced})`);
          await app.run(`document.activeElement.dispatchEvent(new MouseEvent('click', { bubbles: true, cancelable: true, detail: 1 })); true`);
          await app.until(`!document.querySelector('.iac-bar') && document.activeElement === ${LAST}`, 5_000).catch(async () =>
            notes.push(`${d.name} ${mode}: m-b: a screen reader's click left the focus on ${J(await app.run(`document.activeElement?.className || document.activeElement?.tagName`))}`),
          );
          await wait(300);
          const srActs = await app.run(`getComputedStyle(${LAST}.querySelector('.iac-acts')).visibility`);
          if (srActs !== "visible") notes.push(`${d.name} ${mode}: m-b: React and Reply hidden from the keyboard's focus (${srActs})`);

          // m-b, m-1: a mouse's pick: the bar goes, the focus is never the page's, and React and Reply are not pinned.
          // React shows on hover (hidden, it takes no pointer): the mouse over the message first.
          const over = await app.run(`(() => { const r = ${LAST}.querySelector('.iac-bub').getBoundingClientRect(); return { x: r.left + r.width / 2, y: r.top + r.height / 2 }; })()`);
          await app.send("Input.dispatchMouseEvent", { type: "mouseMoved", x: over.x, y: over.y });
          await wait(300);
          await mouse(`.iac-run.in .iac-act[aria-label="React"]`);
          await app.until(`!!document.querySelector('.iac-bar')`, 5_000);
          await mouse(`.iac-bar .iac-opt[aria-label]`);
          await app.until(`!document.querySelector('.iac-bar')`, 5_000).catch(() => notes.push(`${d.name} ${mode}: m-b: a mouse's pick left the bar up`));
          await app.send("Input.dispatchMouseEvent", { type: "mouseMoved", x: 2, y: 2 });
          await wait(400);
          const byMouse = await app.run(`({ focus: document.activeElement === document.body ? 'body' : document.activeElement?.className ?? null, acts: getComputedStyle(${LAST}.querySelector('.iac-acts')).visibility })`);
          if (byMouse.focus === "body") notes.push(`${d.name} ${mode}: m-b: a mouse's pick dropped the focus to the page`);
          if (byMouse.acts !== "hidden") notes.push(`${d.name} ${mode}: m-1: React and Reply pinned open after a mouse's pick (${byMouse.acts})`);
          screens.push({ file: `${d.name}-${mode}-m-b`, synced, srActs, byMouse });

          // #41843 R-1: React pressed by a pointer keeps the focus (Firefox's click, a screen reader's): Escape gives the
          // message the focus back, never leaves it on React, which hides as the bar goes.
          const over1 = await app.run(`(() => { const r = ${LAST}.querySelector('.iac-bub').getBoundingClientRect(); return { x: r.left + r.width / 2, y: r.top + r.height / 2 }; })()`);
          await app.send("Input.dispatchMouseEvent", { type: "mouseMoved", x: over1.x, y: over1.y });
          await wait(300);
          await mouse(`.iac-run.in .iac-act[aria-label="React"]`);
          await app.until(`!!document.querySelector('.iac-bar')`, 5_000);
          await app.run(`${LAST}.querySelector('.iac-act[aria-label="React"]').focus(); true`);
          const r1Before = await app.run(`document.activeElement?.getAttribute('aria-label') ?? null`);
          await key("Escape", "Escape", 27);
          await app.until(`!document.querySelector('.iac-bar') && document.activeElement === ${LAST}`, 5_000).catch(() => {});
          const r1 = await app.run(`({ bar: !!document.querySelector('.iac-bar'), onMessage: document.activeElement === ${LAST}, focus: document.activeElement?.getAttribute('aria-label') ?? document.activeElement?.tagName ?? null, visible: !!document.activeElement?.matches(':focus-visible') })`);
          if (r1Before !== "React") notes.push(`${d.name} ${mode}: R-1: React did not hold the focus before Escape (${J(r1Before)})`);
          if (r1.bar || !r1.onMessage) notes.push(`${d.name} ${mode}: R-1: Escape from React left the focus on ${J(r1.focus)} (bar ${r1.bar})`);
          if (!r1.visible) notes.push(`${d.name} ${mode}: R-1: the message took the focus back, not as the keyboard's`);
          screens.push({ file: `${d.name}-${mode}-r-1`, before: r1Before, ...r1 });
          await app.send("Input.dispatchMouseEvent", { type: "mouseMoved", x: 2, y: 2 });

          // #41843 R-2: a message cut by the top edge of the log (12px of it above): Enter opens the bar over it, and the
          // tapback the focus lands on is scrolled into view rather than left above the edge (with preventScroll it stays off).
          await app.run(`__pill.inApp.standIn(${J({ feed: longFeed() })})`);
          await app.until(`document.querySelectorAll('.iac .iac-b').length >= 30`, 10_000);
          await wait(500);
          const TOP = `document.querySelector('[data-mid="l11"] > .iac-bw')`;
          await app.run(`(() => { const l = document.querySelector('.iac-log'), b = ${TOP}; l.scrollTop += b.getBoundingClientRect().top - l.getBoundingClientRect().top + 12; b.focus({ preventScroll: true }); return true; })()`);
          await wait(300);
          const r2Edge = await app.run(`Math.round(${TOP}.getBoundingClientRect().top - document.querySelector('.iac-log').getBoundingClientRect().top)`);
          await key("Enter", "Enter", 13);
          await app.until(`!!document.activeElement?.closest('.iac-bar')`, 5_000).catch(() => {});
          await wait(300);
          await shot(app, d, mode, "in-app-keys-top", async (found) => {
            const r2 = await app.run(`(() => {
              const a = document.activeElement, l = document.querySelector('.iac-log').getBoundingClientRect(), r = a.getBoundingClientRect();
              return { edge: ${r2Edge}, inBar: !!a?.closest('.iac-bar'), top: Math.round(r.top - l.top), bottom: Math.round(l.bottom - r.bottom), shown: r.top >= l.top - 1 && r.bottom <= l.bottom + 1, visible: !!a?.matches(':focus-visible') };
            })()`);
            if (r2Edge > -4) found.push(`R-2: the message is not cut by the top edge (${r2Edge}px), so the check proves nothing`);
            if (!r2.inBar) found.push("R-2: Enter left the focus out of the bar");
            if (!r2.shown) found.push(`R-2: the focused tapback is off the log (top ${r2.top}, bottom ${r2.bottom})`);
            if (!r2.visible) found.push("R-2: the focused tapback is not :focus-visible");
            return { r2 };
          });
          await key("Escape", "Escape", 27);
          await app.until(`!document.querySelector('.iac-bar')`, 5_000).catch(() => {});
          await app.run(`__pill.inApp.standIn(${J({ feed: feed() })})`);
          await app.until(`!!document.querySelector('[data-mid="m6"]')`, 10_000);
        }
        await app.run(`document.activeElement?.blur(); true`);

        // Settings, General: Open on, under This device.
        await go(app, { project: null, screen: { kind: "settings-page", area: "general" } });
        await app.until(`!!document.querySelector('.oo-pill')`, 15_000);
        await app.run(`document.querySelector('.oo-pill').scrollIntoView({ block: 'center' }); true`);
        await shot(app, d, mode, "open-on");
        await app.run(`document.querySelector('.oo-pill').click()`);
        await app.until(`!!document.querySelector('.oo-menu')`, 5_000);
        await shot(app, d, mode, "open-on-menu", async (found) => {
          const items = await app.run(`[...document.querySelectorAll('.oo-menu .u-menu-l')].map((x) => x.firstChild?.textContent?.trim())`);
          for (const want of ["Home", "New thread", "Inbox", "Pill-E"]) if (!items.includes(want)) found.push(`no ${want} in ${J(items)}`);
          return { items };
        });
        await app.send("Input.dispatchKeyEvent", { type: "keyDown", key: "Escape", code: "Escape", windowsVirtualKeyCode: 27 });
        await wait(300);

        // A new thread, with words typed: the place pill beside the title, then its list.
        await go(app, { project: null, screen: { kind: "new" } });
        await app.until(`!!document.querySelector('.ntp-pill') && !!document.querySelector('#msg')`, 15_000);
        await app.run(`(() => { const t = document.querySelector('#msg'); t.focus(); document.execCommand('selectAll'); document.execCommand('insertText', false, 'Plan the team offsite for March'); return true; })()`);
        await shot(app, d, mode, "new-thread");
        await app.run(`document.querySelector('.ntp-pill').click()`);
        await app.until(`!!document.querySelector('.ntp-l')`, 5_000);
        await shot(app, d, mode, "new-thread-picker", async (found) => {
          const opts = await app.run(`[...document.querySelectorAll('.ntp-l .ntp-n')].map((x) => x.textContent)`);
          if (opts[0] !== "Home") found.push(`options ${J(opts)}`);
          // H-1: nothing in the popover runs past its edges (the iPad's coarse pointer included), rows 44px under a finger.
          const clip = await app.run(`(() => {
            const pop = document.querySelector('.ntp-pop');
            if (!pop) return { popover: false, out: [], rows: [] };
            const b = pop.getBoundingClientRect();
            // A screen reader's words (\`.sr\`, 1px and clipped by design) are no part of what is drawn.
            const out = [...pop.querySelectorAll('*')].filter((e) => e.getClientRects().length && !e.matches('.sr, .u-sr')).flatMap((e) => {
              const r = e.getBoundingClientRect();
              const over = r.right > b.right + 0.5 || r.left < b.left - 0.5 || (e.scrollWidth > e.clientWidth + 1 && getComputedStyle(e).overflowX !== 'visible' && !e.matches('.ntp-n, .ntp-pn, input, .sr, .u-sr'));
              return over ? [(e.className?.baseVal ?? e.className ?? e.tagName) + ' ' + Math.round(r.left) + '..' + Math.round(r.right) + ' in ' + Math.round(b.left) + '..' + Math.round(b.right)] : [];
            });
            return { popover: true, out, rows: [...pop.querySelectorAll('.ntp-o')].map((o) => Math.round(o.getBoundingClientRect().height)), inView: b.right <= innerWidth && b.left >= 0 };
          })()`);
          if (clip.out.length) found.push(`clipped in the popover: ${J(clip.out.slice(0, 5))}`);
          if (clip.popover && !clip.inView) found.push("the popover runs off the screen");
          if (clip.popover && d.finger && clip.rows.some((h) => h < 44)) found.push(`rows under 44px for a finger: ${J(clip.rows)}`);
          return { opts, clip };
        });
        await app.send("Input.dispatchKeyEvent", { type: "keyDown", key: "Escape", code: "Escape", windowsVirtualKeyCode: 27 });
        await wait(300);

        // m5: a word still being composed (IME) as the place is switched moves with the draft, and nothing is written
        // back to the place it left. Once, on the computer in Ink: no picture.
        if (!d.finger && mode === MODES[0]) {
          await go(app, { project: null, screen: { kind: "new" } });
          await app.until(`!!document.querySelector('.ntp-pill') && !!document.querySelector('#msg')`, 15_000);
          await app.run(`(() => { const t = document.querySelector('#msg'); t.focus(); document.execCommand('selectAll'); document.execCommand('insertText', false, 'Book the venue for the off'); return true; })()`);
          await app.send("Input.imeSetComposition", { text: "site", selectionStart: 4, selectionEnd: 4 });
          await wait(200);
          await app.run(`document.querySelector('.ntp-pill').click()`);
          await app.until(`document.querySelectorAll('.ntp-l .ntp-o').length > 1`, 5_000);
          const to = await app.run(`(() => { const o = [...document.querySelectorAll('.ntp-l .ntp-o')].find((x) => !x.classList.contains('cur')); o.click(); return location.hash; })()`);
          await wait(800);
          const left = await app.run(`(() => { const all = {}; for (let i = 0; i < localStorage.length; i++) { const k = localStorage.key(i); if (k.startsWith('pill:draft:new:')) all[k] = localStorage.getItem(k); } return all; })()`);
          const home = left["pill:draft:new:home"];
          const moved = Object.entries(left).find(([k]) => k !== "pill:draft:new:home")?.[1] ?? "";
          screens.push({ file: "m5-ime-draft", to, left });
          if (home) notes.push(`m5: written back to Home after the switch: ${J(home)}`);
          if (!/Book the venue for the offsite/.test(moved)) notes.push(`m5: the draft did not move: ${J(left)}`);
          for (const k of Object.keys(left)) await app.run(`localStorage.removeItem(${J(k)}); true`);
        }

        // The Assistant's channels with the In-app channel's page.
        await app.run(`__pill.assistant.fixture({ inApp: true })`);
        await go(app, { project: null, screen: { kind: "assistant", tab: "lines", sel: "line:In-app" } });
        await app.until(`!!document.querySelector('.asx .adp .adh h2')`, 15_000);
        await shot(app, d, mode, "lines-in-app", async (found) => {
          const t = await app.run(`document.querySelector('.asx .adp')?.innerText ?? ''`);
          // "Open <assistant>": the stand-in's workspace names its assistant on its own.
          if (!/Open \S/.test(t)) found.push("no Open <assistant>");
          for (const want of ["Typing indicators", "Reactions", "Home sidebar", "Notifications"]) if (!t.includes(want)) found.push(`no ${want}`);
          return {};
        });
        await app.run(`__pill.assistant.clear()`);

        // A desktop's sidebar dragged to 180px, with a long name: cut with an ellipsis inside the card, nothing past it.
        if (d.name === "desktop") {
          await go(app, { project: null, screen: { kind: "none" } });
          await app.until(`!!document.querySelector('.col .ia-card[data-in-app]')`, 15_000);
          await app.run(`(() => { document.querySelector('.app.r27').style.setProperty('--col-w', '180px'); document.querySelector('.ia-card .ia-name').textContent = 'Hearth, the house assistant for everything at home'; return true; })()`);
          await shot(app, d, mode, "home-narrow", async (found) => {
            const entry = await app.run(ENTRY);
            if (!entry) return void found.push("no In-app card");
            if (!entry.clipped || entry.ellipsis !== "ellipsis") found.push(`the long name is not cut: ${J({ clipped: entry.clipped, ellipsis: entry.ellipsis })}`);
            if (entry.right > entry.colEnd + 0.5) found.push(`past the column's end: ${entry.right} > ${entry.colEnd}`);
            // The well, the name and the chevron (the count too when there is one), left to right, none hidden.
            if (entry.order.length < 3 || !entry.order.every((x, i, a) => !i || a[i - 1] < x)) found.push(`marks ${J(entry.order)}`);
            return { entry };
          });
        }
      } catch (e) {
        notes.push(`${d.name} ${mode}: ${String(e?.message ?? e).slice(0, 400)}`);
        await app.shot(join(out, `${d.name}-${mode}-error.png`)).catch(() => {});
      }
    }
    // The phone's Home with pinned Views (upright): they list below the card, the card still right under Home.
    if (d.name === "phone") {
      const seeded = seedViews(app.hub);
      if (!seeded.home.length) notes.push(`phone: no Home Views seeded: ${seeded.said.join("; ")}`);
      for (const mode of MODES) {
        try {
          await load(app, d, mode, "#/", { zero: true });
          await go(app, { project: null, screen: { kind: "none" } });
          await app.until(`!!document.querySelector('.col .ia-card[data-in-app]') && !!document.querySelector('.col li.vw-li > button.vw-row[data-view]')`, 20_000);
          await shot(app, d, mode, "home-pinned", async (found) => {
            const entry = await app.run(ENTRY);
            entryFound(d, entry, found, { count: null });
            const pins = await app.run(`(() => { const c = document.querySelector('.col .ia-card'); const v = document.querySelector('.col li.vw-li > button.vw-row[data-view]'); return { below: !!(c && v) && v.getBoundingClientRect().top > c.getBoundingClientRect().bottom, list: c?.parentElement.nextElementSibling?.tagName ?? null }; })()`);
            if (!pins.below) found.push("the pinned Views are not below the card");
            if (pins.list !== "UL") found.push(`after the card: ${J(pins.list)}`);
            return { entry, pins };
          });
        } catch (e) {
          notes.push(`${d.name} ${mode} pinned: ${String(e?.message ?? e).slice(0, 400)}`);
          await app.shot(join(out, `${d.name}-${mode}-pinned-error.png`)).catch(() => {});
        }
      }
    }
  } finally {
    await app.close();
  }
}

writeFileSync(join(out, "notes.json"), J({ notes, screens }, null, 2));
console.log(J({ notes, screens }, null, 2));
process.exit(notes.length ? 1 : 0);
