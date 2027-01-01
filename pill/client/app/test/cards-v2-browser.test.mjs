// Cards in their second design under a hand, in Chrome on the running app: a plot walked by the keyboard, a finger that
// goes down from a plot scrolling the chat and one that goes along it reading the line, motion asked off, a page that
// reads right to left, and the hub's word on which design a card is drawn in.
//   CHROME=… node --test test/cards-v2-browser.test.mjs   (needs pill/target/release/pill-hub and a vite build)

import { after, before, test } from "node:test";
import assert from "node:assert/strict";
import { openApp } from "./browser.mjs";
import { BRIDGE, POLICY, view } from "./cards-fixture.mjs";
import { V2, cardsV2, id, statesV2 } from "./cards-v2-fixture.mjs";

const J = JSON.stringify;
const skip = !process.env.CHROME && "CHROME is not set";
const wait = (ms) => new Promise((r) => setTimeout(r, ms));
const PLOT = `document.querySelector('[data-card="${id(1)}"] .c2-plot-b')`;
const LOG = "document.querySelector('.iac-log')";
let app;
const stop = new AbortController();

/** The chat with these cards, drawn in the design the stand-in hub says. */
async function show(cards, features) {
  const at = Date.now();
  const feed = { rev: 9, thread: "thr_stand_in", typing: false, reactions: {}, messages: cards.map((c, i) => ({ message_id: `m${i}`, side: "in", text: "", at: at - (cards.length - i) * 60_000, card: { id: c.card.id, title: c.card.title, view: c.card } })) };
  await app.run(`__pill.inApp.cards(${J({ cards, features })})`);
  await app.run(`__pill.inApp.standIn(${J({ feed })})`);
  await app.run(`__pill.go(${J({ project: null, screen: { kind: "in-app" } })})`);
  await app.until(`document.querySelectorAll('.iac .iac-card[data-card]').length === ${cards.length} && !document.querySelector('.iac-card.wait')`, 20_000);
  await wait(400);
}
const top = (n) => app.run(`(() => { const l = ${LOG}, c = document.querySelector('[data-card="${id(n)}"]'); l.scrollTop += c.getBoundingClientRect().top - l.getBoundingClientRect().top - 40; return true; })()`);
const key = async (k) => {
  for (const type of ["keyDown", "keyUp"]) await app.send("Input.dispatchKeyEvent", { type, key: k, code: k });
  await wait(60);
};
const plot = () => app.run(`(() => { const p = ${PLOT}; return { at: Number(p.getAttribute('aria-valuenow')), most: Number(p.getAttribute('aria-valuemax')), says: p.getAttribute('aria-valuetext'), on: p.parentElement.classList.contains('is-on'), figure: document.querySelector('[data-card="${id(1)}"] .c2-fig.is-hero').getAttribute('aria-label') }; })()`);

before(async () => {
  if (skip) return;
  app = await openApp({ width: 1440, height: 900, hover: true, signal: stop.signal });
  await app.until("typeof __pill !== 'undefined' && !!__pill.inApp", 30_000);
});
after(async () => {
  await app?.close();
  stop.abort();
});

test("a plot is walked by the keyboard: arrows, a page, Home, End, and Escape back to now", { skip, timeout: 120_000 }, async () => {
  await show(cardsV2().slice(0, 3), V2);
  await app.run(`(${PLOT}.focus(), true)`);
  const now = await plot();
  assert.equal(now.at, now.most, "it stands at now");
  assert.equal(now.on, false);
  assert.match(now.says, /^AED 22\.85, /, "a value and when");
  await key("ArrowLeft");
  const back = await plot();
  assert.deepEqual([back.at, back.on], [now.most - 1, true]);
  assert.ok(back.says.startsWith(back.figure), `the lead figure is the point's: ${J(back)}`);
  await key("PageDown");
  assert.equal((await plot()).at, now.most - 6);
  await key("ArrowRight");
  assert.equal((await plot()).at, now.most - 5);
  await key("Home");
  assert.equal((await plot()).at, 0);
  await key("ArrowLeft");
  assert.equal((await plot()).at, 0, "and no further");
  await key("End");
  assert.equal((await plot()).at, now.most);
  await key("Escape");
  const left = await plot();
  assert.deepEqual([left.on, left.figure], [false, now.figure]);
});

