// The Appearance choices in the real app, in a headless Chrome over the demo's hub (CHROME and target/release/pill-hub):
// the checks of appearance-probes.mjs, with a mouse in Dark, and with a finger in Light. WebKit runs the same ones
// (appearance-engines.mjs).

import { test } from "node:test";
import assert from "node:assert/strict";
import { openApp } from "./browser.mjs";
import { CHECKS, WATCH } from "./appearance-probes.mjs";
import { cmd, rows } from "./ask-options-probes.mjs";

// The choices are the hub's to keep: this one offers them, at whatever stage they are (`features.ts`).
process.env.PILL_DEMO_HUB_ENV = JSON.stringify({ PILL_HUB_FEATURES: "appearance_customization", ...JSON.parse(process.env.PILL_DEMO_HUB_ENV || "{}") });
const OFFERED = "typeof __pillAppearance !== 'undefined' && __pillAppearance.offered() === true";

for (const [name, touch, mode] of [["a mouse, Dark", false, "ink"], ["a finger, Light", true, "paper"]]) {
  test(`appearance: ${name}`, { timeout: 300_000 }, async (t) => {
    const app = await openApp({ width: touch ? 834 : 1440, height: touch ? 1194 : 900, hover: !touch, signal: t.signal });
    try {
      let reduce = false;
      const media = () => app.send("Emulation.setEmulatedMedia", { features: [["prefers-reduced-motion", reduce ? "reduce" : "no-preference"], ...(touch ? [["pointer", "coarse"], ["hover", "none"], ["any-pointer", "coarse"], ["any-hover", "none"]] : [])].map(([n, value]) => ({ name: n, value })) });
      await app.send("Page.addScriptToEvaluateOnNewDocument", { source: WATCH });
      const ready = () => app.until(`${OFFERED} && !!document.querySelector('.scr.pd .col')`, 30_000);
      const driver = {
        touch,
        run: app.run,
        until: app.until,
        reduce: async (on) => ((reduce = on), await media()),
        reload: async () => {
          await app.run("window.__old = true");
          await app.send("Page.reload");
          await app.until("!window.__old && typeof __pillAppearance !== 'undefined'", 30_000);
          await ready();
        },
      };
      if (touch) await app.send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 5 });
      await media();
      await app.run(`localStorage.setItem('pill.theme', ${JSON.stringify(mode === "ink" ? "dark" : "light")})`);
      await driver.reload();
      assert.equal(await app.run("matchMedia('(pointer: coarse)').matches"), touch, "the pointer this run is for");
      for (const c of CHECKS) await t.test(c.name, () => c.run(driver));
    } finally {
      await app.close();
    }
  });
}

/** The color and weight each `const` under `at` is drawn with, in the page or in the diff library's own shadow roots. */
const KEYWORDS = (at) => `(() => {
  const all = (root) => [...root.querySelectorAll('span')].concat([...root.querySelectorAll('*')].filter((e) => e.shadowRoot).flatMap((e) => all(e.shadowRoot)));
  const root = document.querySelector(${JSON.stringify(at)});
  return root ? all(root).filter((e) => !e.childElementCount && e.textContent.trim() === 'const').map((e) => { const c = getComputedStyle(e); return c.color + ' ' + c.fontWeight; }) : [];
})()`;

test("appearance: code on the screen takes another palette where it stands: words', a file's and a change's", { timeout: 180_000 }, async (t) => {
  const app = await openApp({ width: 1440, height: 1400, hover: true, signal: t.signal });
  try {
    const title = "Code in two palettes";
    assert.notEqual(cmd(app.hub, "thread.create", { title, harness: "claude-code" }).ok, false);
    const thread = rows(app.hub, "thread").find((x) => x.title === title).id;
    const options = [{ id: "a", label: "The first", consequence: "Waits a moment longer." }, { id: "b", label: "The second", consequence: "Waits a moment less." }];
    const raised = cmd(app.hub, "ask.raise", { thread, title: "Which wait?", context: "Look:\n\n```js\nconst looked = 'far';\n```\n", parts: [{ kind: "choice", question: "Which one?", options }] }, thread);
    assert.notEqual(raised.ok, false, JSON.stringify(raised).slice(0, 4000));
    await app.run(`__pill.go({ project: null, screen: { kind: "thread", id: ${JSON.stringify(thread)} } })`);
    await app.until(OFFERED, 20_000);
    await app.until("typeof __pillCode !== 'undefined' && !!document.querySelector('.th .pz-w')", 20_000);
    // A file and a change as every screen draws them (md/Code.tsx), beside the thread's own words.
    await app.run(`(() => {
      for (const id of ['a-file', 'a-change']) { const e = document.createElement('div'); e.id = id; e.style.width = '600px'; document.querySelector('.scr.pd').append(e); }
      __pillCode.code(document.getElementById('a-file'), 'wait.js', 'const waited = 1;\\n');
      __pillCode.diff(document.getElementById('a-change'), 'wait.js', 'const waited = 1;\\n', 'const paused = 2;\\n');
      return true;
    })()`);
    // How many: the words' one, the file's one, the change's two sides.
    const PLACES = [[".th .pz-w", 1], ["#a-file", 1], ["#a-change", 2]];
    const holds = async (want, what) => {
      for (const [at, n] of PLACES) {
        await app.until(`(() => { const got = ${KEYWORDS(at)}; return got.length >= ${n} && got.every((c) => c === ${JSON.stringify(want)}); })()`, 15_000).catch(async () => assert.fail(`${what}, ${at}: wanted ${want}, drawn ${JSON.stringify(await app.run(KEYWORDS(at)))}`));
      }
    };
    const set = (patch) => app.run(`__pillAppearance.changeAppearance(${JSON.stringify(patch)}).then(() => true)`);
    await holds("rgb(244, 244, 241) 600", "Pill Default, a keyword the text's color and bold");
    await set({ theme: "dracula" });
    await holds("rgb(255, 147, 206) 400", "Dracula, a keyword pink and at the text's weight");
    await set({ theme: "gruvbox" });
    await holds("rgb(255, 145, 127) 400", "Gruvbox");
    await set({ theme: null });
    await holds("rgb(244, 244, 241) 600", "Pill Default again");
  } finally {
    await app.close();
  }
});
