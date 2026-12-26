// The selection menu's close once a term is added: it goes 1.2s after
// "Added to vocabulary" though the page reads the same selection again
// meanwhile (`selectionchange` fires for many reasons), and never closes a
// selection made since, nor one on the next screen once its own is gone. Add
// sends a term once however often it is pressed. The vocabulary's answer is
// held by the test, so when the 1.2s starts is the test's to say.

import { test } from "node:test";
import assert from "node:assert/strict";
import { load } from "./ts.mjs";
import { openApp } from "./browser.mjs";
import { CHAT, bring, calm, finger, nativeApp, openChat, openTall, openThread, pick, reopen, seedChat, selectWord, work, WORK } from "./selection-menu-lib.mjs";

const { samePick } = await load("thread/samePick");
const { docked, dockedInAsk } = await load("thread/placed");
const { createNativeSelection, LET_GO_MS } = await load("thread/nativeSelectionMenu", { "../platform": "const getPlatform = () => ({});", "../shell/viewport": "const activeField = () => null;" });

test("the same selection read twice is the same pick; another, or none, is not", () => {
  const a = {}, b = {};
  const span = (over = {}) => ({ text: "gateway", from: a, fromAt: 10, to: a, toAt: 17, ...over });
  assert.ok(samePick(span(), span()), "a fresh read of the same selection");
  assert.ok(samePick(null, null) && samePick(undefined, null));
  assert.ok(!samePick(span(), null) && !samePick(null, span()));
  assert.ok(!samePick(span(), span({ text: "gatewa" })), "other words");
  assert.ok(!samePick(span(), span({ from: b })), "the same words starting in another node");
  assert.ok(!samePick(span(), span({ fromAt: 40, toAt: 47 })), "the same words further on");
  assert.ok(!samePick(span(), span({ to: b })) && !samePick(span(), span({ toAt: 18 })), "ending elsewhere");
});

const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const btn = (scope, text) => `[...${scope}.querySelectorAll('button')].find((b) => b.textContent.trim() === ${JSON.stringify(text)})`;
const menu = `document.querySelector('.slm')`;
const status = `(document.querySelector('.slm [role=status]')?.textContent ?? '')`;
/** Selects the first `text` in the agent's paragraphs of the thread. */
const select = (text) => `(() => {
  for (const p of document.querySelectorAll('.msgs .ag p')) {
    const walk = document.createTreeWalker(p, NodeFilter.SHOW_TEXT);
    for (let n; (n = walk.nextNode()); ) {
      const at = n.textContent.indexOf(${JSON.stringify(text)});
      if (at < 0) continue;
      const r = document.createRange();
      r.setStart(n, at);
      r.setEnd(n, at + ${text.length});
      const s = getSelection();
      s.removeAllRanges();
      s.addRange(r);
      return true;
    }
  }
  return false;
})()`;
/** `dictation.vocab_add` held until `window.__answer()`; every other command as it was. */
const HOLD = `(() => {
  const p = __pill.the();
  if (p.__held) return true;
  const send = p.send.bind(p);
  p.__held = true;
  window.__adds = [];
  p.send = (n, a, x) => {
    if (n !== 'dictation.vocab_add') return send(n, a, x);
    window.__adds.push(a.term);
    return { answer: new Promise((r) => (window.__answer = () => ((window.__answeredAt = performance.now()), r({ ok: true, output: { kind: 'added' } })))) };
  };
  return true;
})()`;

