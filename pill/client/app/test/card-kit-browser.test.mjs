// A mini-app made with `kit: 1`, in Chrome on the running app, its page as the hub hands it over (the policy, the bridge
// and the kit all read from the hub's sources): drawn under the app's own policies and the page's with none of them
// broken, in the app's colours whatever the machine's own scheme is, at its own height to 560px and then with Expand, its
// controls working by hand and by the keyboard, and read the way the app reads.
//   CHROME=… node --test test/card-kit-browser.test.mjs   (needs pill/target/release/pill-hub and a vite build)

import { after, before, test } from "node:test";
import assert from "node:assert/strict";
import { openApp } from "./browser.mjs";
import { id, view, withKit } from "./cards-fixture.mjs";
import { V2 } from "./cards-v2-fixture.mjs";
import { kitCards } from "./card-kit-fixture.mjs";

const J = JSON.stringify;
const skip = !process.env.CHROME && "CHROME is not set";
const wait = (ms) => new Promise((r) => setTimeout(r, ms));
const stop = new AbortController();
let app;

/** Page code of a frame's own, before the kit: what breaks the policy, or throws, is kept. */
const EAR = `<script>window.__bad=[];document.addEventListener('securitypolicyviolation',function(e){__bad.push(e.effectiveDirective+' '+e.blockedURI)});window.addEventListener('error',function(e){__bad.push(String(e.message))});</script>`;
const FRAME = (n) => `document.querySelector('.iac [data-card="${id(n)}"] .iac-frame iframe')`;
const box = (n) => app.run(`(() => { const f = ${FRAME(n)}, w = f.closest('.iac-frame'); return { h: Math.round(w.getBoundingClientRect().height), more: !!w.querySelector('.iac-frame-more'), name: f.getAttribute('name') }; })()`);

async function show(cards, mode = "ink") {
  await app.send("Page.navigate", { url: `http://localhost:${app.port}/?mode=${mode}` });
  await app.until(`typeof __pill !== 'undefined' && !!__pill.inApp && document.documentElement.dataset.mode === ${J(mode)} && !!document.querySelector('.col')`, 30_000);
  await put(cards);
}
async function put(cards) {
  const at = Date.now();
  const feed = { rev: 9, thread: "thr_stand_in", typing: false, reactions: {}, messages: cards.map((c, i) => ({ message_id: `m${i}`, side: "in", text: "", at: at - (cards.length - i) * 60_000, card: { id: c.card.id, title: c.card.title, view: c.card } })) };
  await app.run(`__pill.inApp.cards(${J({ cards, features: V2 })})`);
  await app.run(`__pill.inApp.standIn(${J({ feed })})`);
  await app.run(`__pill.go(${J({ project: null, screen: { kind: "in-app" } })})`);
  await app.until(["true", ...cards.map((c) => `!!document.querySelector('.iac [data-card="${c.card.id}"] iframe')`)].join(" && "), 20_000);
}
/** One card whose page runs `probe` once it has drawn and sends what it returns as its action. */
async function asked(n, own, probe, mode) {
  const page = withKit(`${own}<script>setTimeout(function(){pillCard.action(${probe})},700)</script>`, EAR);
  const card = { card: view(n, "interactive_html", null, `Probe ${n}`), content: { kind: "interactive_html", title: `Probe ${n}`, caption: "", subcaption: "", summary: "", page, kit: 1 } };
  await (mode ? show([card], mode) : put([card]));
  await app.run(`${FRAME(n)}.scrollIntoView({ block: 'center' }); true`);
  for (let i = 0; i < 60; i++) {
    const said = (await app.run(`__pill.inApp.cardActions()`)).filter((a) => a.card === id(n));
    if (said.length) return said.at(-1).payload;
    await wait(250);
  }
  throw new Error(`card ${n} said nothing`);
}

before(async () => {
  if (skip) return;
  // As app.pill.link is served: the app's own policy, and the sandbox frame's on its host page.
  app = await openApp({ pages: true, width: 1440, height: 1100, hover: true, signal: stop.signal });
});
after(async () => {
  await app?.close();
  stop.abort();
});

