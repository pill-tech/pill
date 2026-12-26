// The Deliverables screen on a hub that pages its list (`deliverables_paged`) and offers it (`feat:deliverables_full_list`,
// as every hub does unless told to leave it out): agents' pages beside deliverables, a search and a kind that reach past
// what is loaded, Load more to the list's end, a look again that keeps the depth, and a page that opens as what it is.
// Then what a cold load, a hub updated under the open screen and one told to leave it out make of it, and the filter
// under a finger. The real app on a real hub, over more than one page of rows. A Redpill hub offers the Library's grid too
// (`feat:deliverables_library_v2`), which a device sees until it picks the list: the list is picked here, and the last test
// is the grid's, over the same pages.

import { test } from "node:test";
import assert from "node:assert/strict";
import { openApp } from "./browser.mjs";
import { reloadCold } from "./cold-device.mjs";
import { cmd, rows, seedDeliverables, seedTextDeliverable } from "./deliverables-seed.mjs";

const J = JSON.stringify;
const FILLER = 110;

/** The app on a demo hub that offers what Redpill does, unless `env` says otherwise; on a device that picked the list, unless `view` does. */
async function appOn(t, opts = {}, env = { PILL_HUB_REDPILL: "1" }, view = "list") {
  const had = process.env.PILL_DEMO_HUB_ENV;
  process.env.PILL_DEMO_HUB_ENV = J(env);
  try {
    const app = await openApp({ bare: true, width: 1440, height: 900, hover: true, ...opts, signal: t.signal });
    if (view) await app.run(`(localStorage.setItem("pill.deliverables.view", ${J(view)}), true)`);
    return app;
  } finally {
    if (had === undefined) delete process.env.PILL_DEMO_HUB_ENV;
    else process.env.PILL_DEMO_HUB_ENV = had;
  }
}
const names = `[...document.querySelectorAll('.dlx .dlx-n')].map((n) => n.textContent)`;
const more = `document.querySelector('.dlx .dlx-more .u-btn')`;
const kinds = `[...document.querySelectorAll('.dlx .dlx-k > button')].map((b) => b.textContent.trim())`;
const said = `[...document.querySelectorAll('.dlx .dlx-note')].map((n) => n.textContent.trim())`;
const choosing = (kind) => `([...document.querySelectorAll('.dlx .dlx-k > button')].find((b) => b.textContent.trim() === ${J(kind)}).click(), true)`;
/** What the list scrolls in. */
const scroller = `(() => { let e = document.querySelector('.dlx .dlx-l'); while (e && !(e.scrollHeight > e.clientHeight + 1 && /auto|scroll/.test(getComputedStyle(e).overflowY))) e = e.parentElement; return e ?? document.scrollingElement; })()`;
const page = (app, project, title, more = {}) => cmd(app.hub, "page.create", { project, title, kind: "markdown", content: `# ${title}\n`, ...more });
/** Two projects on a bare hub, by id. */
function seeded(app) {
  cmd(app.hub, "harness.add", { name: "claude-code", version: "1" });
  return ["Launch", "Quiet"].map((name) => {
    cmd(app.hub, "project.create", { name });
    return rows(app.hub, "project").find((p) => p.name === name).id;
  });
}
const finger = async (app) => {
  await app.send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 5 });
  await app.send("Emulation.setEmulatedMedia", { features: [{ name: "hover", value: "none" }, { name: "any-hover", value: "none" }, { name: "pointer", value: "coarse" }, { name: "any-pointer", value: "coarse" }] });
};

