// The windows, menus and disclosures an older WebKit drew wrong (itm_01MARV31BBHVB8N2B45T2DFQ6A), in Chrome and in WebKit.
// Two defects of WebKit's, both in Safari 26 and WebKitGTK 2.50 to 2.52 (the Linux app), neither in the WebKit Playwright
// ships, so each is stood in for in a way any engine can show:
//
//   - a rule in an `@scope` reaches no element with a shadow tree of the browser's own, nor what is slotted into it
//     (webkit.org/b/308330): a `<details>`, its summary and its body, and a field. A chevron was 300x150 and black, a card
//     24px wider than its column, Search the system's own field. Here every built `@scope (.bd)` is ended at those (HOSTS),
//     which leaves the same elements out, and every `<details>` (details-fixtures.mjs) and every kind of field wherever a
//     board names it must be drawn as with the scopes whole (design/details-scope.css);
//   - a positioned grid as tall as its content takes its rows as stretching over its `max-height` first: the question
//     before an update stood 876px tall, not 226. Here each overlay that is a grid is made taller than its content, and
//     nothing in it may move (app.css, `[popover]`).
//
// The first reaches a field's placeholder and its clear button too, which are in the field's own shadow tree: the one was
// the browser's pale grey, the other a second cross. No selector ends a scope there, so the scoped rules for a placeholder
// are taken out of the page and it must keep its color; the clear button goes with its field.
//
// Then fields in the app on the demo hub (Search, a task's note, a sign-in's code, an answer in a thread, Attach), read
// before and after the scopes are cut under them. And the windows themselves, opened in the app on the demo hub: drawn where they are written, inside `.bd > .scr.pd`
// (ui-sdk lifts them into the top layer and portals nothing while the browser has `showPopover`), with the app's colors,
// type and icons, Dark and Light, on a desktop (in a palette too), an iPad and a phone.
//
//   CHROME=… PLAYWRIGHT_DIR=<folder with node_modules/playwright and its WebKit> node --test test/portaled-overlays-and-icons.test.mjs
//
// Without PLAYWRIGHT_DIR the WebKit half is skipped, and says so. `OVERLAY_SHOTS=<folder>` keeps a picture of each window,
// and three of each field's screen: `whole`, `cut` (as an older WebKit has it) and `cut-bare` (that, without the sheet).

import { after, test } from "node:test";
import assert from "node:assert/strict";
import { existsSync, mkdirSync, readFileSync, readdirSync } from "node:fs";
import { createRequire } from "node:module";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { splitList } from "./css-selectors.mjs";
import { DETAILS } from "./details-fixtures.mjs";

const here = dirname(fileURLToPath(import.meta.url));
const J = JSON.stringify;
const DIST = resolve(here, "../dist/assets");
const HUB = resolve(here, "../../../target/release/pill-hub");
const skip = (!process.env.CHROME && "CHROME is not set") || (!existsSync(DIST) && "no build");
const shots = process.env.OVERLAY_SHOTS ? resolve(process.env.OVERLAY_SHOTS) : null;

const VIEWS = [
  { name: "desktop", width: 1440, height: 900, finger: false, phone: false },
  { name: "tablet", width: 834, height: 1194, finger: true, phone: false },
  { name: "phone", width: 390, height: 844, finger: true, phone: true },
];

async function launch(engine) {
  if (engine === "webkit") return createRequire(join(resolve(process.env.PLAYWRIGHT_DIR), "package.json"))("playwright").webkit.launch();
  const { chromeExecutable } = await import("./playwright-launch.mjs");
  const { chromium } = await import("playwright-core");
  return chromium.launch({ args: ["--no-sandbox"], executablePath: chromeExecutable() });
}
const context = (browser, v, more = {}) => browser.newContext({ viewport: { width: v.width, height: v.height }, deviceScaleFactor: 2, hasTouch: v.finger, isMobile: v.finger, ...more });

// ------------------------------------------------------------------------------------------------- the built sheets