test("an added term's menu goes by itself, whatever reads the selection meanwhile, and leaves a new one", async (t) => {
  const app = await openApp({ width: 1440, height: 900, threads: 1, signal: t.signal });
  try {
    const project = app.world.projects[0];
    const thread = app.world.threads[0];
    await app.run(`__pill.go({ project: ${JSON.stringify(project)}, screen: { kind: "thread", id: ${JSON.stringify(thread)} } })`);
    // The seeded reply streams in: wait for its last words, so nothing redraws under a selection.
    const told = `[...document.querySelectorAll('.msgs .ag p')].some((p) => p.textContent.includes('once its gateway restarts'))`;
    await app.until(told, 30_000);
    await app.run(HOLD);
    const words = await app.run(`[...new Set([...document.querySelectorAll('.msgs .ag p')].flatMap((p) => p.textContent.match(/[A-Za-z]{6,}/g) ?? []))]`);
    assert.ok(words.length >= 5, `five words to select: ${words}`);
    const [first, second, third, fourth, fifth] = words;

    /** Selects `word`, adds it, answers: "Added to vocabulary" shown, the 1.2s started. */
    const added = async (word) => {
      assert.ok(await app.run(select(word)), word);
      await app.until(`!!document.querySelector('.slm .slb') && !!${btn(menu, "Add to vocabulary")}`, 5_000).catch(async (e) => {
        throw new Error(`${e.message}; selected "${await app.run(`getSelection().toString()`)}", menu: ${await app.run(`document.querySelector('.slm')?.outerHTML ?? 'none'`)}`);
      });
      await app.run(`${btn(menu, "Add to vocabulary")}.click()`);
      await app.until(`window.__adds.at(-1) === ${JSON.stringify(word)}`, 5_000);
      await app.run(`window.__answer()`);
      await app.until(`${status} === 'Added to vocabulary'`, 5_000);
    };
    const gone = async (what) => {
      await app.until(`!${menu}`, 2_500).catch(() => {});
      assert.ok(!(await app.run(`!!${menu}`)), `${what}: the menu still open, saying "${await app.run(status)}"`);
    };

    /** Waits in the page until `ms` after the last answer. */
    const atMs = (ms) => `await new Promise((r) => setTimeout(r, Math.max(0, ${ms} - (performance.now() - window.__answeredAt))))`;
    const escape = async () => {
      await app.run(`document.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true }))`);
      await app.until(`!${menu}`, 5_000);
    };

    // The same selection read again inside the 1.2s (selectionchange, and the
    // same range set again): still the pick that was added, so the menu goes.
    // All in the page, timed from the answer: both reads (120ms after each) land well inside the 1.2s.
    await added(first);
    const reread = await app.run(`(async () => {
      document.dispatchEvent(new Event('selectionchange'));
      ${atMs(400)};
      const again = ${select(first)};
      const late = performance.now() - window.__answeredAt;
      ${atMs(700)};
      return { again, late, kept: !${menu} || ${status} === 'Added to vocabulary' };
    })()`);
    assert.ok(reread.again);
    // Read 120ms after it is set again: before the 1.2s, with room to spare.
    assert.ok(reread.late < 1_000, `the page was too slow to set the selection again inside the 1.2s: ${Math.round(reread.late)}ms`);
    await gone("re-read during the 1.2s");
    assert.ok(reread.kept, "a re-read of the same selection keeps what was said");
    assert.equal(await app.run(`getSelection().toString()`), "", "the added selection goes with the menu");

    // Another selection inside the 1.2s: its menu stays, past the old timer.
    await added(second);
    assert.ok(await app.run(select(third)));
    await app.until(`!!${menu} && ${status} === ''`, 5_000);
    await sleep(1_600);
    assert.ok(await app.run(`!!${menu}`), "the old timer closed the new selection's menu");
    assert.equal(await app.run(`getSelection().toString()`), third, "the old timer cleared the new selection");
    await escape();

    // Another selection while the answer is on its way: not labelled with it, and not closed.
    assert.ok(await app.run(select(fourth)));
    await app.until(`!!${btn(menu, "Add to vocabulary")}`, 5_000);
    await app.run(`${btn(menu, "Add to vocabulary")}.click()`);
    await app.until(`window.__adds.at(-1) === ${JSON.stringify(fourth)}`, 5_000);
    assert.ok(await app.run(select(fifth)));
    await sleep(400);
    await app.run(`window.__answer()`);
    await sleep(1_600);
    assert.ok(await app.run(`!!${menu}`), "an earlier answer closed the new selection's menu");
    assert.equal(await app.run(status), "", "an earlier answer labelled the new selection");
    assert.equal(await app.run(`getSelection().toString()`), fifth);
    await escape();

    // Let go and picked again inside the 1.2s: a new pick, though the same words and place, so it stays.
    await added(first);
    await app.run(`getSelection().removeAllRanges(), true`);
    await app.until(`!${menu}`, 2_000);
    assert.ok(await app.run(select(first)));
    await app.until(`!!${menu} && ${status} === ''`, 5_000);
    await sleep(1_600);
    assert.ok(await app.run(`!!${menu}`), "the old timer closed a selection made again");
    await escape();

    // Two quick presses of Add: one term sent, the menu goes once it is added.
    assert.ok(await app.run(select(second)));
    await app.until(`!!${btn(menu, "Add to vocabulary")}`, 5_000);
    const sent = await app.run(`window.__adds.length`);
    await app.run(`(() => { const b = ${btn(menu, "Add to vocabulary")}; b.click(); b.click(); return true; })()`);
    await sleep(300);
    assert.equal(await app.run(`window.__adds.length`), sent + 1, "a second press while the first is on its way sent the term again");
    await app.run(`window.__answer()`);
    await app.until(`${status} === 'Added to vocabulary'`, 5_000);
    await gone("added after two presses");

    // The menu gone with its thread while the answer is on its way: the answer touches nothing on the next screen.
    // Kept off twice over: the unmount moves the menu's turn, and its timer reads the live selection first.
    assert.ok(await app.run(select(fifth)));
    await app.until(`!!${btn(menu, "Add to vocabulary")}`, 5_000);
    await app.run(`${btn(menu, "Add to vocabulary")}.click()`);
    await app.until(`window.__adds.at(-1) === ${JSON.stringify(fifth)}`, 5_000);
    const other = app.world.threads.find((t) => t !== thread);
    assert.ok(other, "another thread to open");
    await app.run(`document.querySelector('.msgs').dataset.old = '1'`);
    await app.run(`__pill.go({ project: ${JSON.stringify(project)}, screen: { kind: "thread", id: ${JSON.stringify(other)} } })`);
    await app.until(`!document.querySelector('.msgs[data-old]')`, 10_000);
    await app.run(`__pill.go({ project: ${JSON.stringify(project)}, screen: { kind: "thread", id: ${JSON.stringify(thread)} } })`);
    await app.until(`!document.querySelector('.msgs[data-old]') && ${told}`, 30_000);
    await app.run(`window.__answer()`);
    assert.ok(await app.run(select(fifth)));
    await app.until(`!!${menu} && ${status} === ''`, 5_000);
    await sleep(1_600);
    assert.equal(await app.run(`getSelection().toString()`), fifth, "an answer for the menu gone cleared the selection on the next screen");
    assert.ok(await app.run(`!!${menu}`), "an answer for the menu gone closed the next screen's menu");
    assert.equal(await app.run(status), "", "an answer for the menu gone labelled the next screen's selection");
    await escape();

    // A new selection in the 1.2s's last moment, before the page has read it: kept, its menu with it.
    await added(third);
    const lastMoment = await app.run(`(async () => {
      ${atMs(1_140)};
      const late = performance.now() - window.__answeredAt;
      return { late, picked: ${select(fourth)} };
    })()`);
    assert.ok(lastMoment.picked);
    assert.ok(lastMoment.late < 1_190, `the page was too slow to select inside the 1.2s: ${Math.round(lastMoment.late)}ms`);
    await sleep(1_000);
    assert.equal(await app.run(`getSelection().toString()`), fourth, "the timer cleared a selection made just before it");
    await app.until(`!!${menu} && ${status} === ''`, 5_000);
  } finally {
    await app.close();
  }
});