test("pages and deliverables in one list: searched, narrowed and read to its end on the hub", { timeout: 420_000 }, async (t) => {
  const app = await appOn(t);
  try {
    const [launch, quiet] = seeded(app);
    // The oldest two, one of each, then more than a page of others over them.
    page(app, launch, "Founding charter", { content: "# Founding charter\n\nWhat we set out to do.\n" });
    seedTextDeliverable(app.hub, { name: "founding-brief.md", mime: "text/markdown", text: "# Brief\n" });
    for (let i = 0; i < FILLER; i++) page(app, launch, `Status note ${i}`);
    page(app, quiet, "Quiet board", { content: "<h1>Quiet</h1>", kind: "html" });
    seedDeliverables(app.hub);
    const charter = rows(app.hub, "page").find((p) => p.title === "Founding charter").id;
    const TOTAL = FILLER + 4;

    await app.until(`__pill.the().status.caughtUp`, 30_000);
    assert.equal(await app.run(`__pill.the().hasFeature("deliverables_paged")`), true, "the hub says it pages the list");
    await app.run(`(() => {
      const c = __pill.the(), read = c.read.bind(c);
      window.__asked = [];
      window.__refuse = "";
      window.__slow = {};
      c.read = (name, args) => {
        if (name !== "deliverables.list" || args?.thread || args?.node) return read(name, args);
        window.__asked.push(args);
        if (window.__refuse && window.__refuse in args) return Promise.reject(new Error("refused"));
        const wait = Object.entries(window.__slow).find(([arg]) => arg in args)?.[1] ?? 0;
        return new Promise((r) => setTimeout(r, wait)).then(() => read(name, args));
      };
      return true;
    })()`);
    const open = async (project, count) => {
      await app.run(`__pill.go({ project: ${J(project)}, screen: { kind: "deliverables" } })`);
      await app.until(`${names}.length === ${count}`, 25_000).catch(async () => assert.fail(`${count} rows: ${J(await app.run(`[${names}.length, document.querySelector('.dlx')?.textContent.slice(0, 200), window.__asked.at(-1)]`))}`));
    };
    const search = (q) => app.run(`(() => { const i = document.querySelector('.dlx .dlx-q input'); i.focus(); i.value = ${J(q)}; i.dispatchEvent(new InputEvent('input', { bubbles: true })); return true; })()`);
    const choose = (kind) => app.run(choosing(kind));
    /** Every frame from here: whether the search box ever went or lost the caret, and the list ever read as empty. */
    const watch = () =>
      app.run(`(() => { const box = document.querySelector('.dlx .dlx-q input'); box.focus(); const w = (window.__watch = { on: true, frames: 0, lost: 0, blurred: 0, empty: 0 });
        const step = () => { if (!w.on) return; w.frames++; const now = document.querySelector('.dlx .dlx-q input'); if (now !== box) w.lost++; if (document.activeElement !== box) w.blurred++; if (document.querySelector('.dlx').textContent.includes('Nothing delivered yet') || !document.querySelector('.dlx .dlx-n')) w.empty++; requestAnimationFrame(step); };
        window.__step = step; return true; })()`);
    const watched = async (what, focus) => {
      const w = await app.run(`(() => { const w = window.__watch; w.on = false; return w; })()`);
      assert.ok(w.frames > 5, `${what}: watched ${J(w)}`);
      assert.deepEqual([w.lost, w.empty, focus ? w.blurred : 0], [0, 0, 0], `${what}: the search box stays, and the list with it ${J(w)}`);
    };
    const settled = (want) => app.until(`JSON.stringify(${names}.sort()) === ${J(J([...want].sort()))}`, 10_000).catch(async () => assert.fail(`${J(want)}: ${J(await app.run(`[${names}.slice(0, 5), document.querySelector('.dlx .nil')?.textContent, window.__asked.at(-1)]`))}`));

    await open(null, 100);
    const top = await app.run(names);
    assert.deepEqual([top[0], top[1], top[2]], ["Q4 budget.xlsx", "Quiet board", `Status note ${FILLER - 1}`], "newest first, both kinds in one order");
    assert.deepEqual(await app.run(kinds), ["All", "Documents", "Web", "Data", "Media", "Code", "Files"], "each kind, while there is more to read");
    assert.equal(await app.run(`document.querySelectorAll('.dlx .dlx-note').length`), 0, "nothing said of a cut: Load more says it");

    // Past what is loaded: the hub finds them.
    await search("FOUNDING");
    await settled(["Founding charter", "founding-brief.md"]);
    await search("charter founding");
    await settled(["Founding charter"]);
    await app.run(`(document.querySelector('.dlx .dlx-r').click(), true)`);
    await app.until(`location.hash.includes(${J(charter)}) && document.body.textContent.includes('What we set out to do.')`, 20_000);
    await open(null, 100);
    await search("nothing like it");
    await app.until(`document.querySelector('.dlx .nil')?.textContent === 'No match'`, 10_000);
    // A paste past the longest search the hub reads, an emoji right on the cut: whole or not at all, never half of it
    // (which the hub reads as no frame of its own, and drops the line at each ask).
    const lines = await app.run(`(window.__lines = 0, __pill.the().onLineOpen(() => window.__lines++), window.__asked.length)`);
    await search("a".repeat(499) + "\u{1F600}\u{1F600}");
    await app.until(`window.__asked.length > ${lines} && [...(window.__asked.at(-1).query ?? "")].length === 500`, 5_000);
    await app.until(`document.querySelector('.dlx .nil')?.textContent === 'No match'`, 10_000);
    await new Promise((r) => setTimeout(r, 2500));
    assert.deepEqual(await app.run(`[window.__asked.at(-1).query.endsWith("\u{1F600}"), __pill.the().status.line, window.__lines, document.querySelector('.dlx .nil')?.textContent, ${said}]`), [true, "open", 0, "No match", []], "answered, the line never dropped");
    await search("nothing like it");
    await app.until(`document.querySelector('.dlx .nil')?.textContent === 'No match' && window.__asked.at(-1).query === 'nothing like it'`, 10_000);
    // Cleared, while the hub takes its time: the whole list is back at once, the box and its caret never gone.
    await app.run(`(window.__slow = { include_pages: 600 }, true)`);
    await watch();
    await search("");
    await app.run(`(requestAnimationFrame(() => requestAnimationFrame(window.__step)), true)`);
    await app.until(`${names}.length === 100 && !!${more}`, 400);
    await new Promise((r) => setTimeout(r, 900));
    await watched("a search of nothing cleared", true);
    await app.run(`(window.__slow = {}, true)`);
    await choose("Data");
    await settled(["Q4 budget.xlsx"]);
    // A choice the hub does not answer is counted among the whole list, never among the last choice's one row.
    await app.run(`(window.__refuse = "include_pages", true)`);
    await choose("Documents");
    await app.until(`${said}.includes("Couldn't refresh this list") && ${said}.includes("From the newest 100")`, 10_000).catch(async () => assert.fail(J(await app.run(said))));
    await choose("Media");
    await app.until(`document.querySelector('.dlx .nil')?.textContent === 'No match in the newest 100'`, 10_000);
    await choose("All");
    await app.until(`${names}.length === 100 && ${J(`["Couldn't refresh this list"]`)} === JSON.stringify(${said})`, 10_000).catch(async () => assert.fail(J(await app.run(`[${names}.length, ${said}]`))));
    await app.run(`(window.__refuse = "", true)`);
    await choose("Web");
    await settled(["Quiet board"]);
    await choose("Media");
    await app.until(`document.querySelector('.dlx .nil')?.textContent === 'No match'`, 10_000);
    assert.equal(await app.run(`${kinds}.length`), 7, "the kinds stay while one of nothing is chosen");
    await app.run(`(window.__slow = { include_pages: 600 }, true)`);
    await watch();
    await choose("All");
    await app.run(`(requestAnimationFrame(() => requestAnimationFrame(window.__step)), true)`);
    await app.until(`${names}.length === 100`, 400);
    await new Promise((r) => setTimeout(r, 900));
    await watched("a kind of nothing let go", false);

    // A page on its way: the button waits with the focus kept, and holds up no other list's.
    await app.run(`(window.__slow = { cursor: 2500 }, ${more}.focus(), ${more}.click(), true)`);
    await app.until(`${more}.getAttribute('aria-busy') === 'true'`, 2_000);
    assert.deepEqual(await app.run(`[${more}.disabled, ${more}.getAttribute('aria-disabled'), document.activeElement === ${more}]`), [false, "true", true]);
    await choose("Documents");
    await app.until(`!!${more} && ${names}.every((n) => n !== 'Quiet board')`, 2_000);
    assert.deepEqual(await app.run(`[${more}.getAttribute('aria-disabled'), ${more}.getAttribute('aria-busy')]`), [null, null], "Load more of the documents is its own");
    await new Promise((r) => setTimeout(r, 2600));
    await app.run(`(window.__slow = {}, true)`);
    // The page came under the list it was asked for, though another was on screen.
    await choose("All");
    await app.until(`${names}.length === ${TOTAL} && !${more}`, 10_000);
    await app.run(`(__pill.go({ project: null, screen: { kind: "none" } }), true)`);
    await app.until(`!document.querySelector('.dlx')`, 5_000);
    await open(null, 100);

    // On to the end: refused once, said under the button, and asked again.
    const at = await app.run(`(() => { const b = ${more}.getBoundingClientRect(); return b.left; })()`);
    await app.run(`(window.__refuse = "cursor", ${more}.click(), true)`);
    await app.until(`document.querySelector('.dlx .dlx-more [role=status]')?.textContent.trim() === "Couldn't load more"`, 10_000);
    const [left, bottom, top_] = await app.run(`(() => { const b = ${more}.getBoundingClientRect(), s = document.querySelector('.dlx .dlx-more [role=status]').getBoundingClientRect(); return [b.left, b.bottom, s.top]; })()`);
    assert.ok(Math.abs(left - at) <= 0.5 && top_ >= bottom, `the button where it was, the words under it ${J([at, left, bottom, top_])}`);
    assert.equal(await app.run(`${names}.length`), 100, "what was read stays");
    await app.run(`(window.__refuse = "", ${more}.click(), true)`);
    await app.until(`${names}.length === ${TOTAL} && !${more}`, 15_000);
    const whole = await app.run(names);
    assert.deepEqual([new Set(whole).size, whole.slice(-2).sort()], [TOTAL, ["Founding charter", "founding-brief.md"].sort()], "each once, the oldest last");

    // Read again (the line back) after a delivery: it stands on top, and the depth stays.
    page(app, launch, "Fresh off the press");
    const before = await app.run(`window.__asked.length`);
    await app.run(`(__pill.line.open(), true)`);
    await app.until(`${names}[0] === "Fresh off the press" && ${names}.length === ${TOTAL + 1}`, 15_000);
    assert.ok((await app.run(`window.__asked.length`)) - before <= 2, "one look for one line, never one for each word of the sync");

    // The line down as a search goes out: what is held narrows, and says what it is.
    await app.run(`(window.__refuse = "query", true)`);
    await search("status note 10");
    await app.until(`[...document.querySelectorAll('.dlx .dlx-note')].some((n) => n.textContent.trim() === "Couldn't refresh this list")`, 10_000);
    assert.ok((await app.run(names)).every((n) => n.startsWith("Status note 10")), "narrowed all the same");
    await app.run(`(window.__refuse = "", true)`);
    await search("");

    // A project's own alone; and a short list offers only its kinds, and no more.
    await open(quiet, 1);
    assert.deepEqual(await app.run(`[${names}, ${kinds}, !!${more}]`), [["Quiet board"], [], false]);
  } finally {
    await app.close();
  }
});

