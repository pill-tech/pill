// Copying a thread's, task's, outcome's, ask's or notice's ID to reference it elsewhere: the clipboard helper on every kind of page (the
// Clipboard API, and the old selection way where it is missing or refuses), the toast's words, and the copy button on
// every surface that shows one: a thread's header and menu, a helper's card, a sidebar row (live and settled), the
// queue, an outcome's header and menu, the sidebar's and the project page's outcome rows, a task's header (wide and
// phone) and menu (owed, closed and dropped), and a task's row. Never an ID on screen. An ask's and a notice's own places are
// `inbox-copy-id-chips.test.mjs`'s.

import { test } from "node:test";
import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { readFileSync } from "node:fs";
import { resolve, dirname } from "node:path";
import { fileURLToPath } from "node:url";
import { load } from "./ts.mjs";
import { openApp } from "./browser.mjs";

const HUB = resolve(dirname(fileURLToPath(import.meta.url)), "../../../target/release/pill-hub");
const J = JSON.stringify;
const cmd = (hub, name, args) => JSON.parse(execFileSync(HUB, ["cmd", name, J(args), "--data", hub]).toString());
const rows = (hub, kind) => JSON.parse(execFileSync(HUB, ["get", "rows", J({ kind }), "--data", hub]).toString()).result.map((r) => r.row);

// ------------------------------------------------------------------ the helper, with no page

/** A document just big enough for the selection way, logging what is done to it. */
function fakeDom({ exec = true, active = null } = {}) {
  const log = [];
  const created = [];
  const body = {
    children: [],
    append(el) {
      this.children.push(el);
      log.push("append");
    },
  };
  const doc = {
    body,
    activeElement: active,
    createElement(tag) {
      const el = {
        tag,
        style: {},
        attrs: {},
        value: "",
        tabIndex: 0,
        setAttribute(k, v) {
          this.attrs[k] = v;
        },
        focus(o) {
          log.push(["focus", o]);
          doc.activeElement = el;
        },
        select() {
          log.push("select");
        },
        setSelectionRange(a, b) {
          log.push(["range", a, b]);
        },
        remove() {
          body.children = body.children.filter((c) => c !== el);
          log.push("remove");
        },
      };
      created.push(el);
      return el;
    },
    execCommand(c) {
      log.push(["exec", c, doc.activeElement?.value]);
      if (exec === "throw") throw new Error("refused");
      return exec;
    },
  };
  return { doc, log, created };
}

function withPage({ clipboard, dom }, fn) {
  const nav = Object.getOwnPropertyDescriptor(globalThis, "navigator");
  const had = Object.getOwnPropertyDescriptor(globalThis, "document");
  Object.defineProperty(globalThis, "navigator", { configurable: true, value: clipboard === undefined ? {} : { clipboard } });
  Object.defineProperty(globalThis, "document", { configurable: true, value: dom.doc });
  const restore = () => {
    if (nav) Object.defineProperty(globalThis, "navigator", nav);
    else delete globalThis.navigator;
    if (had) Object.defineProperty(globalThis, "document", had);
    else delete globalThis.document;
  };
  return Promise.resolve()
    .then(fn)
    .finally(restore);
}

test("copyText: the Clipboard API first, and true once it took the text", async () => {
  const { copyText } = await load("clipboard");
  const dom = fakeDom();
  const wrote = [];
  await withPage({ clipboard: { writeText: async (t) => void wrote.push(t) }, dom }, async () => {
    assert.equal(await copyText("thr_01M98SEX7HEMDT4B06K29NQ0JP"), true);
  });
  assert.deepEqual(wrote, ["thr_01M98SEX7HEMDT4B06K29NQ0JP"]);
  assert.deepEqual(dom.log, [], "no selection when the API took it");
});

test("copyText: refused by the API (no permission), the selection way, at 16px, then focus back", async () => {
  const { copyText } = await load("clipboard");
  const back = [];
  const dom = fakeDom({ active: { focus: (o) => back.push(o) } });
  await withPage({ clipboard: { writeText: async () => Promise.reject(new Error("NotAllowedError")) }, dom }, async () => {
    assert.equal(await copyText("itm_01M98SE2QZ9ESAEMTS7SPQ3TE7"), true);
  });
  const el = dom.created[0];
  assert.equal(el.value, "itm_01M98SE2QZ9ESAEMTS7SPQ3TE7");
  assert.equal(el.attrs.readonly, "");
  assert.deepEqual(el.style, { position: "fixed", top: "0", left: "-9999px", opacity: "0", fontSize: "16px" });
  assert.deepEqual(dom.log, ["append", ["focus", { preventScroll: true }], "select", ["range", 0, 30], ["exec", "copy", "itm_01M98SE2QZ9ESAEMTS7SPQ3TE7"], "remove"]);
  assert.deepEqual(back, [{ preventScroll: true }], "the focus it had, back, without a scroll");
  assert.equal(dom.doc.body.children.length, 0, "the field is gone");
});

test("copyText: no Clipboard API at all (plain http on a tailnet), the selection way at once", async () => {
  const { copyText } = await load("clipboard");
  const dom = fakeDom();
  await withPage({ clipboard: undefined, dom }, async () => {
    assert.equal(await copyText("out_01M97GYS9KY5JD5NDSYWK33WG4"), true);
  });
  assert.ok(dom.log.some((e) => Array.isArray(e) && e[0] === "exec" && e[2] === "out_01M97GYS9KY5JD5NDSYWK33WG4"));
  // A writeText that throws at once (no promise) is refused the same way.
  const dom2 = fakeDom();
  await withPage({ clipboard: { writeText: () => { throw new Error("no"); } }, dom: dom2 }, async () => {
    assert.equal(await copyText("x"), true);
  });
  assert.ok(dom2.log.includes("select"));
});

test("copyText: nothing to copy, or both ways fail: false, never a pretend success", async () => {
  const { copyText } = await load("clipboard");
  const dom = fakeDom();
  await withPage({ clipboard: { writeText: async () => assert.fail("asked to copy nothing") }, dom }, async () => {
    assert.equal(await copyText(""), false);
  });
  assert.deepEqual(dom.log, []);
  const refused = fakeDom({ exec: false });
  await withPage({ clipboard: { writeText: async () => Promise.reject(new Error("no")) }, dom: refused }, async () => {
    assert.equal(await copyText("thr_x"), false);
  });
  assert.equal(refused.doc.body.children.length, 0, "the field is gone after a failure too");
  const thrown = fakeDom({ exec: "throw" });
  await withPage({ clipboard: undefined, dom: thrown }, async () => {
    assert.equal(await copyText("thr_x"), false);
  });
  assert.ok(thrown.log.includes("remove"));
});

test("copyEntityId: the toast's words for each kind and for a failure, never the ID", async () => {
  const { copyEntityId, copiedWords, onCopied } = await load("clipboard");
  assert.equal(copiedWords("thread", true), "Thread ID copied");
  assert.equal(copiedWords("task", true), "Task ID copied");
  assert.equal(copiedWords("outcome", true), "Outcome ID copied");
  assert.equal(copiedWords("ask", true), "Ask ID copied");
  assert.equal(copiedWords("notice", true), "Notice ID copied");
  assert.equal(copiedWords("task", false), "Couldn't copy ID");
  const said = [];
  const stop = onCopied((w, ok) => said.push([w, ok]));
  await withPage({ clipboard: { writeText: async () => {} }, dom: fakeDom() }, async () => {
    assert.equal(await copyEntityId("outcome", "out_01M97GYS9KY5JD5NDSYWK33WG4"), true);
  });
  await withPage({ clipboard: undefined, dom: fakeDom({ exec: false }) }, async () => {
    assert.equal(await copyEntityId("thread", "thr_01M98SEX7HEMDT4B06K29NQ0JP"), false);
  });
  stop();
  await withPage({ clipboard: { writeText: async () => {} }, dom: fakeDom() }, () => copyEntityId("task", "itm_x"));
  assert.deepEqual(said, [["Outcome ID copied", true], ["Couldn't copy ID", false]], "and none once the listener stopped");
});

// ------------------------------------------------------------------ the screens

/** The Clipboard API, stood in for: what was copied, in order, in `__copied`. `fail`: it refuses, and so does execCommand. */
const stub = (fail = false) => `(() => {
  window.__copied = [];
  Object.defineProperty(navigator, "clipboard", { configurable: true, value: { writeText: async (t) => { if (${fail}) throw new Error("refused"); window.__copied.push(t); } } });
  document.execCommand = () => ${!fail};
  return true;
})()`;
const copied = `window.__copied.slice()`;
/** The copy's card in the app's one stack of toasts (`kit/Toast.tsx`), while it is up. */
const CARD = '.u-toast-item[data-toast="copy-id"]:not([data-leaving])';
const toast = `document.querySelector('${CARD} .u-toast-t')?.textContent ?? ''`;
const RAW = /\b(?:thr|itm|out)_[0-9A-HJKMNP-TV-Z]{26}\b/;
/**
 * Holds the toasts' stack as a pointer over it does (`kit/Toast.tsx`), so a loaded machine never sees the 2s copy toast
 * leave before it is read; `false` lets go, and its time runs again. On a page with no toast yet, the host is put there
 * first by a silent 1ms one. One card fanned out stands where it does at rest (y 0, scale 1).
 */
async function holdToasts(app, on = true) {
  if (on && !(await app.run(`!!document.querySelector('.u-toast-stack')`))) {
    await app.run(`(__pill.toast({ id: "test-mount", text: " ", duration: 1, silent: true }), true)`);
    await app.until(`!!document.querySelector('.u-toast-stack') && !document.querySelector('.u-toast-item[data-toast="test-mount"]')`, 5_000);
  }
  await app.run(`(document.querySelector('.u-toast-stack')?.dispatchEvent(new PointerEvent(${J(on ? "pointerenter" : "pointerleave")}, { pointerType: 'mouse' })), true)`);
}
/** How long a copy button shows its tick (`CopyId.tsx`). */
const TICK_MS = Number(/^const TICK_MS = (\d+);$/m.exec(readFileSync(resolve(dirname(fileURLToPath(import.meta.url)), "../src/CopyId.tsx"), "utf8"))?.[1]);
/**
 * Holds the ticks of the copies made from now on, so a loaded machine never sees one clear itself before it is read;
 * `false` lets go: each held tick's own timer runs at once. None held fails: the button's timer is then no longer
 * `TICK_MS`, and a tick could clear itself before it is read again.
 */
async function holdTicks(app, on = true) {
  assert.ok(TICK_MS > 0, "CopyId.tsx's TICK_MS");
  if (!on) {
    const held = await app.run(`window.__letTicks()`);
    assert.ok(held > 0, `no copy's tick was held: its timer is not TICK_MS (${TICK_MS} ms)`);
    return;
  }
  await app.run(`(() => {
    const wait = window.setTimeout, held = [];
    window.setTimeout = (run, ms, ...rest) => {
      if (ms !== ${TICK_MS}) return wait(run, ms, ...rest);
      const id = wait(run, 3_600_000, ...rest);
      held.push([id, run]);
      return id;
    };
    window.__letTicks = () => { window.setTimeout = wait; for (const [id, run] of held) { clearTimeout(id); run(); } return held.length; };
    return true;
  })()`);
}
/** Every copy button's words, what the toast says: none hold an ID. */
const shown = `[document.querySelector('${CARD} .u-toast-t')?.textContent ?? '', ...[...document.querySelectorAll('.cpi')].flatMap((b) => [b.textContent, b.getAttribute('aria-label') ?? '', b.getAttribute('title') ?? ''])].join('\\n')`;
/**
 * Clicks a menu's trigger, then its item with these words: true, or the menu's words when the item never shows. Waited
 * on from here, never by a loop awaiting in the page (the protocol drops a page promise it collects: "Promise was
 * collected").
 */
async function pick(app, trigger, words) {
  await app.run(`(document.querySelector(${J(trigger)}).click(), true)`);
  const item = `[...document.querySelectorAll('[data-slot=menu-content] .mi')].find((m) => m.textContent.trim() === ${J(words)})`;
  const ok = await app.until(`(() => { const mi = ${item}; if (!mi) return false; mi.click(); return true; })()`, 5_000).then(() => true, () => false);
  return ok || app.run(`[...document.querySelectorAll('[data-slot=menu-content] .mi')].map((m) => m.textContent.trim())`);
}
const menuWords = (trigger) => `(async () => {
  document.querySelector(${J(trigger)}).click();
  await new Promise((r) => setTimeout(r, 300));
  const words = [...document.querySelectorAll('[data-slot=menu-content]:popover-open .mi')].map((m) => m.textContent.trim());
  // Shut by Escape inside the menu, where the menu takes it: one sent to the document also reaches the page under it
  // (an open task closes on Escape, and its menu's trigger with it).
  const open = document.querySelector('[data-slot=menu-content]:popover-open');
  (open?.contains(document.activeElement) ? document.activeElement : open)?.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true }));
  await new Promise((r) => setTimeout(r, 200));
  return words;
})()`;
/** No button inside a button, anywhere on the page. */
const nested = `document.querySelectorAll('button button, button [role=button], [role=button] button').length`;
/** An element's box, rounded to the half pixel. */
const box = (el) => `(() => { const r = (${el}).getBoundingClientRect(); return { left: r.left, right: r.right, top: r.top, bottom: r.bottom, width: r.width, height: r.height }; })()`;
/**
 * Rows of a list on a touch screen that carry a copy: each at least 44px tall, its copy a 44px target inside it, never
 * reaching into the rows beside it.
 */
