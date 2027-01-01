// The Terminal's third wave in the built app, on a real hub and a real `pill-node` with a real PTY (spec: wiki
// architecture/standalone-terminal/wave-3-ux-v3/controls-deck-and-clipboard-ux, section 11):
// - a tab gone back to is the same terminal, mounted all along, its size its own again; the seventh shown lets the first go;
//   out of sight one copies nothing to the clipboard, holds no WebGL context, is not searched, and is never pasted into;
// - a finger on a phone: a key's bytes leave as it lands, the focus never leaves the terminal, an arrow held goes
//   at every turn of its repeat and stops with the finger, a quick tap goes once though the page stops under it; ten swaps
//   of letters and Controls change the terminal's size not once, rest to Controls to rest twice; on Android too, whose
//   keyboard goes only for a focus let go for a while;
// - every target 44 x 44, nothing cut, nothing to scroll sideways at each width and layout, a notch either side too, the
//   pane, the bar and the deck on one edge; right to left, Left points left; Android's Back lowers the deck before it leaves;
// - a word held is selected, copied, let go; the scrollback follows the finger to the pixel and glides on;
// - Get clipboard in each of its states, by a machine's own (stand-in) clipboard tool, with nothing of what was on it in
//   the page or its console; a machine only watched is never asked.
// Its pictures: terminal-v3-shots.mjs.

