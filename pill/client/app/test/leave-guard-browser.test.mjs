// `route.ts`'s leave guard (`beforeLeave`) under the browser's own Back, in a real browser: the shipped module over the
// browser's real history. `leave-guard.test.mjs` runs it over a history stood in for; only a browser says
// when a `history.go` lands and that a traversal's hashchange is a later task than its popstate (#53818 R1, m1, m3):
//
//   1. a Back whose check fails at once and then asks (`window.confirm`, Cancel) asks once, steps back onto the file and
//      leaves the stack whole, the entry ahead included;
//   2. the app's own Back still asked as the browser's lands, answered between that popstate and its hashchange: a no
//      stays on the file, a yes lands one entry back, neither asked twice;
//   3. a second Back landing before that step back's own hashchange is one more question, and no entry is written over;
//   4. Backs fired together (in one task, 0, 1 or 4 ms apart), all answered no, write over no entry, whatever the browser
//      makes of the step back asked between them (#56669);
//   5. a Compare picked before the answer writes over no other entry: a no puts it on the file's own once the browser is
//      back there, a yes drops it and never steps past the screen behind; one picked right after the no goes the same way;
//   6. a second Back pressed while the first is still asked, each answered no in its turn, writes over no entry (#54367);
//   7. a pick made while a second Back is asked, the first's step back never landed, waits behind the moves made before it:
//      never over the screen one of them opened, never behind an older pick (#54367 R1).
//
// The step back a no takes may land before the held Back's own hashchange or after it: a browser promises neither order, so
// a no is run as the browser has it and again with that hashchange kept until the step back landed (`late`).
//
// Each on the four surfaces' windows: a desktop, an iPad, a phone, and the phone-wide PWA, whose Back is a history step.
//
// Part of `npm test`'s browser lane (playwright-launch.mjs). Alone: `CHROME=<headless Chrome> node --test
// test/leave-guard-browser.test.mjs`; with `PLAYWRIGHT_DIR=<folder with node_modules/playwright>`, `BROWSER=webkit`
// runs it in WebKit (Safari, the PWA on iOS and iPadOS, the apps' WKWebView), `BROWSER=firefox` in Firefox.

import { test, before, after } from "node:test";
import assert from "node:assert/strict";
import { createServer } from "node:http";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { isDeepStrictEqual } from "node:util";
import { BROWSER, launchBrowser } from "./playwright-launch.mjs";

const HERE = dirname(fileURLToPath(import.meta.url));

/** `route.ts` as the app builds it, the device's copy it warms threads in (`./sync`) stood in for; one file, the other languages' words (the dock's names reach them) in it. */
async function bundle() {
  const { build } = await import("vite");
  const out = await build({
    configFile: false,
    logLevel: "silent",
    root: resolve(HERE, ".."),
    plugins: [
      {
        name: "no-sync",
        enforce: "pre",
        resolveId: (id) => (/^\.{1,2}\/(?:.*\/)?sync$/.test(id) ? "\0no-sync" : null),
        load: (id) => (id === "\0no-sync" ? "export const the = () => ({ view() {} }); export const warm = () => {};" : null),
      },
    ],
    build: { write: false, minify: false, target: "es2022", lib: { entry: resolve(HERE, "../src/route.ts"), formats: ["es"], fileName: "route" }, rolldownOptions: { output: { codeSplitting: false } } },
  });
  const chunks = (Array.isArray(out) ? out[0] : out).output.filter((o) => o.type === "chunk");
  assert.equal(chunks.length, 1, "one chunk");
  return chunks[0].code;
}