test("a finger down a plot scrolls the chat; one along it reads the line and leaves the chat where it is", { skip, timeout: 120_000 }, async () => {
  await app.send("Emulation.setDeviceMetricsOverride", { width: 390, height: 844, deviceScaleFactor: 0, mobile: true });
  await app.send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 5 });
  try {
    await show(cardsV2().slice(0, 7), V2);
    await top(1);
    await wait(300);
    const drag = async (dx, dy) => {
      const from = await app.run(`${LOG}.scrollTop`);
      const p = await app.run(`(() => { const r = ${PLOT}.getBoundingClientRect(); return { x: r.x + r.width * 0.6, y: r.y + r.height * 0.6 }; })()`);
      await app.send("Input.dispatchTouchEvent", { type: "touchStart", touchPoints: [p] });
      for (let i = 1; i <= 12; i++) {
        await app.send("Input.dispatchTouchEvent", { type: "touchMove", touchPoints: [{ x: p.x + (dx * i) / 12, y: p.y + (dy * i) / 12 }] });
        await wait(16);
      }
      const held = await plot();
      await app.send("Input.dispatchTouchEvent", { type: "touchEnd", touchPoints: [] });
      await wait(500);
      return { moved: (await app.run(`${LOG}.scrollTop`)) - from, held, let: await plot() };
    };
    const down = await drag(0, -140);
    assert.ok(down.moved > 60, `the chat scrolled: ${J(down)}`);
    assert.equal(down.let.on, false, "and the line was let go");
    await top(1);
    await wait(300);
    const along = await drag(-120, 0);
    assert.equal(along.moved, 0, "the chat stayed");
    assert.equal(along.held.on, true, "the line was read");
    assert.ok(along.held.at < along.held.most);
    assert.equal(along.let.on, false);
  } finally {
    await app.send("Emulation.setTouchEmulationEnabled", { enabled: false });
    await app.send("Emulation.setDeviceMetricsOverride", { width: 1440, height: 900, deviceScaleFactor: 0, mobile: false });
  }
});

test("motion asked off: a range chosen is drawn at once, line, capsule and figure", { skip, timeout: 120_000 }, async () => {
  const moving = async (value) => {
    await app.send("Emulation.setEmulatedMedia", { features: [{ name: "prefers-reduced-motion", value }] });
    await show(cardsV2().slice(0, 2), V2);
    // How many different lines are drawn in the half second after a range is chosen, and what is still in motion then.
    return app.run(`(async () => { const c = document.querySelector('[data-card="${id(1)}"]'); const line = () => c.querySelector('.c2-ln').getAttribute('d'); const seen = new Set(); c.querySelectorAll('.c2-tabs button')[4].click(); const t0 = performance.now(); let busy = 0; while (performance.now() - t0 < 500) { await new Promise(requestAnimationFrame); seen.add(line()); busy = Math.max(busy, c.getAnimations({ subtree: true }).length); } return { lines: seen.size, busy }; })()`);
  };
  try {
    const off = await moving("reduce");
    assert.ok(off.lines <= 2, `drawn at once: ${J(off)}`);
    assert.equal(off.busy, 0, "nothing in it moves");
    const on = await moving("no-preference");
    assert.ok(on.lines > 3, `else it moves there: ${J(on)}`);
  } finally {
    await app.send("Emulation.setEmulatedMedia", { features: [] });
  }
});

test("right to left: time still runs to the right, the rest is laid the way the page reads, and nothing leaves its card", { skip, timeout: 120_000 }, async () => {
  await show(cardsV2().slice(0, 9), V2);
  await app.run("(document.documentElement.dir = 'rtl', true)");
  try {
    await wait(300);
    const s = await app.run(`(() => {
      const card = (n) => document.querySelector('[data-card="' + n + '"]');
      const x = (e) => { const r = e.getBoundingClientRect(); return (r.left + r.right) / 2; };
      const price = card(${J(id(1))}), trip = card(${J(id(8))}), poll = card(${J(id(9))});
      const plot = price.querySelector('.c2-plot-b').getBoundingClientRect();
      const tabs = [...price.querySelectorAll('.c2-tabs button')];
      const on = tabs.find((b) => b.getAttribute('aria-checked') === 'true');
      const [from, to] = [...trip.querySelectorAll('.c2-stop')];
      const fill = poll.querySelector('.c2-choice li i').getBoundingClientRect(), row = poll.querySelector('.c2-choice li').getBoundingClientRect();
      const out = [];
      for (const c of document.querySelectorAll('.iac-card.v2')) if (c.scrollWidth > c.clientWidth + 1) out.push(c.dataset.card.slice(-2));
      const l = ${LOG};
      return { now: Math.round(plot.right - x(price.querySelector('.c2-dot'))), dates: x(price.querySelector('.c2-ends span')) < x(price.querySelector('.c2-ends span:last-child')), thumb: Math.round(x(price.querySelector('.c2-thumb')) - x(on)), trip: x(from) > x(to), fill: Math.round(row.right - fill.right), out, log: l.scrollWidth - l.clientWidth };
    })()`);
    assert.deepEqual(s, { now: 0, dates: true, thumb: 0, trip: true, fill: 0, out: [], log: 0 });
    await app.run(`(${PLOT}.focus(), true)`);
    const at = (await plot()).at;
    await key("ArrowLeft");
    assert.equal((await plot()).at, at - 1, "left is back in time here too");
    await key("Escape");
  } finally {
    await app.run("(document.documentElement.removeAttribute('dir'), true)");
  }
});