// ------------------------------------------------------------------ the system's edit menu (nativeSelectionMenu.ts)

/** Elements enough for the registry: each holds those inside it. */
const el = (name, inside = []) => ({ name, nodeType: 1, isContentEditable: false, contains(x) { return x === this || inside.some((i) => i.contains(x)); } });
/** A page with one selection, an app that takes `setActions` (`supported` its answer), and a clock. */
function stage({ supported = true } = {}) {
  const on = new Map();
  const it = { told: [], said: [], now: 0, sel: null, field: null, press: null, resume: null, frame: null };
  const page = {
    addEventListener: (e, fn) => on.set(e, fn),
    removeEventListener: (e, fn) => on.get(e) === fn && on.delete(e),
    getSelection: () => (it.sel ? { isCollapsed: false, rangeCount: 1, toString: () => it.sel.text, getRangeAt: () => ({ commonAncestorContainer: it.sel.at, startContainer: it.sel.ends[0], endContainer: it.sel.ends[1], intersectsNode: (n) => it.sel.at.contains(n), cloneRange: () => ({ of: it.sel.text }) }) } : null),
  };
  const menu = { setActions: async (a) => (it.told.push(a), supported), onAction: (fn) => ((it.press = fn), () => (it.press = null)) };
  it.registry = createNativeSelection({ page, menu, onResume: (fn) => ((it.resume = fn), () => (it.resume = null)), onFrame: (fn) => ((it.frame = fn), () => (it.frame = null)), field: () => it.field, now: () => it.now, said: (v) => it.said.push(v) });
  it.fire = (e) => on.get(e)?.();
  it.select = (at, text = "gateway", ends = [at, at]) => ((it.sel = at && { at, text, ends }), it.fire("selectionchange"));
  it.listening = () => on.size;
  it.owner = (root, offers = { cite: true, vocab: true }) => {
    const o = { acts: [], within: () => root, offers: () => offers, act: (action, held) => o.acts.push([action, held.text]) };
    o.leave = it.registry.join(o);
    return o;
  };
  return it;
}
const NONE = { cite: false, vocab: false };
const BOTH = { cite: true, vocab: true };

