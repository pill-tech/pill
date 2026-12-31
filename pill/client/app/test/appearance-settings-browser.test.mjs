// Settings' Appearance and its theme builder in the real app, in a headless Chrome over the demo's hub (CHROME and
// target/release/pill-hub): a choice reaches the hub once, what the pointer rests on is shown in the preview alone, a
// color dragged in the builder tells the hub nothing until Save, a theme goes out and comes in as a file, long lines wrap
// where the member chose it, a refusal goes back and says so, and a hub that does not offer it keeps General's row.

import { test } from "node:test";
import assert from "node:assert/strict";
import { openApp } from "./browser.mjs";
import { rows } from "./ask-options-probes.mjs";
import { CHECKS, FRACTION } from "./appearance-settings-probes.mjs";

const J = JSON.stringify;
const wait = (ms) => new Promise((r) => setTimeout(r, ms));
const OFFER = J({ PILL_HUB_FEATURES: "appearance_customization" });
const title = `document.querySelector('.us-page #us-t')?.textContent.trim()`;
const page = (sel) => `document.querySelector('.ap-page ${sel}')`;
const tile = (name) => `[...document.querySelectorAll('.ap-tile')].find((b) => b.querySelector('.ap-tile-t').textContent === ${J(name)})`;
const button = (text, where = "document") => `[...${where}.querySelectorAll('button')].find((b) => b.textContent.trim() === ${J(text)})`;
const row = (name) => `[...document.querySelectorAll('.ap-page .us-row')].find((r) => r.querySelector('.us-row-n')?.textContent.trim() === ${J(name)})`;
const kept = (app) => rows(app.hub, "member")[0].ui_prefs?.appearance ?? null;
/** What the hub keeps, once it is as `ok` wants it. */
async function hubHas(app, ok, what, ms = 8_000) {
  const end = Date.now() + ms;
  for (;;) {
    const now = kept(app);
    if (ok(now)) return now;
    if (Date.now() > end) assert.fail(`${what}: the hub has ${J(now)}`);
    await wait(100);
  }
}
const open = async (app, path = "") => {
  await app.run(`(location.hash = ${J(`#/settings/appearance${path}`)}, true)`);
  await app.until(path ? `!!document.querySelector('.ap-build .ap-color')` : `${title} === 'Appearance' && !!document.querySelector('.ap-grid')`, 20_000);
};
const typeHex = (token, v) => `(() => { const i = document.querySelector('.ap-color[data-token="${token}"] .ap-hex'); i.focus(); i.value = ${J(v)}; i.dispatchEvent(new Event('change', { bubbles: true })); return i.value; })()`;
const ground = (sel) => `getComputedStyle(document.querySelector(${J(sel)})).backgroundColor`;
const CARD = ".ap-pin .ap-pv-s";

test("Appearance: a choice is drawn, kept by the hub, and undone; the pointer's is the preview's alone", { timeout: 300_000 }, async (t) => {
  process.env.PILL_DEMO_HUB_ENV = OFFER;
  const app = await openApp({ width: 1440, height: 900, hover: true, signal: t.signal });
  try {
    await app.until("typeof __pillAppearance !== 'undefined' && __pillAppearance.offered() === true", 30_000);
    await t.test("right after General, whose own row it takes", async () => {
      await app.run(`(location.hash = '#/settings/general', true)`);
      await app.until(`${title} === 'General' && !!document.querySelector('.us-page .us-sec[data-sec-name="This device"]')`, 20_000);
      assert.deepEqual(await app.run(`[...document.querySelectorAll('.us-side-g[aria-label=Workspace] .us-side-t')].slice(0, 3).map((e) => e.textContent)`), ["General", "Appearance", "Notifications"]);
      assert.equal(await app.run(`[...document.querySelectorAll('.us-page .us-row-n')].some((e) => e.textContent.trim() === 'Appearance')`), false);
    });
    await t.test("the preview is a picture: named, and nothing in it takes the keyboard", async () => {
      await open(app);
      await app.until(`!!document.querySelector('.ap-pin .ap-pv-code > *')?.shadowRoot?.querySelector('[data-line]')`, 20_000);
      assert.deepEqual(await app.run(`(() => { const p = document.querySelector('.ap-pin .ap-pv'); return [p.getAttribute('role'), p.getAttribute('aria-label'), !!p.querySelector('[inert]'), p.querySelectorAll('button, a, input').length]; })()`), ["img", "Preview", true, 0]);
      const text = await app.run(`document.querySelector('.ap-pin .ap-pv-code > *').shadowRoot.querySelectorAll('[data-line]').length`);
      assert.equal(text, 6, "six lines");
      // No color that only stands for a token is left in the lines.
      assert.doesNotMatch(await app.run(`document.querySelector('.ap-pin .ap-pv-code > *').shadowRoot.innerHTML`), /#a1b2c[1-9a-d]\b/i);
    });
    await t.test("it stays at the pane's top while the page scrolls under it", async () => {
      const at = await app.run(`(async () => { const m = document.querySelector('.us-main'); m.scrollTo(0, 600); await new Promise((r) => setTimeout(r, 100)); const top = document.querySelector('.ap-pin').getBoundingClientRect().top - m.getBoundingClientRect().top; const y = m.scrollTop; m.scrollTo(0, 0); await new Promise((r) => setTimeout(r, 100)); return [y, Math.round(top)]; })()`);
      assert.deepEqual([at[0] > 300, at[1]], [true, 0]);
    });
    await t.test("a palette pointed at is shown there alone, after a rest; left, it goes", async () => {
      const box = await app.run(`(() => { const b = (${tile("Dracula")}).getBoundingClientRect(); return [b.x + b.width / 2, b.y + 20]; })()`);
      const move = (x, y) => app.send("Input.dispatchMouseEvent", { type: "mouseMoved", x, y });
      await move(...box);
      await app.until(`${ground(CARD)} === 'rgb(40, 42, 54)'`, 3_000);
      // Its code too, highlighted once and drawn again by its colors alone: Dracula's keywords are pink.
      await app.until(`(() => { const s = [...document.querySelector('.ap-pin .ap-pv-code > *').shadowRoot.querySelectorAll('span')].find((e) => !e.childElementCount && e.textContent.trim() === 'return'); return s && getComputedStyle(s).color === 'rgb(255, 147, 206)'; })()`, 8_000);
      assert.equal(await app.run(`document.documentElement.getAttribute('data-u-theme')`), null);
      assert.equal(kept(app), null);
      await move(720, 5);
      await app.until(`${ground(CARD)} === 'rgb(18, 19, 17)'`, 3_000);
    });
    await t.test("a press takes it: the page, the hub, one stop of the Tab key; the arrows go on from there", async () => {
      await app.run(`(${tile("Nord")}.click(), true)`);
      await app.until(`document.documentElement.getAttribute('data-u-theme') === 'nord'`, 3_000);
      await hubHas(app, (a) => a?.theme === "nord", "Nord chosen");
      assert.deepEqual(await app.run(`[...document.querySelectorAll('.ap-tile')].filter((b) => b.tabIndex === 0).map((b) => [b.getAttribute('aria-label'), b.getAttribute('aria-checked')])`), [["Nord, Polar Night and Snow Storm", "true"]]);
      await app.run(`(${tile("Nord")}.focus(), true)`);
      await app.send("Input.dispatchKeyEvent", { type: "keyDown", key: "ArrowRight", code: "ArrowRight", windowsVirtualKeyCode: 39 });
      await hubHas(app, (a) => a?.theme === "rose-pine", "the arrow to Rosé Pine");
      assert.equal(await app.run(`document.activeElement === ${tile("Rosé Pine")}`), true);
    });
    await t.test("Undo on a reset puts every choice back; a reset leaves no choice in the hub", async () => {
      await app.run(`(document.querySelector('.ap-acc[aria-label="Teal"]').click(), true)`);
      await hubHas(app, (a) => a?.accent === "teal", "Teal");
      await app.run(`(${button("Reset synced")}.click(), true)`);
      await hubHas(app, (a) => !a || (!a.theme && !a.accent), "reset");
      await app.until(`document.documentElement.getAttribute('data-u-theme') === null && ${button("Reset synced")}.disabled`, 3_000);
      await app.run(`([...document.querySelectorAll('.u-toasts button')].find((b) => /Undo/.test(b.textContent)).click(), true)`);
      await hubHas(app, (a) => a?.theme === "rose-pine" && a.accent === "teal", "Undo");
      await app.run(`(${button("Reset synced")}.click(), true)`);
      await hubHas(app, (a) => !a?.theme, "reset again");
    });
    await t.test("this device's half: drawn here, never sent", async () => {
      await app.run(`(document.querySelector('.ap-page [aria-label="Larger"]').click(), true)`);
      await app.until(`document.documentElement.style.getPropertyValue('--u-scale') === '1.08' && document.querySelector('.ap-step-n').textContent === '108%'`, 3_000);
      await app.run(`(${button("Compact", page(".us-segrow [aria-label=Density]"))}.click(), true)`);
      await app.until(`document.documentElement.getAttribute('data-u-density') === 'compact'`, 3_000);
      assert.equal(kept(app), null);
      await app.run(`(${button("Reset this device")}.click(), true)`);
      await app.until(`document.documentElement.getAttribute('data-u-density') === null && document.querySelector('.ap-step-n').textContent === '100%'`, 3_000);
    });
    await t.test("Wrap long lines: in the preview, and in code where it stands", async () => {
      const wraps = (sel) => `document.querySelector(${J(sel)})?.shadowRoot?.querySelector('[data-overflow]')?.getAttribute('data-overflow')`;
      await app.run(`(() => { const e = document.createElement('div'); e.id = 'a-file'; e.style.width = '300px'; document.querySelector('.scr.pd').append(e); __pillCode.code(e, 'wait.js', 'const waited = ' + '1 + '.repeat(80) + '1;\\n'); return true; })()`);
      await app.until(`${wraps(".ap-pin .ap-pv-code > *")} === 'scroll' && ${wraps("#a-file .pz-d > *")} === 'scroll'`, 15_000);
      await app.run(`(${row("Wrap long lines")}.querySelector('[role=switch]').click(), true)`);
      await app.until(`${wraps(".ap-pin .ap-pv-code > *")} === 'wrap' && ${wraps("#a-file .pz-d > *")} === 'wrap'`, 15_000);
      await hubHas(app, (a) => a?.code_wrap === true, "wrap");
      await app.run(`(${row("Wrap long lines")}.querySelector('[role=switch]').click(), document.getElementById('a-file').remove(), true)`);
      await hubHas(app, (a) => !a?.code_wrap, "wrap off");
    });
    await t.test("typefaces: each in its own, fetched only once the picker opens", async () => {
      const files = `performance.getEntriesByType('resource').map((r) => r.name).filter((n) => /fonts\\//.test(n)).join(' ')`;
      assert.doesNotMatch(await app.run(files), /FiraCode/);
      await app.run(`(${row("Code")}.click(), true)`);
      await app.until(`document.querySelectorAll('.ap-face').length === 4 && /FiraCode/.test(${files})`, 8_000);
      assert.match(await app.run(`getComputedStyle([...document.querySelectorAll('.ap-face')].at(-1).querySelector('.ap-face-n')).fontFamily`), /Pill Fira Code/);
      await app.run(`([...document.querySelectorAll('.ap-face')].at(-1).click(), true)`);
      await hubHas(app, (a) => a?.code_font === "fira_code", "Fira Code");
    });
    await t.test("a change the hub refuses goes back, and says so", async () => {
      const refused = await app.run(`(async () => { const p = __pill.the(); const was = p.setMemberUiPrefs.bind(p); p.setMemberUiPrefs = () => was({ appearance: { theme: 'no such theme!' } }); ${tile("One")}.click(); await new Promise((r) => setTimeout(r, 1500)); p.setMemberUiPrefs = was; return [document.documentElement.getAttribute('data-u-theme'), [...document.querySelectorAll('.u-toasts')].map((e) => e.textContent).join(' ')]; })()`);
      assert.equal(refused[0], null);
      assert.match(refused[1], /Not saved/);
    });
  } finally {
    await app.close();
  }
});

test("Appearance: the builder, a theme as a file, and the search", { timeout: 300_000 }, async (t) => {
  process.env.PILL_DEMO_HUB_ENV = OFFER;
  const app = await openApp({ width: 1440, height: 900, hover: true, signal: t.signal });
  try {
    await app.until("typeof __pillAppearance !== 'undefined' && __pillAppearance.offered() === true", 30_000);
    await t.test("a color dragged tells the hub nothing; Save tells it once, and the theme is in use", async () => {
      await open(app);
      await app.run(`(${tile("Nord")}.click(), true)`);
      await hubHas(app, (a) => a?.theme === "nord", "Nord");
      await app.run(`(${button("New theme")}.click(), true)`);
      await app.until(`${title} === 'Nord copy' && !!document.querySelector('.ap-build .ap-color')`, 10_000);
      await app.run(`(() => { const p = __pill.the(); const was = p.setMemberUiPrefs.bind(p); window.__sent = []; p.setMemberUiPrefs = (x) => (window.__sent.push(x), was(x)); return true; })()`);
      await app.run(`(async () => { const i = document.querySelector('.ap-color[data-token=panel] input[type=color]'); for (let n = 0; n < 40; n++) { i.value = '#3b42' + (0x29 + n).toString(16); i.dispatchEvent(new Event('input', { bubbles: true })); await new Promise((r) => setTimeout(r, 5)); } i.dispatchEvent(new Event('change', { bubbles: true })); return true; })()`);
      await app.until(`document.querySelector('.ap-color[data-token=panel] .ap-hex').value === '#3B4250'`, 3_000);
      assert.equal(await app.run(`${ground(".ap-build-pv .ap-pv-me")}`), "rgb(59, 66, 80)");
      assert.deepEqual([await app.run("window.__sent.length"), kept(app).custom_themes], [0, undefined]);
      assert.equal(await app.run(`document.querySelector('.u-bar .u-chip')?.textContent`), "Draft");
      // In a narrow column (an iPad held upright) it is drawn while it fits beside the whole name, at every text size; a
      // longer name has the row to itself, and the chip is read out alone.
      const named = (name) => app.run(`(() => { const i = document.querySelector("input[aria-labelledby='ap-name-n']"); i.value = ${J(name)}; i.dispatchEvent(new Event('change', { bubbles: true })); return true; })()`);
      const LONG = "M".repeat(48); // the most letters a theme's name has (CUSTOM_THEME_NAME_MAX), the widest there is
      await app.send("Emulation.setDeviceMetricsOverride", { width: 834, height: 1194, deviceScaleFactor: 0, mobile: false });
      await app.until(`document.querySelector('.us-page > .u-bar').dataset.trailRoom === 'one'`, 5_000);
      for (const fontScale of [85, 100, 125])
        for (const name of ["Nord copy", LONG]) {
          await app.run(`(__pillAppearance.changeDevice({ fontScale: ${fontScale} }), true)`);
          await named(name);
          await app.until(`${title} === ${J(name)}`, 3_000);
          await wait(200);
          const at = await app.run(`(() => { const R = (s) => document.querySelector('.us-page > .u-bar ' + s).getBoundingClientRect(); const w = R('.u-bar-who'), t = R('.u-bar-t'), c = R('.u-chip'), n = document.querySelector('.us-page .u-bar-t'); return { whole: n.scrollWidth <= n.clientWidth, drawn: c.top >= w.top - 0.6 && c.bottom <= w.bottom + 0.6 && c.right <= w.right + 0.6, hidden: c.top >= w.bottom, gap: Math.round(c.left - t.right), row: Math.round(w.width - t.width), inside: t.top >= w.top - 0.6 && t.bottom <= w.bottom + 0.6 }; })()`);
          if (name === LONG) assert.deepEqual([at.hidden, at.row, at.inside], [true, 0, true], `${fontScale}%, a long name: ${J(at)}`);
          else assert.deepEqual([at.whole, at.drawn, at.gap, at.inside], [true, true, 8, true], `${fontScale}%, a short name: ${J(at)}`);
        }
      await app.run(`(__pillAppearance.changeDevice({ fontScale: 100 }), true)`);
      await named("Nord copy");
      await app.send("Emulation.setDeviceMetricsOverride", { width: 1440, height: 900, deviceScaleFactor: 0, mobile: false });
      // Left and come back to: nothing lost.
      await open(app);
      await open(app, "/builder");
      assert.equal(await app.run(`document.querySelector('.ap-color[data-token=panel] .ap-hex').value`), "#3B4250");
      await app.run(`(${button("Save")}.click(), true)`);
      const a = await hubHas(app, (x) => x?.custom_themes?.length === 1 && x.theme?.startsWith("custom:"), "saved");
      assert.deepEqual([a.custom_themes[0].name, a.custom_themes[0].base, a.custom_themes[0].dark.panel, await app.run("window.__sent.length")], ["Nord copy", "nord", "#3B4250", 1]);
      await app.until(`${title} === 'Appearance' && ${tile("Nord copy")}?.getAttribute('aria-checked') === 'true'`, 5_000);
    });
    await t.test("a color that does not read: its chip, its Fix, and Fix and save", async () => {
      const id = kept(app).theme.slice(7);
      await open(app, `/custom/${id}`);
      await app.run(typeHex("text_muted", "6b7487"));
      await app.until(`document.querySelector('.ap-color[data-token=text_muted] .ap-chip')?.dataset.level === 'Low' && !!${button("Fix and save")} && !!${button("Save anyway")}`, 3_000);
      assert.equal(await app.run(typeHex("text_muted", "nonsense")), "#6B7487", "what is no color goes back");
      await app.run(`(document.querySelector('.ap-color[data-token=text_muted] .ap-fix').click(), true)`);
      await app.until(`document.querySelector('.ap-color[data-token=text_muted] .ap-chip').dataset.level !== 'Low' && !!${button("Save")}`, 3_000);
      await app.run(`(${button("Discard")}.click(), true)`);
      await app.until(`${title} === 'Appearance'`, 5_000);
      await open(app, `/custom/${id}`);
      assert.equal(await app.run(`document.querySelector('.u-bar .u-chip')`), null, "no draft left");
    });
    await t.test("an address that names no theme is Not found", async () => {
      await app.run(`(location.hash = '#/settings/appearance/custom/none', true)`);
      await app.until(`${title} === 'Not found'`, 8_000);
    });
    await t.test("a VS Code theme pasted in: what it says, what moved, and what stands in for its other mode", async () => {
      await open(app);
      await app.run(`(${button("Import")}.click(), true)`);
      await app.until("!!document.querySelector('.ap-paste')", 5_000);
      const paste = (v) => `(() => { const a = document.querySelector('.ap-paste'); a.value = ${J(v)}; a.dispatchEvent(new Event('input', { bubbles: true })); return true; })()`;
      await app.run(paste("{ nope"));
      await app.until(`document.querySelector('.ap-why')?.textContent.trim() === 'Not a theme file'`, 3_000);
      await app.run(paste(`{ // a comment\n "name": "Harbor", "type": "dark", "colors": { "editor.background": "#10202B", "editor.foreground": "#D5E3EA", "descriptionForeground": "#3E5563" }, "tokenColors": [{ "scope": ["keyword"], "settings": { "foreground": "#E59BD0" } }], }`));
      await app.until(`/^\\d+ colors · \\d+ adjusted$/.test(document.querySelector('.ap-got-f > span')?.textContent ?? '')`, 5_000);
      await app.run(`(${button("Light", "document.querySelector('.ap-got')")}.click(), true)`);
      await app.until(`document.querySelector('.ap-got-f .u-chip')?.textContent === 'From Pill Default' && !!${button("Add Light")}`, 3_000);
      await app.run(`(${button("Add theme")}.click(), true)`);
      const a = await hubHas(app, (x) => x?.custom_themes?.length === 2, "imported");
      assert.deepEqual([a.custom_themes[0].name, a.custom_themes[0].dark.ground, a.theme], ["Harbor", "#10202B", `custom:${a.custom_themes[0].id}`]);
    });
    await t.test("deleted in use: Pill Default, and Undo brings both back", async () => {
      await app.until(`!!${tile("Harbor")}`, 5_000);
      await app.run(`(document.querySelector('[aria-label="More for Harbor"]').click(), true)`);
      await app.until(`!!document.querySelector('[role=menuitem]')`, 3_000);
      await app.run(`([...document.querySelectorAll('[role=menuitem]')].find((e) => /Delete/.test(e.textContent)).click(), true)`);
      await hubHas(app, (x) => x?.custom_themes?.length === 1 && !x.theme, "deleted");
      await app.run(`([...document.querySelectorAll('.u-toasts button')].find((b) => /Undo/.test(b.textContent)).click(), true)`);
      const a = await hubHas(app, (x) => x?.custom_themes?.length === 2 && !!x.theme, "undone");
      assert.equal(a.custom_themes[0].name, "Harbor");
    });
    await t.test("Settings' search resets it all, and keeps the member's themes", async () => {
      await app.run(`(() => { const i = document.querySelector('.us-side .u-search-in'); i.value = 'reset appearance'; i.dispatchEvent(new Event('input', { bubbles: true })); return true; })()`);
      await app.until(`!!${button("Reset appearance")}`, 5_000);
      await app.run(`(${button("Reset appearance")}.click(), true)`);
      const a = await hubHas(app, (x) => !x?.theme, "reset from search");
      assert.equal(a.custom_themes.length, 2);
    });
  } finally {
    await app.close();
  }
});

test("Appearance on the phone: its value on the list, sheets for its pickers, targets for a finger", { timeout: 300_000 }, async (t) => {
  process.env.PILL_DEMO_HUB_ENV = OFFER;
  const app = await openApp({ width: 390, height: 844, signal: t.signal });
  try {
    await app.send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 5 });
    await app.send("Emulation.setEmulatedMedia", { features: [["pointer", "coarse"], ["hover", "none"], ["any-pointer", "coarse"], ["any-hover", "none"]].map(([name, value]) => ({ name, value })) });
    await app.until("typeof __pillAppearance !== 'undefined' && __pillAppearance.offered() === true", 30_000);
    await app.run(`__pillAppearance.changeAppearance({ theme: 'nord' }).then(() => (location.hash = '#/settings', true))`);
    await app.until(`[...document.querySelectorAll('.us-root .us-row')].some((r) => /^Appearance/.test(r.textContent.trim()) && r.querySelector('.us-row-v')?.textContent.trim() === 'Dark · Nord')`, 10_000);
    await open(app);
    assert.equal(await app.run(`!!${row("Reading width")}`), false);
    const small = await app.run(`[...document.querySelectorAll('.ap-page :is(.ap-tile, .ap-acc, .us-step button)')].map((e) => [e.getAttribute('aria-label'), Math.round(e.getBoundingClientRect().width), Math.round(e.getBoundingClientRect().height)]).filter(([, w, h]) => w < 44 || h < 44)`);
    assert.deepEqual(small, []);
    assert.equal(await app.run(`document.querySelector('.ap-page').scrollWidth <= document.querySelector('.ap-page').clientWidth`), true, "nothing past the column");
    await app.run(`(${row("Interface")}.click(), true)`);
    await app.until(`document.querySelectorAll('.u-sheet .ap-face').length === 4`, 8_000);
    await open(app, "/builder");
    assert.equal(await app.run(`getComputedStyle(document.querySelector('.ap-hex')).fontSize`), "13px", "a field keeps its own type under a finger: the viewport stops iOS's zoom (shell/viewport.ts)");
    // The pinned preview shows whole rows of code alone, at every text size, wrapped or not.
    for (const fontScale of [85, 100, 125])
      for (const wrap of [null, true]) {
        await app.run(`__pillAppearance.changeAppearance({ code_wrap: ${wrap} }).then(() => (__pillAppearance.changeDevice({ fontScale: ${fontScale} }), true))`);
        await app.until(`(() => { const k = document.querySelector('.ap-build-pv .ap-pv-code > *'); const l = k?.shadowRoot?.querySelector('[data-content] > [data-line]'); return !!l && !!l.querySelector('span'); })()`, 10_000);
        await wait(300);
        const cut = await app.run(`(() => { const k = document.querySelector('.ap-build-pv .ap-pv-code > *'); const foot = k.getBoundingClientRect().bottom; let cut = 0; for (const l of k.shadowRoot.querySelectorAll('[data-content] > [data-line]')) { const r = l.getBoundingClientRect(); const h = parseFloat(getComputedStyle(l).lineHeight); for (let y = r.top; y < r.bottom - 1; y += h) if (y < foot - 0.6 && y + h > foot + 0.6) cut++; } return cut; })()`);
        assert.equal(cut, 0, `a row cut through at ${fontScale}%, wrap ${wrap}`);
      }
  } finally {
    await app.close();
  }
});

