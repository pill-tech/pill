// Pictures of what the snippets' modal says where the hub does not take a snippet (`synced_snippets`, C12), for looking
// at by eye (the 4-layer UI gate's layer 3), on the real app against a real hub that offers it: a prompt longer than the
// hub keeps, said at the form's foot; one refused after it was saved, back in its form with why (its slug taken on another
// device meanwhile, beside the slug; as many as a place holds, its project archived, no answer, at the foot); and the
// toast where the form is gone by then. A desktop (1440 by 900, a mouse), a tablet (834 by 1194, a finger) and a phone
// (390 by 844, a finger), in Dark and in Light. `list-not-synced`: the list after, those the hub refused among those it
// has. `pair`: one snippet saved on a desktop, in the list there and on a phone.
//
// The slug, the limit and the archived project are the hub's own refusals: the page's save is held back while the hub is
// made to have a reason. The page is told of two itself: `not-synced`, a save that failed, and `slug-alone`, a slug taken
// before the copy has the snippet that took it.
//
// Each picture is measured as it is shot: nothing cut, on a second line, over another or out of its container, every
// button a pill, the focus where it is to be. A failed check is named in <device>.json, and the script exits 1 once every
// picture is taken.
//
//   CHROME=… node test/snippet-sync-errors-shots.mjs <folder> [device,…] [state,…]
//
// Writes <device>-<mode>-<state>.png and <device>.json.

import { mkdirSync, writeFileSync } from "node:fs";
import { join, resolve } from "node:path";
import { cmd, openApp, evalInSession } from "./browser.mjs";

const J = JSON.stringify;
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const out = resolve(process.argv[2] ?? "snippet-sync-errors-shots");
const some = (n) => (process.argv[n] ?? "").split(",").filter(Boolean);
const wanted = (n, name) => !some(n).length || some(n).includes(name);
mkdirSync(out, { recursive: true });

const DEVICES = [
  { name: "desktop", width: 1440, height: 900, touch: false, mobile: false },
  { name: "tablet", width: 834, height: 1194, touch: true, mobile: false },
  { name: "phone", width: 390, height: 844, touch: true, mobile: true },
];
const MODES = ["dark", "light"];
const SLUG = "release";
/** As long as a slug may be. */
const LONG_SLUG = "quarterly-release-checklist-2027";
const LONG_TITLE = "Quarterly release checklist for the storefront, its hub and each one of the apps";
/**
 * Each state: where it says what (`slug`: beside the slug, with the one it gets instead in `will`; `prompt`, `save`: at the
 * foot), or a toast's words. `at-once`: refused as fast as the hub answers. `kb`: with a phone's keyboard up. `only`: that
 * device's alone.
 */
const STATES = {
  "slug-taken": { at: "slug", says: "Taken", will: `/${SLUG}-2` },
  "slug-alone": { at: "slug", says: "Taken", will: "" },
  "too-long": { at: "prompt", says: "Prompt over 16 KB" },
  limit: { at: "save", says: "Snippet limit reached" },
  archived: { at: "save", says: "Project archived" },
  "not-synced": { at: "save", says: "Not synced" },
  toast: { toast: "Slug taken · Release checklist" },
  "toast-long": { toast: `Slug taken · ${LONG_TITLE}` },
  "at-once": { at: "slug", says: "Taken", will: `/${SLUG}-2` },
  "slug-long": { at: "slug", says: "Taken", will: `/${LONG_SLUG.slice(0, 30).replace(/-+$/, "")}-2`, only: "desktop" },
  "slug-kb": { at: "slug", says: "Taken", will: `/${SLUG}-2`, kb: true, only: "phone" },
  "list-not-synced": { list: true, says: "Not synced" },
};
/** The hub's limit in one place (`SNIPPETS_PER_SCOPE_MOST`). */
const MOST = 500;