test("a hub that does not say cards_ux_v2 draws today's cards, and a kind it does not know as its words, once", { skip, timeout: 120_000 }, async () => {
  const newer = statesV2().cards.find((c) => c.card.id === id(41));
  const cards = [...cardsV2().slice(0, 2), { ...newer, content: { ...newer.content, summary: "A plan in three parts" } }];
  await show(cards, []);
  const drawn = () => app.run(`({ v2: document.querySelectorAll('.iac-card.v2').length, blocks: document.querySelectorAll('.c2-bs').length, first: document.querySelectorAll('.iac-qc').length, said: (document.querySelector('[data-card="${id(41)}"]').innerText.match(/A plan in three parts/g) ?? []).length, share: [...document.querySelectorAll('[data-card="${id(41)}"] .iac-card-acts button')].map((b) => b.textContent.trim()) })`);
  assert.deepEqual(await drawn(), { v2: 0, blocks: 0, first: 3, said: 1, share: ["Revoke"] });
  await show(cards, V2);
  const s = await drawn();
  assert.deepEqual([s.v2, s.blocks, s.first, s.said], [3, 2, 0, 0], "and the second where it does, a card of blocks never by its summary");
  assert.match(await app.run(`document.querySelector('[data-card="${id(41)}"]').innerText`), /Update Pill to see this card/);
});

test("a mini-app cut in the chat: in the first design nothing lies over its last slider, dragged to its end by a finger, and Expand is the word under it; the second keeps its button", { skip, timeout: 120_000 }, async () => {
  // A slider across the foot of what shows, on a page `tall` px high: past the first design's 320, or the second's 560.
  const slider = (n, tall, foot) => ({
    card: view(n, "interactive_html", null, "Savings"),
    content: { kind: "interactive_html", title: "Savings", caption: "", subcaption: "", summary: "", page: `<!doctype html>${POLICY}${BRIDGE}<style>*{box-sizing:border-box;margin:0}body{height:${tall}px;padding:${foot - 40}px 14px 0}input{display:block;width:100%;height:28px}</style><input type="range" min="0" max="100" value="0"><script>document.querySelector('input').addEventListener('change',function(){pillCard.action({at:+this.value})})</script>` },
  });
  const CARD = (n) => `document.querySelector('[data-card="${id(n)}"]')`;
  const SHEET = "!!document.querySelector('.iac-card-sheet iframe')";
  const cut = async (n) => {
    await app.run(`(${CARD(n)}.querySelector('.iac-frame').scrollIntoView({ block: 'center' }), true)`);
    await app.until(`${CARD(n)}.querySelector('.iac-frame').classList.contains('is-cut')`, 20_000);
    await wait(600);
  };
  const words = (n) => app.run(`[...${CARD(n)}.querySelectorAll('.iac-card-acts button')].map((b) => b.textContent.trim())`);
  const shut = async () => {
    await app.run("(document.querySelector('.iac-card-sheet .u-sheet-x').click(), true)");
    await app.until(`!(${SHEET})`, 5_000);
  };
  await app.send("Emulation.setDeviceMetricsOverride", { width: 390, height: 844, deviceScaleFactor: 0, mobile: true });
  await app.send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 5 });
  try {
    await show([slider(61, 330, 320)], []);
    await cut(61);
    assert.equal(await app.run(`${CARD(61)}.querySelectorAll('.iac-frame button').length`), 0, "nothing of the app's over the page");
    const r = await app.run(`(() => { const b = ${CARD(61)}.querySelector('iframe').getBoundingClientRect(); return { from: b.x + 22, to: b.right - 22, y: b.y + 294 }; })()`);
    const touch = (type, x) => app.send("Input.dispatchTouchEvent", { type, touchPoints: x === undefined ? [] : [{ x, y: r.y }] });
    await touch("touchStart", r.from);
    for (let i = 1; i <= 12; i++) (await touch("touchMove", r.from + ((r.to - r.from) * i) / 12), await wait(16));
    await touch("touchEnd");
    const said = async () => (await app.run("__pill.inApp.cardActions()")).filter((a) => a.card === id(61)).map((a) => a.payload.at);
    for (let i = 0; i < 40 && !(await said()).length; i++) await wait(100);
    assert.deepEqual(await said(), [100], "dragged to its end");
    // Its thumb, now at that end, is the page's under a tap too.
    await touch("touchStart", r.to);
    await touch("touchEnd");
    await wait(500);
    assert.equal(await app.run(SHEET), false, "a tap on it opens nothing");
    assert.deepEqual(await words(61), ["Expand", "Share", "Revoke"]);
    await app.run(`(${CARD(61)}.querySelector('.iac-card-acts button').click(), true)`);
    await app.until(SHEET, 10_000);
    await shut();

    await show([slider(62, 700, 560)], V2);
    await cut(62);
    assert.deepEqual(await words(62), [], "no word under it");
    await app.run(`(${CARD(62)}.querySelector('.iac-frame > .iac-frame-more').click(), true)`);
    await app.until(SHEET, 10_000);
    await shut();
  } finally {
    await app.send("Emulation.setTouchEmulationEnabled", { enabled: false });
    await app.send("Emulation.setDeviceMetricsOverride", { width: 1440, height: 900, deviceScaleFactor: 0, mobile: false });
  }
});