// C, a thread T, the file D, then a thread X ahead of it: the file shown. C is a pushed screen, not a root: a phone's root
// would be written over the first entry (#62368), and three Backs from the file would leave the page. `log` holds the
// order things happened in.
const HOST_JS = `
import * as R from "/route.js";
const P = (project, screen) => ({ project, screen });
const at = {
  C: P("prj_1", { kind: "outcome", id: "out_c" }),
  T: P("prj_1", { kind: "thread", id: "thr_t" }),
  D: P("prj_1", { kind: "deliverable", id: "del_d" }),
  X: P("prj_1", { kind: "thread", id: "thr_x" }),
  N: P("prj_1", { kind: "thread", id: "thr_n" }),
  compare: P("prj_1", { kind: "deliverable", id: "del_d", view: "compare" }),
  rev: P("prj_1", { kind: "deliverable", id: "del_d", rev: "2" }),
};
const nameOf = (p) => (p ? Object.keys(at).find((k) => R.hashOf(at[k]) === R.hashOf(p)) ?? R.hashOf(p) : null);
const t = { R, at, asks: 0, log: window.log, answer: null };
window.t = t;
t.state = () => ({ asks: t.asks, place: nameOf(R.place()), address: nameOf(R.parseHash(location.hash)), behind: nameOf(R.previousPlace()), ahead: nameOf(R.nextPlace()), length: history.length, asking: R.leaveCheckInFlight() });
/** Asked of the test: answered by \`t.answer\`. */
t.hold = () => (t.off = R.beforeLeave(() => (t.asks++, new Promise((r) => (t.answer = (yes) => (t.log.push("answer"), r(yes)))))));
/** Every leave refused at once. */
t.refuse = () => (t.off = R.beforeLeave(() => (t.asks++, t.log.push("answer"), false)));
/** The first Back refused at once, the second asked of the test, any after it refused; a move of the app's own let through. */
t.second = () => (t.off = R.beforeLeave((next) => nameOf(next) === "N" || (++t.asks === 2 && new Promise((r) => (t.answer = r)))));
/** As a refused save, then the member's own word. */
t.confirm = () => (t.off = R.beforeLeave(async () => {
  t.asks++;
  const yes = window.confirm("Leave without saving?");
  t.log.push("answer");
  return yes;
}));
for (const k of ["C", "T", "D", "X"]) R.go(at[k]);
t.ready = true;
`;

// Heard before the route's own listeners (it is run first), so an answer given inside the route's popstate reads after it.
// Each is named with the address it is for: a hashchange by its own `newURL`, as the address may have moved on since.
// `late`: the next hashchange is kept from the page until the one after it comes, as when the step back lands first.
const LOG_JS = `window.log = [];
window.late = false;
let kept = null;
addEventListener("popstate", () => window.log.push("popstate " + location.hash));
addEventListener("hashchange", (e) => {
  if (window.late) {
    window.late = false;
    kept = e;
    return e.stopImmediatePropagation();
  }
  const first = kept;
  kept = null;
  if (first) dispatchEvent(new HashChangeEvent("hashchange", { oldURL: first.oldURL, newURL: first.newURL }));
  window.log.push("hashchange " + new URL(e.newURL).hash);
});`;

/** How far apart Backs are fired together: null, in one task; else that many ms. */
const GAPS = [null, 0, 1, 4];
const SURFACES = [
  { name: "Desktop", viewport: { width: 1440, height: 900 } },
  { name: "iPad", viewport: { width: 834, height: 1194 }, hasTouch: true },
  { name: "Mobile", viewport: { width: 390, height: 844 }, hasTouch: true, isMobile: true },
  { name: "PWA", viewport: { width: 390, height: 844 }, hasTouch: true, isMobile: true, inPage: true },
];

let server;
let base;
let browser;

before(async () => {
  const code = await bundle();
  server = createServer((req, res) => {
    const js = { "/route.js": code, "/host.js": HOST_JS }[req.url];
    if (js) return res.writeHead(200, { "content-type": "text/javascript" }).end(js);
    if (req.url === "/") return res.writeHead(200, { "content-type": "text/html" }).end(`<!doctype html><meta charset="utf-8"><title>host</title><body><script>${LOG_JS}</script><script type="module" src="/host.js"></script></body>`);
    res.writeHead(404).end();
  });
  await new Promise((r) => server.listen(0, "127.0.0.1", r));
  base = `http://127.0.0.1:${server.address().port}/`;
  browser = await launchBrowser();
  console.log(`${BROWSER} ${browser.version()}`);
});

