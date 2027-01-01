// The Terminal when its arrows' file (JetBrainsMono-view-signs.woff2, design/fonts.css) comes after its letters', in the
// built app on a real hub and a real `pill-node`: the file is held back, a terminal is drawn without it, then it is let
// go. xterm.js keeps each letter as it first drew or measured it, so without `takeFont` (TerminalView.tsx) measuring
// again the arrow would stay another typeface's:
// - drawn by the page (a phone), the rest of its row would stand off its columns;
// - drawn by WebGL (a desktop), two panes of one type and the same colours share one sheet of drawn letters, and each
//   would be handed the old arrow back by the other. That sheet is emptied for it, and a pane beside one that opens
//   meanwhile keeps its own words.
//
// What stands in for the arrow meanwhile is no machine's own face, which may be as wide as a letter: it is Instrument
// Sans's, 0.85em to a letter's 0.6, so a width kept from it is seen on any machine.

import { test } from "node:test";
import assert from "node:assert/strict";
import { openApp } from "./browser.mjs";
import { cmd, liveNode, missing, sleep, withHubEnv } from "./integrations-live-node.mjs";
import { IPHONE, activeKey, press, sees, sized, typeLine, until } from "./terminal-page.mjs";

const J = JSON.stringify;
const why = missing();
const FILE = "JetBrainsMono-view-signs.woff2";
const ARROW = "\\342\\206\\222";
/**
 * A row of arrows and one of letters as long, each closed by a bar; then a row under them written over and over, so that
 * the terminal goes on drawing, as one with a program in it does. Said in octal: no arrow is in what is typed.
 */
const TICK = `clear; printf '%b\\n' 'ab${ARROW.repeat(8)}yz|' 'abcdefghijyz|'; while sleep 0.3; do printf '\\r%s ' "$(date +%N)"; done`;
const ROWS = ["ab→→→→→→→→yz|", "abcdefghijyz|"];
/** One colour for the panel and the page, as an imported theme may have: both panes of Split stand on it. */
const FLAT = { ground: "#14161A", panel: "#14161A", control: "#252C3F", text: "#E6EAF4", text_muted: "#A3ACC2" };
const STAND_IN = `(() => {
  const s = new CSSStyleSheet();
  s.replaceSync('@font-face{font-family:"Stand In";src:url(/fonts/InstrumentSans-view-signs.woff2) format("woff2");font-weight:100 800} :root{--u-mono:"JetBrains Mono","Stand In",monospace !important}');
  document.adoptedStyleSheets = [...document.adoptedStyleSheets, s];
})()`;