// What WebKit is held to as well (appearance-settings-engines.mjs), at every size of a window and an iPad, and on a
// screen whose pixels are parts of the page's.
for (const { as, touch, width, height, scale, checks } of [
  { as: "with a mouse", touch: false, width: 1440, height: 900, checks: CHECKS },
  { as: "under a finger", touch: true, width: 834, height: 1194, checks: CHECKS },
  { as: `under a finger at ${FRACTION.scale}x`, touch: true, width: FRACTION.width, height: FRACTION.height, scale: FRACTION.scale, checks: [FRACTION.check] },
])
  test(`Appearance, ${as}: the checks every engine passes`, { timeout: 480_000 }, async (t) => {
    process.env.PILL_DEMO_HUB_ENV = OFFER;
    const app = await openApp({ width, height, scale, hover: !touch, signal: t.signal });
    try {
      if (touch) {
        await app.send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 5 });
        await app.send("Emulation.setEmulatedMedia", { features: [["pointer", "coarse"], ["hover", "none"], ["any-pointer", "coarse"], ["any-hover", "none"]].map(([name, value]) => ({ name, value })) });
      }
      // What the page throws on its own, over every reload: a check passes only when nothing was.
      await app.send("Page.addScriptToEvaluateOnNewDocument", { source: "addEventListener('error', (e) => { if (e.error) sessionStorage.setItem('test.threw', (sessionStorage.getItem('test.threw') ?? '') + e.message + ' | '); });" });
      const threw = "(() => { const v = sessionStorage.getItem('test.threw'); sessionStorage.removeItem('test.threw'); return v; })()";
      const ready = () => app.until("window.__fresh !== true && typeof __pillAppearance !== 'undefined' && __pillAppearance.offered() === true", 40_000);
      const reload = async (whole = true) => {
        await app.run("(window.__fresh = true)");
        await app.send("Page.reload", {});
        await app.until("window.__fresh !== true && typeof __pillAppearance !== 'undefined'", 40_000);
        if (whole) await ready();
      };
      await ready();
      await reload();
      const size = (w, h) => app.send("Emulation.setDeviceMetricsOverride", { width: w, height: h, deviceScaleFactor: 0, mobile: false });
      const tab = async (back) => {
        for (const type of ["keyDown", "keyUp"]) await app.send("Input.dispatchKeyEvent", { type, key: "Tab", code: "Tab", windowsVirtualKeyCode: 9, modifiers: back ? 8 : 0 });
      };
      for (const c of checks)
        await t.test(c.name, async () => {
          await c.run({ name: "chrome", touch, hub: app.hub, run: (e) => app.run(e), until: (e, ms) => app.until(e, ms), size, tab, reload });
          assert.equal(await app.run(threw), null, "the page threw");
        });
    } finally {
      await app.close();
    }
  });

test("a hub that does not offer it: no area, General's own row, and an old link lands there", { timeout: 180_000 }, async (t) => {
  process.env.PILL_DEMO_HUB_ENV = J({ PILL_HUB_FEATURES: "-appearance_customization" });
  const app = await openApp({ width: 1440, height: 900, hover: true, signal: t.signal });
  try {
    await app.until("typeof __pillAppearance !== 'undefined' && __pillAppearance.offered() === false", 30_000);
    for (const path of ["", "/builder", "/custom/x"]) {
      await app.run(`(location.hash = ${J(`#/settings/appearance${path}`)}, true)`);
      await app.until(`${title} === 'General' && location.hash === '#/settings/general'`, 15_000);
    }
    await app.until(`[...document.querySelectorAll('.us-page .us-row-n')].some((e) => e.textContent.trim() === 'Appearance')`, 15_000);
    assert.equal(await app.run(`[...document.querySelectorAll('.us-side-t')].some((e) => e.textContent === 'Appearance')`), false);
  } finally {
    await app.close();
  }
});