const rowFits = (rowsSel) => `[...document.querySelectorAll(${J(rowsSel)})].filter((li) => li.getBoundingClientRect().height > 0).map((li) => {
  const r = li.getBoundingClientRect(); const c = li.querySelector(':scope > .cpr').getBoundingClientRect();
  return { tall: r.height >= 43.5, target: Math.round(c.width) >= 44 && Math.round(c.height) >= 44, inside: c.top >= r.top - 0.5 && c.bottom <= r.bottom + 0.5, name: li.textContent.trim().slice(0, 40) };
})`;

/** A row's own copy as drawn where it has none: not displayed, no box, never painted or reached by Tab. */
const hiddenCopy = (li) => `(() => { const c = ${li}.querySelector(':scope > .cpr'), r = c.getBoundingClientRect(); return { display: getComputedStyle(c).display, w: r.width, h: r.height, visible: c.checkVisibility() }; })()`;
const HIDDEN = { display: "none", w: 0, h: 0, visible: false };

/**
 * The queue's rows and headings as a finger meets them: each row line's height, each copy against the row line it sits
 * on (inside it, and how far off its middle), and how far each group heading's count ends from its rows' times.
 */
const queueShape = `(() => {
  const lines = [...document.querySelectorAll('.main .qe.rn, .main .qe:not(.rn):not(.mo) > .qeb')].filter((e) => e.getBoundingClientRect().height > 0);
  const copies = [...document.querySelectorAll('.main .qe.cpw > .cpr')].map((b) => {
    const li = b.parentElement; const line = li.classList.contains('rn') ? li : li.querySelector(':scope > .qeb');
    const r = line.getBoundingClientRect(), c = b.getBoundingClientRect();
    return { queued: !li.classList.contains('rn'), inside: c.top >= r.top - 0.5 && c.bottom <= r.bottom + 0.5, off: Math.abs((c.top + c.bottom) / 2 - (r.top + r.bottom) / 2) };
  });
  const counts = [...document.querySelectorAll('.main .qg')].flatMap((g) => {
    const ct = g.querySelector(':scope > .qh > .ct'); const times = [...g.querySelectorAll('.qe.rn > .qa, .qe > .qeb > .qa')];
    if (!ct || !times.length) return [];
    const end = ct.getBoundingClientRect().right;
    return times.map((t) => Math.abs(t.getBoundingClientRect().right - end));
  });
  return { heights: lines.map((l) => l.getBoundingClientRect().height), copies, counts, width: document.querySelector('.main .qgs').getBoundingClientRect().width };
})()`;

/** The queue's group headings (`button.qh`) as drawn: each one's height, and whether it is two lines (a kind under its name). */
const queueHeads = `[...document.querySelectorAll('.main .qgs .qh')].filter((h) => h.getBoundingClientRect().height > 0).map((h) => ({ h: h.getBoundingClientRect().height, two: !!h.querySelector('.qf') && getComputedStyle(h).gridTemplateRows.trim().split(/\\s+/).length > 1, name: h.querySelector('.qhn')?.textContent.trim() }))`;

/**
 * A finger, said rather than left to the browser: headless Chrome 159 reported no pointer that hovers, 160 a mouse at
 * every width. Touch emulation makes the page `(any-hover: none)` and `(pointer: coarse)` on any Chrome.
 */
async function byTouch(app) {
  await app.send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 5 });
  assert.equal(await app.run(`matchMedia('(any-hover: none) and (pointer: coarse)').matches`), true, "the page is a touch screen");
}

async function clickCopy(app, selector, id, words) {
  await app.run(`window.__copied = []`);
  await holdTicks(app);
  await app.run(`document.querySelector(${J(selector)}).click()`);
  await app.until(`${copied}.length === 1`);
  assert.deepEqual(await app.run(copied), [id], `${selector} copies its own ID`);
  assert.equal(await app.until(`(${toast}) === ${J(words)} && (${toast})`), words);
  assert.equal(await app.run(`document.querySelector(${J(selector)}).dataset.copied`), "true", "the tick shows it was copied");
  await holdTicks(app, false);
}

/** Copy thread ID from the head's More, by real clicks on More and on the item (U2-B, 7.2). */
async function headCopy(app) {
  await app.until(`!document.querySelector('[data-slot=menu-content]:popover-open')`);
  await realClick(app, ".th .thh [aria-label=More]");
  const mi = `[...document.querySelectorAll('[data-slot=menu-content]:popover-open .mi')].find((m) => m.textContent.trim() === 'Copy thread ID')`;
  await app.until(`!!${mi}`);
  await app.run(`((${mi}).setAttribute('data-copy-item', ''), true)`);
  await realClick(app, "[data-copy-item]");
}

/** A real click where the button is, as a person's: the page then has the click's own activation. */
async function realClick(app, selector) {
  const b = await app.run(box(`document.querySelector(${J(selector)})`));
  const x = b.left + b.width / 2;
  const y = b.top + b.height / 2;
  await app.send("Input.dispatchMouseEvent", { type: "mousePressed", x, y, button: "left", clickCount: 1 });
  await app.send("Input.dispatchMouseEvent", { type: "mouseReleased", x, y, button: "left", clickCount: 1 });
}