test("a change its card gives is said as given until a hand is on the line; the keyboard's place shows before it moves", { skip, timeout: 120_000 }, async () => {
  const cards = statesV2().cards.filter((c) => [21, 58].map(id).includes(c.card.id));
  await show(cards, V2);
  const at = (n) => `document.querySelector('[data-card="${id(n)}"]')`;
  const says = (n) => app.run(`(() => { const d = ${at(n)}.querySelector('.c2-delta'); return { words: d.innerText.replace(/\\s+/g, ' ').trim(), arrow: !!d.querySelector('.c2-arrow'), tone: d.dataset.tone, line: ${at(n)}.querySelector('.c2-plot').dataset.tone }; })()`);
  assert.deepEqual(await says(58), { words: "+3 ms", arrow: false, tone: "flat", line: "flat" });
  // Reached by the keyboard, as only that shows where it is.
  await app.run(`(${at(58)}.querySelector('.c2-plot-b').focus({ focusVisible: true }), true)`);
  await wait(250);
  assert.equal(await app.run(`getComputedStyle(${at(58)}.querySelector('.c2-hair')).opacity`), "1");
  await key("ArrowLeft");
  const back = await says(58);
  assert.deepEqual([back.arrow, back.line, /30\.0%$/.test(back.words)], [true, "flat", true], J(back));
  await key("Escape");
  assert.equal((await says(58)).words, "+3 ms");
  await app.run(`(${at(21)}.querySelector('.c2-plot-b').focus({ focusVisible: true }), true)`);
  await wait(250);
  assert.notEqual(await app.run(`getComputedStyle(${at(21)}.querySelector('.c2-cols .is-lit'), '::before').content`), "none", "bars too");
  await app.run("(document.activeElement.blur(), true)");
});

test("a public card with no link says so once, and its menu opens on Expand, or on Revoke with no line over it", { skip, timeout: 120_000 }, async () => {
  const all = statesV2().cards;
  const off = all.find((c) => c.card.id === id(58));
  const facts = { card: { ...all.find((c) => c.card.id === id(41)).card, title: "Seat" }, content: { kind: "structured", template: "blocks", title: "Seat", subtitle: "", summary: "", data: { blocks: [{ type: "facts", items: [{ label: "Seat", value: "14A" }] }] } } };
  await show([off, facts], V2);
  const menu = async (n) => {
    await app.run(`(document.querySelector('[data-card="${id(n)}"] .c2-top button[aria-label="Card actions"]').click(), true)`);
    await app.until(`!!document.querySelector('.u-menu-i')`, 5_000);
    const s = await app.run(`({ lines: [...document.querySelectorAll('.u-menu-i')].map((x) => x.innerText.trim()), rules: document.querySelectorAll('.u-menu-r').length })`);
    await key("Escape");
    await app.until(`!document.querySelector('.u-menu-i')`, 5_000);
    return s;
  };
  assert.equal(await app.run(`document.querySelector('[data-card="${id(58)}"]').innerText.match(/pill\\.link off/g)?.length`), 1);
  assert.deepEqual(await menu(41), { lines: ["Revoke"], rules: 0 });
  assert.deepEqual(await menu(58), { lines: ["Expand", "Revoke"], rules: 1 });
});

