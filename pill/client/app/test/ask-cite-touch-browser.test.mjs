// Words picked with a finger in an ask on its own screen. The system's Copy and Paste menu is beside them, so what the
// page offers docks at the pane's foot, where the ask's answer bar is on a tablet: it stands in the place of the bar's last
// row of buttons, as it does a composer's (dictation.css, `data-sel-dock` from SelectionMenu.tsx). What else is in the bar
// stays, a comment begun there with it, and the toolbar is told from the bar's tray, pressed or not. In a real browser on a real hub: on an iPad and a phone, for an ask's bar and a secret's; with the
// iPad's keys going down under it; with the words at a phone's own foot, or scrolled there, where it would be over them;
// and with a comment being spoken into the bar, whose controls stay in sight and take a press, the cite box open too.
// Escape is the toolbar's only while one is drawn. In the iOS and Android apps the system's menu has it, and nothing of the page's is drawn; words of a part with notes of its own are
// not offered there either.

import { test } from "node:test";
import assert from "node:assert/strict";
import { openApp } from "./browser.mjs";
import { CELLS, IN_ASK, IPADS, answerBar, askView, device, hubOf, keysDown, keysUp, key, offered, openAt, raiseAsk, select, typeInto } from "./ask-cite-lib.mjs";
import { stage } from "./dictation-inputs-lib.mjs";
import { RGB } from "./n9d-motion-lib.mjs";
import { nativeApp } from "./selection-menu-lib.mjs";

const J = JSON.stringify;
const SECRET_BAR = ".um-secret-stick>.um-secret-bar";