test("the app is told on the selection's own event, once for the same answer, and asked before the first", async () => {
  const s = stage();
  const word = el("word");
  const thread = el("thread", [word]);
  s.owner(thread);
  assert.deepEqual(s.told, [NONE], "asked at once: whether it can is known before any words are selected");
  await null;
  assert.deepEqual(s.said, [true]);
  s.select(word);
  assert.deepEqual(s.told, [NONE, BOTH], "no wait");
  s.select(word, "gateways");
  s.select(word, "gateway");
  assert.equal(s.told.length, 2, "the same answer is not sent again as the handles move");
  s.select(null);
  assert.deepEqual(s.told.at(-1), NONE);
});

test("words in a field, or outside every menu's place, are offered nothing", () => {
  const s = stage();
  const field = el("field");
  const word = el("word");
  const line = el("line", [field]);
  s.owner(el("thread", [word, line]));
  s.select(word);
  assert.deepEqual(s.told.at(-1), BOTH);
  s.field = field;
  s.fire("focusin");
  assert.deepEqual(s.told.at(-1), NONE, "gone the moment a field takes the focus");
  s.select(line);
  assert.deepEqual(s.told.at(-1), NONE, "a field's own words are told as a range at the field");
  s.select(word);
  assert.deepEqual(s.told.at(-1), BOTH, "words elsewhere, a field still focused");
  const editor = { ...el("editor"), isContentEditable: true };
  s.owner(editor);
  s.select(editor);
  assert.deepEqual(s.told.at(-1), NONE);
  s.select(el("sidebar"));
  assert.deepEqual(s.told.at(-1), NONE);
});

test("words in a part whose selections are its own (a pinned file in an ask) are offered nothing, from either end", () => {
  const s = stage();
  const inPin = { ...el("pinned"), closest: (part) => (part === ".akp-file" ? {} : null) };
  const word = { ...el("word"), closest: () => null };
  const o = s.owner(el("ask", [word, inPin]));
  o.except = () => ".akp-file";
  s.select(word);
  assert.deepEqual(s.told.at(-1), BOTH);
  for (const [from, to] of [[inPin, inPin], [word, inPin], [inPin, word]]) {
    s.select(word);
    s.select(word, "gateway", [from, to]);
    assert.deepEqual(s.told.at(-1), NONE);
    s.now += LET_GO_MS + 1;
    s.press("cite");
  }
  assert.deepEqual(o.acts, []);
});

test("of several menus the one the words are in owns the system's, and alone hears it", () => {
  const s = stage();
  const [a, b, inner] = [el("a"), el("b"), el("inner")];
  const ask = el("ask", [inner]);
  const left = s.owner(el("left", [a, ask]));
  const right = s.owner(el("right", [b]), { cite: false, vocab: true });
  const nested = s.owner(ask, { cite: true, vocab: false });
  s.select(a);
  assert.deepEqual(s.told.at(-1), BOTH, "the others never clear it");
  s.press("cite");
  s.select(b, "relay");
  assert.deepEqual(s.told.at(-1), { cite: false, vocab: true });
  s.press("cite");
  s.press("vocab");
  s.select(inner, "why");
  s.press("cite");
  assert.deepEqual([left.acts, right.acts, nested.acts], [[["cite", "gateway"]], [["vocab", "relay"]], [["cite", "why"]]], "and what it does not offer is not done");
  right.leave();
  assert.deepEqual(s.told.at(-1), { cite: true, vocab: false }, "one that goes without the words takes nothing");
  nested.leave();
  assert.deepEqual(s.told.at(-1), BOTH, "the words are the thread's now");
  left.leave();
  assert.deepEqual(s.told.at(-1), NONE, "the owner gone, so are its actions");
  assert.equal(s.listening(), 0);
  assert.equal(s.press, null);
});

test("words let go as the menu closes are still the ones acted on, for a moment", () => {
  const s = stage();
  const word = el("word");
  const o = s.owner(el("thread", [word]));
  s.select(word);
  s.select(null);
  s.now = LET_GO_MS - 1;
  s.press("cite");
  assert.deepEqual(o.acts, [["cite", "gateway"]]);
  s.press("cite");
  assert.equal(o.acts.length, 1, "once");
  s.select(word);
  s.select(null);
  s.now += LET_GO_MS + 1;
  s.press("cite");
  assert.equal(o.acts.length, 1, "not later");
});