test("a card with nothing to press keeps its note on the title's line, at the card's own edge", { skip, timeout: 120_000 }, async () => {
  const gone = statesV2().cards.find((c) => c.card.id === id(56));
  await show([gone], V2);
  const at = await app.run(`(() => { const c = document.querySelector('[data-card="${id(56)}"]'); const n = c.querySelector('.iac-card-n').getBoundingClientRect(); const w = document.createRange(); w.selectNodeContents(c.querySelector('.iac-card-t')); const t = w.getClientRects()[0]; return { buttons: c.querySelectorAll('.c2-top button').length, off: Math.abs((t.top + t.bottom - n.top - n.bottom) / 2), edge: Math.round(c.getBoundingClientRect().right - n.right) }; })()`);
  assert.equal(at.buttons, 0);
  assert.ok(at.off <= 1.5, J(at));
  assert.equal(at.edge, 18);
});

test("a stat's own words lead as written; a hand on its line has that point's number in the same place, and lets the words back", { skip, timeout: 120_000 }, async () => {
  const cards = statesV2().cards.filter((c) => [60, 61, 62].map(id).includes(c.card.id));
  await show(cards, V2);
  const at = (n) => `document.querySelector('[data-card="${id(n)}"]')`;
  /** What is seen of the lead, and where the line under it starts. */
  const lead = (n) => app.run(`(() => { const c = ${at(n)}; const seen = [...c.querySelectorAll('.c2-own > *')].filter((e) => getComputedStyle(e).visibility === 'visible'); return { says: seen.map((e) => e.getAttribute('aria-label') ?? e.innerText.replace(/\\s+/g, ' ').trim()), size: seen.map((e) => parseFloat(getComputedStyle(e).fontSize)), line: Math.round(c.querySelector('.c2-plot')?.getBoundingClientRect().top - c.getBoundingClientRect().top) }; })()`);
  assert.deepEqual((await lead(61)).says, ["004512"]);
  // Words set as a figure are as tall, for their size, as the digits that take their place: nothing round them is nearer.
  const tall = await app.run(`[...${at(60)}.querySelectorAll('.c2-own > .c2-fig')].map((e) => e.querySelector('bdi, number-flow').getBoundingClientRect().height / parseFloat(getComputedStyle(e).fontSize))`);
  assert.equal(tall.length, 2);
  assert.ok(Math.abs(tall[0] - tall[1]) < 0.03, J(tall));
  for (const [n, words, point] of [[60, "1.2M people", /^1,1\d\d,\d{3} people$/], [62, "Between twelve and fourteen days", /^1\d days$/]]) {
    const rest = await lead(n);
    assert.deepEqual(rest.says, [words]);
    await app.run(`(${at(n)}.querySelector('.c2-plot-b').focus({ focusVisible: true }), true)`);
    await key("Home");
    await wait(250);
    await key("ArrowRight");
    await wait(250);
    const read = await lead(n);
    assert.equal(read.says.length, 1, J(read));
    assert.match(read.says[0], point);
    assert.equal(read.line, rest.line, "the line stays under the hand");
    await key("Escape");
    await wait(250);
    assert.deepEqual(await lead(n), rest);
  }
  await app.run("(document.activeElement.blur(), true)");
});

