// What comes to the Inbox is named by its ID: Copy ID on an ask and a notice, wherever each is read (its own screen, its
// card in a thread, its sheet, a row's right click), and that ID pasted in the composer made a chip, which goes with the
// message as a reference, opens what it names and shows its card. Nothing offers Discuss. A plain notice has no Delivered
// and no Start thread; one that delivers a file keeps both. On a hub from before `notice_ref`, a notice's ID stays the
// words it is and no message names one. The pure parts first, then the app against a real hub: a mouse at 1440, a finger
// at 834 and 390. `PILL_SHOTS=<dir>` keeps a picture of each surface, in Dark and in Light.

import { test } from "node:test";
import assert from "node:assert/strict";
import { mkdirSync, readFileSync, statSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { load, loadMany } from "./ts.mjs";

const here = dirname(fileURLToPath(import.meta.url));
const SRC = resolve(here, "../src");
const read = (p) => readFileSync(join(SRC, p), "utf8");
const J = JSON.stringify;
const step = (what) => console.log(`step: ${what}`);
const ASK = "ask_01ARZ3NDEKTSV4RRFFQ69G5FAV";
const NTC = "ntc_01ARZ3NDEKTSV4RRFFQ69G5FAW";
const THR = "thr_01ARZ3NDEKTSV4RRFFQ69G5FAX";

// ------------------------------------------------------------------ the pure parts

test("a notice's ID is an entity's, as an ask's is; in backticks or a fence both stay words", async () => {
  const [I, M] = await loadMany(["attach/entityIds", "thread/composerModel"]);
  assert.equal(I.kindOfId(NTC), "notice");
  assert.equal(I.kindOfId(ASK), "ask");
  assert.ok(M.REF_KINDS.includes("notice"));
  const words = [`See ${ASK} and ${NTC}, not \`${NTC}\` nor\n\`\`\`\n${ASK}\n\`\`\``];
  const span = { start: 0, end: words[0].length };
  assert.deepEqual(M.pastedIds(words, span).map((f) => f.id), [ASK, NTC]);
  const known = new Map([[ASK, { kind: "ask", id: ASK, title: "Ship it?" }], [NTC, { kind: "notice", id: NTC, title: "Shipped" }]]);
  const { content, made } = M.pasteReplacement(words, span, known);
  assert.equal(made, 2);
  assert.deepEqual(content.filter((c) => typeof c !== "string").map((c) => [c.data.kind, c.label]), [["ask", "Ship it?"], ["notice", "Shipped"]]);
  const sent = M.serialize(content);
  assert.ok(sent.text.startsWith(`See [[pill:ref:ask:${ASK}]] and [[pill:ref:notice:${NTC}]], not \`${NTC}\``), sent.text);
  assert.deepEqual(sent.refs, [{ kind: "ask", id: ASK }, { kind: "notice", id: NTC }]);
});

test("a hub from before `notice_ref` is sent a notice's ID as words, never a reference to it", async () => {
  const [R, F] = await loadMany(["attach/noticeRef", "attach/format"]);
  const refs = [{ kind: "ask", id: ASK }, { kind: "notice", id: NTC }];
  const text = `See [[pill:ref:ask:${ASK}]] and [[pill:ref:notice:${NTC}]].`;
  const args = (words, listed = [], inline = { refs }) => F.sendArgs(THR, words, [], listed, false, [], inline);
  assert.equal(R.noticeRefOffered(), false, "until the hub said so, it does not");
  assert.equal(args(text).text, `See [[pill:ref:ask:${ASK}]] and ${NTC}.`, "the ask's chip as it was, the notice's its ID");
  assert.deepEqual(args(text).refs, [{ kind: "ask", id: ASK }]);
  // Listed under the words, it is said after them, once.
  const listed = args("Look", [{ kind: "notice", id: NTC, title: "Shipped" }], {});
  assert.deepEqual([listed.text, listed.refs], [`Look\n${NTC}`, []]);
  // Written by hand in small letters, it is the same chip.
  assert.equal(args(text.toLowerCase()).text, `see [[pill:ref:ask:${ASK.toLowerCase()}]] and ${NTC}.`);
  R.noticeRefOfferedBy(() => true);
  assert.equal(args(text).text, text);
  assert.deepEqual(args(text).refs, refs);
});

test("a notice on the device resolves at once by its first line; never on a hub that takes no reference to one", async () => {
  const rows = { [`notice:${NTC}`]: { id: NTC, text: "## **Shipped** [v2](https://example.com)\n\nAll green.", project: "prj_1" } };
  const reads = [];
  globalThis.__cidRead = async (name, args) => (reads.push(args.ids), { entities: {} });
  globalThis.__cidThe = () => ({ row: (kind, id) => rows[`${kind}:${id}`] ?? null });
  const gone = [];
  globalThis.__cidGo = (...a) => gone.push(a);
  const [E, R] = await loadMany(["attach/entities", "attach/noticeRef"], {
    "solid-js": "const createSignal = (v) => { let x = v; return [() => x, (n) => { x = n; }]; };",
    "../route": "const go = (...a) => globalThis.__cidGo(...a), onLeave = () => () => {}, place = () => ({ project: null }), taskPlace = () => null;",
    "../sync": "const read = (...a) => globalThis.__cidRead(...a), the = () => globalThis.__cidThe();",
    "./userText": "const setTitles = () => {};",
  });
  assert.equal((await E.resolveIds([NTC])).get(NTC), undefined, "an older hub: no chip");
  assert.equal(E.entityOf(NTC), null);
  assert.deepEqual(reads, [], "and nothing asked of it");
  let takes = true;
  R.noticeRefOfferedBy(() => takes);
  const got = (await E.resolveIds([NTC])).get(NTC);
  assert.deepEqual([got.kind, got.title, got.project, got.state], ["notice", "Shipped v2", "prj_1", "active"]);
  assert.equal(reads.length, 0, "from the device, asking nothing");
  assert.equal(E.entityOfRow("notice", { id: NTC, text: "", past: true }).title, "Notice");
  assert.equal(E.entityOfRow("notice", { id: NTC, text: "", past: true }).state, "dismissed");
  assert.notEqual(E.entityIcon("notice"), "i-bubble", "an icon of its own");
  assert.ok(read("design/sprite.svg").includes(`id="${E.entityIcon("notice")}"`), "one the sprite has");
  await E.openEntity("notice", NTC);
  assert.deepEqual(gone.map((a) => a[0]), [{ project: "prj_1", screen: { kind: "needs", notice: NTC } }]);
  // One that names no project opens where the Inbox files it: its thread's, who posted it first, else what it is about.
  const HOME = "thr_01ARZ3NDEKTSV4RRFFQ69G5FAY";
  rows[`thread:${THR}`] = { id: THR, project: "prj_2" };
  rows[`thread:${HOME}`] = { id: HOME, project: null };
  for (const [from, thread, project] of [
    [{ kind: "hub" }, THR, "prj_2"],
    [{ kind: "thread", thread: THR }, HOME, "prj_2"],
    [{ kind: "thread", thread: HOME }, THR, null],
    [{ kind: "member", member: "mem_1" }, undefined, null],
  ]) {
    rows[`notice:${NTC}`] = { id: NTC, text: "Shipped", from, thread };
    await E.openEntity("notice", NTC);
    assert.deepEqual(gone.at(-1)[0], { project, screen: { kind: "needs", notice: NTC } }, J({ from, thread }));
  }
  // Another hub on the line, one that takes none: what was kept of it is drawn no more.
  takes = false;
  assert.equal(E.entityOf(NTC), null);
});

test("the hello says `notice_ref`, the word the app reads the welcome for, and the hub's own", async () => {
  const said = /export const NOTICE_REF = "([^"]+)";/.exec(readFileSync(resolve(here, "../../sync/src/frames.ts"), "utf8"))?.[1];
  assert.equal(said, "notice_ref");
  assert.match(readFileSync(resolve(here, "../../sync/src/frames.ts"), "utf8"), /export const FEATURES[^\n]*\bNOTICE_REF\b/, "said in the hello: a hub welcomes with what both sides say");
  assert.match(read("features.ts"), new RegExp(`NOTICE_REF_FEATURE = "${said}"`));
  assert.match(readFileSync(resolve(here, "../../../crates/proto/src/client.rs"), "utf8"), new RegExp(`NOTICE_REF_FEATURE: &str = "${said}"`));
});