test("threads: the header and its menu, a helper's card, a sidebar row (live, settled, a long swipe, its drag), the queue", async (t) => {
  const app = await openApp({ rich: true, listen: true, signal: t.signal });
  try {
    await byTouch(app);
    const threads = rows(app.hub, "thread");
    const lead = threads.find((t) => t.title === "Companion app v1 plan");
    assert.ok(lead, "the rich seed's Hive lead");
    await app.run(stub());

    // The header holds Lineage and More (U2-B, 7.2): Copy thread ID is in More, its own words, and the toast.
    await app.run(`__pill.go({ project: ${J(lead.project)}, screen: { kind: "thread", id: ${J(lead.id)} } })`);
    await app.until(`document.querySelector('.th .thh h1')?.textContent.startsWith('Companion app v1 plan')`, 15_000);
    assert.equal(await app.run(`!!document.querySelector('.th .thh > .cpi')`), false, "no copy icon left in the head");
    await app.run(`window.__copied = []`);
    // Every change to the toast from the pick on, timed: drawn and gone too soon, or never drawn at all.
    await app.run(`(() => { const t0 = performance.now(); window.__idt = []; new MutationObserver(() => __idt.push([Math.round(performance.now() - t0), document.querySelector('${CARD} .u-toast-t')?.textContent ?? ''])).observe(document.body, { subtree: true, childList: true, characterData: true }); return true; })()`);
    assert.equal(await pick(app, ".th .thh [aria-label=More]", "Copy thread ID"), true);
    await app.until(`${copied}.length === 1`);
    assert.deepEqual(await app.run(copied), [lead.id]);
    // Said, as the toast's own changes since the pick show it: it stays 2 s (TOAST_MS), so on a busy machine the live
    // words may be gone before a read gets in; an empty log would mean it never said it.
    const said = `(window.__idt ?? []).some(([, t]) => t === 'Thread ID copied') || (${toast}) === 'Thread ID copied'`;
    assert.equal(
      await app.until(said).catch(async (e) => {
        // Whether the toast is there at all, how many, its changes since the pick, whether the page still draws at all
        // (More opens its menu), and what the page said.
        const at = await app.run(`({ toasts: document.querySelectorAll('.u-toast-item').length, words: [...document.querySelectorAll('.u-toast-item')].map((t) => t.textContent), changes: (window.__idt ?? []).slice(0, 12), menuOpen: !!document.querySelector('[data-slot=menu-content]:popover-open') })`);
        const draws = await app.run(`(async () => { document.querySelector('.th .thh [aria-label=More]')?.click(); await new Promise((r) => setTimeout(r, 400)); const open = !!document.querySelector('[data-slot=menu-content]:popover-open .mi'); document.querySelector('[data-slot=menu-content]:popover-open')?.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true })); return open; })()`).catch((x) => String(x));
        throw new Error(`${e.message}\n${J({ ...at, draws })}\n${J(app.said.filter((m) => /error|warn/i.test(m.level)).slice(-10).map((m) => String(m.text).slice(0, 300)))}`);
      }),
      true,
    );
    // Copied again, read while it is up: said by the toasts' one polite region, tucked in the top-right corner; the
    // stack's empty room passes every click through to the page under it. Held first (`holdToasts`).
    await holdToasts(app);
    assert.equal(await pick(app, ".th .thh [aria-label=More]", "Copy thread ID"), true);
    const placed = await app.until(`(() => { const el = document.querySelector(${J(CARD)}); if (!el || el.dataset.entering || el.getAnimations().length) return false; const r = el.querySelector('.u-toast-card').getBoundingClientRect(); return { said: document.querySelector('.u-toasts [role=status][aria-live=polite]')?.textContent ?? null, right: Math.round(innerWidth - r.right), top: Math.round(r.top), stack: getComputedStyle(document.querySelector('.u-toast-stack')).pointerEvents }; })()`);
    assert.deepEqual(placed, { said: "Thread ID copied", right: 16, top: 14, stack: "none" }, J(placed));
    // Let go: the card's time runs again and it goes by itself, as the test below expects of the next copy.
    await holdToasts(app, false);

    // A compact job output (a played code block's) is `.jo.cpt`: the toast's rules never reach it.
    const jo = await app.run(`(() => {
      const el = document.createElement('div'); el.className = 'jo cpt'; el.innerHTML = '<pre>output</pre>';
      document.querySelector('.th .msgs').append(el);
      const s = getComputedStyle(el); const out = { position: s.position, pointerEvents: s.pointerEvents };
      el.remove(); return out;
    })()`);
    assert.notEqual(jo.position, "fixed", `a job's output stays in its list: ${J(jo)}`);
    assert.equal(jo.pointerEvents, "auto", "and takes its clicks");

    // A helper's row (CrewCard.tsx) copies the helper's own thread, without leaving the lead.
    await app.until(`document.querySelectorAll('.th .crw-r .cpi').length > 0`, 15_000).catch((e) => {
      // The lead's helpers are told in its first turn: a lead still queued for a slot never got to it.
      const t = rows(app.hub, "thread").find((x) => x.id === lead.id);
      const why = t?.state === "queued" ? "\nthe lead is still queued for a slot: This Mac's at_once in demo/rich.mjs is too small for what the rich seed starts" : "";
      throw new Error(`${e.message}\nthe lead: ${J({ state: t?.state, place: t?.place, turn: t?.turn })}${why}`);
    });
    const card = await app.run(`(() => { const b = document.querySelector('.th .crw-r .cpi'); return { label: b.getAttribute('aria-label'), name: b.closest('.crw-r').querySelector('.crw-n').textContent }; })()`);
    assert.equal(card.label, `Copy ID for ${card.name}`);
    const before = await app.run(`location.hash`);
    await app.run(`window.__copied = []; document.querySelector('.th .crw-r .cpi').click()`);
    await app.until(`${copied}.length === 1`);
    const helperId = (await app.run(copied))[0];
    const helper = threads.find((t) => t.id === helperId);
    assert.ok(helper && helper.parent?.thread === lead.id, `a helper of the lead: ${helperId}`);
    assert.equal(await app.run(`location.hash`), before, "still on the lead");

    // A sidebar row: Copy ID in its `···` menu (the row's one action on hover or focus), and a press on it is not the row's.
    const sideRow = `[...document.querySelectorAll('.col li.trw')].find((li) => li.querySelector('.row .one')?.textContent === ${J(lead.title)})`;
    // The seed's threads are still at work, so the list may be drawn again between two calls: a row is waited for and
    // read (`read`, given it as `li`) in the same step, never found in one call and read in the next. A read that throws
    // fails at once with its own error: `until` alone would try it again until its time is up, and say only that.
    const onRow = async (li, read) => {
      const got = await app.until(`(() => { const li = ${li}; if (!li?.querySelector('.ra .row-more')) return null; try { return { v: (${read})(li) }; } catch (e) { return { threw: String(e?.stack ?? e) }; } })()`);
      if (got.threw !== undefined) throw new Error(`reading a row threw in the page: ${got.threw}`);
      return got.v;
    };
    // The menu is its row's own: a row drawn again takes its open menu with it, and one moved in the list has it hidden
    // while its `···` may still say open. So each step looks at the row as it is then, and presses `···` (again) unless
    // the menu shows: at once where it says closed, else only after a second, never on a menu still opening.
    const chooseInRowMenu = (li, label) =>
      app.until(`(() => {
        const more = (${li})?.querySelector('.ra .row-more');
        if (!more) return false;
        const menu = document.querySelector('.rmn:popover-open');
        if (!menu) {
          if (more.getAttribute('aria-expanded') !== 'true' || performance.now() - (window.__menuAsked ?? 0) > 1000) {
            window.__menuAsked = performance.now();
            more.click();
          }
          return false;
        }
        const mi = [...menu.querySelectorAll('.mi')].find((m) => m.textContent.trim() === ${J(label)});
        if (!mi) return false;
        mi.click();
        return true;
      })()`);
    const own = await onRow(sideRow, `(li) => ({ label: li.querySelector('.ra .row-more').getAttribute('aria-label'), copy: !!li.querySelector('.ra .cpi'), icon: li.querySelector('.ra .row-more svg').getAttribute('class') })`);
    assert.equal(own.label, `More actions for ${lead.title}`);
    assert.equal(own.copy, false, "no Copy ID icon on the row: it is in the menu");
    assert.equal(own.icon, "ic s", "a row's icon is the small one");
    // Another row's copy, from the lead: its own ID, and the row does not open.
    const otherRow = `[...document.querySelectorAll('.col section[aria-label=Discussions] li.trw')].find((li) => li.querySelector('.ra .row-more') && !li.querySelector('.row[aria-current]'))`;
    const otherName = await onRow(otherRow, `(li) => li.querySelector('.row .one').textContent`);
    const otherAt = `[...document.querySelectorAll('.col section[aria-label=Discussions] li.trw')].find((li) => li.querySelector('.row .one')?.textContent === ${J(otherName)})`;
    await app.run(`window.__copied = []`);
    await chooseInRowMenu(otherAt, "Copy ID");
    await app.until(`${copied}.length === 1`);
    const otherId = (await app.run(copied))[0];
    assert.equal(threads.find((t) => t.id === otherId)?.title, otherName, "the row copies its own thread");
    assert.ok(await app.run(`location.hash.includes(${J(lead.id)})`), "the row did not open");

    // Its drag: held from the `···` press until that pointer lets go or is cancelled; never another's.
    const held = await onRow(sideRow, `(li) => {
      const b = li.querySelector('.ra .row-more');
      const down = (pointerId, button = 0) => b.dispatchEvent(new PointerEvent('pointerdown', { bubbles: true, button, pointerId, pointerType: 'touch' }));
      const out = {};
      down(5); out.pressed = li.draggable;
      window.dispatchEvent(new PointerEvent('pointerup', { bubbles: true, pointerId: 9 })); out.otherLetGo = li.draggable;
      window.dispatchEvent(new PointerEvent('pointercancel', { bubbles: true, pointerId: 5 })); out.cancelled = li.draggable;
      down(6); window.dispatchEvent(new PointerEvent('pointerup', { bubbles: true, pointerId: 6 })); out.letGo = li.draggable;
      down(7, 2); out.rightButton = li.draggable;
      return out;
    }`);
    assert.deepEqual(held, { pressed: false, otherLetGo: false, cancelled: true, letGo: true, rightButton: true });

    // A long swipe: Settle takes the room; the `···` and More give it up.
    const long = await onRow(sideRow, `(li) => {
      li.dataset.sw = 'move'; li.dataset.swFull = '';
      const d = (s) => getComputedStyle(li.querySelector(s)).display;
      const out = { menu: d('.ra .row-more'), more: d('.ra .sw-more'), settle: d('.ra .stl') };
      delete li.dataset.sw; delete li.dataset.swFull; return out;
    }`);
    assert.equal(long.menu, "none", `the row's menu hides on a long swipe: ${J(long)}`);
    assert.equal(long.more, "none", `More hides on a long swipe: ${J(long)}`);
    assert.notEqual(long.settle, "none", "Settle stays");

    // Settled, its row's menu keeps Copy ID beside Restore.
    const archived = cmd(app.hub, "thread.archive", { thread: otherId });
    assert.ok(archived.ok !== false && !archived.error, `thread.archive: ${J(archived).slice(0, 300)}`);
    assert.equal(rows(app.hub, "thread").find((t) => t.id === otherId)?.state, "archived", "settled on the hub");
    // The fold opens (and is opened again should a redraw close it) until the row stands in it with its menu: it may
    // already be there from the seed's settled threads, its first page read before this one reached the list.
    const settledFold = `document.querySelector('.col section.tfl[aria-label=Settled]')`;
    const settledRow = `[...document.querySelectorAll('.col section.tfl[aria-label=Settled] li.trw')].find((li) => li.querySelector('.row .one')?.textContent === ${J(otherName)})`;
    await app
      .until(`(() => { const f = ${settledFold}?.querySelector('.fh'); if (f && f.getAttribute('aria-expanded') !== 'true') f.click(); return !!(${settledRow})?.querySelector('.ra .row-more'); })()`, 20_000)
      .catch(async (e) => {
        const seen = await app.run(`(() => { const s = ${settledFold}; return { fold: !!s, open: s?.querySelector('.fh')?.getAttribute('aria-expanded') ?? null, busy: s?.getAttribute('aria-busy') ?? null, rows: s ? [...s.querySelectorAll('li')].map((li) => ({ one: li.querySelector('.row .one')?.textContent ?? null, pending: li.hasAttribute('data-pending'), menu: !!li.querySelector('.ra .row-more') })).slice(0, 20) : [], elsewhere: [...document.querySelectorAll('.col li.trw')].filter((li) => li.querySelector('.row .one')?.textContent === ${J(otherName)}).map((li) => li.closest('section')?.getAttribute('aria-label') ?? null) }; })()`).catch((x) => String(x));
        const t = rows(app.hub, "thread").find((x) => x.id === otherId);
        throw new Error(`${e.message}\nthe settled row: ${J(seen)}\nits thread on the hub: ${J({ title: t?.title, state: t?.state, turn: t?.turn ?? null })}`);
      });
    await app.run(`window.__copied = []`);
    await chooseInRowMenu(settledRow, "Copy ID");
    await app.until(`${copied}.length === 1`);
    assert.deepEqual(await app.run(copied), [otherId], "a settled row copies its own thread");

    // The queue: running rows and queued threads copy their own thread; a queued job has no copy.
    await app.run(`__pill.go({ project: ${J(lead.project)}, screen: { kind: "queue" } })`);
    await app.until(`document.querySelector('.main h1')?.textContent === 'Queue' && document.querySelectorAll('.main .qe.rn.cpw > .cpr').length > 0`, 15_000);
    const q = await app.run(`(() => { const li = document.querySelector('.main .qe.rn.cpw'); return { title: li.querySelector('.qo').textContent.trim(), label: li.querySelector('.cpr').getAttribute('aria-label') }; })()`);
    assert.equal(q.label, `Copy ID for ${q.title}`);
    await app.run(`window.__copied = []; document.querySelector('.main .qe.rn.cpw > .cpr').click()`);
    await app.until(`${copied}.length === 1`);
    const qid = (await app.run(copied))[0];
    assert.equal(threads.find((t) => t.id === qid)?.title, q.title, "the queue row copies its own thread");
    assert.ok(await app.run(`location.hash.endsWith('/queue')`), "the row did not open");
    await app.run(`document.querySelectorAll('.main .qh[aria-expanded=false]').forEach((b) => b.click())`);
    await app.until(`document.querySelectorAll('.main .qe:not(.rn) > .qeb').length > 0`);
    const queued = await app.run(`[...document.querySelectorAll('.main .qe:not(.rn):not(.mo)')].map((li) => ({ copy: !!li.querySelector(':scope > .cpr'), cpw: li.classList.contains('cpw'), title: li.querySelector('.qeb .one')?.textContent.trim() }))`);
    const withCopy = queued.filter((e) => e.copy);
    assert.ok(withCopy.length > 0, `queued threads have their copy: ${J(queued)}`);
    assert.ok(queued.every((e) => e.copy === e.cpw), J(queued));
    await app.run(`window.__copied = []; document.querySelector('.main .qe:not(.rn).cpw > .cpr').click()`);
    await app.until(`${copied}.length === 1`);
    const queuedId = (await app.run(copied))[0];
    assert.equal(threads.find((t) => t.id === queuedId)?.title, withCopy[0].title, "a queued row copies its own thread");

    // On a touch screen (this page is one, byTouch) every row leaves the copy its room, so the
    // columns stay under their headings, a queued job's too.
    const queueCols = await app.run(`[...document.querySelectorAll('.main .qg')].filter((g) => g.querySelector('.qhd')).flatMap((g) => {
      const h = [...g.querySelector('.qhd').children].map((c) => c.getBoundingClientRect());
      return [...g.querySelectorAll('.qe.rn, .qe > .qeb')].map((row) => {
        const cells = [...row.children].filter((c) => !c.classList.contains('cpr') && !c.classList.contains('sr')).map((c) => c.getBoundingClientRect());
        return { mid: Math.abs(cells[1].left - h[1].left), end: Math.abs(cells[2].right - h[2].right) };
      });
    })`);
    assert.ok(queueCols.length > 0, "queue rows under a heading");
    assert.ok(queueCols.every((c) => c.mid <= 1 && c.end <= 1), `queue columns line up: ${J(queueCols)}`);
    // And each group heading's count ("2 of 8 slots", "3 queued") ends where its rows' times do.
    const wide = await app.run(queueShape);
    assert.ok(wide.counts.length > 0 && wide.counts.every((d) => d <= 1), `the heading's count lines up with the times: ${J(wide.counts)}`);
    assert.ok(wide.heights.every((h) => h >= 43.5), `wide queue rows are at least 44px: ${J(wide.heights)}`);

    assert.equal(await app.run(nested), 0, "no button inside a button");
    assert.doesNotMatch(await app.run(shown), RAW, "no ID on screen");
  } finally {
    await app.close();
  }
});

test("a copy that fails says so; with no Clipboard API, a real click copies through the selection", async (t) => {
  const app = await openApp({ signal: t.signal });
  try {
    const t = rows(app.hub, "thread").find((x) => x.title === "Client address in the dashboard");
    await app.run(stub(true));
    await app.run(`__pill.go({ project: ${J(t.project)}, screen: { kind: "thread", id: ${J(t.id)} } })`);
    // Copy thread ID is in the head's More (U2-B, 7.2).
    await app.until(`!!document.querySelector('.th .thh [aria-label=More]')`, 15_000);
    assert.equal(await pick(app, ".th .thh [aria-label=More]", "Copy thread ID"), true);
    assert.equal(await app.until(`(${toast}) === "Couldn't copy ID" && (${toast})`), "Couldn't copy ID");
    // Rapid copies: one toast, the newest words, gone after about two seconds.
    await app.run(stub());
    assert.equal(await pick(app, ".th .thh [aria-label=More]", "Copy thread ID"), true);
    await app.until(`!document.querySelector('[data-slot=menu-content]:popover-open')`);
    assert.equal(await pick(app, ".th .thh [aria-label=More]", "Copy thread ID"), true);
    await app.until(`(${toast}) === 'Thread ID copied'`);
    assert.equal(await app.run(`document.querySelectorAll(${J(CARD)}).length`), 1, "one card, changed in place");
    // About two seconds; a headless page's timers run late, so allow it a few.
    assert.equal(await app.until(`(${toast}) === '' && 'gone'`, 6000), "gone", "the toast goes by itself");

    // Plain http (a tailnet address): no Clipboard API at all, and the browser's own execCommand. A real click, so
    // the page has the click's activation; what the copy took is the selection the copy event sees.
    await app.run(`(() => {
      delete document.execCommand;
      Object.defineProperty(navigator, "clipboard", { configurable: true, value: undefined });
      window.__selected = null;
      document.addEventListener('copy', (e) => { const f = e.target; window.__selected = f && 'value' in f ? f.value.slice(f.selectionStart, f.selectionEnd) : String(getSelection()); }, { once: true, capture: true });
      return typeof document.execCommand === 'function' && !navigator.clipboard;
    })()`);
    const focusBefore = await app.run(`document.activeElement?.className ?? ''`);
    await headCopy(app);
    assert.equal(await app.until(`(${toast}) === 'Thread ID copied' && (${toast})`), "Thread ID copied", "the selection way copied");
    assert.equal(await app.run(`window.__selected`), t.id, "what was selected and copied is the thread's ID");
    assert.equal(await app.run(`document.querySelectorAll('body > textarea').length`), 0, "the field is gone");
    assert.notEqual(await app.run(`document.activeElement?.tagName`), "TEXTAREA", `focus went back (was ${focusBefore})`);
  } finally {
    await app.close();
  }
});