const EACH = `<body class="stack"><pill-figure id="f" value="-40.5" currency="USD" unit="a month"></pill-figure><pill-chart id="c"></pill-chart><pill-tabs id="t" options="One,Two,Three" value="1"></pill-tabs><button id="b">Go</button><input id="r" type="range" min="0" max="10" value="4"><input id="i"><select id="s"><option>One</option></select><table><tr><th>Year</th></tr></table><script>document.getElementById('c').series=[{name:'Paid',values:[1,2,3]},{name:'Grown',values:[0,1,'x']}]</script></body>`;
/** Says, once it can, the colour its words had as the page began: before any message could have changed it. */
const FIRST = `<body><p>Words</p><script>var first=getComputedStyle(document.body).color;setTimeout(function(){pillCard.action({first:first,bad:__bad})},700)</script></body>`;
const LOOK = `(function(){var g=function(i,p){return getComputedStyle(document.getElementById(i))[p]};var c=document.getElementById('c');return {bad:__bad,ink:getComputedStyle(document.body).color,soft:getComputedStyle(document.querySelector('th')).color,button:g('b','backgroundColor'),radius:g('b','borderRadius'),field:g('i','backgroundColor'),select:g('s','borderRadius'),edges:[].map.call(c.querySelectorAll('.edge'),function(e){return getComputedStyle(e).stroke}),washes:[].map.call(c.querySelectorAll('.wash'),function(e){return getComputedStyle(e).fill}),lines:[].every.call(c.querySelectorAll('path'),function(e){return e.getAttribute('d').length>10&&e.getAttribute('d').indexOf('NaN')<0}),figure:document.getElementById('f').getAttribute('aria-label'),rolled:!!document.querySelector('number-flow').shadowRoot,chart:c.getAttribute('aria-label'),picked:document.querySelector('pill-tabs [aria-checked=true]').textContent,fill:document.getElementById('r').style.getPropertyValue('--f'),dir:document.documentElement.dir,alone:'alone' in document.documentElement.dataset}})()`;

test("drawn with no policy broken, and in the app's own colours, Dark and Light, whatever the machine's scheme is", { skip, timeout: 180_000 }, async () => {
  for (const [mode, machine] of [["ink", "light"], ["paper", "dark"]]) {
    await app.send("Emulation.setEmulatedMedia", { features: [{ name: "prefers-color-scheme", value: machine }] });
    const got = await asked(80, EACH, LOOK, mode);
    assert.deepEqual(got.bad, [], `${mode}: no violation and nothing thrown`);
    const want = await app.run(`(() => { const e = document.createElement('i'); document.querySelector('.iac-card.v2').append(e); const of = (c) => { e.style.color = c; return getComputedStyle(e).color; }; const out = { ink: of('var(--u-text)'), soft: of('var(--u-text-2)'), button: of('var(--u-control)'), blue: of('var(--c2-blue)'), teal: of('var(--c2-teal)'), wash: ['blue', 'teal'].map((h) => of('color-mix(in srgb, var(--c2-' + h + ') calc(var(--c2-wash) * 100%), var(--u-panel))')) }; e.remove(); return out; })()`);
    assert.deepEqual([got.ink, got.soft, got.button, got.field], [want.ink, want.soft, want.button, want.button], `${mode}: the app's tones`);
    // The tallest is drawn first: the second series stands on the first.
    assert.deepEqual(got.edges, [want.teal, want.blue], `${mode}: the data's hues`);
    assert.deepEqual(got.washes, [...want.wash].reverse(), `${mode}: and what is under each line`);
    assert.deepEqual([got.radius, got.select], ["999px", "999px"]);
    assert.deepEqual([got.figure, got.rolled, got.chart, got.picked, got.fill, got.lines], ["\u2212$40.50 a month", true, "Paid 3, Grown 0", "Two", "0.4", true]);
    assert.deepEqual([got.dir, got.alone], ["", false]);
  }
  await app.send("Emulation.setEmulatedMedia", { features: [] });
});