test("opened cold at its address, over a page of rows: Load more is there each time, and each row says its thread", { timeout: 420_000 }, async (t) => {
  const app = await appOn(t);
  try {
    const [launch, quiet] = seeded(app);
    // More threads elsewhere than a working set holds of a project not on screen: the oldest are not on this device.
    const titles = [...Array(24)].map((_, i) => `Study ${String(i).padStart(2, "0")}`);
    for (const title of [...titles, ""]) cmd(app.hub, "thread.create", { project: quiet, ...(title ? { title } : {}), harness: "claude-code" });
    const threads = rows(app.hub, "thread").filter((t) => t.project === quiet);
    for (const t of threads) page(app, quiet, `From ${t.title || "no name"}`, { thread: t.id });
    for (let i = 0; i < FILLER; i++) page(app, launch, `Status note ${i}`);
    await app.until(`__pill.the().status.caughtUp`, 30_000);
    await app.run(`(location.hash = '#/deliverables', true)`);
    await app.until(`${names}.length === 100 && !!${more}`, 25_000);
    for (let time = 1; time <= 5; time++) {
      if (time === 1) await reloadCold(app);
      else await app.renew();
      await app.until(`location.hash === '#/deliverables' && window.__pill?.the?.().status?.caughtUp && ${names}.length > 0`, 60_000);
      await new Promise((r) => setTimeout(r, 1500));
      assert.deepEqual(await app.run(`[${names}.length, !!${more}, ${said}]`), [100, true, []], `cold, time ${time}`);
    }
    await app.run(`(${more}.click(), true)`);
    await app.until(`${names}.length === ${FILLER + threads.length} && !${more}`, 15_000);
    const from = `Object.fromEntries([...document.querySelectorAll('.dlx .dlx-r')].filter((r) => r.querySelector('.dlx-n').textContent.startsWith('From ')).map((r) => [r.querySelector('.dlx-n').textContent, r.querySelector('.dlx-f')?.textContent ?? '']))`;
    const want = Object.fromEntries(threads.map((t) => [`From ${t.title || "no name"}`, t.title || "Untitled discussion"]));
    await app.until(`Object.values(${from}).every(Boolean)`, 15_000).catch(async () => assert.fail(J(await app.run(from))));
    assert.deepEqual(await app.run(from), want);
  } finally {
    await app.close();
  }
});