/** The dock against the words picked, the pane, the ask's bar and its last row of buttons, and what of the two still shows. */
const DOCK = (view, foot) => `(() => {
  const m = document.querySelector('.slm.slm-dock');
  if (!m) return null;
  const box = (e) => { const r = e.getBoundingClientRect(); return { l: Math.round(r.left), t: Math.round(r.top), r: Math.round(r.right), b: Math.round(r.bottom) }; };
  const v = ${view}, bar = [...v.querySelectorAll(${J(foot)})].at(-1);
  const seen = (e) => !!e.getClientRects().length && getComputedStyle(e).visibility !== 'hidden';
  const w = getSelection().getRangeAt(0).getBoundingClientRect();
  // The last row of buttons; an approval's words where they have a line of their own under its buttons.
  const acts = bar && [...bar.querySelectorAll('.akb-acts,.um-secret-acts,.um-secret-lks')].filter((e) => e.getBoundingClientRect().height).at(-1);
  const alone = acts?.querySelector(':scope > .lk');
  const row = alone && [...acts.querySelectorAll(':scope > .btn')].every((b) => b.getBoundingClientRect().bottom <= alone.getBoundingClientRect().top) ? alone : acts;
  const all = bar ? [...bar.querySelectorAll('button, textarea, a')].filter((e) => e.getClientRects().length) : [];
  const rest = all.filter((e) => !row?.contains(e));
  const tone = (e) => ${RGB}(getComputedStyle(e).backgroundColor);
  return { box: box(m), pane: box(v), column: box(v.querySelector('.akv-b')), words: { t: Math.round(w.top), b: Math.round(w.bottom) }, onTray: m.matches('.slm-tray'), tones: { capsule: tone(m.querySelector('.slb')), tray: bar && tone(bar) },
    bar: bar ? { box: box(bar), tray: seen(bar), row: row && box(row), shown: all.filter(seen).length, chips: [...bar.querySelectorAll('.akb-rb > .akb-i')].map(seen), inRow: all.filter((e) => row?.contains(e) && seen(e)).length, rest: rest.map((e) => ({ seen: seen(e), box: box(e) })) } : null, h: innerHeight };
})()`;
/** Two tones' contrast, 1 for the same: as numbers, since a mixed tone is written another way than a plain one. */
const contrast = (a, b) => {
  const light = (c) => c.map((v) => v / 255).map((v) => (v <= 0.04045 ? v / 12.92 : ((v + 0.055) / 1.055) ** 2.4)).reduce((n, v, i) => n + v * [0.2126, 0.7152, 0.0722][i], 0.05);
  const [x, y] = [light(a), light(b)];
  return Math.max(x, y) / Math.min(x, y);
};
/** The least a capsule stands off its tray: Dark's is 1.18 and Light's 1.20; the tone of what floats was 1 and 1.02. */
const TOLD = 1.15;
/** The toolbar at the pane's head: against the ask's title, and every button drawn there that it is over, by name. */
const HEAD = (view) => `(() => {
  const m = document.querySelector('.slm.slm-dock');
  if (!m) return null;
  const v = ${view}, r = m.getBoundingClientRect(), h = [...v.querySelectorAll('.akv-t')].find((e) => e.getBoundingClientRect().height), t = h.getBoundingClientRect();
  const seen = (e) => !!e.getClientRects().length && getComputedStyle(e).visibility !== 'hidden';
  const over = [...v.querySelectorAll('button, a')].filter(seen).filter((e) => { const b = e.getBoundingClientRect(); return b.left < r.right - 0.5 && b.right > r.left + 0.5 && b.top < r.bottom - 0.5 && b.bottom > r.top + 0.5; });
  return { inTitle: m.matches('.slm-title'), onTray: m.matches('.slm-tray'), title: { shown: seen(h), l: t.left, mid: t.top + Math.min(t.height, 44) / 2, w: t.width }, l: r.left, r: r.right, mid: (r.top + r.bottom) / 2, over: over.map((e) => (e.getAttribute('aria-label') || e.textContent.trim()) + ' ' + JSON.stringify(e.getBoundingClientRect())), buttons: [...v.querySelectorAll('button, a')].filter(seen).filter((e) => e.getBoundingClientRect().bottom < r.bottom + 40).length };
})()`;
/** In the title's place: at its start, on its middle, the title hidden for it and no button beside it covered. */
const inTitle = (h, say) => {
  assert.ok(h?.inTitle && !h.onTray && !h.title.shown, `in the title's place, the title hidden: ${say}: ${J(h)}`);
  assert.ok(Math.abs(h.l - h.title.l) <= 1 && Math.abs(h.mid - h.title.mid) <= 1, `at its start, on its middle: ${say}: ${J(h)}`);
  assert.ok(h.buttons > 0, `buttons beside it, still drawn: ${say}: ${J(h)}`);
  assert.deepEqual(h.over, [], `over no button: ${say}: ${J(h)}`);
};
const clear = (m) => m.words.b <= m.box.t || m.words.t >= m.box.b;