const lines = (n, f) => Array.from({ length: n }, (_, i) => f(i)).join("\n");
const BODY = lines(6, (i) => ["Release checklist", "- Version bumped", "- Notes drafted", "- Owner sign-off", "- Tag pushed", "- {{cursor}}"][i]);
/** As many lines as make their count the widest it gets in what the hub keeps. */
const LONG = lines(1_240, (i) => `- Step ${i + 1}`).slice(0, 16_000);
const OVER = lines(240, (i) => `${i + 1}. Compare the row counts of both stores, and post the receipts here before the next one.`);
/** What `list-not-synced` holds, in its order: two the hub has, then three it refused (a slug and a count, both as wide as they
 *  get under a long title, and neither). */
const LISTED = [
  { title: "Bug report", slug: "bug", body: "Steps:\n1. {{cursor}}\nExpected:\nActual:", synced: true },
  { title: "Review ask", slug: "review", body: "Please review base..head with receipts.", synced: true },
  { title: "Release checklist", slug: SLUG, body: BODY },
  { title: LONG_TITLE, slug: LONG_SLUG, body: LONG },
  { title: "Standup note", slug: "", body: "Shipped, next, stuck" },
];

const MEASURE = `(() => {
  const at = (sel) => { const e = document.querySelector(sel); if (!e || !e.getClientRects().length || !e.textContent.trim() && !/snp-b|comp/.test(sel)) return null; const r = e.getBoundingClientRect(); const s = getComputedStyle(e); return { left: r.left, top: r.top, right: r.right, bottom: r.bottom, width: r.width, height: r.height, cut: e.scrollWidth - e.clientWidth > 1 && s.display !== 'inline', rows: Math.round(r.height / parseFloat(s.lineHeight)) || 1, text: e.textContent.trim(), radius: s.borderTopLeftRadius, color: s.color }; };
  const parts = Object.fromEntries(Object.entries({ comp: '.snp-comp', count: '.snp-a .snp-l', why: '.snp-why', cancel: '.snp-cancel', save: '.snp-save', label: '.snp-slugf label', taken: '.snp-slugf .u-field-h bdi', will: '.snp-will', slug: '.snp-slugf', toast: '.u-toasts .u-toast-item' }).map(([k, sel]) => [k, at(sel)]));
  const q = (sel) => document.querySelector('.snp-sheet ' + sel);
  const focus = ['.u-cr-a', '.snp-slugf input', '.snp-b', '.snp-save'].find((sel) => document.activeElement && document.activeElement === q(sel)) ?? null;
  return { ...parts, focus, state: q('.snp-comp')?.dataset.state ?? null, promptInvalid: q('.snp-b')?.getAttribute('aria-invalid') ?? null, slugInvalid: q('.snp-slugf input')?.getAttribute('aria-invalid') ?? null, over: document.documentElement.scrollWidth - innerWidth, w: innerWidth, h: innerHeight, kb: 'uKb' in document.documentElement.dataset, coarse: matchMedia('(pointer: coarse)').matches, toastLines: [...document.querySelectorAll('.u-toasts .u-toast-item *')].filter((e) => !e.children.length && e.textContent.trim()).map((e) => e.textContent.trim()), toasts: [...document.querySelectorAll('.u-toasts .u-toast-item')].map((t) => t.textContent.trim()) };
})()`;