test("a hub updated under the open screen: one told to leave it out keeps the list as it was, one that offers it reads all of it on, and one that reads no pages is asked for none", { timeout: 420_000 }, async (t) => {
  const app = await appOn(t, { restartable: true }, { PILL_HUB_FEATURES: "-deliverables_full_list" });
  try {
    const [launch] = seeded(app);
    for (let i = 0; i < FILLER; i++) page(app, launch, `Status note ${i}`);
    seedTextDeliverable(app.hub, { name: "launch-plan.md", mime: "text/markdown", text: "# Plan\n" });
    seedDeliverables(app.hub);
    const TOTAL = FILLER + 2;
    await app.until(`__pill.the().status.caughtUp`, 30_000);
    assert.equal(await app.run(`__pill.the().hasFeature("deliverables_paged") && !__pill.the().hasFeature("feat:deliverables_full_list")`), true, "a hub told to leave it out reads the list so, and does not offer it");
    await app.run(`(window.__samePage = true, location.hash = '#/deliverables', true)`);
    const plain = async (when) => {
      await app.until(`JSON.stringify(${names}) === ${J(J(["Q4 budget.xlsx", "launch-plan.md"]))}`, 25_000).catch(async () => assert.fail(`${when}: ${J(await app.run(`${names}.slice(0, 5)`))}`));
      assert.equal(await app.run(`!!${more}`), false, when);
    };
    const paged = async (when) => {
      await app.until(`${names}.length === 100 && !!${more}`, 40_000).catch(async () => assert.fail(`${when}: ${J(await app.run(`[${names}.length, !!${more}, ${said}]`))}`));
      await new Promise((r) => setTimeout(r, 1500));
      assert.deepEqual(await app.run(`[${names}.length, !!${more}, window.__samePage]`), [100, true, true], when);
    };
    await plain("left out");
    // Blank is as if it were not set: what a Stable hub offers with nothing told.
    await app.restartHub("0.1.1+abc123", { PILL_HUB_FEATURES: " " });
    await paged("offered on Stable");

    // The same hub as one from before `deliverables_paged`, then updated to say it.
    await app.run(`(() => {
      const c = __pill.the(), told = [...c.statusListeners];
      window.__before = true;
      const as = (s) => (window.__before ? { ...s, features: (s.features ?? []).filter((f) => f !== "deliverables_paged") } : { ...s });
      c.statusListeners.clear();
      for (const fn of told) c.statusListeners.add((s) => fn(as(s)));
      window.__tell = () => { for (const fn of [...c.statusListeners]) fn(c.status); return true; };
      return window.__tell();
    })()`);
    await plain("a hub from before it");
    await app.run(`(window.__before = false, window.__tell())`);
    await paged("and updated");
    await app.run(`(${more}.click(), true)`);
    await app.until(`${names}.length === ${TOTAL} && !${more}`, 15_000);

    await app.restartHub("0.1.1+abc123");
    await plain("left out again");
  } finally {
    await app.close();
  }
});