after(async () => {
  await browser?.close();
  await new Promise((r) => server?.close(r));
});

/** Runs `body` on a page of its own standing on the file, X ahead of it; its dialogs answered Cancel and counted. */
async function onFile({ name, inPage, ...options }, body) {
  const context = await browser.newContext(options);
  try {
    const page = await context.newPage();
    const errors = [];
    const dialogs = [];
    page.on("pageerror", (e) => errors.push(e.message));
    page.on("dialog", (d) => (dialogs.push(d.message()), d.dismiss()));
    await page.goto(base);
    await page.waitForFunction(() => window.t?.ready === true);
    const state = () => page.evaluate(() => window.t.state());
    /** The state once no event came for `quiet` ms (400): a loop of asks and steps would still be going, or have counted up. */
    const settled = async (quiet = 400) => {
      let n = -1;
      for (let i = 0; i < 25; i++) {
        const now = await page.evaluate(() => window.t.log.length);
        if (now === n) return state();
        n = now;
        await page.waitForTimeout(quiet);
      }
      return assert.fail(`${name}: never settled: ${JSON.stringify(await state())}`);
    };
    // The browser's own Back (its button's step through the history), or the history step a PWA's Back takes. In Firefox
    // always that step: Playwright's Back button there does not step through entries the page pushed with no one pressing.
    const back = () => (inPage || BROWSER === "firefox" ? page.evaluate(() => void history.back()) : page.goBack({ waitUntil: "commit", timeout: 5000 }).catch(() => null));
    await back();
    const start = await settled();
    assert.deepEqual([start.place, start.address, start.behind, start.ahead], ["D", "D", "T", "X"], "on the file, X ahead");
    await page.evaluate(() => void (window.t.log.length = 0));
    await body({ page, back, settled, dialogs, length: start.length });
    assert.deepEqual(errors, [], "no page error");
  } finally {
    await context.close();
  }
}
/** WebKit drops a step still to land for the next one asked. Chromium and Firefox land it first, so there it is dropped for them. */
const DROPS_STEP_BACK = BROWSER === "webkit";
/** Firefox runs a page's tasks while its `window.confirm` is open: a Back's hashchange may come before the answer. */
const HEARS_UNDER_DIALOGS = BROWSER === "firefox";
/**
 * The answer came after the Back's popstate and before that Back's own hashchange, the moment under test, and nothing
 * came but these and, on a no, the one step back onto the file: landed on either side of that hashchange (always
 * before it when `late` kept it).
 */
const between = async (page, { yes = false, late = false, dialog = false } = {}) => {
  const { log, T, D } = await page.evaluate(() => ({ log: window.t.log, T: window.t.R.hashOf(window.t.at.T), D: window.t.R.hashOf(window.t.at.D) }));
  const begun = [`popstate ${T}`, "answer"];
  const stepFirst = [...begun, `popstate ${D}`, `hashchange ${T}`, `hashchange ${D}`];
  const stepAfter = [...begun, `hashchange ${T}`, `popstate ${D}`, `hashchange ${D}`];
  const orders = yes ? [[...begun, `hashchange ${T}`]] : late ? [stepFirst] : [stepAfter, stepFirst];
  if (dialog && !late && HEARS_UNDER_DIALOGS) orders.push([`popstate ${T}`, `hashchange ${T}`, "answer", `popstate ${D}`, `hashchange ${D}`]);
  assert.ok(orders.some((o) => isDeepStrictEqual(o, log)), `answered between the Back's popstate and its hashchange: ${log.join(", ")}`);
};