/** The list's cards: the boxes of what each says, and how its `Not synced` reads on the card at rest and lit (WCAG). */
const MEASURE_LIST = `(() => {
  const box = (e) => { if (!e || !e.getClientRects().length) return null; const r = e.getBoundingClientRect(); const s = getComputedStyle(e); return { left: r.left, top: r.top, right: r.right, bottom: r.bottom, width: r.width, cut: e.scrollWidth - e.clientWidth > 1, rows: Math.round(r.height / parseFloat(s.lineHeight)) || 1, text: e.textContent.trim() }; };
  const g = Object.assign(document.createElement('canvas'), { width: 1, height: 1 }).getContext('2d', { willReadFrequently: true });
  const rgb = (c) => { g.clearRect(0, 0, 1, 1); g.fillStyle = c; g.fillRect(0, 0, 1, 1); return [...g.getImageData(0, 0, 1, 1).data]; };
  const lum = (c) => { const [r, gr, b] = rgb(c).slice(0, 3).map((v) => ((v /= 255) <= 0.04045 ? v / 12.92 : ((v + 0.055) / 1.055) ** 2.4)); return 0.2126 * r + 0.7152 * gr + 0.0722 * b; };
  const ratio = (a, b) => { const [x, y] = [lum(a), lum(b)].sort((p, q) => q - p); return Math.round(((x + 0.05) / (y + 0.05)) * 100) / 100; };
  const probe = document.querySelector('.snp-sheet').appendChild(Object.assign(document.createElement('i'), { style: 'position:absolute;background:var(--snp-lit)' }));
  const lit = getComputedStyle(probe).backgroundColor;
  probe.remove();
  const list = document.querySelector('.snp-sheet .snp-list').getBoundingClientRect();
  const rows = [...document.querySelectorAll('.snp-sheet .snp-row')].map((row) => {
    const at = (sel) => box(row.querySelector(sel));
    const ns = row.querySelector('.snp-ns');
    const ins = row.querySelector('.snp-ins');
    const rest = getComputedStyle(ins).backgroundColor;
    const color = ns && getComputedStyle(ns).color;
    return { card: box(ins), title: at('.snp-t'), slug: at('.snp-slug'), count: at('.snp-l'), ns: at('.snp-ns'), actions: at('.snp-x'), label: ins.getAttribute('aria-label'), contrast: ns && { color: rgb(color).slice(0, 3), rest: rgb(rest).slice(0, 3), lit: rgb(lit).slice(0, 3), onRest: ratio(color, rest), onLit: ratio(color, lit) } };
  });
  return { rows, list: { top: list.top, bottom: list.bottom }, over: document.documentElement.scrollWidth - innerWidth, w: innerWidth, h: innerHeight, coarse: matchMedia('(pointer: coarse)').matches, toasts: [...document.querySelectorAll('.u-toasts .u-toast-item')].map((t) => t.textContent.trim()) };
})()`;

/** What is wrong with a picture of the list. */
function wrongList(m, device) {
  const no = [];
  const expect = (what, is, be) => is !== be && no.push(`${what}: ${J(is)}, not ${J(be)}`);
  if (m.over > 0) no.push(`runs ${m.over}px past the screen`);
  expect("a coarse pointer", m.coarse, device.touch);
  expect("the cards", J(m.rows.map((r) => r.title?.text)), J(LISTED.map((s) => s.title)));
  if (m.toasts.length) no.push(`toasts up: ${J(m.toasts)}`);
  if (no.length) return no;
  for (const [i, r] of m.rows.entries()) {
    const of = LISTED[i];
    const say = (what) => no.push(`${of.title.slice(0, 20)}: ${what}`);
    if ((r.ns?.text ?? null) !== (of.synced ? null : "Not synced")) say(`says ${J(r.ns?.text ?? null)}`);
    if (r.label !== `Insert ${of.title}${of.synced ? "" : ", not synced"}`) say(`is called ${J(r.label)}`);
    if ((r.slug?.text ?? "") !== (of.slug ? `/${of.slug}` : "")) say(`has the slug ${J(r.slug?.text)}`);
    if (r.card.top < m.list.top - 0.5 || r.card.bottom > m.list.bottom + 0.5) say("out of the list's view");
    const parts = ["title", "slug", "count", "ns"].filter((k) => r[k]);
    for (const k of parts) {
      if (r[k].rows > 1) say(`${k} on ${r[k].rows} lines`);
      // Only the title and the slug may give way, each to an ellipsis.
      if (r[k].cut && !["title", "slug"].includes(k)) say(`${k} cut`);
      if (r[k].left < r.card.left - 0.5 || r[k].top < r.card.top - 0.5 || r[k].bottom > r.card.bottom + 0.5) say(`${k} out of its card`);
      if (r[k].right > r.actions.left + 0.5) say(`${k} under Edit and Delete`);
    }
    if (r.slug?.cut && r.slug.width < 40) say(`its slug is ${r.slug.width.toFixed(1)}px wide`);
    for (const [n, a] of parts.entries())
      for (const b of parts.slice(n + 1)) if (Math.min(r[a].bottom, r[b].bottom) - Math.max(r[a].top, r[b].top) > 1 && r[a].right + 7.5 > r[b].left) say(`${a} and ${b} ${(r[b].left - r[a].right).toFixed(1)}px apart`);
    if (r.contrast && Math.min(r.contrast.onRest, r.contrast.onLit) < 4.5) say(`contrast ${J(r.contrast)}`);
  }
  return no;
}