test("a card out of view is drawn first in the theme there is as it is scrolled to; one already drawn is not loaded anew", { skip, timeout: 180_000 }, async () => {
  await show([]);
  const made = (n) => ({ card: view(n, "interactive_html", null, `Lazy ${n}`), content: { kind: "interactive_html", title: `Lazy ${n}`, caption: "", subcaption: "", summary: "", page: withKit(FIRST, EAR), kit: 1 } });
  const [far, near] = [made(88), made(89)];
  const at = Date.now();
  const said = (c, i) => ({ message_id: `c${i}`, side: "in", text: "", at: at - (100 - i) * 60_000, card: { id: c.card.id, title: c.card.title, view: c.card } });
  const words = Array.from({ length: 40 }, (_, i) => ({ message_id: `w${i}`, side: "in", text: Array(8).fill(`Line ${i}`).join("\n\n"), at: at - (90 - i) * 60_000 }));
  await app.run(`__pill.inApp.cards(${J({ cards: [far, near], features: V2 })})`);
  await app.run(`__pill.inApp.standIn(${J({ feed: { rev: 10, thread: "thr_stand_in", typing: false, reactions: {}, messages: [said(far, 0), ...words, said(near, 99)] } })})`);
  await app.run(`__pill.go(${J({ project: null, screen: { kind: "in-app" } })})`);
  await app.until(`!!${FRAME(88)} && !!${FRAME(89)}`, 20_000);
  await app.run(`${FRAME(89)}.scrollIntoView({ block: 'end' }); true`);
  const actions = async (n) => (await app.run(`__pill.inApp.cardActions()`)).filter((a) => a.card === id(n)).map((a) => a.payload);
  const until = async (n) => {
    for (let i = 0; i < 80; i++) {
      const got = await actions(n);
      if (got.length) return got;
      await wait(250);
    }
    throw new Error(`card ${n} said nothing`);
  };
  const ink = (mode) => app.run(`(() => { const e = document.createElement('i'); document.querySelector('.iac-card.v2').append(e); e.style.color = 'var(--u-text)'; const c = getComputedStyle(e).color; e.remove(); return [c, document.documentElement.dataset.mode === ${J(mode)}]; })()`);
  const [dark, isDark] = await ink("ink");
  assert.ok(isDark);
  assert.deepEqual(await until(89), [{ first: dark, bad: [] }], "the one in view is drawn in Dark");
  assert.deepEqual(await actions(88), [], "the other is far enough away not to have loaded");
  await app.run(`(localStorage.setItem('pill.theme', 'light'), dispatchEvent(new StorageEvent('storage', { key: 'pill.theme', newValue: 'light', storageArea: localStorage })), true)`);
  await app.until(`document.documentElement.dataset.mode === 'paper'`);
  await wait(500);
  const [light, isLight] = await ink("paper");
  assert.ok(isLight && light !== dark, `${light}, ${dark}`);
  assert.deepEqual(await actions(88), [], "still not loaded as the theme changes");
  await app.run(`${FRAME(88)}.scrollIntoView({ block: 'center' }); true`);
  assert.deepEqual(await until(88), [{ first: light, bad: [] }], "its first words are in Light");
  assert.equal((await actions(89)).length, 1, "the one in view kept its page");
});

test("as tall as its page, to 560px; past that there is Expand, which shows the rest", { skip, timeout: 180_000 }, async () => {
  await show(kitCards(EAR));
  await app.run(`${FRAME(73)}.scrollIntoView({ block: 'center' }); true`);
  await app.until(`${FRAME(73)}.closest('.iac-frame').getBoundingClientRect().height > 559`, 20_000);
  await app.run(`${FRAME(72)}.scrollIntoView({ block: 'center' }); true`);
  await app.until(`${FRAME(72)}.closest('.iac-frame').getBoundingClientRect().height > 321`, 20_000);
  const [tip, plan, loan] = [await box(71), await box(72), await box(73)];
  assert.ok(tip.h > 120 && tip.h < 320 && !tip.more, `a short one is short: ${J(tip)}`);
  assert.ok(plan.h > 320 && plan.h < 560 && !plan.more, `one that was cut at 320 is whole: ${J(plan)}`);
  assert.deepEqual([loan.h, loan.more], [560, true], J(loan));
  assert.deepEqual([tip.name, plan.name, loan.name], [null, null, null], "left to right, a frame is told nothing");
  await app.run(`(${FRAME(73)}.closest('.iac-frame').querySelector('.iac-frame-more').click(), true)`);
  await app.until(`(document.querySelector('.iac-card-sheet .iac-frame')?.getBoundingClientRect().height ?? 0) > 600`, 20_000);
});

