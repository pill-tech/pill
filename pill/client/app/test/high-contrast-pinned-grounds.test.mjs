// In Windows' High Contrast (`forced-colors: active`) nothing shows through a bar that is pinned over what scrolls: Add
// sheet and More over a workbook's sheet tabs under a finger, and the setup guide's buttons over a step longer than its
// screen. Each bar's ground is a gradient, which High Contrast drops unless its box opts out; the rule that keeps it is
// read from the stylesheet, then (CHROME set) the bar is pictured in the running app with something under it and with
// nothing there, the same to the pixel; and with the rule taken out of the page the two differ, so the look is a real one.

import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { openApp } from "./browser.mjs";
import { MODES, VIEWS } from "./high-contrast-forced-colors-shots.mjs";
import { ACTS_RULE, STEPS, TABS_RULE, hideStep, openStep, openTabs, picture, readActs, seedWorkbook, underActs, without, worst } from "./high-contrast-pinned-grounds-probe.mjs";
import { openGuide } from "./onboarding-forced-colors-shots.mjs";

const skip = !process.env.CHROME && "CHROME is not set";
const J = JSON.stringify;
const sheet = (name) => readFileSync(resolve(dirname(fileURLToPath(import.meta.url)), "../src", name), "utf8").replace(/\/\*[\s\S]*?\*\//g, "");
/** The same to the eye and to the pixel, but for the rounding of a colour. */
const SAME = 2;
/** Words or a selected tab, in the system's colours on its page's, are far past this. */
const SEEN = 60;

test("the ground behind Add sheet and More stays in High Contrast, in the page's own colour, whichever way it fades", () => {
  const css = sheet("deliverables/deliverables.css");
  assert.match(css, /@media \(forced-colors:active\)\{\.dlv-sheet-foot \.dlv-tabs::after\{forced-color-adjust:none;--u-panel:Canvas\}\}/);
  assert.match(css, /\.dlv-tabs:has\(>\.dlv-tab-more\)::after\{[^}]*background-image:linear-gradient\(to var\(--_end,right\),transparent,var\(--u-panel\) 12px\)/, "by the name the ground is drawn with");
});

test("the ground behind the guide's buttons is a layer of its own in High Contrast, only while they are pinned; the bar, which holds words, never opts out", () => {
  const css = sheet("onboarding/flow/flow.css");
  const forced = css.match(/@media \(forced-colors:active\)\{[\s\S]*?\n\}/)[0];
  const rules = [...forced.matchAll(/(?<=[{}])\s*([^{}@]+)\{([^{}]*)\}/g)].map((m) => [m[1].trim(), m[2]]);
  assert.deepEqual(rules.filter(([sel]) => /\.ofl-acts(?:::\w+)?$/.test(sel)), [["html:not([data-u-kb]) .ofl-pane:not(.big)>.ofl-acts::before", 'content:"";position:absolute;z-index:-1;inset:0;forced-color-adjust:none;background:linear-gradient(transparent,Canvas 28px);pointer-events:none']]);
  // The same fade as the guide's own, and the two places the bar is not pinned, which the rule leaves out.
  assert.match(css, /\.ofl \.ofl-acts\{position:sticky;bottom:0;[^}]*background:linear-gradient\(transparent,var\(--u-ground\) 28px\)\}/);
  assert.match(css, /\.ofl-pane\.big>\.ofl-acts\{position:static;/);
  assert.match(css, /html\[data-u-kb\] \.ofl \.ofl-acts\{position:static\}/);
});

for (const v of VIEWS.filter((x) => x.finger))
  test(`in the app, ${v.view}: a selected sheet's tab scrolled under Add sheet and More never shows through them in High Contrast`, { skip, timeout: 240_000 }, async (t) => {
    const app = await openApp({ width: v.width, height: v.height, signal: t.signal });
    try {
      const book = await seedWorkbook(app.hub);
      for (const mode of MODES)
        for (const rtl of [false, true]) {
          const say = (what) => `${v.view} ${mode}${rtl ? ", right to left" : ""}: ${what}`;
          const row = await openTabs(app, book, { ...v, mode, rtl, forced: true });
          const end = await row.end();
          assert.equal(end.position, "sticky", say("the ground is pinned"));
          assert.match(end.ground, /^linear-gradient/, say("the ground is there"));
          const clear = await picture(app, end.clip);
          const look = async (button) => {
            const m = await row.under(button);
            assert.deepEqual(m.clip, end.clip, say("the two buttons stand where they stood"));
            return worst(await picture(app, m.clip), clear);
          };
          for (const button of ["Add sheet", "More"]) {
            const d = await look(button);
            t.diagnostic(say(`${row.name} under ${button}: ${d} apart`));
            assert.ok(d <= SAME, say(`${row.name}, selected, shows through ${button} (a pixel ${d} apart)`));
          }
          assert.equal(await without(app, TABS_RULE), 1, say("the one rule taken out"));
          const bare = await look("Add sheet");
          t.diagnostic(say(`without the rule: ${bare} apart`));
          assert.ok(bare > SEEN, say(`without the rule the tab is seen (${bare} apart)`));
        }
    } finally {
      await app.close();
    }
  });

for (const v of VIEWS)
  test(`in the app, ${v.view}: what a long step of the setup guide scrolls under its buttons never shows behind them in High Contrast`, { skip, timeout: 240_000 }, async (t) => {
    const app = await openGuide(v, { signal: t.signal, flow: true });
    try {
      const step = STEPS.find((s) => s.name === "connect-key");
      for (const mode of MODES) {
        const say = (what) => `${v.view} ${mode}: ${what}`;
        const bar = await openStep(app, step, { ...v, mode, forced: true });
        assert.ok(bar.scrolls > 0, say("the providers a key may be from make the step longer than its screen"));
        assert.deepEqual([bar.position, bar.adjust], ["sticky", "auto"], say("the bar is pinned, and keeps the system's colours"));
        assert.match(bar.ground, /^linear-gradient/, say("its ground is there"));
        /** The bar with the step under it beside the bar with the step out of sight, wherever a line of it comes: over the buttons, on them, under them. */
        const look = async () => {
          const out = [];
          for (const down of [4, 36, 68]) {
            const m = await underActs(app, down);
            if (!m?.under.length) continue;
            const over = await picture(app, m.clip);
            await hideStep(app, true);
            const clear = await picture(app, m.clip);
            await hideStep(app, false);
            assert.ok(m.hit.length > 0 && m.hit.every(Boolean), say(`each button is pressed where it is drawn (${J(m.buttons)})`));
            out.push({ under: m.under, apart: worst(over, clear) });
          }
          assert.ok(out.length > 0, say("some of the step's words come under the bar"));
          return out;
        };
        for (const one of await look()) {
          t.diagnostic(say(J(one)));
          assert.ok(one.apart <= SAME, say(`${J(one.under)} shows behind the buttons (a pixel ${one.apart} apart)`));
        }
        // With the keyboard up the bar is not pinned, and its ground goes with it: left, it would lie over the whole step.
        await app.run(`(document.documentElement.setAttribute('data-u-kb', ''), true)`);
        const typing = await readActs(app);
        await app.run(`(document.documentElement.removeAttribute('data-u-kb'), true)`);
        assert.deepEqual([typing.position, typing.ground], ["static", null], say("no ground while a keyboard is up"));
        assert.equal(await without(app, ACTS_RULE), 1, say("the one rule taken out"));
        const bare = Math.max(...(await look()).map((x) => x.apart));
        t.diagnostic(say(`without the rule: ${bare} apart`));
        assert.ok(bare > SEEN, say(`without the rule the words are seen (${bare} apart)`));
      }
    } finally {
      await app.close();
    }
  });