/** What is wrong with a picture of the form, by its boxes. */
function wrong(m, { at, says, will, kb }, device) {
  const no = [];
  const expect = (what, is, be) => is !== be && no.push(`${what}: ${J(is)}, not ${J(be)}`);
  if (m.over > 0) no.push(`runs ${m.over}px past the screen`);
  expect("a coarse pointer", m.coarse, device.touch);
  expect("the composer's state", m.state, at === "prompt" ? "error" : null);
  expect("the prompt's aria-invalid", m.promptInvalid, at === "prompt" ? "true" : null);
  expect("the slug's aria-invalid", m.slugInvalid, at === "slug" ? "true" : null);
  // A phone's column with the keys up holds one of the two.
  expect("beside the slug", m.taken?.text ?? null, at === "slug" && !(kb && will) ? says : null);
  expect("at the foot", m.why?.text ?? null, at === "slug" ? null : says);
  if (at === "slug") expect("the slug it gets instead", m.will?.text ?? "", will ? `Saves as ${will}` : "");
  if (!kb) expect("the focus", m.focus, at === "prompt" ? ".snp-b" : device.touch ? ".u-cr-a" : at === "slug" ? ".snp-slugf input" : ".snp-save");
  if (m.toasts.length) no.push(`toasts up: ${J(m.toasts)}`);
  const line = (keys, inside, gap) => {
    const shown = keys.filter((k) => m[k]);
    for (const k of shown) {
      const r = m[k];
      if (r.cut && k !== "will") no.push(`${k} cut`);
      if (r.rows > 1 && !["cancel", "save"].includes(k)) no.push(`${k} on ${r.rows} lines`);
      if (r.left < inside.left - 0.5 || r.right > inside.right + 0.5 || r.top < inside.top - 0.5 || r.bottom > inside.bottom + 0.5) no.push(`${k} out of its container`);
      if (r.left < 0 || r.right > m.w || r.bottom > m.h) no.push(`${k} off the screen`);
    }
    for (const [i, a] of shown.entries()) for (const b of shown.slice(i + 1)) if (m[a].right + gap - 0.5 > m[b].left) no.push(`${a} and ${b} ${(m[b].left - m[a].right).toFixed(1)}px apart`);
  };
  if (!m.comp || !m.save || !m.slug) return [...no, "no form"];
  line(["count", "why", "cancel", "save"], m.comp, 8);
  line(["label", ...(m.taken ? ["taken"] : []), "will"], m.slug, 4);
  if (m.taken && Math.abs((m.taken.top + m.taken.bottom) / 2 - (m.label.top + m.label.bottom) / 2) > 2) no.push("the slug's error off its label's line");
  for (const k of ["cancel", "save"]) if (m[k] && Math.max(...m[k].radius.split(" ").map(parseFloat)) < m[k].height / 2 - 0.5) no.push(`${k} is no pill: ${m[k].radius} on ${m[k].height}px`);
  return no;
}

/** The keys up as iOS has them (as composer-superpowers-shots.mjs): the visual viewport shortened, said with its resize. */
const KEYS_UP = `(() => { Object.defineProperty(visualViewport, 'height', { configurable: true, get: () => 500 }); visualViewport.dispatchEvent(new Event('resize')); return true; })()`;