test("its controls work by hand and by the keyboard, and show the keyboard's place with no ring", { skip, timeout: 120_000 }, async () => {
  // Changed by the page itself: nothing is said of it, nothing thrown, and a chart is drawn over, never beside itself.
  const OWN = `(function(){var t=document.getElementById('t'),f=document.getElementById('f'),c=document.getElementById('c'),said=0;t.addEventListener('change',function(){said++});t.value=9;f.value=5;f.setAttribute('currency','AED');c.series=[{name:'Two',values:[5]}];c.series=null;c.series=[{name:'A',values:[1,2]}];t.remove();document.body.append(t);return {bad:__bad,said:said,at:t.value,tabs:t.querySelectorAll('button').length,charts:c.querySelectorAll('svg').length}})()`;
  assert.deepEqual(await asked(81, EACH, OWN, "ink"), { bad: [], said: 0, at: 2, tabs: 3, charts: 1 });

  // By a real mouse and real keys: each change says where the keyboard is and what is drawn round it.
  const HEAR = `<body style="padding:0"><pill-tabs id="t" options="One,Two,Three" value="1"></pill-tabs><script>document.getElementById('t').addEventListener('change',function(){var e=document.activeElement,s=getComputedStyle(e);pillCard.action({at:this.value,on:e.textContent,ring:s.outlineStyle,seen:e.matches(':focus-visible'),bad:__bad})})</script></body>`;
  await asked(83, HEAR, "{ready:1}");
  const said = async (n) => {
    for (let i = 0; i < 40; i++) {
      const all = (await app.run(`__pill.inApp.cardActions()`)).filter((a) => a.card === id(83)).map((a) => a.payload);
      if (all.length > n) return all[n];
      await wait(100);
    }
    throw new Error(`no change ${n} was said`);
  };
  const r = await app.run(`(() => { const b = ${FRAME(83)}.getBoundingClientRect(); return { x: b.x + b.width / 6, y: b.y + 17 }; })()`);
  for (const type of ["mousePressed", "mouseReleased"]) await app.send("Input.dispatchMouseEvent", { type, ...r, button: "left", clickCount: 1 });
  assert.deepEqual(await said(1), { at: 0, on: "One", ring: "none", seen: false, bad: [] });
  for (const [k, code, want] of [["ArrowRight", 39, [1, "Two"]], ["ArrowLeft", 37, [0, "One"]], ["ArrowLeft", 37, [2, "Three"]]]) {
    const n = (await app.run(`__pill.inApp.cardActions()`)).filter((a) => a.card === id(83)).length;
    for (const type of ["rawKeyDown", "keyUp"]) await app.send("Input.dispatchKeyEvent", { type, key: k, code: k, windowsVirtualKeyCode: code });
    const got = await said(n);
    assert.deepEqual([got.at, got.ring, got.bad], [want[0], "none", []], k);
  }
});

test("the app's typeface is in its frame, its policy still first and unbroken; its Expand is a finger's size and the card's tone", { skip, timeout: 120_000 }, async () => {
  const FACE = `(function(){return {bad:__bad,faces:[].map.call(Array.from(document.fonts),function(f){return f.family.replace(/"/g,'')+' '+f.status}),first:document.head.firstElementChild.httpEquiv,next:[1,2].map(function(i){return document.head.children[i].textContent.slice(0,10)}),wide:(function(){var c=document.createElement('canvas').getContext('2d');c.font='600 40px "Instrument Sans", monospace';var a=c.measureText('Savings').width;c.font='600 40px monospace';return a!==c.measureText('Savings').width})()}})()`;
  // After the policy: what holds the page to its frame's one scheme (`chat/frameScheme.ts`), then the typeface.
  assert.deepEqual(await asked(85, EACH, FACE, "paper"), { bad: [], faces: ["Instrument Sans loaded"], first: "Content-Security-Policy", next: ["(function(", "@font-face"], wide: true });
  await put(kitCards(EAR));
  await app.run(`${FRAME(73)}.scrollIntoView({ block: 'center' }); true`);
  await app.until(`!!${FRAME(73)}.closest('.iac-frame').querySelector('.iac-frame-more')`, 20_000);
  const more = await app.run(`(() => { const b = ${FRAME(73)}.closest('.iac-frame').querySelector('.iac-frame-more'), e = document.createElement('i'); b.append(e); e.style.cssText = 'background:var(--u-control);color:var(--u-text)'; const [m, w] = [getComputedStyle(b), getComputedStyle(e)]; const out = [m.backgroundColor === w.backgroundColor, m.color === w.color, getComputedStyle(${FRAME(73)}).maskImage.includes('gradient')]; e.remove(); return out; })()`);
  assert.deepEqual(more, [true, true, true]);
});