test("an embedded view taking the focus takes the offer with it, until the page has the focus again or words on it are selected", () => {
  const s = stage();
  const word = el("word");
  const o = s.owner(el("thread", [word]));
  s.select(word);
  s.frame(true);
  assert.deepEqual(s.told.at(-1), NONE, "the words are still selected, but not what the person selects now");
  s.press("cite");
  assert.deepEqual(o.acts, [], "nor in the moment a menu closing would have");
  s.resume();
  s.owner(el("sheet"));
  assert.deepEqual(s.told.at(-1), NONE, "nor told again as the app comes back, or another menu does");
  s.select(word, "relay");
  assert.deepEqual(s.told.at(-1), BOTH);
  s.press("cite");
  assert.deepEqual(o.acts, [["cite", "relay"]]);
  // Back from the view with the same words still selected: no selectionchange says so.
  s.frame(true);
  assert.deepEqual(s.told.at(-1), NONE);
  s.frame(false);
  assert.deepEqual(s.told.at(-1), BOTH, "offered again");
  s.press("cite");
  assert.equal(o.acts.length, 2);
  const n = s.told.length;
  s.frame(false);
  assert.equal(s.told.length, n, "a focus after no view is nothing to say");
  o.leave();
});

test("back in front, the app is told again; an app that refuses is not taken to have the items", async () => {
  const s = stage();
  const word = el("word");
  s.owner(el("thread", [word]));
  s.select(word);
  const n = s.told.length;
  s.resume();
  assert.deepEqual(s.told.slice(n), [BOTH], "it forgot them as it left");
  const old = stage({ supported: false });
  old.owner(el("thread"));
  await null;
  assert.deepEqual(old.said, [false]);
});

test("the dock stands on the middle of the row at the pane's foot, or at the screen's foot with none", () => {
  const pane = { left: 0, right: 390 };
  assert.deepEqual(docked(pane, { top: 760, height: 44 }), { mid: 195, top: 760 });
  assert.deepEqual(docked(pane, { top: 760, height: 60 }), { mid: 195, top: 768 }, "a taller row");
  assert.deepEqual(docked(pane), { mid: 195, top: null });
  assert.equal(docked(pane, { top: 0, height: 0 }).top, null, "a row that is not drawn is none");
  assert.equal(docked({ left: 300, right: 834 }).mid, 567, "the pane's middle, beside a sidebar");
});

test("in an ask the dock takes the place of the bar's last row wherever that is in sight, and is never over the words or a bar being dictated into", () => {
  const pane = { top: 60, bottom: 844 };
  const words = (top) => ({ top, bottom: top + 20 });
  /** A bar 114px tall, a field over its buttons: 10px, 44, 10, 44, 6. */
  const bar = (top, live = false) => ({ top, bottom: top + 114, row: { top: top + 64, bottom: top + 108 }, live });
  assert.deepEqual(dockedInAsk(pane, words(300), bar(730)), { top: 794, over: "row" }, "a tablet's, docked: on its buttons");
  assert.deepEqual(dockedInAsk(pane, words(300), bar(500)), { top: 564, over: "row" }, "a phone's or a secret's, up the page: there");
  assert.deepEqual(dockedInAsk(pane, words(300), { ...bar(730), row: { top: 790, bottom: 850 } }), { top: null, over: "bar" }, "its row cut by the pane's foot");
  assert.deepEqual(dockedInAsk(pane, words(300), { ...bar(730), row: null }), { top: null, over: "bar" }, "a bar with no row");
  assert.deepEqual(dockedInAsk(pane, words(300), bar(790)), { top: null, over: "bar" }, "only part up: at the foot, over it");
  assert.deepEqual(dockedInAsk(pane, words(300), bar(1400)), { top: null, over: null }, "out of sight: at the foot, nothing to hide");
  assert.deepEqual(dockedInAsk(pane, words(760), bar(790)), { top: 72, over: null }, "the words at that foot: at the head, so nothing of it is hidden");
  assert.deepEqual(dockedInAsk(pane, words(300), bar(730, true)), { top: 72, over: null }, "dictated into: at the head, the bar left alone");
  assert.deepEqual(dockedInAsk(pane, words(80), bar(730, true)), { top: 678, over: null }, "the words up there: right over the bar");
  assert.deepEqual(dockedInAsk(pane, words(300), bar(1400, true)), { top: null, over: null }, "dictated into out of sight: the foot is free");
  assert.deepEqual(dockedInAsk(pane, words(300)), { top: null, over: null }, "no bar: at the foot");
  assert.deepEqual(dockedInAsk(pane, words(790)), { top: 72, over: null }, "no bar, the words at the foot: at the head");
  assert.deepEqual(dockedInAsk(pane, words(-400)), { top: null, over: null }, "the words scrolled out of sight");
  assert.deepEqual(dockedInAsk(pane, { top: 70, bottom: 840 }), { top: null, over: null }, "words the pane's whole height");
  // At the head, in the title's place while all of it is in the pane.
  const title = (top, tall = 26) => ({ top, bottom: top + tall });
  assert.deepEqual(dockedInAsk(pane, words(790), null, title(120)), { top: 111, over: "title" }, "on the title's middle");
  assert.deepEqual(dockedInAsk(pane, words(790), null, title(120, 104)), { top: 120, over: "title" }, "one read in full: on its first line");
  assert.deepEqual(dockedInAsk(pane, words(790), null, title(40)), { top: 72, over: null }, "scrolled partly away: at the pane's head");
  assert.deepEqual(dockedInAsk(pane, words(300), null, title(120)), { top: null, over: null }, "at the foot: the title stays");
  assert.deepEqual(dockedInAsk(pane, words(300), bar(730, true), title(120)), { top: 111, over: "title" }, "dictated into");
  assert.deepEqual(dockedInAsk(pane, words(155), bar(730, true), title(120)), { top: 678, over: null }, "the words within a handle's reach of the title: right over the bar");
  assert.deepEqual(dockedInAsk(pane, words(158), bar(730, true), title(120)), { top: 111, over: "title" }, "clear of it");
});