test("figures side by side: their bars end on one line at every width, whatever drops under a figure", { skip, timeout: 120_000 }, async () => {
  const cards = [cardsV2()[2], ...statesV2().cards.filter((c) => [59, 64].map(id).includes(c.card.id))];
  await show(cards, V2);
  const seen = [];
  try {
    for (const w of [250, 280, 320, 360, 420, 480, 640]) {
      await app.run(`(document.querySelectorAll('.iac-card.v2').forEach((c) => c.style.cssText = 'width:${w}px;max-width:none;min-width:0'), true)`);
      await wait(120);
      seen.push(...(await app.run(`[...document.querySelectorAll('.iac-card.v2')].flatMap((c) => { const rows = new Map(); for (const m of c.querySelectorAll('.c2-m')) { const y = m.getBoundingClientRect().top; rows.set(y, [...(rows.get(y) ?? []), m]); } return [...rows.values()].filter((r) => r.length > 1).map((r) => { const at = (s, k) => r.map((m) => m.querySelector(s).getBoundingClientRect()[k]); const b = at('.c2-mini', 'bottom'), h = at('.c2-mv', 'height'); return { card: c.dataset.card.slice(-2), w: Math.round(c.getBoundingClientRect().width), step: Math.max(...b) - Math.min(...b), drops: Math.max(...h) - Math.min(...h) > 8 }; }); })`)));
    }
  } finally {
    await app.run("(document.querySelectorAll('.iac-card.v2').forEach((c) => c.removeAttribute('style')), true)");
  }
  assert.ok(seen.length > 12, J(seen));
  assert.ok(seen.some((s) => s.card === "64" && s.drops), `a change does drop under one figure and not its neighbour: ${J(seen)}`);
  assert.deepEqual(seen.filter((s) => s.step !== 0), []);
});

test("a hand on a line whose words have a scale reads each point in it, on its date alone", { skip, timeout: 120_000 }, async () => {
  await show(statesV2().cards.filter((c) => [65, 66].map(id).includes(c.card.id)), V2);
  const at = (n) => `document.querySelector('[data-card="${id(n)}"]')`;
  const read = (n) => app.run(`(() => { const c = ${at(n)}; const f = [...c.querySelectorAll('.c2-own > .c2-fig')].find((e) => getComputedStyle(e).visibility === 'visible'); return { says: f.getAttribute('aria-label'), drawn: f.querySelector('number-flow')?.shadowRoot?.querySelector('[part~="suffix"]')?.textContent.trim() ?? null, beside: c.querySelector('.c2-beside').textContent, value: c.querySelector('.c2-plot-b').getAttribute('aria-valuetext') }; })()`);
  for (const [n, words, first] of [[65, "\u2212$4.2M", "\u2212$3.1M"], [66, "AED 1.2M", "AED 0.80M"]]) {
    assert.equal((await read(n)).says, words);
    await app.run(`(${at(n)}.querySelector('.c2-plot-b').focus({ focusVisible: true }), true)`);
    await key("Home");
    await wait(300);
    const s = await read(n);
    assert.equal(s.says, first);
    assert.equal(s.drawn, "M", `the scale is drawn, not only read out: ${J(s)}`);
    assert.match(s.beside, /^\d{1,2} [A-Z][a-z]{2}$/);
    assert.equal(s.value, `${first}, ${s.beside}`);
    await key("Escape");
  }
  assert.match(await app.run(`${at(66)}.querySelector('.c2-gk').textContent`), /1\.25M$/, "a goal on that line is in its scale, and not rounded to it");
  await app.run("(document.activeElement.blur(), true)");
});

test("west of UTC, points at midnight UTC are still their own dates: under a hand, read out, and at both ends", { skip, timeout: 120_000 }, async () => {
  const card = statesV2().cards.find((c) => c.card.id === id(66));
  const dates = [21, 22, 24].map((d, i) => [Date.UTC(2026, 11, d), [0.8, 0.9, 1.2][i]]);
  await app.send("Emulation.setTimezoneOverride", { timezoneId: "America/New_York" });
  try {
    await show([{ ...card, content: { ...card.content, data: { ...card.content.data, points: dates } } }], V2);
    assert.equal(await app.run(`new Date(${dates[0][0]}).getDate()`), 20, "the page is in that zone");
    const at = `document.querySelector('[data-card="${id(66)}"]')`;
    assert.deepEqual(await app.run(`['21 Dec', '24 Dec'].map((d) => ${at}.textContent.includes(d))`), [true, true]);
    await app.run(`(${at}.querySelector('.c2-plot-b').focus({ focusVisible: true }), true)`);
    for (const [k, day] of [["Home", "21 Dec"], ["ArrowRight", "22 Dec"], ["ArrowRight", "24 Dec"]]) {
      await key(k);
      const s = await app.run(`({ beside: ${at}.querySelector('.c2-beside').textContent, value: ${at}.querySelector('.c2-plot-b').getAttribute('aria-valuetext') })`);
      assert.equal(s.beside, day);
      assert.ok(s.value.endsWith(`, ${day}`), J(s));
    }
    await key("Escape");
    await app.run("(document.activeElement.blur(), true)");
  } finally {
    await app.send("Emulation.setTimezoneOverride", { timezoneId: "" });
  }
});