test("said wrong, or changed under a hand, its parts still draw what is true", { skip, timeout: 120_000 }, async () => {
  const OWN = `(function(){var c=document.getElementById('c'),t=document.getElementById('t'),f=document.getElementById('f'),n=0,row=function(){return [].map.call(c.querySelectorAll('.ends > span'),function(e){return e.textContent}).join('|')},r=c.getBoundingClientRect(),at=function(x){c.dispatchEvent(new PointerEvent('pointerdown',{clientX:r.left+r.width*x,bubbles:true}))};
c.labels=['a','b','c'];at(1);var last=row();c.series=[{name:'One',values:[4,-7]}];var shorter=row();c.series=[1,2,3,4].map(function(v){return {name:'s'+v,values:[v,v*2]}});var many=row();c.series=[];var none=c.hasAttribute('data-on');c.setAttribute('height','-50');c.series=[{name:'One',values:[1,2]}];
t.addEventListener('change',function(){n++});t.setAttribute('value','2');var set=[t.value,t.querySelector('[aria-checked=true]').textContent,t.style.getPropertyValue('--i'),n];
f.removeAttribute('unit');f.setAttribute('currency','toString');f.setAttribute('value','10');
return {bad:__bad,last:last,shorter:shorter,many:many,none:none,tall:c.querySelector('svg').style.height,set:set}})()`;
  assert.deepEqual(await asked(86, EACH, OWN, "ink"), { bad: [], last: "c|30", shorter: "b|\u22127", many: "b|20", none: false, tall: "140px", set: [2, "Three", "2", 0] });
  const SIGN = `(function(){var f=document.getElementById('g');return {said:f.getAttribute('aria-label'),code:f.firstElementChild.textContent}})()`;
  assert.deepEqual(await asked(87, `<body><pill-figure id="g" value="10" currency="toString"></pill-figure></body>`, SIGN), { said: "toString 10", code: "toString" });
});

test("in an app that reads right to left the page does too, and its plot and figures still run to the right", { skip, timeout: 120_000 }, async () => {
  await show([]);
  await app.run(`(document.documentElement.dir = 'rtl', true)`);
  const SIDES = `(function(){var x=function(e){var r=e.getBoundingClientRect();return (r.left+r.right)/2},t=document.querySelectorAll('pill-tabs button'),th=document.querySelector('.thumb');return {bad:__bad,dir:getComputedStyle(document.documentElement).direction,said:document.documentElement.dir,turned:x(t[0])>x(t[2]),on:Math.abs(x(th)-x(t[1]))<2,chart:getComputedStyle(document.getElementById('c')).direction,figure:getComputedStyle(document.getElementById('f')).direction,past:document.documentElement.scrollWidth>innerWidth}})()`;
  const got = await asked(82, EACH, SIDES);
  assert.deepEqual(got, { bad: [], dir: "rtl", said: "", turned: true, on: true, chart: "ltr", figure: "ltr", past: false });
  assert.equal((await box(82)).name, "pill-kit-rtl");
  // A page that says which way it reads is believed.
  const LTR = `(function(){var t=document.querySelectorAll('pill-tabs button');return {bad:__bad,dir:getComputedStyle(document.documentElement).direction,on:t[0].getBoundingClientRect().left<t[2].getBoundingClientRect().left,to:getComputedStyle(document.documentElement).getPropertyValue('--to').trim()}})()`;
  assert.deepEqual(await asked(84, `<!doctype html><html dir="ltr">${EACH}</html>`, LTR), { bad: [], dir: "ltr", on: true, to: "right" });
});