const clear = (m) => m.words.b <= m.box.t || m.words.t >= m.box.b;
/** What holds for a docked toolbar anywhere: one capsule of the floating tone, in the foot row's place, centred, and clear of the words and of Jump to latest. */
const holds = (m, say) => {
  assert.ok(m.cls.split(" ").includes("slm-dock") && m.dock === "", `docked, and told: ${say}`);
  assert.ok(clear(m), `clear of the words: ${say}`);
  assert.ok(m.box.t >= m.pane.b, `off the pane, over none of its words: ${say}`);
  assert.ok(m.box.l >= m.card.l && m.box.r <= m.card.r && m.box.b <= m.card.b, `inside the composer or the chat's foot: ${say}`);
  assert.ok(Math.abs((m.box.l + m.box.r) / 2 - (m.pane.l + m.pane.r) / 2) <= 1, `centred on the pane: ${say}`);
  assert.ok(Math.abs((m.box.t + m.box.b) / 2 - (m.row.box.t + m.row.box.b) / 2) <= 1 && !m.row.seen, `in the row's place, the row hidden: ${say}`);
  assert.ok(m.buttons.length && m.buttons.every((b) => b.h >= 44 && b.radius >= 18) && m.radius >= 18 && m.box.b - m.box.t === 44, `pills a finger can press: ${say}`);
  assert.deepEqual([m.tone, m.bare, m.shadow, m.border, m.edge, m.clip], [m.float, true, "none", "4px", "rgba(0, 0, 0, 0)", "padding-box"], `one capsule, drawn 36px, its buttons bare: ${say}`);
  if (m.jump) assert.ok(m.jump.b <= m.box.t || m.jump.l >= m.box.r, `clear of Jump to latest: ${say}`);
};