test("the kinds offered for the first time as a second one is delivered: who reads further down stays there", { timeout: 240_000 }, async (t) => {
  const app = await appOn(t);
  try {
    const [launch] = seeded(app);
    for (let i = 0; i < 60; i++) page(app, launch, `Status note ${i}`);
    await app.until(`__pill.the().status.caughtUp`, 30_000);
    await app.run(`__pill.go({ project: ${J(launch)}, screen: { kind: "deliverables" } })`);
    await app.until(`${names}.length === 60`, 25_000);
    assert.equal(await app.run(`!!document.querySelector('.dlx .dlx-k')`), false, "one kind: nothing to choose");
    await app.run(`(${scroller}.scrollTop = 1200, true)`);
    await new Promise((r) => setTimeout(r, 300));
    assert.ok((await app.run(`${scroller}.scrollTop`)) >= 1190, "scrolled down");
    page(app, launch, "Launch board", { content: "<h1>Board</h1>", kind: "html" });
    await app.run(`(__pill.line.open(), true)`);
    await app.until(`${names}.length === 61 && !!document.querySelector('.dlx .dlx-k')`, 15_000);
    await new Promise((r) => setTimeout(r, 700));
    const at = await app.run(`${scroller}.scrollTop`);
    assert.ok(at >= 1190 && at <= 1320, `where it was read, less the row come over it: ${at}`);
  } finally {
    await app.close();
  }
});

