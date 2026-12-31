// Docs as it saves what is typed by itself (itm_01MAGTK697JYXCJS12QYDSYDGP, Review 2, waves/active #69030, #69246), in the
// real app on a real hub, by mouse and by finger (docs-autosave-probe.mjs):
//
//   - words typed in a table's cell, then another cell pressed once: that cell opens and takes the keys, before the
//     auto-save, as it lands and after it, and the words typed are kept, and saved;
//   - the same press after typing in a paragraph; and one in the open cell's own box, which only moves its caret;
//   - a list's items keep their markers, their place and their own elements as one of them saves itself, and as its box
//     is left with words not yet saved;
//   - a cell's box under a finger is as large as the cell was;
//   - words typed in a cell that holds a symbol (`w:sym`), at a pause, on after it, and over all of the cell: kept and
//     saved, the symbol still drawn, nothing refused.
//
//   CHROME=… node --test test/docs-autosave-browser.test.mjs
//   DOCS_AUTOSAVE_DIST=<a built app>   measure another build

import { describe, test } from "node:test";
import assert from "node:assert/strict";
import { existsSync } from "node:fs";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";

const here = dirname(fileURLToPath(import.meta.url));
const skip = !process.env.CHROME ? "needs CHROME" : !existsSync(resolve(here, "../../../target/release/pill-hub")) ? "needs a built pill-hub" : false;

/** The app with `f` run on it: each look at it said, and every fault told at once. */
async function inApp(t, f) {
  const P = await import("./docs-autosave-probe.mjs");
  const d = await P.openDocs({ dist: process.env.DOCS_AUTOSAVE_DIST ? resolve(process.env.DOCS_AUTOSAVE_DIST) : "", signal: t.signal });
  const wrong = [];
  const look = async (tag, g) => {
    const bad = await g().catch((e) => [String(e?.message ?? e).slice(0, 300)]);
    if (bad.length) wrong.push(`${tag}: ${bad.join("; ")}`);
    console.log(`${bad.length ? "WRONG" : "ok"} ${tag}${bad.length ? `: ${bad.join("; ")}` : ""}`);
  };
  try {
    await f({ ...P, d, look });
  } finally {
    await d.app.close();
  }
  assert.deepEqual(wrong, []);
}
const td = (at) => `td[data-cell="${at}"]`;
const one = (at) => `[data-block="${at}"] [data-text]`;