process.env.PILL_DEMO_HUB_ENV = J({ PILL_HUB_FEATURES: "synced_snippets,synced_drafts,composer_superpowers,sent_paste_chips" });
let failed = 0;
for (const device of DEVICES.filter((d) => wanted(3, d.name))) {
  const app = await openApp({ width: 1440, height: 900, hover: true });
  const manifest = [];
  try {
    const run = (name, args) => cmd(app.hub, name, args);
    const madeId = (got) => got?.result?.output?.row?.id ?? got?.output?.row?.id;
    /** A project of its own with a thread in it: what one picture leaves there is in no other. */
    const place = (name) => {
      const project = madeId(run("project.create", { name }));
      made.push(project);
      return { project, thread: madeId(run("thread.create", { title: "Release notes", project, harness: "claude-code", model: "Opus 5.6" })) };
    };
    const made = [];
    /** Out of the sidebar before the next picture. */
    const tidy = () => made.splice(0).forEach((project) => run("project.archive", { project }));
    const click = (sel) => app.run(`(document.querySelector(${J(sel)}).click(), true)`);
    const fill = (sel, value) => app.run(`(() => { const i = document.querySelector(${J(sel)}); i.focus(); Object.getOwnPropertyDescriptor(Object.getPrototypeOf(i), 'value').set.call(i, ${J(value)}); i.dispatchEvent(new InputEvent('input', { bubbles: true })); return true; })()`);
    const key = async (k, code) => {
      for (const type of ["rawKeyDown", "keyUp"]) await app.send("Input.dispatchKeyEvent", { type, key: k, code: k, windowsVirtualKeyCode: code, nativeVirtualKeyCode: code });
    };
    const quiet = () => app.until(`!document.querySelector('.u-toasts .u-toast-item')`, 10_000);
    /** The modal of a place's thread, on a new snippet; the page's saves to the hub wait for `let go`. */
    const form = async ({ project, thread }) => {
      await app.send("Page.reload", {});
      await sleep(500);
      await app.until("typeof __pill !== 'undefined' && !!document.querySelector('.col') && __pill.the().status.caughtUp === true", 60_000);
      await app.run(`(__pill.go({ project: ${J(project)}, screen: { kind: 'thread', id: ${J(thread)} } }), true)`);
      await app.until(`!!document.querySelector('#msg') && (__pill.the().status.features ?? []).includes('feat:synced_snippets')`, 30_000);
      await sleep(400);
      await app.run(`(() => { const p = __pill.the(), o = p.send.bind(p); window.__saves = 0; window.__go = new Promise((r) => (window.__letGo = r)); p.send = (n, a, x) => (n === 'snippet.save' ? (window.__saves++, { id: 'held', answer: window.__go.then((no) => (no === 'fail' ? Promise.reject(new Error('the line went')) : no || o(n, a, x).answer)) }) : o(n, a, x)); return true; })()`);
      await app.run(`(document.querySelector('#msg').focus(), true)`);
      await app.send("Input.insertText", { text: "/manage" });
      await app.until(`!!document.querySelector('[data-slot=trigger-menu-content][data-open].slp [role=option]:not([hidden])')`, 10_000);
      await key("Enter", 13);
      await app.until(`!!document.querySelector('.snp-sheet .snp-new')`, 10_000);
      await click(".snp-sheet .snp-new");
      await app.until(`!!document.querySelector('.snp-sheet .snp-b')`, 10_000);
    };
    const save = async (body, { title = "Release checklist", slug = SLUG } = {}) => {
      await fill(".snp-sheet .snp-title input", title);
      await fill(".snp-sheet .snp-slugf input", slug);
      await fill(".snp-sheet .snp-b", body);
      await click(".snp-sheet .snp-save");
    };
    const held = () => app.until("window.__saves === 1");
    const letGo = (no = "") => app.run(`(window.__letGo(${J(no)}), true)`);
    const elsewhere = (at, slug = SLUG) => run("snippet.save", { project: at.project, title: "Ship list", slug, body: "Saved on another device" });
    /** Saved here, its slug taken on another device before the hub has it; `then` runs before the hub's answer. */
    const taken = async (opts = {}, then = quiet) => {
      const at = place("Storefront");
      await form(at);
      await save(BODY, opts);
      await held();
      elsewhere(at, opts.slug);
      await then();
      await letGo();
    };
    const gone = async () => {
      await quiet();
      await click(".snp-sheet .u-sheet-x");
      await app.until(`!document.querySelector('.snp-sheet')`, 5_000);
      await sleep(300);
    };

    const steps = {
      "slug-taken": () => taken(),
      "slug-long": () => taken({ slug: LONG_SLUG }),
      "slug-kb": () => taken(),
      "at-once": () => taken({}, async () => {}),
      toast: () => taken({}, gone),
      "toast-long": () => taken({ title: LONG_TITLE }, gone),
      async "slug-alone"() {
        await form(place("Storefront"));
        await save(BODY);
        await held();
        await quiet();
        await letGo({ ok: false, reason: `another snippet here answers to \`/${SLUG}\` already: choose another \`slug\``, rejected: { why: "conflict" } });
      },
      async "too-long"() {
        await form(place("Storefront"));
        await save(OVER);
      },
      async limit() {
        const at = place("Storefront");
        await form(at);
        // As many as the place holds, given by this page past its own hold.
        await app.run(`(async () => {
          const p = __pill.the(), send = Object.getPrototypeOf(p).send.bind(p);
          for (let i = 0; i < ${MOST}; i += 50) await Promise.all(Array.from({ length: 50 }, (_, n) => send('snippet.save', { project: ${J(at.project)}, title: 'Kept ' + (i + n), slug: '', body: 'Kept' }).answer));
          return true;
        })()`);
        await save(LONG);
        await held();
        await quiet();
        await letGo();
      },
      async archived() {
        const at = place("Storefront");
        await form(at);
        await save(BODY);
        await held();
        run("project.archive", { project: at.project });
        await quiet();
        await letGo();
      },
      async "not-synced"() {
        await form(place("Storefront"));
        await save(BODY);
        await held();
        await quiet();
        await letGo("fail");
      },
      async "list-not-synced"() {
        const at = place("Storefront");
        for (const { title, slug, body } of LISTED.filter((s) => s.synced)) run("snippet.save", { project: at.project, title, slug, body });
        await form(at);
        // From the first on, no save of the page's is answered but with a failure: back from each form it comes back in.
        for (const [i, s] of LISTED.filter((x) => !x.synced).entries()) {
          if (i) {
            await click(".snp-sheet .snp-new");
            await app.until(`document.querySelector('.snp-sheet .snp-b')?.value === ''`, 5_000);
          }
          await save(s.body, s);
          if (!i) {
            await held();
            await letGo("fail");
          }
          await app.until(`document.querySelector('.snp-why')?.textContent.trim() === 'Not synced'`, 10_000);
          // Cancel, or a phone's way back, which has none.
          await click(device.mobile ? ".snp-sheet .u-cr-a" : ".snp-sheet .snp-cancel");
          await app.until(`document.querySelectorAll('.snp-sheet .snp-ns').length === ${i + 1}`, 5_000);
        }
        await quiet();
        await sleep(300);
        // At rest: no card lit by the focus or the mouse.
        await app.run(`(document.activeElement?.blur(), document.querySelector('.snp-sheet .snp-list').scrollTo(0, 0), true)`);
        if (!device.touch) await app.send("Input.dispatchMouseEvent", { type: "mouseMoved", x: 2, y: 2 });
      },
    };

    await app.send("Emulation.setDeviceMetricsOverride", { width: device.width, height: device.height, deviceScaleFactor: 2, mobile: device.mobile });
    await app.send("Emulation.setTouchEmulationEnabled", device.touch ? { enabled: true, maxTouchPoints: 5 } : { enabled: false });
    for (const mode of MODES) {
      await app.run(`(localStorage.setItem("pill.theme", ${J(mode)}), true)`);
      for (const [state, said] of Object.entries(STATES).filter(([s, { only }]) => wanted(4, s) && (!only || only === device.name))) {
        const file = `${device.name}-${mode}-${state}`;
        let problems = [];
        let m = null;
        try {
          await steps[state]();
          if (said.toast) {
            await app.until(`document.querySelector('.u-toasts')?.textContent.includes('Snippet not synced')`, 10_000);
            await sleep(350);
          } else if (said.list) {
            await sleep(450);
          } else {
            await app.until(`document.querySelector(${J(said.at === "slug" ? ".snp-slugf .u-field-h" : ".snp-why")})?.textContent.trim() === ${J(said.says)}`, 10_000);
            if (said.will) await app.until(`document.querySelector('.snp-will')?.textContent.trim() === ${J(`Saves as ${said.will}`)}`, 5_000);
            if (said.kb) {
              await app.run(`(document.querySelector('.snp-slugf input').focus(), true)`);
              await app.run(KEYS_UP);
              await app.until("'uKb' in document.documentElement.dataset", 5_000);
            }
            // Past 300 ms: a toast taken down as the form came back has left.
            await sleep(450);
          }
          m = await app.run(said.list ? MEASURE_LIST : MEASURE);
          await app.shot(join(out, `${file}.png`));
          if (said.toast) {
            const t = m.toast;
            if (!t || t.left < 0 || t.right > m.w + 0.5 || t.top < 0) problems.push(`the toast off the screen: ${J(t)}`);
            if (m.toasts.length !== 1 || !m.toastLines.includes(said.toast)) problems.push(`the toast says ${J(m.toastLines)}`);
            if (m.over > 0) problems.push(`runs ${m.over}px past the screen`);
          } else problems = said.list ? wrongList(m, device) : wrong(m, said, device);
        } catch (e) {
          problems.push(`not shot: ${String(e?.message ?? e).slice(0, 600)}`);
          await app.shot(join(out, `${file}-failed.png`)).catch(() => {});
        }
        manifest.push({ file: `${file}.png`, says: said.toast ?? said.says, problems, measured: m });
        if (problems.length) failed++;
        try {
          tidy();
        } catch {
          // Archived already: the picture of that.
        }
        console.log(`${file}: ${problems.length ? `FAIL ${J(problems)}` : "ok"}`);
      }
    }
  } finally {
    await app.close();
    writeFileSync(join(out, `${device.name}.json`), J(manifest));
  }
}

