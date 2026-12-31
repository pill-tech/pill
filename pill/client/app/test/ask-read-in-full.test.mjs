// Read it all, and everything else on an ask's card that opens the whole of it, goes to the one full view of an ask: its
// own screen (`AskView`, `#/inbox/<ask>`, `#/p/<project>/inbox/<ask>`). The pane beside the thread and the phone's sheet
// that once drew it again (`.rpg`, `.sheet.lgs`) are gone.
//
// 1. In the source: each way in calls `openAsk` (or `openAskPage`, which does), and nothing of the old view is left.
// 2. In a real browser against a real hub, at 1440 (a mouse), 834 and 390 (a finger): Read it all, the line that names
//    what the ask shows, and "+N" on what it brings each open the ask's screen at its own address, with Back returning
//    to the thread; a page it brings opens there on that page, "Back to the ask" returning to the ask; an answer there
//    never steps on into the Inbox's other asks.
// 3. There too: Back lands on the turn the thread was being read at, unless the ask was left for another screen; words
//    picked in the ask or its page are cited in the thread's message, never those in a field, nor where the thread takes
//    no messages, and the ask waits for a comment on them being spoken; a pop-out window's ask has a trail only over the screen it was opened from.

import { test } from "node:test";
import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { existsSync, readFileSync, readdirSync, statSync } from "node:fs";
import { dirname, join, relative, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { asEnglish } from "./i18n-english.mjs";

const HERE = dirname(fileURLToPath(import.meta.url));
const SRC = resolve(HERE, "../src");
const HUB = resolve(HERE, "../../../target/release/pill-hub");
const J = JSON.stringify;
const src = (p) => asEnglish(readFileSync(resolve(SRC, p), "utf8"));
const step = (what) => console.log(`step: ${what}`);

// ------------------------------------------------------------------ 1. the source

test("every way to read an ask in full from its card opens its own screen", () => {
  const card = src("asks/AskCard.tsx");
  assert.match(card, /<button type="button" class="lk" onClick=\{\(\) => openAsk\(props\.id\)\}>\s*Read it all/, "Read it all");
  assert.match(card, /class="rbk-sum" aria-label=\{`Read it all: \$\{shows\(\)\}`\} onClick=\{\(\) => openAsk\(props\.id\)\}/, "what the ask shows");
  assert.match(card, /onMore=\{\(\) => openAsk\(props\.id\)\}/, "+N on what it brings");
  assert.match(src("asks/askPage.ts"), /openAsk\(ask, \{ taken: \(\) => setAsked\(\{ ask, page \}\) \}\);/, "a page it brings");
  const view = src("asks/AskView.tsx");
  assert.match(view, /\(\) => askedPage\(props\.id\),\s*\(pg\) => \{\s*if \(!pg\) return;\s*setPage\(pg\);\s*tookAskPage\(\);/, "the ask's screen takes the page asked for");
  assert.match(src("asks/PageReview.tsx"), /export function PageView\(/);
});

test("nothing of the old reading pane and sheet is left", () => {
  for (const gone of ["asks/Reading.tsx", "asks/readOrder.ts", "asks/deviceDrafts.ts"]) assert.equal(existsSync(resolve(SRC, gone)), false, gone);
  const files = (dir) => readdirSync(dir).flatMap((n) => ((p) => (statSync(p).isDirectory() ? files(p) : [p]))(join(dir, n)));
  const DEAD = /\.(?:rp-open|rpg|lgs|lgf|lgc|rp-[abcfh])(?![\w-])/;
  for (const f of files(SRC).filter((f) => /\.css$/.test(f))) assert.doesNotMatch(readFileSync(f, "utf8").replace(/\/\*[\s\S]*?\*\//g, ""), DEAD, relative(SRC, f));
  assert.doesNotMatch(src("route.ts"), /\bsetReading\b/);
  assert.doesNotMatch(src("App.tsx"), /rp-open|<Reading\b/);
  // What a page's words and a draft on the ask's own screen still wear stays.
  assert.match(src("design/board9c.css"), /\n\.rp-p\{/);
});

// ------------------------------------------------------------------ 2. in the app

const CELLS = [
  { name: "desktop", width: 1440, height: 900, finger: false },
  { name: "tablet", width: 834, height: 1194, finger: true },
  { name: "phone", width: 390, height: 844, finger: true },
];

for (const d of CELLS) {
  test(`${d.name} ${d.width}x${d.height}: each way in opens the ask's own screen, Back returns to the thread, a page opens there`, { skip: !process.env.CHROME && "CHROME is not set", timeout: 480_000 }, async (t) => {
    const { openApp } = await import("./browser.mjs");
    const app = await openApp({ width: d.width, height: d.height, hover: !d.finger, signal: t.signal });
    await app.listen();
    try {
      if (d.finger) {
        await app.send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 5 });
        await app.send("Emulation.setEmulatedMedia", { features: [{ name: "hover", value: "none" }, { name: "pointer", value: "coarse" }, { name: "any-hover", value: "none" }, { name: "any-pointer", value: "coarse" }] });
      }
      const cmd = (name, args, thread) => {
        try {
          return JSON.parse(execFileSync(HUB, ["cmd", name, J(args), ...(thread ? ["--as-thread-id", thread] : []), "--data", app.hub], { stdio: ["ignore", "pipe", "pipe"] }).toString());
        } catch (e) {
          throw new Error(`${name} refused: ${String(e.stdout ?? "").slice(0, 600)} ${String(e.stderr ?? "").slice(0, 400)}`);
        }
      };
      const rows = (kind) => JSON.parse(execFileSync(HUB, ["get", "rows", J({ kind }), "--data", app.hub]).toString()).result.map((r) => r.row);

      for (const where of ["project", "home"]) {
        const project = where === "project" ? app.world.projects[0] : null;
        const tag = `${d.name} ${where}`;
        const threadTitle = `Launch planning ${tag}`;
        cmd("thread.create", { project, title: threadTitle, harness: "claude-code" });
        const thread = rows("thread").find((t) => t.title === threadTitle)?.id;
        assert.ok(thread, "the thread");
        const PAGE = `Launch brief ${tag}`;
        const page = J(cmd("page.create", { ...(project ? { project } : { thread }), title: PAGE, kind: "markdown", content: "# Launch brief\n\nThree waves, a week apart." })).match(/"(pag_[0-9A-HJKMNP-TV-Z]{26})"/)?.[1];
        assert.ok(page, "the page");
        const title = `Pick the launch week ${tag}`;
        const links = Array.from({ length: 8 }, (_, i) => ({ kind: "link", at: `https://example.com/plan-${i + 1}`, title: `Plan ${i + 1}` }));
        cmd("ask.raise", {
          thread,
          title,
          context: "The venue holds both weeks until Friday, and the team needs to know which one to plan for.",
          attachments: [{ kind: "page", page, title: PAGE }, ...links],
          blocks: [{ kind: "quote", text: "Either week works for us.", author: "The venue" }],
          parts: [{ id: "go", kind: "approve", action: "Book the first week", does: "Books it.", where: "The venue", undo: "Cancel by Friday." }],
        }, thread);
        const ask = rows("ask").find((a) => a.title === title)?.id;
        assert.ok(ask, "the ask");

        const threadHash = project ? `#/p/${project}/t/${thread}` : `#/t/${thread}`;
        const askHash = project ? `#/p/${project}/inbox/${ask}` : `#/inbox/${ask}`;
        const card = `[...document.querySelectorAll('.th article.ask')].find((a) => a.querySelector('h3 span')?.textContent === ${J(title)})`;
        const view = `document.querySelector(${J(`.main.akv[data-ask="${ask}"]`)})`;
        // Its thread stands right above it, on every frame.
        const way = `${view}?.querySelector('nav.u-cr .u-cr-it[data-parent]>.u-cr-a')`;
        const old = `document.querySelectorAll('.rpg, .sheet.lgs, .scrim').length`;
        const openCard = async () => {
          await app.run(`__pill.go(${J({ project, screen: { kind: "thread", id: thread } })})`);
          await app.until(`location.hash === ${J(threadHash)} && !document.querySelector('.fresh, .th .th-ask') && (() => { const c = ${card}; if (c) c.scrollIntoView({ block: 'center' }); return !!c?.querySelector('.rdl .lk') && !!c.querySelector('.rbk-sum') && !!c.querySelector('.ask-att-more'); })()`, 20_000);
        };
        const inFull = async (how) => {
          await app.until(`location.hash === ${J(askHash)} && !!${view}?.querySelector('.akq')`, 15_000).catch(async (e) => {
            throw new Error(`${tag}, ${how}: ${e.message}: ${J(await app.run(`({ hash: location.hash, main: document.querySelector('.main')?.className ?? null })`))}`);
          });
          assert.equal(await app.run(old), 0, `${tag}, ${how}: no pane beside the thread, no sheet over it`);
          await app.until(`${way}?.getAttribute("href") === ${J(threadHash)}`, 5_000).catch(async (e) => {
            throw new Error(`${tag}, ${how}: up to its thread: ${e.message}: ${J(await app.run(`document.querySelector('nav.u-cr')?.textContent ?? null`))}`);
          });
        };
        const backToThread = async (how) => {
          await app.run(`${way}.click()`);
          await app.until(`location.hash === ${J(threadHash)} && !document.querySelector('.main.akv') && !!${card}`, 15_000).catch(async (e) => {
            throw new Error(`${tag}, Back after ${how}: ${e.message}: ${await app.run(`location.hash`)}`);
          });
        };

        await openCard();
        for (const [how, sel] of [["Read it all", ".rdl .lk"], ["what it shows", ".rbk-sum"], ["+N", ".ask-att-more"]]) {
          step(`${tag}: ${how}`);
          await app.run(`${card}.querySelector(${J(sel)}).click()`);
          await inFull(how);
          assert.equal(await app.run(`!!document.querySelector('.pgv')`), false, `${tag}, ${how}: the ask itself, no page open in it`);
          await backToThread(how);
          await openCard();
        }

        step(`${tag}: the browser's own Back returns to the thread too`);
        await app.run(`${card}.querySelector('.rdl .lk').click()`);
        await inFull("Read it all");
        await app.run(`(history.back(), true)`);
        await app.until(`location.hash === ${J(threadHash)} && !document.querySelector('.main.akv')`, 15_000);

        step(`${tag}: a page it brings opens on the ask's screen, Back to the ask returning to it`);
        await openCard();
        await app.run(`[...${card}.querySelectorAll('.ask-att-c')].find((b) => b.textContent.trim() === ${J(PAGE)}).click()`);
        await app.until(`location.hash === ${J(askHash)} && (${view}?.querySelector('.pgv .pgr')?.textContent ?? '').includes('Three waves')`, 20_000);
        assert.equal(await app.run(old), 0, `${tag}: no pane, no sheet`);
        const back = `${view}.querySelector('.pgv .pgb button')`;
        assert.equal(await app.run(`${back}.textContent.trim()`), "Back to the ask");
        await app.run(`${back}.click()`);
        await app.until(`!document.querySelector('.pgv') && !!${view}?.querySelector('.akq')`, 10_000);
        assert.equal(await app.run(`location.hash`), askHash, "still the ask");
        await backToThread("a page");

        step(`${tag}: read again, the ask itself: the page asked for is not kept`);
        await openCard();
        await app.run(`${card}.querySelector('.rdl .lk').click()`);
        await inFull("Read it all again");
        assert.equal(await app.run(`!!document.querySelector('.pgv')`), false);

        step(`${tag}: answered there, it never steps on into the Inbox's other asks`);
        await app.run(`[...${view}.querySelectorAll('.akb .btn')].find((b) => b.textContent.trim() === 'Approve').click()`);
        for (const end = Date.now() + 20_000; ; ) {
          if (rows("ask").find((a) => a.id === ask)?.parts?.[0]?.answer) break;
          assert.ok(Date.now() < end, "answered");
          await new Promise((r) => setTimeout(r, 150));
        }
        await new Promise((r) => setTimeout(r, 600));
        assert.equal(await app.run(`location.hash`), askHash, "it stays on the ask answered");
        await backToThread("an answer").catch(async (e) => {
          // Answered, its card may have left the thread.
          if ((await app.run(`location.hash`)) !== threadHash) throw e;
        });
      }
      const errors = app.said.filter((x) => (x.level === "error" && !x.text.startsWith("[network]")) || /PRIMITIVE_IN_EFFECT_CALLBACK|CLEANUP_IN_FORBIDDEN_SCOPE/.test(x.text));
      assert.deepEqual(errors, [], "no errors on the console");
    } finally {
      await app.close();
    }
  });
}

// ------------------------------------------------------------------ 3. where the reader was, words cited, a pop-out's Back

const NO_CHROME = !process.env.CHROME && "CHROME is not set";
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const errorsOf = (app) => app.said.filter((x) => (x.level === "error" && !x.text.startsWith("[network]")) || /PRIMITIVE_IN_EFFECT_CALLBACK|CLEANUP_IN_FORBIDDEN_SCOPE/.test(x.text)).map((x) => x.text);

const MSGS = `document.querySelector('.th .msgs')`;
/** The turn at the top of the thread's pane, where it is against the pane's top, and how far the end is. */
const READING = `(() => {
  const el = ${MSGS};
  if (!el) return null;
  const top = el.getBoundingClientRect().top;
  for (const n of el.querySelectorAll('[data-k]:not([aria-hidden])')) {
    const r = n.getBoundingClientRect();
    if (r.bottom > top + 1) return { key: n.dataset.k, offset: Math.round(r.top - top), gap: Math.round(el.scrollHeight - el.scrollTop - el.clientHeight) };
  }
  return null;
})()`;
/** How far the thread is from its end, and whether a turn or an ask is in sight there: on a phone an ask at the end can fill the pane, with no turn left in it (`READING` is null then). */
const AT_END = `(() => {
  const el = ${MSGS};
  if (!el) return null;
  const pane = el.getBoundingClientRect();
  const shows = [...el.querySelectorAll('[data-k]:not([aria-hidden]), article.ask')].some((n) => {
    const r = n.getBoundingClientRect();
    return r.height > 0 && r.bottom > pane.top + 1 && r.top < pane.bottom - 1;
  });
  return { gap: Math.round(el.scrollHeight - el.scrollTop - el.clientHeight), shows };
})()`;
const isAtEnd = (at) => !!at?.shows && at.gap <= 60;
/** Until the thread's pane has been the same height, at the same scroll, for 600 ms. */
async function atRest(app) {
  let was = "";
  let since = Date.now();
  for (const end = Date.now() + 45_000; Date.now() < end; await sleep(100)) {
    const now = await app.run(`(() => { const el = ${MSGS}; return el ? [el.scrollHeight, el.clientHeight, Math.round(el.scrollTop)].join('|') : ''; })()`);
    if (now !== was) [was, since] = [now, Date.now()];
    else if (now && Date.now() - since >= 600) return;
  }
  throw new Error(`the thread never came to rest: ${was}`);
}

for (const d of CELLS) {
  test(`${d.name} ${d.width}x${d.height}: Back from an ask read in full lands where the thread was being read; left for elsewhere, the thread is found there too`, { skip: NO_CHROME, timeout: 480_000 }, async (t) => {
    const { openApp } = await import("./browser.mjs");
    const { askView, backOf, cardOf, device, hubOf, raiseAsk } = await import("./ask-cite-lib.mjs");
    const app = await openApp({ width: d.width, height: d.height, hover: !d.finger, long: 1, signal: t.signal });
    await app.listen();
    try {
      await device(app, d);
      const hub = hubOf(app);
      const thread = app.world.long[0];
      for (const end = Date.now() + 200_000; ; await sleep(500)) {
        const row = hub.rows("thread").find((r) => r.id === thread);
        if (row && Number(row.last_seq ?? 0) > 300 && !row.turn && row.state !== "running") break;
        assert.ok(Date.now() < end, "the long history told");
      }
      const project = hub.rows("thread").find((r) => r.id === thread).project ?? null;
      const title = "Pick the launch week";
      const { ask } = raiseAsk(hub, { project, thread, title });
      const toThread = async () => {
        await app.run(`__pill.go(${J({ project, screen: { kind: "thread", id: thread } })})`);
        await app.until(`location.hash.endsWith(${J(`/t/${thread}`)}) && !!${cardOf(title)}?.querySelector('.rdl .lk') && ${MSGS}.querySelectorAll('[data-k]').length > 0`, 45_000);
        await atRest(app);
      };
      const readInFull = async () => {
        await app.run(`${cardOf(title)}.querySelector('.rdl .lk').click()`);
        await app.until(`!!${askView(ask)}?.querySelector('.akq') && !${MSGS}`, 20_000);
      };

      await toThread();
      const opened = await app.run(AT_END);
      assert.ok(isAtEnd(opened), `${d.name}: opened at its end: ${J(opened)}`);
      // A thread just opened is held at its end for a second whatever moves it but the reader's own hand (`OPEN_MS`,
      // thread/follow.ts), and this scroll is a script's: made sooner, it was put back.
      await sleep(1_500);
      await app.run(`(() => { const el = ${MSGS}; el.scrollTop = Math.max(0, el.scrollHeight - el.clientHeight * 4.5); return true; })()`);
      await atRest(app);
      const was = await app.run(READING);
      assert.ok(was?.gap > 1_000, `${d.name}: scrolled up from the end: ${J(was)}`);

      // Where the turn that was being read stands now.
      const HERE = `(() => { const el = ${MSGS}; const n = el.querySelector(${J(`[data-k="${was.key}"]`)}); return n && { offset: Math.round(n.getBoundingClientRect().top - el.getBoundingClientRect().top), gap: Math.round(el.scrollHeight - el.scrollTop - el.clientHeight) }; })()`;
      for (const [how, back] of [["the app's Back", `${backOf(ask)}.click()`], ["the browser's Back", `(history.back(), true)`]]) {
        step(`${d.name}: ${how} lands on the turn read`);
        await readInFull();
        await app.run(back);
        await app.until(`location.hash.endsWith(${J(`/t/${thread}`)}) && !!${MSGS}?.querySelector(${J(`[data-k="${was.key}"]`)})`, 30_000);
        // Past the moment the thread holds the turn while those around it settle (READING_SETTLE_MS).
        await sleep(3_000);
        const now = await app.run(HERE);
        assert.ok(now && Math.abs(now.offset - was.offset) <= 6 && now.gap > 1_000, `${d.name}, ${how}: ${J({ was, now })}`);
      }

      // Its pane is kept for coming back to (shell/keptPanes.ts): scrolled up, it is where the reader left it.
      step(`${d.name}: left from the ask for another screen, the thread is where it was being read`);
      await readInFull();
      await app.run(`__pill.go(${J({ project: null, screen: { kind: "runs" } })})`);
      await app.until(`!document.querySelector('.main.akv') && !${MSGS}`, 15_000);
      await toThread();
      await sleep(1_000);
      const again = await app.run(HERE);
      assert.ok(again && Math.abs(again.offset - was.offset) <= 6 && again.gap > 1_000, `${d.name}: ${J({ was, again })}`);
      assert.deepEqual(errorsOf(app), [], "no errors on the console");
    } finally {
      await app.close();
    }
  });
}

for (const d of CELLS) {
  test(`${d.name} ${d.width}x${d.height}: words picked in an ask, and in a page it brings, are cited in its thread's message`, { skip: NO_CHROME, timeout: 480_000 }, async (t) => {
    const { openApp } = await import("./browser.mjs");
    const { CITE_BOX, citeFaults } = await import("./cite-popover-lib.mjs");
    const { IN_ASK, IN_PAGE, SLM, askView, backOf, backsOf, cardOf, device, hubOf, key, offered, raiseAsk, select, typeInto } = await import("./ask-cite-lib.mjs");
    const app = await openApp({ width: d.width, height: d.height, hover: !d.finger, signal: t.signal });
    await app.listen();
    try {
      await device(app, d);
      const hub = hubOf(app);
      const project = app.world.projects[0];
      const made = (title, more = {}) => {
        hub.cmd("thread.create", { project, title, harness: "claude-code", ...more });
        return hub.rows("thread").find((r) => r.title === title).id;
      };
      const title = "Pick the launch week";
      const thread = made("Launch planning");
      const { ask, pageName } = raiseAsk(hub, { project, thread, title });
      const view = askView(ask);
      const body = `${view}.querySelector('.akv-b')`;
      const toThread = async () => {
        await app.run(`__pill.go(${J({ project, screen: { kind: "thread", id: thread } })})`);
        await app.until(`!!${cardOf(title)}?.querySelector('.rdl .lk') && !!${cardOf(title)}.querySelector('.ask-att-c')`, 20_000);
      };
      /** Picks `words`, and waits for what is offered on them. */
      const pick = async (scope, words) => {
        await app.until(select(scope, words), 10_000);
        await app.run(`(window.__picked = getSelection().rangeCount ? getSelection().getRangeAt(0).startContainer : null, true)`);
        await app.until(`!!${SLM}?.querySelector('.slb')`, 5_000).catch(async (e) => {
          throw new Error(`${d.name}, picking ${J(words)}: ${e.message}: ${J(await app.run(`(() => { const s = getSelection(), n = window.__picked, a = document.activeElement; return { said: s.toString(), collapsed: s.isCollapsed, drawnStill: !!n?.isConnected, inScope: !!${scope}?.contains(n), active: a && a.tagName + '.' + a.className, menu: ${SLM}?.outerHTML.slice(0, 300) ?? null, views: document.querySelectorAll('.main.akv').length, hash: location.hash }; })()`))}`);
        });
      };
      const cite = async (comment) => {
        await app.run(`${offered("Cite")}.click()`);
        await app.until(`document.activeElement?.matches('.slm .slc textarea')`, 5_000);
        if (comment) await app.run(typeInto(`document.querySelector('.slm .slc textarea')`, comment));
      };
      const toasts = `[...document.querySelectorAll('.u-toasts')].map((x) => x.textContent).join(' ')`;
      const attached = async (how) => {
        await app.run(`document.querySelector('.slm form.slc').requestSubmit()`);
        await app.until(`!${SLM}`, 5_000);
        await app.until(`${toasts}.includes('Cited in thread')`, 5_000).catch(async (e) => {
          throw new Error(`${how}: ${e.message}: ${await app.run(toasts)}`);
        });
      };

      step(`${d.name}: words of the ask`);
      await toThread();
      await app.run(`${cardOf(title)}.querySelector('.rdl .lk').click()`);
      await app.until(`!!${view}?.querySelector('.akq')`, 15_000);
      await pick(body, IN_ASK);
      /** Every control's size and corners, the containers' outlines, and whether it all stands on the screen. */
      const shape = `(() => {
        const box = ${SLM}, r = box.getBoundingClientRect(), flat = box.querySelector('.slb, .slc'), col = ${body}.getBoundingClientRect();
        const of = (e) => { const s = getComputedStyle(e), b = e.getBoundingClientRect(); return { c: String(e.className).slice(0, 30) || e.tagName, w: Math.round(b.width), h: Math.round(b.height), border: s.borderTopWidth, radius: parseFloat(s.borderTopLeftRadius), ring: /inset/.test(s.boxShadow) }; };
        const f = flat.getBoundingClientRect(); return { bare: [f.left - r.left, f.top - r.top, r.right - f.right, r.bottom - f.bottom].map(Math.round), clips: getComputedStyle(box).overflow, on: r.left >= 0 && r.right <= innerWidth && r.top >= 0 && r.bottom <= innerHeight, column: r.left >= col.left - 1 && r.right <= col.right + 1, box: of(flat), buttons: [...box.querySelectorAll('button')].filter((b) => b.getClientRects().length).map(of), out: (() => { const t = box.querySelector('.slr textarea')?.getBoundingClientRect(), w = box.querySelector('.slr')?.getBoundingClientRect(); return t ? Math.round(Math.max(t.bottom - w.bottom, w.top - t.top)) : 0; })(), well: box.querySelector('.slr') && of(box.querySelector('.slr')), field: box.querySelector('.slr textarea') && { ...of(box.querySelector('.slr textarea')), size: getComputedStyle(box.querySelector('.slr textarea')).fontSize }, fld: box.querySelector('.slr > .fld') && of(box.querySelector('.slr > .fld')) };
      })()`;
      const sound = (s, what) => {
        assert.ok(s.on, `${d.name}, ${what}: on the screen: ${J(s)}`);
        assert.ok(s.column, `${d.name}, ${what}: in the ask's column, never over the sidebar: ${J(s)}`);
        for (const e of [s.box, s.well, s.field, s.fld, ...s.buttons].filter(Boolean)) assert.ok(e.border === "0px" && !e.ring, `${d.name}, ${what}: no outline: ${J(e)}`);
        assert.deepEqual([s.bare, s.clips], [[0, 0, 0, 0], "visible"], `${d.name}, ${what}: nothing round it, and its shadow whole, above the words or below: ${J(s)}`);
        assert.ok(s.out <= 0, `${d.name}, ${what}: the comment inside its row: ${J(s)}`);
        // The toolbar a capsule round its buttons; the cite box a soft container.
        assert.ok(s.well ? s.box.radius >= 12 && s.box.radius <= 16 : s.box.radius >= s.box.h / 2, `${d.name}, ${what}: its corners: ${J(s.box)}`);
        for (const b of s.buttons) assert.ok(b.radius >= b.h / 2, `${d.name}, ${what}: a pill: ${J(b)}`);
        if (d.finger) for (const b of s.buttons) assert.ok(b.w >= 44 && b.h >= 44, `${d.name}, ${what}: a finger's 44: ${J(b)}`);
      };
      if (!d.finger) sound(await app.run(shape), "the toolbar");
      else {
        // Under a finger it docks, off the words, where the ask's answer bar is: its look is `selection-menu.test.mjs`'s,
        // its place here `ask-cite-touch-browser.test.mjs`'s.
        const s = await app.run(shape);
        assert.ok(s.on && s.column && (await app.run(`${SLM}.matches('.slm-dock')`)), `${d.name}: docked, whole, in the ask's column: ${J(s)}`);
        for (const b of s.buttons) assert.ok(b.w >= 44 && b.h >= 44, `${d.name}: a finger's 44: ${J(b)}`);
      }
      await cite("Which one is cheaper, and does the venue still hold both if we answer on Thursday?");
      const open = await app.run(shape);
      sound(open, "the cite box");
      assert.deepEqual(citeFaults(await app.run(CITE_BOX), { touch: d.finger }), [], `${d.name}: the same box as a thread's`);
      // An Escape that ends a word being composed is the composing's: the box stays, and what is written in it.
      await app.run(`(document.activeElement.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', isComposing: true, bubbles: true, cancelable: true })), true)`);
      await sleep(200);
      assert.equal(await app.run(`document.querySelector('.slm .slc textarea')?.value.length > 40`), true, `${d.name}: a word being composed let go of: the comment stays`);
      await attached("the ask's words");

      step(`${d.name}: words in a field are never offered`);
      const fields = await app.run(`[...${view}.querySelectorAll('textarea, input[type=text]')].filter((f) => f.getClientRects().length).map((f) => !!f.closest('.akv-b'))`);
      assert.ok(fields.includes(true), `a field among what is read: ${J(fields)}`);
      for (let i = 0; i < fields.length; i++) {
        const f = `[...${view}.querySelectorAll('textarea, input[type=text]')].filter((f) => f.getClientRects().length)[${i}]`;
        await app.run(typeInto(f, "The second week, please"));
        await app.run(`(() => { const f = ${f}; f.focus(); f.setSelectionRange(0, 10); document.dispatchEvent(new PointerEvent('pointerup', { bubbles: true })); return true; })()`);
        await sleep(400);
        assert.equal(await app.run(`!!${SLM}`), false, `${d.name}: field ${i} (in the body: ${fields[i]})`);
        await app.run(typeInto(f, ""));
      }

      step(`${d.name}: words of a page it brings`);
      assert.equal(await app.run(`${backsOf(ask)}.length`), 1, `${d.name}: one way up`);
      await app.run(`${backOf(ask)}.click()`);
      await app.until(`!!${cardOf(title)}?.querySelector('.ask-att-c')`, 15_000);
      await app.run(`[...${cardOf(title)}.querySelectorAll('.ask-att-c')].find((b) => b.textContent.trim() === ${J(pageName)}).click()`);
      await app.until(`(${view}?.querySelector('.pgv .pgr')?.textContent ?? '').includes(${J(IN_PAGE)})`, 20_000);
      await pick(`${view}.querySelector('.pgv .pgr')`, IN_PAGE);
      await cite("");
      await attached("the page's words");

      step(`${d.name}: Back on the thread, both are in its message`);
      await app.run(`${backOf(ask)}.click()`);
      await app.until(`document.querySelectorAll('#msg .ich[data-type=quote]').length === 2`, 15_000);
      assert.match(await app.run(`document.querySelector('#msg').value`), new RegExp(`> "${IN_ASK}"\\nComment: Which one is cheaper, and does the venue still hold both if we answer on Thursday\\?[\\s\\S]*> "${IN_PAGE}"`));

      step(`${d.name}: a question answered on another device leaves what is read, and the words picked in it, as they are`);
      const other = raiseAsk(hub, { project, thread, title: "Pick the second launch week", more: [{ id: "who", kind: "choice", question: "Who tells them?", options: [{ id: "sam", label: "Sam", consequence: "They know the venue.", blocks: [{ kind: "quote", text: "Happy to call them.", author: "Sam" }] }, { id: "ops", label: "The events team", consequence: "They hold the booking." }] }] });
      const its2 = askView(other.ask);
      await app.run(`__pill.go(${J({ project, screen: { kind: "needs", ask: other.ask } })})`);
      await app.until(`${its2}?.querySelectorAll('.akq').length === 3 && !!__pill.the().row('ask', ${J(other.ask)})`, 15_000);
      await pick(`${its2}.querySelector('.akv-b')`, IN_ASK);
      await app.run(`(window.__drawn = Object.fromEntries([['why', '.akl .akm'], ['block', '.rbks > *'], ['fact', '.akv-kv .akm'], ['option', '.akq[data-part=who] .aop-c'], ['optionBlock', '.akq[data-part=who] .aop .rbks > *']].map(([k, sel]) => [k, ${its2}.querySelector(sel)])), true)`);
      assert.deepEqual(await app.run(`Object.values(__drawn).map((n) => !!n)`), [true, true, true, true, true], "each drawn");
      hub.cmd("ask.answer", { ask: other.ask, part: "why", value: { kind: "text", text: "The first week." } });
      await app.until(`(__pill.the().row('ask', ${J(other.ask)})?.parts ?? []).some((p) => p.answer)`, 15_000);
      await sleep(400);
      assert.deepEqual(await app.run(`({ ...Object.fromEntries(Object.entries(__drawn).map(([k, n]) => [k, n.isConnected])), picked: getSelection().toString(), offered: !!${offered("Cite")} })`), { why: true, block: true, fact: true, option: true, optionBlock: true, picked: IN_ASK, offered: true });

      step(`${d.name}: an ask of a thread that takes no messages offers no Cite`);
      const helper = made("A helper with a question", { parent: { thread, as: "helper" } });
      const its = raiseAsk(hub, { project, thread: helper, title: "Which week did the helper mean", as: null });
      await app.run(`__pill.go(${J({ project, screen: { kind: "needs", ask: its.ask } })})`);
      await app.until(`!!${askView(its.ask)}?.querySelector('.akq')`, 15_000);
      // The ask left is kept out of sight with its words still picked: what was offered on them is never over this one.
      assert.equal(await app.run(`!!${SLM}`), false, `${d.name}: the ask before it took its toolbar with it`);
      await pick(`${askView(its.ask)}.querySelector('.akv-b')`, "Friday");
      assert.deepEqual(await app.run(`[...document.querySelectorAll('.slm .slb button')].map((b) => b.textContent.trim())`), ["Add to vocabulary"]);
      await key(app, "Escape");
      await app.until(`!${SLM}`, 5_000);

      if (!d.finger) {
        step(`${d.name}: from the Inbox's list, the toolbar's and the box's keys are theirs, never the ask's`);
        await app.run(`__pill.go(${J({ project, screen: { kind: "needs" } })})`);
        const row = `document.querySelector(${J(`.main .akrl > li[data-ask-id="${ask}"] .ar`)})`;
        // Behind the group's Show more when enough others wait.
        await app.until(`(() => { if (${row}) return true; for (const b of document.querySelectorAll('.main .gp h2 .fw[aria-expanded=false], .main .gp .sa')) b.click(); return false; })()`, 15_000).catch(async (e) => {
          throw new Error(`${e.message}: ${J(await app.run(`({ hash: location.hash, main: document.querySelector('.main')?.className ?? null, groups: [...document.querySelectorAll('.main .gp')].map((g) => [g.dataset.group, ...[...g.querySelectorAll('li[data-ask-id]')].map((l) => l.dataset.askId)]) })`))}`);
        });
        await app.run(`${row}.click()`);
        await app.until(`!!${view}?.querySelector('.akq')`, 15_000);
        const here = await app.run(`location.hash`);
        const still = async (what) => {
          await sleep(300);
          assert.equal(await app.run(`location.hash`), here, `${what}: still on the ask`);
          assert.equal(hub.rows("ask").find((a) => a.id === ask).parts.some((p) => p.answer), false, `${what}: nothing answered`);
        };
        await pick(body, IN_ASK);
        await key(app, "Escape");
        await app.until(`!${SLM}`, 5_000);
        await still("Escape on the toolbar");
        for (const k of ["a", "Escape"]) {
          if (!(await app.run(`!!${SLM}`))) (await pick(body, IN_ASK), await cite(""));
          await app.run(`document.querySelector('.slm .slr button[aria-label=Attach]').focus()`);
          await key(app, k);
          await still(`${k} on Attach`);
        }
        assert.equal(await app.run(`!!${SLM}`), false, "Escape on Attach closes the box");
        await key(app, "Escape");
        await app.until(`!${view} && location.hash.endsWith('/inbox')`, 10_000);
      }
      assert.deepEqual(errorsOf(app), [], "no errors on the console");
    } finally {
      await app.close();
    }
  });
}

for (const d of CELLS) {
  test(`${d.name} ${d.width}x${d.height}: an ask takes no answer while a comment on words cited from it is spoken or written down`, { skip: NO_CHROME, timeout: 300_000 }, async (t) => {
    const { openApp } = await import("./browser.mjs");
    const { IN_ASK, SLM, askView, device, hubOf, key, offered, raiseAsk, select, typeInto } = await import("./ask-cite-lib.mjs");
    const { stage } = await import("./dictation-inputs-lib.mjs");
    const app = await openApp({ width: d.width, height: d.height, hover: !d.finger, signal: t.signal });
    await app.listen();
    try {
      await device(app, d);
      const hub = hubOf(app);
      const project = app.world.projects[0];
      hub.cmd("thread.create", { project, title: "Launch planning", harness: "claude-code" });
      const thread = hub.rows("thread").find((r) => r.title === "Launch planning").id;
      const { ask } = raiseAsk(hub, { project, thread, title: "Pick the launch week", alone: true });
      const view = askView(ask);
      await app.run(`__pill.go(${J({ project, screen: { kind: "needs", ask } })})`);
      const verdicts = `[...${view}.querySelectorAll('.akb .btn')].filter((b) => ['Approve', 'Decline'].includes(b.textContent.trim()))`;
      const waiting = `${verdicts}.map((b) => b.disabled)`;
      await app.until(`${view} && ${verdicts}.length === 2`, 20_000);
      assert.deepEqual(await app.run(waiting), [false, false], "answerable");
      await app.until(select(`${view}.querySelector('.akv-b')`, IN_ASK), 10_000);
      await app.until(`!!${offered("Cite")}`, 5_000);
      await app.run(`${offered("Cite")}.click()`);
      const field = `document.querySelector('.slm .slc textarea')`;
      await app.until(`document.activeElement?.matches('.slm .slc textarea')`, 5_000);
      await app.run(typeInto(field, "Typed first"));
      const phase = `(document.querySelector('.slm .vcb')?.dataset.voicePhase ?? null)`;

      step(`${d.name}: recorded, then written down`);
      await stage(app, SLM, "recording");
      await app.until(`${phase} === 'recording'`, 10_000);
      assert.deepEqual(await app.run(waiting), [true, true], "both wait while it records");
      await app.run(`document.querySelector('.slm .vcb-done').click()`);
      await app.until(`${phase} === 'working'`, 5_000);
      assert.deepEqual(await app.run(waiting), [true, true], "and while it is written down");
      await app.run(`${verdicts}.forEach((b) => b.click())`);
      await sleep(500);
      assert.equal(hub.rows("ask").find((a) => a.id === ask).state, "open", "nothing answered");
      assert.equal(await app.run(`!!${view} && ${phase} === 'working'`), true, "the ask and the comment still there");
      await stage(app, SLM, null, "then spoken");
      await app.until(`!document.querySelector('.slm .vcb') && ${field}?.value.includes('then spoken')`, 5_000);
      assert.match(await app.run(`${field}.value`), /^Typed first/);
      assert.deepEqual(await app.run(waiting), [false, false], "answerable again once its words are in");

      step(`${d.name}: a recording let go of lets the answer go too`);
      await stage(app, SLM, "recording");
      await app.until(`${phase} === 'recording'`, 10_000);
      assert.deepEqual(await app.run(waiting), [true, true]);
      await key(app, "Escape");
      await app.until(`${phase} === null`, 5_000);
      assert.equal(await app.run(`!!${field}`), true, "the comment stays");
      assert.deepEqual(await app.run(waiting), [false, false]);
      assert.deepEqual(errorsOf(app), [], "no errors on the console");
    } finally {
      await app.close();
    }
  });
}

test("a pop-out's ask has a trail only when it was opened over another screen there, wide and narrow", { skip: NO_CHROME, timeout: 480_000 }, async (t) => {
  const { openApp } = await import("./browser.mjs");
  const { BAR_ICON, askView, barIconWrong, cardOf, device, hubOf, openAt, raiseAsk } = await import("./ask-cite-lib.mjs");
  const app = await openApp({ width: 960, height: 780, hover: true, signal: t.signal });
  await app.listen();
  try {
    const hub = hubOf(app);
    const project = app.world.projects[0];
    hub.cmd("thread.create", { project, title: "Launch planning", harness: "claude-code" });
    const thread = hub.rows("thread").find((r) => r.title === "Launch planning").id;
    const title = "Pick the launch week";
    const { ask } = raiseAsk(hub, { project, thread, title });
    const threadHash = `#/p/${project}/t/${thread}`;
    const askHash = `#/p/${project}/inbox/${ask}`;
    const drawn = `(() => { const v = ${askView(ask)}; const n = v.querySelector('nav.u-cr'), b = n?.querySelector('.u-cr-it[data-parent]>.u-cr-a'); const r = b?.getBoundingClientRect(); return {
      popout: !!document.querySelector('.app.popout'),
      title: Math.round(v.querySelector('.akv-t').getBoundingClientRect().left - v.querySelector('.akv-m').getBoundingClientRect().left),
      bar: (() => { const p = document.querySelector('.pob').getBoundingClientRect(), m = document.querySelector('.pob-main').getBoundingClientRect(); return { in: m.top >= p.top + 1 && m.bottom <= p.bottom - 1, h: Math.round(m.height), bar: Math.round(p.height) }; })(),
      back: b ? { in: n.parentElement.classList[0], name: b.querySelector('.u-cr-l').textContent, w: Math.round(r.width), h: Math.round(r.height), first: n === n.parentElement.firstElementChild, border: getComputedStyle(b).borderTopWidth } : null,
      more: v.querySelectorAll('.akv-sp, .rq-bar, .akv-x, .akv-end').length,
      over: document.documentElement.scrollWidth - innerWidth,
    }; })()`;
    for (const c of [
      { name: "narrow", width: 520, height: 780, finger: false, in: "pgh" },
      { name: "narrow, a finger", width: 520, height: 780, finger: true, in: "pgh" },
      { name: "wide", width: 960, height: 780, finger: false, in: "akv-nav" },
      { name: "wide, a finger", width: 960, height: 780, finger: true, in: "akv-nav" },
    ]) {
      step(`pop-out, ${c.name}`);
      await device(app, c);
      await openAt(app, askHash, { pop: true });
      await app.until(`!!${askView(ask)}?.querySelector('.akq')`, 20_000);
      const alone = await app.run(drawn);
      assert.deepEqual([alone.popout, alone.back, alone.more], [true, null, 0], `${c.name}: popped out itself, no trail, stepper or queue: ${J(alone)}`);
      assert.ok(Math.abs(alone.title) <= 1, `${c.name}: its title starts where its words do: ${J(alone)}`);
      assert.ok(alone.bar.in && alone.bar.h === (c.finger ? 44 : 28) && alone.bar.bar === (c.finger ? 48 : 36), `${c.name}: Open in main inside its bar, clear of its edges: ${J(alone)}`);
      assert.equal(barIconWrong(await app.run(BAR_ICON)), "", `${c.name}: its project's picture`);

      await openAt(app, threadHash, { pop: true });
      await app.until(`!!${cardOf(title)}?.querySelector('.rdl .lk')`, 20_000);
      await app.run(`${cardOf(title)}.querySelector('.rdl .lk').click()`);
      await app.until(`!!${askView(ask)}?.querySelector('.akq')`, 20_000);
      const over = await app.run(drawn);
      assert.ok(over.back, `${c.name}: up to the thread: ${J(over)}`);
      assert.deepEqual([over.popout, over.back.in, over.back.first, over.back.name, over.back.border, over.more], [true, c.in, true, "Launch planning", "0px", 0], `${c.name}: ${J(over)}`);
      assert.ok(over.over <= 1, `${c.name}: nothing past the window: ${J(over)}`);
      if (c.finger) assert.ok(over.back.w >= 44 && over.back.h >= 44, `${c.name}: a finger's 44: ${J(over.back)}`);
      await app.run(`${askView(ask)}.querySelector('nav.u-cr .u-cr-it[data-parent]>.u-cr-a').click()`);
      await app.until(`location.hash === ${J(threadHash)} && !!${cardOf(title)} && !document.querySelector('.main.akv')`, 15_000);
    }

    step("pop-out, a project with a glyph and one with its letter alone, Dark and Light");
    await device(app, { width: 520, height: 780, finger: false });
    for (const [name, letter] of [["Harbor launch", false], ["Field notes", true]]) {
      const of = hub.rows("project").find((p) => p.name === name).id;
      hub.cmd("thread.create", { project: of, title: `Week for ${name}`, harness: "claude-code" });
      const on = hub.rows("thread").find((r) => r.title === `Week for ${name}`).id;
      const its = raiseAsk(hub, { project: of, thread: on, title: `Pick a week for ${name}` }).ask;
      for (const mode of ["ink", "paper"]) {
        await openAt(app, `#/p/${of}/inbox/${its}`, { pop: true, mode });
        await app.until(`!!${askView(its)}?.querySelector('.akq') && !!document.querySelector('.pob .pob-pi')`, 20_000);
        const icon = await app.run(BAR_ICON);
        assert.equal(icon.letter, letter, `${name}, ${mode}: ${J(icon)}`);
        assert.equal(barIconWrong(icon), "", `${name}, ${mode}`);
      }
    }
    assert.deepEqual(errorsOf(app), [], "no errors on the console");
  } finally {
    await app.close();
  }
});
