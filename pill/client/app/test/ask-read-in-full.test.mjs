// Read it all, and everything else on an ask's card that opens the whole of it, goes to the one full view of an ask: its
// own screen (`AskView`, `#/inbox/<ask>`, `#/p/<project>/inbox/<ask>`). The pane beside the thread and the phone's sheet
// that once drew it again (`.rpg`, `.sheet.lgs`) are gone.
//
// 1. In the source: each way in calls `openAsk` (or `openAskPage`, which does), and nothing of the old view is left.
// 2. In a real browser against a real hub, at 1440 (a mouse), 834 and 390 (a finger): Read it all, the line that names
//    what the ask shows, and "+N" on what it brings each open the ask's screen at its own address, with Back returning
//    to the thread; a page it brings opens there on that page, "Back to the ask" returning to the ask; an answer there
//    never steps on into the Inbox's other asks.

import { test } from "node:test";
import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { existsSync, readFileSync, readdirSync, statSync } from "node:fs";
import { dirname, join, relative, resolve } from "node:path";
import { fileURLToPath } from "node:url";

const HERE = dirname(fileURLToPath(import.meta.url));
const SRC = resolve(HERE, "../src");
const HUB = resolve(HERE, "../../../target/release/pill-hub");
const J = JSON.stringify;
const src = (p) => readFileSync(resolve(SRC, p), "utf8");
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
        // One Back (#38479): the ask's own on a phone, the sidebar's beside it elsewhere.
        const ways = `[${view}?.querySelector('.akv-bk'), document.querySelector('.app.r27 > .sh > .sh-back')].filter((e) => e?.getClientRects().length)`;
        const way = `${ways}[0]`;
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
          const back = d.name === "phone" ? "ask" : "sidebar";
          await app.until(`${ways}.map((e) => e.matches('.akv-bk') ? 'ask' : 'sidebar').join() === ${J(back)}`, 5_000).catch(async (e) => {
            throw new Error(`${tag}, ${how}: one Back, the ${back}'s: ${e.message}: ${J(await app.run(`${ways}.map((e) => e.className)`))}`);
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