test("under a finger the toolbar docks clear of the words in a browser and an older app, and is the system's in the app", { timeout: 300_000 }, async (t) => {
  const app = await openApp({ width: 390, height: 844, threads: 1, signal: t.signal });
  try {
    const thread = app.world.threads[0];
    await finger(app);

    const dockedAs = async (what) => {
      for (const which of ["first", "last"]) {
        const { m } = await pick(app, which);
        const say = `${what}, ${which}: ${JSON.stringify(m)}`;
        holds(m, say);
        assert.ok(m.jump, `Jump to latest is there to keep clear of: ${say}`);
        assert.deepEqual(m.buttons.map((b) => b.text), ["Cite", "Add to vocabulary"]);
      }
    };

    // A browser.
    await openThread(app, thread);
    await dockedAs("a browser");
    await app.run(`[...document.querySelectorAll('.slm button')].find((b) => b.textContent.trim() === 'Cite').click()`);
    await app.until(`document.activeElement?.matches('.slm.cit:not(.slm-dock) .slc textarea')`, 5_000);
    const back = `(() => { const th = document.querySelector('.th'); return { dock: th.dataset.selDock ?? null, row: [...new Set([...th.querySelectorAll(':scope > .cmp > .comp :is(button, .rte)')].map((e) => getComputedStyle(e).visibility))].join() }; })()`;
    assert.deepEqual(await app.run(back), { dock: null, row: "visible" }, "the composer's row is back once the cite box is open");

    // An app from before the system's menu had them.
    let undo = await reopen(app, nativeApp("ios", { old: true }), thread);
    await dockedAs("an older app");
    await undo();

    for (const kind of ["ios", "android"]) {
      undo = await reopen(app, nativeApp(kind), thread);
      await app.run(HOLD);
      await bring(app);
      const told = `window.__told.at(-1)`;
      // Told before the page's own menu would even have read the words (120ms).
      const word = await app.run(`(async () => { const at = performance.now(); const w = ${selectWord()}; while (!${told}?.cite && performance.now() - at < 2000) await new Promise((r) => setTimeout(r, 1)); window.__late = ${told}?.at - at; return w; })()`);
      assert.deepEqual(await app.run(`({ cite: ${told}.cite, vocab: ${told}.vocab })`), { cite: true, vocab: true }, kind);
      assert.ok((await app.run(`window.__late`)) < 110, `${kind}: told in ${await app.run(`window.__late`)}ms`);
      await sleep(500);
      assert.equal(await app.run(menu), null, `${kind}: no toolbar of the page's`);
      assert.equal(await app.run(`document.querySelector('.th').dataset.selDock ?? null`), null, `${kind}: and nothing hidden for one`);
      assert.equal(await app.run(`getSelection().toString()`), word);

      // The window's focus gone elsewhere (the system's own menu, another app) leaves the offer; gone to an embedded view, it goes.
      await app.run(`(window.dispatchEvent(new Event('blur')), true)`);
      assert.equal(await app.run(`${told}.cite`), true, `${kind}: kept on a blur that is no iframe's`);
      // The browser's own focus and blur, in a page it takes for the front one.
      await app.send("Emulation.setFocusEmulationEnabled", { enabled: true });
      await app.run(`(() => { const f = document.createElement('iframe'); f.id = 'probe'; f.srcdoc = '<p>View</p>'; document.body.append(f); return new Promise((r) => (f.onload = () => (f.contentWindow.focus(), r(true)))); })()`);
      await app.until(`document.activeElement.id === 'probe' && !${told}.cite && !${told}.vocab`, 5_000).catch(() => assert.fail(`${kind}: still offered over an embedded view`));
      // Back on the page, the same words still selected: offered again, with no new selection to say so.
      await app.run(`(window.focus(), true)`);
      await app.until(`${told}.cite && ${told}.vocab`, 5_000).catch(() => assert.fail(`${kind}: not offered again, back from the view`));
      assert.equal(await app.run(`getSelection().toString()`), word);
      await app.run(`(document.querySelector('#probe').remove(), true)`);
      await app.send("Emulation.setFocusEmulationEnabled", { enabled: false });

      // Cite there, the words let go as the menu closes (Android): the cite box, its field focused, on those words.
      await app.run(`(getSelection().removeAllRanges(), true)`);
      await sleep(30);
      assert.equal(await app.run(`window.__fire('selectionAction', { action: 'cite' })`), 1);
      await app.until(`document.activeElement?.matches('.slm.cit .slc textarea')`, 5_000);
      assert.equal(await app.run(`document.querySelector('.slm .ctq').textContent`), word);
      assert.equal(await app.run(`${told}.cite || ${told}.vocab`), false, `${kind}: nothing offered for the comment's own words`);
      await app.run(`document.querySelector('.slm textarea').dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true }))`);
      await app.until(`!${menu}`, 5_000);

      // Add to vocabulary there: said in a toast, the words let go once added.
      const term = await app.run(selectWord());
      await app.until(`${told}.vocab`, 5_000);
      await app.run(`window.__fire('selectionAction', { action: 'vocab' })`);
      await app.until(`window.__adds.at(-1) === ${JSON.stringify(term)}`, 5_000);
      await app.run(`window.__answer()`);
      await app.until(`(document.querySelector('.u-toasts')?.textContent ?? '').includes('Added to vocabulary')`, 5_000);
      await app.until(`getSelection().isCollapsed`, 5_000);
      assert.equal(await app.run(menu), null);
      await undo();
    }
  } finally {
    await app.close();
  }
});