test("outcomes and tasks by touch: headers, menus, the project page's rows (open, Later, columns), task rows, closed and dropped tasks; no sidebar row copy", async (t) => {
  const app = await openApp({ signal: t.signal });
  try {
    await byTouch(app);
    const outcome = rows(app.hub, "outcome").find((o) => o.title === "Companion app v1" && !o.parent);
    assert.ok(outcome);
    const project = outcome.project;
    const file = (title, under = outcome.id) => cmd(app.hub, "item.file", { project, ...(under ? { outcome: under } : {}), title, closes_on: { kind: "manual" } }).result.output.item;
    const open = file("Copy the open one");
    const done = file("Copy the closed one");
    const gone = file("Copy the dropped one");
    file("A task in no outcome", null);
    await app.run(stub());

    // The outcome's header and its menu; the header's icon is full size.
    await app.run(`__pill.go({ project: ${J(project)}, screen: { kind: "outcome", id: ${J(outcome.id)} } })`);
    await app.until(`document.querySelector('.main .mh h1')?.textContent === 'Companion app v1'`, 15_000);
    assert.equal(await app.run(`document.querySelector('.main .mh > .cpi').getAttribute('aria-label')`), "Copy outcome ID");
    assert.equal(await app.run(`document.querySelector('.main .mh > .cpi svg').getAttribute('class')`), "ic");
    await clickCopy(app, ".main .mh > .cpi", outcome.id, "Outcome ID copied");
    await app.run(`window.__copied = []`);
    assert.equal(await pick(app, ".main .mh .omb", "Copy outcome ID"), true);
    await app.until(`${copied}.length === 1`);
    assert.deepEqual(await app.run(copied), [outcome.id]);

    // A task's row: the row's button and its copy side by side in the row, never one inside the other.
    const row = (title) => `[...document.querySelectorAll('.main .al > li.cpw')].find((li) => li.querySelector('.ar .l1')?.textContent === ${J(title)})`;
    await app.run(`[...document.querySelectorAll('.main .gp .fw[aria-expanded=false]')].forEach((b) => b.click())`);
    await app.until(`!!(${row("Copy the open one")})`, 10_000);
    const shape = await app.run(`(() => { const li = ${row("Copy the open one")}; return [...li.children].map((c) => c.tagName + '.' + [...c.classList].join('.')); })()`);
    assert.equal(shape.length, 2, J(shape));
    assert.match(shape[0], /^BUTTON\.ar\b/, "the row's own button first");
    assert.match(shape[1], /^BUTTON\..*\bcpr\b/, "then its copy, beside it");
    assert.equal(await app.run(`(${row("Copy the open one")}).querySelector('.cpr svg').getAttribute('class')`), "ic s", "a row's icon is the small one");
    assert.equal(await app.run(`(${row("Copy the open one")}).querySelector('.cpr').getAttribute('aria-label')`), "Copy ID for Copy the open one");
    await app.run(`window.__copied = []; (${row("Copy the open one")}).querySelector('.cpr').click()`);
    await app.until(`${copied}.length === 1`);
    assert.deepEqual(await app.run(copied), [open]);
    assert.equal(await app.run(`location.hash.includes('/i/')`), false, "copying does not open the task");

    // The task, open beside the list: its header copies the task, the outcome's header still the outcome.
    await app.run(`(${row("Copy the open one")}).querySelector('.ar').click()`);
    await app.until(`document.querySelector('.main .itm .itt')?.textContent === 'Copy the open one'`);
    assert.equal(await app.run(`document.querySelector('.main .itm .ih > .cpi').getAttribute('aria-label')`), "Copy task ID");
    assert.equal(await app.run(`document.querySelector('.main .itm .ih > .cpi svg').getAttribute('class')`), "ic", "full size, as Close beside it");
    await clickCopy(app, ".main .itm .ih > .cpi", open, "Task ID copied");
    await app.run(`window.__copied = []; document.querySelector('.main .lh > .cpi.tac').click()`);
    await app.until(`${copied}.length === 1`);
    assert.deepEqual(await app.run(copied), [outcome.id], "the split header's copy is the outcome's");
    assert.equal(await app.run(`getComputedStyle(document.querySelector('.main .lh > .cpi.tbc')).display`), "none", "wide, the task's copy is in the task's header");
    // Its menu: Copy task ID first, then what an owed task can do.
    const owedMenu = await app.run(menuWords(".main .itm .ih .mw [data-slot=menu-trigger]"));
    assert.equal(owedMenu[0], "Copy task ID");
    assert.ok(owedMenu.includes("Drop"), J(owedMenu));
    await app.run(`window.__copied = []`);
    assert.equal(await pick(app, ".main .itm .ih .mw [data-slot=menu-trigger]", "Copy task ID"), true);
    await app.until(`${copied}.length === 1`);
    assert.deepEqual(await app.run(copied), [open]);

    // Closed and dropped: the menu is still there, with Copy task ID alone.
    // Closed while it is open beside the list: the device lets the task go before the closed list, asked again, has its
    // new row. The panel is the same one across that gap, never torn down and drawn again (a menu open in it would go).
    await app.run(`__pill.go({ project: ${J(project)}, screen: { kind: "outcome", id: ${J(outcome.id)}, item: ${J(done)} } })`);
    await app.until(`document.querySelector('.main .itm .itt')?.textContent === 'Copy the closed one'`, 15_000);
    await app.until(`!!document.querySelector('.main .itm .stl .st') && document.querySelector('.main .itm .stl .st').textContent !== 'Closed'`, 15_000);
    await app.run(`document.querySelector('.main .itm').__kept = 1`);
    cmd(app.hub, "item.close", { item: done, proof: { kind: "manual", note: "done" } });
    await app.until(`document.querySelector('.main .itm .stl .st')?.textContent === 'Closed'`, 15_000);
    assert.equal(await app.run(`document.querySelector('.main .itm')?.__kept ?? null`), 1, "the panel stayed mounted as its task closed");
    // Dropped before it is opened: drawn from the closed list. The title is the task's while it is still owed too (the
    // device's row, before the closed list has its new one): the menu is read once the panel says it is dropped.
    cmd(app.hub, "item.drop", { item: gone, note: "not needed" });
    for (const [id, title, state, nav] of [[done, "Copy the closed one", "Closed", false], [gone, "Copy the dropped one", "Dropped", true]]) {
      if (nav) await app.run(`__pill.go({ project: ${J(project)}, screen: { kind: "outcome", id: ${J(outcome.id)}, item: ${J(id)} } })`);
      await app.until(`document.querySelector('.main .itm .itt')?.textContent === ${J(title)}`, 15_000);
      await app.until(`document.querySelector('.main .itm .stl .st')?.textContent === ${J(state)}`, 15_000);
      assert.deepEqual(await app.run(menuWords(".main .itm .ih .mw [data-slot=menu-trigger]")), ["Copy task ID"], title);
      await clickCopy(app, ".main .itm .ih > .cpi", id, "Task ID copied");
    }
    // A closed task's row has its copy too.
    await app.run(`__pill.go({ project: ${J(project)}, screen: { kind: "outcome", id: ${J(outcome.id)} } })`);
    await app.until(`!!document.querySelector('#og-closed-h .fw')`, 10_000);
    await app.run(`document.querySelector('#og-closed-h .fw[aria-expanded=false]')?.click()`);
    await app.until(`!!(${row("Copy the closed one")})?.querySelector('.cpr')`, 10_000);

    // The sidebar's outcome row, by touch: no copy of its own (the Outcome's header and More copy, above), no box and
    // out of the Tab order. A mouse's is in the desktop's test below.
    const side = `[...document.querySelectorAll('.col li.og.cpw')].find((li) => li.querySelector('.row .one')?.textContent === 'Companion app v1')`;
    await app.until(`!!(${side})`);
    assert.deepEqual(await app.run(hiddenCopy(`(${side})`)), HIDDEN, "no sidebar row copy by touch");
    await app.run(`__pill.go({ project: ${J(project)}, screen: { kind: "none" } })`);
    await app.until(`!!document.querySelector('.main .gl-ro')`, 15_000);

    // The project page: each real outcome copies; "Other" (its tasks in no outcome) has none.
    await app.until(`[...document.querySelectorAll('.main .gl-ro .gl-t')].some((n) => n.textContent.trim() === 'Other')`, 10_000);
    const pageRows = await app.run(`[...document.querySelectorAll('.main .gl-ro')].map((li) => ({ name: li.querySelector('.gl-t')?.textContent.trim(), copy: li.querySelector('.cpr')?.getAttribute('aria-label') ?? null }))`);
    assert.ok(pageRows.length > 1, J(pageRows));
    for (const r of pageRows) assert.equal(r.copy, r.name === "Other" ? null : `Copy ID for ${r.name}`, J(r));
    const pageRow = `[...document.querySelectorAll('.main .gl-ro.cpw')].find((li) => li.querySelector('.gl-t')?.textContent.trim() === 'Companion app v1')`;
    await app.run(`window.__copied = []; (${pageRow}).querySelector('.cpr').click()`);
    await app.until(`${copied}.length === 1`);
    assert.deepEqual(await app.run(copied), [outcome.id]);
    assert.equal(await app.run(`location.hash.includes('/o/')`), false);
    // How much of each outcome is active stands in one column on every row with open work, "Other" too; a row with
    // nothing open says so to a screen reader alone (Glance's OutcomeRow), with no count to line up.
    const pageCols = await app.run(`[...document.querySelectorAll('.main .gl-ro > .gl-oc')].map((b) => ({ name: b.querySelector('.gl-t').textContent.trim(), at: b.querySelector('.gl-of')?.getBoundingClientRect().left ?? null, none: b.querySelector('.sr')?.textContent.trim() ?? null }))`);
    assert.ok(pageCols.every((r) => r.at !== null || r.none === "Nothing open"), `a row without a count says it has nothing open: ${J(pageCols)}`);
    const counted = pageCols.filter((r) => r.at !== null);
    assert.ok(counted.some((r) => r.name === "Other"), J(pageCols));
    assert.ok(counted.every((r) => Math.abs(r.at - counted[0].at) <= 1), `project columns line up: ${J(pageCols)}`);

    // A Later outcome: its row in the project page's one list (tagged, no fold) and its own menu copy; its row there and
    // its sidebar row, by touch, show none.
    const later = rows(app.hub, "outcome").find((o) => o.project === project && !o.parent && o.state === "open" && o.id !== outcome.id);
    assert.ok(later, "another open outcome to move to Later");
    cmd(app.hub, "outcome.park", { outcome: later.id, wake: Date.now() + 7 * 24 * 3600_000 });
    const laterRow = `[...document.querySelectorAll('.main .gl-ro.cpw')].find((li) => li.querySelector('.cpr')?.getAttribute('aria-label') === ${J(`Copy ID for ${later.title}`)})`;
    await app.until(`!!(${laterRow})?.querySelector('.gl-tag')`, 10_000);
    assert.equal(await app.run(`document.querySelectorAll('.main .gl .fold, #pj-later').length`), 0, "no Later fold");
    assert.deepEqual(await app.run(hiddenCopy(`(${laterRow})`)), HIDDEN, "no project page row copy by touch");
    await app.run(`window.__copied = []; (${laterRow}).querySelector('.cpr').click()`);
    await app.until(`${copied}.length === 1`);
    assert.deepEqual(await app.run(copied), [later.id]);
    assert.equal(await app.run(`location.hash.includes('/o/')`), false);
    const sideLater = `[...document.querySelectorAll('.col ol.ord li.og-later.cpw')].find((li) => li.querySelector('.cpr')?.getAttribute('aria-label') === ${J(`Copy ID for ${later.title}`)})`;
    // Past the first page of outcomes, Show more brings it in sight.
    await app.run(`(async () => { for (let i = 0; i < 6 && !(${sideLater}); i++) { const m = document.querySelector('.col ol.ord > li.og-pg > .row[data-more-toggle=expand]'); if (!m) break; m.click(); await new Promise((r) => setTimeout(r, 50)); } return true; })()`);
    await app.until(`!!(${sideLater})`, 10_000);
    assert.equal(await app.run(`(${sideLater}).querySelector('.og-tag')?.textContent`), "Later");
    assert.deepEqual(await app.run(hiddenCopy(`(${sideLater})`)), HIDDEN, "no sidebar Later row copy by touch");
    await app.run(`__pill.go({ project: ${J(project)}, screen: { kind: "outcome", id: ${J(later.id)} } })`);
    await app.until(`document.querySelector('.main .mh h1')?.textContent === ${J(later.title)}`, 15_000);
    await app.run(`window.__copied = []`);
    assert.equal(await pick(app, ".main .mh .omb", "Copy outcome ID"), true);
    await app.until(`${copied}.length === 1`);
    assert.deepEqual(await app.run(copied), [later.id], "a parked outcome's menu copies");

    assert.equal(await app.run(nested), 0, "no button inside a button");
    assert.doesNotMatch(await app.run(shown), RAW, "no ID on screen");
  } finally {
    await app.close();
  }
});