/** The built stylesheets, in the cascade rank order `chunks.ts` (`sNN-` first, unnamed after) gives them in the app. */
const rankOf = (name) => Number(/^s(\d\d)-/.exec(name)?.[1] ?? 100);
const built = () => {
  const names = readdirSync(DIST)
    .filter((n) => n.endsWith(".css"))
    .sort((a, b) => rankOf(a) - rankOf(b) || a.localeCompare(b));
  return names.map((n) => readFileSync(join(DIST, n), "utf8")).join("\n");
};
/** What has a shadow tree of the browser's own, where the older WebKit applies no scoped rule. */
const HOSTS = "details,input:not([type=checkbox],[type=radio]),textarea,progress,meter,video,audio";
/** The same with no scope reaching one of them or into it, as the older WebKit has it. */
const cut = (css) => css.replace(/@scope\s*\(\.bd\)\s*to\s*\(/g, `@scope (.bd) to (${HOSTS},`).replace(/@scope\s*\(\.bd\)\s*\{/g, `@scope (.bd) to (${HOSTS}){`);
/** A selector of details-scope.css's for a field itself: how far its board reaches is said after the field. */
const FOR_FIELD = /:where\(\.bd :is\([^{}]*\binput,\s*textarea|(?:input|textarea)(?::first-child)?:where\(\.bd /;
/** The same without those rules. */
const bareFields = (css) => css.replace(/[^{};]*\{[^{}]*\}/g, (rule) => (FOR_FIELD.test(rule.slice(0, rule.indexOf("{"))) ? "" : rule));
/** The same without details-scope.css: every rule that names a `details` inside a `:where()`. */
const bare = (css) => css.replace(/[^{};]*(?::where\((?:\.bd|\.s10g|\.me)?[^{}()]*\bdetails\b)[^{}]*\{[^{}]*\}/g, "");

const STILL = "<style>*,*::before,*::after{transition:none!important;animation:none!important}</style>";
const page = (css, body, mode, phone, still = STILL) =>
  `<!doctype html><html data-mode="${mode}" data-u-at="${phone ? "phone" : "desk"}"><head><meta charset="utf-8"><meta name="viewport" content="width=device-width"><style>${css}</style>${still}</head><body><div id="root"><div class="bd"><div class="scr pd app r27${phone ? " phn" : ""}" data-mode="${mode}">${body}</div></div></div></body></html>`;

/** Every element of every `<details>`: its name, and all that is computed for it and its `::before` and `::after`. */
const READ = `(() => [...document.querySelectorAll('[data-i]')].map((w) => [...w.querySelectorAll('details, details *')].map((e) => {
  const o = {};
  for (const part of ['', '::before', '::after']) {
    const c = getComputedStyle(e, part || null);
    if (part && (c.content === 'none' || c.content === 'normal')) continue;
    for (const p of c) if (!p.startsWith('--')) o[part + p] = c.getPropertyValue(p);
  }
  return [e.tagName.toLowerCase() + (e.getAttribute('class') ? '.' + e.getAttribute('class').trim().split(/\\s+/).join('.') : ''), o];
})))()`;
/** The boards' fields, and where they stand: some boards say nothing of some, whose placeholder must stay as it is. */
const FIELDS = [
  `<label class="fld"><input data-f placeholder="Paste the code"></label>`,
  `<label class="srch"><input data-f type="search" placeholder="Search"></label>`,
  `<div class="comp"><textarea data-f placeholder="Say it"></textarea></div>`,
  `<div class="pal"><div class="pf"><input data-f placeholder="Find"></div></div>`,
  `<div class="cmp"><textarea data-f placeholder="Say it"></textarea></div>`,
];
const PLACES = [
  ["the page", (f) => f],
  ["settings", (f) => `<div class="stk s10g">${f}</div>`],
  ["search", (f) => `<div class="s10h">${f}</div>`],
  ["a task", (f) => `<div class="s10e">${f}</div>`],
  ["a page's body", (f) => `<div class="main">${f}</div>`],
  ["a thread", (f) => `<div class="th">${f}</div>`],
  ["a thread in a page's body", (f) => `<div class="main"><div class="th">${f}</div></div>`],
  ["an ask", (f) => `<article class="ask">${f}</article>`],
  ["an ask in a thread", (f) => `<div class="main"><div class="th"><article class="ask">${f}</article></div></div>`],
];
/** The rest of what a board's rule finds a field by, and every kind of field with nothing round it. */
const KINDS = [
  ...FIELDS,
  `<div class="comp"><div class="comp-t"><textarea data-f></textarea></div></div>`,
  `<div class="comp"><textarea data-f hidden></textarea></div>`,
  `<label class="fld sm"><input data-f></label>`,
  `<div class="gkv"><label class="fld"><input data-f></label></div>`,
  `<label class="fld"><textarea data-f></textarea></label>`,
  `<label class="fld num"><input data-f type="number" value="17"></label>`,
  `<div class="pz-d"><input data-f></div>`,
  `<input data-f type="file" class="sr">`,
  `<input data-f class="u-input mono" style="transition:opacity 1s;animation:spin 1s">`,
  ...["text", "search", "password", "email", "url", "tel", "number", "date", "time", "file", "color", "range"].map((t) => `<input data-f type="${t}">`),
  ...["textarea", "progress", "meter", "video", "audio"].map((t) => `<${t} data-f></${t}>`),
  // Whose own sheets come after details-scope.css.
  `<div class="onb"><input data-f class="onb-in"></div>`,
  `<div class="onb"><textarea data-f class="onb-cpt"></textarea></div>`,
  `<div class="u-sheet"><textarea data-f class="pm-t"></textarea></div>`,
  `<div class="dla"><input data-f class="pdfe-field"></div>`,
  `<div class="dla"><textarea data-f class="pdfe-fsheet-input"></textarea></div>`,
  `<div class="dlv-rl-composer"><textarea data-f class="dlv-rl-field"></textarea></div>`,
  `<div class="dlv-tab-edit"><input data-f class="dlv-tab-input"></div>`,
];
const AROUND = [
  ...PLACES,
  ["Roles, Search's and a task's screen at once", (f) => `<div class="main s10h s10e">${f}</div>`],
  ["the sidebar", (f) => `<div class="col">${f}</div>`],
  ["a sheet", (f) => `<div class="sheet">${f}</div>`],
];
/** Every field: its name, and its size and all that is computed for it. */
const READ_FIELDS = `[...document.querySelectorAll('[data-f]')].map((e) => {
  const c = getComputedStyle(e), r = e.getBoundingClientRect(), o = { 'its box': [r.width, r.height].join('x') };
  for (const p of c) if (!p.startsWith('--')) o[p] = c.getPropertyValue(p);
  return [[e.localName + (e.type ? '[' + e.type + ']' : ''), ...e.classList].join('.'), o];
})`;
/** Every selector in a scope. */
const SCOPED = `(() => {
  const out = new Set();
  const walk = (at, scoped) => {
    for (const r of at.cssRules ?? []) {
      if (scoped && r.selectorText) out.add(r.selectorText);
      walk(r, scoped || r.cssText.startsWith('@scope'));
    }
  };
  for (const s of document.styleSheets) walk(s, false);
  return [...out];
})()`;
/** What a selector's subject is: all after its last combinator. */
const subjectOf = (sel) => splitList(sel.replace(/\s*([>+~])\s*/g, " "), " ").at(-1);
/** Takes every rule for a placeholder out of every scope, and says how many there were. */
const UNSCOPE = `(() => {
  let n = 0;
  const walk = (at, scoped) => {
    for (let i = at.cssRules.length - 1; i >= 0; i--) {
      const r = at.cssRules[i];
      if (scoped && r.selectorText?.includes('::placeholder')) (at.deleteRule(i), n++);
      else if (r.cssRules) walk(r, scoped || r.cssText.startsWith('@scope'));
    }
  };
  for (const s of document.styleSheets) walk(s, false);
  return n;
})()`;
const differ = (a, b, of = (i) => DETAILS[i][0]) => {
  const out = [];
  a.forEach((els, i) =>
    els.forEach(([name, was], k) => {
      const now = b[i][k][1];
      const props = [...new Set([...Object.keys(was), ...Object.keys(now)])].filter((p) => was[p] !== now[p]);
      if (props.length) out.push(`${of(i)}: ${name}: ${props.slice(0, 6).map((p) => `${p} ${was[p]} -> ${now[p]}`).join("; ")}`);
    }),
  );
  return out;
};

/** The classes every floating part is given, read from its own source: a new one is held to the same. */
function overlayClasses() {
  const out = new Set(["u-menu u-on-float", "u-menu u-menu-sheet u-on-float", "u-sheet u-sheet-in u-kit u-on-panel", "cxm"]);
  const src = resolve(here, "../src");
  for (const f of readdirSync(src, { recursive: true }).filter((n) => String(n).endsWith(".tsx"))) {
    const text = readFileSync(join(src, String(f)), "utf8");
    for (const m of text.matchAll(/<(?:Popover|Menu|MenuSub|Dialog|AlertDialog|Combobox|HoverCard|TriggerMenu)Content\b/g)) {
      const at = text.slice(m.index, m.index + 700);
      const c = /\bclass=("[^"]*"|\{)/.exec(at);
      if (!c) continue;
      if (c[1] !== "{") {
        out.add(c[1].slice(1, -1));
        continue;
      }
      let depth = 0;
      let end = c.index + 6;
      do depth += at[end] === "{" ? 1 : at[end] === "}" ? -1 : 0;
      while (depth > 0 && ++end < at.length);
      for (const s of at.slice(c.index, end).matchAll(/"([a-z][\w -]*)"/g)) out.add(s[1]);
    }
  }
  return [...out].filter((c) => !/^(phone|mobile|side|true|false)$/.test(c)).sort();
}
/** The boxes with a height of their own, whose middle row is meant to fill it: the model picker. */
const OWN_HEIGHT = /(^| )u-mp( |$)/;
/** Each overlay that is a grid, made 300px taller than its content: how far any of its three rows moved or grew. */
const STRETCH = (classes) => `(() => {
  const out = [];
  let seen = 0;
  for (const c of ${J(classes)}) {
    const e = document.createElement('div');
    e.className = c;
    e.setAttribute('popover', 'manual');
    e.innerHTML = '<div style="min-height:20px">a</div><div style="min-height:20px">b</div><div style="min-height:20px">c</div>';
    document.querySelector('.scr').append(e);
    e.showPopover();
    if (getComputedStyle(e).display === 'grid') {
      seen++;
      const rows = () => [...e.children].map((k) => { const r = k.getBoundingClientRect(), b = e.getBoundingClientRect(); return [r.top - b.top, r.height]; });
      const was = rows(), h = e.offsetHeight;
      e.style.setProperty('max-height', 'none', 'important');
      e.style.setProperty('height', h + 300 + 'px', 'important');
      const now = rows();
      const off = Math.max(...was.flat().map((v, i) => Math.abs(v - now.flat()[i])));
      if (off > 1) out.push(c + ': ' + Math.round(off) + 'px');
    }
    e.remove();
  }
  return { seen, out };
})()`;

const engines = (extra) => ["chrome", "webkit"].map((engine) => [engine, skip || extra || (engine === "webkit" && !process.env.PLAYWRIGHT_DIR && "PLAYWRIGHT_DIR is not set: WebKit is not measured")]);

for (const [engine, off] of engines()) {
  test(`${engine}: every <details> is drawn the same where no scoped rule reaches into it`, { skip: off, timeout: 300_000 }, async () => {
    const browser = await launch(engine);
    try {
      const css = built();
      assert.ok(cut(css) !== css, "the build has the boards' scopes");
      const without = bare(css);
      assert.ok(without.length < css.length - 2000, "details-scope.css is found in the build");
      const body = DETAILS.map(([, html], i) => `<div data-i="${i}" style="display:contents">${html}</div>`).join("");
      const bad = [];
      for (const v of VIEWS)
        for (const mode of v.name === "desktop" ? ["ink", "paper"] : ["ink"]) {
          const ctx = await context(browser, v);
          const read = async (sheet) => {
            const p = await ctx.newPage();
            await p.setContent(page(sheet, body, mode, v.phone));
            const got = await p.evaluate(READ);
            const chev = await p.evaluate(`(() => { const e = document.querySelector('.onb details.psx > summary > svg.ic.s'), r = e.getBoundingClientRect(), c = getComputedStyle(e); return { w: r.width, h: r.height, fill: c.fill, stroke: c.stroke }; })()`);
            await p.close();
            return { got, chev };
          };
          const at = `${engine} ${v.name} ${mode}`;
          const whole = await read(css);
          const lost = await read(cut(css));
          // The stand-in shows the defect: without the sheet, much of what is in a `<details>` changes.
          if (v.name === "desktop" && mode === "ink") assert.ok(differ(whole.got, (await read(cut(without))).got).length > 40, "without details-scope.css the scopes' loss is seen");
          bad.push(...differ(whole.got, lost.got).map((x) => `${at}: ${x}`));
          // And where scopes work the sheet draws nothing of its own.
          bad.push(...differ((await read(without)).got, whole.got).map((x) => `${at}, scopes whole: ${x}`));
          for (const [as, c] of [["whole", whole.chev], ["cut", lost.chev]])
            if (Math.abs(c.w - c.h) > 0.5 || c.w < 12 || c.w > 18 || c.fill !== "none" || c.stroke === "none") bad.push(`${at}, scopes ${as}: the sign-in's chevron ${J(c)}`);
          await ctx.close();
        }
      // Asked for less motion, with nothing here holding it still: the boards' own rule for it, said again.
      const ctx = await context(browser, VIEWS[0], { reducedMotion: "reduce" });
      const calm = async (sheet) => {
        const p = await ctx.newPage();
        await p.setContent(page(sheet, body, "ink", false, ""));
        const got = await p.evaluate(READ);
        await p.close();
        return got;
      };
      const whole = await calm(css);
      bad.push(...differ(whole, await calm(cut(css))).map((x) => `${engine}, less motion: ${x}`));
      bad.push(...differ(await calm(without), whole).map((x) => `${engine}, less motion, scopes whole: ${x}`));
      await ctx.close();
      assert.deepEqual(bad, []);
    } finally {
      await browser.close();
    }
  });

  test(`${engine}: a placeholder keeps its color where no scoped rule reaches into a field`, { skip: off, timeout: 120_000 }, async () => {
    const browser = await launch(engine);
    try {
      const css = built();
      const fields = PLACES.flatMap(([, wrap]) => FIELDS.map((f) => wrap(f))).join("");
      const names = PLACES.flatMap(([at]) => FIELDS.map((f) => `${at}: ${[...f.matchAll(/class="([^"]+)"/g)].at(-1)[1]}`));
      const ctx = await context(browser, VIEWS[0]);
      const read = async (sheet, mode, lost) => {
        const p = await ctx.newPage();
        await p.setContent(page(sheet, fields, mode, false));
        if (lost) assert.ok((await p.evaluate(UNSCOPE)) >= 4, "the scoped rules for a placeholder are found");
        const got = await p.evaluate(`[...document.querySelectorAll('[data-f]')].map((e) => { const c = getComputedStyle(e, '::placeholder'); return c.color + ' ' + c.opacity; })`);
        await p.close();
        return got;
      };
      // The stand-in shows the defect: without the sheet's own rule for them the color goes.
      const mute = css.replace(/:where\(\.bd [^{}]*\)::placeholder\{[^{}]*\}/g, "");
      assert.ok(mute.length < css.length, "the sheet's rule for a placeholder is found in the build");
      for (const mode of ["ink", "paper"]) {
        const whole = await read(css, mode, false);
        assert.equal(whole.length, names.length);
        assert.notDeepEqual(await read(mute, mode, true), whole, "without details-scope.css the scopes' loss is seen");
        const lost = await read(css, mode, true);
        const off = (was, now) => names.flatMap((n, i) => (now[i] === was[i] ? [] : [`${n}: ${was[i]} -> ${now[i]}`]));
        assert.deepEqual(off(whole, lost), [], `${engine} ${mode}`);
        assert.deepEqual(off(await read(mute, mode, false), whole), [], `${engine} ${mode}: where scopes work the sheet draws nothing of its own`);
      }
      await ctx.close();
    } finally {
      await browser.close();
    }
  });

  test(`${engine}: every field is drawn the same where no scoped rule reaches it`, { skip: off, timeout: 600_000 }, async () => {
    const browser = await launch(engine);
    try {
      const css = built();
      const without = bareFields(css);
      assert.ok(without.length < css.length - 3000, "details-scope.css's rules for a field are found in the build");
      const all = AROUND.flatMap(([at, wrap]) => KINDS.map((f) => [`${at}: ${f.replace(/ data-f| placeholder="[^"]*"/g, "")}`, wrap(f)]));
      const body = all.map(([, html]) => html).join("");
      const of = (i) => all[i][0];
      const bad = [];
      const names = new Set();
      const missed = new Map();
      for (const [v, mode, reducedMotion] of [...VIEWS.map((v) => [v, "ink"]), [VIEWS[0], "paper"], [VIEWS[0], "ink", "reduce"]]) {
        const ctx = await context(browser, v, { reducedMotion });
        const read = async (sheet) => {
          const p = await ctx.newPage();
          await p.setContent(page(sheet, body, mode, v.phone, ""));
          const got = (await p.evaluate(READ_FIELDS)).map((x) => [x]);
          // A rule of a board's for a field that no field here is found by: a new one needs its field, and its line in the sheet.
          // Left out: what holds only check boxes and radios (an older WebKit reaches those), `.dr`, on no field today, and a
          // field that is a screen itself (`textarea:where(.s10h)`, the other half of how tools/boards.py holds a rule).
          if (sheet === css && !reducedMotion) {
            const sels = (await p.evaluate(SCOPED)).flatMap((l) => splitList(l)).filter((x) => /^(?:input|textarea)\b|:is\((?:input|textarea)\b/.test(subjectOf(x)) && !/::|\.(?:md|seg|op|bt|ck|dr)\b|:where\(\.(?:s10\w|th \.ask)\)$/.test(x));
            const lost = await p.evaluate(`${J(sels)}.filter((x) => ![...document.querySelectorAll('[data-f]')].some((e) => e.matches(x)))`);
            for (const x of sels) names.add(x);
            for (const x of sels) missed.set(x, (missed.get(x) ?? true) && lost.includes(x));
          }
          await p.close();
          return got;
        };
        const at = [engine, v.name, mode, ...(reducedMotion ? ["less motion"] : [])].join(" ");
        const whole = await read(css);
        assert.equal(whole.length, all.length);
        bad.push(...differ(whole, await read(cut(css)), of).map((x) => `${at}: ${x}`));
        // The stand-in shows the defect, and where scopes work the sheet draws nothing of its own.
        assert.ok(differ(whole, await read(cut(without)), of).length > 100, `${at}: without the sheet's rules the scopes' loss is seen`);
        bad.push(...differ(await read(without), whole, of).map((x) => `${at}, scopes whole: ${x}`));
        await ctx.close();
      }
      assert.ok(names.size >= 15, `the boards' rules for a field are found: ${names.size}`);
      bad.push(...[...missed].filter(([, no]) => no).map(([x]) => `${engine}: a board's rule for a field that no field here has: ${x}`));
      assert.deepEqual(bad, []);
    } finally {
      await browser.close();
    }
  });

  test(`${engine}: a search field has no clear button of the browser's own where no scoped rule reaches into it`, { skip: off, timeout: 120_000 }, async () => {
    const browser = await launch(engine);
    try {
      const css = built();
      const mute = css.replace(/:where\(\.bd [^{}]*\)::-webkit-search-cancel-button\{[^{}]*\}/g, "");
      assert.ok(mute.length < css.length, "the sheet's rules for it are found in the build");
      const at = PLACES.filter(([n]) => ["the page", "a task", "a page's body", "an ask", "an ask in a thread"].includes(n));
      const ctx = await context(browser, VIEWS[0]);
      const p = await ctx.newPage();
      // Words in it and the pointer on it: when a browser draws the button. Pictures, as no style of it can be read.
      const look = async (sheet) => {
        const out = [];
        for (const [, wrap] of at) {
          await p.setContent(page(sheet, `<div style="position:fixed;top:0;left:0;width:320px;height:200px">${wrap(FIELDS[1])}</div>`, "ink", false));
          const f = p.locator("[data-f]");
          await f.fill("venue");
          await f.evaluate((e) => e.blur());
          await f.hover();
          out.push((await f.screenshot()).toString("base64"));
        }
        return out;
      };
      const whole = await look(css);
      const lost = await look(cut(css));
      const bare = await look(cut(mute));
      at.forEach(([n], i) => {
        assert.ok(lost[i] === whole[i], `${engine}: ${n}: a clear button is drawn`);
        // Playwright's WebKit paints none, with the rules or without, so there this holds nothing.
        if (engine === "chrome") assert.ok(bare[i] !== whole[i], `${engine}: ${n}: without the sheet's rules the scopes' loss is seen`);
      });
      await ctx.close();
    } finally {
      await browser.close();
    }
  });

  test(`${engine}: no floating grid spreads its rows over a height that is not its content's`, { skip: off, timeout: 120_000 }, async () => {
    const browser = await launch(engine);
    try {
      const classes = overlayClasses().filter((c) => !OWN_HEIGHT.test(c));
      assert.ok(classes.length > 50 && classes.includes("pcf"), `the overlays are found: ${classes.length}`);
      for (const v of VIEWS) {
        const ctx = await context(browser, v);
        const p = await ctx.newPage();
        await p.setContent(page(built(), "", "ink", v.phone));
        const got = await p.evaluate(STRETCH(classes));
        assert.ok(got.seen >= 5, `grids among them: ${got.seen}`);
        assert.deepEqual(got.out, [], `${engine} ${v.name}: these grow with the box (a row of 1fr, or rows that stretch)`);
        await ctx.close();
      }
    } finally {
      await browser.close();
    }
  });
}

// ------------------------------------------------------------------------------------------------- in the app

const live = !existsSync(HUB) && "no pill-hub build";
let app = null;
/** A second hub with nothing in it, so no thread runs there: what the update's question says then. */
let empty = null;
const at = {};
const stop = new AbortController();
const begin = async () => {
  if (app) return;
  const { cmd, openApp, rows } = await import("./browser.mjs");
  app = await openApp({ signal: stop.signal });
  empty = await openApp({ bare: true, signal: stop.signal });
  at.project = app.world.projects[0];
  cmd(app.hub, "thread.create", { project: at.project, title: "Pick the venue", harness: "claude-code" });
  const thread = rows(app.hub, "thread").find((t) => t.title === "Pick the venue").id;
  cmd(app.hub, "ask.raise", { thread, title: "Which day do we ship?", context: "The venue closes on Friday.", parts: [{ id: "day", kind: "choice", question: "Which day?", options: [{ id: "fri", label: "Friday", consequence: "Before the weekend." }, { id: "mon", label: "Monday", consequence: "A quieter start." }], recommended: "fri" }] });
  at.ask = rows(app.hub, "ask").find((a) => a.title === "Which day do we ship?").id;
  cmd(app.hub, "thread.create", { project: at.project, title: "Name the release", harness: "claude-code" });
  at.thread = rows(app.hub, "thread").find((t) => t.title === "Name the release").id;
  cmd(app.hub, "ask.raise", { thread: at.thread, title: "Name the release", context: "The notes go out with it.", parts: [{ id: "name", kind: "text", question: "What do we call it?" }] });
  at.outcome = rows(app.hub, "outcome").find((o) => o.project === at.project).id;
  cmd(app.hub, "item.file", { project: at.project, outcome: at.outcome, title: "Confirm the office address", closes_on: { kind: "manual" }, holder: { kind: "member", member: rows(app.hub, "member")[0].id } });
  at.item = rows(app.hub, "item").find((i) => i.title === "Confirm the office address").id;
  if (shots) mkdirSync(shots, { recursive: true });
};
after(async () => {
  await Promise.all([app?.close(), empty?.close()]);
  stop.abort();
});

/** A window as it is drawn, and what is wrong with it. `fits`: it is as tall as its content, so nothing is left under it. */
const LOOK = (sel, { fits, touch }) => `(() => {
  const e = document.querySelector(${J(sel)}), c = getComputedStyle(e), r = e.getBoundingClientRect(), bad = [];
  const rgb = (s) => { const x = document.createElement('canvas').getContext('2d', { willReadFrequently: true }); x.fillStyle = s; x.fillRect(0, 0, 1, 1); return [...x.getImageData(0, 0, 1, 1).data]; };
  const lum = (s) => { const [a, b, d] = rgb(s).slice(0, 3).map((v) => ((v /= 255) <= 0.03928 ? v / 12.92 : ((v + 0.055) / 1.055) ** 2.4)); return 0.2126 * a + 0.7152 * b + 0.0722 * d; };
  const ratio = (a, b) => { const [x, y] = [lum(a), lum(b)].sort((m, n) => n - m); return (x + 0.05) / (y + 0.05); };
  if (!e.closest('.bd > .scr.pd')) bad.push('drawn outside the app\\'s frame');
  if (rgb(c.backgroundColor)[3] !== 255) bad.push('see-through: ' + c.backgroundColor);
  if (ratio(c.color, c.backgroundColor) < 4.5) bad.push('its words do not read: ' + c.color + ' on ' + c.backgroundColor);
  if (!/^"?Instrument Sans/.test(c.fontFamily)) bad.push('type: ' + c.fontFamily);
  for (const v of ['--panel', '--control', '--text', '--button', '--t-ui']) if (!c.getPropertyValue(v)) bad.push('no ' + v);
  if (c.boxSizing !== 'border-box' && !e.matches('.srp, .pal')) bad.push('box: ' + c.boxSizing);
  if (r.left < -0.5 || r.right > innerWidth + 0.5 || r.top < -0.5 || r.bottom > innerHeight + 0.5) bad.push('past the window: ' + [r.left, r.top, r.right, r.bottom]);
  for (const s of e.querySelectorAll('svg:has(> use)')) {
    if (!s.getClientRects().length) continue;
    const q = s.getBoundingClientRect(), k = getComputedStyle(s);
    if (q.width > 24.5 || q.height > 24.5 || (k.stroke === 'none' && k.fill === 'rgb(0, 0, 0)')) bad.push('icon ' + s.getAttribute('class') + ': ' + [q.width, q.height, k.fill, k.stroke]);
  }
  if (${!!fits}) {
    const kids = [...e.children].filter((k) => k.getClientRects().length && !/absolute|fixed/.test(getComputedStyle(k).position));
    const left = r.bottom - parseFloat(c.paddingBottom) - parseFloat(c.borderBottomWidth) - Math.max(...kids.map((k) => k.getBoundingClientRect().bottom + parseFloat(getComputedStyle(k).marginBottom)));
    if (Math.abs(left) > 1.5 && e.scrollHeight <= e.clientHeight) bad.push('room left under its content: ' + left);
    if (c.display === 'grid' && c.alignContent !== 'start') bad.push('its rows stretch: ' + c.alignContent);
  }
  if (${!!touch}) for (const b of e.querySelectorAll(${J(touch || "x")})) if (b.getBoundingClientRect().height < 43.5) bad.push('under 44px: ' + b.textContent.trim() + ' ' + b.getBoundingClientRect().height);
  return bad;
})()`;
/**
 * Waits for a window to arrive: every animation and transition of its own ended, then where it is and how clear it is
 * unchanged for a quarter second. Standing still is not enough: WebKit on a slow machine holds a sheet on its way in's
 * first frame, a whole screen down, for longer than that. Answers what still ran after 10 s, which is a fault.
 */
const ARRIVED = (sel) => `(async () => {
  const el = () => document.querySelector(${J(sel)});
  const runs = () => (el()?.getAnimations() ?? []).filter((a) => a.pending || a.playState === 'running');
  const at = () => { const e = el(); if (!e) return ''; const r = e.getBoundingClientRect(); return [r.left, r.top, r.width, r.height, getComputedStyle(e).opacity].join(); };
  const end = performance.now() + 10000;
  let was = at(), since = performance.now();
  while (performance.now() < end) {
    await new Promise((r) => setTimeout(r, 25));
    const now = at();
    if (now !== was || runs().length) (was = now), (since = performance.now());
    else if (performance.now() - since >= 250) return [];
  }
  return ['never came to rest: ' + (runs().map((a) => (a.animationName ?? a.transitionProperty) + ' ' + a.playState + (a.pending ? ' (pending)' : '') + ' at ' + a.currentTime).join(', ') || was)];
})()`;
const SCRIM = (sel) => `(() => { const c = getComputedStyle(document.querySelector(${J(sel)})), x = document.createElement('canvas').getContext('2d'); x.fillStyle = c.backgroundColor; x.fillRect(0, 0, 1, 1); return x.getImageData(0, 0, 1, 1).data[3] / 255; })()`;

/**
 * The question before an update: its parts near each other and no box line round it, and its title, its sentence and what
 * stops (`list`) starting on one line, the words themselves measured; and from the last of those words to the buttons, no
 * more than 20 px, whatever keeps them apart.
 */
const QUESTION = (list) => `(() => {
  const e = document.querySelector('.pcf'), bad = [];
  const kids = [...e.children].map((k) => k.getBoundingClientRect()), gaps = kids.slice(1).map((r, i) => r.top - kids[i].bottom);
  if (Math.max(...gaps) > 24) bad.push('its parts stand apart: ' + gaps);
  if (e.getBoundingClientRect().width > 440) bad.push('wide: ' + e.getBoundingClientRect().width);
  if (getComputedStyle(e).borderTopWidth !== '0px') bad.push('a line round it: ' + getComputedStyle(e).border);
  const parts = { title: e.querySelector('h2'), lead: e.querySelector(':scope > p'), stops: e.querySelector(${J(list)}) };
  if (!parts.title || !parts.lead || !parts.stops || parts.lead === parts.stops) return [...bad, 'not all there: ' + e.innerText];
  const x = Object.entries(parts).map(([k, el]) => { const r = document.createRange(); r.selectNodeContents(el); return [k, r.getBoundingClientRect().left]; });
  if (Math.max(...x.map((v) => v[1])) - Math.min(...x.map((v) => v[1])) > 0.5) bad.push('its words start apart: ' + x.map((v) => v.join(' ')).join(', '));
  const ink = (el) => { const r = document.createRange(); r.selectNodeContents(el); return r.getBoundingClientRect(); };
  const said = e.querySelector('.us-none, .us-stops'), words = [...said.querySelectorAll('.us-row-n, .us-row-s')];
  const over = ink(words[0] ?? said).top - ink(parts.lead).bottom, under = e.querySelector('.pcfb').getBoundingClientRect().top - ink(words.at(-1) ?? said).bottom;
  if (over > 20 || under > 20) bad.push('its last words float: ' + over + ' over them, ' + under + ' under');
  return bad;
})()`;
const askUpdate = async (p) => {
  await p.evaluate(`(__pill.fleet.fixture({ state: "available", scope: "nodes" }), (location.hash = "#/settings/updates"), true)`);
  await p.locator(".us-page section.upv button", { hasText: /^Update$/ }).first().click();
  // What stops, once the running threads are read.
  await p.waitForFunction(`!!document.querySelector(".pcf") && !document.querySelector(".pcf .us-stops-wait")`, null, { timeout: 20_000 });
};

/** The windows, each opened as a person opens it: `sel` the window, `scrim` what is behind it, `touch` what a finger presses in it. */
const WINDOWS = [
  {
    name: "update confirm",
    sel: ".pcf",
    scrim: ".pdk",
    fits: true,
    touch: ".btn",
    open: askUpdate,
    also: QUESTION(".us-stops .us-row-n"),
  },
  {
    name: "sign-in sheet",
    sel: ".u-sheet-in",
    scrim: ".u-scrim",
    touch: ".u-sheet-f > .u-btn",
    open: async (p) => {
      await p.evaluate(`(__pill.go({ project: null, screen: { kind: "settings-page", area: "integrations", path: ["github"] } }), true)`);
      await p.waitForSelector(".us-page");
      await p.evaluate(`(__pill.integrations.openSetup({ integration: "github" }), true)`);
      await p.waitForSelector(".u-sheet-in .u-sheet-f");
    },
  },
  {
    name: "dismiss an ask",
    sel: ".akd",
    scrim: ".akd-veil",
    fits: true,
    touch: ".akd-b > .btn",
    open: async (p) => {
      await p.evaluate(`(location.hash = ${J(`#/p/${at.project}/needs/${at.ask}`)}, true)`);
      await p.waitForSelector(`.main.akv[data-ask="${at.ask}"] .akd-more`, { timeout: 20_000 });
      await p.evaluate(`(__pillDismiss.openDismiss({ ask: ${J(at.ask)}, asker: "Hive", blocking: false, settled: false, from: document.querySelector('.main.akv[data-ask="${at.ask}"] .akd-more') }), true)`);
    },
  },
  {
    name: "new channel",
    sel: ".ab-dlg",
    scrim: ".ab-veil",
    fits: true,
    touch: ".ab-btn",
    only: (v) => !v.phone,
    open: async (p) => {
      await p.evaluate(`(__pill.go({ project: ${J(at.project)}, screen: { kind: "board" } }), true)`);
      const add = p.locator('[aria-label="New channel"]:visible').first();
      if (!(await add.isVisible().catch(() => false))) await p.locator('.ab-ib[aria-label="Channels"]').click({ timeout: 10_000 }).catch(() => {});
      await add.click();
    },
  },
  {
    name: "search",
    sel: ".srw .pal, .srw .srp",
    open: async (p) => {
      await p.evaluate(`(location.hash = "#/", true)`);
      await p.locator('button[aria-label^="Search"]:visible').first().click();
    },
  },
  {
    name: "start in",
    sel: ".ntp-pop, .ntp-sheet",
    fits: true,
    open: async (p) => {
      await p.evaluate(`(__pill.go({ project: ${J(at.project)}, screen: { kind: "new" } }), true)`);
      await p.locator(".ntp-pill:visible").first().click();
    },
  },
  // Last: it is on the other hub.
  {
    name: "update confirm, nothing running",
    empty: true,
    sel: ".pcf",
    scrim: ".pdk",
    fits: true,
    touch: ".btn",
    open: askUpdate,
    also: QUESTION(".us-none"),
  },
];

for (const [engine, off] of engines(live)) {
  test(`${engine}: the app's windows, on every surface, in Dark and Light, and in a palette`, { skip: off, timeout: 900_000 }, async () => {
    await begin();
    const browser = await launch(engine);
    const bad = [];
    try {
      console.log(`${engine} ${browser.version()}`);
      for (const v of VIEWS)
        for (const look of v.name === "desktop" ? ["ink", "paper", "nord"] : ["ink", "paper"]) {
          const mode = look === "paper" ? "paper" : "ink";
          const ctx = await context(browser, v);
          await ctx.addInitScript("globalThis.__PILL_TEST__ = true;");
          const p = await ctx.newPage();
          let on = app;
          const load = async () => {
            await p.goto("about:blank");
            await p.goto(`http://127.0.0.1:${on.port}/?mode=${mode}`);
            // A hub with nothing in it opens on Getting started.
            if (on === empty) await p.waitForFunction(`typeof __pill !== "undefined" && (__pill.onboarding.close(), true)`, null, { timeout: 40_000 });
            await p.waitForFunction(`typeof __pill !== "undefined" && !!document.querySelector(".col, .main") && !document.querySelector(".app[inert]")`, null, { timeout: 40_000 });
            // The palette on the page alone: the demo's member keeps none.
            if (look !== "nord") return;
            await p.evaluate(`(__pillAppearance.connectAppearance({ offered: () => true, prefs: () => ({ theme: "nord" }), save: async () => {} }), true)`);
            await p.waitForFunction(`document.documentElement.dataset.uTheme === "nord"`, null, { timeout: 10_000 });
          };
          await load();
          for (const w of WINDOWS) {
            if (w.only && !w.only(v)) continue;
            const name = `${engine} ${v.name} ${look}: ${w.name}`;
            const file = `${engine}-${v.name}-${look}-${w.name.replace(/\W+/g, "-")}.png`;
            const box = p.locator(w.sel).first();
            try {
              if (w.empty && on !== empty) {
                on = empty;
                await load();
              }
              await w.open(p);
              await box.waitFor({ state: "visible", timeout: 20_000 });
              bad.push(...(await p.evaluate(ARRIVED(w.sel))).map((x) => `${name}: ${x}`));
              bad.push(...(await p.evaluate(LOOK(w.sel, { fits: w.fits, touch: v.finger ? w.touch : "" }))).map((x) => `${name}: ${x}`));
              if (w.also) bad.push(...(await p.evaluate(w.also)).map((x) => `${name}: ${x}`));
              if (w.scrim) {
                const a = await p.evaluate(SCRIM(w.scrim));
                if (a < 0.2 || a > 0.8) bad.push(`${name}: its scrim is ${a}`);
              }
              if (shots) await p.screenshot({ path: join(shots, file) });
            } catch (e) {
              bad.push(`${name}: did not open: ${String(e.message).slice(0, 300)}`);
              if (shots) await p.screenshot({ path: join(shots, `FAIL-${file}`) }).catch(() => {});
            }
            // Closed for the next one; a page it stays open on is loaded again.
            await p.keyboard.press("Escape");
            await box.waitFor({ state: "hidden", timeout: 3_000 }).catch(load);
          }
          await ctx.close();
        }
      assert.deepEqual(bad, []);
    } finally {
      await browser.close();
    }
  });
}

/** The screens whose fields leaned on a board's rule: each opened as a person opens it, `field` the one it is about. */
const SCREENS = [
  { name: "search", field: ".srw .pf input", open: WINDOWS.find((w) => w.name === "search").open },
  { name: "task note", field: "#itm-n", open: (p) => p.evaluate(`(__pill.go({ project: ${J(at.project)}, screen: { kind: "outcome", id: ${J(at.outcome)}, item: ${J(at.item)} } }), true)`) },
  {
    name: "sign-in code",
    field: '.us-page .acx input[placeholder="Paste the code"]',
    open: async (p) => {
      await p.evaluate(`(location.hash = "#/settings/models/claude-code", true)`);
      // Begun on the hub, which every page then shows as begun: one started before is there already, or has lapsed.
      const field = p.locator('.us-page .acx input[placeholder="Paste the code"]').first();
      await p.locator(".us-page .acx .acx-acct").first().waitFor({ timeout: 20_000 });
      for (let i = 0; i < 5 && !(await field.isVisible()); i++) {
        await p.evaluate(`__pill.the().send("account.sign_in", { account: "Claude Max" }).answer.then(() => true, () => false)`);
        await field.waitFor({ timeout: 4_000 }).catch(() => {});
      }
    },
  },
  { name: "answer in a thread", field: "article.ask .comp.sl input", open: (p) => p.evaluate(`(location.hash = ${J(`#/p/${at.project}/t/${at.thread}`)}, true)`) },
  {
    name: "attach",
    field: ".rfw .pf input",
    open: async (p) => {
      await p.evaluate(`(location.hash = ${J(`#/p/${at.project}/t/${at.thread}`)}, true)`);
      await p.locator("article.ask .akna-clip:visible").first().click();
    },
  },
];
/** The scoped blocks of every sheet on the page as they are written, kept for `RECUT`: read back from a rule, a browser
 * loses a shorthand of a variable that a longhand follows (`font:var(--t-title);line-height:32px`). */
const SCOPES = `(async () => {
  const blocks = (css) => {
    const out = [];
    for (let at = css.indexOf('@scope'); at >= 0; at = css.indexOf('@scope', at)) {
      let depth = 0, quote = '', i = at;
      for (; i < css.length; i++) {
        const c = css[i];
        if (c === '\\\\') i++;
        else if (quote) quote = c === quote ? '' : quote;
        else if (c === '"' || c === "'") quote = c;
        else if (c === '{') depth++;
        else if (c === '}' && !--depth) break;
      }
      out.push(css.slice(at, i + 1));
      at = i + 1;
    }
    return out;
  };
  globalThis.__scopes = new Map(await Promise.all([...document.styleSheets].filter((s) => s.href).map(async (s) => [s, blocks(await (await fetch(s.href)).text())])));
  return true;
})()`;
/**
 * Cuts the scopes of the sheets on the page, as `cut` does a sheet's text, each where it stands: in the sheet, or in an
 * `@media`, `@supports` or `@layer` of it. One inside another scope is cut with that one. With `bare`, takes details-scope.css's rules for
 * a field out too. Answers how many it changed.
 */
const RECUT = (bare) => `(() => {
  const HOSTS = ${J(HOSTS)}, cut = ${cut}, FOR_FIELD = ${FOR_FIELD};
  const scopesOf = (at) => [...(at.cssRules ?? [])].flatMap((r, i) => (r.cssText.startsWith('@scope') ? [[at, i]] : scopesOf(r)));
  let n = 0;
  for (const s of document.styleSheets) {
    const rules = [...s.cssRules], scoped = scopesOf(s);
    if (${bare}) {
      for (let i = rules.length - 1; i >= 0; i--) if (FOR_FIELD.test(rules[i].selectorText ?? '')) (s.deleteRule(i), n++);
      continue;
    }
    const written = __scopes.get(s) ?? [];
    if (scoped.length !== written.length) throw new Error(s.href + ': ' + scoped.length + ' scopes on the page, ' + written.length + ' in its text');
    scoped.forEach(([at, i], k) => {
      const now = cut(written[k]);
      if (now === written[k]) return;
      (at.deleteRule(i), at.insertRule(now, i), n++);
    });
  }
  return n;
})()`;
/** Every field on the page that is drawn: where it is, all that is computed for it, and where what it stands in is. */
const READ_LIVE = `[...document.querySelectorAll(${J(HOSTS)})].filter((e) => e.localName !== 'details' && e.getClientRects().length).map((e) => {
  const box = (x) => { const r = x.getBoundingClientRect(); return [r.left, r.top, r.width, r.height].map((v) => Math.round(v * 100) / 100).join(' '); };
  const c = getComputedStyle(e), o = { 'its box': box(e), 'the box round it': box(e.parentElement) };
  for (const p of c) if (!p.startsWith('--')) o[p] = c.getPropertyValue(p);
  return [[[e.localName + '[' + e.type + ']', ...e.classList].join('.') + ' ' + (e.getAttribute('aria-label') || e.placeholder || e.id), o]];
})`;

/** A sheet with a scope everywhere one may stand, each saying one property; the last is no board's, so it is never cut. */
const NESTED = `@scope (.bd){.f{--sheet:1}}
@media (min-width:1px){.f{--between:1}@scope (.bd) to (.end){.f{--media:1}}.f{--after:1}@supports (display:grid){@scope (.app){@scope (.bd){.f{--supports:1}}}}}
@layer k{@scope (.bd){.f{--layer:1}}}
@media (forced-colors:none){@scope (.bd .f){:scope{--kept:1}}}`;
for (const [engine, off] of engines()) {
  test(`${engine}: a scope is cut where it stands, in the sheet or in a rule round it`, { skip: off, timeout: 60_000 }, async () => {
    const browser = await launch(engine);
    try {
      const p = await browser.newPage();
      await p.route("http://sheet.test/**", (r) =>
        r.request().url().endsWith(".css")
          ? r.fulfill({ contentType: "text/css", body: NESTED })
          : r.fulfill({ contentType: "text/html", body: `<!doctype html><link rel="stylesheet" href="/a.css"><div class="app"><div class="bd"><input class="f"><span class="f"></span></div></div>` }),
      );
      await p.goto("http://sheet.test/");
      await p.evaluate(SCOPES);
      const READ_NESTED = `(() => {
        const shape = (at) => [...(at.cssRules ?? [])].map((r) => [r.constructor.name, shape(r)]);
        const said = (sel) => ['sheet', 'between', 'media', 'after', 'supports', 'layer', 'kept'].filter((v) => getComputedStyle(document.querySelector(sel)).getPropertyValue('--' + v));
        return { shape: shape(document.styleSheets[0]), input: said('input'), span: said('span') };
      })()`;
      const whole = await p.evaluate(READ_NESTED);
      const all = ["sheet", "between", "media", "after", "supports", "layer", "kept"];
      assert.deepEqual([whole.input, whole.span], [all, all], "every rule reaches both while the scopes are whole");
      assert.equal(await p.evaluate(RECUT(false)), 4, "the boards' scopes are cut, and no other");
      const lost = await p.evaluate(READ_NESTED);
      assert.deepEqual(lost.input, ["between", "after", "kept"], "no board's scope reaches the field");
      assert.deepEqual(lost.span, all, "what is no field keeps every rule");
      assert.deepEqual(lost.shape, whole.shape, "each is back where it stood");
    } finally {
      await browser.close();
    }
  });
}

for (const [engine, off] of engines(live)) {
  test(`${engine}: the app's fields stay as they are when no scoped rule reaches them, on every surface, in Dark and Light`, { skip: off, timeout: 900_000 }, async () => {
    await begin();
    const browser = await launch(engine);
    const bad = [];
    const seen = new Set();
    try {
      for (const v of VIEWS)
        for (const mode of ["ink", "paper"]) {
          const ctx = await context(browser, v);
          await ctx.addInitScript("globalThis.__PILL_TEST__ = true;");
          for (const w of SCREENS) {
            const name = `${engine} ${v.name} ${mode}: ${w.name}`;
            const p = await ctx.newPage();
            const shot = (state) => shots && p.screenshot({ path: join(shots, `field-${engine}-${v.name}-${mode}-${w.name.replace(/\W+/g, "-")}-${state}.png`) });
            try {
              await p.goto(`http://127.0.0.1:${app.port}/?mode=${mode}`);
              await p.waitForFunction(`typeof __pill !== "undefined" && !!document.querySelector(".col, .main") && !document.querySelector(".app[inert]")`, null, { timeout: 40_000 });
              await w.open(p);
              await p.locator(w.field).first().waitFor({ state: "visible", timeout: 20_000 });
              // Nothing eased: a style read as it changes would be the old one.
              await p.addStyleTag({ content: STILL.replace(/<\/?style>/g, "") });
              await p.waitForTimeout(700);
              await shot("whole");
              await p.evaluate(SCOPES);
              // In one go, so nothing the hub sends comes between.
              const got = await p.evaluate(`(() => { const read = () => ${READ_LIVE}; const whole = read(), n = ${RECUT(false)}, lost = read(); return { n, whole, lost }; })()`);
              assert.ok(got.n >= 5, `the boards' scopes are cut: ${got.n}`);
              assert.ok(got.whole.length === got.lost.length && got.whole.length > 0, `${got.whole.length} fields, then ${got.lost.length}`);
              const of = () => name;
              bad.push(...differ(got.whole, got.lost, of));
              await shot("cut");
              const bare = await p.evaluate(`(() => { const n = ${RECUT(true)}; return { n, now: ${READ_LIVE} }; })()`);
              assert.ok(bare.n >= 15, `the sheet's rules for a field are taken out: ${bare.n}`);
              if (differ(got.lost, bare.now, of).length) seen.add(w.name);
              await shot("cut-bare");
            } catch (e) {
              bad.push(`${name}: ${String(e.message).slice(0, 300)}`);
              await shot("FAIL")?.catch(() => {});
            }
            await p.close();
          }
          await ctx.close();
        }
      assert.deepEqual(bad, []);
      assert.deepEqual([...seen].sort(), SCREENS.map((w) => w.name).sort(), "without the sheet the scopes' loss is seen on each of them, on one surface at least");
    } finally {
      await browser.close();
    }
  });
}