test("an iPad's trackpad selection keeps the page's menu beside the words; a finger's there is the system's", { timeout: 300_000 }, async (t) => {
  const app = await openApp({ width: 1194, height: 834, threads: 1, hover: true, signal: t.signal });
  try {
    await reopen(app, nativeApp("ios"), app.world.threads[0]);
    await bring(app);
    await app.run(selectWord("first", { event: "mouse" }));
    await app.until(`!!document.querySelector('.slm:not(.slm-dock) .slb')`, 5_000);
    assert.equal(await app.run(`window.__told.at(-1).cite`), true, "a right-click's menu has them too");
    await app.run(`(getSelection().removeAllRanges(), true)`);
    await app.until(`!${menu}`, 5_000);
    await app.run(selectWord("first", { event: "touch" }));
    await app.until(`window.__told.at(-1).cite`, 5_000);
    await sleep(400);
    assert.equal(await app.run(menu), null);
    // A pen's selection has the system's menu too: never both.
    await app.run(`(getSelection().removeAllRanges(), true)`);
    await app.run(selectWord("first", { event: "mouse" }));
    await app.until(`!!${menu}`, 5_000);
    await app.run(`(getSelection().removeAllRanges(), true)`);
    await app.until(`!${menu}`, 5_000);
    await app.run(selectWord("first", { event: "pen" }));
    await app.until(`window.__told.at(-1).cite`, 5_000);
    await sleep(400);
    assert.equal(await app.run(menu), null, "a pen's");
  } finally {
    await app.close();
  }
});

test("the dock has one place: at every width, at the thread's end, and while the agent works", { timeout: 300_000 }, async (t) => {
  const app = await openApp({ width: 390, height: 844, threads: 1, room: 48, signal: t.signal });
  try {
    await finger(app);
    await openThread(app, app.world.threads[0]);
    const at = async (what, which, words) => {
      const { m } = await pick(app, which, words);
      const say = `${what}: ${JSON.stringify(m)}`;
      holds(m, say);
      return [m, say];
    };
    const letGo = async () => {
      await app.run(`(getSelection().removeAllRanges(), true)`);
      await app.until(`!${menu}`, 5_000);
    };
    const sized = async (width, height) => {
      await app.send("Emulation.setDeviceMetricsOverride", { width, height, deviceScaleFactor: 0, mobile: width <= 600 });
      await sleep(500);
    };
    for (const [width, height] of [[390, 780], [375, 780], [360, 780], [320, 640], [834, 1194], [1194, 834]]) {
      await sized(width, height);
      const [m, say] = await at(`${width} wide`, "first");
      assert.ok(m.jump || width > 600, `Jump to latest showing: ${say}`);
      await letGo();
    }
    await sized(390, 844);
    await openTall(app);
    const [end, said] = await at("at the thread's end", "end", { at: WORK });
    assert.equal(end.jump, null, `no Jump to latest there: ${said}`);
    await letGo();
    await work(app);
    await bring(app, "first", WORK);
    await app.until(`!!document.querySelector('.th .desk-band.over > .desk-st')`, 10_000);
    const [m, say] = await at("working", "first", { at: WORK });
    assert.ok(m.status?.text && m.status.seen, `what the agent does is still said: ${say}`);
  } finally {
    await app.close();
  }
});

test("in a channel chat the toolbar docks at its foot, and there is none with nothing to offer", { timeout: 300_000 }, async (t) => {
  const app = await openApp({ width: 390, height: 844, threads: 1, signal: t.signal });
  try {
    await finger(app);
    await openChat(app, await seedChat(app));
    await calm(app);
    for (const which of ["first", "last"]) {
      const { m } = await pick(app, which, { at: CHAT });
      const say = `${which}: ${JSON.stringify(m)}`;
      holds(m, say);
      assert.deepEqual(m.buttons.map((b) => b.text), ["Add to vocabulary"]);
    }
    // Several messages at once: too long for the vocabulary, and nothing to cite into here.
    await app.run(`(() => { const s = getSelection(); s.removeAllRanges(); const r = document.createRange(); r.selectNodeContents(document.querySelector('.cctr > .trx .cccol')); s.addRange(r); return true; })()`);
    await app.until(`!${menu}`, 5_000);
    await sleep(500);
    assert.equal(await app.run(menu), null, "no empty pill");
    assert.deepEqual(await app.run(`(() => { const c = document.querySelector('.cctr'); return [c.dataset.selDock ?? null, getComputedStyle(c.querySelector('.ccfoot p')).visibility]; })()`), [null, "visible"], "and its foot is back");
  } finally {
    await app.close();
  }
});