test("words a finger picks in an ask are offered Cite clear of the words and in its answer bar's place", { timeout: 300_000 }, async (t) => {
  const app = await openApp({ width: 834, height: 1194, threads: 1, hover: false, signal: t.signal });
  t.after(() => app.close());
  const hub = hubOf(app);
  const project = app.world.projects[0];
  hub.cmd("thread.create", { project, title: "Launch planning", harness: "claude-code" });
  const thread = hub.rows("thread").find((r) => r.title === "Launch planning").id;
  const { ask } = raiseAsk(hub, { project, thread, title: "Pick the launch week" });
  // One whose bar has a comment field, and so a mic.
  const { ask: verdict } = raiseAsk(hub, { project, thread, title: "Book the launch week", alone: true });
  const secretTitle = "Add the venue's token";
  hub.cmd("ask.raise", { thread, title: secretTitle, context: `The venue ${IN_ASK}, and its booking page needs a token.`, parts: [{ id: "s", kind: "secret", name: "venue-token", what: "A token to book the venue with", service: "The venue" }] }, thread);
  const secret = hub.rows("ask").find((a) => a.title === secretTitle)?.id;
  assert.ok(secret, "the secret ask");

  const openAsk = async (id, foot) => {
    await openAt(app, `#/p/${project}/inbox/${id}`);
    await app.until(`!!${answerBar(askView(id), foot)}`, 20_000);
  };
  const pick = async (id, block = "nearest") => {
    await app.until(select(`${askView(id)}.querySelector('.akv-b')`, IN_ASK, block), 10_000);
    await app.until(`!!${offered("Cite")}`, 5_000);
  };
  /** Opened from its row in the Inbox's list, its stepper beside Back. */
  const fromList = async (id) => {
    await openAt(app, `#/p/${project}/inbox`);
    const row = `document.querySelector(${J(`.main .akrl > li[data-ask-id="${id}"] .ar`)})`;
    await app.until(`(() => { if (${row}) return true; for (const b of document.querySelectorAll('.main .gp h2 .fw[aria-expanded=false], .main .gp .sa')) b.click(); return false; })()`, 15_000);
    await app.run(`${row}.click()`);
    await app.until(`!!${answerBar(askView(id))}`, 20_000);
  };
  /** Opened over its thread: no row of its own over the title. */
  const fromThread = async (id) => {
    await openAt(app, `#/p/${project}/t/${thread}`);
    await app.until(`!!document.querySelector('.th > .msgs')`, 20_000);
    await app.run(`__pill.go(${J({ project, screen: { kind: "needs", ask: id } })})`);
    await app.until(`!!${answerBar(askView(id))}`, 20_000);
  };
  /** In the place of the bar's last row of buttons: on its middle, that row hidden, and all else in the bar in sight, clear of it. */
  const inBar = (m, say) => {
    assert.ok(m && clear(m), `clear of the words: ${say}`);
    assert.ok(m.bar.tray && m.bar.inRow === 0, `the tray kept, its buttons hidden: ${say}`);
    assert.ok(m.bar.rest.every((c) => c.seen && (c.box.b <= m.box.t + 4 || c.box.t >= m.box.b - 4)), `what else is in the bar stays, and the capsule is off it: ${say}`);
    assert.ok(m.box.t + 4 >= m.bar.box.t && m.box.b - 4 <= m.bar.box.b, `the capsule wholly on the tray: ${say}`);
    assert.ok(Math.abs(m.box.t + m.box.b - m.bar.row.t - m.bar.row.b) <= 2, `on the row's middle: ${say}`);
    assert.ok(m.onTray && contrast(m.tones.capsule, m.tones.tray) >= TOLD, `told from the tray, ${m.tones.capsule && contrast(m.tones.capsule, m.tones.tray).toFixed(2)}: ${say}`);
    assert.ok(Math.abs(m.box.l + m.box.r - m.column.l - m.column.r) <= 2, `on the ask's middle: ${say}`);
  };

  for (const d of IPADS) {
    for (const [what, id, foot] of [["an ask", ask, ".akb"], ["a secret", secret, SECRET_BAR]]) {
      await t.test(`${d.name}: ${what}`, async () => {
        const view = askView(id);
        await device(app, d);
        await openAsk(id, foot);
        await pick(id);
        const m = await app.run(DOCK(view, foot));
        inBar(m, J(m));
        if (id === ask) assert.deepEqual(m.bar.chips, [true, true], `each question's answer still read back over the toolbar: ${J(m)}`);
        await key(app, "Escape");
        await app.until(`!document.querySelector('.slm') && !!${answerBar(view, foot)}`, 5_000);
        assert.ok((await app.run(`[...${view}.querySelectorAll(${J(`${foot} button`)})].filter((b) => b.getClientRects().length && getComputedStyle(b).visibility !== 'hidden').length`)) > 0, "let go: the bar's controls are back");
        await pick(id);
        await app.run(`${offered("Cite")}.click()`);
        await app.until(`document.activeElement?.matches('.slm.cit:not(.slm-dock) .slc textarea')`, 5_000);
        assert.equal(await app.run(`!!${view}.querySelector('[data-sel-dock]')`), false, "the cite box open: the bar is its own again");
        await key(app, "Escape");
        await app.until(`!document.querySelector('.slm')`, 5_000);
      });
    }
  }

  await t.test("an iPad's keys going down under it: it goes down with the bar", async () => {
    // On its side: upright the bar is narrow, and its field is folded to an icon.
    const d = IPADS[1];
    await device(app, d);
    const view = askView(verdict);
    await openAsk(verdict, ".akb");
    // Written in the bar, then words picked in the ask: the field lets go, and the keys go down with the toolbar up.
    await app.run(`${view}.querySelector('.akb textarea').focus()`);
    await app.run(keysUp(d.seen));
    await app.until(`document.documentElement.hasAttribute('data-u-kb')`, 5_000);
    await pick(verdict);
    const up = await app.run(DOCK(view, ".akb"));
    await new Promise((r) => setTimeout(r, 700));
    await app.run(keysDown);
    await new Promise((r) => setTimeout(r, 1_000));
    const down = await app.run(DOCK(view, ".akb"));
    inBar(down, `keys down: ${J({ up, down })}`);
    assert.ok(down.box.b > d.height - 60, `at the screen's foot: ${J({ up, down })}`);
    // At rest, then the window itself made shorter: nothing but the pane's own size says so.
    await new Promise((r) => setTimeout(r, 1_000));
    await device(app, { ...d, height: d.height - 160 });
    await new Promise((r) => setTimeout(r, 1_000));
    const shorter = await app.run(DOCK(view, ".akb"));
    inBar(shorter, `a shorter window: ${J({ down, shorter })}`);
    assert.ok(shorter.h === d.height - 160 && shorter.box.b <= shorter.h, `on the screen: ${J(shorter)}`);
  });

  await t.test("a phone, its bar at the end of the page", async () => {
    const view = askView(ask);
    await device(app, CELLS[2]);
    await openAsk(ask, ".akb");
    // Room put over the ask and under it, so its words can stand anywhere on the screen, its bar out of sight.
    await app.run(`(() => { const b = ${view}.querySelector('.akv-b'); b.style.paddingTop = '900px'; b.style.paddingBottom = '900px'; return true; })()`);
    await pick(ask, "center");
    const m = await app.run(DOCK(view, ".akb"));
    assert.ok(m && clear(m) && m.box.b <= m.h && m.box.b > m.h - 60, `at the screen's foot, clear of the words: ${J(m)}`);
    assert.ok(m.bar.box.t > m.pane.b && !m.onTray && m.bar.shown > 0, `off the bar, which is left as it is: ${J(m)}`);
    await key(app, "Escape");
    await app.until(`!document.querySelector('.slm')`, 5_000);

    // The words at the very foot.
    await pick(ask, "end");
    const low = await app.run(DOCK(view, ".akb"));
    assert.ok(low.words.b > low.pane.b - 100, `the words are at the foot: ${J(low)}`);
    assert.ok(clear(low) && low.box.t >= low.pane.t && low.box.b < low.pane.t + 100, `at the pane's head: ${J(low)}`);

    // The page scrolled under it, the words with it: down off the foot, up to the head, and back.
    const scrollTo = async (top, what = `getSelection().getRangeAt(0)`) => {
      await app.run(`(() => { const r = ${what}.getBoundingClientRect(); let s = getSelection().getRangeAt(0).startContainer.parentElement; while (s && !(s.scrollHeight > s.clientHeight + 40 && /auto|scroll/.test(getComputedStyle(s).overflowY))) s = s.parentElement; s.scrollTop += r.top - ${top}; return true; })()`);
      await new Promise((r) => setTimeout(r, 400));
      return app.run(DOCK(view, ".akb"));
    };
    // At rest first: a read still to come from its opening would place it, scrolled or not.
    await new Promise((r) => setTimeout(r, 1_000));
    const mid = await scrollTo(low.pane.t + 300);
    assert.ok(Math.abs(mid.words.t - low.pane.t - 300) < 4, `the words were scrolled: ${J(mid)}`);
    assert.ok(clear(mid) && mid.box.b > mid.h - 60, `at the foot again: ${J(mid)}`);
    const up = await scrollTo(low.pane.t + 20);
    assert.ok(clear(up) && up.box.b > up.h - 60, `the words at the head: ${J(up)}`);
    const back = await scrollTo(low.pane.b - 50);
    assert.ok(clear(back) && back.box.t < back.pane.t + 100, `the words at the foot again: ${J(back)}`);
    assert.ok(back.bar.shown > 0, `nothing of the bar hidden from the head: ${J(back)}`);
    // The bar come part up the screen: the toolbar is over it at the foot. Then the whole of it: in its row.
    const part = await scrollTo(low.pane.b - 30, `${view}.querySelector('.akb')`);
    assert.ok(part.box.b > part.h - 60 && part.bar.row.b > part.pane.b && part.bar.shown === 0 && !part.onTray, `over a bar only part up: ${J(part)}`);
    const whole = await scrollTo(0, `${view}.querySelector('.akb')`);
    inBar(whole, `the end of the page: ${J(whole)}`);
    assert.deepEqual(whole.bar.chips, [true, true], `each question's answer still read back over the toolbar: ${J(whole)}`);
  });

  await t.test("a comment begun in the bar stays in sight, and a press on the toolbar over its tray shows", async () => {
    for (const mode of ["ink", "paper"]) {
      const view = askView(verdict);
      await device(app, IPADS[1]);
      await openAt(app, `#/p/${project}/inbox/${verdict}`, { mode });
      await app.until(`!!${answerBar(view)}`, 20_000);
      const field = `${view}.querySelector('.akb textarea')`;
      await app.run(typeInto(field, "The first one, if the film is cut by then"));
      await pick(verdict);
      const m = await app.run(DOCK(view, ".akb"));
      inBar(m, `${mode}: ${J(m)}`);
      const kept = await app.run(`(() => { const f = ${field}, r = f.getBoundingClientRect(); return { words: f.value, seen: getComputedStyle(f).visibility, onTop: document.elementFromPoint(r.left + 40, r.top + r.height / 2) === f }; })()`);
      assert.deepEqual(kept, { words: "The first one, if the film is cut by then", seen: "visible", onTop: true }, mode);
      const at = await app.run(`(() => { const r = ${offered("Cite")}.getBoundingClientRect(); return [r.left + r.width / 2, r.top + r.height / 2]; })()`);
      const mouse = (type, [x, y], buttons) => app.send("Input.dispatchMouseEvent", { type, x, y, button: "left", buttons, clickCount: 1 });
      await mouse("mousePressed", at, 1);
      await new Promise((r) => setTimeout(r, 400));
      const press = await app.run(`(() => { const b = ${offered("Cite")}; return { active: b.matches(':active'), button: getComputedStyle(b).backgroundColor, capsule: getComputedStyle(b.closest('.slb')).backgroundColor }; })()`);
      await mouse("mouseMoved", [at[0], 20], 1);
      await mouse("mouseReleased", [at[0], 20], 0);
      assert.ok(press.active && press.button !== press.capsule && press.button !== "rgba(0, 0, 0, 0)", `${mode}: pressed: ${J(press)}`);
      await app.run(typeInto(field, ""));
    }
  });

  await t.test("a phone's bar at the end of its page: the toolbar in its last row, the button over it in sight", async () => {
    const view = askView(secret);
    await device(app, CELLS[2]);
    await openAsk(secret, SECRET_BAR);
    await pick(secret);
    const m = await app.run(DOCK(view, SECRET_BAR));
    inBar(m, J(m));
    assert.ok(m.bar.rest.length > 0, `its main button is over the row: ${J(m)}`);
  });

  await t.test("docked and at rest, the page is not read again and again", async () => {
    await app.send("Page.bringToFront");
    for (const d of [IPADS[0], CELLS[2]]) {
      await device(app, d);
      await openAsk(ask, ".akb");
      await pick(ask);
      await new Promise((r) => setTimeout(r, 1_000));
      const reads = await app.run(`(async () => {
        const was = document.getSelection;
        let n = 0, frames = 0;
        document.getSelection = function () { n++; return was.call(document); };
        const end = performance.now() + 1000;
        while (performance.now() < end) await new Promise((r) => requestAnimationFrame(() => (frames++, r())));
        delete document.getSelection;
        return { n, frames };
      })()`);
      assert.ok(reads.frames > 10 && reads.n <= 3, `${d.name}: the selection read ${reads.n} times in a second of ${reads.frames} frames`);
      await key(app, "Escape");
      await app.until(`!document.querySelector('.slm')`, 5_000);
    }
  });

  await t.test("a comment being spoken into the bar keeps its controls, the toolbar elsewhere", async () => {
    const view = askView(verdict);
    const bar = `${view}.querySelector('.akb')`;
    const done = `${bar}.querySelector('.vcb-done')`;
    const pressable = `(() => { const d = ${done}; if (!d) return false; const r = d.getBoundingClientRect(); return getComputedStyle(d).visibility === 'visible' && d.contains(document.elementFromPoint(r.left + r.width / 2, r.top + r.height / 2)); })()`;
    for (const d of IPADS) {
      await device(app, d);
      await openAsk(verdict, ".akb");
      await stage(app, bar, "recording");
      await app.until(`!!${done}`, 10_000);
      await pick(verdict);
      const m = await app.run(DOCK(view, ".akb"));
      assert.ok(clear(m) && m.box.b <= m.bar.box.t, `${d.name}: off the words and the bar: ${J(m)}`);
      assert.equal(await app.run(pressable), true, `${d.name}: the recording can be stopped: ${J(m)}`);
      assert.equal(await app.run(`!!${bar}.querySelector('[data-sel-dock]')`), false, `${d.name}: nothing in the bar hidden`);
      inTitle(await app.run(HEAD(view)), d.name);

      // The cite box over the keys: over the bar, not on it.
      await app.run(`${offered("Cite")}.click()`);
      await app.until(`document.activeElement?.matches('.slm.cit .slc textarea')`, 5_000);
      await app.run(keysUp(d.seen));
      await app.until(`document.documentElement.hasAttribute('data-u-kb')`, 5_000);
      await new Promise((r) => setTimeout(r, 700));
      const box = await app.run(`(() => { const c = document.querySelector('.slm.cit').getBoundingClientRect(), b = ${bar}.getBoundingClientRect(); return { t: c.top, b: c.bottom, bar: b.top }; })()`);
      assert.ok(box.t >= 0 && box.b <= box.bar, `${d.name}: the cite box whole, over the bar: ${J(box)}`);
      assert.equal(await app.run(pressable), true, `${d.name}: and the recording can be stopped still`);
      await key(app, "Escape");
      await app.until(`!document.querySelector('.slm')`, 5_000);
      await app.run(keysDown);
      await app.until(`!document.documentElement.hasAttribute('data-u-kb')`, 5_000);

      // Its words in while the toolbar is up: the caret goes to them, so the ask's words are let go, the toolbar with them.
      await pick(verdict);
      await stage(app, bar, null, "and by Thursday");
      await app.until(`!${done} && !document.querySelector('.slm') && document.activeElement === ${bar}.querySelector('textarea')`, 10_000);
      const after = await app.run(`({ words: document.activeElement.value, hidden: !!${view}.querySelector('[data-sel-dock]'), buttons: [...${bar}.querySelectorAll('.akb-acts .btn')].map((b) => getComputedStyle(b).visibility) })`);
      assert.ok(after.words.endsWith("and by Thursday") && !after.hidden && after.buttons.length >= 2 && after.buttons.every((v) => v === "visible"), `${d.name}, the recording over: ${J(after)}`);
      await app.run(typeInto(`${bar}.querySelector('textarea')`, ""));
    }
  });

  await t.test("at the head the toolbar is in the title's place, over no button, however the ask was opened", async () => {
    const view = askView(verdict);
    const bar = `${view}.querySelector('.akb')`;
    await device(app, IPADS[0]);
    for (const [how, open] of [["from the Inbox's list", fromList], ["over its thread", fromThread]]) {
      await open(verdict);
      await stage(app, bar, "recording");
      await app.until(`!!${bar}.querySelector('.vcb-done')`, 10_000);
      await pick(verdict);
      const m = await app.run(DOCK(view, ".akb"));
      assert.ok(clear(m), `${how}: clear of the words: ${J(m)}`);
      inTitle(await app.run(HEAD(view)), how);
      // The recording dropped with the focus on the toolbar, so the words stay picked: the bar is the toolbar's again.
      await app.run(`${offered("Cite")}.focus({ preventScroll: true })`);
      await stage(app, bar, null);
      await app.until(`!!${bar}.querySelector('[data-sel-dock]')`, 5_000).catch(async () => assert.fail(`${how}: the toolbar did not go back to the bar: ${J(await app.run(DOCK(view, ".akb")))}`));
      await new Promise((r) => setTimeout(r, 400));
      const after = await app.run(DOCK(view, ".akb"));
      inBar(after, `${how}, the recording dropped: ${J(after)}`);
      assert.equal(await app.run(`getComputedStyle([...${view}.querySelectorAll('.akv-t')].find((e) => e.getBoundingClientRect().height)).visibility`), "visible", `${how}: the title is back`);
      await key(app, "Escape");
      await app.until(`!document.querySelector('.slm')`, 5_000);
    }
    // A phone, and a narrow one: the words at the screen's foot with the page at its top.
    for (const width of [390, 360]) {
      await device(app, { ...CELLS[2], width });
      await openAsk(ask, ".akb");
      await app.run(`(() => { const v = ${askView(ask)}, b = v.querySelector('.akv-b'), w = document.createTreeWalker(b, NodeFilter.SHOW_TEXT); let n; while ((n = w.nextNode()) && !n.textContent.includes(${J(IN_ASK)})); b.style.paddingTop = Math.round(innerHeight - 60 - n.parentElement.getBoundingClientRect().bottom) + 'px'; b.style.paddingBottom = '900px'; return true; })()`);
      await pick(ask);
      const m = await app.run(DOCK(askView(ask), ".akb"));
      assert.ok(clear(m) && m.words.b > m.pane.b - 130, `${width}: the words at the foot: ${J(m)}`);
      inTitle(await app.run(HEAD(askView(ask))), `a phone ${width} wide`);
    }
  });

  await t.test("a phone's approval with Always: its buttons stay, and Answer in words gives its line up", async () => {
    const title = "Send the launch email";
    hub.cmd("ask.raise", { thread, title, context: `The venue ${IN_ASK}, and the announcement goes out once this is approved.`, gate: "outside", parts: [{ id: "p", kind: "approve", action: "Send the launch email", does: "Sends it to the beta list.", where: "The team's mail account", undo: "It cannot be unsent." }] }, thread);
    const id = hub.rows("ask").find((a) => a.title === title)?.id;
    assert.ok(id, "the ask with Always");
    const view = askView(id);
    await device(app, CELLS[2]);
    await openAsk(id, ".akb");
    // The end of the page, where its whole bar is.
    await app.run(`(${view}.querySelector('.akb-acts > .lk').scrollIntoView({ block: 'end' }), true)`);
    await app.until(select(`${view}.querySelector('.akv-b')`, IN_ASK, "nearest"), 10_000);
    await app.until(`!!${offered("Cite")}`, 5_000);
    await app.run(`(${view}.querySelector('.akb').scrollIntoView({ block: 'end' }), true)`);
    await new Promise((r) => setTimeout(r, 600));
    const m = await app.run(DOCK(view, ".akb"));
    const said = await app.run(`(() => { const a = ${view}.querySelector('.akb-acts'), see = (e) => getComputedStyle(e).visibility; return { buttons: [...a.querySelectorAll(':scope > .btn')].map((b) => [b.textContent.trim(), see(b)]), words: see(a.querySelector(':scope > .lk')) }; })()`);
    assert.deepEqual(said.buttons.map(([, v]) => v), ["visible", "visible", "visible"], `Approve, Always and Decline stay: ${J(said)}`);
    assert.ok(said.buttons.some(([w]) => w === "Always") && said.words === "hidden", J(said));
    assert.ok(m.onTray && Math.abs(m.box.t + m.box.b - m.bar.row.t - m.bar.row.b) <= 2, `on the words' own line: ${J(m)}`);
    inBar(m, J(m));
  });

  await t.test("with nothing drawn, Escape is the ask's own", async () => {
    // A thread that takes no messages has no Cite, and a passage is no term: the page draws no toolbar.
    hub.cmd("thread.create", { project, title: "A helper with a question", harness: "claude-code", parent: { thread, as: "helper" } });
    const helper = hub.rows("thread").find((r) => r.title === "A helper with a question").id;
    const its = raiseAsk(hub, { project, thread: helper, title: "Which week did the helper mean", as: null });
    await device(app, IPADS[0]);
    // From its row in the Inbox: an ask opened there has Escape go back to the list, one opened by its address has none.
    await fromList(its.ask);
    const view = askView(its.ask);
    const long = "The venue holds both weeks until Friday, and the team needs to know which one to plan for.";
    await app.until(select(`${view}.querySelector('.akv-b')`, long, "nearest"), 10_000);
    await new Promise((r) => setTimeout(r, 500));
    assert.deepEqual(await app.run(`({ menu: !!document.querySelector('.slm'), picked: getSelection().toString() })`), { menu: false, picked: long }, "words are picked, and nothing is offered");
    await key(app, "Escape");
    await app.until(`!${view} && location.hash.endsWith('/inbox')`, 5_000).catch(async () => assert.fail(`the first Escape did not go back to the list: ${await app.run("location.hash")}`));
  });

  for (const kind of ["ios", "android"]) {
    await t.test(`the ${kind} app: in the system's menu, never on words with notes of their own`, async () => {
      const added = (await app.send("Page.addScriptToEvaluateOnNewDocument", { source: nativeApp(kind) })).identifier;
      try {
        const view = askView(ask);
        await device(app, kind === "ios" ? IPADS[0] : CELLS[2]);
        await openAsk(ask, ".akb");
        const words = select(`${view}.querySelector('.akv-b')`, IN_ASK, "nearest");
        await app.until(words, 10_000);
        await app.until(`window.__told.at(-1)?.cite === true`, 5_000);
        await new Promise((r) => setTimeout(r, 400));
        assert.deepEqual(await app.run(`({ page: !!document.querySelector('.slm'), dock: !!${view}.querySelector('[data-sel-dock]') })`), { page: false, dock: false });
        await app.run(`window.__fire('selectionAction', { action: 'cite' })`);
        await app.until(`document.activeElement?.matches('.slm.cit .slc textarea')`, 5_000);
        assert.ok((await app.run(`document.querySelector('.slm .ctq').textContent`)).includes(IN_ASK));
        await key(app, "Escape");
        await app.until(`!document.querySelector('.slm')`, 5_000);
        // As in a pinned file: the same words, their place marked as one with notes of its own.
        await app.run(`(getSelection().removeAllRanges(), ${view}.querySelector('.akv-b').firstElementChild.classList.add('akp-file'), true)`);
        await app.until(`window.__told.at(-1)?.cite === false`, 5_000);
        const n = await app.run(`window.__told.length`);
        assert.ok(await app.run(words));
        await new Promise((r) => setTimeout(r, 400));
        assert.deepEqual(await app.run(`window.__told.slice(${n})`), [], "never offered");
      } finally {
        await app.send("Page.removeScriptToEvaluateOnNewDocument", { identifier: added });
      }
    });
  }
});