test("an iPad by touch: rows with a copy are 44px and its target stays in its row, the sidebar's outcome rows have none; narrow, an open task's header copies the task", async (t) => {
  const app = await openApp({ width: 834, height: 1112, signal: t.signal });
  try {
    await app.send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 5 });
    const outcome = rows(app.hub, "outcome").find((o) => o.title === "Companion app v1" && !o.parent);
    const project = outcome.project;
    const item = cmd(app.hub, "item.file", { project, outcome: outcome.id, title: "Copy on an iPad", closes_on: { kind: "manual" } }).result.output.item;
    await app.run(stub());
    assert.equal(await app.run(`matchMedia('(any-hover: none), (pointer: coarse)').matches`), true, "the page is a touch screen");

    await app.run(`__pill.go({ project: ${J(project)}, screen: { kind: "outcome", id: ${J(outcome.id)} } })`);
    await app.until(`document.querySelector('.main h1')?.textContent === 'Companion app v1'`, 15_000);
    await app.run(`[...document.querySelectorAll('.main .gp .fw[aria-expanded=false]')].forEach((b) => b.click())`);
    await app.until(`document.querySelectorAll('.main .al > li.cpw').length > 0`, 10_000);
    const fits = await app.run(rowFits(".main .al > li.cpw"));
    assert.ok(fits.length > 0, "task rows");
    assert.ok(fits.every((f) => f.tall && f.target && f.inside), `task rows: ${J(fits.filter((f) => !(f.tall && f.target && f.inside)))}`);
    // The sidebar's outcome rows: 44px tall, and no copy of their own (the Outcome's header copies, below).
    const side = await app.run(`[...document.querySelectorAll('.col li.og.cpw')].filter((li) => li.getBoundingClientRect().height > 0).map((li) => ({ tall: li.getBoundingClientRect().height >= 43.5, copy: ${hiddenCopy("li")} }))`);
    assert.ok(side.length > 0, "sidebar outcome rows");
    assert.ok(side.every((r) => r.tall && J(r.copy) === J(HIDDEN)), `sidebar outcome rows: ${J(side)}`);
    await app.run(`__pill.go({ project: ${J(project)}, screen: { kind: "none" } })`);
    // The project page's outcome rows: as the sidebar's.
    await app.until(`document.querySelectorAll('.main .gl-ro.cpw').length > 0`, 15_000);
    const pageFits = await app.run(`[...document.querySelectorAll('.main .gl-ro.cpw')].map((li) => ({ tall: li.getBoundingClientRect().height >= 43.5, copy: ${hiddenCopy("li")} }))`);
    assert.ok(pageFits.length > 0 && pageFits.every((r) => r.tall && J(r.copy) === J(HIDDEN)), `project rows: ${J(pageFits)}`);

    // An outcome with its task open, narrow: the header shows the task's title, so its copy is the task's.
    await app.run(`__pill.go({ project: ${J(project)}, screen: { kind: "outcome", id: ${J(outcome.id)}, item: ${J(item)} } })`);
    await app.until(`!!document.querySelector('.main .lh')`, 15_000);
    const narrow = await app.run(`(() => { const d = (s) => getComputedStyle(document.querySelector(s)).display; return { main: document.querySelector('.main').getBoundingClientRect().width, task: d('.main .lh > .tbc'), outcome: d('.main .lh > .tac'), title: getComputedStyle(document.querySelector('.main .lh .tb')).display }; })()`);
    assert.ok(narrow.main < 600, `the main pane is narrow here: ${J(narrow)}`);
    assert.notEqual(narrow.task, "none", J(narrow));
    assert.equal(narrow.outcome, "none", J(narrow));
    assert.notEqual(narrow.title, "none", "the header shows the task's title");
    await clickCopy(app, ".main .lh > .tbc", item, "Task ID copied");
  } finally {
    await app.close();
  }
});

// ------------------------------------------------------------------ the sidebar's Outcomes: Copy ID beside the rank

const LONG = "Ship the sidebar's outcome rows so a long title wraps onto a second line and never runs under Copy ID or the rank";
const LONG_SETTLED = "A settled outcome whose long title wraps onto a second line and stops short of its Copy ID";

/**
 * The lean seed's project with more outcomes: one whose title wraps, every third one after it too, and two settled (one
 * that wraps); `open` open ones in all. Returns the project.
 */
function seedOutcomes(app, open) {
  const base = rows(app.hub, "outcome").find((o) => o.title === "Companion app v1" && !o.parent);
  assert.ok(base, "the lean seed's outcome");
  const project = base.project;
  const create = (title) => {
    const r = cmd(app.hub, "outcome.create", { project, title });
    assert.ok(r.ok !== false && !r.error, `outcome.create: ${J(r).slice(0, 300)}`);
  };
  for (const title of [LONG_SETTLED, "A short settled one"]) {
    create(title);
    const o = rows(app.hub, "outcome").find((x) => x.title === title);
    const r = cmd(app.hub, "outcome.close", { outcome: o.id });
    assert.ok(r.ok !== false && !r.error, `outcome.close: ${J(r).slice(0, 300)}`);
  }
  create(LONG);
  more(app, project, open);
  return project;
}
/** Open outcomes up to `open` in the project, each a name of a real length. */
function more(app, project, open) {
  const have = rows(app.hub, "outcome").filter((o) => o.project === project && !o.parent && o.state === "open").length;
  for (let i = have + 1; i <= open; i++) cmd(app.hub, "outcome.create", { project, title: i % 3 ? `Outcome ${i}: a name of a real length` : `Outcome ${i}: ${LONG}` });
}
/** Every open outcome drawn (Show more until none is left), and Settled open. */
async function showAll(app, open) {
  await app.until(`document.querySelectorAll('.col ol.ord > li.og.cpw').length > 0`, 15_000);
  for (let i = 0; i < 12; i++) {
    const n = await app.run(`document.querySelectorAll('.col ol.ord > li.og.cpw').length`);
    if (n >= open) break;
    // Show more is pressed inside the wait: the outcomes just made reach the list over sync, and Show more is drawn
    // only once more than a page is held, so a press before then finds no button and would never be made again.
    await app.until(`(() => { if (document.querySelectorAll('.col ol.ord > li.og.cpw').length > ${n}) return true; document.querySelector('.col ol.ord > li.og-pg > .row[data-more-toggle=expand]')?.click(); return false; })()`, 15_000);
  }
  await app.run(`(document.querySelector('.col div.tfl > h4.cl > .fh[aria-expanded=false]')?.click(), true)`);
  await app.until(`document.querySelectorAll('.col div.tfl li.cpw').length >= 2`, 10_000);
  await app.until(`document.querySelectorAll('.col ol.ord > li.og.cpw').length >= ${open}`, 10_000);
}
/**
 * The sidebar's outcome rows as drawn: each one's box, its copy's, its rank's, and its title's words: how far right they
 * reach, how many lines are shown (a title past two lines is cut there, its hidden lines left out), the first line's box
 * and the last shown line's bottom.
 */
const outcomeShape = `(() => {
  const box = (e) => { const r = e.getBoundingClientRect(); return { l: r.left, r: r.right, t: r.top, b: r.bottom, w: r.width, h: r.height }; };
  const ink = (el) => {
    const g = document.createRange(); g.selectNodeContents(el);
    const shown = el.getBoundingClientRect();
    const rs = [...g.getClientRects()].filter((x) => x.width > 0 && x.top < shown.bottom - 1);
    const first = Math.min(...rs.map((x) => x.top));
    const l1 = rs.filter((x) => x.top < first + 1);
    return {
      l: Math.min(...rs.map((x) => x.left)),
      r: Math.max(...rs.map((x) => x.right)),
      lines: new Set(rs.map((x) => Math.round(x.top))).size,
      l1: { t: Math.min(...l1.map((x) => x.top)), b: Math.max(...l1.map((x) => x.bottom)) },
      lastB: Math.max(...rs.map((x) => x.bottom)),
    };
  };
  // The list's --rank is worked out from its other custom properties (a calc() a custom property keeps unresolved), so
  // it is measured as a length on a probe, not read as a number; unset, it is missing (NaN).
  const roomOf = (list) => {
    if (!getComputedStyle(list).getPropertyValue('--rank').trim()) return NaN;
    const p = document.createElement('i');
    p.style.cssText = 'position:absolute;visibility:hidden;width:var(--rank)';
    list.append(p);
    const w = parseFloat(getComputedStyle(p).width);
    p.remove();
    return w;
  };
  const row = (li) => {
    const t = li.querySelector(':scope > .row .one'), c = li.querySelector(':scope > .cpr'), g = li.querySelector(':scope > .ogh');
    const r = li.querySelector(':scope > .row'), list = li.closest('ol.ord'), tag = li.querySelector(':scope > .og-tag');
    return {
      name: t.textContent.trim().slice(0, 32), li: box(li), cpr: box(c), seen: getComputedStyle(c).opacity, shown: getComputedStyle(c).display !== 'none',
      ogh: g ? box(g) : null, rank: g ? g.textContent.trim() : null, tag: tag ? box(tag) : null, text: ink(t),
      pad: parseFloat(getComputedStyle(r).paddingRight), room: list ? roomOf(list) : null,
    };
  };
  const drawn = (li) => li.getBoundingClientRect().height > 0;
  return {
    digits: document.querySelector('.col ol.ord')?.dataset.digits ?? null,
    phone: !!document.querySelector('.app.r27.phn'),
    rtl: getComputedStyle(document.querySelector('.col ol.ord') ?? document.body).direction === 'rtl',
    open: [...document.querySelectorAll('.col ol.ord > li.og.cpw')].filter(drawn).map(row),
    settled: [...document.querySelectorAll('.col div.tfl li.cpw')].filter(drawn).map(row),
    width: innerWidth,
  };
})()`;
/**
 * What is wrong with each row with a mouse, by the rules: the copy is hidden at rest (`rest`), 24 to 26px wide and 28px
 * tall; an open row's copy ends 3.5 to 6px before its rank's (or "Later"'s) start, a control of its own and never
 * touching the rank, on its line (their middles within 1px), and both on the title's first line
 * (within 1.5px of its middle), inside its row and the window; the title's words stop before the rank; a settled row's
 * copy ends 8px from its row's end, where a thread's actions do; a wrapped title's lines sit inside its row, never squeezed against its edges
 * (4px or more clear). All by the words' direction: right to left (`shape.rtl`) the row's end, the rank and its copy
 * stand mirrored on the left.
 */
function faults(shape, rest = true) {
  const bad = [];
  const mid = (b) => (b.t + b.b) / 2;
  const common = (o, why) => {
    if (o.text.lines >= 2 && (o.text.l1.t < o.li.t + 4 || o.text.lastB > o.li.b - 4)) why.push("wrapped title squeezed in its row");
    if (!o.shown || o.cpr.w < 23.5 || o.cpr.w > 26.5 || Math.abs(o.cpr.h - 28) > 0.5) why.push("copy not 24-26 by 28");
    if (o.cpr.t < o.li.t - 0.5 || o.cpr.b > o.li.b + 0.5) why.push("copy outside its row");
    if (Math.abs(mid(o.cpr) - mid(o.text.l1)) > 1.5) why.push("copy off the title's first line");
    if (rest && o.seen !== "0") why.push("copy shown at rest");
  };
  for (const o of shape.open) {
    const why = [];
    common(o, why);
    const end = o.ogh ?? o.tag;
    if (!end) why.push("no rank or Later");
    else {
      // How far the copy ends before the rank's start, in the words' direction (its left right to left).
      const gap = shape.rtl ? o.cpr.l - end.r : end.l - o.cpr.r;
      if (gap < -0.5) why.push("copy over the rank");
      else if (gap < 3.5) why.push("copy against the rank");
      if (gap > 6) why.push("copy far from the rank");
      if (shape.rtl ? o.text.l < end.r - 0.5 : o.text.r > end.l + 0.5) why.push("title under the rank");
      if (Math.abs(mid(o.cpr) - mid(end)) > 1) why.push("copy off the rank's line");
      if (Math.abs(mid(end) - mid(o.text.l1)) > 1.5) why.push("rank off the title's first line");
      if (end.r > shape.width + 0.5 || end.l < -0.5) why.push("rank off the window");
    }
    if (why.length) bad.push({ ...o, why });
  }
  for (const o of shape.settled) {
    const why = [];
    common(o, why);
    const off = shape.rtl ? o.cpr.l - o.li.l : o.li.r - o.cpr.r;
    if (Math.abs(off - 8) > 0.5) why.push("copy not where a thread's actions end");
    if (why.length) bad.push({ ...o, why });
  }
  return bad;
}
/**
 * What is wrong with each row where a row has no copy of its own: a phone (`.phn`, a finger or a mouse) and an iPad by
 * touch (the header and More copy instead): its copy is hidden (no box, no paint, no target); an open row's title stops
 * before its rank (or its "Later") and its row keeps only the rank's room at its end (never the rank's and a copy's); the rank stands on
 * the title's first line, a 44px target; a wrapped row grows to hold its lines (60px or more), never squeezed; a settled
 * row keeps the rows' own (16px; the phone's 8).
 */
