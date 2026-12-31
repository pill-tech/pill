// Views' badges and icons of their own on the running app and a real hub: where the hub offers them
// (`feat:sidebar_view_badges`) a View's row stands on the built-in rows' own columns, its icon leading and its badge
// ending it, in the sidebar and in All views and nowhere else; the badge follows the View itself as it is opened; and
// Rename gives a View a brand, a picture or an SVG, by the keyboard too, and refuses an SVG that is more than shapes.
// Where the hub does not, the same rows are drawn as they were.

import { test } from "node:test";
import assert from "node:assert/strict";
import { openApp } from "./browser.mjs";
import { cmd, rows } from "./deliverables-seed.mjs";
import { OWN_PNG, OWN_SVG, seedBadges } from "./view-badges-seed.mjs";

const J = JSON.stringify;
const chrome = { skip: process.env.CHROME ? false : "no Chrome (set CHROME)", timeout: 300_000 };

/** The seven seeded, in their order: every one drawn in the sidebar. */
const FIRST = ["Open PRs", "Mentions on X", "Release signing", "Unacknowledged incidents", "Growth", "Mascot board", "Budget"];

async function open(t, features, opts = {}) {
  const was = process.env.PILL_DEMO_HUB_ENV;
  process.env.PILL_DEMO_HUB_ENV = J({ PILL_HUB_FEATURES: features });
  try {
    const app = await openApp({ width: 1440, height: 900, ...opts, signal: t.signal });
    t.after(() => app.close());
    await app.listen();
    const w = seedBadges(app.hub);
    assert.deepEqual(w.said, []);
    await app.run(`location.hash = ${J(`#/p/${encodeURIComponent(w.project)}/views`)}`);
    // The seven seeded first, in their order, then any the demo pinned, then All views for the hidden one.
    await app.until(`JSON.stringify([...document.querySelectorAll('.col li.vw-li > button.vw-row[data-view] .one')].slice(0, ${FIRST.length}).map((n) => n.textContent)) === ${J(J(FIRST))} && !!document.querySelector('.col li.vw-all')`, 30_000);
    const pinned = rows(app.hub, "sidebar_page").filter((v) => v.project === w.project && v.status === "pinned").length;
    await app.until(`document.querySelectorAll('.col li.vw-li > button.vw-row[data-view]').length === ${pinned}`, 10_000);
    if (features.split(",").includes("sidebar_view_badges")) {
      await app.until("document.querySelectorAll('.col li.vw-li > button.vw-row[data-view] .vw-emblem').length >= 2", 15_000);
    }
    return { app, w };
  } finally {
    if (was === undefined) delete process.env.PILL_DEMO_HUB_ENV;
    else process.env.PILL_DEMO_HUB_ENV = was;
  }
}

/** Each View row of the column as drawn: its name, its icon's kind, its badge, and where each stands. */
const ROWS = `[...document.querySelectorAll('.col li.vw-li > button.vw-row')].map((b) => {
  const box = (e) => { if (!e) return null; const r = e.getBoundingClientRect(); return { l: Math.round(r.left * 10) / 10, r: Math.round(r.right * 10) / 10, w: Math.round(r.width), h: Math.round(r.height) }; };
  const icon = b.querySelector(':scope > .nvi');
  const badge = b.querySelector(':scope > .vw-badge');
  const said = badge?.querySelector('.sr')?.textContent ?? '';
  return { name: b.querySelector('.one').textContent, h: Math.round(b.getBoundingClientRect().height), icon: icon ? (icon.tagName === 'IMG' ? 'picture' : icon.classList.contains('vw-emblem') ? 'mark' : 'stroke') : null, iconAt: box(icon), nameAt: box(b.querySelector('.one')), badge: badge ? { tone: badge.classList.contains('np') ? 'attention' : 'neutral', text: badge.textContent.slice(0, badge.textContent.length - said.length), icon: !!badge.querySelector('svg'), said, title: badge.title } : null, badgeAt: box(badge), trail: !!b.querySelector('.vw-trail') };
})`;
const press = (app, sel) => app.run(`(() => { const e = document.querySelector(${J(sel)}); if (!e) return false; e.click(); return true; })()`);
const pressNamed = (app, name, within = "body") =>
  app.run(`(() => { const b = [...document.querySelectorAll(${J(`${within} button, ${within} [role=menuitem], ${within} [role=radio]`)})].find((x) => (x.getAttribute('aria-label') ?? '').trim() === ${J(name)} || x.textContent.trim() === ${J(name)}); if (!b) return false; b.click(); return true; })()`);
const key = async (app, k) => {
  await app.send("Input.dispatchKeyEvent", { type: "keyDown", key: k, code: k === " " ? "Space" : k, ...(k === " " ? { text: " " } : {}) });
  await app.send("Input.dispatchKeyEvent", { type: "keyUp", key: k, code: k === " " ? "Space" : k });
};
/** Rename, open on a View from All views' row menu. */
async function rename(app, title) {
  assert.ok(await press(app, `.vw-index button[aria-label=${J(`Actions for ${title}`)}]`), `${title}'s menu`);
  await app.until("!!document.querySelector('[role=menuitem]')", 5_000);
  assert.ok(await pressNamed(app, "Rename", "[role=menu]"));
  await app.until("!!document.querySelector('.vw-rename .vw-choice')", 5_000);
}
/** A file given to the sheet's chooser, as the browser gives one picked. */
const give = (app, name, type, body, base64 = false) =>
  app.run(`(() => { const i = document.querySelector('.vw-rename input[type=file]'); const bytes = ${base64 ? `Uint8Array.from(atob(${J(body)}), (c) => c.charCodeAt(0))` : J(body)}; const d = new DataTransfer(); d.items.add(new File([bytes], ${J(name)}, { type: ${J(type)} })); i.files = d.files; i.dispatchEvent(new Event('change', { bubbles: true })); return true; })()`);
const row = (app, w, slug) => rows(app.hub, "sidebar_page").find((v) => v.slug === slug && v.project === w.project);
const eventually = async (what, fn, ms = 15_000) => {
  const end = Date.now() + ms;
  for (;;) {
    const got = fn();
    if (got) return got;
    if (Date.now() > end) assert.fail(`never: ${what}`);
    await new Promise((r) => setTimeout(r, 200));
  }
};

test("a View's row leads with its icon on the built-in rows' columns and ends with its badge, there and in All views alone", chrome, async (t) => {
  const { app, w } = await open(t, "views_ux_v2,sidebar_view_badges");
  const drawn = await app.run(ROWS);
  const by = Object.fromEntries(drawn.map((r) => [r.name, r]));
  assert.deepEqual(by["Open PRs"].badge, { tone: "attention", text: "4", icon: false, said: ", Pull requests to decide", title: "Pull requests to decide" });
  assert.deepEqual([by["Mentions on X"].badge.tone, by["Mentions on X"].badge.text], ["neutral", "12"]);
  assert.deepEqual([by["Release signing"].badge.text, by["Release signing"].badge.icon], ["", true], "an icon alone");
  assert.deepEqual([by["Unacknowledged incidents"].badge.text, by["Unacknowledged incidents"].badge.icon], ["99+", true]);
  assert.deepEqual(["Open PRs", "Release signing", "Growth", "Mascot board", "Budget"].map((n) => by[n].icon), ["mark", "stroke", "mark", "picture", "stroke"]);
  assert.ok(drawn.every((r) => !r.trail), "no icon at the row's end too");
  const all = drawn.find((r) => r.name.startsWith("All views"));
  assert.ok(all && all.icon === "stroke" && all.badge === null, "nothing is summed onto All views");

  // One grid with the built-in rows: icons on one edge, names on one edge, every count ending on one edge.
  const built = await app.run(`[...document.querySelectorAll('.col li > button.row.nvw:not(.vw-row)')].map((b) => ({ icon: b.querySelector('.nvi').getBoundingClientRect().left, name: b.querySelector('.one').getBoundingClientRect().left, end: b.querySelector(':scope > :is(.np, .rc)')?.getBoundingClientRect().right ?? null, h: b.getBoundingClientRect().height }))`);
  assert.ok(built.length >= 3);
  for (const r of drawn) {
    assert.ok(Math.abs(r.nameAt.l - built.at(-1).name) < 0.6, `${r.name}'s name at ${r.nameAt.l}, the built-in rows' at ${built.at(-1).name}`);
    assert.ok(Math.abs(r.iconAt.l - Math.min(...built.map((b) => b.icon))) < 1.1, `${r.name}'s icon at ${r.iconAt.l}`);
    assert.equal(r.h, Math.round(built.at(-1).h), `${r.name} is as tall as a built-in row`);
  }
  const ends = [...drawn.map((r) => r.badgeAt?.r), ...built.map((b) => b.end)].filter((x) => typeof x === "number");
  assert.ok(Math.max(...ends) - Math.min(...ends) < 1.1, `badges end on the counts' edge: ${ends}`);
  // Nothing of a badge anywhere else: the rail, More, a View's own bar.
  assert.equal(await app.run("[...document.querySelectorAll('.vw-badge')].every((b) => b.closest('.col li.vw-li, .vw-index .vw-open'))"), true);
  assert.equal(await app.run("document.querySelectorAll('.vw-index .vw-open .vw-badge').length"), 5);

  // All views' facts stay in their columns whatever a row's badge takes, one with none too.
  const cols = await app.run("[...document.querySelectorAll('.vw-index .vw-open .vw-kind')].map((k) => Math.round(k.getBoundingClientRect().left))");
  assert.ok(cols.length > 5 && Math.max(...cols) - Math.min(...cols) <= 1, `one column: ${cols}`);
  // A row with nothing to pin keeps no room for it: its badge stands by its menu.
  const gaps = await app.run("[...document.querySelectorAll('.vw-index .vw-irow:not(:has(.vw-pin1))')].filter((r) => r.querySelector('.vw-badge')).map((r) => Math.round(r.querySelector('.vw-le').getBoundingClientRect().left - r.querySelector('.vw-badge').getBoundingClientRect().right))");
  assert.ok(gaps.length >= 5 && gaps.every((g) => g >= 8 && g <= 16), `the badge by the menu: ${gaps}`);
  // An icon alone makes the pill a digit alone does, in both places.
  const pills = await app.run("[['.col li.vw-li > .vw-row', 'Open PRs'], ['.col li.vw-li > .vw-row', 'Release signing'], ['.vw-index .vw-open', 'Open PRs'], ['.vw-index .vw-open', 'Release signing']].map(([list, name]) => { const r = [...document.querySelectorAll(list)].find((b) => b.textContent.includes(name)).querySelector('.vw-badge').getBoundingClientRect(); return [r.width, r.height]; })");
  for (const [wide, high] of pills) assert.ok(Math.abs(wide - 24) < 0.6 && Math.abs(high - 20) < 0.6, J(pills));
  // A mark in the text's own colour (GitHub's) has the ink of the strokes round it, in the sidebar and here.
  const inks = await app.run(`(() => { const ink = (list, name, icon) => getComputedStyle([...document.querySelectorAll(list)].find((b) => b.textContent.includes(name)).querySelector(icon)).color; return [['.col li.vw-li > .vw-row', '.nvi'], ['.vw-index .vw-open', '.vw-lead > *']].map(([list, icon]) => ['Open PRs', 'Release signing'].map((n) => ink(list, n, icon))); })()`);
  for (const [mark, stroke] of inks) assert.equal(mark, stroke, J(inks));

  // A name too long for the column is cut at its own end, clear of the icon and the badge, whichever way the page runs:
  // where its words are drawn, not its box, which a page run the other way gives 12px past them (sidebar-ux.css).
  for (const way of ["ltr", "rtl"]) {
    await app.run(`(document.documentElement.dir = ${J(way)}, true)`);
    const m = await app.run(`(() => { const b = [...document.querySelectorAll('.col li.vw-li > button.vw-row')].find((x) => x.querySelector('.one').textContent.startsWith('Unacknowledged')); const col = b.closest('.col'); const n = b.querySelector('.one'); const at = (e) => { const r = e.getBoundingClientRect(); return [r.left, r.right]; }; const pad = getComputedStyle(n); const words = [at(n)[0] + parseFloat(pad.paddingLeft), at(n)[1] - parseFloat(pad.paddingRight)]; return { row: at(b), icon: at(b.querySelector('.nvi')), name: words, badge: at(b.querySelector('.vw-badge')), cut: n.scrollWidth > n.clientWidth + 1, wide: col.scrollWidth - col.clientWidth }; })()`);
    const inOrder = way === "ltr" ? [m.row[0], m.icon[0], m.icon[1] + 7.5, m.name[0], m.name[1] + 7.5, m.badge[0], m.badge[1], m.row[1]] : [m.row[0], m.badge[0], m.badge[1] + 7.5, m.name[0], m.name[1] + 7.5, m.icon[0], m.icon[1], m.row[1]];
    for (let i = 1; i < inOrder.length; i++) assert.ok(inOrder[i] >= inOrder[i - 1] - 0.6, `${way}: ${J(m)}`);
    assert.ok(m.cut && m.wide === 0, `${way}: ${J(m)}`);
  }
  await app.run("(document.documentElement.removeAttribute('dir'), true)");

  // Opened, the View says one fewer waits: its row follows, sent as the View.
  await app.run(`location.hash = ${J(`#/p/${encodeURIComponent(w.project)}/view/open-prs`)}`);
  await app.until("[...document.querySelectorAll('.col li.vw-li > button.vw-row')].find((b) => b.querySelector('.one').textContent === 'Open PRs')?.querySelector('.vw-badge bdi')?.textContent === '3'", 30_000);
  assert.equal(row(app, w, "open-prs").badge.count, 3);
  assert.equal(await app.run("!!document.querySelector('.vw-screen .vw-bar-ic .vw-emblem')"), true, "its brand on its own screen");
  assert.deepEqual(await app.run("['.vw-screen .vw-bar-ic > *', '.col li.vw-li > .vw-row[aria-current=page] > .nvi'].map((s) => document.querySelector(s).getBoundingClientRect().width)"), [18, 18], "one size beside its title and in the sidebar");
  // The way to another View: every name on one edge, beside a brand's mark or a stroke.
  assert.ok(await press(app, ".vw-switch"));
  await app.until("document.querySelectorAll('.u-menu .u-menu-l').length > 5", 5_000);
  const names = await app.run("[...document.querySelectorAll('.u-menu .u-menu-l')].map((n) => { const r = document.createRange(); r.selectNodeContents(n.firstChild); return Math.round(r.getBoundingClientRect().left); })");
  assert.ok(Math.max(...names) - Math.min(...names) <= 1, `one edge: ${names}`);
  assert.deepEqual(app.said.filter((x) => x.level === "error").map((x) => x.text), []);
});

test("Rename gives a View a brand, an SVG or a picture, by the keyboard too, and takes it off again", chrome, async (t) => {
  const { app, w } = await open(t, "views_ux_v2,sidebar_view_badges");
  await app.until("!!document.querySelector('.vw-index .vw-open')", 20_000);
  // A brand, found and chosen by the keyboard: one Tab stop, the arrows walk, Space takes.
  await rename(app, "Budget");
  assert.ok(await pressNamed(app, "Brands", ".vw-choice-seg"));
  await app.until("document.querySelectorAll('.vw-brands [role=radio]').length > 240", 5_000);
  assert.equal(await app.run("document.querySelectorAll('.vw-brands [role=radio][tabindex=\"0\"]').length"), 1);
  await app.run("(() => { const i = document.querySelector('.vw-choice .u-search-in'); i.focus(); i.value = 'stri'; i.dispatchEvent(new InputEvent('input', { bubbles: true })); return true; })()");
  await app.until("document.querySelector('.vw-brands [role=radio]')?.getAttribute('aria-label') === 'Stripe'", 5_000);
  await app.run("(document.querySelector('.vw-brands [role=radio][tabindex=\"0\"]').focus(), true)");
  await key(app, "ArrowRight");
  assert.notEqual(await app.run("document.activeElement.getAttribute('aria-label')"), "Stripe");
  assert.equal(await app.run("document.querySelectorAll('.vw-brands [aria-checked=true]').length"), 0, "walking chooses nothing");
  await key(app, "Home");
  await key(app, " ");
  await app.until("document.activeElement?.getAttribute('aria-label') === 'Stripe' && document.activeElement.getAttribute('aria-checked') === 'true'", 5_000);
  // Each kind has the same room, so the switch and the sheet's foot stay under the pointer; back at the brands, the box is at the one chosen.
  const stood = "(() => { const at = (s) => Math.round(document.querySelector(s).getBoundingClientRect().top); return [at('.vw-choice-seg'), at('.vw-rename .u-sheet-f')]; })()";
  const at = [await app.run(stood)];
  for (const kind of ["Icons", "Custom", "Brands"]) {
    assert.ok(await pressNamed(app, kind, ".vw-choice-seg"));
    await app.until(`!!document.querySelector(${J({ Icons: ".vw-choice-b > .vw-igrid", Custom: ".vw-own", Brands: ".vw-brands" }[kind])})`, 5_000);
    at.push(await app.run(stood));
  }
  assert.equal(new Set(at.map(J)).size, 1, `one place: ${J(at)}`);
  assert.equal(await app.run("(() => { const c = document.querySelector('.vw-brands [aria-checked=true]'), b = document.querySelector('.vw-brands').getBoundingClientRect(), r = c.getBoundingClientRect(); return c.getAttribute('aria-label') === 'Stripe' && r.top >= b.top && r.bottom <= b.bottom; })()"), true, "the brand chosen is in sight");
  const whole = "(() => { const b = document.querySelector('.vw-brands'), top = b?.getBoundingClientRect().top, cells = [...(b?.querySelectorAll('[role=radio]') ?? [])]; return !!b && b.scrollTop > 0 && cells.some((c) => Math.abs(c.getBoundingClientRect().top - top) < 1); })()";
  assert.equal(await app.run(whole), true, "from a whole row");
  assert.ok(await pressNamed(app, "Save", ".vw-rename"));
  await eventually("Budget wears Stripe's mark", () => row(app, w, "budget").icon_custom?.brand === "stripe");
  assert.equal(row(app, w, "budget").icon, "wallet", "its stroke kept beside it");

  // An SVG that is more than shapes is refused here, in words; one of shapes is drawn as shapes.
  await app.until("!document.querySelector('.vw-rename')", 5_000);
  await rename(app, "Budget");
  // Opened at the brands at once, the box is placed while the sheet still grows into its place: from a whole row there too.
  await app.until("document.querySelector('.vw-brands [aria-checked=true]')?.getAttribute('aria-label') === 'Stripe' && !document.querySelector('.vw-rename').getAnimations().length", 5_000);
  assert.equal(await app.run(whole), true, "opened on a whole row");
  assert.ok(await pressNamed(app, "Custom", ".vw-choice-seg"));
  await app.until("!!document.querySelector('.vw-rename input[type=file]')", 5_000);
  await give(app, "bad.svg", "image/svg+xml", '<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" onload="window.__ran=1"><path d="M0 0h24v24z"/></svg>');
  await app.until("document.querySelector('.vw-own-why')?.textContent.startsWith(\"That SVG can't be used\")", 5_000);
  await give(app, "mark.svg", "image/svg+xml", OWN_SVG);
  await app.until("document.querySelectorAll('.vw-own-now svg.vw-emblem > *').length === 2 && !document.querySelector('.vw-own-why')", 5_000);
  assert.ok(await pressNamed(app, "Save", ".vw-rename"));
  await eventually("Budget wears its own SVG", () => row(app, w, "budget").icon_custom?.kind === "svg");
  assert.equal(await app.run("window.__ran === undefined"), true);

  // A picture, kept by the hub.
  await app.until("!document.querySelector('.vw-rename')", 5_000);
  await rename(app, "Budget");
  await give(app, "mark.png", "image/png", OWN_PNG, true);
  await app.until("document.querySelector('.vw-own-now img.vw-pic')?.naturalWidth > 0", 10_000);
  assert.ok(await pressNamed(app, "Save", ".vw-rename"));
  await eventually("Budget wears its picture", () => row(app, w, "budget").icon_custom?.at === w.at);

  // Saved only once the hub has the picture: Save waits for one on its way (and Enter with it), and a choice made
  // meanwhile stands in its place.
  await app.until("!document.querySelector('.vw-rename')", 5_000);
  await app.run(`(() => { const e = __pill.the(); const was = e.send.bind(e); window.__held = []; e.send = (name, ...rest) => { const sent = was(name, ...rest); return name !== 'picture.upload' ? sent : { ...sent, answer: new Promise((go) => window.__held.push(() => sent.answer.then(go))) }; }; return true; })()`);
  const save = `[...document.querySelectorAll('.vw-rename button')].find((b) => b.textContent.trim() === 'Save')`;
  await rename(app, "Growth");
  await give(app, "mark.png", "image/png", OWN_PNG, true);
  await app.until("window.__held.length === 1", 10_000);
  assert.equal(await app.run(`${save}.disabled`), true, "Save waits for the picture");
  await app.run("(document.querySelector('.vw-rename form').requestSubmit(), true)");
  assert.equal(await app.run("!!document.querySelector('.vw-rename')"), true, "Enter in the name does too");
  await app.run("(window.__held.shift()(), true)");
  await app.until(`${save}.disabled === false && document.querySelector('.vw-own-now img.vw-pic')?.naturalWidth > 0`, 10_000);
  assert.ok(await pressNamed(app, "Save", ".vw-rename"));
  await eventually("Growth wears the picture it waited for", () => row(app, w, "growth").icon_custom?.at === w.at);
  await app.until("!document.querySelector('.vw-rename')", 5_000);
  await rename(app, "Growth");
  await give(app, "mark.png", "image/png", OWN_PNG, true);
  await app.until("window.__held.length === 1", 10_000);
  assert.ok(await pressNamed(app, "Brands", ".vw-choice-seg"));
  await app.until("document.querySelectorAll('.vw-brands [role=radio]').length > 240", 5_000);
  assert.ok(await pressNamed(app, "Stripe", ".vw-brands"));
  assert.equal(await app.run(`${save}.disabled`), false, "nothing to wait for once another is chosen");
  await app.run("(window.__held.shift()(), true)");
  await new Promise((r) => setTimeout(r, 300));
  assert.equal(await app.run("document.querySelector('.vw-brands [aria-checked=true]')?.getAttribute('aria-label')"), "Stripe", "a late picture never takes its place");
  // What an agent changes while the sheet is open stands, unless it was changed here too: its name, then its icon.
  const growth = w.id("growth");
  cmd(app.hub, "sidebar_page.update_meta", { page: growth, title: "Growth now", custom_icon: { kind: "brand", brand: "github" } });
  assert.ok(await pressNamed(app, "Save", ".vw-rename"));
  await eventually("the brand chosen here is saved", () => row(app, w, "growth").icon_custom?.brand === "stripe");
  assert.equal(row(app, w, "growth").title, "Growth now", "the name the agent gave stands");
  await app.until("!document.querySelector('.vw-rename')", 5_000);
  await rename(app, "Growth now");
  cmd(app.hub, "sidebar_page.update_meta", { page: growth, custom_icon: { kind: "brand", brand: "github" } });
  await app.run("(() => { const i = document.querySelector('.vw-rename input'); i.value = 'Growth two'; i.dispatchEvent(new InputEvent('input', { bubbles: true })); return true; })()");
  assert.ok(await pressNamed(app, "Save", ".vw-rename"));
  await eventually("the new name is saved", () => row(app, w, "growth").title === "Growth two");
  assert.deepEqual(row(app, w, "growth").icon_custom, { kind: "brand", brand: "github" }, "the icon the agent gave stands");

  // Taken off.
  await app.until("!document.querySelector('.vw-rename')", 5_000);
  await rename(app, "Budget");
  assert.ok(await pressNamed(app, "Remove", ".vw-own"));
  assert.ok(await pressNamed(app, "Save", ".vw-rename"));
  await eventually("Budget wears its stroke", () => !row(app, w, "budget").icon_custom);
  assert.deepEqual(app.said.filter((x) => x.level === "error").map((x) => x.text), []);
});

test("on a hub that does not offer them the rows and Rename are as they were, and follow the hub when it does", chrome, async (t) => {
  const { app } = await open(t, "views_ux_v2,-sidebar_view_badges", { restartable: true });
  const was = await app.run(ROWS);
  assert.ok(was.every((r) => r.icon === null && r.badge === null && r.trail), J(was));
  assert.equal(await app.run("document.querySelectorAll('.vw-badge, .vw-emblem, .col li.vw-li > .nvw').length"), 0);
  await app.until("!!document.querySelector('.vw-index .vw-open')", 20_000);
  assert.ok(await press(app, '.vw-index button[aria-label="Actions for Budget"]'));
  await app.until("!!document.querySelector('[role=menuitem]')", 5_000);
  assert.ok(await pressNamed(app, "Rename", "[role=menu]"));
  await app.until("document.querySelectorAll('.vw-rename .vw-igrid [role=radio]').length === 27 && !document.querySelector('.vw-choice')", 5_000);
  assert.ok(await pressNamed(app, "Cancel", ".vw-rename"));
  await app.restartHub("0.1.1+abc123", { PILL_HUB_FEATURES: "views_ux_v2,sidebar_view_badges" });
  await app.until("document.querySelectorAll('.col li.vw-li > .nvw .vw-badge').length >= 4 && !document.querySelector('.col .vw-trail')", 40_000);
});