/** The app's own Back asked, then answered as the browser's lands: right after the route heard its popstate. */
async function answeredMeanwhile({ page, back, settled, length }, { yes = false, late = false }) {
  await page.evaluate(({ yes, late }) => {
    window.late = late;
    window.t.hold();
    addEventListener("popstate", () => window.t.answer(yes), { once: true });
    window.t.R.back();
  }, { yes, late });
  await back();
  assert.deepEqual(await settled(), yes ? { asks: 1, place: "T", address: "T", behind: "C", ahead: "D", length, asking: false } : { asks: 1, place: "D", address: "D", behind: "T", ahead: "X", length, asking: false });
  await between(page, { yes, late });
}

/** Let go, every other entry is still its own: Back twice, then Forward past the file. */
async function walks(page, settled) {
  await page.evaluate(() => window.t.off());
  const walked = [];
  for (const by of [-1, -1, 3]) {
    await page.evaluate((by) => void history.go(by), by);
    const { address, place } = await settled();
    assert.equal(place, address, "the screen is the address's");
    walked.push(address);
  }
  assert.deepEqual(walked, ["T", "C", "X"], "the stack is as it was");
}

for (const surface of SURFACES) {
  for (const late of [false, true]) {
    test(`${surface.name}: Back over a refused save, then Cancel, asks once and leaves the stack whole${late ? ", its hashchange after the step back" : ""}`, async () => {
      await onFile(surface, async ({ page, back, settled, dialogs, length }) => {
        await page.evaluate((late) => (window.t.confirm(), void (window.late = late)), late);
        await back();
        assert.deepEqual(await settled(), { asks: 1, place: "D", address: "D", behind: "T", ahead: "X", length, asking: false });
        assert.deepEqual(dialogs, ["Leave without saving?"], "one dialog");
        await between(page, { late, dialog: true });
        await page.evaluate(() => (window.t.off(), void history.forward()));
        const on = await settled();
        assert.deepEqual([on.place, on.address, on.behind], ["X", "X", "D"], "the entry ahead is still its own");
      });
    });

    test(`${surface.name}: the app's Back answered no between the browser's popstate and its hashchange${late ? ", that after the step back" : ""}`, async () => {
      await onFile(surface, async (at) => answeredMeanwhile(at, { late }));
    });
  }

  test(`${surface.name}: a second Back landing before the step back's own hashchange asks once more, and writes over no entry`, async () => {
    await onFile(surface, async ({ page, back, settled, dialogs, length }) => {
      await page.evaluate(() => {
        window.t.confirm();
        let landed = 0;
        // The step back's popstate: its hashchange, the next once the Back's own came, kept until the second Back's.
        addEventListener("popstate", () => {
          if (++landed !== 2) return;
          const own = window.log.some((k) => k.startsWith("hashchange"));
          if (own) window.late = true;
          else addEventListener("hashchange", () => (window.late = true), { once: true });
          history.back();
        });
      });
      await back();
      assert.deepEqual(await settled(), { asks: 2, place: "D", address: "D", behind: "T", ahead: "X", length, asking: false });
      assert.equal(dialogs.length, 2, "one dialog for each Back");
      const { log, T, D } = await page.evaluate(() => ({ log: window.t.log, T: window.t.R.hashOf(window.t.at.T), D: window.t.R.hashOf(window.t.at.D) }));
      // Hashchanges come in the order of their popstates, each after its own, but nothing ties one to a later popstate.
      // The first Back's: on either side of the step back, or (a browser under load) only after the second Back, on
      // either side of the last step back. The step back's own: always after the second Back, let go with the second's,
      // on either side of the last step back.
      const begun = [
        [`popstate ${T}`, "answer", `hashchange ${T}`, `popstate ${D}`],
        [`popstate ${T}`, "answer", `popstate ${D}`, `hashchange ${T}`],
      ];
      const ended = [
        [`hashchange ${D}`, `hashchange ${T}`, `popstate ${D}`, `hashchange ${D}`],
        [`popstate ${D}`, `hashchange ${D}`, `hashchange ${T}`, `hashchange ${D}`],
      ];
      const orders = begun.flatMap((b) => ended.map((e) => [...b, `popstate ${T}`, "answer", ...e]));
      const starved = [
        [`hashchange ${T}`, ...ended[0]],
        [`hashchange ${T}`, ...ended[1]],
        [`popstate ${D}`, `hashchange ${T}`, `hashchange ${D}`, `hashchange ${T}`, `hashchange ${D}`],
      ];
      for (const e of starved) orders.push([`popstate ${T}`, "answer", `popstate ${D}`, `popstate ${T}`, "answer", ...e]);
      if (HEARS_UNDER_DIALOGS) orders.push([`popstate ${T}`, `hashchange ${T}`, "answer", `popstate ${D}`, `popstate ${T}`, `hashchange ${D}`, `hashchange ${T}`, "answer", `popstate ${D}`, `hashchange ${D}`]);
      assert.ok(orders.some((o) => isDeepStrictEqual(o, log)), `the second Back landed before the step back's own hashchange: ${log.join(", ")}`);
      await page.evaluate(() => (window.t.off(), void history.back()));
      const on = await settled();
      assert.deepEqual([on.place, on.address, on.behind, on.ahead], ["T", "T", "C", "D"], "the entry behind is still its own");
    });
  });

  for (const [how, guard] of [["at once", "refuse"], ["after a refused save", "confirm"]]) {
    test(`${surface.name}: Backs fired together, all answered no ${how}, write over no entry`, async () => {
      await onFile(surface, async ({ page, settled, length }) => {
        await page.evaluate((guard) => window.t[guard](), guard);
        for (const gap of GAPS) for (const backs of [2, 3]) {
          await page.evaluate(async ({ gap, backs }) => {
            window.t.asks = window.t.log.length = 0;
            for (let i = 0; i < backs; i++) {
              if (i && gap !== null) await new Promise((r) => setTimeout(r, gap));
              history.back();
            }
          }, { gap, backs });
          // Longer than the longest a step back is waited for before it is taken again (`RETURN_MAX_MS`, 800).
          const { asks, ...now } = await settled(900);
          const said = `${backs} Backs ${gap === null ? "in one task" : `${gap} ms apart`}: ${await page.evaluate(() => window.t.log.join(", "))}`;
          assert.deepEqual(now, { place: "D", address: "D", behind: "T", ahead: "X", length, asking: false }, said);
          assert.ok(asks >= 1 && asks <= backs, `at most one question for each, not ${asks}: ${said}`);
        }
        // Let go, every entry is still its own: Back twice, then Forward past the file.
        await page.evaluate(() => window.t.off());
        const walked = [];
        for (const by of [-1, -1, 3]) {
          await page.evaluate((by) => void history.go(by), by);
          walked.push(await settled());
        }
        assert.deepEqual(walked.map((s) => [s.place, s.address, s.behind, s.ahead]), [["T", "T", "C", "D"], ["C", "C", "#/", "T"], ["X", "X", "D", null]], "the stack is as it was");
      });
    });
  }

  test(`${surface.name}: the app's Back answered yes between the browser's popstate and its hashchange`, async () => {
    await onFile(surface, async (at) => answeredMeanwhile(at, { yes: true }));
  });

  for (const yes of [false, true]) {
    test(`${surface.name}: Compare picked while the browser's Back is asked, then ${yes ? "yes" : "no"}`, async () => {
      await onFile(surface, async ({ page, back, settled, length }) => {
        await page.evaluate(() => void window.t.hold());
        await back();
        const held = await settled();
        assert.deepEqual([held.asking, held.place, held.address], [true, "D", "T"], "asked, the browser on the thread's entry");
        await page.evaluate((yes) => {
          const { R, at, answer } = window.t;
          R.replacePlace({ ...at.D, screen: { ...at.D.screen, view: "compare" } });
          answer(yes);
        }, yes);
        const compare = await page.evaluate(() => window.t.R.hashOf({ ...window.t.at.D, screen: { ...window.t.at.D.screen, view: "compare" } }));
        assert.deepEqual(await settled(), yes ? { asks: 1, place: "T", address: "T", behind: "C", ahead: "D", length, asking: false } : { asks: 1, place: compare, address: compare, behind: "T", ahead: "X", length, asking: false });
        if (!yes) await walks(page, settled);
      });
    });
  }

  test(`${surface.name}: Compare picked right after a no, the step back still to land`, async () => {
    await onFile(surface, async ({ page, back, settled, length }) => {
      await page.evaluate(() => {
        const { R, at } = window.t;
        window.t.refuse();
        // The route's own popstate listener has run: refused, its step back asked and not landed.
        addEventListener("popstate", () => {
          window.t.on0 = R.parseHash(location.hash).screen.kind;
          R.replacePlace({ ...at.D, screen: { ...at.D.screen, view: "compare" } });
        }, { once: true });
      });
      await back();
      const now = await settled();
      assert.equal(await page.evaluate(() => window.t.on0), "thread", "picked with the browser on the thread's entry");
      const compare = await page.evaluate(() => window.t.R.hashOf({ ...window.t.at.D, screen: { ...window.t.at.D.screen, view: "compare" } }));
      assert.deepEqual(now, { asks: 1, place: compare, address: compare, behind: "T", ahead: "X", length, asking: false });
      await walks(page, settled);
    });
  });

  test(`${surface.name}: a second Back pressed while the first is asked, answered no, writes over no entry`, async () => {
    await onFile(surface, async ({ page, back, settled, length }) => {
      await page.evaluate(() => void window.t.hold());
      await back();
      await settled();
      await back();
      const held = await settled();
      assert.deepEqual([held.asks, held.asking, held.place, held.address], [1, true, "D", "C"], "one question, the browser two entries back");
      await page.evaluate(() => window.t.answer(false));
      assert.deepEqual(await settled(900), { asks: 1, place: "D", address: "D", behind: "T", ahead: "X", length, asking: false });
      await walks(page, settled);
    });
  });

  for (const [how, first, pick, want] of [
    ["a thread opened before it stays", "N", "compare", { place: "N", address: "N", behind: "D", ahead: null }],
    ["an older Compare gives way to it", "compare", "rev", { place: "rev", address: "rev", behind: "T", ahead: "X" }],
    ["the file's own address takes back an older Compare", "compare", "D", { place: "D", address: "D", behind: "T", ahead: "X" }],
  ]) {
    test(`${surface.name}: a pick made while a second Back is asked, the first's step back never landed: ${how}`, async () => {
      for (const by of [-1, -2]) await onFile(surface, async ({ page, back, settled, length }) => {
        await page.evaluate(({ first, by, drops }) => {
          const { R, at } = window.t;
          window.t.second();
          // The step back a no takes, the first step asked through `history.go`, not taken.
          if (!drops) history.go = () => void delete history.go;
          // The route's own popstate listener has run: refused, its step back asked and not landed.
          addEventListener("popstate", () => {
            if (first === "N") R.go(at.N);
            else R.replacePlace(at[first]);
            history.go(by);
          }, { once: true });
        }, { first, by, drops: DROPS_STEP_BACK });
        await back();
        const { asks, asking, place, address } = await settled();
        assert.deepEqual({ asks, asking, place, address }, { asks: 2, asking: true, place: "D", address: by === -1 ? "C" : "#/" }, "the second Back asked over the file, the first's step back never landed");
        await page.evaluate((pick) => window.t.R.replacePlace(window.t.at[pick]), pick);
        await page.evaluate((n) => void history.go(n), 1 - by);
        const home = await settled();
        assert.deepEqual([home.asks, home.asking, home.place, home.address], [2, true, "D", "D"], "still asked, the browser on the file again");
        await page.evaluate(() => window.t.answer(false));
        assert.deepEqual(await settled(900), { asks: 2, ...want, length, asking: false });
        if (first !== "N") await walks(page, settled);
      });
    });
  }
}