import { test } from "node:test";
import assert from "node:assert/strict";
import { chmodSync, mkdirSync, rmSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { openApp } from "./browser.mjs";
import { cmd, liveNode, missing, sleep, withHubEnv } from "./integrations-live-node.mjs";
import { activeKey, focusPane, press, sees, sized, tap, textOf, typeLine, until } from "./terminal-page.mjs";
import { KB, KEYBOARD, LATE_LIFT, TURNS, WATCH, asked, at, clear, dismissed, doubleTap, faults, inFocus, keyTap, other, panel, sides, size, still, tapTerminal, toDeck, toLetters, toast, toasts, touch, typeLineBytes } from "./terminal-touch.mjs";

const J = JSON.stringify;
const why = missing();
const SECRET = "hunter2-correct-horse\nbattery staple\n";

test("the Terminal under a finger: keys, letters and Controls, selection, scrollback, Get clipboard, tabs kept", { skip: why || false, timeout: 900_000 }, async (t) => {
  const app = await withHubEnv({ PILL_HUB_FEATURES: "terminal" }, () => openApp({ width: 1440, height: 900, listen: true, webgl: true, signal: t.signal }));
  let node;
  let clip;
  /** The machine's clipboard: what is on it, or how its tool fails. */
  const holds = (text) => (rmSync(join(clip, "fail"), { force: true }), writeFileSync(join(clip, "held"), text));
  const fails = (words, waits = 0) => writeFileSync(join(clip, "fail"), `sleep ${waits}; echo "${words}" >&2; exit 1`);
  const go = async (k) => {
    const [nid, id] = k.split("/");
    await app.run(`__pill.go({ project: null, screen: { kind: "terminal", node: ${J(nid)}, session: ${J(id)} } })`);
    await until(async () => (await activeKey(app)) === k && (await textOf(app, k)) !== null, 20_000);
  };
  const open = async () => {
    const had = await activeKey(app);
    await app.run(`__pill.go({ project: null, screen: { kind: "terminal", node: ${J(node.id)} } })`);
    const k = await until(async () => ((k) => (k && k !== had && /\/.+/.test(k) ? k : null))(await app.run(`(() => { const m = /^#\\/terminal\\/([^/?]+)\\/([^/?]+)/.exec(location.hash); return m ? decodeURIComponent(m[1]) + '/' + decodeURIComponent(m[2]) : null; })()`)), 30_000);
    assert.ok(k, "a new terminal opened");
    await until(async () => (await textOf(app, k)) !== null, 20_000);
    return k;
  };
  const phone = async (width = 390, height = 844) => {
    await sized(app, { width, height, finger: true });
    await app.run(`(__kb.h = ${width > height ? KB.side : KB.up}, true)`);
    await app.until("!!document.querySelector('.tm-keys')", 10_000);
    await sleep(400);
  };
  try {
    node = await liveNode(app, {
      env: { DISPLAY: ":97", WAYLAND_DISPLAY: "" },
      prepare: (dir) => {
        clip = join(dir, "clip");
        mkdirSync(clip, { recursive: true });
        writeFileSync(join(clip, "xclip"), `#!/bin/sh\ncd '${clip}'\necho asked >> log\n[ -f fail ] && . ./fail\nexec cat held\n`);
        chmodSync(join(clip, "xclip"), 0o755);
        return [clip];
      },
    });
    holds(SECRET);
    assert.notEqual(cmd(app.hub, "node.remote_commands_configure", { node: node.id, enabled: true })?.ok, false);
    await app.run(WATCH);
    await app.run(KEYBOARD);

    const noSecret = async () => {
      const page = await app.run("document.documentElement.outerHTML + JSON.stringify([...document.querySelectorAll('input, textarea')].map((e) => e.value)) + JSON.stringify(localStorage) + JSON.stringify(sessionStorage)");
      assert.doesNotMatch(page, /hunter2|battery staple/, "the clipboard's words are in the page");
      assert.doesNotMatch(J((app.said ?? []).map((x) => x.text)), /hunter2|battery staple/, "the clipboard's words are in the console");
    };
    /** What of the bar and the tabs the toast stands over, and whether it stands in the panes. */
    const covered = async () => {
      await sleep(500);
      return app.run(`(() => {
        const r = document.querySelector('.u-toast-item:not([data-leaving]) .u-toast-card').getBoundingClientRect(), p = document.querySelector('.tm-panes').getBoundingClientRect();
        const out = [...document.querySelectorAll('.tm-bar, .tm-bar button, .tm-tabs, .tm-tabs button')].filter((b) => { const q = b.getBoundingClientRect(); return q.width && Math.min(r.right, q.right) > Math.max(r.left, q.left) && Math.min(r.bottom, q.bottom) > Math.max(r.top, q.top); }).map((b) => b.getAttribute('aria-label') || b.textContent || b.className);
        if (Math.abs(r.top - p.top - 12) > 1 || Math.abs(p.right - r.right - 12) > 1) out.push(['not in the corner', r.top - p.top, p.right - r.right]);
        return out;
      })()`);
    };
    const modAt = (k) => app.run(`(() => { const b = document.querySelector('.tm-deck [data-k=${k}]'); return [b.dataset.mod ?? null, b.getAttribute('aria-pressed'), b.getAttribute('aria-label')]; })()`);
    const decks = { keys: 21, ctrl: 12, symbols: 21, tools: 8 };
    let a = "";
    let b = "";
    const failed = [];
    /** One part of it: a red one says so, and the next begins from a screen of its own. */
    const part = (name, fn) =>
      t.test(name, async () => {
        try {
          await fn();
        } catch (e) {
          failed.push(name);
          console.log(`red (${name}):`, e.message);
          console.log(`page (${name}):`, J(await app.run(`({ hash: location.hash, panel: { ...document.querySelector('.tm-foot')?.dataset }, kb: globalThis.__kb?.up, focus: document.activeElement?.className, foot: document.querySelector('.tm-foot')?.innerText?.slice(0, 300), asked: globalThis.__asked?.slice(-8), busy: globalThis.__busy, now: Math.round(performance.now()), toasts: [...document.querySelectorAll('.u-toast-item')].map((x) => x.textContent) })`).catch(String)));
          await app.run("([...document.querySelectorAll('.tm-find-b')].find((b) => b.getAttribute('aria-label') === 'Close find')?.click(), true)").catch(() => {});
          throw e;
        }
      });
    /** Out of the Terminal and back: what a visit remembers (a machine with no clipboard) is let go. */
    const revisit = async (k) => {
      await app.run(`__pill.go({ project: null, screen: { kind: "none" } })`);
      await app.until("!document.querySelector('.tm-host')", 10_000);
      // Two mounted again: each part begins by going to the other and back.
      await go(k === a ? b : a);
      await go(k);
    };
    /** A phone at rest on the first terminal: no keyboard, no deck, nothing selected, nothing held. */
    const fresh = async (width, height) => {
      await phone(width, height);
      await go(await other(app, a));
      await go(a);
      await until(() => inFocus(app), 3_000);
      await sleep(100);
      await app.run("(__kb.on = true, __kb.away(), globalThis.__stall = false, true)");
      if ((await panel(app)) === "deck") await keyTap(app, "lower");
      await still(app);
      await clear(app);
    };
    const withLetters = async () => {
      await tapTerminal(app);
      await app.until("__kb.up", 3_000);
      await still(app);
      await clear(app);
    };

    await part("a tab gone back to is the terminal that was left, mounted all along; the seventh shown lets the first go", async () => {
    a = await open();
    await typeLine(app, "echo FIRST_$((40+2)); seq 1 400");
    await sees(app, /FIRST_42/);
    await app.run(`(globalThis.__a = __pillTerminals[${J(a)}], globalThis.__aEl = document.querySelector('.tm-view[data-active] .xterm'), true)`);
    b = await open();
    assert.equal(await app.run("document.querySelectorAll('.tm-pane').length"), 2);
    assert.equal(await app.run("__aEl.closest('.tm-pane').hidden && __aEl.closest('.tm-pane').inert && __aEl.closest('.tm-pane').getAttribute('aria-hidden') === 'true'"), true, "kept, and out of the way");
    await clear(app);
    await go(a);
    assert.equal(await app.run(`__pillTerminals[${J(a)}] === __a && document.querySelector('.tm-view[data-active] .xterm') === __aEl`), true, "the same terminal, its element with it");
    await until(() => inFocus(app), 3_000);
    assert.equal(await inFocus(app), true, "and the keyboard is in it");
    const mine = await size(app);
    const told = async () => (await asked(app, "terminalResize")).filter((r) => r.id === a.split("/")[1]).map((r) => [r.cols, r.rows]);
    await until(async () => (await told()).length > 0, 3_000);
    await sleep(200);
    assert.deepEqual(await told(), [mine], "its shell is told its size once more: another device may have given it its own");
    // What it says while it is not on screen is there.
    await typeLine(app, "(sleep 1; echo LATER_$((3*3))) &");
    await go(b);
    await until(async () => /LATER_9/.test((await textOf(app, a)) ?? ""), 8_000);
    await go(a);
    await sees(app, /LATER_9/);
    for (let i = 0; i < 5; i++) await open();
    assert.equal(await app.run("document.querySelectorAll('.tm-pane').length"), 6, "six at most");
    assert.equal(await app.run(`${J(b)} in __pillTerminals`), false, "the one longest unseen let go");
    await go(a);
    });

    await part("a tab gone back to takes its size back from another device that had it meanwhile", async () => {
    const c = await other(app, a);
    const [cols, rows] = await size(app);
    await go(c);
    await app.run(`__pill.the().terminalResize({ node: ${J(a.split("/")[0])}, terminalId: ${J(a.split("/")[1])}, cols: 47, rows: 20 }).then(() => true)`);
    await go(a);
    assert.deepEqual(await size(app), [cols, rows]);
    await sleep(300);
    await typeLine(app, "echo SIZE_$(stty size | tr ' ' x)");
    await sees(app, new RegExp(`SIZE_${rows}x${cols}\\b`));
    });

    await part("a program's copy (OSC 52) counts from the pane in use alone, never from one out of sight or beside it", async () => {
    await app.send("Browser.grantPermissions", { permissions: ["clipboardReadWrite", "clipboardSanitizedWrite"] }).catch(() => {});
    const c = await other(app, a);
    const copies = (words) => `printf '\\033]52;c;%s\\a' ${Buffer.from(words).toString("base64")}`;
    const held = () => app.run("navigator.clipboard.readText()");
    await go(a);
    await focusPane(app);
    await app.run("navigator.clipboard.writeText('MINE').then(() => true)");
    await typeLine(app, `clear; (sleep 1; ${copies("FROM_HIDDEN")}; echo SAID_$((6*7))) &`);
    await go(c);
    assert.ok(await until(async () => /SAID_42/.test((await textOf(app, a)) ?? ""), 8_000), "it was said, and drawn, out of sight");
    await sleep(200);
    assert.equal(await held(), "MINE", "one out of sight copies nothing");
    await go(a);
    await sleep(300);
    assert.equal(await held(), "MINE", "nor once it is shown");
    await typeLine(app, `clear; (sleep 1.5; ${copies("FROM_BESIDE")}; echo SAID_$((6*8))) &`);
    assert.ok(await press(app, ".tm-tool", /^Split$/));
    await app.until("document.querySelectorAll('.tm-panes[data-split] .tm-pane:not([hidden])').length === 2", 5_000);
    const beside = await at(app, ".tm-pane[data-slot='1'] .tm-x");
    for (const type of ["mousePressed", "mouseReleased"]) await app.send("Input.dispatchMouseEvent", { type, x: beside.x, y: beside.y, button: "left", buttons: type === "mousePressed" ? 1 : 0, clickCount: 1 });
    await app.until("document.querySelector('.tm-pane[data-slot=\"1\"] .tm-view')?.hasAttribute('data-active')", 3_000);
    assert.ok(await until(async () => /SAID_48/.test((await textOf(app, a)) ?? ""), 8_000));
    await sleep(200);
    assert.equal(await held(), "MINE", "nor one beside the pane in use");
    assert.ok(await press(app, ".tm-tool", /^Split$/));
    await app.until("document.querySelectorAll('.tm-pane:not([hidden])').length === 1", 5_000);
    await go(a);
    await until(() => inFocus(app), 3_000);
    await typeLine(app, copies("FROM_IN_USE"));
    assert.equal(await until(async () => ((x) => (x === "FROM_IN_USE" ? x : ""))(await held()), 5_000), "FROM_IN_USE", "the one in use does");
    });

    await part("a pane has a WebGL context only while it is on screen: many tabs, many times over, and none is lost", async () => {
    const all = await app.run("Object.keys(__pillTerminals)");
    assert.equal(all.length, 6);
    await app.run("(globalThis.__lost = 0, document.addEventListener('webglcontextlost', () => __lost++, true), true)");
    const drawn = () => app.run("Object.fromEntries(Object.entries(__pillTerminals).map(([k, t]) => [k, t.renderer()]))");
    if ((await drawn())[a] !== "webgl") return console.log("no WebGL2 in this browser: the DOM renderer draws it");
    for (let i = 0; i < 24; i++) {
      await go(all[i % all.length]);
      await sleep(i % 3 ? 20 : 160);
    }
    await go(a);
    await sleep(400);
    assert.deepEqual(await drawn(), Object.fromEntries(all.map((k) => [k, k === a ? "webgl" : "dom"])));
    // The loss of one still on the page is heard by the page; those given up had left it.
    await sleep(3_200);
    assert.equal(await app.run("__lost"), 0);
    assert.equal((await drawn())[a], "webgl", "nor was it fallen back from");
    await typeLine(app, "clear; echo DRAWN_$((50+5))");
    await sees(app, /DRAWN_55/);
    });

    await part("Find goes with the tab it was asked in: nothing marked, or searched for again, out of sight", async () => {
    const c = await other(app, a);
    const marks = () => app.run(`__pillTerminals[${J(a)}].marks()`);
    await go(a);
    await typeLine(app, "clear; seq 1 30; (sleep 2; seq 11 20) &");
    await sees(app, /^30$/m);
    assert.ok(await press(app, ".tm-tool", /^Find$/));
    await app.until("!!document.querySelector('.tm-find-i')", 3_000);
    await app.send("Input.insertText", { text: "1" });
    assert.ok(await until(async () => (await marks()) > 5, 3_000), "each match marked");
    await go(c);
    await sleep(200);
    assert.equal(await marks(), 0, "gone with its tab");
    assert.equal(await app.run("document.querySelector('.tm-find-n').textContent"), "", "the count was that tab's");
    await sleep(2_600);
    assert.equal(await marks(), 0, "nor searched again as it says more");
    await go(a);
    await sleep(300);
    assert.equal(await marks(), 0);
    assert.ok(await press(app, ".tm-find-b", /^Close find$/));
    // Nothing found yet as its tab goes: not looked for any more either, when it comes.
    await typeLine(app, "clear; (sleep 3; echo NOT''YET) &");
    assert.ok(await press(app, ".tm-tool", /^Find$/));
    await app.until("!!document.querySelector('.tm-find-i')", 3_000);
    await app.send("Input.insertText", { text: "NOTYET" });
    await app.until("document.querySelector('.tm-find-n').textContent.trim() === '0/0'", 2_000);
    await go(c);
    assert.ok(await press(app, ".tm-find-b", /^Close find$/));
    assert.ok(await until(async () => /NOTYET/.test((await textOf(app, a)) ?? ""), 8_000), "it came");
    await sleep(400);
    assert.deepEqual([await marks(), await app.run(`__pillTerminals[${J(a)}].selected().word ?? null`)], [0, null], "unmarked, in the shell's own colours");
    });

    await part("Paste of what Get clipboard brought goes into the terminal it was asked from, or nowhere", async () => {
    const c = await other(app, a);
    const ran = async () => (await Promise.all([a, c].map((k) => textOf(app, k)))).filter((x) => /RAN_42/.test(x ?? "")).length;
    const get = async () => assert.ok(await press(app, ".tm-tool", /^Get clipboard$/));
    holds("echo RAN_$((40+2))\n");
    await go(a);
    await get();
    await toasts(app, /^Copied from Live studio 1 line · 19 B Paste$/);
    await go(c);
    assert.ok(await until(async () => !(await toast(app)), 1_500), "another tab shown: it is taken down");
    // Left while the machine was still asked.
    await go(a);
    writeFileSync(join(clip, "fail"), "sleep 1");
    await get();
    await sleep(250);
    await go(c);
    await toasts(app, /^Copied from Live studio 1 line · 19 B$/);
    assert.match(await app.run("navigator.clipboard.readText()"), /^echo RAN/, "copied all the same");
    await dismissed(app);
    // Closed while it was offered.
    holds("echo RAN_$((40+2))\n");
    const d = await open();
    await get();
    await toasts(app, /Paste$/);
    assert.ok(await press(app, ".tm-tab[data-on] .tm-tab-x", /./));
    await until(async () => (await activeKey(app)) !== d, 5_000);
    assert.ok(await until(async () => !(await toast(app)), 1_500), "that terminal closed: it is taken down");
    assert.equal(await ran(), 0, "nothing ran anywhere");
    await go(a);
    });

    await part("desktop: Get clipboard in the bar, asking, copied, unavailable", async () => {
    await focusPane(app);
    await typeLine(app, "clear; ls -la / | head -14");
    await sees(app, /etc/);
    const names = await app.run("[...document.querySelectorAll('.tm-tools button')].filter((b) => b.getClientRects().length).map((b) => b.textContent.trim() || b.getAttribute('aria-label'))");
    assert.equal(names.indexOf("Get clipboard"), names.indexOf("Clear") - 1, `between Split and Clear: ${J(names)}`);
    holds(SECRET);
    writeFileSync(join(clip, "fail"), "sleep 1");
    await app.run("(globalThis.__busy = [], new MutationObserver((l) => l.forEach((m) => __busy.push([m.target.textContent.trim(), m.target.getAttribute('aria-busy'), Math.round(performance.now())]))).observe(document.querySelector('.tm-host'), { subtree: true, attributes: true, attributeFilter: ['aria-busy'] }), true)");
    assert.ok(await press(app, ".tm-tool", /^Get clipboard$/));
    await app.until("document.querySelector('.tm-tool-w[aria-busy=true]')?.textContent.trim() === 'Get clipboard'", 1_500);
    await toasts(app, /^Copied from Live studio 2 lines · 37 B Paste/);
    assert.equal(await app.run("navigator.clipboard.readText()"), SECRET, "on this device's clipboard");
    await noSecret();
    assert.equal(await inFocus(app), true, "and the keyboard is the shell's again");
    assert.deepEqual(await covered(), [], "in the pane's corner, clear of the bar and the tabs");
    assert.ok(await press(app, ".u-toast-item button", /^(Dismiss|Close)/), "the toast's own way out");
    await app.until("!document.querySelector('.u-toast-item')", 3_000);
    holds("printf 'PASTED_%s' ok");
    assert.ok(await press(app, ".tm-tool", /^Get clipboard$/));
    await toasts(app, /1 line/);
    await focusPane(app);
    assert.ok(await press(app, ".u-toast-item button", /^Paste$/));
    await sees(app, /printf 'PASTED_%s' ok/);
    await dismissed(app);
    fails("Error: Can't open display: private-words");
    assert.ok(await press(app, ".tm-tool", /^Get clipboard$/));
    await toasts(app, /^Live studio Clipboard unavailable/);
    await app.until("![...document.querySelectorAll('.tm-tools .tm-tool')].some((x) => /^Get clipboard$/.test(x.textContent.trim()))", 3_000);
    await revisit(a);
    assert.equal(await app.run("[...document.querySelectorAll('.tm-tools .tm-tool')].some((x) => /^Get clipboard$/.test(x.textContent.trim()))"), true, "offered again on the next visit");
    holds(SECRET);
    });

    await part("a phone at rest: 8 keys, none cut; a key's bytes leave as it lands; the focus stays", async () => {
    await fresh();
    assert.deepEqual(await faults(app), []);
    await tapTerminal(app);
    await app.until("__kb.up", 3_000);
    await still(app);
    assert.equal(await inFocus(app), true);
    await clear(app);
    const left = await at(app, ".tm-keys [data-k=left]");
    await touch(app, "touchStart", left.x, left.y);
    await until(async () => (await asked(app, "terminalInput")).length === 1, 300, 20);
    assert.deepEqual((await asked(app, "terminalInput")).map((x) => x.bytes), ["\x1b[D"], "sent before the finger lifts");
    await touch(app, "touchEnd");
    const row = ["esc", "tab", "left", "up", "down", "right"];
    for (let i = 0; i < 20; i++) {
      await keyTap(app, row[i % row.length]);
      assert.equal(await inFocus(app), true, `after press ${i + 1}`);
    }
    await typeLineBytes(app, "\x03");
    await clear(app);
    // Held for eleven turns of the repeat, which is a second where the page keeps time (`terminal-keys.test.mjs` has the
    // rate, on a clock of its own): a key for the press, for the first repeat and for each turn, none passed over.
    const p = await at(app, ".tm-keys [data-k=up]");
    const count = () => app.run("({ turns: __turns, sent: __asked.filter((a) => a.m === 'terminalInput').length })");
    const turned = (n) => until(async () => (await count()).turns >= n, 30_000, 20);
    await app.run(TURNS(55));
    await touch(app, "touchStart", p.x, p.y);
    await turned(11);
    const held = await count();
    await touch(app, "touchEnd");
    assert.ok(held.turns >= 11, `an arrow held goes on and on: ${J(held)}`);
    assert.equal(held.sent, held.turns + 2, `a key for every turn: ${J(held)}`);
    const then = await count();
    await sleep(500);
    assert.deepEqual(await count(), then, "and stops with the finger");
    // The page stopped as a quick tap lands, its first repeat run before its lift is heard: one key all the same.
    for (let i = 0; i < 3; i++) {
      await clear(app);
      await app.run(LATE_LIFT(350));
      await keyTap(app, "up");
      await app.until("__late !== null", 10_000);
      assert.ok((await app.run("__late")) > 100, "the repeat was overdue");
      await sleep(300);
      assert.equal((await asked(app, "terminalInput")).length, 1, `a tap on a page stopped sends once, ${i + 1}`);
    }
    await app.run("(globalThis.__stall = true, globalThis.__turns = 0, true)");
    await clear(app);
    await touch(app, "touchStart", p.x, p.y);
    await turned(6);
    await touch(app, "touchEnd");
    assert.equal((await asked(app, "terminalInput")).length, 4, "four unanswered: no more is sent");
    });

    await part("letters and Controls ten times over: never another size, the focus never gone", async () => {
    await fresh();
    await withLetters();
    await toDeck(app);
    await toLetters(app);
    const was = await size(app);
    await clear(app);
    for (let i = 0; i < 10; i++) {
      await toDeck(app);
      assert.equal(await inFocus(app), true, `on the deck, ${i + 1}`);
      assert.equal(await app.run("__kb.up"), false, "no keyboard over the deck");
      await toLetters(app);
      assert.equal(await inFocus(app), true, `on the letters, ${i + 1}`);
    }
    assert.deepEqual(await asked(app, "terminalResize"), [], "its shell was told of another size");
    assert.deepEqual(await size(app), was);
    await toDeck(app);
    await tapTerminal(app);
    await app.until("__kb.up && document.querySelector('.tm-foot').dataset.panel === 'rest'", 3_000);
    assert.deepEqual(await asked(app, "terminalResize"), [], "a tap on the terminal is letters again");
    await app.run("(__kb.away(), true)");
    await still(app);
    await clear(app);
    await toDeck(app);
    await keyTap(app, "lower");
    await still(app);
    assert.equal((await asked(app, "terminalResize")).length, 2, `rest to Controls to rest: ${J(await asked(app, "terminalResize"))}`);
    });

    await part("Android: the letters go for Controls, and come back, though a focus let go and taken again at once keeps them", async () => {
    await fresh();
    await app.run("(Object.defineProperty(navigator, 'userAgent', { configurable: true, get: () => 'Mozilla/5.0 (Linux; Android 16; Pixel 9) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/143.0.0.0 Mobile Safari/537.36' }), __kb.android = true, true)");
    try {
      await withLetters();
      for (let i = 0; i < 4; i++) {
        await keyTap(app, "controls");
        await app.until("document.querySelector('.tm-foot').dataset.panel === 'deck'", 2_000);
        assert.ok(await until(async () => !(await app.run("__kb.up")), 1_000, 20), `the keyboard goes, ${i + 1}`);
        assert.ok(await until(() => inFocus(app), 1_000, 20), "and the terminal has the focus again");
        await still(app);
        assert.equal(await app.run("__kb.up"), false, "without bringing it back");
        assert.deepEqual(await faults(app), [], "nothing over the deck");
        await toLetters(app);
      }
      assert.deepEqual(await asked(app, "terminalResize"), [], "its shell told nothing");
    } finally {
      await app.run("(delete navigator.userAgent, __kb.android = false, true)");
    }
    });

    await part("a keyboard put away stays away, whatever the shell says meanwhile", async () => {
    await fresh();
    await withLetters();
    await app.run("(__kb.away(), true)");
    await still(app);
    await app.run(`(__pill.the().terminalInput({ node: ${J(a.split("/")[0])}, terminalId: ${J(a.split("/")[1])}, viewerId: "v-test", seq: 1, dataB64: btoa("\\x15sleep 2\\r") }), true)`);
    await sleep(3_500);
    assert.deepEqual([await app.run("__kb.up"), await inFocus(app)], [false, false], "a resize, then a program that ran and ended");
    });

    await part("Android's Back lowers the deck, then leaves", async () => {
    await fresh();
    await toDeck(app);
    assert.equal(await app.run("pillNativeBack()"), true);
    await still(app);
    assert.deepEqual([await panel(app), await app.run("/^#\\/terminal/.test(location.hash)")], ["rest", true]);
    });

    await part("each set, and every modifier", async () => {
    await fresh();
    await toDeck(app);
    for (const [set, many] of Object.entries(decks)) {
      await keyTap(app, `set-${set}`);
      await app.until(`!!document.querySelector('.tm-set[data-set=${set}]')`, 2_000);
      assert.equal(await app.run("document.querySelectorAll('.tm-set button').length"), many, set);
      assert.deepEqual(await faults(app), [], set);
      await sleep(300);
    }
    await clear(app);
    const sends = async (keys, bytes) => {
      await clear(app);
      for (const k of keys) await keyTap(app, k);
      await until(async () => (await asked(app, "terminalInput")).length >= 1, 2_000, 30);
      assert.equal((await asked(app, "terminalInput")).map((x) => x.bytes).join(""), bytes, keys.join(" "));
    };
    await keyTap(app, "set-keys");
    await typeLine(app, "cat > /dev/null");
    await sends(["shift-tab"], "\x1b[Z");
    await sends(["f5"], "\x1b[15~");
    await sends(["alt", "f4"], "\x1b[1;3S");
    await sends(["ctrl", "alt", "del"], "\x1b[3;7~");
    await sends(["ctrl", "shift", "right"], "\x1b[1;6C");
    await sends(["meta", "home"], "\x1b[1;9H");
    await sends(["ctrl", "bksp"], "\b");
    await keyTap(app, "set-symbols");
    await sends(["alt", "sign-pipe"], "\x1b|");
    await keyTap(app, "set-ctrl");
    await sends(["ctrl-c"], "\x03");
    await sleep(400);
    await keyTap(app, "alt");
    assert.deepEqual(await modAt("alt"), ["next", "true", "Alt, next key"]);
    await sleep(300);
    await app.send("Input.insertText", { text: "b" });
    await until(async () => (await modAt("alt"))[0] === null, 2_000);
    assert.equal((await asked(app, "terminalInput")).at(-1).bytes, "\x1bb", "it goes with a letter too");
    await doubleTap(app, "alt");
    assert.deepEqual(await modAt("alt"), ["locked", "true", "Alt, locked"]);
    await sleep(300);
    await keyTap(app, "lower");
    await still(app);
    assert.deepEqual(await app.run("(() => { const b = document.querySelector('[data-k=controls]'); return [b.textContent.trim(), b.dataset.mod, b.getAttribute('aria-label')]; })()"), ["Alt", "locked", "Controls, Alt, locked"]);
    await toDeck(app);
    await keyTap(app, "alt");
    assert.equal((await modAt("alt"))[0], null);
    });

    await part("Get clipboard on the phone: copied, refused by the device, empty, none there", async () => {
    await fresh();
    await toDeck(app);
    holds(SECRET);
    await keyTap(app, "get-clipboard");
    await toasts(app, /^Copied from Live studio 2 lines · 37 B Paste/);
    await app.run("(globalThis.__write = navigator.clipboard.write, globalThis.__writeText = navigator.clipboard.writeText, navigator.clipboard.write = navigator.clipboard.writeText = () => Promise.reject(new DOMException('no', 'NotAllowedError')), true)");
    await keyTap(app, "get-clipboard");
    await toasts(app, /^From Live studio 2 lines · 37 B Copy Paste/);
    await noSecret();
    await app.run("(delete navigator.clipboard.write, delete navigator.clipboard.writeText, true)");
    assert.ok(await tap(app, ".u-toast-item button", /^Copy$/));
    await toasts(app, /^Copied from Live studio/);
    fails("Error: target STRING not available");
    await keyTap(app, "get-clipboard");
    await toasts(app, /^Live studio Clipboard empty/);
    writeFileSync(join(clip, "fail"), "head -c 1100000 /dev/zero | tr '\\000' x; exit 0");
    await keyTap(app, "get-clipboard");
    await toasts(app, /^Live studio Clipboard over 1 MB/);
    fails("late", 10);
    await keyTap(app, "get-clipboard");
    await toasts(app, /^Live studio No answer/);
    fails("Error: Can't open display: private-words");
    await keyTap(app, "get-clipboard");
    await toasts(app, /^Live studio Clipboard unavailable/);
    assert.doesNotMatch(await app.run("document.documentElement.outerHTML"), /private-words/, "a tool's own words are never shown");
    await app.until("!document.querySelector('[data-k=get-clipboard]')", 3_000);
    assert.deepEqual(await faults(app), [], "Paste takes its room");
    // Paste with nothing to paste, or refused, says so.
    await app.run("(navigator.clipboard.readText = () => Promise.reject(new Error('no')), true)");
    await keyTap(app, "paste");
    await toasts(app, /^Clipboard blocked/);
    await app.run("(navigator.clipboard.readText = async () => '', true)");
    await keyTap(app, "paste");
    await toasts(app, /^Clipboard empty/);
    await app.run("(delete navigator.clipboard.readText, true)");
    });

    await part("a character pasted with Ctrl held for a key is that character, and Ctrl waits on", async () => {
    await fresh();
    await toDeck(app);
    await typeLine(app, "cat > /dev/null");
    await sleep(500);
    await app.run("(navigator.clipboard.readText = async () => 'c', true)");
    await clear(app);
    await keyTap(app, "ctrl");
    await keyTap(app, "paste");
    await until(async () => (await asked(app, "terminalInput")).length > 0, 2_000, 30);
    assert.deepEqual((await asked(app, "terminalInput")).map((x) => x.bytes), ["c"], "never ^C");
    assert.equal(await app.run("document.querySelector('.tm-keys [data-k=ctrl]').dataset.mod"), "next");
    await app.run("(delete navigator.clipboard.readText, true)");
    await app.send("Input.insertText", { text: "c" });
    await until(async () => (await asked(app, "terminalInput")).length > 1, 2_000, 30);
    assert.equal((await asked(app, "terminalInput")).at(-1).bytes, "\x03", "and goes with the next key");
    });

    await part("a word held is selected; Copy, then the keys again", async () => {
    await fresh();
    await toDeck(app);
    await typeLine(app, "clear; echo; echo alpha beta-gamma delta");
    await sees(app, /^alpha beta-gamma/m);
    await sleep(300);
    const cell = await app.run(`(() => { const r = document.querySelector('.tm-view[data-active] .xterm-screen').getBoundingClientRect(), t = __pillTerminals[${J(a)}], z = t.size(), rows = t.lines().slice(t.scroll().at); const y = rows.findIndex((l) => l.startsWith('alpha beta')); return { x: r.left + (8.5 * r.width) / z.cols, y: r.top + ((y + 0.5) * r.height) / z.rows, w: r.width / z.cols }; })()`);
    await touch(app, "touchStart", cell.x, cell.y);
    await sleep(500);
    await app.until("!!document.querySelector('.tm-pick')", 2_000);
    assert.match(await app.run("document.querySelector('.tm-pick-n').textContent"), /^10 chars$/, "the word under the finger");
    await touch(app, "touchMove", cell.x + 9 * cell.w, cell.y);
    await sleep(150);
    await touch(app, "touchEnd");
    assert.match(await app.run("document.querySelector('.tm-pick-n').textContent"), /^1[2-6] chars$/, "dragged on by the cell");
    assert.equal(await panel(app), "deck", "the press it was made none of the page's");
    assert.ok(await tap(app, ".tm-pick button", /^Copy$/));
    await app.until("/Copied/.test(document.querySelector('.tm-pick')?.textContent ?? '')", 2_000);
    assert.match(await app.run("navigator.clipboard.readText()"), /^beta-gamma/);
    await app.until("!document.querySelector('.tm-pick') && !!document.querySelector('.tm-keys')", 3_000);
    await keyTap(app, "set-tools");
    await keyTap(app, "copy-screen");
    await toasts(app, /^Screen copied/);
    assert.match(await app.run("navigator.clipboard.readText()"), /alpha beta-gamma delta/);
    await keyTap(app, "select-all");
    await app.until("/lines$/.test(document.querySelector('.tm-pick-n')?.textContent ?? '')", 2_000);
    assert.ok(await tap(app, ".tm-pick button", /^Clear selection$/));
    await app.until("!document.querySelector('.tm-pick')", 2_000);
    });

    await part("the scrollback under a finger: to the pixel, on by itself, stopped by a touch, at rest on a line", async () => {
    await fresh();
    await typeLine(app, "clear; seq 1 900");
    await sees(app, /^900$/m);
    const m = await app.run("(() => { const r = document.querySelector('.tm-view[data-active] .tm-x').getBoundingClientRect(); return { x: r.left + r.width / 2, y: r.top + 40 }; })()");
    const scroll = () => app.run(`__pillTerminals[${J(a)}].scroll()`);
    const shift = () => app.run("document.querySelector('.tm-view[data-active] .xterm-screen').style.translate");
    const low = await scroll();
    await touch(app, "touchStart", m.x, m.y);
    const shifts = new Set();
    for (let i = 1; i <= 30; i++) {
      await touch(app, "touchMove", m.x, m.y + i * 5);
      shifts.add(await shift());
    }
    assert.ok(shifts.size >= 4, `the rows follow between two lines: ${J([...shifts])}`);
    const lifted = await scroll();
    assert.ok(lifted.at < low.at - 4, J({ low, lifted }));
    // A flick to end on, nothing read between its moves: at 5 px a round trip, a slow machine's finger is one that has
    // all but stopped, and the rows rightly rest where it left them.
    for (let i = 1; i <= 6; i++) await touch(app, "touchMove", m.x, m.y + 150 + i * 18);
    await touch(app, "touchEnd");
    const gone = await scroll();
    await sleep(500);
    const on = await scroll();
    assert.ok(on.at < gone.at, `it glides on once the finger is off: ${J({ lifted, gone, on })}`);
    await touch(app, "touchStart", m.x, m.y);
    await touch(app, "touchEnd");
    await sleep(300);
    const stopped = await scroll();
    await sleep(400);
    assert.deepEqual([(await scroll()).at, await shift()], [stopped.at, ""], "a touch stops it, on a line");
    // A key of the bar's is typed at the prompt: that is in sight again.
    await keyTap(app, "left");
    assert.ok(await until(async () => ((s) => s.at === s.end)(await scroll()), 1_000, 30), "the bar's keys bring the prompt back");
    // Left while it glides: it stands where it was left.
    await touch(app, "touchStart", m.x, m.y);
    for (let i = 1; i <= 12; i++) await touch(app, "touchMove", m.x, m.y + i * 18);
    await touch(app, "touchEnd");
    const c = await other(app, a);
    await go(c);
    const left = await scroll();
    await sleep(700);
    assert.deepEqual(await scroll(), left, "nothing moves out of sight");
    assert.ok(left.at > 0 && left.at < left.end, J(left));
    await go(a);
    await sleep(200);
    assert.deepEqual([(await scroll()).at, await shift()], [left.at, ""]);
    });

    await part("each width and layout: targets, nothing cut, nothing sideways; right to left, Left points left", async () => {
    // On a visit of its own: with Get clipboard there, each row is at its fullest.
    await phone();
    await revisit(a);
    holds(SECRET);
    await fresh();
    const lays = [];
    const bad = [];
    const look = async (what) => void ((f) => f.length && bad.push([what, ...f]))(await faults(app));
    const wide = () => app.run("Math.round(document.querySelector('.tm-host').getBoundingClientRect().width)");
    const sidebar = () => app.run("(document.body.dispatchEvent(new KeyboardEvent('keydown', { key: '\\\\', code: 'Backslash', ctrlKey: true, bubbles: true, cancelable: true })), true)");
    // A tablet upright twice: beside its sidebar, then with that folded.
    for (const [w, h, side, inset = 0] of [[360, 740], [390, 844], [834, 1194, "open"], [834, 1194, "folded"], [1194, 834], [844, 390], [844, 390, "", 59], [320, 640]]) {
      await phone(w, h);
      await sides(app, inset);
      await app.run("(__kb.away(), true)");
      if (side && (await wide()) > 700 === (side === "open")) (await sidebar(), await sleep(700));
      if (side) assert.ok(side === "open" ? (await wide()) < 560 : (await wide()) >= 736, `the sidebar ${side}: the terminal is ${await wide()}px`);
      if (w === 1194) (await sidebar(), await sleep(700));
      const pane = side ? `${await wide()}` : inset ? `${w}, ${inset}px either side,` : undefined;
      if ((await panel(app)) === "deck") await keyTap(app, "lower");
      await still(app);
      await look(`the bar at ${pane ?? w}x${h}`);
      await toDeck(app);
      const lay = await app.run("document.querySelector('.tm-deck').dataset.lay");
      lays.push(lay);
      for (const set of lay === "all" ? ["keys"] : Object.keys(decks)) {
        if (lay !== "all") await keyTap(app, `set-${set}`);
        await sleep(60);
        await look(`${set} at ${pane ?? w}x${h} (${lay})`);
      }
      assert.equal(await app.run("!!document.querySelector('.tm-deck [data-k=get-clipboard]')"), true, `Get clipboard is offered at ${pane ?? w}x${h}`);
      const inside = await app.run("(() => { const v = document.querySelector('.tm-view[data-active]').getBoundingClientRect(), f = document.querySelector('.tm-foot').getBoundingClientRect(); return [Math.round(f.top - v.bottom) >= 0, Math.abs(f.bottom - innerHeight) <= 1]; })()");
      if (h === 390) assert.deepEqual(await app.run("(() => { const v = document.querySelector('.tm-view[data-active]').getBoundingClientRect(); return [v.left, innerWidth - v.right].map(Math.round); })()"), [inset + 8, inset + 8], `the pane 8px in from the side inset, counted once, at ${pane ?? w}x${h}`);
      if (w > 363) {
        const edges = await app.run("(() => { const q = (s) => document.querySelector(s).getBoundingClientRect(), v = q('.tm-view[data-active]'), e = q('.tm-keys [data-k=esc]'), t = q('.tm-keys [data-k=controls]'), g = q('.tm-dk-lead > .tm-key-g'), d = q('.tm-deck [data-k=lower]'); return [e.left + 2 - v.left, v.right - t.right + 2, g.left + 2 - v.left, v.right - d.right + 2].map(Math.round); })()");
        assert.deepEqual(edges, [0, 0, 0, 0], `pane, bar and deck share one edge at ${pane ?? w}x${h}`);
      }
      if (w === 320) {
        const has = () => app.run("[...document.querySelectorAll('.tm-set button')].map((b) => b.dataset.k)");
        await keyTap(app, "set-keys");
        await sleep(60);
        for (const k of ["shift-tab", "enter", "left", "right"]) assert.ok((await has()).includes(k), `${k} on the narrowest`);
        await keyTap(app, "set-ctrl");
        await sleep(60);
        for (const k of ["ins", "del"]) assert.ok((await has()).includes(k), `${k} on the narrowest`);
      }
      assert.deepEqual(inside, [true, true], `the deck stands under the terminal, on the screen's foot, at ${pane ?? w}x${h}`);
      if (side === "open") {
        await keyTap(app, "get-clipboard");
        await toasts(app, /^Copied from Live studio/);
        assert.deepEqual(await covered(), [], "a tablet's toast in the pane's corner");
        await dismissed(app);
      }
    }
    assert.deepEqual(bad, []);
    assert.deepEqual(lays, ["pages", "pages", "pages", "pages", "all", "short", "short", "pages"]);
    await sides(app, 0);
    await phone();
    await app.run("(document.documentElement.dir = 'rtl', true)");
    await sleep(200);
    const rtl = await app.run("(() => { const x = (k) => document.querySelector('.tm-keys [data-k=' + k + ']').getBoundingClientRect().left, s = document.querySelector('.tm-keys [data-k=left] svg'); return { order: x('left') < x('up') && x('up') < x('right'), scale: getComputedStyle(s).scale, transform: getComputedStyle(s).transform }; })()");
    assert.deepEqual(rtl, { order: true, scale: "none", transform: "none" });
    await app.run("(document.documentElement.removeAttribute('dir'), true)");
    });

    await part("Restart asks before it ends a program, each time", async () => {
    for (const nth of ["once", "and once more"]) {
      await fresh();
      await typeLine(app, "sleep 600");
      await sleep(1_500);
      await toDeck(app);
      await keyTap(app, "set-tools");
      await keyTap(app, "restart");
      const asks = "[...document.querySelectorAll('[role=dialog], [role=alertdialog], dialog')].some((d) => d.getClientRects().length && /Restart terminal\\?/.test(d.textContent))";
      assert.ok(await until(() => app.run(asks), 5_000), `asked first, ${nth}`);
      const was = a;
      assert.ok(await tap(app, "[role=dialog] button, [role=alertdialog] button, dialog button", /^Restart$/));
      a = await until(async () => ((k) => (k && k !== was ? k : null))(await activeKey(app)), 20_000);
      assert.ok(a, `a new shell in its place, ${nth}`);
      await until(async () => (await textOf(app, a)) !== null, 10_000);
      assert.ok(await until(async () => !(await app.run(asks)), 3_000), "the question gone");
    }
    });

    await part("a machine only watched: its keys dim and dead, its clipboard never asked, Controls open on Tools", async () => {
    await fresh();
    rmSync(join(clip, "log"), { force: true });
    cmd(app.hub, "node.remote_commands_configure", { node: node.id, enabled: false });
    await app.until("document.querySelector('.tm-keys [data-k=esc]')?.getAttribute('aria-disabled') === 'true'", 15_000);
    await clear(app);
    await keyTap(app, "esc");
    await toDeck(app);
    assert.equal(await app.run("document.querySelector('.tm-set')?.dataset.set"), "tools");
    assert.equal(await app.run("!document.querySelector('[data-k=get-clipboard]')"), true);
    await sleep(300);
    assert.deepEqual(await asked(app, "terminalInput"), []);
    assert.deepEqual(await app.run("[...document.querySelectorAll('.tm-foot .tm-key-g')].map((g) => [g.classList.contains('tm-sets'), g.hasAttribute('data-dim')])"), [[false, true], [false, true], [true, false]], "the arrows and the modifiers dim as one; the sets do not");
    // No keyboard is brought up that could type nothing.
    assert.deepEqual(await app.run("(() => { const b = document.querySelector('[data-k=controls]'); return [b.getAttribute('aria-label'), b.textContent.trim(), !!b.querySelector('svg')]; })()"), ["Close controls", "", true]);
    await tapTerminal(app);
    await sleep(300);
    assert.deepEqual([await panel(app), await app.run("__kb.up")], ["deck", false], "a tap on the terminal");
    await keyTap(app, "controls");
    await still(app);
    assert.deepEqual([await panel(app), await app.run("__kb.up")], ["rest", false], "the way in is the way out");
    const no = await app.run(`__pill.the().terminalClipboardRead({ node: ${J(node.id)} }).then(() => 'read', (e) => String(e.message))`);
    assert.match(no, /Remote commands are off/, "the machine itself refuses, whatever a page asks");

    cmd(app.hub, "node.remote_commands_configure", { node: node.id, enabled: true });
    });

    assert.deepEqual(failed, [], "each part above");
  } catch (e) {
    const facts = await app.run(`({ hash: location.hash, panel: document.querySelector('.tm-foot')?.dataset, kb: globalThis.__kb?.up, focus: document.activeElement?.className, foot: document.querySelector('.tm-foot')?.innerText?.slice(0, 300), asked: globalThis.__asked?.slice(-12), toasts: [...document.querySelectorAll('.u-toast-item')].map((x) => x.textContent) })`).catch(String);
    console.log("page:", J(facts));
    console.log("said:", J((app.said ?? []).filter((x) => x.level === "error").slice(-15).map((x) => x.text.slice(0, 500))));
    console.log("node log:", node?.log().slice(-1500));
    throw e;
  } finally {
    await node?.stop().catch(() => {});
    await app.close();
  }
});