test("the grid over a paged list: a page is drawn from its words, Load more goes on, and a search finds what came out of a thread", { timeout: 300_000 }, async (t) => {
  const app = await appOn(t, {}, { PILL_HUB_REDPILL: "1" }, "");
  try {
    const [launch] = seeded(app);
    cmd(app.hub, "thread.create", { project: launch, title: "Harbour survey", harness: "claude-code" });
    const thread = rows(app.hub, "thread").find((t) => t.title === "Harbour survey").id;
    for (let i = 0; i < FILLER; i++) page(app, launch, `Status note ${i}`);
    page(app, launch, "Depths, by the hour", { thread, content: "# Depths\n\nLowest at six, and a metre over it by nine.\n" });
    page(app, launch, "Launch board", { kind: "html", content: "<title>Board</title><style>h1{font-size:60px}</style><h1>42 checks green</h1><script>document.title='ran'</script><img src=https://leak.example/a.png>" });
    seedTextDeliverable(app.hub, { name: "Tide table.md", mime: "text/markdown", text: "# Tides\n\nTwice a day.\n" });
    const TOTAL = FILLER + 3;
    await app.until(`__pill.the().status.caughtUp`, 30_000);
    await app.run(`(() => { const c = __pill.the(), read = c.read.bind(c), get = c.page.bind(c); window.__got = []; window.__pages = []; c.read = (name, args) => (name === "deliverables.get" && window.__got.push(args.deliverable), read(name, args)); c.page = (id, version) => (window.__pages.push(id), get(id, version)); return true; })()`);
    await app.run(`__pill.go({ project: ${J(launch)}, screen: { kind: "deliverables" } })`);
    await app.until(`document.querySelectorAll('.dlx .dlx-c').length === 100 && !!${more}`, 25_000);
    const tile = (name) => `[...document.querySelectorAll('.dlx .dlx-c')].find((e) => e.querySelector('.dlx-n').textContent === ${J(name)})`;
    const drawn = (name) => app.until(`!!${tile(name)}?.querySelector('.dlx-show[data-drawn]')`, 20_000);
    for (const name of ["Depths, by the hour", "Launch board", "Tide table.md"]) await drawn(name);
    assert.deepEqual(await app.run(`[${tile("Depths, by the hour")}.querySelector('.sp-title').textContent, ${tile("Depths, by the hour")}.querySelector('.dlx-plate').textContent.trim()]`), ["Depths", "11 words"]);
    // A web page is the picture of itself any file's is: nothing in it ran, and nothing it names was asked for.
    assert.deepEqual(await app.run(`[${tile("Launch board")}.querySelector('.sp-address').textContent, ${tile("Launch board")}.querySelector('.sp-site > img').src.slice(0, 5), document.querySelectorAll('.dlx iframe').length]`), ["Board", "blob:", 0]);
    assert.equal(await app.run(`performance.getEntriesByType("resource").filter((r) => r.name.includes("leak.example")).length`), 0);
    assert.ok(await app.run(`window.__got.every((id) => id.startsWith("del_"))`), "a page is never asked for as a deliverable");
    assert.ok((await app.run(`window.__pages.length`)) < 60, "only the pages near the screen are read");
    // What it is searched by: names on the hub, and the threads of what is held.
    const search = (q) => app.run(`(() => { const i = document.querySelector('.dlx .dlx-q input'); i.focus(); i.value = ${J(q)}; i.dispatchEvent(new InputEvent('input', { bubbles: true })); return true; })()`);
    await search("harbour");
    await app.until(`${J(J(["Depths, by the hour"]))} === JSON.stringify(${names})`, 10_000).catch(async () => assert.fail(J(await app.run(`${names}.slice(0, 5)`))));
    await search("");
    await app.until(`${names}.length === 100`, 10_000);
    await app.run(`(${more}.click(), true)`);
    await app.until(`document.querySelectorAll('.dlx .dlx-c').length === ${TOTAL} && !${more}`, 15_000);
    await app.run(`(${tile("Depths, by the hour")}.querySelector('.dlx-cb').click(), true)`);
    await app.until(`location.hash.includes("/page/") && document.body.textContent.includes('a metre over it by nine')`, 20_000);
  } finally {
    await app.close();
  }
});