test("the Terminal as its arrows' file comes late: its columns hold, and every pane takes the new arrow", { skip: why || false, timeout: 400_000 }, async (t) => {
  const app = await withHubEnv({ PILL_HUB_FEATURES: "terminal,appearance_customization" }, () => openApp({ width: 1440, height: 900, webgl: true, signal: t.signal }));
  let node;
  /** The requests for the file now waiting, and whether the next waits too. */
  let waiting = [];
  let hold = false;
  const go = (requestId) => app.send("Fetch.continueRequest", { requestId }).catch(() => {});
  const release = async () => {
    hold = false;
    for (const id of waiting.splice(0)) await go(id);
  };
  const arrived = () => app.run(`document.fonts.check('13px "JetBrains Mono"', "→")`);
  /** The app from its start, its letters and the stand-in here, the arrows' file held back (`late`) or not; then the terminal. */
  const load = async (k, late) => {
    waiting = [];
    hold = late;
    await app.send("Page.navigate", { url: "about:blank" });
    await app.send("Page.navigate", { url: `http://127.0.0.1:${app.port}/` });
    await app.until("typeof __pill !== 'undefined' && !!document.querySelector('.col')", 30_000);
    await app.run(`Promise.all([document.fonts.load('13px "JetBrains Mono"', "0"), document.fonts.load('13px "Stand In"', "→")]).then(() => true)`);
    const [n, id] = k.split("/");
    await app.run(`(__pill.go({ project: null, screen: { kind: "terminal", node: ${J(n)}, session: ${J(id)} } }), true)`);
    await shows(k);
    if (late) assert.ok(await until(() => waiting.length > 0, 10_000), "the arrows' file was asked for");
    else await app.until(`document.fonts.check('13px "JetBrains Mono"', "→")`, 10_000);
    assert.equal(await arrived(), !late);
    await sleep(600);
  };
  /** Both rows drawn in this terminal. */
  const shows = async (k) => assert.ok(await until(() => app.run(`(() => { const l = globalThis.__pillTerminals?.[${J(k)}]?.lines() ?? []; return ${J(ROWS)}.every((r) => l.includes(r)); })()`), 20_000), `the rows are in ${k}: ${J(await app.run(`globalThis.__pillTerminals?.[${J(k)}]?.lines().slice(0, 6)`))}`);
  const size = (k) => app.run(`(({ cols, rows, cellW, cellH }) => ({ cols, rows, cellW, cellH }))(__pillTerminals[${J(k)}].size())`);
  const letGo = async () => {
    await release();
    await app.until(`document.fonts.check('13px "JetBrains Mono"', "→")`, 10_000);
    await sleep(600);
  };

  try {
    node = await liveNode(app);
    assert.notEqual(cmd(app.hub, "node.remote_commands_configure", { node: node.id, enabled: true })?.ok, false);
    await app.send("Page.addScriptToEvaluateOnNewDocument", { source: STAND_IN });
    await app.send("Network.enable");
    await app.send("Network.setCacheDisabled", { cacheDisabled: true });
    app.on("Fetch.requestPaused", ({ requestId }) => void (hold ? waiting.push(requestId) : go(requestId)));
    await app.send("Fetch.enable", { patterns: [{ urlPattern: `*/${FILE}*`, requestStage: "Request" }] });

    await app.run(`__pill.go({ project: null, screen: { kind: "terminal", node: ${J(node.id)} } })`);
    const a = await until(async () => ((k) => (k?.startsWith(`${node.id}/`) && /\/.+/.test(k) ? k : null))(await activeKey(app)), 30_000);
    assert.ok(a, "a terminal opened");
    await sees(app, /\S/);
    await typeLine(app, TICK);
    await shows(a);

    await t.test("WebGL, two panes on one ground: both are drawn with the new arrow, and nothing else in them changes", async () => {
      await app.until("typeof __pillAppearance !== 'undefined' && __pillAppearance.offered() === true", 20_000);
      await app.run(`__pillAppearance.changeAppearance({ theme: "custom:flat", custom_themes: [{ id: "flat", name: "Flat", base: "pill", dark: ${J(FLAT)}, light: ${J(FLAT)} }] }).then(() => true)`);
      /** A terminal's two rows as they are on the screen, as a PNG. */
      const picture = async (k) => {
        const clip = await app.run(`(() => {
          const t = __pillTerminals[${J(k)}], [node, id] = ${J(k)}.split("/");
          const r = [...document.querySelectorAll(".tm-view")].find((v) => v.dataset.node === node && v.dataset.terminal === id).querySelector(".xterm-screen").getBoundingClientRect();
          const { cellW, cellH } = t.size(), row = t.lines().indexOf(${J(ROWS[0])}) - t.scroll().at;
          return { x: r.left, y: r.top + row * cellH, width: Math.ceil(${ROWS[0].length} * cellW), height: Math.ceil(2 * cellH), scale: 1 };
        })()`);
        return (await app.send("Page.captureScreenshot", { format: "png", clip })).data;
      };
      const split = async () => {
        assert.ok(await press(app, ".tm-tool", /^Split$/), "Split");
        await app.until("document.querySelectorAll('.tm-panes[data-split] .tm-pane:not([hidden]) .tm-view').length === 2", 20_000);
        return until(() => app.run(`(() => { const v = document.querySelector('.tm-pane[data-slot="1"]:not([hidden]) .tm-view'); return v ? v.dataset.node + "/" + v.dataset.terminal : null; })()`), 10_000);
      };

      await load(a, true);
      assert.equal(await app.run(`__pillTerminals[${J(a)}].renderer()`), "webgl");
      const alone = await picture(a);
      // Nothing else is open: Split starts a shell of its own, once the first pane has settled in its half.
      const b = await split();
      await sleep(600);
      assert.ok((await picture(a)) === alone, "the first pane's words stand as they were while a second is measured beside it");
      await app.run(`(document.querySelector('.tm-pane[data-slot="1"] .xterm-helper-textarea').focus(), true)`);
      await app.until(`!!document.querySelector('.tm-pane[data-slot="1"] .tm-view[data-active]')`, 5_000);
      await typeLine(app, TICK);
      await shows(b);
      await sleep(600);
      assert.equal(await app.run(`__pillTerminals[${J(b)}].renderer()`), "webgl");
      const before = [await picture(a), await picture(b)];
      assert.equal(await arrived(), false);
      await letGo();
      const after = [await picture(a), await picture(b)];

      // As they are when the file was here before either was drawn.
      await load(a, false);
      assert.equal(await split(), b);
      await shows(b);
      await sleep(600);
      const right = [await picture(a), await picture(b)];
      for (const [i, pane] of ["first", "second"].entries()) {
        assert.ok(before[i] !== right[i], `the ${pane} pane drew the stand-in's arrow before`);
        assert.ok(after[i] === right[i], `the ${pane} pane is as one drawn with the file here`);
      }

      // The file still to come, a third terminal opens: in the first pane, as + New terminal does, and is measured there as
      // its letters are here. The second pane, its program still drawing, stays.
      await load(a, true);
      assert.equal(await split(), b);
      await shows(b);
      await sleep(600);
      const beside = await picture(b);
      assert.ok(await press(app, ".tm-new", /New terminal/), "+ New terminal");
      await app.until("!!document.querySelector('[data-slot=menu-content]:popover-open')", 5_000);
      assert.ok(await app.run(`(() => { const it = [...document.querySelectorAll('[data-slot=menu-content]:popover-open [role=menuitem]')].find((m) => /Live studio/.test(m.textContent)); it?.click(); return !!it; })()`), "the live machine is listed");
      const third = await until(() => app.run(`(() => { const v = document.querySelector('.tm-pane[data-slot="0"]:not([hidden]) .tm-view'); const k = v && v.dataset.node + "/" + v.dataset.terminal; return k && k !== ${J(a)} && globalThis.__pillTerminals?.[k]?.text().trim() ? k : null; })()`), 20_000);
      assert.ok(third && third !== b, "a third terminal stands in the first pane");
      await sleep(1_500);
      assert.equal(await app.run(`__pillTerminals[${J(third)}].renderer()`), "webgl");
      assert.equal(await arrived(), false);
      assert.ok((await picture(b)) === beside, "the second pane's words stand as they were while a third is measured beside it");
    });

    await t.test("drawn by the page, on a phone: the bar after the arrows stands under the letters' own", async () => {
      await app.send("Emulation.setUserAgentOverride", { userAgent: IPHONE, platform: "iPhone" });
      await sized(app, { width: 390, height: 844, finger: true });
      await load(a, true);
      assert.equal(await app.run(`__pillTerminals[${J(a)}].renderer()`), "dom");
      /** How far the bar that closes the row of arrows is from the one that closes the row of letters, in px. */
      const off = () => app.run(`(() => {
        const at = ${J(ROWS)}.map((words) => {
          const row = [...document.querySelectorAll(".tm-view .xterm-rows > div")].find((d) => d.textContent.trimEnd() === words);
          const w = document.createTreeWalker(row, NodeFilter.SHOW_TEXT);
          for (let n; (n = w.nextNode()); ) {
            const i = n.data.indexOf("|");
            if (i < 0) continue;
            const r = document.createRange();
            (r.setStart(n, i), r.setEnd(n, i + 1));
            return r.getBoundingClientRect().left;
          }
        });
        return at[0] - at[1];
      })()`);
      const before = { off: await off(), size: await size(a) };
      await letGo();
      const after = { off: await off(), size: await size(a) };
      t.diagnostic(`the bar is off by ${before.off.toFixed(3)}px before, ${after.off.toFixed(3)}px after`);
      assert.ok(Math.abs(before.off) < 0.5, `off by ${before.off}px while the stand-in is drawn`);
      assert.ok(Math.abs(after.off) < 0.5, `off by ${after.off}px once the arrow is here`);
      assert.deepEqual(after.size, before.size, "its columns and rows are as many, and as large");
    });
  } finally {
    await release().catch(() => {});
    await node?.stop().catch(() => {});
    await app.close();
  }
});
