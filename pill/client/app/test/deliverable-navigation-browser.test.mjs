// A file's way out and its way along (wiki ux/deliverable-navigation), on the running app: a real hub, a real Chrome. No
// trail in any Deliverable bar; `×`, `‹` and `›` at its start, always pressable, 44px under a finger; steps that keep a
// pinned file as it was, stop at both ends, and never leave what is under the file live or move it.
//
//   CHROME=… node --test test/deliverable-navigation-browser.test.mjs   (needs target/release/pill-hub and a vite build)

import { test } from "node:test";
import assert from "node:assert/strict";
import { existsSync, mkdtempSync, readdirSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { HUB } from "./deliverables-seed.mjs";
import { SYNC_ALIAS } from "./sync-alias.mjs";

const J = JSON.stringify;
const skip = (!existsSync(HUB) || !process.env.CHROME) && "needs target/release/pill-hub and CHROME";
const noted = [];

/** The bar held to what is so of it everywhere: no trail, `×` and the steps each reached by a press, nothing over anything. */
function sound(m, at, { finger = false, steps = true, close = true } = {}) {
  assert.ok(m, `${at}: a bar`);
  assert.equal(m.trail, 0, `${at}: no trail`);
  for (const is of [...(close ? ["close"] : []), ...(steps ? ["step-1", "step1"] : [])]) {
    const b = m.buttons.filter((x) => x.is === is);
    assert.equal(b.length, 1, `${at}: one ${is}: ${J(m.buttons.map((x) => x.is))}`);
    assert.ok(b[0].hit, `${at}: a press reaches ${is}: ${J(b[0])}`);
    if (finger) assert.ok(b[0].w >= 43.9 && b[0].h >= 43.9, `${at}: a finger's ${is}: ${J(b[0])}`);
  }
  assert.deepEqual(m.over, [], `${at}: nothing over anything ${J(m.buttons)}`);
  assert.ok(m.past <= 1 && m.page <= 0, `${at}: nothing past the bar or the page: ${J([m.past, m.page])}`);
  noted.push({ at, name: m.name, room: m.room, wide: m.wide, height: m.height, glyph: m.glyph, count: m.count });
}

/** The page's messages to the sync worker that name a read, held on the way until let go: a file stays looked up, or opening. */
const HOLD = `(() => {
  const real = Worker.prototype.postMessage, on = new Set();
  let held = [];
  window.__hold = {
    on: (...reads) => reads.forEach((r) => on.add(r)),
    count: (read) => held.filter((h) => h.read === read).length,
    off: (...reads) => {
      reads.forEach((r) => on.delete(r));
      const go = held.filter((h) => reads.includes(h.read));
      held = held.filter((h) => !reads.includes(h.read));
      for (const h of go) real.apply(h.to, h.args);
    },
  };
  Worker.prototype.postMessage = function (...args) {
    let said = "";
    try { said = JSON.stringify(args[0]) ?? ""; } catch {}
    const read = [...on].find((r) => said.includes('"' + r + '"'));
    return read ? void held.push({ read, to: this, args }) : real.apply(this, args);
  };
  return true;
})()`;
const LOOKUP = "deliverables.list", OPENING = "files.stream_ticket";

test("a mouse: every host's bar, and what a step does there", { skip, timeout: 900_000 }, async (t) => {
  const { BAR, DLV, LARGEST, MEASURE, PLACES, openWorld, sleep } = await import("./deliverable-navigation-world.mjs");
  const s = await openWorld({ signal: t.signal });
  const { app, w, n, go, press, key, shows, el, size } = s;
  const name = (k) => w.files[k].name;
  const bar = async (at, how) => {
    const m = await app.run(MEASURE);
    sound(m, at, how);
    return m;
  };
  const CLOSE = `${BAR} .dlv-close`, NEXT = `${BAR} [data-step="1"]`, PREV = `${BAR} [data-step="-1"]`;
  const focus = `(document.activeElement?.dataset?.step ?? (document.activeElement?.matches(".dlv-title") ? "name" : document.activeElement?.tagName))`;
  try {
    await t.test("an ask: a step keeps every file as it was, the ask behind stays out of reach, and × lands on the last one's tab", async () => {
      await go({ kind: "needs", ask: n.ask });
      await app.until(`document.querySelectorAll(".akpin .akp-slot section.dlv").length === 4`, 60_000);
      await shows(name("md"), "panel");
      await app.run(`([...document.querySelectorAll(".akpin section.dlv")].forEach((e, i) => (e.__mount = i + 1)), true)`);
      await press(".akpin .dlv-expand");
      await shows(name("md"), "fullpage");
      await bar("ask, Expanded");
      await app.run(`((e) => { e.scrollTop = 60; return true; })([...document.querySelector(${J(`${DLV}[data-placement=fullpage]`)}).querySelectorAll("*")].find((e) => e.scrollHeight > e.clientHeight + 80 && /auto|scroll/.test(getComputedStyle(e).overflowY)))`);
      const scrolled = `[...document.querySelectorAll(".akpin section.dlv")].find((e) => e.__mount === 1).querySelectorAll("*").values().map((e) => e.scrollTop).reduce((a, b) => Math.max(a, b), 0)`;
      assert.equal(await app.run(scrolled), 60);
      // Everything outside the open file is inert, before a step and after each.
      const live = `[...document.querySelectorAll(".akv button, .akv a[href], .akv textarea, .col button, .sh button")].filter((e) => e.getClientRects().length && !e.closest("[inert]") && !e.closest(".akp-file:is([data-placement=fullpage],[data-placement=compare])")).length`;
      assert.equal(await app.run(live), 0, "the ask is out of reach under the file");
      await press(NEXT);
      await shows(name("xlsx"), "fullpage");
      assert.equal(await app.run(live), 0, "and still is under the next one");
      assert.equal(await app.run(focus), "name", "a pointer's step: the name is read out");
      assert.equal(await app.run(`document.querySelectorAll(".akp-file[data-placement=fullpage]").length`), 1);
      // An edit in this one, then on and back.
      await app.until(`!!document.querySelector(${J(`${DLV}[data-placement=fullpage] .dlv-grid td[data-cell="1:1"]`)})`, 60_000);
      await press(PREV);
      await shows(name("md"), "fullpage");
      assert.deepEqual(await app.run(`({ mount: ${el(`${DLV}[data-placement=fullpage]`)}.__mount, at: ${scrolled} })`), { mount: 1, at: 60 }, "the same mount, scrolled where it was");
      assert.equal(await app.run(`document.querySelector(${J(PREV)}).disabled`), true, "nothing before the first");
      // From the name, where the pointer's step left it: the first key's step has the focus on its button already.
      assert.equal(await app.run(focus), "name");
      for (const k of ["xlsx", "pdf"]) {
        await key("ArrowRight");
        await shows(name(k), "fullpage");
        assert.equal(await app.run(focus), "1", `${k}: a key's step stands on the button pressed`);
      }
      await key("ArrowRight");
      await shows(name("docx"), "fullpage");
      assert.equal(await app.run(focus), "-1", "at the end, a key's step stands on the other one");
      assert.equal(await app.run(`document.querySelector(${J(NEXT)}).disabled`), true);
      await press(CLOSE);
      await app.until(`!document.querySelector(".akp-file[data-placement=fullpage]")`, 10_000);
      await shows(name("docx"), "panel");
      assert.equal(await app.run(`document.querySelector(".akpin [role=tab][aria-selected=true]")?.textContent.trim()`), name("docx"), "the last file's tab");
      assert.deepEqual(await app.run(`[...document.querySelectorAll(".akpin section.dlv")].map((e) => e.__mount)`), [1, 2, 3, 4], "nothing was mounted again");
      // (What a move draws over the page is inert too, and goes with the move; where a surface waits for its host always is.)
      const inert = `[...document.querySelectorAll("[inert]:not(.dlv-park)")]`;
      await app.until(`${inert}.length === 0`, 3_000).catch(async () => assert.fail(`and the ask is live again: ${await app.run(`JSON.stringify(${inert}.map((e) => [e.tagName, String(e.className), e.parentElement?.className]))`)}`));
    });

    await t.test("an ask, unsaved edits: a step on and back finds them", async () => {
      await go({ kind: "needs", ask: n.ask });
      await app.until(`!!document.querySelector(".akpin [role=tab]")`, 30_000);
      await app.run(`([...document.querySelectorAll(".akpin [role=tab]")].find((e) => e.textContent.includes(${J(name("xlsx"))})).click(), true)`);
      await shows(name("xlsx"), "panel");
      await press(".akpin .akp-slot:not([data-away]) .dlv-expand");
      await shows(name("xlsx"), "fullpage");
      const OPEN = `${DLV}[data-placement=fullpage]`;
      const INPUT = `${OPEN} .dlv-formula input[aria-label="Cell contents"]`;
      await app.until(`!!document.querySelector(${J(`${OPEN} .dlv-grid td[data-cell="1:1"]`)})`, 60_000);
      await press(`${OPEN} .dlv-grid td[data-cell="1:1"]`);
      await app.until(`((i) => !!i && !i.disabled)(document.querySelector(${J(INPUT)}))`, 20_000);
      await app.run(`(document.querySelector(${J(INPUT)}).focus(), document.querySelector(${J(INPUT)}).select(), true)`);
      await app.send("Input.insertText", { text: "73173" });
      await key("Enter");
      const cell = `document.querySelector(${J(`${OPEN} .dlv-grid td[data-cell="1:1"]`)})?.textContent.replace(/\\D/g, "")`;
      await app.until(`${cell} === "73173"`, 10_000);
      await press(NEXT);
      await shows(name("pdf"), "fullpage");
      await press(PREV);
      await shows(name("xlsx"), "fullpage");
      assert.equal(await app.run(cell), "73173");
      // From the grid itself an arrow is the file's own.
      await press(`${OPEN} .dlv-grid td[data-cell="1:1"]`);
      await key("ArrowRight");
      await sleep(400);
      assert.equal(await app.run(`${el(OPEN)}.getAttribute("aria-label")`), name("xlsx"));
      await press(CLOSE);
      await app.until(`!document.querySelector(".akp-file[data-placement=fullpage]")`, 10_000);
    });

    await t.test("a Quick review: Right at the last file does not move the ask", async () => {
      await go({ kind: "needs" });
      await app.until(`!!document.querySelector(".akn-review, [data-review-start], .main.akn button")`, 20_000);
      const begin = `[...document.querySelectorAll(".main.akn button")].find((b) => /quick review/i.test(b.getAttribute("aria-label") ?? b.textContent))`;
      await app.until(`!!${begin}`, 20_000);
      await app.run(`(${begin}.click(), true)`);
      const shown = `document.querySelector(".main.akv[data-ask]")?.dataset.ask`;
      await app.until(`!!${shown}`, 20_000);
      // To the ask with the files, by the queue's own key.
      for (let i = 0; i < 40 && (await app.run(shown)) !== n.ask; i++) {
        await key("ArrowRight");
        await sleep(400);
      }
      assert.equal(await app.run(shown), n.ask, "the queue holds the ask");
      await app.until(`!!document.querySelector(".akpin .dlv-expand")`, 30_000);
      await press(".akpin .akp-slot:not([data-away]) .dlv-expand");
      await app.until(`!!document.querySelector(".akp-file[data-placement=fullpage]")`, 10_000);
      await app.run(`(document.activeElement?.blur?.(), true)`);
      for (let i = 0; i < 6; i++) {
        await key("ArrowRight");
        await sleep(500);
        await app.run(`(document.activeElement?.blur?.(), true)`);
      }
      assert.deepEqual(await app.run(`({ ask: ${shown}, end: document.querySelector(${J(NEXT)})?.disabled })`), { ask: n.ask, end: true });
      await press(CLOSE);
      await key("Escape");
    });

    await t.test("a notice: its files in their tabs' order, one never yet near the screen too", async () => {
      await go({ kind: "needs", notice: n.notice });
      await app.until(`!!document.querySelector(".akn-file .dlv-expand")`, 60_000);
      await press(".akp-slot:not([data-away]) .dlv-expand");
      await shows(name("docx"), "fullpage");
      await bar("notice, Expanded");
      await press(NEXT);
      await shows(name("md"), "fullpage");
      assert.equal(await app.run(focus), "name");
      await key("ArrowRight");
      await shows(name("xlsx"), "fullpage");
      assert.equal(await app.run(focus), "-1", "a key's step from the name: on the way back, at the end");
      const live = `[...document.querySelectorAll(".akv button, .col button")].filter((e) => e.getClientRects().length && !e.closest("[inert]") && !e.closest(".akp-file[data-placement=fullpage]")).length`;
      assert.equal(await app.run(live), 0, "the notice is out of reach");
      await press(CLOSE);
      await app.until(`!document.querySelector(".akp-file[data-placement=fullpage]")`, 10_000);
      assert.equal(await app.run(`document.querySelector(".akpin [role=tab][aria-selected=true]")?.textContent.trim()`), name("xlsx"));
    });

    await t.test("Files: a filtered, size-sorted folder steps in that order, Back returns to the folder", async () => {
      await go({ kind: "files", node: n.node, path: n.dir }, null);
      const row = (f) => `document.querySelector(${J(`.fx-t [data-path$="/${f}"] .fx-n`)})`;
      await app.until(`!!${row(LARGEST[0])}`, 30_000);
      const dir = await app.run("location.hash");
      // Largest first.
      const sort = `document.querySelector(".fx-t th.fx-sz")`;
      for (let i = 0; i < 3 && (await app.run(`${sort}.getAttribute("aria-sort")`)) !== "descending"; i++) await app.run(`(${sort}.querySelector("button").click(), true)`), await sleep(150);
      const field = `document.querySelector(".fx-find input")`;
      await app.run(`(() => { const f = ${field}; f.focus(); f.value = "plan"; f.dispatchEvent(new Event("input", { bubbles: true })); return true; })()`);
      const walk = LARGEST;
      await app.until(`document.querySelectorAll(".fx-t tbody tr").length === ${walk.length + 1}`, 5_000);
      await app.run(`(${row(walk[0])}.click(), true)`);
      await shows(walk[0], "panel");
      const m = await bar("Files, beside the list");
      assert.deepEqual(m.count, [`1 / ${walk.length}`], "folders are not counted");
      await press(`${BAR} .dlv-expand`);
      await shows(walk[0], "fullpage");
      for (const f of walk.slice(1)) {
        await press(NEXT);
        // The bar stands all the while, over a file still being looked up too.
        assert.ok(await app.run(`!!${el(".dlv-bar .dlv-sibs")}`), "the way on never goes");
        await shows(f, "fullpage");
      }
      assert.equal(await app.run(`document.querySelector(${J(NEXT)}).disabled`), true);
      await bar("Files, Expanded");
      await press(`${BAR} .dlv-beside`);
      await shows(walk.at(-1), "panel");
      assert.equal(await app.run(`document.querySelector(".fx-t tr[data-selected]")?.dataset.path.split("/").pop()`), walk.at(-1), "the list follows");
      assert.equal(await app.run(`${field}.value`), "plan", "still filtered");
      await press(`${BAR} .dlv-expand`);
      await shows(walk.at(-1), "fullpage");
      await press(CLOSE);
      await app.until(`!document.querySelector(".fx-read") && location.hash === ${J(dir)}`, 10_000);
      await app.until(`document.activeElement === ${row(walk.at(-1))}`, 5_000);
      await app.run(`(${row(walk[0])}.click(), true)`);
      await shows(walk[0], "panel");
      await press(NEXT);
      await shows(walk[1], "panel");
      await app.run("(history.back(), true)");
      await app.until(`location.hash === ${J(dir)} && !document.querySelector(".fx-read")`, 10_000);
    });

    await t.test("Files: a step focused while what the file is is looked up keeps the focus in the file's own bar", async () => {
      await go({ kind: "files", node: n.node, path: n.dir }, null);
      const row = (f) => `document.querySelector(${J(`.fx-t [data-path$="/${f}"] .fx-n`)})`;
      // The folder whole again: it may still be filtered from before.
      await app.until(`!!document.querySelector(".fx-find input")`, 30_000);
      await app.run(`((f) => { f.value = ""; return f.dispatchEvent(new Event("input", { bubbles: true })); })(document.querySelector(".fx-find input"))`);
      await app.until(`!!${row("take-02.txt")} && !document.querySelector(".dlv-bar")`, 30_000);
      // Focused as soon as it is drawn: that bar goes in a moment.
      await app.run(`(() => {
        window.__took = false;
        const look = new MutationObserver(() => {
          const step = document.querySelector('.fx-read .dlv-state-shell [data-step="1"]:not(:disabled)');
          step?.focus();
          if (step && document.activeElement === step) (window.__took = true), look.disconnect();
        });
        look.observe(document.body, { childList: true, subtree: true, attributes: true, attributeFilter: ["disabled"] });
        ${row("take-02.txt")}.click();
        return true;
      })()`);
      await shows("take-02.txt", "panel");
      assert.equal(await app.run("window.__took"), true, "focused in the bar standing in");
      await app.until(`${focus} === "1"`, 5_000).catch(async () => assert.fail(`the focus is on ${await app.run(focus)}`));
    });

    await t.test("Files: a step to the next file puts the focus in that file's bar: a pointer's on its name, a key's on Next", async () => {
      await go({ kind: "files", node: n.node, path: n.dir }, null);
      const row = `document.querySelector('.fx-t [data-path$="/take-02.txt"] .fx-n')`;
      await app.until(`!!${row} && !document.querySelector(".dlv-bar")`, 30_000);
      await app.run(`(${row}.click(), true)`);
      await shows("take-02.txt", "panel");
      const lands = async (f, on, how) => {
        await app.until(`${el(DLV)}?.getAttribute("aria-label") !== ${J(f)}`, 30_000);
        const now = await app.run(`${el(DLV)}?.getAttribute("aria-label")`);
        await app.until(`${focus} === ${J(on)} && !!document.activeElement.closest(".dlv")`, 5_000).catch(async () => assert.fail(`${how}, on ${now}: the focus is on ${await app.run(focus)}`));
      };
      await press(NEXT);
      await lands("take-02.txt", "name", "a pointer's step");
      const at = await app.run(`${el(DLV)}.getAttribute("aria-label")`);
      await app.run(`(${el(NEXT)}.focus(), true)`);
      await key("Enter");
      await lands(at, "1", "a key's step");
    });

    await t.test("Files: a step focused while a file opens goes with that file: closed or left for another, it is never put back later", async (t) => {
      const sel = (f) => `.fx-page [data-path$="/${f}"] .fx-n`;
      const row = (f) => el(sel(f));
      // Another file than the last one looked up, each time: Files keeps that one's answer, and opens it with no lookup's bar.
      let turn = 0;
      const another = () => ["take-03.txt", "take-02.txt"][turn++ % 2];
      const folder = async () => {
        await go({ kind: "files", node: n.node, path: n.dir }, null);
        await app.until(`!!document.querySelector(".fx-find input")`, 30_000);
        await app.run(`((f) => { f.value = ""; return f.dispatchEvent(new Event("input", { bubbles: true })); })(document.querySelector(".fx-find input"))`);
        await app.until(`!!${row("take-02.txt")} && !document.querySelector(".dlv-bar")`, 30_000);
      };
      const letGo = () => app.run(`(__hold.off(${J(LOOKUP)}, ${J(OPENING)}), true)`);
      const standIn = `.dlv-state-shell [data-step="1"]:not(:disabled)`;
      /** What `act` opens, held at its lookup with Next focused in the bar standing in; then, for OPENING, held as it opens, its bar's focus on `on`. */
      const heldAt = async (at, act, on = "1") => {
        await app.run(`(__hold.on(${J(LOOKUP)}, ${J(OPENING)}), true)`);
        await act();
        await app.until(`((b) => { b?.focus(); return !!b && document.activeElement === b && __hold.count(${J(LOOKUP)}) > 0 && __hold.count(${J(OPENING)}) === 0; })(${el(standIn)})`, 10_000);
        if (at === LOOKUP) return;
        await app.run(`(__hold.off(${J(LOOKUP)}), true)`);
        await app.until(`__hold.count(${J(OPENING)}) > 0 && !!${el(standIn)} && !!document.activeElement.closest(".dlv-state-shell") && ${focus} === ${J(on)}`, 10_000).catch(async () =>
          assert.fail(`held as it opens: ${J(await app.run(`({ held: __hold.count(${J(OPENING)}), bar: !!${el(standIn)}, focus: ${focus} })`))}`),
        );
      };
      const open = (f) => app.run(`(${row(f)}.click(), true)`);
      /** Opened again where the list gives way to it, so nothing has the focus: it goes to the name, and stays there. */
      const opensOnName = async (f, placement, at) => {
        await open(f);
        await shows(f, placement);
        await app.until(`["1", "-1", "name"].includes(${focus})`, 10_000);
        await sleep(300);
        assert.equal(await app.run(focus), "name", at);
      };
      await app.run(HOLD);
      try {
        for (const [where, width, height, mobile, placement] of [["a narrow pane", 900, 900, false, "panel"], ["a phone", 390, 844, true, "mobile"]]) {
          for (const at of [LOOKUP, OPENING]) {
            for (const way of ["×", "Back"]) {
              await t.test(`${where}: closed by ${way} while ${at === LOOKUP ? "looked up" : "opening"}`, async () => {
                await size(width, height, mobile);
                const f = another();
                await folder();
                await heldAt(at, () => open(f));
                if (way === "×") await press(".dlv-state-shell .dlv-close");
                else await app.run("(history.back(), true)");
                await app.until(`!document.querySelector(".dlv-bar") && !!${row(f)}`, 10_000);
                if (way === "×") await app.until(`document.activeElement === ${row(f)}`, 5_000);
                await letGo();
                await opensOnName(f, placement, `${where}, ${way}`);
              });
              await letGo();
            }
          }
        }
        for (const at of [LOOKUP, OPENING]) {
          await t.test(`another file picked while ${at === LOOKUP ? "looked up" : "opening"}`, async () => {
            await size(1440, 900);
            const f = another();
            await folder();
            await heldAt(at, () => open(f));
            await app.run(`(${row("take-05.txt")}.scrollIntoView({ block: "center" }), true)`);
            await press(sel("take-05.txt"));
            await letGo();
            await shows("take-05.txt", "panel");
            await sleep(300);
            assert.equal(await app.run(`document.activeElement === ${row("take-05.txt")}`), true, "the focus stays on the row picked");
            await size(900, 900);
            await press(CLOSE);
            await app.until(`!document.querySelector(".dlv-bar") && !!${row(f)}`, 10_000);
            await opensOnName(f, "panel", "back on the first");
          });
          await letGo();
        }
        await t.test("reached by a pointer's step: the name, whatever had the focus meanwhile", async () => {
          await size(1440, 900);
          await folder();
          await open("take-02.txt");
          await shows("take-02.txt", "panel");
          await heldAt(OPENING, () => press(NEXT), "name");
          await app.run(`(${el(standIn)}.focus(), true)`);
          assert.equal(await app.run(focus), "1", "Next focused again as it opens");
          await letGo();
          // The next one, whichever way the folder is sorted by now.
          await app.until(`![null, undefined, "take-02.txt"].includes(${el(DLV)}?.getAttribute("aria-label"))`, 30_000);
          await app.until(`["1", "-1", "name"].includes(${focus})`, 10_000);
          assert.equal(await app.run(focus), "name");
        });
      } finally {
        await letGo();
        await size(1440, 900);
      }
    });

    await t.test("beside its thread: the steps at the start, Close at the end; Expanded, × closes it and the thread has nothing beside it", async () => {
      await go({ kind: "thread", id: w.thread });
      const card = `.dlc[data-deliverable=${J(w.files.md.deliverable)}]`;
      await app.until(`!!document.querySelector(${J(card)})`, 30_000);
      await sleep(800);
      assert.ok(await app.run(`(() => { const c = document.querySelector(${J(card)}); c.scrollIntoView({ block: "center" }); const from = document.querySelector(".th:not([data-parked]) .thh button"); from.focus(); (c.querySelector(".dlc-crop") ?? c).click(); return document.activeElement === from; })()`), "opened with the focus in the thread's head");
      await shows(name("md"), "panel");
      const m = await bar("thread, Side Panel");
      const x = (is) => m.buttons.find((b) => b.is === is).l;
      assert.ok(x("step-1") < x("step1") && x("step1") < x("close"), J(m.buttons));
      assert.equal(m.buttons.at(-1).is, "close");
      await press(NEXT);
      await app.until(`${el(DLV)}?.dataset.placement === "panel" && ${el(DLV)}.getAttribute("aria-label") !== ${J(name("md"))}`, 30_000);
      await press(PREV);
      await shows(name("md"), "panel");
      // An arrow beside the thread is the page's.
      await app.run(`(document.activeElement?.blur?.(), true)`);
      await key("ArrowRight");
      await sleep(500);
      assert.equal(await app.run(`${el(DLV)}.getAttribute("aria-label")`), name("md"));
      await press(`${BAR} .dlv-expand`);
      await shows(name("md"), "fullpage");
      await bar("thread, Expanded");
      await press(NEXT);
      await app.until(`${el(DLV)}?.dataset.placement === "fullpage" && ${el(DLV)}.getAttribute("aria-label") !== ${J(name("md"))}`, 30_000);
      const last = await app.run(`${el(DLV)}.getAttribute("aria-label")`);
      await press(`${BAR} .dlv-beside`);
      await shows(last, "panel");
      await press(`${BAR} .dlv-expand`);
      await shows(last, "fullpage");
      await press(CLOSE);
      await app.until(`location.hash.includes(${J(w.thread)}) && !!document.querySelector(".th .msgs")`, 20_000);
      await sleep(800);
      assert.equal(await app.run(`!!${el(DLV)}`), false, "closed for good");
      // Closed there, what it was opened from is let go of: a file opened later from nothing never closes onto it.
      await app.run(`(document.activeElement?.blur?.(), __pill.split.beside(${J(w.thread)}, "later.txt", "Later"))`);
      await app.until(`!!document.querySelector(".th:not([data-parked])>.dlp .dlv-close")`, 20_000);
      await sleep(400);
      await app.run(`(document.activeElement?.blur?.(), __pill.split.unbeside(${J(w.thread)}).then(() => true))`);
      await app.until(`!document.querySelector(".th:not([data-parked])>.dlp")`, 10_000);
      await sleep(300);
      assert.equal(await app.run(`document.activeElement === document.body || document.activeElement.className`), true, "on nothing, as it was opened");
    });

    await t.test("beside its thread, under 600px of surface: a proposal that waits is said, and seen", async () => {
      await go({ kind: "thread", id: w.thread });
      const card = `.dlc[data-deliverable=${J(w.files.xlsx.deliverable)}]`;
      await app.until(`!!document.querySelector(${J(card)})`, 30_000);
      await sleep(800);
      await app.run(`(() => { const c = document.querySelector(${J(card)}); c.scrollIntoView({ block: "center" }); (c.querySelector(".dlc-crop") ?? c).click(); return true; })()`);
      await shows(name("xlsx"), "panel");
      const p = await app.run(PLACES);
      assert.ok(p.wide < 600, J(p));
      assert.deepEqual([p.chip, /, 1 proposal waiting$/.test(p.called)], ["Proposal", true], J(p));
      await press(CLOSE);
    });

    await t.test("a file another thread made, beside this one: a step goes on beside it, and × or Back never finds the file left", async () => {
      const { cmd, rows } = await import("./deliverables-seed.mjs");
      const { loadMany } = await import("./ts.mjs");
      const [briefs, brief] = await loadMany(["deliverables/threadBrief", "thread/brief"], { "../drafts": 'const draftOf = () => ""; const keepDraft = () => {}; const newDraftKey = (p) => `new:${p ?? "home"}`; const keepDictated = () => {};' });
      // Started from the file: the first message's chip opens it beside a thread whose own list has never had it.
      cmd(app.hub, "thread.create", { ...(w.project ? { project: w.project } : { project: null }), title: "About the launch plan", harness: "claude-code" });
      const about = rows(app.hub, "thread").find((x) => x.title === "About the launch plan").id;
      cmd(app.hub, "thread.send", { thread: about, text: brief.withBrief("Tighten the plan", briefs.deliverableBrief({ project: w.project, deliverable: w.files.md.deliverable, name: name("md") })) });
      const chip = `document.querySelector('.th article.me[data-k]:not(.me-snt) ul.brs-c button.acb')`;
      const stepped = async () => {
        await go({ kind: "thread", id: about });
        await app.until(`!!${chip}`, 45_000);
        await app.until(`((b) => !!b && (b.click(), true))(${chip})`, 10_000);
        await shows(name("md"), "panel");
        await press(`${BAR} .dlv-expand`);
        await shows(name("md"), "fullpage");
        await app.until(`!!${el(NEXT)} && !${el(NEXT)}.disabled`, 20_000);
        await press(NEXT);
        await app.until(`${el(DLV)}?.dataset.placement === "fullpage" && ${el(DLV)}.getAttribute("aria-label") !== ${J(name("md"))}`, 30_000);
        return app.run(`${el(DLV)}.getAttribute("aria-label")`);
      };
      const home = `location.hash.includes(${J(about)}) && !!document.querySelector(".th .msgs")`;
      await stepped();
      await press(CLOSE);
      await app.until(home, 20_000);
      await sleep(800);
      assert.equal(await app.run(`!!${el(DLV)}`), false, "× closed it, and nothing is beside the thread");
      const last = await stepped();
      await app.run("(history.back(), true)");
      await app.until(home, 20_000);
      await shows(last, "panel");
      await press(CLOSE);
    });

    await t.test("on a file's page, its thread kept out of sight behind it: the first arrow steps", async () => {
      await go({ kind: "thread", id: w.thread });
      const words = `document.querySelector("form.comp .rte")`;
      await app.until(`!!${words}`, 30_000);
      await sleep(600);
      await app.run(`(${words}.focus(), true)`);
      await go({ kind: "deliverable", id: w.files.md.deliverable });
      await shows(name("md"), "fullpage");
      assert.equal(await app.run(`!!document.querySelector(".th[data-parked]")`), true, "the thread is behind it");
      await key("ArrowRight");
      await app.until(`${el(DLV)}?.getAttribute("aria-label") !== ${J(name("md"))} && !!${el(DLV)}`, 20_000);
    });

    await t.test("the lead group stays put across a PDF, a sheet and what is still opening", async () => {
      await go({ kind: "deliverables" });
      await sleep(400);
      await go({ kind: "deliverable", id: w.files.xlsx.deliverable });
      await shows(name("xlsx"), "fullpage");
      await app.run(`(window.__xs = [], window.__none = 0, window.__watch = () => { const g = [...document.querySelectorAll(".dlv-page .dlv-lead")].find((e) => e.getClientRects().length); if (g) { const r = g.getBoundingClientRect(); window.__xs.push(Math.round(r.left) + "," + Math.round(r.right)); } else window.__none++; window.__raf = requestAnimationFrame(window.__watch); }, window.__watch(), true)`);
      const seen = new Set([name("xlsx")]);
      for (let i = 0; i < 4; i++) {
        const was = await app.run(`${el(DLV)}.getAttribute("aria-label")`);
        await press(NEXT);
        await app.until(`(${el(DLV)})?.getAttribute("aria-label") !== ${J(was)} && !!${el(DLV)}`, 45_000);
        await shows(await app.run(`${el(DLV)}.getAttribute("aria-label")`), "fullpage");
        seen.add(await app.run(`${el(DLV)}.getAttribute("aria-label")`));
      }
      assert.ok(seen.has(name("pdf")) || seen.has(name("docx")), J([...seen]));
      const moved = await app.run(`(cancelAnimationFrame(window.__raf), { at: [...new Set(window.__xs)], none: window.__none })`);
      assert.equal(moved.at.length, 1, `one place all along: ${J(moved)}`);
      assert.ok(moved.none <= 4, J(moved));
    });

    await t.test("from the index: its rows as drawn, and × back to it", async () => {
      await go({ kind: "deliverables" });
      await app.until(`document.querySelectorAll(".dlx :is(.dlx-cb, .dlx-r)").length > 3`, 30_000);
      const names = await app.run(`[...document.querySelectorAll(".dlx .dlx-n")].map((e) => e.textContent)`);
      const from = names.indexOf(name("md"));
      await app.run(`([...document.querySelectorAll(".dlx :is(.dlx-cb, .dlx-r)")][${from}].click(), true)`);
      await shows(names[from], "fullpage");
      const m = await bar("page from the index");
      assert.deepEqual(m.count, [`${from + 1} / ${names.length}`]);
      const next = from + 1 < names.length ? from + 1 : from - 1;
      await press(next > from ? NEXT : PREV);
      await shows(names[next], "fullpage");
      await press(CLOSE);
      await app.until(`location.hash.endsWith("/deliverables")`, 10_000);
    });

    await t.test("the Overlay: an ask's attachments one after another, links passed over; no foot with nowhere for notes", async () => {
      await go({ kind: "needs", ask: n.gallery });
      const file = (x) => `[...document.querySelectorAll(".main.akv .lge li button.ln")].find((b) => b.textContent.trim() === ${J(x)})`;
      await app.until(`!!${file("Shot brief.md")}`, 30_000);
      await app.run(`(${file("Shot brief.md")}.click(), true)`);
      const title = `document.querySelector(".dlo .dlv-title")?.textContent`;
      await app.until(`${title} === "Shot brief.md" && !!document.querySelector(".dlo section.dlv")`, 20_000);
      const m = await bar("Overlay");
      assert.deepEqual(m.count, ["1 / 2"]);
      assert.equal(await app.run(`!!document.querySelector(".dlo .dlo-done")`), true, "notes go with the answer: Done");
      await key("ArrowRight");
      await app.until(`${title} === "Shot list.md"`, 20_000);
      await press(".dlo .dlv-close");
      await app.until(`!document.querySelector(".dlo")`, 5_000);
      await app.run(`__pill.canvas.overlay(${J({ bytes: Buffer.from("# Alone\n").toString("base64"), mime: "text/markdown", name: "Alone.md" })})`);
      await app.until(`${title} === "Alone.md" && !!document.querySelector(".dlo section.dlv")`, 20_000);
      assert.deepEqual(await app.run(`({ foot: !!document.querySelector(".dlo .dlo-foot, .dlo .dlv-foot"), steps: !!document.querySelector(".dlo .dlv-sibs") })`), { foot: false, steps: false });
      await press(".dlo .dlv-close");
      await app.until(`!document.querySelector(".dlo")`, 5_000);
    });

    await t.test("a pinned View: no × with the sidebar beside it, one with it folded; and no steps", async () => {
      const { rows } = await import("./deliverables-seed.mjs");
      const slug = rows(app.hub, "sidebar_page").find((r) => r.deliverable === w.files.md.deliverable).slug;
      // From the file's own page, where it steps: the View takes the same mount and the steps go from it. (The View once
      // before, so its screen is read and takes the file in time. A walk gone in the middle of a redraw: the last test.)
      await go({ kind: "view", slug });
      await shows(name("md"), "fullpage");
      await go({ kind: "needs" });
      await sleep(800);
      await go({ kind: "deliverable", id: w.files.md.deliverable });
      await shows(name("md"), "fullpage");
      await app.until(`!!document.querySelector(${J(NEXT)})`, 10_000);
      await app.run(`((${el(DLV)}).__mount = "page", true)`);
      await go({ kind: "view", slug });
      await app.until(`!!document.querySelector(".vw-pin section.dlv")`, 10_000);
      await shows(name("md"), "fullpage");
      assert.equal(await app.run(`(${el(DLV)}).__mount ?? null`), "page", "the same mount, handed on");
      await app.until(`!document.querySelector(${J(DLV + " [data-step]")})`, 5_000);
      assert.deepEqual(app.said.filter((x) => /REACTIVITY_HALTED|TypeError/.test(x.text) && !/WebAssembly/.test(x.text)).map((x) => x.text.slice(0, 200)), []);
      await go({ kind: "needs" });
      await go({ kind: "view", slug });
      await shows(name("md"), "fullpage");
      sound(await app.run(MEASURE), "pinned View", { steps: false, close: false });
      assert.equal(await app.run(`!!document.querySelector(${J(CLOSE)})`), false);
      const fold = (type) => app.send("Input.dispatchKeyEvent", { type, key: "\\", code: "Backslash", windowsVirtualKeyCode: 220, modifiers: 2 });
      await fold("rawKeyDown"), await fold("keyUp");
      await app.until(`!!document.querySelector(${J(CLOSE)})`, 5_000);
      await fold("rawKeyDown"), await fold("keyUp");
    });

    await t.test("a file that does not open has the same bar, with the way out and on", async () => {
      await go({ kind: "thread", id: n.awayThread });
      await sleep(600);
      await go({ kind: "deliverable", id: n.near });
      await shows("Near.md", "fullpage");
      await press(NEXT);
      await app.until(`!!document.querySelector(".dlv-page [data-reader-trouble]")`, 60_000);
      const m = await app.run(MEASURE);
      sound(m, "a failed file");
      assert.equal(await app.run(`document.querySelector(".dlv-page .dlv-title").textContent.trim()`), "Far away brief.docx");
      await app.run(`(document.querySelector(".dlv-page .dlv-close").click(), true)`);
      await app.until(`location.hash.includes(${J(n.awayThread)})`, 10_000);
    });
    assert.deepEqual(app.said.filter((x) => x.level === "error").map((x) => x.text.slice(0, 200)).filter((x) => !/offline|Failed to load resource|WebGL/.test(x)), []);
  } finally {
    console.log(`MEASURED ${J(noted.splice(0))}`);
    await app.close();
  }
});

test("a finger: ×, ‹ and › pressable at every width, both ways of reading; the name keeps its room beside Undo and Redo", { skip, timeout: 900_000 }, async (t) => {
  const { BAR, DLV, MEASURE, PLACES, openWorld, sleep } = await import("./deliverable-navigation-world.mjs");
  const s = await openWorld({ width: 390, height: 844, finger: true, signed: true, signal: t.signal });
  const { app, w, n, go, press, size, shows, revise } = s;
  const SIZES = [[360, 780, true], [390, 844, true], [667, 375, true], [834, 1194, false], [1440, 900, false]];
  try {
    for (const [width, height, mobile] of SIZES)
      await t.test(`${width}x${height}`, async () => {
        await size(width, height, mobile);
        for (const k of ["md", "pdf", "xlsx"]) {
          await go({ kind: "deliverables" });
          await sleep(300);
          await go({ kind: "deliverable", id: w.files[k].deliverable });
          await shows(w.files[k].name);
          for (const dir of ["ltr", "rtl"]) {
            await app.run(`(document.documentElement.dir = ${J(dir)}, true)`);
            await sleep(250);
            const m = await app.run(MEASURE);
            const at = `${width}x${height} ${k} ${dir}`;
            sound(m, at, { finger: true });
            assert.equal(m.rtl, dir === "rtl", at);
            if (width < 600) {
              assert.ok(m.two && m.height <= 51.5, `${at}: two lines in one bar's height ${J(m)}`);
              assert.ok(m.name >= 72 || m.room >= 72, `${at}: ${m.name}px of name, ${m.room}px of room`);
              // (The plan and the brief have one revision: nothing to open.)
              if (k === "xlsx") assert.equal(m.revOverName, true, `${at}: the name opens Version history`);
              assert.ok(Math.abs(m.glyph - 17) <= 2, `${at}: the first glyph on the gutter: ${m.glyph}`);
            } else assert.equal(m.two, false, `${at}: one line`);
            // The chevrons point along the way it reads.
            const turned = await app.run(`[...document.querySelectorAll(${J(`${DLV} .dlv-sibs .ic`)})].map((e) => new DOMMatrix(getComputedStyle(e).transform).a)`);
            assert.deepEqual(turned, dir === "rtl" ? [-1, -1] : [1, 1], at);
          }
          await app.run(`(document.documentElement.removeAttribute("dir"), true)`);
        }
      });

    // The editor's own group stood in for: two of its 44px tools, where it draws them (`host.navMount`).
    const undoRedo = () => app.run(`(() => { const g = document.createElement("span"); g.className = "dlv-tool-group"; g.dataset.stand = ""; g.innerHTML = '<button type="button" class="dlv-tool is-icon" aria-label="Undo"></button><button type="button" class="dlv-tool is-icon" aria-label="Redo"></button>'; document.querySelector(${J(`${DLV} .dlv-nav-tools`)}).append(g); return true; })()`);

    for (const width of [390, 360])
      await t.test(`${width}: Undo and Redo in the bar, Notes in More, the name still read`, async () => {
        await size(width, 844, true);
        await go({ kind: "deliverables" });
        await sleep(300);
        await go({ kind: "deliverable", id: w.files.csv.deliverable });
        await shows(w.files.csv.name);
        await go({ kind: "deliverable", id: w.files.docx.deliverable });
        await shows(w.files.docx.name);
        const rest = await app.run(MEASURE);
        await undoRedo();
        await sleep(200);
        const m = await app.run(MEASURE);
        sound(m, `${width} mid-edit`, { finger: true });
        assert.ok(m.room >= 72, `${width}: ${m.room}px for the name beside Undo and Redo (${rest.room}px at rest)`);
        assert.ok(!m.buttons.some((b) => /^Notes/.test(b.is)), "Notes has left the bar");
        assert.equal(m.lead, rest.lead, "the group did not move");
        await press(`${DLV} [data-does=more]`);
        const more = `[...document.querySelectorAll("[role=menu] [role^=menuitem]")].map((e) => e.textContent.trim())`;
        await app.until(`${more}.length > 0`, 5_000);
        const items = await app.run(more);
        assert.ok(items.some((x) => /^Notes/.test(x)), J(items));
        assert.ok(!items.some((x) => /(Next|Previous) file/.test(x)), J(items));
        await app.run(`([...document.querySelectorAll("[role=menu] [role^=menuitem]")].find((e) => /^Notes/.test(e.textContent.trim())).click(), true)`);
        await app.until(`!!document.querySelector(${J(`${DLV} .dlv-notes`)})?.getClientRects().length`, 5_000);
      });

    const page = async (id, title) => {
      await go({ kind: "deliverables" });
      await sleep(300);
      await go({ kind: "deliverable", id });
      await shows(title);
      // Its thread's files are read after it: the bar is measured with its steps in.
      await app.until(`!!document.querySelector(${J(`${DLV} [data-step]`)})`, 20_000);
      return app.run(PLACES);
    };
    const near = (a, b, by, what) => assert.ok(!!a && !!b && Math.abs(a - b) <= by, `${what}: ${a} and ${b}`);

    await t.test("390: from one file to the next, and to a signed one, everything stands where it did", async () => {
      await size(390, 844, true);
      const plain = await page(w.files.md.deliverable, w.files.md.name), menu = await page(w.files.docx.deliverable, w.files.docx.name);
      console.log(`PLACES ${J({ plain, menu })}`);
      assert.deepEqual([plain.chip, menu.chip], ["Rev 1", "Rev 2"]);
      for (const p of [plain, menu]) {
        near(p.count.l, p.name.l, 0.6, "the count first, under where the name starts");
        near(p.word.l - p.count.r, 8, 0.6, "8px between the count and the revision");
      }
      near(plain.count.r, menu.count.r, 0.1, "the count, one width");
      const signed = await page(n.signed[0], "Northfield order form.pdf");
      await app.until(`!!document.querySelector(${J(`${DLV} .dlv-sig-btn`)})`, 20_000);
      const s = await app.run(PLACES);
      console.log(`PLACES ${J({ signed: s, before: signed })}`);
      for (const part of ["close", "back"]) near(s[part].t, plain[part].t, 0.6, `${part}, as high`), near(s[part].l, plain[part].l, 0.6, `${part}, as far in`);
      near(s.more.r, plain.more.r, 0.6, "More");
      near(s.name.l, plain.name.l, 0.6, "the name");
    });

    await t.test("a proposal that waits, on a phone: in the revision's place, whole; an older revision and a word that needs the member come first", async () => {
      const mime = "application/pdf";
      for (const words of ["%one\n", "%two\n"]) revise(w.files.pdf.deliverable, w.files.pdf.name, mime, Buffer.concat([w.pdf, Buffer.from(words)]), { propose: true });
      for (const width of [390, 360]) {
        await size(width, 844, true);
        for (const [k, chip, waiting] of [["xlsx", "Proposal", "1 proposal waiting"], ["pdf", "2 proposals", "2 proposals waiting"]]) {
          const p = await page(w.files[k].deliverable, w.files[k].name);
          console.log(`PLACES ${J({ width, k, p })}`);
          assert.deepEqual([p.chip, p.called.endsWith(`, ${waiting}`), p.count, p.cut], [chip, true, null, false], `${width} ${k}: ${J(p)}`);
          const clear = (x, what) => assert.ok(!!x.words && !!x.chevron && Math.max(x.rev.r, x.words.r, x.chevron.r) <= x.actions + 0.5, `${width} ${k}, ${what}: the words and their chevron clear of the actions ${J(x)}`);
          clear(p, "at rest");
          if (k !== "pdf") continue;
          // Unsaved edits back after a reload: Undo and Redo beside Edit, the editor still closed. The words give way.
          assert.equal(await app.run(`!!document.querySelector(${J(`${BAR} .dlv-nav-tools>.pdfe-toggle`)})?.getClientRects().length`), true, `${width}: Edit is in the bar`);
          await undoRedo();
          await sleep(200);
          const beside = await app.run(PLACES);
          console.log(`PLACES ${J({ width, k, beside })}`);
          assert.equal(beside.chip, chip);
          clear(beside, "beside Edit, Undo and Redo");
        }
        await page(w.files.xlsx.deliverable, w.files.xlsx.name);
        const save = `document.querySelector(${J(`${BAR} .dlv-save`)})`;
        await app.run(`(${save}.classList.add("is-error"), true)`);
        assert.equal((await app.run(PLACES)).chip, "Rev 2", "beside Save failed");
        await app.run(`(${save}.classList.remove("is-error"), true)`);
        await press(`${BAR} .dlv-rev-btn`);
        const older = `[...document.querySelectorAll(".dlv-rev-menu .dlv-rev-row")].find((e) => e.querySelector(".dlv-rev-seq")?.textContent === "Rev 1")`;
        await app.until(`!!${older}`, 5_000);
        await app.run(`(${older}.click(), true)`);
        await app.until(`/^Rev 1 of /.test((${PLACES})?.chip ?? "")`, 20_000);
      }
    });

    await t.test("a pinned View in a window of its own, as narrow as a phone: no ×, the window has its own", async () => {
      const { rows } = await import("./deliverables-seed.mjs");
      await size(390, 844, true);
      await go({ kind: "view", slug: rows(app.hub, "sidebar_page").find((r) => r.deliverable === w.files.md.deliverable).slug });
      await shows(w.files.md.name);
      assert.equal(await app.run(`!!document.querySelector(${J(`${BAR} .dlv-close`)})`), true, "a phone's own has one");
      const hash = await app.run("location.hash");
      await app.send("Page.navigate", { url: `http://127.0.0.1:${app.port}/?popout=1${hash}` });
      await app.until("typeof __pill !== 'undefined'", 30_000);
      await shows(w.files.md.name);
      assert.equal(await app.run(`!!document.querySelector(${J(`${BAR} .dlv-close`)})`), false);
      await app.send("Page.navigate", { url: `http://127.0.0.1:${app.port}/` });
      await app.until("typeof __pill !== 'undefined' && !!document.querySelector('.col, .main')", 30_000);
    });

    await t.test("a signed file on a phone and a tablet: nothing over anything, the group whole", async () => {
      for (const [width, height, mobile] of [[360, 780, true], [390, 844, true], [834, 1194, false]]) {
        await size(width, height, mobile);
        for (const [i, title] of ["Northfield order form.pdf", "Mutual NDA.pdf"].entries()) {
          await go({ kind: "deliverables" });
          await sleep(300);
          await go({ kind: "deliverable", id: n.signed[i] });
          await shows(title);
          await app.until(`!!document.querySelector(${J(`${DLV} .dlv-sig-btn`)})`, 20_000);
          for (const dir of ["ltr", "rtl"]) {
            await app.run(`(document.documentElement.dir = ${J(dir)}, true)`);
            await sleep(250);
            sound(await app.run(MEASURE), `signed ${width} ${title} ${dir}`, { finger: true });
          }
          await app.run(`(document.documentElement.removeAttribute("dir"), true)`);
        }
      }
    });
  } finally {
    console.log(`MEASURED ${J(noted.splice(0))}`);
    await app.close();
  }
});

// A file can leave its host's list while it is open (archived, filtered out), and the steps may then read a walk that was
// there a moment before: one throw stops every redraw of the app ("reading 'total'"). When that falls between two reads is
// the scheduler's to say and no press brings it about each time, so the steps are drawn alone, the walk gone after each
// number of reads in turn.
test("the walk gone between any two reads of the steps: nothing throws, and they go on being drawn", { skip: !process.env.CHROME && "needs CHROME", timeout: 180_000 }, async () => {
  const { launchBrowser } = await import("./playwright-launch.mjs");
  const { build } = await import("vite");
  const solid = (await import("@solidjs/vite-plugin")).default;
  const APP = resolve(dirname(fileURLToPath(import.meta.url)), "..");
  const root = mkdtempSync(join(APP, "test/.steps-"));
  let browser;
  try {
    writeFileSync(join(root, "index.html"), `<!doctype html><body><script type="module" src="./entry.tsx"></script>`);
    writeFileSync(join(root, "entry.tsx"), `import { render } from "@solidjs/web";
import { createSignal, flush } from "solid-js";
import { FileLead } from ${J(join(APP, "src/deliverables/FileSteps.tsx"))};
const walk = { at: 1, total: 5, counted: true, name: "b", before: "a", after: "c", onStep() {} };
/** The steps over a walk there for \`first\` reads as they are drawn, then for \`next\` as they are drawn again. */
(window as any).gone = (first: number, next: number) => {
  let left = first;
  const [again, setAgain] = createSignal(0);
  const siblings = () => (again(), left-- > 0 ? walk : null);
  const at = document.body.appendChild(document.createElement("div"));
  const drawn = () => at.querySelectorAll("[data-step]").length;
  const redraw = (reads: number) => { left = reads; setAgain((n) => n + 1); flush(); return drawn(); };
  try {
    render(() => <FileLead siblings={siblings()} onStep={() => {}} />, at);
    flush();
    redraw(next);
    return [redraw(Infinity), redraw(0), redraw(Infinity)].join();
  } catch (e) {
    return String(e);
  }
};`);
    await build({ configFile: false, root, logLevel: "error", plugins: [solid()], define: { __PILL_APP_VERSION__: J("") }, resolve: { alias: SYNC_ALIAS }, build: { outDir: join(root, "dist"), modulePreload: false } });
    const js = readdirSync(join(root, "dist/assets")).filter((f) => f.endsWith(".js")).map((f) => readFileSync(join(root, "dist/assets", f), "utf8"));
    browser = await launchBrowser();
    const bad = [];
    // Sixteen is past the most reads one drawing makes. A page each: a throw halts everything drawn on its page.
    for (const how of ["drawn", "drawn again"]) {
      for (let k = 0; k <= 16; k++) {
        const page = await browser.newPage();
        const said = [];
        page.on("pageerror", (e) => said.push(String(e)));
        page.on("console", (m) => m.type() === "error" && said.push(m.text()));
        await page.setContent("<!doctype html><body></body>");
        for (const content of js) await page.addScriptTag({ type: "module", content });
        await page.waitForFunction(() => !!window.gone);
        const got = await page.evaluate(([a, b]) => window.gone(a ?? Infinity, b ?? Infinity), how === "drawn" ? [k, null] : [null, k]);
        if (got !== "2,0,2" || said.length) bad.push(`${how}, gone after ${k}: ${[got, ...said].join(" | ").slice(0, 200)}`);
        await page.close();
      }
    }
    assert.deepEqual(bad, []);
  } finally {
    await browser?.close();
    rmSync(root, { recursive: true, force: true });
  }
});