describe("in a real app", { skip }, () => {
  for (const by of ["MOUSE", "FINGER"])
    test(`a press on another cell opens it at once whatever was just typed (${by.toLowerCase()})`, { timeout: 600_000 }, (t) => inApp(t, async ({ [by]: hand, COSTS, d, look, sleep }) => {
      await d.device(hand);
      for (const [when, ms] of [["before the auto-save", 80], ["as it lands", 720], ["after it", 2_600]])
        await look(`${hand.name}: another cell pressed ${when}`, async () => {
          const id = await d.make(`Costs ${hand.name} ${ms}`, COSTS);
          await d.open(id, td("0:0"));
          await d.press(hand, td("1:0"));
          if (!(await d.typing(td("1:0")))) return ["the first cell did not open"];
          await d.type(" more");
          await sleep(ms);
          await d.press(hand, td("2:1"));
          const bad = [];
          if (!(await d.typing(td("2:1")))) bad.push("the cell pressed did not open");
          else {
            await d.type("!");
            if (!/!/.test((await d.words(td("2:1"))) ?? "")) bad.push(`what is typed next does not go in it: ${await d.words(td("2:1"))}`);
          }
          if (!/ more/.test((await d.words(td("1:0"))) ?? "")) bad.push(`the words typed are gone: ${await d.words(td("1:0"))}`);
          // Saved: read again from the file.
          await d.escape();
          await sleep(2_500);
          await d.open(id, td("0:0"));
          const [a, b] = [await d.words(td("1:0")), await d.words(td("2:1"))];
          if (!/ more/.test(a) || (!bad.length && !/!/.test(b))) bad.push(`not saved: ${JSON.stringify([a, b])}`);
          return bad;
        });
      await look(`${hand.name}: a cell pressed after typing in a paragraph`, async () => {
        const id = await d.make(`Costs ${hand.name} words`, COSTS);
        await d.open(id, td("0:0"));
        await d.press(hand, one(0));
        if (!(await d.typing('[data-block="0"]'))) return ["the paragraph did not open"];
        await d.type(" more");
        await sleep(80);
        await d.press(hand, td("1:1"));
        return [...((await d.typing(td("1:1"))) ? [] : ["the cell pressed did not open"]), ...(/ more/.test(await d.words(one(0))) ? [] : [`the words typed are gone: ${await d.words(one(0))}`])];
      });
      await look(`${hand.name}: a press in the open cell's own box`, async () => {
        const id = await d.make(`Costs ${hand.name} own`, COSTS);
        await d.open(id, td("0:0"));
        const size = (sel) => d.app.run(`parseFloat(getComputedStyle(document.querySelector(${JSON.stringify(`section.dlv:not([data-placement=inline]) ${sel}`)})).fontSize)`);
        const rest = await size(td("1:0"));
        await d.press(hand, td("1:0"));
        if (!(await d.typing(td("1:0")))) return ["the cell did not open"];
        const bad = (await size(`${td("1:0")} input`)) === rest ? [] : [`its words went from ${rest}px to ${await size(`${td("1:0")} input`)}px`];
        await d.type(" more");
        await sleep(80);
        await d.press(hand, `${td("1:0")} input`);
        await sleep(200);
        return [...bad, ...(/ more/.test(await d.words(td("1:0"))) ? [] : [`the words typed are gone: ${await d.words(td("1:0"))}`])];
      });
    }));

  for (const by of ["MOUSE", "FINGER"])
    test(`a cell that holds a symbol takes the words typed in it, and keeps the symbol (${by.toLowerCase()})`, { timeout: 600_000 }, (t) => inApp(t, async ({ [by]: hand, d, look, sleep }) => {
      const { para, symbol, words } = await import("./docx-fixture.mjs");
      const TICK = symbol("Wingdings", "F0FC");
      const tc = (inner) => `<w:tc><w:tcPr><w:tcW w:w="3000" w:type="dxa"/></w:tcPr>${para(inner)}</w:tc>`;
      const body = `${para(words("Checks"))}<w:tbl><w:tblPr/><w:tblGrid><w:gridCol w:w="3000"/><w:gridCol w:w="3000"/></w:tblGrid><w:tr>${tc(words("Yes ") + TICK + words(" No"))}${tc(TICK)}</w:tr><w:tr>${tc(words("Plain"))}${tc(TICK + words(" Done"))}</w:tr></w:tbl>${para(words("End"))}`;
      const drawn = (at) => d.app.run(`(() => { const e = document.querySelector(${JSON.stringify(`section.dlv:not([data-placement=inline]) ${td(at)}`)}); return { text: e.textContent, symbols: e.querySelectorAll(".dlv-doc-sym").length }; })()`);
      const refused = () => d.app.run(`document.body.innerText.includes("This part can't be edited here")`);
      await d.device(hand);
      await look(`${hand.name}: words typed in cells that hold a symbol`, async () => {
        const id = await d.make(`Symbols ${hand.name}`, body);
        await d.open(id, `${td("0:0")} .dlv-doc-sym`);
        const bad = [];
        const put = async (at, how, ...parts) => {
          await d.press(hand, td(at));
          if (!(await d.typing(td(at)))) return void bad.push(`${at} did not open`);
          await d.app.run(`(() => { const e = document.activeElement; e.setSelectionRange(${how === "all" ? 0 : "e.value.length"}, e.value.length); return true; })()`);
          for (const [k, part] of parts.entries()) {
            if (k) await sleep(1_400);
            await d.type(part);
          }
          await d.escape();
          await sleep(1_500);
          if (await refused()) bad.push(`${at}: refused`);
        };
        // At its end, with a pause the box saves itself in; over all of it, across the symbol; beside a symbol alone.
        await put("1:1", "end", " and", " dusted");
        await put("0:0", "all", "May", "be");
        await put("0:1", "end", "Passed");
        const want = { "0:0": "Maybe", "0:1": "Passed", "1:0": "Plain", "1:1": " Done and dusted" };
        const check = async (when) => {
          for (const [at, text] of Object.entries(want)) {
            const now = await drawn(at);
            if (now.text !== text || now.symbols !== (at === "1:0" ? 0 : 1)) bad.push(`${when}, ${at} is ${JSON.stringify(now)}`);
          }
        };
        await check("typed");
        await sleep(2_500);
        await d.open(id, `${td("0:0")} .dlv-doc-sym`);
        await check("read again from the file");
        return bad;
      });
    }));

  test("a list never blinks as one of its items saves itself", { timeout: 600_000 }, (t) => inApp(t, async ({ MOUSE, d, list, look, quiet, sleep, watch }) => {
    await d.device(MOUSE);
    const items = await d.make("A hundred items", list(100));
    await d.open(items, '[data-block="99"] [data-marker]');
    await sleep(1_500);
    const still = (m, remade) => [...(m.least === m.full && m.full === 100 ? [] : [`${m.full - m.least} of ${m.full} items lost their marker, for ${m.away} ms`]), ...(m.moved ? [`an item moved ${m.moved}px`] : []), ...(m.remade <= remade ? [] : [`${m.remade} paragraphs were made anew`])];
    await look("a list of 100 as one item saves itself", async () => {
      await d.press(MOUSE, one(3));
      if (!(await d.typing('[data-block="3"]'))) return ["the item did not open"];
      const stop = await watch(d.app);
      await d.type(" more");
      await quiet(d.app, 8_000);
      return still(await stop(), 0);
    });
    await look("the same as its box is left before it saves", async () => {
      const stop = await watch(d.app);
      await d.type(" still");
      await sleep(80);
      await d.press(MOUSE, one(6));
      if (!(await d.typing('[data-block="6"]'))) return ["the next item did not open"];
      await quiet(d.app, 8_000);
      return [...still(await stop(), 1), ...(/ still/.test(await d.words(one(3))) ? [] : [`the words typed are gone: ${await d.words(one(3))}`])];
    });
  }));
});