function noCopyFaults(shape) {
  const bad = [];
  const mid = (b) => (b.t + b.b) / 2;
  const common = (o, why) => {
    if (o.shown || o.cpr.w !== 0 || o.cpr.h !== 0) why.push("a row's own copy");
    if (o.text.lines >= 2 && o.li.h < 60) why.push("wrapped row not grown");
    if (o.text.lines >= 2 && (o.text.l1.t < o.li.t + 4 || o.text.lastB > o.li.b - 4)) why.push("wrapped title squeezed in its row");
  };
  for (const o of shape.open) {
    const why = [];
    common(o, why);
    const end = o.ogh ?? o.tag;
    if (o.text.r > end.l + 0.5) why.push("title under the rank");
    if (end.h < 43.5) why.push("rank not a 44px target");
    if (Math.abs(mid(end) - mid(o.text.l1)) > 1.5) why.push("rank off the title's first line");
    if (end.r > shape.width + 0.5) why.push("rank off the window");
    if (!Number.isFinite(o.room)) why.push("missing --rank");
    else if (Math.abs(o.pad - o.room) > 0.5) why.push("the row keeps more than its rank's room");
    if (why.length) bad.push({ ...o, why });
  }
  for (const o of shape.settled) {
    const why = [];
    common(o, why);
    if (o.text.r > o.li.r + 0.5) why.push("title outside its row");
    if (Math.abs(o.pad - (shape.phone ? 8 : 16)) > 0.5) why.push("a settled row keeps room for a copy");
    if (why.length) bad.push({ ...o, why });
  }
  return bad;
}
/** The shape's rows hold what the test needs: this rank width, a title that wraps, Settled open with a title that wraps. */
function holds(shape, digits, at) {
  assert.equal(shape.digits, digits, `${at}: ranks of ${digits} digit(s)`);
  assert.ok(shape.open.some((o) => o.text.lines >= 2), `${at}: an outcome's title wraps: ${J(shape.open.map((o) => [o.name, o.text.lines]))}`);
  assert.ok(shape.settled.length >= 2, `${at}: Settled is open`);
  assert.ok(shape.settled.some((o) => o.text.lines >= 2), `${at}: a settled title wraps: ${J(shape.settled.map((o) => [o.name, o.text.lines]))}`);
  const widest = shape.open.reduce((w, o) => Math.max(w, o.rank?.length ?? 0), 0);
  assert.equal(widest, Number(digits) + 1, `${at}: a rank of ${digits} digit(s) is drawn`);
}

test("the sidebar's Outcomes on a phone by touch: no row copy, the title keeps only the rank's room, at 1, 2 and 3 digits, Settled too", async (t) => {
  const app = await openApp({ width: 390, height: 844, signal: t.signal });
  try {
    await app.send("Emulation.setDeviceMetricsOverride", { width: 390, height: 844, deviceScaleFactor: 2, mobile: true });
    await byTouch(app);
    const project = seedOutcomes(app, 6);
    await app.run(`__pill.go({ project: ${J(project)}, screen: { kind: "none" } })`);
    for (const [open, digits] of [[6, "1"], [14, "2"], [104, "3"]]) {
      more(app, project, open);
      await showAll(app, open);
      const shape = await app.run(outcomeShape);
      const at = `phone, ${digits} digit(s)`;
      assert.equal(shape.phone, true, `${at}: the phone's frame`);
      holds(shape, digits, at);
      const bad = noCopyFaults(shape);
      assert.deepEqual(bad, [], `${at}: ${J(bad.slice(0, 3))}`);
    }
  } finally {
    await app.close();
  }
});

test("the sidebar's Outcomes at phone width with a mouse: no row copy, on hover or focus either", async (t) => {
  const app = await openApp({ width: 390, height: 844, hover: true, signal: t.signal });
  try {
    assert.equal(await app.run(`matchMedia('(any-hover: hover) and (pointer: fine)').matches`), true, "a mouse");
    const project = seedOutcomes(app, 14);
    await app.run(`__pill.go({ project: ${J(project)}, screen: { kind: "none" } })`);
    await showAll(app, 14);
    const shape = await app.run(outcomeShape);
    assert.equal(shape.phone, true, "the phone's frame");
    holds(shape, "2", "narrow mouse");
    assert.deepEqual(noCopyFaults(shape), [], J(noCopyFaults(shape).slice(0, 3)));
    // A wrapped title's row under the pointer: still no copy, the title still clear of the rank.
    const tall = shape.open.findIndex((o) => o.text.lines >= 2);
    const sel = `document.querySelectorAll('.col ol.ord > li.og.cpw')[${tall}]`;
    await app.run(`((${sel}).scrollIntoView({ block: 'center' }), true)`);
    const b = await app.run(box(`(${sel}).querySelector(':scope > .row')`));
    await app.send("Input.dispatchMouseEvent", { type: "mouseMoved", x: b.left + 40, y: b.top + b.height / 2 });
    await app.until(`(${sel}).matches(':hover')`, 5_000);
    const hovered = (await app.run(outcomeShape)).open[tall];
    assert.deepEqual(noCopyFaults({ ...shape, open: [hovered], settled: [] }), [], `hovered: ${J(hovered)}`);
    await app.send("Input.dispatchMouseEvent", { type: "mouseMoved", x: 5, y: 5 });
    // Keyboard focus on the row: still no copy (display:none keeps every row's copy out of the Tab order).
    await app.run(`(document.querySelector('.col ol.ord > li.og.cpw > .row').focus(), true)`);
    await app.until(`document.activeElement === document.querySelector('.col ol.ord > li.og.cpw > .row')`, 5_000);
    const first = (await app.run(outcomeShape)).open[0];
    assert.deepEqual(noCopyFaults({ ...shape, open: [first], settled: [] }), [], `focused: ${J(first)}`);
    assert.equal(await app.run(`[...document.querySelectorAll('.col .cpw > .cpr')].filter((c) => c.checkVisibility()).length`), 0, "no row copy can be reached");
  } finally {
    await app.close();
  }
});

/**
 * A header copy where a finger meets it: shown, and a 44px target (its own box or the `::before` round it, copy-id.css).
 */
const headTarget = (sel) => `(() => {
  const c = document.querySelector(${J(sel)}); if (!c) return null;
  const b = c.getBoundingClientRect(), hit = getComputedStyle(c, '::before');
  return { visible: c.checkVisibility(), target: Math.max(parseFloat(hit.width) || 0, b.width) >= 44 && Math.max(parseFloat(hit.height) || 0, b.height) >= 44 };
})()`;

test("the sidebar's Outcomes on an iPad by touch, held both ways: no row copy, the title keeps only its rank's room, at 1, 2 and 3 digits; the Outcome's header copies", async (t) => {
  for (const [width, height] of [[834, 1194], [1366, 1024]]) {
    const app = await openApp({ width, height, signal: t.signal });
    try {
      await byTouch(app);
      await app.run(stub());
      const project = seedOutcomes(app, 6);
      await app.run(`__pill.go({ project: ${J(project)}, screen: { kind: "none" } })`);
      for (const [open, digits] of [[6, "1"], [14, "2"], [104, "3"]]) {
        more(app, project, open);
        await showAll(app, open);
        const shape = await app.run(outcomeShape);
        const at = `iPad ${width}x${height}, ${digits} digit(s)`;
        assert.equal(shape.phone, false, `${at}: the sidebar's frame`);
        holds(shape, digits, at);
        const bad = noCopyFaults(shape);
        assert.deepEqual(bad, [], `${at}: ${J(bad.slice(0, 3))}`);
        assert.ok(shape.open.every((o) => o.li.h >= 43.5) && shape.settled.every((o) => o.li.h >= 43.5), `${at}: rows 44px or more`);
        assert.equal(await app.run(`[...document.querySelectorAll('.col .cpw > .cpr')].filter((c) => c.checkVisibility()).length`), 0, `${at}: no row copy can be reached`);
      }
      // The Outcome's own page copies its ID: the header's copy, a 44px target, and its More.
      const outcome = rows(app.hub, "outcome").find((o) => o.title === "Companion app v1" && !o.parent);
      await app.run(`__pill.go({ project: ${J(outcome.project)}, screen: { kind: "outcome", id: ${J(outcome.id)} } })`);
      await app.until(`document.querySelector('.main .mh h1')?.textContent === 'Companion app v1'`, 15_000);
      assert.deepEqual(await app.run(headTarget(".main .mh > .cpi")), { visible: true, target: true }, `iPad ${width}x${height}: the header's copy`);
      await clickCopy(app, ".main .mh > .cpi", outcome.id, "Outcome ID copied");
      await app.run(`window.__copied = []`);
      assert.equal(await pick(app, ".main .mh .omb", "Copy outcome ID"), true);
      await app.until(`${copied}.length === 1`);
      assert.deepEqual(await app.run(copied), [outcome.id]);
    } finally {
      await app.close();
    }
  }
});

/** An iPad with a Magic Keyboard's trackpad: a finger first (hover 1, coarse 2), a pointer that hovers besides (2, 2|4). */
const TRACKPAD = "--blink-settings=primaryHoverType=1,availableHoverTypes=2,primaryPointerType=2,availablePointerTypes=6";

/** A row's copy, shown (`"1"`) or not (`"0"`), once its fade has ended. */
const seenOf = (li) => `getComputedStyle((${li}).querySelector(':scope > .cpr')).opacity`;