/** One snippet saved on a desktop, in the list there and on a phone of the member's: two browser contexts on one hub. */
async function pair() {
  const app = await openApp({ width: 1440, height: 900, hover: true });
  try {
    const run = (name, args) => cmd(app.hub, name, args);
    const madeId = (got) => got?.result?.output?.row?.id ?? got?.output?.row?.id;
    const project = madeId(run("project.create", { name: "Storefront" }));
    const thread = madeId(run("thread.create", { title: "Release notes", project, harness: "claude-code", model: "Opus 5.6" }));
    run("snippet.save", { project, title: "Bug report", slug: "bug", body: "Steps:\n1. {{cursor}}\nExpected:\nActual:" });
    run("snippet.save", { project, title: "Review ask", slug: "review", body: "Please review base..head with receipts." });
    const { browserContextId } = await app.cdp("Target.createBrowserContext", {});
    const { targetId } = await app.cdp("Target.createTarget", { url: "about:blank", browserContextId });
    const { sessionId } = await app.cdp("Target.attachToTarget", { targetId, flatten: true });
    const p = (method, params = {}) => app.cdp(method, params, sessionId);
    const phoneRun = (expression) => evalInSession(app.cdp, sessionId, expression);
    const phone = {
      run: phoneRun,
      send: p,
      async until(expression, ms = 15_000) {
        const end = Date.now() + ms;
        for (;;) {
          const v = await phoneRun(expression).catch(() => null);
          if (v) return v;
          if (Date.now() > end) throw new Error(`not in time: ${expression}`);
          await sleep(50);
        }
      },
      shot: async (path) => writeFileSync(path, Buffer.from((await p("Page.captureScreenshot", { format: "png" })).data, "base64")),
    };
    await p("Page.enable");
    await p("Emulation.setDeviceMetricsOverride", { width: 390, height: 844, deviceScaleFactor: 2, mobile: true });
    await p("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 5 });
    await p("Page.addScriptToEvaluateOnNewDocument", { source: "globalThis.__PILL_TEST__ = true;" });
    await p("Page.navigate", { url: `http://127.0.0.1:${app.port}/` });
    await app.send("Emulation.setDeviceMetricsOverride", { width: 1440, height: 900, deviceScaleFactor: 2, mobile: false });
    const list = async (d, to = ".snp-row") => {
      await d.until("typeof __pill !== 'undefined' && !!document.querySelector('.col') && __pill.the().status.caughtUp === true", 60_000);
      await d.run(`(__pill.go({ project: ${J(project)}, screen: { kind: 'thread', id: ${J(thread)} } }), true)`);
      await d.until(`!!document.querySelector('#msg') && (__pill.the().status.features ?? []).includes('feat:synced_snippets')`, 30_000);
      await sleep(400);
      await d.run(`(document.querySelector('#msg').focus(), true)`);
      await d.send("Input.insertText", { text: "/manage" });
      await d.until(`!!document.querySelector('[data-slot=trigger-menu-content][data-open].slp [role=option]:not([hidden])')`, 10_000);
      for (const type of ["rawKeyDown", "keyUp"]) await d.send("Input.dispatchKeyEvent", { type, key: "Enter", code: "Enter", windowsVirtualKeyCode: 13, nativeVirtualKeyCode: 13 });
      await d.until(`!!document.querySelector('.snp-sheet ${to}')`, 10_000);
    };
    await list(phone);
    await list(app);
    // Saved on the desktop: on the phone, its list open all along.
    await app.run(`(document.querySelector('.snp-sheet .snp-new').click(), true)`);
    await app.until(`!!document.querySelector('.snp-sheet .snp-b')`, 10_000);
    const fill = (sel, value) => app.run(`(() => { const i = document.querySelector(${J(sel)}); i.focus(); Object.getOwnPropertyDescriptor(Object.getPrototypeOf(i), 'value').set.call(i, ${J(value)}); i.dispatchEvent(new InputEvent('input', { bubbles: true })); return true; })()`);
    await fill(".snp-sheet .snp-title input", "Release checklist");
    await fill(".snp-sheet .snp-slugf input", SLUG);
    await fill(".snp-sheet .snp-b", BODY);
    await app.run(`(document.querySelector('.snp-sheet .snp-save').click(), true)`);
    const seen = `[...document.querySelectorAll('.snp-sheet .snp-t')].map((e) => e.textContent).join() === 'Bug report,Review ask,Release checklist'`;
    await app.until(seen, 10_000);
    await phone.until(seen, 10_000);
    for (const mode of MODES)
      for (const [name, d] of [["desktop", app], ["phone", phone]]) {
        await d.run(`(localStorage.setItem("pill.theme", ${J(mode)}), true)`);
        await d.send("Page.reload", {});
        await sleep(500);
        await list(d);
        await d.until(seen, 10_000);
        await sleep(600);
        await d.shot(join(out, `pair-${mode}-${name}.png`));
        console.log(`pair-${mode}-${name}: ok`);
      }
  } finally {
    await app.close();
  }
}
if (wanted(3, "pair"))
  await pair().catch((e) => {
    failed++;
    console.log(`pair: FAIL ${String(e?.stack ?? e).slice(0, 900)}`);
  });
if (failed) process.exitCode = 1;