test("a notice's card says when it is past, and nothing while it is not, as its page does", async () => {
  const M = await load("attach/entityMeta");
  assert.equal(M.noticeStateLabel("active"), "");
  assert.equal(M.noticeStateLabel("dismissed"), "Dismissed");
  assert.equal(M.KIND_LABEL.notice, "Notice");
});

test("nothing in the Inbox offers Discuss", () => {
  for (const p of ["asks/AskView.tsx", "asks/AskCard.tsx", "asks/NoticeView.tsx", "asks/NoticeDetailSheet.tsx", "asks/DismissAsk.tsx"]) {
    const code = read(p).replace(/\/\*[\s\S]*?\*\//g, "").replace(/(^|[^:\\])\/\/.*$/gm, "$1");
    assert.doesNotMatch(code, />\s*Discuss\s*</, p);
    assert.doesNotMatch(code, /\bdiscuss\(/, p);
  }
  assert.doesNotMatch(read("route.ts"), /export function discuss\(|setAttached/);
  assert.match(read("route.ts"), /export function discussBrief\(/, "a brief still opens a discussion");
});

// ------------------------------------------------------------------ the app

const HUB = resolve(here, "../../../target/release/pill-hub");
const canDrive =
  !!process.env.CHROME &&
  (() => {
    try {
      return statSync(HUB).isFile();
    } catch {
      return false;
    }
  })();
const SHOTS = process.env.PILL_SHOTS || "";
if (SHOTS) mkdirSync(SHOTS, { recursive: true });
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const COPIED = "window.__copied.slice()";
const CLIP = `(() => { window.__copied = []; Object.defineProperty(navigator, 'clipboard', { configurable: true, value: { writeText: async (t) => void window.__copied.push(t) } }); return true; })()`;
/** Every button shown under `root`, by its words, else its label. */
const buttons = (root) => `[...(${root}?.querySelectorAll('button') ?? [])].filter((b) => b.getClientRects().length).map((b) => b.textContent.trim() || b.getAttribute('aria-label'))`;
/** Under a finger: each control's own press, its box or the reach drawn round it, 44 both ways, and the one thing hit. */
const reach = (sel) => `[...document.querySelectorAll(${J(sel)})].filter((b) => b.getClientRects().length).map((b) => {
  const r = b.getBoundingClientRect(), on = (x, y) => { const e = document.elementFromPoint(x, y); return !!e && b.contains(e); };
  const top = document.elementFromPoint(r.left + r.width / 2, r.top + r.height / 2);
  // What a finger reaches: how far a press from its middle still lands on it, whatever its styles say (a scroller clips).
  const cx = r.left + r.width / 2, cy = r.top + r.height / 2, far = (dx, dy) => { let n = 0; while (n < 60 && on(cx + dx * (n + 1), cy + dy * (n + 1))) n++; return n; };
  return { what: b.getAttribute('aria-label') || b.textContent.trim(), w: far(-1, 0) + far(1, 0) + 1, h: far(0, -1) + far(0, 1) + 1, hit: on(r.left + r.width / 2, r.top + r.height / 2), under: top && !b.contains(top) ? (top.closest('.u-toast-item') ? 'a toast' : String(top.className)) : null };
})`;
/** What is seen past the window sideways: a title of one line, cut with an ellipsis inside it, holds words longer than its box. */
const wide = `((cut) => [...document.querySelectorAll('.akv *, .u-sheet *, .th article.ask *')].filter((e) => { const r = e.getBoundingClientRect(); return r.width && r.right > innerWidth + 0.5 && !e.closest('pre, .run') && !cut(e); }).map((e) => e.tagName + '.' + e.className).slice(0, 5))((e) => { for (let p = e.parentElement; p; p = p.parentElement) if (getComputedStyle(p).textOverflow === 'ellipsis' && getComputedStyle(p).overflowX === 'hidden' && p.getBoundingClientRect().right <= innerWidth + 0.5) return true; return false; })`;

const DEVICES = [
  { name: "desktop", width: 1440, height: 900, touch: false },
  { name: "tablet", width: 834, height: 1194, touch: true },
  { name: "phone", width: 390, height: 844, touch: true },
];

for (const d of DEVICES)
  test(`${d.name}: Copy ID, Open thread and no Discuss on asks and notices; their IDs pasted make chips that send, open and preview`, { skip: canDrive ? false : "needs CHROME and a built pill-hub", timeout: 300_000 }, async (t) => {
    const { openApp } = await import("./browser.mjs");
    const { cmd, rows, seedDeliverables } = await import("./deliverables-seed.mjs");
    const { CHIPS_ASK } = await import("../demo/seed.mjs");
    const app = await openApp({ width: d.width, height: d.height, hover: !d.touch, signal: t.signal });
    await app.listen();
    const idIn = (out, prefix) => J(out).match(new RegExp(`${prefix}_[0-9A-HJKMNP-TV-Z]{26}`))?.[0];
    try {
      const w = seedDeliverables(app.hub, { plain: true });
      const { project, thread } = w;
      assert.ok(w.notice && project && thread, "a notice that delivers a file");
      const post = (text) => idIn(cmd(app.hub, "notice.post", { text, project, thread }, thread), "ntc");
      const plain = post("## Nightly sweep **finished**\n\nEvery check passed; the report is in the project wiki. Nothing needs you.");
      const past = post("Old notice, since dismissed");
      cmd(app.hub, "notice.dismiss", { notice: past });
      const raise = (title) => {
        cmd(app.hub, "ask.raise", { thread, title, context: "The release is ready. Shipping publishes it to production.", blocking: false, parts: [{ id: "go", kind: "approve", action: "Ship the release", does: "Publishes it.", where: "production", undo: "Roll back." }] }, thread);
        return rows(app.hub, "ask").find((a) => a.title === title)?.id;
      };
      const open = raise("Ship the harbour release?");
      const closed = raise("Rename the staging bucket?");
      cmd(app.hub, "ask.withdraw", { ask: closed, note: "Not now" });
      assert.ok(plain && past && open && closed, J({ plain, past, open, closed }));

      // Two more named in a message of another thread: one past, one that delivers a file.
      const told = d.touch ? null : idIn(cmd(app.hub, "thread.create", { project, title: "Release notes", harness: "claude-code" }), "thr");
      if (told) cmd(app.hub, "thread.send_attached", { thread: told, text: `[[pill:ref:notice:${w.notice}]] replaces [[pill:ref:notice:${past}]]` });

      const device = async (theme) => {
        if (d.touch) await app.send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 5 });
        await app.run(`(localStorage.setItem("pill.theme", ${J(theme)}), true)`);
        await app.send("Page.reload", { ignoreCache: false });
        await sleep(500);
        await app.until("typeof __pill !== 'undefined' && __pill.the().hasFeature('notice_ref')", 30_000);
        await app.run(CLIP);
      };
      const go = (project, screen) => app.run(`(__pill.go(${J({ project, screen })}), true)`);
      const shot = async (name, theme) => {
        if (!SHOTS) return;
        await sleep(350);
        await app.until(`!document.querySelector('.u-toast-item')`, 6_000).catch(() => {});
        await app.shot(join(SHOTS, `${name}-${d.name}-${theme}.png`));
      };
      /** The mouse off everything: left where it last pressed, it may rest on a message's tray or a chip and draw over it. */
      const away = () => (d.touch ? null : app.send("Input.dispatchMouseEvent", { type: "mouseMoved", x: 4, y: 4 }));
      /** A chip's name against its line's own baseline: a mark of no size in each, on the same line, taken out again. */
      const onLine = async (what, chip) => {
        const base = await app.run(`(() => { const c = ${chip}; const mark = () => { const s = document.createElement('span'); s.style.cssText = 'display:inline-block;width:0;height:0;vertical-align:baseline'; return s; }; const own = mark(), out = mark(); c.querySelector('.echt').prepend(own); c.after(out); const r = c.getBoundingClientRect(); let line = out.getBoundingClientRect().bottom; if (line < r.top || line > r.bottom) { c.before(out); line = out.getBoundingClientRect().bottom; } const got = { name: own.getBoundingClientRect().bottom, line, same: line >= r.top && line <= r.bottom, radius: parseFloat(getComputedStyle(c).borderTopLeftRadius), h: r.height }; own.remove(); out.remove(); return got; })()`);
        console.log(`  ${what}: its name and its line ${J(base)}`);
        assert.ok(base.same && base.radius >= base.h / 2, `${what}: a capsule on its line: ${J(base)}`);
        near(base.name, base.line, 0.5, `${what}: its name on the text's baseline`);
        return base;
      };
      const fits = async (what, sel) => {
        assert.deepEqual(await app.run(wide), [], `${what}: nothing past the window`);
        if (!d.touch) return;
        // A copy's own toast may stand over the head for its few seconds (test/toast-touch-browser.test.mjs): not the layout's.
        await app.until(`!document.querySelector('.u-toast-item')`, 30_000).catch(async (e) => {
          throw new Error(`${what}: ${e.message}: ${J(await app.run(`[...document.querySelectorAll('.u-toast-item')].map((t) => t.textContent)`))}`);
        });
        for (const b of await app.run(reach(sel))) assert.ok(b.w >= 43 && b.h >= 43 && b.hit, `${what}: a finger's 44, its own: ${J(b)}`);
      };
      /** A press as the device makes one: a finger's tap, else the mouse's click. */
      const press = async (el) => {
        const at = await app.run(`(() => { const r = ${el}.getBoundingClientRect(); return { x: r.left + r.width / 2, y: r.top + r.height / 2 }; })()`);
        if (!d.touch) {
          for (const type of ["mouseMoved", "mousePressed", "mouseReleased"]) await app.send("Input.dispatchMouseEvent", { type, ...at, ...(type === "mouseMoved" ? {} : { button: "left", clickCount: 1 }) });
          return;
        }
        await app.send("Input.dispatchTouchEvent", { type: "touchStart", touchPoints: [{ ...at, id: 1 }] });
        await app.send("Input.dispatchTouchEvent", { type: "touchEnd", touchPoints: [] });
      };
      /** An ask's or a notice's More opened by a press: its lines, and that none is drawn as pressed under a finger. */
      const more = async (id) => {
        await app.until(`!document.querySelector('.u-toast-item')`, 30_000);
        await press(`document.querySelector('.akv-acts :is(.akd-more, .akn-ways button)')`);
        const LINES = `[...document.querySelectorAll('.u-menu-i, .akd-menu .mi')].filter((m) => m.getClientRects().length)`;
        await app.until(`${LINES}.length > 0`, 5_000);
        await sleep(500);
        const lines = await app.run(`${LINES}.map((m) => ({ words: m.querySelector('.u-menu-l').textContent.trim(), icon: m.querySelector('.u-ic use')?.getAttribute('href') ?? null, at: Math.round(m.querySelector('.u-menu-l').getBoundingClientRect().left + parseFloat(getComputedStyle(m.querySelector('.u-menu-l')).paddingLeft)), bg: getComputedStyle(m).backgroundColor }))`);
        const copy = lines.find((l) => l.words === "Copy ID");
        assert.equal(copy?.icon, "#i-copy", J(lines));
        assert.equal(new Set(lines.map((l) => l.at)).size, 1, `one column of labels: ${J(lines)}`);
        if (d.touch) assert.ok(lines.every((l) => /^rgba\(0, 0, 0, 0\)$|transparent/.test(l.bg)), `nothing drawn as pressed: ${J(lines)}`);
        return async () => {
          await app.run(`(window.__copied = [], true)`);
          await press(`${LINES}.find((m) => m.textContent.trim() === 'Copy ID')`);
          await app.until(`${COPIED}.length === 1`, 5_000);
          assert.deepEqual(await app.run(COPIED), [id], "More copies its ID");
          await app.until(`${LINES}.length === 0`, 5_000);
        };
      };
      const near = (got, want, by, what) => assert.ok(Math.abs(got - want) <= by, `${what}: ${got}, not ${want} (within ${by})`);
      /** Where an icon's ink ends on its right: its shape's box and half its stroke, as drawn. */
      const INK = (svg) => `(() => { const s = ${svg}, u = s.querySelector('use'), b = u.getBBox(), m = u.getScreenCTM(); return m.a * (b.x + b.width) + m.e + (m.a * parseFloat(getComputedStyle(s).strokeWidth || '0')) / 2; })()`;
      /** The words of an element as drawn: their box. */
      const WORDS = (el) => `(() => { const r = document.createRange(); r.selectNodeContents(${el}); const b = r.getBoundingClientRect(); return { l: b.left, r: b.right, t: b.top, b: b.bottom, mid: (b.top + b.bottom) / 2 }; })()`;
      /** The strongest contrast an icon is drawn with against what it stands on, read from the pixels. */
      const drawnContrast = async (sel) => {
        const r = await app.run(`(() => { const r = document.querySelector(${J(sel)}).getBoundingClientRect(); return { x: r.left, y: r.top, width: r.width, height: r.height }; })()`);
        const png = (await app.send("Page.captureScreenshot", { format: "png", clip: { ...r, scale: 1 } })).data;
        return app.run(`(async () => { const i = new Image(); i.src = 'data:image/png;base64,${png}'; await i.decode(); const c = document.createElement('canvas'); c.width = i.width; c.height = i.height; const g = c.getContext('2d'); g.drawImage(i, 0, 0); const d = g.getImageData(0, 0, c.width, c.height).data; const lum = (k) => [0, 1, 2].map((n) => d[k + n] / 255).map((v) => (v <= 0.04045 ? v / 12.92 : ((v + 0.055) / 1.055) ** 2.4)).reduce((a, v, n) => a + v * [0.2126, 0.7152, 0.0722][n], 0); const on = lum(0); let most = 1; for (let k = 0; k < d.length; k += 4) { const l = lum(k); most = Math.max(most, (Math.max(l, on) + 0.05) / (Math.min(l, on) + 0.05)); } return Math.round(most * 100) / 100; })()`);
      };
      const copies = async (sel, id, words) => {
        await app.run(`(window.__copied = [], document.querySelector(${J(sel)}).click(), true)`);
        await app.until(`${COPIED}.length === 1`, 5_000);
        assert.deepEqual(await app.run(COPIED), [id], `${sel} copies its own ID`);
        await app.until(`[...document.querySelectorAll('.u-toast-item')].some((t) => t.textContent.includes(${J(words)}))`, 3_000);
      };

      for (const theme of ["dark", "light"]) {
        await device(theme);
        const first = theme === "dark";

        step(`${d.name} ${theme}: an open ask, then a closed one`);
        const ASKV = (id) => `document.querySelector('.akv[data-ask="${id}"], .main.akv')`;
        for (const [id, state] of [[open, "open"], [closed, "closed"]]) {
          await go(project, { kind: "needs", ask: id });
          await app.until(`location.hash.includes(${J(id)}) && !!document.querySelector('.akv-acts .cpi') && !!document.querySelector('.akv-acts .ask-src')`, 20_000);
          const said = await app.run(buttons(`${ASKV(id)}.querySelector('.akv-acts')`));
          assert.ok(!said.includes("Discuss"), J(said));
          // A phone's bar has one: in More where there is a More, else in the bar.
          if (d.name === "phone" && state === "open") assert.deepEqual(said, ["Open thread", "More"]);
          // An open ask has its Snooze between them, however it was opened (S opens its menu); a closed one has none.
          else assert.deepEqual(said.slice(said.indexOf("Open thread"), said.indexOf("Copy ask ID") + 1), state === "open" ? ["Open thread", "Snooze", "Copy ask ID"] : ["Open thread", "Copy ask ID"], `Copy ID after Open thread and Snooze: ${J(said)}`);
          await fits(`${state} ask`, ".akv-acts :is(.ask-src, .cpi, .akd-more)");
          await shot(`ask-${state}`, theme);
          if (state === "open") {
            const drawn = await drawnContrast(".akv-acts .akd-more");
            console.log(`  ${d.name} ${theme}: More drawn at ${drawn}:1`);
            assert.ok(drawn >= 3, `More is seen: ${drawn}:1`);
            const copy = await more(id);
            await shot("ask-more", theme);
            await copy();
          }
          if (first && !(d.name === "phone" && state === "open")) await copies(".akv-acts .cpi", id, "Ask ID copied");
        }

        step(`${d.name} ${theme}: the ask's card in its thread`);
        await go(project, { kind: "thread", id: thread });
        const card = `[...document.querySelectorAll('.th article.ask')].find((a) => a.getAttribute('aria-label') === 'Ship the harbour release?')`;
        await app.until(`!!(${card})?.querySelector('.ask-copy')`, 20_000);
        // The thread may hold other asks' cards: this one's button, named for the presses below.
        await app.run(`(() => { const c = ${card}; c.setAttribute('data-test-card', ''); c.scrollIntoView({ block: 'center' }); return true; })()`);
        await sleep(300);
        const inCard = await app.run(buttons(`(${card})`));
        assert.ok(!inCard.includes("Discuss") && inCard.includes("Copy ask ID"), J(inCard));
        await fits("the ask's card", "[data-test-card] .ask-copy");
        await away();
        await shot("ask-card", theme);
        const head = await app.run(`(() => { const c = document.querySelector('[data-test-card]'); return { ink: ${INK("c.querySelector('.ask-copy svg')")}, end: ${WORDS("[...c.querySelectorAll('button')].find((b) => b.textContent.trim() === 'Dismiss')")}.r, title: ${WORDS("c.querySelector('h3 > *')")}.mid, from: ${WORDS("c.querySelector('.ask-from .akp-n')")}.mid, drawn: c.querySelectorAll('.ask-end .hx svg').length, kind: c.querySelector('.ask-end .hx .sr')?.textContent }; })()`);
        console.log(`  ${d.name} ${theme}: the card's head ${J(head)}`);
        near(head.ink, head.end, 1, "Copy ID ends where Dismiss does");
        near(head.from - head.title, 22, 1, "the origin under the title, on every device");
        assert.deepEqual([head.drawn, head.kind], [0, "Approval"], "its kind said, never drawn");
        if (first) await copies("[data-test-card] .ask-copy", open, "Ask ID copied");

        step(`${d.name} ${theme}: a plain notice on its own screen, past and active`);
        for (const [id, name] of [[past, "past"], [plain, "plain"]]) {
          await go(project, { kind: "needs", notice: id });
          await app.until(`document.querySelector('.akn-focus')?.dataset.notice === ${J(id)} && !!document.querySelector('.akv-acts .cpi')`, 20_000);
          await sleep(600);
          const chips = await app.run(`[...document.querySelectorAll('.akn-h .akn-chip')].map((c) => c.textContent)`);
          assert.deepEqual(chips, name === "past" ? ["Dismissed"] : [], "never Delivered: it delivers nothing");
          const foot = await app.run(buttons(`document.querySelector('.akn-foot')`));
          assert.deepEqual(foot, name === "past" ? ["Comment"] : ["Speak", "Dismiss"], "no Start thread");
          assert.equal(await app.run(`!!document.querySelector('.akn-foot .nc-line textarea')`), name !== "past", "a reply line, but on a past one");
          assert.equal(await app.run(`[...document.querySelectorAll('.akn-focus .akv-acts .ask-src')].filter((b) => b.getClientRects().length && b.textContent.trim() === 'Open thread').length`), 1, "one Open thread, in view");
          assert.ok(await app.run(`!!document.querySelector('.akn-focus .akv-m .akv-from a.ask-from-l')?.textContent.trim()`), "the thread it came from, named under the title");
          await fits(`${name} notice`, ".akv-acts button, .akn-foot button");
          await shot(`notice-${name}`, theme);
        }
        // Copied: the tick and the toast.
        await copies(".akv-acts .cpi", plain, "Notice ID copied");
        assert.equal(await app.run(`document.querySelector('.akv-acts .cpi use').getAttribute('href')`), "#i-check");
        if (SHOTS) {
          await sleep(300);
          await app.shot(join(SHOTS, `notice-copied-${d.name}-${theme}.png`));
        }
        if (first) {
          await app.run(`(document.querySelector('.akn-focus .akv-acts .ask-src').click(), true)`);
          await app.until(`location.hash.includes(${J(thread)})`, 10_000);
        }

        step(`${d.name} ${theme}: a notice that delivers a file keeps Delivered and Start thread`);
        await go(project, { kind: "needs", notice: w.notice });
        await app.until(`document.querySelector('.akn-focus')?.dataset.notice === ${J(w.notice)} && !!document.querySelector('.akn-focus .dlv')`, 30_000);
        assert.deepEqual(await app.run(`[...document.querySelectorAll('.akn-h .akn-chip')].map((c) => c.textContent)`), ["Delivered"]);
        assert.ok((await app.run(buttons(`document.querySelector('.akn-foot')`))).includes("Start new thread"));
        await fits("a delivering notice", ".akv-acts button, .akn-foot button");
        await shot("notice-delivers", theme);
        {
          const inBar = await app.run(buttons(`document.querySelector('.akn-focus .akv-acts')`));
          assert.equal(inBar.includes("Copy notice ID"), d.name !== "phone", `one Copy ID on a phone, in More: ${J(inBar)}`);
          await (await more(w.notice))();
        }

        step(`${d.name} ${theme}: the Inbox: a row's right click, and a plain notice as it opens there`);
        await go(project, { kind: "needs" });
        if (d.name === "phone") {
          await app.until(`[...document.querySelectorAll('.mbi [role=tab], .mbi button')].some((b) => /^Notices/.test(b.textContent.trim()))`, 20_000);
          await app.run(`([...document.querySelectorAll('.mbi [role=tab], .mbi button')].find((b) => /^Notices/.test(b.textContent.trim())).click(), true)`);
        }
        const row = `document.querySelector('[data-notice="${plain}"]:is(.akno-face, .mbi-face)')`;
        await app.until(`!!${row}`, 20_000);
        await app.run(`(${row}.scrollIntoView({ block: 'center' }), true)`);
        if (first && !d.touch) {
          await app.run(`(() => { const r = ${row}.getBoundingClientRect(); ${row}.dispatchEvent(new MouseEvent('contextmenu', { bubbles: true, cancelable: true, button: 2, clientX: r.left + 30, clientY: r.top + 10 })); return true; })()`);
          const item = `[...document.querySelectorAll('.cxm [role=menuitem]')].find((m) => m.textContent.trim() === 'Copy ID')`;
          await app.until(`!!${item}`, 5_000);
          await app.run(`(window.__copied = [], ${item}.click(), true)`);
          await app.until(`${COPIED}.length === 1`, 5_000);
          assert.deepEqual(await app.run(COPIED), [plain]);
        }
        await app.run(`(${row}.click(), true)`);
        const SHEET = `document.querySelector('.u-sheet.mbi-sheet')`;
        await app.until(`!!${SHEET} || document.querySelector('.akn-focus')?.dataset.notice === ${J(plain)}`, 15_000);
        await sleep(600);
        if (await app.run(`!!${SHEET}`)) {
          const said = await app.run(buttons(SHEET));
          for (const want of ["Copy notice ID", "Open thread", "Speak", "Dismiss"]) assert.ok(said.includes(want), `${want}: ${J(said)}`);
          await fits("the notice's sheet", ".u-sheet.mbi-sheet :is(.mbi-cp, .u-sheet-f button)");
          await shot("notice-sheet", theme);
          const mids = await app.run(`['.mbi-cp svg', '.u-sheet-h button:last-of-type svg'].map((sel) => { const r = document.querySelector('.u-sheet.mbi-sheet ' + sel).getBoundingClientRect(); return r.left + r.width / 2; })`);
          console.log(`  ${d.name} ${theme}: Copy ID and Close ${J(mids)}`);
          near(mids[0], mids[1], 1, "Copy ID stands under Close");
          if (first) await copies(".u-sheet.mbi-sheet .mbi-cp", plain, "Notice ID copied");
        } else {
          assert.equal(d.name, "desktop", "a finger's Inbox opens the sheet");
          await shot("notice-split", theme);
          // Non-blocking starts folded beside Blocking, and shows its first few: opened to the ask's row.
          const rowOf = `document.querySelector('.main.akn li[data-ask-id="${open}"] > .ar')`;
          await app.until(`(() => { if (${rowOf}) return true; (document.querySelector('.main.akn .gp[data-group=open] h2 .fw[aria-expanded=false]') ?? document.querySelector('.main.akn .gp[data-group=open] .sa'))?.click(); return false; })()`, 15_000);
          await app.run(`(${rowOf}.click(), true)`);
          await app.until(`!!document.querySelector('.main.akv[data-ask="${open}"] .akv-acts .akv-sz')`, 15_000);
          await sleep(600);
          await shot("ask-split", theme);
        }

        step(`${d.name} ${theme}: both IDs pasted in the composer make chips; in backticks, words`);
        await go(project, { kind: "thread", id: thread });
        await app.until(`!!document.querySelector('.th #msg')`, 20_000);
        const chips = `[...document.querySelectorAll('.th #msg .ich[data-token-type=ref]')]`;
        const paste = (text) => app.run(`(() => { const t = document.querySelector('.th #msg'); t.focus(); const c = new DataTransfer(); c.setData('text/plain', ${J(text)}); t.dispatchEvent(new ClipboardEvent('paste', { clipboardData: c, bubbles: true, cancelable: true })); return true; })()`);
        await paste(`About ${open} and ${plain}, never \`${plain}\``);
        await app.until(`${chips}.length === 2`, 10_000);
        assert.ok((await app.run(`document.querySelector('.th #msg').textContent`)).includes(`\`${plain}\``), "in backticks it stays words");
        for (const [key, code, vk, modifiers] of [["a", "KeyA", 65, 2], ["Backspace", "Backspace", 8, 0]])
          for (const type of ["keyDown", "keyUp"]) await app.send("Input.dispatchKeyEvent", { type, key, code, windowsVirtualKeyCode: vk, modifiers, ...(modifiers && type === "keyDown" ? { commands: ["selectAll"] } : {}) });
        await app.until(`${chips}.length === 0 && !document.querySelector('.th #msg').textContent.trim()`, 5_000);
        await paste(`Is ${open} still waiting on ${plain}?`);
        await app.until(`${chips}.length === 2`, 10_000);
        const labels = await app.run(`${chips}.map((c) => c.textContent.trim())`);
        assert.ok(labels[0].includes("Ship the harbour release?") && labels[1].includes("Nightly sweep finished"), J(labels));
        await away();
        await shot("composer-chips", theme);

        step(`${d.name} ${theme}: sent, the message draws both chips, and a press opens the notice`);
        await app.run(`(document.querySelector('.th .comp').requestSubmit(), true)`);
        const sentChip = `[...document.querySelectorAll('.th .me .ech[data-entity="${plain}"]')].at(-1)`;
        await app.until(`!!${sentChip}`, 15_000);
        const kept = rows(app.hub, "thread").find((t) => t.id === thread);
        assert.ok(kept, "the thread");
        // Once the reply is written: while it is, the thread follows it, or it moves the message under the mouse, and a card
        // closes as its chip moves.
        const replied = async (id) => {
          for (const end = Date.now() + 60_000; Date.now() < end && ["running", "queued"].includes(rows(app.hub, "thread").find((t) => t.id === id)?.state); ) await sleep(500); // reply done
          await sleep(500);
        };
        if (SHOTS || !d.touch) await replied(thread);
        await away();
        await app.run(`(${sentChip}.scrollIntoView({ block: 'center' }), true)`);
        await shot("sent-chips", theme);
        const sentLine = await onLine(`${d.name} ${theme}: a sent chip`, sentChip);
        // Resting on a sent chip shows its card (a chip still in the composer has none, of any kind).
        if (!d.touch) {
          // What could close a card, noted as it happens: where the chip stood at a scroll, what took the focus, a blur.
          await app.run(`(() => { if (window.__shut) return true; window.__shut = []; const say = (what) => { const h = window.__hovered; if (!h || window.__shut.length > 40) return; const b = h.c.getBoundingClientRect(); window.__shut.push([Math.round(performance.now() - h.t), what, Math.round(b.left - h.x), Math.round(b.top - h.y)]); }; document.addEventListener('scroll', () => say('scroll'), { capture: true, passive: true }); document.addEventListener('focusin', (e) => say('focus ' + (e.target.id || e.target.className)), true); document.addEventListener('pointerout', (e) => window.__hovered?.c.contains(e.target) && say('out'), true); window.addEventListener('blur', () => say('blur')); return true; })()`);
          for (const [id, kind, facts, name = kind.toLowerCase(), at_ = thread] of [
            [open, "Ask", ["Ship the harbour release?", "Waiting on you"]],
            [plain, "Notice", ["Nightly sweep finished", "Every check passed", "From", "Sent"]],
            [past, "Notice", ["Old notice, since dismissed", "Dismissed"], "notice-past", told],
            [w.notice, "Notice", ["The Q4 budget is final", "Deliverables"], "notice-delivers", told],
          ]) {
            if (at_ !== thread && !(await app.run(`location.hash.includes(${J(at_)})`))) {
              await replied(at_);
              await go(project, { kind: "thread", id: at_ });
              await app.until(`!!document.querySelector('.th .me .ech[data-entity="${id}"]')`, 20_000);
            }
            const CARD = `document.querySelector('[data-slot="hover-card-content"].ehc')`;
            const LAST = `[...document.querySelectorAll('.th .me .ech[data-entity="${id}"]')].at(-1)`;
            // A sent message is redrawn as the hub's copy lands, and moves while a reply over it is still written: a chip that
            // did either under the mouse closes its card, rightly, and is rested on again. One that stood still must show it.
            // A thread at its end follows the reply, which takes the message out of view: scrolled back to first.
            let said = null;
            for (let tries = 1; said === null; tries++) {
              await app.until(`(() => { const c = ${LAST}; if (!c) return false; const r = c.getBoundingClientRect(), w = window.__rest; if (!c.contains(document.elementFromPoint(r.left + r.width / 2, r.top + r.height / 2))) { c.scrollIntoView({ block: 'center' }); window.__rest = null; return false; } if (!w || w.c !== c || w.x !== r.left || w.y !== r.top) { window.__rest = { c, x: r.left, y: r.top, t: performance.now() }; return false; } return performance.now() - w.t > 700; })()`, 30_000);
              const at = await app.run(`(() => { const c = ${LAST}, r = c.getBoundingClientRect(); window.__hovered = { c, x: r.left, y: r.top, t: performance.now() }; window.__shut = window.__shut ?? []; window.__shut.length = 0; return { x: r.left + r.width / 2, y: r.top + r.height / 2 }; })()`);
              await app.send("Input.dispatchMouseEvent", { type: "mouseMoved", ...at });
              const shown = await app.until(`!!${CARD} && ${CARD}.textContent.includes(${J(facts[0])})`, 4_000).then(() => true, () => false);
              if (shown) await sleep(600);
              const look = await app.run(`(() => { const { c, x, y } = window.__hovered, r = c.getBoundingClientRect(), e = document.elementFromPoint(${at.x}, ${at.y}); return { drawn: c.isConnected, moved: [Math.round(r.left - x), Math.round(r.top - y)], under: String(e?.className ?? null), said: ${CARD}?.innerText ?? null, events: window.__shut.slice(-8) }; })()`);
              if (shown && look.said) said = look.said;
              else {
                console.log(`  ${theme} ${kind}: no card, try ${tries}: ${J({ shown, ...look })}`);
                assert.ok(tries < 5 && (!look.drawn || look.moved.some((n) => n !== 0)), `${theme} ${kind}: a chip that stood still shows its card: ${J({ shown, ...look })}`);
                await app.send("Input.dispatchMouseEvent", { type: "mouseMoved", x: 4, y: 4 });
                await sleep(300);
              }
            }
            assert.ok(!/\b(?:ask|ntc|thr|prj)_/.test(said), `no ID on the card: ${said}`);
            for (const fact of [kind, ...facts]) assert.ok(said.includes(fact), `${fact}: ${said}`);
            assert.ok(!said.includes("Active") && !/\bjust now\b/.test(said), `nothing said of one not past, and a time as its page says it: ${said}`);
            const pic = await app.run(`(() => { const r = ${CARD}.querySelector('.ehp .pic')?.getBoundingClientRect(); return r ? [r.width, r.height] : null; })()`);
            assert.deepEqual(pic, [16, 16], "the project's picture, 16px");
            await shot(`hover-${name}`, theme);
            await app.send("Input.dispatchMouseEvent", { type: "mouseMoved", x: 4, y: 4 });
            await app.until(`!${CARD}`, 5_000).catch(async (e) => {
              const why = await app.run(`(() => { const c = window.__hovered.c; const now = [...document.querySelectorAll('.th .me .ech[data-entity="${id}"]')].at(-1); return { chipStillDrawn: c.isConnected, sameChip: now === c, pending: !!document.querySelector('.th .me[data-pending]'), under: document.elementFromPoint(4, 4)?.className ?? null, card: ${CARD}?.textContent.slice(0, 80) ?? null }; })()`);
              throw new Error(`${theme} ${kind}: its card stays once the mouse has left: ${J(why)}`);
            });
          }
        }
        if (!(await app.run(`location.hash.includes(${J(thread)})`))) {
          await go(project, { kind: "thread", id: thread });
          await app.until(`!!${sentChip}`, 20_000);
        }
        await app.run(`(${sentChip}.click(), true)`);
        await app.until(`location.hash.includes('/inbox/notice/${plain}') && !!document.querySelector('.akn-focus .akv-acts .cpi')`, 15_000);
        await app.run(`(history.back(), true)`);
        await app.until(`location.hash.includes(${J(thread)}) && !!document.querySelector('.th #msg')`, 10_000);

        step(`${d.name} ${theme}: an agent's reply naming both draws the chips a sent message does`);
        const inReply = (id) => `[...document.querySelectorAll('.th .pz-w .ech[data-entity="${id}"]')]`;
        // The first message's reply done, on every device: one sent while the agent works joins that turn, never answered on its own.
        await replied(thread);
        const before = await app.run(`${inReply(plain)}.length`);
        await paste(`${CHIPS_ASK} ${open}, and is ${plain} done?`);
        await app.until(`${chips}.length === 2`, 10_000);
        await app.run(`(document.querySelector('.th .comp').requestSubmit(), true)`);
        await app.until(`${inReply(plain)}.length > ${before} && ${inReply(open)}.length > ${before}`, 60_000);
        await replied(thread);
        await away();
        await app.run(`(${inReply(open)}.at(-1).scrollIntoView({ block: 'center' }), true)`);
        await shot("reply-chips", theme);
        for (const [id, where] of [[open, "P"], [plain, "LI"]]) {
          const chip = `${inReply(id)}.at(-1)`;
          assert.equal(await app.run(`${chip}.closest('p, li').tagName`), where);
          const line = await onLine(`${d.name} ${theme}: a reply's chip in its ${where === "P" ? "paragraph" : "list"}`, chip);
          near(line.h, sentLine.h, 0.5, "as tall as a sent chip");
        }
      }

      const errors = app.said.filter((s) => s.level === "error" && !s.text.startsWith("[network]"));
      assert.deepEqual(errors, [], "no errors on the console");
    } finally {
      await app.close();
    }
  });