test("the sidebar's Outcomes on a desktop: Copy ID only on hover, keyboard focus or its tick, 4px beside the rank on its line (keyboard focus draws no ring), at 1, 2 and 3 digits, Later and Settled, either direction", async (t) => {
  const app = await openApp({ width: 1440, height: 900, hover: true, signal: t.signal });
  const away = () => app.send("Input.dispatchMouseEvent", { type: "mouseMoved", x: 1400, y: 880 });
  const hover = async (sel) => {
    await app.run(`((${sel}).scrollIntoView({ block: 'center' }), true)`);
    const b = await app.run(box(`(${sel}).querySelector(':scope > .row')`));
    await app.send("Input.dispatchMouseEvent", { type: "mouseMoved", x: b.left + 40, y: b.top + b.height / 2 });
    await app.until(`${seenOf(sel)} === '1'`, 5_000);
  };
  const tab = async (back = false) => {
    const k = { key: "Tab", code: "Tab", windowsVirtualKeyCode: 9, modifiers: back ? 8 : 0 };
    await app.send("Input.dispatchKeyEvent", { type: "keyDown", ...k });
    await app.send("Input.dispatchKeyEvent", { type: "keyUp", ...k });
  };
  try {
    assert.equal(await app.run(`matchMedia('(hover: hover) and (pointer: fine)').matches`), true, "a mouse");
    await app.run(stub());
    const project = seedOutcomes(app, 6);
    await app.run(`__pill.go({ project: ${J(project)}, screen: { kind: "none" } })`);
    for (const [open, digits] of [[6, "1"], [14, "2"], [104, "3"]]) {
      more(app, project, open);
      await showAll(app, open);
      const at = `desktop, ${digits} digit(s)`;
      const shape = await app.run(outcomeShape);
      holds(shape, digits, at);
      // Every rank's width drawn in the list: #1 in a list of a hundred keeps its copy as close as #100's.
      assert.deepEqual([...new Set(shape.open.filter((o) => o.ogh).map((o) => String(o.rank.length - 1)))].sort(), ["1", "2", "3"].slice(0, Number(digits)), `${at}: rows of every rank width`);
      const bad = faults(shape);
      assert.deepEqual(bad, [], `${at}: ${J(bad.slice(0, 3))}`);
      // Under the pointer, a wrapped title's row and #1: its copy shows, snug beside the rank on the first line.
      const tall = shape.open.findIndex((o) => o.text.lines >= 2);
      for (const i of new Set([tall, 0])) {
        const sel = `document.querySelectorAll('.col ol.ord > li.og.cpw')[${i}]`;
        await hover(sel);
        const hovered = (await app.run(outcomeShape)).open[i];
        assert.deepEqual(faults({ ...shape, open: [hovered], settled: [] }, false), [], `${at}, hovered #${i + 1}: ${J(hovered)}`);
        assert.ok(hovered.cpr.t - hovered.li.t <= 4, `${at}: on the first line: ${J(hovered)}`);
        await away();
        await app.until(`${seenOf(sel)} === '0'`, 5_000);
      }
    }

    // #1 of a hundred: clicked open with the mouse and the pointer gone, its copy goes too, and focus given it after a
    // mouse's press holds none either (never `:focus-within`); Tab into the row, keyboard focus, and it is back.
    const first = `document.querySelectorAll('.col ol.ord > li.og.cpw')[0]`;
    await app.run(`((${first}).scrollIntoView({ block: 'center' }), true)`);
    await realClick(app, ".col ol.ord > li.og.cpw > .row");
    await app.until(`location.hash.includes('/o/')`, 10_000);
    await away();
    await app.until(`${seenOf(first)} === '0'`, 5_000);
    await app.run(`((${first}).querySelector(':scope > .ogh').focus(), true)`);
    await new Promise((r) => setTimeout(r, 300));
    assert.equal(await app.run(`document.activeElement === (${first}).querySelector(':scope > .ogh')`), true, "the rank holds focus");
    assert.equal(await app.run(seenOf(first)), "0", "a mouse's focus in the row never shows its copy");
    await tab();
    await app.until(`document.activeElement === (${first}).querySelector(':scope > .row')`, 5_000);
    await app.until(`${seenOf(first)} === '1'`, 5_000);
    // Shift+Tab back to the rank: keyboard focus (no ring, app-wide: no-focus-outline.css; the rank brightens) shows the
    // copy, 4px before the rank's box, never touching it.
    await tab(true);
    await app.until(`document.activeElement === (${first}).querySelector(':scope > .ogh')`, 5_000);
    await app.until(`${seenOf(first)} === '1'`, 5_000);
    const ring = await app.run(`(() => { const g = (${first}).querySelector(':scope > .ogh'), cs = getComputedStyle(g); return { visible: g.matches(':focus-visible'), style: cs.outlineStyle }; })()`);
    assert.deepEqual(ring, { visible: true, style: "none" }, "keyboard focus on the rank, drawn with no ring");
    const focused = (await app.run(outcomeShape)).open[0];
    assert.deepEqual(faults({ open: [focused], settled: [], width: 1440, rtl: false }, false), [], `keyboard focus on the rank: ${J(focused)}`);
    const gap = focused.ogh.l - focused.cpr.r;
    assert.ok(gap >= 3.5 && gap <= 6, `the copy ${gap}px before the focused rank: ${J(focused)}`);
    await tab();
    await app.until(`document.activeElement === (${first}).querySelector(':scope > .row')`, 5_000);
    await tab();
    await app.until(`document.activeElement === (${first}).querySelector(':scope > .cpr')`, 5_000);
    assert.equal(await app.run(seenOf(first)), "1", "the copy, focused by Tab");
    await app.run(`(document.activeElement.blur(), true)`);
    await app.until(`${seenOf(first)} === '0'`, 5_000);

    // Clicked, the copy copies its outcome's ID: it never opens the row or moves the rank, and its tick holds it shown.
    await app.run(`__pill.go({ project: ${J(project)}, screen: { kind: "none" } })`);
    await app.until(`!location.hash.includes('/o/')`, 10_000);
    const firstId = await app.run(`(${first}).querySelector(':scope > .ogh').dataset.id`);
    await hover(first);
    const rank = await app.run(`(${first}).querySelector(':scope > .ogh').getBoundingClientRect().left`);
    await app.run(`window.__copied = []`);
    await app.run(`((${first}).querySelector(':scope > .cpr').setAttribute('data-test-copy', ''), true)`);
    await holdTicks(app);
    await realClick(app, "[data-test-copy]");
    await app.until(`${copied}.length === 1`);
    assert.deepEqual(await app.run(copied), [firstId]);
    assert.equal(await app.run(`location.hash.includes('/o/')`), false, "the row did not open");
    assert.equal(await app.run(`(${first}).querySelector(':scope > .ogh').getBoundingClientRect().left`), rank, "the rank stays where it was");
    await away();
    assert.equal(await app.run(`(${first}).querySelector(':scope > .cpr').dataset.copied`), "true", "the tick");
    assert.equal(await app.run(seenOf(first)), "1", "its tick holds it shown");
    await holdTicks(app, false);
    await app.until(`${seenOf(first)} === '0'`, 5_000);

    // A settled outcome: its copy at the row's end, on hover only; clicked, it copies and opens nothing.
    const settled = `document.querySelectorAll('.col div.tfl li.cpw')[0]`;
    await hover(settled);
    await app.run(`window.__copied = []; ((${settled}).querySelector(':scope > .cpr').click(), true)`);
    await app.until(`${copied}.length === 1`);
    assert.equal(await app.run(`location.hash.includes('/o/')`), false, "the settled row did not open");
    await away();

    // A Later outcome: its copy 2px before "Later" whatever the list's ranks, on hover only.
    const later = rows(app.hub, "outcome").find((o) => o.project === project && !o.parent && o.state === "open" && o.title.startsWith("Outcome 7:"));
    assert.ok(later, "an outcome to move to Later");
    cmd(app.hub, "outcome.park", { outcome: later.id, wake: Date.now() + 7 * 24 * 3600_000 });
    const sideLater = `[...document.querySelectorAll('.col ol.ord > li.og-later.cpw')].find((li) => li.querySelector(':scope > .ogh') === null && li.querySelector('.row .one')?.textContent === ${J(later.title)})`;
    await app.until(`(() => { if (${sideLater}) return true; document.querySelector('.col ol.ord > li.og-pg > .row[data-more-toggle=expand]')?.click(); return false; })()`, 15_000);
    const shape = await app.run(outcomeShape);
    const laterRows = shape.open.filter((o) => o.tag);
    assert.ok(laterRows.length >= 1 && shape.digits === "3", `Later in a list of a hundred: ${J(laterRows)}`);
    assert.deepEqual(faults({ ...shape, open: laterRows, settled: [] }), [], `Later at rest: ${J(laterRows)}`);
    await hover(sideLater);
    const i = await app.run(`[...document.querySelectorAll('.col ol.ord > li.og.cpw')].filter((li) => li.getBoundingClientRect().height > 0).indexOf(${sideLater})`);
    const hovered = (await app.run(outcomeShape)).open[i];
    assert.deepEqual(faults({ ...shape, open: [hovered], settled: [] }, false), [], `Later hovered: ${J(hovered)}`);
    await app.run(`window.__copied = []; ((${sideLater}).querySelector(':scope > .cpr').click(), true)`);
    await app.until(`${copied}.length === 1`);
    assert.deepEqual(await app.run(copied), [later.id]);
    assert.equal(await app.run(`location.hash.includes('/o/')`), false, "the Later row did not open");
    assert.equal(await app.run(nested), 0, "no button inside a button");
    await away();
    await app.until(`${seenOf(sideLater)} === '0'`, 5_000);

    // Right to left (`dir="rtl"` on the page): the rank and "Later" on the row's left end, each copy 4px before them in
    // the words' direction (on their right), on their line, clear of the rank and the title, hidden at rest; a settled
    // copy at its row's left end. Hovered, #1 and the Later row show theirs in the same place.
    await app.run(`(document.documentElement.dir = 'rtl', true)`);
    await app.until(`getComputedStyle(document.querySelector('.col ol.ord')).direction === 'rtl'`, 5_000);
    const rtl = await app.run(outcomeShape);
    assert.equal(rtl.rtl, true, "the list runs right to left");
    const firstRtl = rtl.open[0];
    assert.ok(firstRtl.ogh.r < firstRtl.li.l + firstRtl.li.w / 2 && firstRtl.cpr.l > firstRtl.ogh.r, `right to left, the rank on the left and its copy on its right: ${J(firstRtl)}`);
    const badRtl = faults(rtl);
    assert.deepEqual(badRtl, [], `right to left at rest: ${J(badRtl.slice(0, 3))}`);
    for (const [sel, which] of [[first, "#1"], [sideLater, "Later"]]) {
      await hover(sel);
      const n = await app.run(`[...document.querySelectorAll('.col ol.ord > li.og.cpw')].filter((li) => li.getBoundingClientRect().height > 0).indexOf(${sel})`);
      const h = (await app.run(outcomeShape)).open[n];
      assert.deepEqual(faults({ ...rtl, open: [h], settled: [] }, false), [], `right to left, ${which} hovered: ${J(h)}`);
      await away();
      await app.until(`${seenOf(sel)} === '0'`, 5_000);
    }
    await app.run(`(document.documentElement.removeAttribute('dir'), true)`);
  } finally {
    await app.close();
  }
});

test("the sidebar's Outcomes on an iPad with a Magic Keyboard (a coarse pointer and a trackpad that hovers): Copy ID only on hover, on the 44px row's first line, 4px beside the rank, no room kept; one tap or click opens a row", async (t) => {
  // iPadOS with a trackpad: its main pointer a finger (`pointer:coarse`, `hover:none`), and one that hovers besides.
  // Headless Chrome takes its pointers from Blink's settings, not media emulation (header-drag-grip-shots.mjs).
  const app = await openApp({ width: 1366, height: 1024, chrome: [TRACKPAD], signal: t.signal });
  try {
    assert.equal(await app.run(`matchMedia('(pointer: coarse) and (hover: none) and (any-hover: hover)').matches`), true, "an iPad with a trackpad");
    await app.run(stub());
    const project = seedOutcomes(app, 6);
    await app.run(`__pill.go({ project: ${J(project)}, screen: { kind: "none" } })`);
    const mid = (b) => (b.t + b.b) / 2;
    for (const [open, digits] of [[6, "1"], [14, "2"], [104, "3"]]) {
      more(app, project, open);
      await showAll(app, open);
      const at = `iPad + trackpad, ${digits} digit(s)`;
      const shape = await app.run(outcomeShape);
      assert.equal(shape.phone, false, `${at}: the sidebar's frame`);
      holds(shape, digits, at);
      const bad = faults(shape);
      assert.deepEqual(bad, [], `${at}: ${J(bad.slice(0, 3))}`);
      // The finger's rows (44px, the rank a 44px target), and no room kept for the copy: the rank's alone, a settled
      // row the rows' own 16px.
      const room = [...shape.open.filter((o) => Math.abs(o.pad - o.room) > 0.5 || o.li.h < 43.5 || (o.ogh ?? o.tag).h < 43.5), ...shape.settled.filter((o) => Math.abs(o.pad - 16) > 0.5 || o.li.h < 43.5)];
      assert.deepEqual(room, [], `${at}: 44px rows keeping no copy's room: ${J(room.slice(0, 3))}`);
      // Under the trackpad, #1 and a wrapped title's row: the copy on the first line's middle (22px), beside the rank.
      const tall = shape.open.findIndex((o) => o.text.lines >= 2);
      for (const i of new Set([0, tall])) {
        const sel = `document.querySelectorAll('.col ol.ord > li.og.cpw')[${i}]`;
        await app.run(`((${sel}).scrollIntoView({ block: 'center' }), true)`);
        const b = await app.run(box(`(${sel}).querySelector(':scope > .row')`));
        await app.send("Input.dispatchMouseEvent", { type: "mouseMoved", x: b.left + 40, y: b.top + b.height / 2 });
        await app.until(`${seenOf(sel)} === '1'`, 5_000);
        const hovered = (await app.run(outcomeShape)).open[i];
        assert.deepEqual(faults({ ...shape, open: [hovered], settled: [] }, false), [], `${at}, hovered #${i + 1}: ${J(hovered)}`);
        assert.ok(Math.abs(mid(hovered.cpr) - hovered.li.t - 22) <= 1, `${at}: on the 44px row's first line: ${J(hovered)}`);
        await app.send("Input.dispatchMouseEvent", { type: "mouseMoved", x: 1340, y: 1000 });
        await app.until(`${seenOf(sel)} === '0'`, 5_000);
      }
    }
    // A settled row under the trackpad: its copy at the row's end, on its first line; clicked, it copies.
    const settled = `document.querySelectorAll('.col div.tfl li.cpw')[0]`;
    await app.run(`((${settled}).scrollIntoView({ block: 'center' }), true)`);
    const b = await app.run(box(`(${settled}).querySelector(':scope > .row')`));
    await app.send("Input.dispatchMouseEvent", { type: "mouseMoved", x: b.left + 40, y: b.top + b.height / 2 });
    await app.until(`${seenOf(settled)} === '1'`, 5_000);
    const s = (await app.run(outcomeShape)).settled[0];
    assert.deepEqual(faults({ open: [], settled: [s], width: 1366 }, false), [], `settled hovered: ${J(s)}`);
    await app.run(`window.__copied = []; ((${settled}).querySelector(':scope > .cpr').click(), true)`);
    await app.until(`${copied}.length === 1`);
    assert.equal(await app.run(`location.hash.includes('/o/')`), false, "the settled row did not open");

    // One press opens an outcome, never a first one that only shows its copy (a hover trap): the trackpad's click from
    // elsewhere, and a finger's tap, each on a row's words with nothing hovered before it. Its copy shows by opacity
    // alone, so the row's box never moves under the press.
    const row2 = `document.querySelectorAll('.col ol.ord > li.og.cpw')[1]`;
    for (const how of ["trackpad click", "finger tap"]) {
      await app.run(`__pill.go({ project: ${J(project)}, screen: { kind: "none" } })`);
      await app.until(`!location.hash.includes('/o/')`, 10_000);
      await app.send("Input.dispatchMouseEvent", { type: "mouseMoved", x: 1340, y: 1000 });
      await app.run(`((${row2}).scrollIntoView({ block: 'center' }), true)`);
      await app.until(`${seenOf(row2)} === '0'`, 5_000);
      const id = await app.run(`(${row2}).querySelector(':scope > .ogh').dataset.id`);
      const before = await app.run(box(`(${row2}).querySelector(':scope > .row')`));
      const x = before.left + 40;
      const y = before.top + before.height / 2;
      if (how === "trackpad click") {
        await app.send("Input.dispatchMouseEvent", { type: "mouseMoved", x, y });
        await app.send("Input.dispatchMouseEvent", { type: "mousePressed", x, y, button: "left", clickCount: 1 });
        await app.send("Input.dispatchMouseEvent", { type: "mouseReleased", x, y, button: "left", clickCount: 1 });
      } else {
        await app.send("Input.dispatchTouchEvent", { type: "touchStart", touchPoints: [{ x, y, id: 1 }] });
        await app.send("Input.dispatchTouchEvent", { type: "touchEnd", touchPoints: [] });
      }
      await app.until(`location.hash.includes('/o/' + ${J(id)}) || location.hash.includes('/o/' + encodeURIComponent(${J(id)}))`, 5_000);
      const after = await app.run(box(`(${row2}).querySelector(':scope > .row')`));
      assert.deepEqual([after.left, after.width, after.height], [before.left, before.width, before.height], `${how}: the row's box held still`);
      assert.equal(await app.run(`matchMedia('(pointer: coarse) and (hover: none) and (any-hover: hover)').matches`), true, `${how}: still an iPad with a trackpad`);
    }
  } finally {
    await app.close();
  }
});