for (const [device, width, height] of [["iPad", 834, 1194], ["phone", 390, 844]]) {
  test(`${device}: the kinds fade where there are more, the chosen one is in view, and rows stand even`, { timeout: 240_000 }, async (t) => {
    const app = await appOn(t, { width, height, hover: false });
    try {
      await finger(app);
      const [launch] = seeded(app);
      cmd(app.hub, "thread.create", { project: launch, title: "Launch week", harness: "claude-code" });
      const thread = rows(app.hub, "thread").find((t) => t.title === "Launch week").id;
      for (let i = 0; i < FILLER; i++) page(app, launch, `Status note ${i}`, i % 2 ? { thread } : {});
      await app.until(`__pill.the().status.caughtUp`, 30_000);
      await app.run(`__pill.go({ project: ${J(launch)}, screen: { kind: "deliverables" } })`);
      await app.until(`${names}.length === 100 && ${kinds}.length === 7 && document.querySelectorAll('.dlx .dlx-f').length === 50`, 25_000);
      await new Promise((r) => setTimeout(r, 400));
      const strip = `document.querySelector('.dlx .dlx-k')`;
      const at = () =>
        app.run(`(() => { const s = ${strip}, r = s.getBoundingClientRect(), on = s.querySelector('[aria-checked="true"]').getBoundingClientRect(), css = getComputedStyle(s);
          return { more: s.scrollWidth - s.clientWidth, start: s.hasAttribute('data-more-start'), end: s.hasAttribute('data-more-end'), fades: [css.getPropertyValue('--_fade-s').trim(), css.getPropertyValue('--_fade-e').trim()], in: on.left >= r.left - 0.5 && on.right <= r.right + 0.5, chosen: s.querySelector('[aria-checked="true"]').textContent.trim() }; })()`);
      const first = await at();
      const fits = device === "iPad";
      assert.deepEqual([first.more <= 1, first.start, first.end, first.fades], fits ? [true, false, false, ["0px", "0px"]] : [false, false, true, ["0px", "32px"]], J(first));
      await app.run(choosing("Files"));
      await new Promise((r) => setTimeout(r, 500));
      const last = await at();
      assert.deepEqual([last.chosen, last.in, last.start, last.end], ["Files", true, !fits, false], J(last));
      await app.run(choosing("All"));
      await app.until(`${names}.length === 100`, 10_000);
      // Another kind chosen from further down: the strip moves, the page never.
      await app.run(`(${scroller}.scrollTop = 600, true)`);
      await new Promise((r) => setTimeout(r, 200));
      await app.run(choosing("Documents"));
      await new Promise((r) => setTimeout(r, 700));
      const kept = await app.run(`${scroller}.scrollTop`);
      assert.ok(Math.abs(kept - 600) <= 60, `the page stays where it was read: ${kept}`);
      // Right to left, the last kind is brought in the same.
      await app.run(`(document.documentElement.dir = 'rtl', true)`);
      await app.run(choosing("All"));
      await new Promise((r) => setTimeout(r, 400));
      await app.run(choosing("Files"));
      await new Promise((r) => setTimeout(r, 500));
      const turned = await at();
      assert.deepEqual([turned.chosen, turned.in, turned.start, turned.end], ["Files", true, !fits, false], `right to left ${J(turned)}`);
      await app.run(`(document.documentElement.removeAttribute('dir'), true)`);
      await app.run(choosing("All"));
      await app.until(`${names}.length === 100`, 10_000);
      const heights = await app.run(`[...new Set([...document.querySelectorAll('.dlx .dlx-r')].map((r) => Math.round(r.getBoundingClientRect().height * 10) / 10))]`);
      assert.deepEqual(heights, [fits ? 48 : 56], "a row with a source and one without are as tall");
      const tools = await app.run(`(() => { const box = (q) => { const r = document.querySelector(q).getBoundingClientRect(); return { h: r.height, w: r.width }; }; const q = getComputedStyle(document.querySelector('.dlx .dlx-q')); return { q: box('.dlx .dlx-q'), k: box('.dlx .dlx-k'), border: q.borderTopWidth }; })()`);
      assert.equal(tools.border, "0px", `the search is filled to its own edge ${J(tools)}`);
      assert.ok(tools.q.h >= 44, `a finger's target ${J(tools)}`);
    } finally {
      await app.close();
    }
  });
}
