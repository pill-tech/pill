// What Settings' Appearance and its theme builder do on the real app, as checks any engine can run: Chrome's suite
// (appearance-settings-browser.test.mjs) and Playwright's WebKit and Chromium (appearance-settings-engines.mjs) drive the
// same ones over the demo's hub.
//
// `app`: { run(expr), until(expr, ms), size(width, height), reload(), hub: its folder, touch: a finger's screen,
// name, shot(name)?: a picture kept }.

import assert from "node:assert/strict";
import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { rows } from "./ask-options-probes.mjs";

const J = JSON.stringify;
const wait = (ms) => new Promise((r) => setTimeout(r, ms));
const NONE = { theme: null, accent: null, ui_font: null, reading_font: null, code_font: null, code_wrap: null, terminal_sync: null, custom_themes: null };
const DEVICE = { fontScale: 100, readingScale: null, codeScale: null, density: "default", readingWidth: "default", motion: "system" };

/** The hub out of the page's reach, or back (demo/run.mjs). */
const hubAway = (app, away) => app.run(`fetch('/__demo/hub-away', { method: 'POST', body: '{"away":${away}}' }).then((r) => r.json()).then((r) => r.away)`);

const title = `document.querySelector('.us-page #us-t')?.textContent.trim()`;
const button = (text, where = "document") => `[...${where}.querySelectorAll('button')].find((b) => b.textContent.trim() === ${J(text)})`;
const tile = (name) => `[...document.querySelectorAll('.ap-tile')].find((b) => b.querySelector('.ap-tile-t').textContent === ${J(name)})`;
const row = (name) => `[...document.querySelectorAll('.ap-page .us-row')].find((r) => r.querySelector('.us-row-n')?.textContent.trim() === ${J(name)})`;
const kept = (app) => rows(app.hub, "member")[0].ui_prefs?.appearance ?? null;
async function hubHas(app, ok, what, ms = 8_000) {
  const end = Date.now() + ms;
  for (;;) {
    const now = kept(app);
    if (ok(now)) return now;
    if (Date.now() > end) assert.fail(`${what}: the hub has ${J(now)}`);
    await wait(100);
  }
}
const offered = "typeof __pillAppearance !== 'undefined' && __pillAppearance.offered() === true";
const set = (app, patch, device = {}) => app.run(`__pillAppearance.changeAppearance(${J({ ...NONE, ...patch })}).then(() => (__pillAppearance.changeDevice(${J({ ...DEVICE, ...device })}), true))`);
const go = (app, path, until) => app.run(`(location.hash = ${J(`#/settings${path}`)}, true)`).then(() => app.until(until, 20_000));
const page = (app) => go(app, "/appearance", `${title} === 'Appearance' && !!document.querySelector('.ap-grid')`);
const builder = async (app, path = "/builder") => {
  await page(app);
  await go(app, `/appearance${path}`, `!!document.querySelector('.ap-build .ap-color')`);
};
const typeHex = (token, v) => `(() => { const i = document.querySelector('.ap-color[data-token="${token}"] .ap-hex'); i.focus(); i.value = ${J(v)}; i.dispatchEvent(new Event('change', { bubbles: true })); i.blur(); return i.value; })()`;
const clean = async (app) => {
  await app.run(`(document.querySelectorAll('.u-toasts button[aria-label="Dismiss"]').forEach((b) => b.click()), true)`);
  await set(app, {});
};
/** Counts what the app sends the hub of the choices from here on. */
const COUNT = `(() => { if (!window.__sent) { const p = __pill.the(); const was = p.setMemberUiPrefs.bind(p); p.setMemberUiPrefs = (x) => (window.__sent.push(x), was(x)); } window.__sent = []; return true; })()`;

/**
 * How the builder is laid out now. A name's lines are counted from its text's own boxes. `past`: what of a row reaches
 * past the colors' column; `under`: what is on the pinned preview's side of it.
 */
const LAYOUT = `(() => {
  const r = (e) => e.getBoundingClientRect();
  const lines = (e) => { const g = document.createRange(); g.selectNodeContents(e); return new Set([...g.getClientRects()].map((b) => Math.round(b.top))).size; };
  const build = document.querySelector('.ap-build'); const col = r(document.querySelector('.ap-build-c')); const pv = r(document.querySelector('.ap-build-pv'));
  const colors = [...document.querySelectorAll('.ap-color')];
  const main = document.querySelector('.us-main'); const bar = document.querySelector('.us-page > .u-bar'); const t = bar.querySelector('.u-bar-t');
  return {
    column: Math.round(r(build).width),
    colors: Math.round(col.width),
    wide: pv.left > col.left + 100,
    broken: [...document.querySelectorAll('.ap-build .us-row-n')].filter((n) => lines(n) > 1).map((n) => n.textContent),
    past: colors.flatMap((c) => [...c.querySelectorAll('.us-row-n, .ap-chip, .ap-fix, .ap-hex, .ap-well')].filter((e) => r(e).right > col.right + 0.6 || r(e).left < col.left - 0.6).map(() => c.dataset.token)),
    forms: [...new Set(colors.map((c) => (r(c.querySelector('.ap-hex')).top > r(c.querySelector('.us-row-n')).bottom ? 2 : 1)))],
    over: colors.filter((c) => { const a = [...c.children].map(r); return a.some((x, i) => a.some((y, j) => j > i && x.width && y.width && x.left < y.right - 0.6 && y.left < x.right - 0.6 && x.top < y.bottom - 0.6 && y.top < x.bottom - 0.6)); }).map((c) => c.dataset.token),
    worst: [...document.querySelectorAll('.ap-color[data-token=on_button] :is(.ap-auto, .ap-chip[data-level], .ap-fix)')].map((e) => e.textContent.trim()),
    sideways: main.scrollWidth > main.clientWidth + 1,
    title: [t.textContent, t.scrollWidth > t.clientWidth + 1],
    bar: [...bar.querySelectorAll('.u-bar-tools button')].map((b) => b.textContent.trim() || b.getAttribute('aria-label')),
    outside: [...bar.querySelectorAll('.u-bar-tools button')].filter((b) => r(b).right > r(bar).right + 0.6).length,
    pinned: getComputedStyle(document.querySelector('.ap-build-pv')).position === 'sticky', card: Math.round(pv.height), rows: document.querySelector('.ap-build-pv .ap-pv-more') && getComputedStyle(document.querySelector('.ap-build-pv .ap-pv-more')).display !== 'none' ? 6 : 4,
    small: matchMedia('(pointer: coarse)').matches ? [...document.querySelectorAll('.ap-color :is(button, .ap-hex, .ap-well)')].filter((e) => e.offsetHeight < 32 || (e.matches('button.ap-chip, .ap-well') && r(e).height < 43.5)).length : 0,
  };
})()`;

/** Settings' own frames: with a mouse 1100 is where the window's width said two columns and the page had no room. */
const SIZES = { mouse: [[1440, 900], [1280, 800], [1100, 900]], finger: [[1194, 834], [834, 1194], [390, 844]] };

export const CHECKS = [
  {
    name: "the builder is laid out by its own column: names whole, every row in one form, nothing past the column, at each size and text",
    async run(app) {
      await set(app, { theme: "nord" });
      await builder(app);
      // The longest row: a button's text the member set, too low on their button.
      await app.run(typeHex("button", "#5E81AC"));
      await app.run(typeHex("on_button", "#7F93AE"));
      await app.run(typeHex("text_muted", "#7F889B"));
      const forms = {};
      for (const [w, h] of SIZES[app.touch ? "finger" : "mouse"])
        for (const fontScale of [100, 125]) {
          await app.size(w, h);
          await app.run(`(__pillAppearance.changeDevice({ fontScale: ${fontScale} }), true)`);
          await app.until(`innerWidth === ${w}`, 5_000);
          await wait(400);
          const at = `${w}x${h} at ${fontScale}%`;
          const got = await app.run(LAYOUT);
          console.log(`     ${app.name} ${at}: column ${got.column}, colors ${got.colors}, ${got.wide ? "two columns" : "stacked"}, rows of ${got.forms.join("/")}, preview ${got.card}`);
          assert.deepEqual({ broken: got.broken, past: got.past, over: got.over, sideways: got.sideways, outside: got.outside, small: got.small }, { broken: [], past: [], over: [], sideways: false, outside: 0, small: 0 }, `${at}: ${J(got)}`);
          assert.equal(got.wide, got.column >= 900, `${at}: ${J(got)}`);
          assert.equal(got.forms.length, 1, `every row alike, ${at}: ${J(got)}`);
          assert.deepEqual([got.worst[0], got.worst[1].slice(0, 3), got.worst[2]], ["Auto", "Low", "Fix"], at);
          // The bar and the preview turn with the columns, never on their own.
          assert.deepEqual(got.bar, got.wide ? ["More", "Discard", "Save anyway", "Fix and save"] : ["More", "Fix and save"], at);
          assert.equal(got.rows, got.wide ? 6 : 4, at);
          assert.deepEqual([got.pinned, got.title], [true, ["Nord copy", false]], at);
          forms[`${w} ${fontScale}`] = [got.wide, got.forms[0]];
          await app.run(`(document.querySelector('.ap-color[data-token=on_button]').scrollIntoView({ block: 'center' }), true)`);
          await app.shot?.(`builder-${w}x${h}-${fontScale}`);
          await app.run(`(document.querySelector('.us-main').scrollTo(0, 0), true)`);
        }
      if (app.touch) assert.deepEqual([forms["1194 100"][0], forms["834 100"][0], forms["390 100"]], [false, false, [false, 2]]);
      else assert.deepEqual([forms["1440 100"][0], forms["1280 100"][0], forms["1100 100"][0]], [true, true, false]);
      await app.size(...SIZES[app.touch ? "finger" : "mouse"][app.touch ? 1 : 0]);
      await app.run(`(localStorage.removeItem('pill.appearance.drafts'), true)`);
      await app.reload();
      await clean(app);
    },
  },
  {
    name: "the preview is pinned on the bar's foot and never over the Name: at the top and scrolled, a notch over the pane or none, with a draft and larger text",
    async run(app) {
      // The device's top inset, stood in for on the root: no engine but Chrome can be told one.
      const notch = (px) => app.run(`(document.documentElement.style.${px === null ? "removeProperty('--u-safe-t')" : `setProperty('--u-safe-t', '${px}px')`}, true)`);
      const LOOK = `(() => {
        const r = (e) => e.getBoundingClientRect(); const m = document.querySelector('.us-main');
        const bar = r(document.querySelector('.us-page > .u-bar')), pv = r(document.querySelector('.ap-build-pv')), i = document.querySelector('.ap-name input'), at = r(i);
        return { y: Math.round(m.scrollTop), most: Math.floor(m.scrollHeight - m.clientHeight), stacked: !document.querySelector('.us-page[data-ap-wide]'), pinned: getComputedStyle(document.querySelector('.ap-build-pv')).position, pane: r(m).top, bar: [bar.top, bar.bottom], pv: [pv.top, pv.bottom],
          fade: parseFloat(getComputedStyle(document.querySelector('.ap-build-pv'), '::after').height), card: r(document.querySelector('.ap-build-c > :first-child')).top, name: r(document.querySelector('.ap-name')).top, start: r(${row("Start from")}).top,
          pressed: document.elementFromPoint(at.left + at.width / 2, at.top + at.height / 2) === i, draft: !!document.querySelector('.ap-draft') };
      })()`;
      try {
        for (const [w, h, top] of app.touch ? [[390, 844, 59], [390, 844, 0], [834, 1194, 24], [1194, 834, 24]] : [[1100, 900, 0]]) {
          await app.size(w, h);
          await app.until(`innerWidth === ${w}`, 5_000);
          await notch(top);
          await set(app, { theme: "nord" });
          await builder(app);
          for (const draft of [false, true]) {
            if (draft) await app.run(typeHex("line", "#445566"));
            for (const fontScale of [100, 125, 150]) {
              // 125 is the most the app offers; past it the scale is stood in for, so the bar's height is never a table of steps.
              await app.run(`(__pillAppearance.changeDevice({ fontScale: ${Math.min(fontScale, 125)} }), ${fontScale > 125 ? `document.documentElement.style.setProperty('--u-scale', '${fontScale / 100}'), ` : ""}document.querySelector('.us-main').scrollTo(0, 0), true)`);
              await wait(400);
              const at = `${w}x${h}, ${top}px of notch, ${fontScale}%${draft ? ", a draft" : ""}`;
              const rest = await app.run(LOOK);
              assert.deepEqual([rest.y, rest.stacked, rest.pinned, rest.draft], [0, true, "sticky", draft], `${at}: ${J(rest)}`);
              assert.ok(rest.pane >= top - 0.5 && rest.pane <= top + 16 && Math.abs(rest.bar[0] - rest.pane) <= 1, `the pane and its bar start under the notch, once, ${at}: ${J(rest)}`);
              assert.ok(Math.abs(rest.pv[0] - rest.bar[1]) <= 1, `on the bar's foot at the top, ${at}: ${J(rest)}`);
              assert.ok(rest.card >= rest.pv[1] + rest.fade - 0.6 && rest.name >= rest.pv[1] && rest.start > rest.name, `the Name and Start from are clear of it, ${at}: ${J(rest)}`);
              assert.equal(rest.pressed, true, `the Name takes a press, ${at}: ${J(rest)}`);
              for (const y of [6, 60, 600]) {
                const down = await app.run(`(async () => { document.querySelector('.us-main').scrollTo(0, ${y}); await new Promise((r) => setTimeout(r, 120)); return ${LOOK}; })()`);
                assert.ok(Math.abs(down.y - Math.min(y, down.most)) <= 1 && down.y > 0, `${y}px down, ${at}: ${J(down)}`);
                assert.ok(Math.abs(down.bar[0] - rest.bar[0]) <= 1 && Math.abs(down.pv[0] - down.bar[1]) <= 1, `still on its foot ${y}px down, ${at}: ${J(down)}`);
              }
            }
          }
          await app.run(`(localStorage.removeItem('pill.appearance.drafts'), true)`);
          await app.reload();
          await clean(app);
        }
      } finally {
        await notch(null);
      }
      await app.size(...SIZES[app.touch ? "finger" : "mouse"][app.touch ? 1 : 0]);
      await clean(app);
    },
  },
  {
    name: "a page opened from far down another starts at its top: the builder with its Name in view, Appearance again after Save",
    async run(app) {
      await page(app);
      const top = "Math.round(document.querySelector('.us-main').scrollTop)";
      const down = (sel) => app.run(`(async () => { document.querySelector('.us-main').scrollTo(0, 99999); await new Promise((r) => setTimeout(r, 200)); const y = ${top}; ${sel}.click(); return y; })()`);
      assert.ok((await down(button("New theme"))) > 200, "far down");
      await app.until("!!document.querySelector('.ap-build .ap-color')", 10_000);
      await wait(400);
      assert.equal(await app.run(top), 0);
      assert.equal(await app.run("(() => { const r = document.querySelector('.ap-name input').getBoundingClientRect(); const pv = document.querySelector('.ap-build-pv').getBoundingClientRect(); return r.bottom < innerHeight && (pv.left > r.right || r.top >= pv.bottom - 1); })()"), true, "the Name is in view");
      assert.ok((await down(button("Save"))) > 200);
      await app.until(`${title} === 'Appearance' && !!document.querySelector('.ap-grid')`, 10_000);
      await hubHas(app, (a) => a?.custom_themes?.length === 1, "saved");
      await wait(1_300);
      const at = await app.run(`(() => { const r = ${button("New theme")}.getBoundingClientRect(); return { top: ${top}, opener: document.activeElement === ${button("New theme")}, seen: r.top >= 0 && r.bottom <= innerHeight }; })()`);
      assert.ok(at.top === 0 || (at.opener && at.seen), `at its top, or where the way in has the keyboard again: ${J(at)}`);
      await clean(app);
    },
  },
  {
    name: "a section pressed in the sidebar comes out from under what is pinned, and stays the one marked: in the builder and on the page",
    async run(app) {
      await set(app, { theme: "nord" });
      for (const [w, h] of app.touch ? [[834, 1194], [1194, 834]] : [[1440, 900], [1100, 900]]) {
        await app.size(w, h);
        for (const where of ["builder", "page"]) {
          if (where === "builder") await builder(app);
          else await page(app);
          await app.until("document.querySelectorAll('.us-side-sub').length >= 4", 10_000);
          await wait(400);
          const names = await app.run("[...document.querySelectorAll('.us-side-sub')].map((b) => b.textContent.trim())");
          for (const [i, name] of names.entries()) {
            await app.run(`([...document.querySelectorAll('.us-side-sub')].find((b) => b.textContent.trim() === ${J(name)}).click(), true)`);
            await wait(900);
            // Where the heading is, and the foot of the lowest thing pinned over it: what is beside the colors covers none.
            const look = `(() => {
              const m = document.querySelector('.us-main'); const r = (e) => e.getBoundingClientRect();
              const head = r([...document.querySelectorAll('.ap-page .us-sec-h h2')].find((e) => e.textContent.trim() === ${J(name)}));
              const over = [...document.querySelectorAll('.us-page > .u-bar, .ap-pin, .ap-build-pv')].filter((e) => getComputedStyle(e).position === 'sticky' && r(e).left < head.right && r(e).right > head.left).map((e) => r(e).bottom);
              return { clear: Math.round(head.top - Math.max(r(m).top, ...over)), below: r(m).bottom - head.bottom, end: m.scrollTop + m.clientHeight >= m.scrollHeight - 4, marked: document.querySelector('.us-side-sub[aria-current]')?.textContent.trim() };
            })()`;
            const at = `${where} at ${w}x${h}, ${name}`;
            const got = await app.run(look);
            assert.ok(got.clear >= 0 && got.below >= 0, `${at}: ${J(got)}`);
            assert.equal(got.marked, name, at);
            if (got.end) continue;
            await app.run("(document.querySelector('.us-main').scrollBy(0, 2), true)");
            await wait(200);
            assert.equal((await app.run(look)).marked, name, `${at}, scrolled on (${i})`);
          }
        }
      }
      await app.size(...SIZES[app.touch ? "finger" : "mouse"][app.touch ? 1 : 0]);
      await clean(app);
    },
  },
  {
    name: "an address that names no theme, or a name every object has, is Not found with the way back; Settings goes on",
    async run(app) {
      for (const id of ["constructor", "toString", "__proto__", "none", "No%20Id"]) {
        await go(app, `/appearance/custom/${id}`, `${title} === 'Not found' && !!${button("Open Appearance")}`);
        assert.deepEqual(await app.run(`[!!document.querySelector('.ap-build'), !!document.querySelector('.ap-draft'), document.querySelectorAll('.us-page .u-bar-tools button').length]`), [false, false, 0], id);
        await app.run(`(${button("Open Appearance")}.click(), true)`);
        await app.until(`location.hash === '#/settings/appearance' && !!document.querySelector('.ap-grid')`, 8_000);
      }
      assert.equal(await app.run("localStorage.getItem('pill.appearance.drafts')"), null, "nothing drafted on the way");
    },
  },
  {
    name: "a theme named Constructor, and one named Not found, are made, saved and changed as any other",
    async run(app) {
      const rename = (to) => `(() => { const i = document.querySelector('.ap-name input'); i.focus(); i.value = ${J(to)}; i.dispatchEvent(new Event('change', { bubbles: true })); return true; })()`;
      for (const [i, [name, id]] of [["Constructor", "constructor"], ["Not found", "not-found"]].entries()) {
        await builder(app);
        await app.run(rename(name));
        await app.until(`${title} === ${J(name)} && !!document.querySelector('.ap-draft')`, 5_000);
        await app.run(`(${button("Save")}.click(), true)`);
        const a = await hubHas(app, (x) => x?.custom_themes?.length === i + 1, name);
        assert.deepEqual([a.custom_themes[0].id, a.custom_themes[0].name], [id, name]);
        await builder(app, `/custom/${id}`);
        assert.equal(await app.run(`!!document.querySelector('.ap-draft')`), false, "no draft until it is changed");
        // The one color nothing is read on or in, so that Save alone is offered; its own each time, as the second starts as a
        // copy of the first.
        const color = ["#445566", "#556677"][i];
        await app.run(typeHex("line", color));
        await app.until(`!!document.querySelector('.ap-draft') && ${title} === ${J(name)}`, 5_000);
        await app.reload();
        await app.until(`document.querySelector('.ap-color[data-token=line] .ap-hex')?.value === '${color}'`, 20_000);
        await app.run(`(${button("Save")}.click(), true)`);
        await hubHas(app, (x) => [x?.custom_themes?.[0].dark.line, x?.custom_themes?.[0].light.line].includes(color), `${name} changed`);
      }
      await clean(app);
    },
  },
  {
    name: "a theme deleted elsewhere while it is open: it stays, is duplicated as it stands, and Save makes it a theme again with nothing changed",
    async run(app) {
      const half = (ground, panel, text) => ({ ground, panel, control: panel, text, text_muted: text });
      const mine = { id: "mine", name: "Mine", base: "nord", dark: half("#101010", "#1C1C1C", "#FFFFFF"), light: half("#FFFFFF", "#EEEEEE", "#101010") };
      await set(app, { custom_themes: [mine] });
      await builder(app, "/custom/mine");
      const state = `(() => { const b = document.querySelector('.us-page .u-bar-tools .u-btn.pri'); return { title: ${title}, save: b.textContent.trim(), off: b.disabled, draft: !!document.querySelector('.ap-draft'), ground: document.querySelector('.ap-color[data-token=panel] .ap-hex')?.value }; })()`;
      const was = await app.run(state);
      assert.deepEqual([was.title, was.save, was.off, was.draft], ["Mine", "Save", true, false], "as it is saved there is nothing to save");
      // What the hub says once another device deleted it.
      await app.run("__pillAppearance.changeAppearance({ custom_themes: null }).then(() => true)");
      await hubHas(app, (a) => !a?.custom_themes?.length, "deleted");
      await app.until(`!document.querySelector('.us-page .u-bar-tools .u-btn.pri').disabled`, 5_000);
      assert.deepEqual(await app.run(state), { ...was, off: false }, "still open, as it was, and Save is on");
      await app.run(`(document.querySelector('.us-page .u-bar-tools [aria-label=More]').click(), true)`);
      await app.until("[...document.querySelectorAll('[role=menuitem]')].some((e) => /Duplicate/.test(e.textContent))", 5_000);
      await app.run("([...document.querySelectorAll('[role=menuitem]')].find((e) => /Duplicate/.test(e.textContent)).click(), true)");
      await hubHas(app, (a) => a?.custom_themes?.length === 1 && a.custom_themes[0].name === "Mine copy" && a.custom_themes[0].dark.panel === "#1C1C1C", "duplicated");
      await app.run(`(${button("Save")}.click(), true)`);
      const a = await hubHas(app, (x) => x?.custom_themes?.length === 2, "a theme again");
      assert.deepEqual([a.custom_themes[0].id, a.custom_themes[0].name, a.custom_themes[0].dark.panel], ["mine", "Mine", "#1C1C1C"]);
      await app.until(`${title} === 'Appearance'`, 5_000);
      await clean(app);
    },
  },
  {
    name: "an accent dragged over 30 colors that each say `input` and `change`, as WebKit's picker does, is drawn at once and sent once",
    async run(app) {
      await page(app);
      await app.run(COUNT);
      const open = async () => {
        await app.run(`([...document.querySelectorAll('.ap-accs .ap-acc')].at(-1).click(), true)`);
        await app.until(`!!document.querySelector('.ap-cust input[type=color]')`, 5_000);
      };
      const drag = (to) => `(async () => { const i = document.querySelector('.ap-cust input[type=color]'); for (let n = 0; n < 30; n++) { i.value = '#${to}' + (0x10 + n).toString(16); i.dispatchEvent(new Event('input', { bubbles: true })); i.dispatchEvent(new Event('change', { bubbles: true })); await new Promise((r) => setTimeout(r, 8)); } return [window.__sent.length, document.querySelector('.ap-cust .ap-hex').value, getComputedStyle(document.querySelector('.ap-pin .ap-pv-acts .pri')).backgroundColor]; })()`;
      await open();
      const before = await app.run(`getComputedStyle(document.querySelector('.ap-pin .ap-pv-acts .pri')).backgroundColor`);
      const during = await app.run(drag("3366"));
      assert.deepEqual([during[0], during[1]], [0, "#33662D"]);
      assert.notEqual(during[2], before, "the preview follows the drag");
      await hubHas(app, (a) => a?.accent === "#33662D", "taken once it rests");
      await wait(500);
      assert.equal(await app.run("window.__sent.length"), 1);
      // Closed on the way: sent then, once, with nothing after it.
      await app.run(`(window.__sent.length = 0, true)`);
      await app.run(drag("9933"));
      await app.run(`((document.querySelector('.u-sheet .u-sheet-x') ?? [...document.querySelectorAll('.ap-accs .ap-acc')].at(-1)).click(), true)`);
      await app.until(`!document.querySelector('.ap-cust')`, 5_000);
      await hubHas(app, (a) => a?.accent === "#99332D", "taken as it closes");
      await wait(500);
      assert.deepEqual(await app.run("window.__sent"), [{ appearance: { accent: "#99332D" } }]);
      // Left for another page in the middle of one.
      await app.run(`(window.__sent.length = 0, true)`);
      await open();
      await app.run(drag("2244"));
      await app.run(`(location.hash = '#/settings/general', true)`);
      await hubHas(app, (a) => a?.accent === "#22442D", "taken as the page goes");
      assert.equal(await app.run("window.__sent.length"), 1);
      await clean(app);
    },
  },
  {
    name: "Wrap long lines, live: a thread's code and its changes, a file in Deliverables and one too large to highlight",
    async run(app) {
      const thread = rows(app.hub, "thread").find((t) => t.title === "Client address in the dashboard");
      const node = rows(app.hub, "node").find((n) => !n.revoked);
      const files = join(app.hub, "..", "wrap-files");
      mkdirSync(files, { recursive: true });
      const line = `const waited = ${"1 + ".repeat(150)}1;\n`;
      writeFileSync(join(files, "wait.js"), line.repeat(4));
      writeFileSync(join(files, "build.log"), `${"x".repeat(900)} a long line of the build\n`.repeat(5_600));
      const toggle = (on) => app.run(`__pillAppearance.changeAppearance({ code_wrap: ${on || null} }).then(() => true)`);
      const both = async (what, look) => {
        assert.deepEqual(await app.run(look), { mode: "scroll", tall: false }, `${what}: scrolls`);
        await toggle(true);
        await app.until(`(${look}).mode === 'wrap'`, 10_000).catch(async (e) => assert.fail(`${what}: ${e.message} ${J(await app.run(look))}`));
        await app.until(`(${look}).tall`, 10_000);
        await toggle(false);
        await app.until(`(${look}).mode === 'scroll' && !(${look}).tall`, 10_000);
      };
      await app.run(`(__pill.go({ project: ${J(thread.project)}, screen: { kind: "thread", id: ${J(thread.id)} } }), true)`);
      await app.until(`document.querySelectorAll('.th .chg .pzfl > .pz-d').length === 3`, 45_000);
      // Its patch, in a pane narrower than its lines.
      await app.run(`(document.querySelector('.th .chg .pzfl > .pz-d:last-child .cfx').click(), document.querySelector('.th .chg').style.maxWidth = '90px', true)`);
      const patch = `document.querySelector('.th .chg .pzfl > .pz-d:last-child diffs-container')?.shadowRoot`;
      await app.until(`(${patch})?.querySelectorAll('[data-line]').length >= 4`, 20_000);
      const drawn = (root, least) => `(() => { const s = ${root}; const o = s?.querySelector('[data-overflow]')?.getAttribute('data-overflow'); const h = Math.max(0, ...[...(s?.querySelectorAll('[data-content] [data-line]') ?? [])].map((l) => l.getBoundingClientRect().height)); return { mode: o ?? null, tall: h > ${least} }; })()`;
      await both("a turn's changes", drawn(patch, 30));
      await app.run(`(document.querySelector('.th .chg').style.maxWidth = '', true)`);
      const block = `document.querySelector(".th .ag [data-markdown='code-block']")`;
      await both("a code block", `(() => { const b = ${block}; const w = b?.querySelector('button[aria-pressed]')?.getAttribute('aria-pressed') === 'true'; return { mode: w ? 'wrap' : 'scroll', tall: w && getComputedStyle(b.querySelector('pre code')).whiteSpace.includes('wrap') }; })()`);
      const open = (name) => app.run(`(__pill.go({ project: null, screen: { kind: "files", node: ${J(node.id)}, path: ${J(join(files, name))} } }), true)`);
      await open("wait.js");
      const file = `document.querySelector('.dla-code-host > *:not(pre)')?.shadowRoot`;
      await app.until(`!!(${file})?.querySelector('[data-line] span')`, 45_000);
      await both("a file in Deliverables", drawn(file, 30));
      await open("build.log");
      await app.until(`!!document.querySelector('.dla-long .dla-plain')?.textContent.length`, 45_000);
      const plain = `(() => { const p = document.querySelector('.dla-long .dla-plain'); return { mode: getComputedStyle(p).whiteSpace.includes('pre-wrap') ? 'wrap' : 'scroll', tall: p.scrollWidth <= p.parentElement.clientWidth + 1 }; })()`;
      await both("a file too large to highlight", plain);
      await clean(app);
    },
  },
  {
    name: "started with the hub out of reach: the page opens, this device's choices work, the synced ones wait, and go on once it is back",
    async run(app) {
      await set(app, { theme: "nord", accent: "teal", custom_themes: [] });
      await builder(app);
      await app.run(typeHex("panel", "#223344"));
      await page(app);
      assert.equal(await hubAway(app, true), true);
      await app.reload(false);
      await app.until(`${title} === 'Appearance' && !!document.querySelector('.ap-grid')`, 30_000);
      assert.equal(await app.run("__pillAppearance.offered()"), null, "no hub has spoken");
      assert.equal(await app.run("document.documentElement.getAttribute('data-u-theme')"), "nord", "the look is the one kept");
      assert.equal(await app.run(`[...document.querySelectorAll('.us-side-t')].some((e) => e.textContent === 'Appearance')`), true, "listed");
      const off = (e) => app.run(`(${e}).disabled`);
      const synced = { tile: tile("One"), accent: `document.querySelector('.ap-acc[aria-label="Rose"]')`, custom: `[...document.querySelectorAll('.ap-accs .ap-acc')].at(-1)`, make: button("New theme"), import: button("Import"), face: row("Code"), wrap: `${row("Wrap long lines")}.querySelector('[role=switch]')`, terminal: `${row("Match Terminal to theme")}.querySelector('[role=switch]')`, reset: button("Reset synced") };
      for (const [k, e] of Object.entries(synced)) assert.equal(await off(e), true, `${k} waits`);
      for (const k of ["tile", "accent", "custom", "make"]) assert.ok(await app.run(`parseFloat(getComputedStyle(${synced[k]}).opacity) < 0.6`), `${k} looks so`);
      await app.run(`(${button("Compact", `document.querySelector('.ap-page .us-segrow [aria-label=Density]')`)}.click(), document.querySelector('.ap-page [aria-label="Larger"]').click(), true)`);
      await app.until(`document.documentElement.getAttribute('data-u-density') === 'compact' && document.documentElement.style.getPropertyValue('--u-scale') === '1.08'`, 5_000);
      await app.shot?.("offline");
      // A theme being made goes on being made; only its Save waits.
      await go(app, "/appearance/builder", `document.querySelector('.ap-color[data-token=panel] .ap-hex')?.value === '#223344'`);
      await app.run(typeHex("panel", "#334455"));
      await app.until(`document.querySelector('.ap-color[data-token=panel] .ap-hex').value === '#334455'`, 5_000);
      assert.equal(await off(`document.querySelector('.us-page .u-bar-tools .u-btn.pri')`), true, "Save waits");
      await hubAway(app, false);
      await app.run(`(dispatchEvent(new Event('online')), true)`);
      await app.until(offered, 60_000);
      await app.until(`!document.querySelector('.us-page .u-bar-tools .u-btn.pri').disabled`, 5_000);
      await page(app);
      await app.run(`(${tile("One")}.click(), true)`);
      await hubHas(app, (a) => a?.theme === "one" && a.accent === "teal", "a choice once it is back");
      await app.run(`(localStorage.removeItem('pill.appearance.drafts'), true)`);
      await app.reload();
      await clean(app);
    },
  },
];