test("the queue by touch on a phone and an iPad: two-line rows stay 52px, the counts line up with the times; a copy in its row on an iPad, none on a phone", async (t) => {
  for (const [width, height] of [[390, 844], [834, 1112]]) {
    const app = await openApp({ width, height, rich: true, signal: t.signal });
    try {
      if (width <= 600) await app.send("Emulation.setDeviceMetricsOverride", { width, height, deviceScaleFactor: 2, mobile: true });
      await app.send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 5 });
      assert.equal(await app.run(`matchMedia('(any-hover: none), (pointer: coarse)').matches`), true, "the page is a touch screen");
      const lead = rows(app.hub, "thread").find((t) => t.title === "Companion app v1 plan");
      await app.run(`__pill.go({ project: ${J(lead.project)}, screen: { kind: "queue" } })`);
      await app.until(`document.querySelectorAll('.main .qe.rn.cpw > .cpr').length > 0`, 20_000);
      await app.run(`document.querySelectorAll('.main .qh[aria-expanded=false]').forEach((b) => b.click())`);
      await app.until(`document.querySelectorAll('.main .qe:not(.rn).cpw > .cpr').length > 0`, 10_000);
      const q = await app.run(queueShape);
      const at = `${width}px: ${J(q)}`;
      assert.ok(q.width < 520, `the queue is in its two-line layout here: ${at}`);
      assert.ok(q.heights.length > 0 && q.heights.every((h) => h >= 51.5), `two-line rows stay 52px: ${at}`);
      assert.ok(q.counts.length > 0 && q.counts.every((d) => d <= 1), `the heading's count lines up with the times: ${at}`);
      // The group headings: a 44px target at least (via r5a-work.css --tap:44px), and a two-line one (a kind under
      // its name) keeps its 52px.
      const heads = await app.run(queueHeads);
      assert.ok(heads.length > 0 && heads.every((x) => x.h >= 43.5), `every queue heading is at least 44px: ${width}px: ${J(heads)}`);
      assert.ok(heads.some((x) => x.two), `a two-line queue heading to measure: ${width}px: ${J(heads)}`);
      assert.ok(heads.filter((x) => x.two).every((x) => x.h >= 51.5), `two-line queue headings stay 52px: ${width}px: ${J(heads)}`);
      if (width <= 600) {
        assert.equal(await app.run(`!!document.querySelector('.app.phn')`), true, `the phone's frame: ${at}`);
        // A phone: no row has a copy of its own (the header and More copy), and no row keeps room for one.
        const hidden = await app.run(`[...document.querySelectorAll('.main .qe.cpw > .cpr')].map((c) => { const r = c.getBoundingClientRect(); return getComputedStyle(c).display === 'none' && r.width === 0 && r.height === 0; })`);
        assert.ok(hidden.length > 0 && hidden.every(Boolean), `every row's copy is hidden on a phone: ${at}`);
        const pads = await app.run(`[...document.querySelectorAll('.main .qe.rn, .main .qe > .qeb, .main .qgs .qh, .main .qgs .qhd')].map((e) => parseFloat(getComputedStyle(e).paddingRight))`);
        assert.ok(pads.length > 0 && pads.every((p) => Math.abs(p) <= 0.5), `no row or heading keeps a copy's room on a phone (0px at the end): ${J(pads)}`);
      } else {
        assert.ok(q.copies.some((c) => c.queued) && q.copies.some((c) => !c.queued), `running and queued rows have their copy: ${at}`);
        assert.ok(q.copies.every((c) => c.inside && c.off <= 1), `each copy sits in the middle of its own row, never in the next: ${at}`);
      }
    } finally {
      await app.close();
    }
  }
});

test("the queue's group headings: a 44px target by touch on a 1024px tablet, 32px with a mouse on a desktop", async (t) => {
  const open = async (app) => {
    const lead = rows(app.hub, "thread").find((t) => t.title === "Companion app v1 plan");
    await app.run(`__pill.go({ project: ${J(lead.project)}, screen: { kind: "queue" } })`);
    await app.until(`document.querySelectorAll('.main .qgs .qh').length > 0 && document.querySelectorAll('.main .qe.rn').length > 0`, 20_000);
    await app.run(`document.querySelectorAll('.main .qh[aria-expanded=false]').forEach((b) => b.click())`);
    return { heads: await app.run(queueHeads), width: await app.run(`document.querySelector('.main .qgs').getBoundingClientRect().width`) };
  };
  // A finger at 1024×800: the queue is wide enough for its one-line headings, each a 44px target.
  const touch = await openApp({ width: 1024, height: 800, rich: true, signal: t.signal });
  try {
    await byTouch(touch);
    const { heads, width } = await open(touch);
    const at = `1024×800 coarse (queue ${Math.round(width)}px): ${J(heads)}`;
    assert.ok(width >= 520, `the queue is in its one-line layout here: ${at}`);
    assert.ok(heads.length > 0 && heads.every((x) => !x.two), `one-line headings: ${at}`);
    assert.ok(heads.every((x) => x.h >= 43.5), `every queue heading is at least 44px: ${at}`);
  } finally {
    await touch.close();
  }
  // A mouse: the headings keep the queue's own 32px (--tap), at 1440×900 and 1024×800 alike.
  const mouse = await openApp({ width: 1440, height: 900, rich: true, hover: true, signal: t.signal });
  try {
    for (const [width, height] of [[1440, 900], [1024, 800]]) {
      await mouse.send("Emulation.setDeviceMetricsOverride", { width, height, deviceScaleFactor: 0, mobile: false });
      assert.equal(await mouse.run(`matchMedia('(any-hover: hover) and (pointer: fine)').matches`), true, "a mouse that hovers");
      const { heads } = await open(mouse);
      const at = `${width}×${height} mouse: ${J(heads)}`;
      assert.ok(heads.length > 0 && heads.every((x) => Math.abs(x.h - 32) <= 0.5), `queue headings stay 32px with a mouse: ${at}`);
    }
  } finally {
    await mouse.close();
  }
});

test("a phone: the thread's header on one line with Copy ID in More, an outcome's and a task's headers copy, 44px targets, no row copy", async (t) => {
  const app = await openApp({ width: 390, height: 844, signal: t.signal });
  try {
    await app.send("Emulation.setDeviceMetricsOverride", { width: 390, height: 844, deviceScaleFactor: 2, mobile: true });
    await app.send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 5 });
    const t = rows(app.hub, "thread").find((x) => x.title === "Client address in the dashboard");
    const outcome = rows(app.hub, "outcome").find((o) => o.title === "Companion app v1" && !o.parent);
    const item = cmd(app.hub, "item.file", { project: outcome.project, outcome: outcome.id, title: "Copy from a phone", closes_on: { kind: "manual" } }).result.output.item;
    await app.run(stub());

    await app.run(`__pill.go({ project: ${J(t.project)}, screen: { kind: "thread", id: ${J(t.id)} } })`);
    // The head holds its title, Lineage and More on one line (U2-B, 7.2); Copy thread ID is in More.
    await app.until(`!!document.querySelector('.th .thh [aria-label=More]')`, 15_000);
    const head = await app.run(`(() => {
      const h = document.querySelector('.th .thh');
      const m = h.querySelector('[aria-label=More]'), more = m.getBoundingClientRect(), hit = getComputedStyle(m, '::before');
      return {
        copyIcon: !!h.querySelector(':scope > .cpi'),
        fits: h.scrollWidth <= h.clientWidth + 0.5 && more.right <= innerWidth + 0.5,
        target: Math.max(parseFloat(hit.width) || 0, more.width) >= 44 && Math.max(parseFloat(hit.height) || 0, more.height) >= 44,
      };
    })()`);
    assert.deepEqual(head, { copyIcon: false, fits: true, target: true }, J(head));
    await app.run(`window.__copied = []`);
    await holdToasts(app);
    assert.equal(await pick(app, ".th .thh [aria-label=More]", "Copy thread ID"), true);
    await app.until(`${copied}.length === 1`);
    assert.deepEqual(await app.run(copied), [t.id]);
    await app.until(`(${toast}) === 'Thread ID copied'`);
    // At the top, never over the composer.
    const clear = await app.run(`(() => { const t = document.querySelector('${CARD} .u-toast-card').getBoundingClientRect(); const c = document.querySelector('.cmp'); if (!c) return 'no composer'; return t.bottom <= c.getBoundingClientRect().top + 0.5; })()`);
    assert.equal(clear, true, "the toast clears the composer");
    await holdToasts(app, false);

    await app.run(`__pill.go({ project: ${J(outcome.project)}, screen: { kind: "outcome", id: ${J(outcome.id)} } })`);
    await app.until(`!!document.querySelector('.main .pgh > .cpi')`, 15_000);
    assert.deepEqual(await app.run(headTarget(".main .pgh > .cpi")), { visible: true, target: true }, "the Outcome's header copy, a 44px target");
    await clickCopy(app, ".main .pgh > .cpi", outcome.id, "Outcome ID copied");
    // A task's row on a phone: no copy of its own (the header above copies), and no room kept for one at its end.
    await app.run(`[...document.querySelectorAll('.main .gp .fw[aria-expanded=false]')].forEach((b) => b.click())`);
    const rowCopy = `[...document.querySelectorAll('.main .al > li.cpw')].find((li) => li.querySelector('.ar .l1')?.textContent === 'Copy from a phone')`;
    await app.until(`!!(${rowCopy})`, 10_000);
    const touch = await app.run(`(() => { const li = ${rowCopy}; const c = li.querySelector(':scope > .cpr'), b = c.getBoundingClientRect(); return { display: getComputedStyle(c).display, size: [b.width, b.height], pad: parseFloat(getComputedStyle(li.querySelector(':scope > .ar.ot')).paddingRight) }; })()`);
    // An outcome's task row on a phone is flush, nothing kept at either end (outcome-ledger.css: "On a phone nothing
    // hangs: the row is flush"): no room is left for a copy that is not drawn.
    assert.ok(Math.abs(touch.pad) <= 0.5, `a task row keeps no room at its end on a phone: ${J(touch)}`);
    assert.deepEqual({ ...touch, pad: 0 }, { display: "none", size: [0, 0], pad: 0 }, J(touch));

    await app.run(`__pill.go({ project: ${J(outcome.project)}, screen: { kind: "outcome", id: ${J(outcome.id)}, item: ${J(item)} } })`);
    // The bar names the screen, "Task"; the task's own title heads the task under it (U6-T, UNIFIED_SPEC 7.10).
    await app.until(`document.querySelector('.main .pgh h1')?.textContent === 'Task' && document.querySelector('.main .itm .itt')?.textContent === 'Copy from a phone'`, 15_000);
    await clickCopy(app, ".main .pgh > .cpi", item, "Task ID copied");
    assert.equal(await app.run(`document.querySelector('.main .pgh').scrollWidth <= document.querySelector('.main .pgh').clientWidth`), true);
    assert.doesNotMatch(await app.run(shown), RAW, "no ID on screen");
  } finally {
    await app.close();
  }
});
