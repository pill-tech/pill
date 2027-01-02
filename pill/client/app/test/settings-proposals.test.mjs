// The Settings redesign, pressed as a person would on the real app: a real hub, the demo's stand-in node and the
// realistic workspace. S1: the column stands still, and every row ends one way. S2: machines are one list. S3: a mark
// for each area and project. S4: search, on a desktop, an iPad and a phone, with nothing at a find's end. S5: a long
// page's sections, and where a page opens and is come back to. S6: Sidebar's switches. S7: short choices on the row. S8: an integration's access. S10: a search
// handed to an agent, only where the hub offers it. S11: Sign in on a harness's row. And a choice taken offers no Undo.
//
//   CHROME=… node --test test/settings-proposals.test.mjs   (needs pill/target/release/pill-hub and a vite build)
import { after, before, test } from "node:test";
import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { existsSync } from "node:fs";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";

const HUB = resolve(dirname(fileURLToPath(import.meta.url)), "../../../target/release/pill-hub");
const live = existsSync(HUB) && !!process.env.CHROME;
const opts = { skip: !live && "needs CHROME and the release pill-hub", timeout: 300_000 };
const J = JSON.stringify;
const wait = (ms) => new Promise((r) => setTimeout(r, ms));
const rows = (kind) => JSON.parse(execFileSync(HUB, ["get", "rows", J({ kind }), "--data", app.hub]).toString()).result.map((r) => r.row);
const cmd = (name, args) => JSON.parse(execFileSync(HUB, ["cmd", name, J(args), "--data", app.hub]).toString());
const until = async (ok, what, ms = 10_000) => {
  const end = Date.now() + ms;
  while (!ok()) {
    if (Date.now() > end) throw new Error(`not in time: ${what}`);
    await wait(100);
  }
};
let app;
const open = async (path, title) => {
  await app.run(`(location.hash = ${J(`#/settings/${path}`)}, true)`);
  await app.until(`document.querySelector('.us-main .u-bar-t')?.textContent.trim() === ${J(title)}`, 20_000);
  await wait(400);
};
const key = async (k) => {
  await app.send("Input.dispatchKeyEvent", { type: "keyDown", key: k, code: k });
  await app.send("Input.dispatchKeyEvent", { type: "keyUp", key: k, code: k });
  await wait(80);
};
const FIELD = `document.querySelector(':is(.us-side, .us-root) input[aria-label="Search settings"]')`;
const search = async (words) => {
  await app.run(`(${FIELD}.focus(), ${FIELD}.select(), true)`);
  if (words) await app.send("Input.insertText", { text: words });
  else await key("Escape");
  await wait(300);
};
const on = `(document.activeElement?.querySelector('.us-side-t') ?? document.activeElement)?.textContent.trim() ?? ''`;

const ASK = "settings_search_ask_agent";
/** Aborted as the file ends, so the app its tests share is stopped even where one timed out. */
const stop = new AbortController();
/** The app on a demo hub told `env` more, up until `signal`. */
const appOn = async (env, signal) => {
  const { openApp } = await import("./browser.mjs");
  const had = process.env.PILL_DEMO_HUB_ENV;
  process.env.PILL_DEMO_HUB_ENV = J(env);
  try {
    const a = await openApp({ width: 1440, height: 900, hover: true, realistic: true, quiet: true, signal });
    await a.until(`typeof __pill !== 'undefined' && !!__pill.the().status?.device`, 60_000);
    return a;
  } finally {
    if (had === undefined) delete process.env.PILL_DEMO_HUB_ENV;
    else process.env.PILL_DEMO_HUB_ENV = had;
  }
};
const FRAMES = { desktop: [1440, 900, false], iPad: [834, 1194, true], phone: [390, 844, true] };
/** A 13-inch iPad, where General's "Snooze intervals" is on the screen with the page at its top (on the iPad above it is under the fold). */
const TALL = { "iPad Pro": [1024, 1366, true] };
/** The same page at another frame, a finger's or a mouse's. */
const frameAs = async (name, path = "general") => {
  const [width, height, finger] = { ...FRAMES, ...TALL }[name];
  await app.send("Emulation.setTouchEmulationEnabled", finger ? { enabled: true, maxTouchPoints: 5 } : { enabled: false });
  await app.send("Emulation.setEmulatedMedia", { features: finger ? [{ name: "hover", value: "none" }, { name: "pointer", value: "coarse" }, { name: "any-hover", value: "none" }, { name: "any-pointer", value: "coarse" }] : [] });
  await app.send("Emulation.setDeviceMetricsOverride", { width, height, deviceScaleFactor: 0, mobile: name === "phone" });
  await app.run(`(location.hash = ${J(name === "phone" ? "#/settings" : `#/settings/${path}`)}, true)`);
  await app.until(`!!${FIELD}?.getClientRects().length && (document.documentElement.dataset.uAt === 'phone') === ${name === "phone"}`, 20_000);
  await wait(500);
};

/** A press at the middle of `el` (an expression), a finger's or a mouse's: on whatever is drawn there. */
const press = async (el, finger) => {
  const at = await app.run(`(() => { const e = ${el}; e.scrollIntoView({ block: 'center' }); const r = e.getBoundingClientRect(); return { x: r.left + r.width / 2, y: r.top + r.height / 2 }; })()`);
  if (finger) {
    await app.send("Input.dispatchTouchEvent", { type: "touchStart", touchPoints: [at] });
    await app.send("Input.dispatchTouchEvent", { type: "touchEnd", touchPoints: [] });
  } else for (const type of ["mousePressed", "mouseReleased"]) await app.send("Input.dispatchMouseEvent", { type, ...at, button: "left", clickCount: 1 });
};

before(async () => {
  if (!live) return;
  // No Appearance area, on any release track: General keeps the mode's own row, the short choice S6 and S7 press.
  app = await appOn({ PILL_HUB_FEATURES: "-appearance_customization" }, stop.signal);
}, { timeout: 180_000 });
after(async () => {
  await app?.close();
  stop.abort();
});

test("Approvals, Merge drafts, Time zone and Days begin in: a choice is kept by the hub, and offers no Undo", opts, async () => {
  await open("general", "General");
  const ws = () => rows("workspace")[0];
  // Every word a toast said while the choices were made, however briefly it stood.
  await app.run(`(() => { window.__said = []; new MutationObserver(() => { for (const t of document.querySelectorAll('.u-toasts')) { const w = t.textContent.trim(); if (w) window.__said.push(w); } }).observe(document.body, { childList: true, subtree: true, characterData: true }); return true; })()`);
  const row = (name) => `[...document.querySelectorAll('.us-page .us-row')].find((r) => r.querySelector('.us-row-n')?.textContent.trim() === ${J(name)})`;
  const choose = async (name, field) => {
    await app.until(`!!${row(name)}?.querySelector('select:not(:disabled)')`, 15_000);
    const was = J(ws()[field] ?? null);
    await app.run(`(() => { const s = ${row(name)}.querySelector('select'); s.value = [...s.options].find((o) => o.value !== s.value && !o.disabled).value; s.dispatchEvent(new Event('change', { bubbles: true })); return true; })()`);
    await until(() => J(ws()[field] ?? null) !== was, `the hub takes ${name}`);
  };
  // The sheet names a zone by its city; the row then says its offset today beside it ("Tokyo GMT+9").
  const chooseLong = async (name, city) => {
    await app.until(`!!${row(name)} && !${row(name)}.disabled`, 15_000);
    await app.run(`(${row(name)}.click(), true)`);
    const pick = `[...document.querySelectorAll('.us-checks[aria-label=${J(name)}] button')].find((b) => b.querySelector('.us-row-n').textContent.trim() === ${J(city)})`;
    await app.until(`!!${pick}`, 10_000);
    await app.run(`(${pick}.click(), true)`);
    await app.until(`!document.querySelector('.us-checks') && ${row(name)}.querySelector('.us-row-v').textContent.trim().startsWith(${J(`${city} GMT`)}) && !${row(name)}.getAttribute('aria-busy')`, 10_000);
  };
  await open("agents", "Agents");
  await choose("Approvals", "asks_first");
  await open("general", "General");
  await choose("Merge drafts", "drafts_window");
  await chooseLong("Time zone", "Tokyo");
  await until(() => ws().timezone === "Asia/Tokyo", "the hub takes Time zone");
  await chooseLong("Days begin in", "Paris");
  await wait(1200);
  assert.deepEqual(await app.run(`window.__said.filter((w) => /undo/i.test(w))`), [], "no toast offers Undo");
  assert.equal(await app.run(`[...document.querySelectorAll('button')].some((b) => /^undo\b/i.test(b.textContent.trim()))`), false, "and nothing else on the screen does");
});

test("S1: the column starts at one place on a long page and a short one; a resource everyone uses says Everyone", opts, async () => {
  const start = `Math.round(document.querySelector('.us-page .us-sec-h h2').getBoundingClientRect().left * 10) / 10`;
  await open("general", "General");
  const long = await app.run(start);
  await open("skills", "Skills");
  assert.equal(await app.run(start), long);
  cmd("resource.add", { name: "GPU box", at_once: 2 });
  await open("general", "General");
  const gpu = `[...document.querySelectorAll('.us-page .us-row')].find((r) => r.querySelector('.us-row-n')?.textContent.trim() === 'GPU box')`;
  await app.until(`!!${gpu}`, 15_000);
  assert.equal(await app.run(`${gpu}.querySelector('.us-row-v').textContent.trim()`), "Everyone");
});

test("S2: machines are one list under one line of column names, Pause and Turn off behind More, and the row opens its machine", opts, async () => {
  await open("places", "Places");
  const list = `document.querySelector('.pls-nodes .nds')`;
  await app.until(`${list}?.querySelectorAll('li.ndr').length > 1`, 15_000);
  assert.deepEqual(await app.run(`[...${list}.querySelectorAll(':scope > li.ndh')].map((h) => [...h.children].map((c) => c.textContent.trim()).filter(Boolean))`), [["Threads", "Heartbeat", "State"]]);
  assert.deepEqual(await app.run(`[...${list}.querySelectorAll('button')].map((b) => b.textContent.trim()).filter((w) => /^(Pause|Resume|Turn off)$/.test(w))`), [], "none stands on a row");
  const edges = await app.run(`['threads', 'state'].map((f) => new Set([...${list}.querySelectorAll('.ndf[data-f="' + f + '"] .ndf-v')].map((e) => Math.round(e.getBoundingClientRect().left))).size)`);
  assert.deepEqual(edges, [1, 1], "each column starts at one place");
  // A machine that takes no threads: "Off" under Threads, and said whole on an iPad's line, which has no column names.
  const off = (cell) => `[...${list}.querySelectorAll('li.ndr')].flatMap((r) => [...r.querySelectorAll(${J(cell)})]).filter((e) => e.getClientRects().length).map((e) => e.textContent.trim())`;
  assert.ok((await app.run(off('.ndf[data-f="threads"] .ndf-v'))).includes("Off"));
  await frameAs("iPad", "places");
  await app.until(`${off(".ndf-in")}.length > 1`, 10_000);
  const said = await app.run(off(".ndf-in"));
  assert.ok(said.includes("Threads off") && !said.includes("Off"), J(said));
  // The phone's row says it too, and its facts keep to one line, clear of the state over them.
  await frameAs("phone");
  await app.run(`(location.hash = '#/settings/places', true)`);
  await app.until(`${list}?.querySelectorAll('li.ndr-p').length > 1`, 15_000);
  const lines = await app.run(`[...${list}.querySelectorAll('li.ndr-p')].map((r) => { const at = (e) => e.getBoundingClientRect(); const facts = [...r.querySelectorAll('.pmeta > *')].filter((e) => e.getClientRects().length); const s = at(r.querySelector('.pst-w')); return { says: facts.map((e) => e.textContent.trim()), tops: new Set(facts.map((e) => Math.round(at(e).top))).size, under: facts.every((e) => at(e).top >= s.bottom - 1), apart: at(r.querySelector('.pnm-h > .one')).right <= s.left }; })`);
  assert.ok(lines.some((l) => l.says.includes("Threads off")) && lines.every((l) => l.tops <= 1 && l.under && l.apart), J(lines));
  await frameAs("desktop", "places");
  await app.until(`${list}?.querySelectorAll('li.ndr').length > 1`, 15_000);
  const more = `${list}.querySelector('li.ndr .us-more')`;
  await app.run(`((${more}.matches('button') ? ${more} : ${more}.querySelector('button')).click(), true)`);
  await app.until(`(() => { const w = [...document.querySelectorAll('[role=menuitem], [role=menu] button')].map((b) => b.textContent.trim()); return w.some((x) => /^Pause/.test(x)) && w.some((x) => /^Turn off/.test(x)); })()`, 10_000);
  await key("Escape");
  await wait(300);
  assert.ok(await app.run(`[...document.querySelectorAll('.us-page .us-sec')].find((s) => s.dataset.secName === 'Hub').textContent.includes('Where new runs start')`), "where runs start is a row of the hub's");
});

test("S2: on a desktop and an iPad a machine's row opens it from any cell, reaches over no other row, and More only opens its menu", opts, async () => {
  const list = `document.querySelector('.pls-nodes .nds')`;
  const row = `${list}.querySelector('li.ndr:has(.us-more)')`;
  const menu = `[...document.querySelectorAll('[role=menuitem], [role=menu] button')].map((b) => b.textContent.trim())`;
  try {
    for (const [frame, cells] of [["desktop", ["threads", "beat", "state"]], ["iPad", ["state"]]]) {
      const finger = FRAMES[frame][2];
      await frameAs(frame);
      for (const cell of cells) {
        await open("places", "Places");
        await app.until(`!!${list} && !!${row}`, 15_000);
        const node = await app.run(`${row}.dataset.node`);
        await press(`${row}.querySelector('.ndf[data-f="${cell}"] .ndf-v')`, finger);
        await app.until(`location.hash === ${J(`#/settings/places/${node}`)}`, 5_000).catch(() => assert.fail(`${frame}: a press on ${cell} did not open the machine`));
      }
      await open("places", "Places");
      await app.until(`!!${list} && !!${row}`, 15_000);
      // Just inside a row's top and foot, what is pressed is that row's own.
      const edges = await app.run(`[...${list}.querySelectorAll('li.ndr')].flatMap((li) => { li.scrollIntoView({ block: 'center' }); const r = li.getBoundingClientRect(); const s = li.querySelector('.ndf[data-f="state"]').getBoundingClientRect(); return [r.top + 2, r.bottom - 2].map((y) => document.elementFromPoint(s.left + 4, y)?.closest('li.ndr') === li); })`);
      assert.ok(edges.length > 2 && edges.every(Boolean), `${frame}: ${J(edges)}`);
      await press(`${row}.querySelector('.us-more')`, finger);
      await app.until(`${menu}.some((w) => /^Turn off/.test(w))`, 10_000);
      assert.equal(await app.run(`location.hash`), "#/settings/places", `${frame}: More opens no page`);
      await key("Escape");
      await wait(400);
    }
  } finally {
    await frameAs("desktop");
  }
});

test("S3: every area and every project on the list has its mark, and their names share one line", opts, async () => {
  await open("general", "General");
  const marks = await app.run(`[...document.querySelectorAll('.us-side .us-side-row')].filter((b) => b.getClientRects().length).map((b) => [b.querySelector('.us-side-t')?.textContent.trim() ?? b.textContent.trim(), !!b.querySelector('.us-side-ic'), Math.round(b.querySelector('.us-side-t')?.getBoundingClientRect().left ?? -1)])`);
  assert.ok(marks.length > 11, J(marks));
  assert.deepEqual(marks.filter(([, mark]) => !mark), []);
  assert.equal(new Set(marks.map(([, , left]) => left)).size, 1, J(marks));
});

/** The finds on the screen, a group each: its name, and each row's own words beside every word it shows. */
const FOUND = `[...document.querySelectorAll('.us-find :is(.us-side-g, .us-sec)')].map((g) => ({
  group: g.querySelector('h2, h3').textContent.trim(),
  rows: [...g.querySelectorAll('button')].filter((b) => !b.matches('.us-side-more') && !b.closest('.us-find-more')).map((b) => ({ name: b.querySelector('.us-side-t, .us-row-n').textContent.trim(), all: b.textContent.trim(), end: b.querySelector('.us-row-v, .us-side-why')?.textContent.trim() ?? null })),
  more: g.querySelector('.us-side-more, .us-find-more button')?.textContent.trim() ?? null,
}))`;

test("S4: on a desktop, an iPad and a phone a find is its name alone, those named so come first, and a long area folds", opts, async () => {
  const named = (word) => (r) => new RegExp(`(^|[^\\p{L}\\p{N}])${word}`, "iu").test(r.name);
  try {
    for (const frame of Object.keys(FRAMES)) {
      await frameAs(frame);
      let aside = 0;
      let folded = 0;
      for (const word of ["key", "vault", "data"]) {
        await search(word);
        const found = await app.run(FOUND);
        assert.ok(found.length > 0, `${frame}, ${word}`);
        for (const g of found) {
          for (const r of g.rows) assert.deepEqual([r.all, r.end], [r.name, null], `${frame}, ${word}, ${g.group}: nothing stands at a find's end`);
          const at = g.rows.map(named(word));
          assert.deepEqual(at, [...at].sort((a, b) => Number(b) - Number(a)), `${frame}, ${word}, ${g.group}: its name first ${J(g.rows)}`);
          aside += at.filter((n) => !n).length;
          if (g.more) {
            folded += 1;
            assert.equal(g.rows.length, 4, `${frame}, ${word}, ${g.group}`);
            assert.match(g.more, /^\d+ more$/);
          } else assert.ok(g.rows.length <= 5, `${frame}, ${word}, ${g.group}`);
        }
        const lead = found.map((g) => g.rows.some(named(word)) || named(word)({ name: g.group }));
        assert.deepEqual(lead, [...lead].sort((a, b) => Number(b) - Number(a)), `${frame}, ${word}: areas with a name found first ${J(found)}`);
      }
      assert.ok(aside > 0, `${frame}: something was found by a word its name does not say`);
      assert.ok(folded > 0, `${frame}: a long area folded`);
      assert.equal(await app.run(`document.querySelectorAll('.us-side-why').length`), 0, frame);
      await search("data platform");
      assert.ok((await app.run(FOUND)).some((g) => g.group === "Projects" && g.rows.some((r) => r.name === "Data Platform")), `${frame}: a project is found`);
      await search("");
    }
  } finally {
    await frameAs("desktop");
  }
});

test("S4: the arrows walk the finds, more unfolds where it stood, and Enter opens the first", opts, async () => {
  await open("general", "General");
  await search("key");
  const count = `document.querySelectorAll('.us-find .us-side-row').length`;
  const some = await app.run(count);
  const next = await app.run(`(() => { const m = document.querySelector('.us-find .us-side-more'); m.focus(); m.click(); return [...document.querySelectorAll('.us-find button')].indexOf(m); })()`);
  await wait(200);
  assert.ok((await app.run(count)) > some, "more unfolds the rest");
  assert.equal(await app.run(`[...document.querySelectorAll('.us-find button')].indexOf(document.activeElement)`), next, "the focus is on the first row it brought");
  await search("data");
  const names = await app.run(`[...document.querySelectorAll('.us-find .us-side-row')].map((b) => (b.querySelector('.us-side-t') ?? b).textContent.trim())`);
  await key("ArrowDown");
  assert.equal(await app.run(on), names[0]);
  await key("ArrowDown");
  assert.equal(await app.run(on), names[1]);
  await key("ArrowUp");
  await key("ArrowUp");
  assert.equal(await app.run(`document.activeElement === ${FIELD}`), true, "up from the first is the field again");
  await search("voice");
  await key("Enter");
  await app.until(`location.hash === '#/settings/voice'`, 10_000);
});

/** What has the keyboard, kept to be known again: the same element, never one drawn in its place. */
const KEPT = `document.activeElement === window.__kept`;
const keep = () => app.run(`(window.__kept = document.activeElement, window.__kept !== document.body)`);

test("S4: a project written while a find has the keyboard leaves it there, and the arrows go on", opts, async () => {
  const project = rows("project").find((p) => p.name === "Data Platform").id;
  const rename = (name) => cmd("project.rename", { project, name });
  const finds = `[...document.querySelectorAll('.us-find button')]`;
  const at = `${finds}.indexOf(document.activeElement)`;
  const shows = (name) => app.until(`${finds}.some((b) => b.textContent.trim() === ${J(name)})`, 10_000);
  try {
    for (const frame of Object.keys(FRAMES)) {
      await frameAs(frame);
      await search("data");
      await shows("Data Platform");
      await key("ArrowDown");
      assert.equal(await app.run(at), 0, frame);
      assert.ok(await keep());
      rename("Data Platform Two");
      await shows("Data Platform Two");
      assert.ok(await app.run(KEPT), `${frame}: another project's write moved the keyboard`);
      await key("ArrowDown");
      assert.equal(await app.run(at), 1, `${frame}: the arrows go on`);
      // The one that is written has it too.
      await app.run(`(${finds}.find((b) => b.textContent.trim() === 'Data Platform Two').focus(), true)`);
      assert.ok(await keep());
      rename("Data Platform");
      await shows("Data Platform");
      assert.ok(await app.run(KEPT), `${frame}: its own write moved the keyboard`);
      await search("");
    }
  } finally {
    rename("Data Platform");
    await frameAs("desktop");
  }
});

test("S10: a search handed to an agent opens a new thread that holds the words, and sends nothing", opts, async () => {
  await open("general", "General");
  const before = rows("thread").length;
  await search("quieter weekends");
  await app.run(`(document.querySelector('.us-side-ask').click(), true)`);
  await app.until(`!location.hash.startsWith('#/settings') && document.body.innerText.includes('Quieter weekends') && document.body.innerText.includes('Not sent')`, 15_000);
  await wait(1500);
  assert.equal(rows("thread").length, before, "no thread is made before Start");
});

test("S10: a hub told to leave it out ends a search with what it found", opts, async () => {
  assert.equal(await app.run(`__pill.the().status.features.includes('feat:${ASK}')`), true, "every hub offers it");
  const offering = app;
  const ASKS = `[...document.querySelectorAll('.us-side-ask, .us-find-ask')].length + [...document.querySelectorAll('.us-find button')].filter((b) => /Ask an agent/.test(b.textContent)).length`;
  try {
    for (const frame of Object.keys(FRAMES)) {
      await frameAs(frame);
      await search("quieter weekends");
      assert.ok((await app.run(ASKS)) > 0, `${frame}: offered`);
      await search("");
    }
    await frameAs("desktop");
    app = await appOn({ PILL_HUB_FEATURES: `-${ASK}` }, stop.signal);
    assert.equal(await app.run(`__pill.the().status.features.includes('feat:${ASK}')`), false);
    for (const frame of Object.keys(FRAMES)) {
      await frameAs(frame);
      await search("quieter weekends");
      assert.equal(await app.run(`document.querySelector('.us-find').innerText.trim()`), "Nothing found", frame);
      await search("voice");
      assert.ok((await app.run(FOUND)).length > 0, frame);
      assert.equal(await app.run(ASKS), 0, frame);
      await search("");
    }
  } finally {
    if (app !== offering) await app.close();
    app = offering;
  }
});

test("S5: a long page lists its sections, a press goes to one; a short page lists none", opts, async () => {
  const cobalt = rows("project").find((p) => p.name === "Cobalt").id;
  await open(`projects/${cobalt}`, "Cobalt");
  const sub = (n) => `[...document.querySelectorAll('.us-side-sub')].find((b) => b.textContent.trim() === ${J(n)})`;
  await app.until(`!!${sub("Wiki review")}`, 10_000);
  await app.run(`(${sub("Wiki review")}.click(), true)`);
  await wait(900);
  const top = await app.run(`[...document.querySelectorAll('.pjp h2')].find((h) => h.textContent.trim() === 'Wiki review').getBoundingClientRect().top`);
  assert.ok(top >= 0 && top < 120, `Wiki review is at the top: ${top}`);
  assert.equal(await app.run(`${sub("Wiki review")}.getAttribute('aria-current')`), "location");
  // Its project written while a section's name has the keyboard: it stays on it.
  await app.run(`(${sub("Wiki review")}.focus(), true)`);
  assert.ok(await keep());
  try {
    cmd("project.rename", { project: cobalt, name: "Cobalt Two" });
    await app.until(`[...document.querySelectorAll('.us-side-row .us-side-t')].some((e) => e.textContent.trim() === 'Cobalt Two')`, 10_000);
    await wait(300);
    assert.ok(await app.run(KEPT), "the project's own write moved the keyboard");
  } finally {
    cmd("project.rename", { project: cobalt, name: "Cobalt" });
  }
  await app.until(`[...document.querySelectorAll('.us-side-row .us-side-t')].some((e) => e.textContent.trim() === 'Cobalt')`, 10_000);
  // Left for another page, its sections go with it: none is drawn a frame under the next.
  await app.run(`(() => { window.__late = null; const look = () => { if (document.querySelector('.us-main .u-bar-t')?.textContent.trim() === 'Skills') window.__late ??= document.querySelectorAll('.us-side-sub').length; else requestAnimationFrame(look); }; requestAnimationFrame(look); return true; })()`);
  await open("skills", "Skills");
  await wait(600);
  assert.equal(await app.run(`window.__late`), 0, "the page before's sections were drawn under this one");
  assert.equal(await app.run(`document.querySelectorAll('.us-side-sub').length`), 0);
});

test("S5: the section being read is heavier than the rest, and none moves as another is", opts, async () => {
  const cobalt = rows("project").find((p) => p.name === "Cobalt").id;
  await open(`projects/${cobalt}`, "Cobalt");
  await app.until(`document.querySelectorAll('.us-side-sub[aria-current]').length === 1`, 10_000);
  const look = `[...document.querySelectorAll('.us-side-sub')].map((b) => ({ name: b.textContent.trim(), on: b.hasAttribute('aria-current'), weight: getComputedStyle(b).fontWeight, top: b.offsetTop, height: b.offsetHeight }))`;
  const names = (await app.run(look)).map((b) => b.name);
  let stood = null;
  for (const name of names) {
    await app.run(`([...document.querySelectorAll('.us-side-sub')].find((b) => b.textContent.trim() === ${J(name)}).click(), true)`);
    await app.until(`document.querySelector('.us-side-sub[aria-current]')?.textContent.trim() === ${J(name)}`, 5_000);
    const now = await app.run(look);
    assert.deepEqual(now.map((b) => b.weight), now.map((b) => (b.on ? "600" : "500")), name);
    const at = now.map((b) => [b.name, b.top, b.height]);
    assert.deepEqual(at, (stood ??= at), `${name}: a name moved`);
  }
});

// Every page of Settings scrolls in one pane: each starts at its top, and Back is to where the page was left.
const TOP = `Math.round(document.querySelector('.us-main').scrollTop)`;
/** The pane scrolled `by` px (or to its foot), its place told once the page has had a frame to hear of it. */
const scrollBy = (by = 99_999) => app.run(`(async () => { document.querySelector('.us-main').scrollTo(0, ${by}); await new Promise((r) => setTimeout(r, 150)); return ${TOP}; })()`);
const goBack = async (title) => {
  await app.run(`(history.back(), true)`);
  await app.until(`document.querySelector('.us-main .u-bar-t')?.textContent.trim() === ${J(title)}`, 10_000);
  await wait(1_300);
};
/** The first control of the page on show whose words start so (never one in its bar). */
const rowOf = (words) => `[...document.querySelectorAll('.us-page :is(button, a[href])')].find((b) => !b.closest('.u-bar') && b.getClientRects().length && b.textContent.trim().startsWith(${J(words)}))`;
/**
 * Pressed where it stands, into the page inside: where the page was left. Never brought to the middle first (`press`):
 * the keyboard given back to the row would then scroll the page to that same place, with nothing restored.
 */
const pressAsIs = async (row, finger, what) => {
  const at = await app.run(`(() => { const e = ${row}; if (!e) return null; const r = e.getBoundingClientRect(); const x = r.left + r.width / 2, y = r.top + r.height / 2; return { x, y, left: ${TOP}, seen: r.top >= 0 && r.bottom <= innerHeight && e.contains(document.elementFromPoint(x, y)), title: document.querySelector('.us-main .u-bar-t').textContent.trim() }; })()`);
  assert.ok(at?.seen, `${what}: its row is in view as the page stands: ${J(at)}`);
  if (finger) {
    await app.send("Input.dispatchTouchEvent", { type: "touchStart", touchPoints: [{ x: at.x, y: at.y }] });
    await app.send("Input.dispatchTouchEvent", { type: "touchEnd", touchPoints: [] });
  } else for (const type of ["mousePressed", "mouseReleased"]) await app.send("Input.dispatchMouseEvent", { type, x: at.x, y: at.y, button: "left", clickCount: 1 });
  await app.until(`(document.querySelector('.us-main .u-bar-t')?.textContent.trim() ?? ${J(at.title)}) !== ${J(at.title)}`, 10_000);
  await wait(300);
  assert.equal(await app.run(TOP), 0, `${what}: the page inside starts at its top`);
  return at.left;
};
/** Back on the page left at `left`: there again, the row that led on with the keyboard and in view. */
const stands = async (row, left, what) => {
  const at = await app.run(`(() => { const e = ${row}; const r = e?.getBoundingClientRect(); return { top: ${TOP}, on: !!e && document.activeElement === e, seen: !!r && r.top >= 0 && r.bottom <= innerHeight }; })()`);
  assert.deepEqual(at, { top: left, on: true, seen: true }, what);
};
const LICENSES = `document.querySelector('.us-page button.us-row[data-detail-key="general:licenses"]')`;
const PROJECTS = `[...document.querySelectorAll('.us-page button.us-row[data-detail-key^="notify-project:"]')]`;

test("a page opened from far down another starts at its top, whatever its area; Back is to where the page was left, on the row that led on", opts, async () => {
  const [cobalt, notes] = ["Cobalt", "Field notes"].map((n) => rows("project").find((p) => p.name === n).id);
  try {
    for (const frame of ["desktop", "iPad", "phone"]) {
      await frameAs(frame);
      // From one page to every other, each time from its foot. (Skills first: the frame before ended on General, far down,
      // and the page already on show stays where it is.)
      await open("skills", "Skills");
      let far = 0;
      for (const [path, title] of [["general", "General"], [`projects/${cobalt}`, "Cobalt"], [`projects/${notes}`, "Field notes"], ["agents", "Agents"], ["models", "Models"], ["models/prices", "Model prices"], ["notifications", "Notifications"], ["voice", "Voice"], ["places", "Places"], ["integrations", "Integrations"], ["updates", "Updates"], ["memory", "Memory"], ["devices", "Devices"], ["general", "General"]]) {
        await open(path, title);
        assert.equal(await app.run(TOP), 0, `${frame}: ${title} starts at its top`);
        if ((await scrollBy()) > 200) far++;
      }
      assert.ok(far >= 4, `${frame}: ${far} pages were left far down`);
      // Into a page inside it, and Back.
      const was = await pressAsIs(LICENSES, frame !== "desktop", `${frame}: General`);
      assert.ok(was > 200, `${frame}: General was far down (${was})`);
      await scrollBy(400);
      await goBack("General");
      await stands(LICENSES, was, `${frame}: General`);
    }
    // The phone's list of areas is a page too: Back from an area is to where it was read to.
    await frameAs("phone");
    assert.equal(await app.run(TOP), 0, "the list starts at its top");
    const list = await scrollBy(300);
    assert.ok(list > 100, `the list scrolls (${list})`);
    await app.run(`([...document.querySelectorAll('.us-root button.us-row')].find((b) => b.textContent.includes('Devices')).click(), true)`);
    await app.until(`document.querySelector('.us-main .u-bar-t')?.textContent.trim() === 'Devices'`, 10_000);
    await wait(300);
    assert.equal(await app.run(TOP), 0, "Devices starts at its top");
    await goBack("Settings");
    assert.equal(await app.run(TOP), list, "the list stands where it was left");
  } finally {
    await frameAs("desktop");
  }
});

test("Back is to where the page was left though its rows come in after it: Voice, Notifications, General, Models and Places", opts, async () => {
  const [last, first] = [`${PROJECTS}.at(-1)`, `${PROJECTS}[0]`];
  const trips = {
    desktop: [["voice", "Voice", rowOf("Names and terms")], ["notifications", "Notifications", last], ["notifications", "Notifications", first, 120], ["models", "Models", rowOf("Model prices")], ["places", "Places", rowOf("Providers and")]],
    iPad: [["general", "General", rowOf("Snooze intervals")], ["notifications", "Notifications", last], ["notifications", "Notifications", first, 120], ["models", "Models", rowOf("Model prices")]],
    phone: [["voice", "Voice", rowOf("Names and terms")], ["notifications", "Notifications", last], ["models", "Models", rowOf("Model prices")], ["places", "Places", rowOf("Providers and")]],
  };
  try {
    for (const [frame, all] of Object.entries(trips)) {
      await frameAs(frame);
      for (const [path, title, row, under] of all) {
        const what = `${frame}: ${title}${under ? ", its row near the top" : ""}`;
        await open("skills", "Skills");
        await open(path, title);
        await app.until(`!!${row}`, 15_000);
        await wait(600);
        // From its foot, or with the row that leads on `under` px down the pane.
        await scrollBy(under ? await app.run(`Math.round(${TOP} + ${row}.getBoundingClientRect().top - document.querySelector('.us-main').getBoundingClientRect().top - ${under})`) : undefined);
        const was = await pressAsIs(row, frame !== "desktop", what);
        assert.ok(was > 0, `${what} was read down`);
        await goBack(title);
        await stands(row, was, what);
      }
    }
  } finally {
    await frameAs("desktop");
  }
});

test("a page read to its foot once and opened again is at its top, and Back to it is too, not to where it was the time before", opts, async () => {
  try {
    for (const [frame, path, title, row] of [["desktop", "places", "Places", `document.querySelector('.pls-nodes li.ndr button.pnm-in')`], ["desktop", "models", "Models", rowOf("Antigravity")], ["iPad", "models", "Models", rowOf("Antigravity")], ["iPad Pro", "general", "General", rowOf("Snooze intervals")], ["phone", "models", "Models", rowOf("Antigravity")]]) {
      const what = `${frame}: ${title}`;
      await frameAs(frame, "skills");
      await open(path, title);
      await app.until(`!!${row}`, 15_000);
      await wait(600);
      assert.ok((await scrollBy()) > 0, `${what} was read down`);
      await open("skills", "Skills");
      await open(path, title);
      await app.until(`!!${row}`, 15_000);
      assert.equal(await pressAsIs(row, frame !== "desktop", what), 0, `${what} opened at its top`);
      await goBack(title);
      await stands(row, 0, what);
    }
    // Settings with no area named is General, opened afresh: no step back up to it.
    for (const frame of ["desktop", "iPad"]) {
      await frameAs(frame);
      assert.ok((await scrollBy()) > 0, `${frame}: General was read down`);
      await open("models", "Models");
      await app.run(`(location.hash = '#/settings', true)`);
      await app.until(`document.querySelector('.us-main .u-bar-t')?.textContent.trim() === 'General'`, 10_000);
      await wait(1_300);
      assert.equal(await app.run(TOP), 0, `${frame}: Settings opens at its top`);
    }
  } finally {
    await frameAs("desktop");
  }
});

test("Back from an area opened from the list gives the keyboard to the page's name, never to what was last pressed on the page", opts, async () => {
  // A choice already taken, so nothing changes; and the list's own row pressed without the keyboard, as Safari and an iPad do.
  const taken = `document.querySelector('.us-page .u-seg > button:is([aria-checked=true], [aria-pressed=true])')`;
  await open("skills", "Skills");
  await open("general", "General");
  await app.until(`!!${taken}`, 15_000);
  await app.run(`(${taken}.focus(), ${taken}.click(), true)`);
  await app.run(`([...document.querySelectorAll('.us-side .us-side-row')].find((b) => b.textContent.trim() === 'Notifications').click(), true)`);
  await app.until(`document.querySelector('.us-main .u-bar-t')?.textContent.trim() === 'Notifications' && document.activeElement?.textContent.trim() === 'Notifications'`, 10_000);
  await goBack("General");
  await app.until(`!!${taken}`, 10_000);
  await wait(1_300);
  assert.deepEqual(await app.run(`[document.activeElement === ${taken}, ${on}]`), [false, "General"]);
});

test("an area picked in the sidebar from a page inside it opens at its top, whether or not the press takes the focus; Back after it still restores", opts, async () => {
  const GENERAL = `[...document.querySelectorAll('.us-side .us-side-row')].find((b) => b.textContent.trim() === 'General')`;
  const middle = `(() => { const r = ${GENERAL}.getBoundingClientRect(); return { x: r.left + r.width / 2, y: r.top + r.height / 2 }; })()`;
  // Safari (the Mac app, an iPad) gives a pressed button no focus: played by taking it away before the app hears the click.
  await app.run(`(window.noFocus = (e) => e.target.closest?.('button, a[href]')?.blur(), true)`);
  try {
    for (const frame of ["desktop", "iPad"]) {
      for (const focus of [true, false]) {
        const what = `${frame}, the press ${focus ? "takes the focus" : "takes no focus"}`;
        await frameAs(frame, "skills");
        await app.run(`(${focus ? "remove" : "add"}EventListener('click', noFocus, true), true)`);
        await open("general", "General");
        await scrollBy();
        assert.ok((await pressAsIs(LICENSES, frame !== "desktop", what)) > 200, `${what}: General was far down`);
        const { x, y } = await app.run(middle);
        if (frame === "iPad") {
          await app.send("Input.dispatchTouchEvent", { type: "touchStart", touchPoints: [{ x, y }] });
          await app.send("Input.dispatchTouchEvent", { type: "touchEnd", touchPoints: [] });
        } else for (const type of ["mousePressed", "mouseReleased"]) await app.send("Input.dispatchMouseEvent", { type, x, y, button: "left", clickCount: 1 });
        await app.until(`document.querySelector('.us-main .u-bar-t')?.textContent.trim() === 'General'`, 10_000);
        for (const ms of [300, 1_300]) {
          await wait(ms);
          assert.equal(await app.run(TOP), 0, `${what}: General opens at its top`);
        }
        assert.equal(await app.run(`document.activeElement === ${focus ? GENERAL : "document.querySelector('.us-main .u-bar-t')"}`), true, `${what}: the keyboard is on ${focus ? "the row pressed" : "the page's name"}`);
        // The pick is of that page once: gone into again, Back is to where it was left.
        await scrollBy();
        const was = await pressAsIs(LICENSES, frame !== "desktop", what);
        await goBack("General");
        await stands(LICENSES, was, `${what}: Back`);
      }
    }
  } finally {
    await app.run(`(removeEventListener('click', noFocus, true), true)`);
    await frameAs("desktop");
  }
});

test("Settings opened by its keys or the member's name, from a page inside General, is General at its top; Back to Settings still restores", opts, async () => {
  const NAME = `document.querySelector('.sft button.wsb')`;
  const ways = {
    "its keys": async () => {
      for (const type of ["rawKeyDown", "keyUp"]) await app.send("Input.dispatchKeyEvent", { type, key: ",", code: "Comma", windowsVirtualKeyCode: 188, modifiers: 2 });
    },
    "the member's name": async (finger) => {
      const at = await app.run(`(() => { const r = ${NAME}.getBoundingClientRect(); const x = r.left + 20, y = r.top + r.height / 2; return { x, y, seen: ${NAME}.contains(document.elementFromPoint(x, y)) }; })()`);
      assert.ok(at.seen, "the member's name can be pressed");
      if (finger) {
        await app.send("Input.dispatchTouchEvent", { type: "touchStart", touchPoints: [{ x: at.x, y: at.y }] });
        await app.send("Input.dispatchTouchEvent", { type: "touchEnd", touchPoints: [] });
      } else for (const type of ["mousePressed", "mouseReleased"]) await app.send("Input.dispatchMouseEvent", { type, x: at.x, y: at.y, button: "left", clickCount: 1 });
    },
  };
  const red = [];
  try {
    for (const frame of ["desktop", "iPad"]) {
      for (const [way, opened] of Object.entries(ways)) {
        const what = `${frame}, ${way}`;
        const finger = frame !== "desktop";
        await frameAs(frame, "skills");
        await open("general", "General");
        await scrollBy();
        assert.ok((await pressAsIs(LICENSES, finger, what)) > 200, `${what}: General was far down`);
        await opened(finger);
        await app.until(`location.hash === '#/settings' && document.querySelector('.us-main .u-bar-t')?.textContent.trim() === 'General'`, 10_000);
        for (const ms of [300, 1_300]) {
          await wait(ms);
          const top = await app.run(TOP);
          if (top !== 0) red.push(`${what}: General is at ${top}, ${ms}ms on`);
        }
        // A step back to that same address is a step back up: where it was left, on the row that led on.
        await scrollBy();
        const was = await pressAsIs(LICENSES, finger, what);
        assert.ok(was > 200, `${what}: Settings was far down`);
        await goBack("General");
        assert.equal(await app.run(`location.hash`), "#/settings", what);
        await stands(LICENSES, was, `${what}: Back`);
      }
    }
    assert.deepEqual(red, [], "General opens at its top");
  } finally {
    await frameAs("desktop");
  }
});

test("a row pressed before Settings was left is not gone back to once Settings is opened again", opts, async () => {
  try {
    for (const frame of ["desktop", "iPad", "phone"]) {
      await frameAs(frame, "skills");
      await open("general", "General");
      await scrollBy();
      const was = await pressAsIs(LICENSES, frame !== "desktop", frame);
      await goBack("General");
      await stands(LICENSES, was, `${frame}: while Settings is up, Back is on the row`);
      await app.run(`(location.hash = '#/files', true)`);
      await app.until(`!document.querySelector('.us-page')`, 10_000);
      await wait(500);
      // Another page inside General by its address, never by a row of General's; then General.
      await open("general/snooze", "Snooze intervals");
      await open("general", "General");
      await wait(1_300);
      assert.deepEqual(await app.run(`[${TOP}, document.activeElement === ${LICENSES}]`), [0, false], `${frame}: General is at its top, the row pressed before without the keyboard`);
    }
  } finally {
    await frameAs("desktop");
  }
});

test("on a phone with its slides on, Back out of Settings lets go of the row pressed there too", opts, async () => {
  // The page slides out as a picture of itself that is still in the document as Settings goes: never taken for a page on show.
  const SETTLED = `!document.querySelector('.u-tx-scrim, .u-tx-ghost, .u-tx-dock, .u-tx-plate, .u-tx-still, [data-tx-in], [data-tx-left]') && !document.getAnimations().some((a) => a.id === 'n9b' && a.playState === 'running')`;
  const leave = async (how, hash) => {
    await app.run(`(${how}, true)`);
    await app.until(`location.hash === ${J(hash)}`, 10_000);
    await wait(600);
    await app.until(SETTLED, 10_000);
  };
  const exits = {
    "to the list, then Files": async () => {
      await leave("history.back()", "#/settings");
      await leave("location.hash = '#/files'", "#/files");
    },
    "to Files, the screen before": () => leave("history.back()", "#/files"),
  };
  const got = {};
  try {
    await frameAs("phone");
    await app.run(`(window.__slid = { n: 0, seen: new MutationObserver((rs) => { for (const r of rs) for (const n of r.addedNodes) if (n.nodeType === 1 && n.matches('.u-tx-ghost') && n.querySelector('.us-page:not(.us-root)')) __slid.n++; }) }, __slid.seen.observe(document.documentElement, { childList: true, subtree: true }), true)`);
    for (const [exit, out] of Object.entries(exits)) {
      await app.run(`(location.hash = ${J(exit.startsWith("to the list") ? "#/settings" : "#/files")}, true)`);
      await wait(600);
      await open("general", "General");
      await scrollBy();
      const was = await pressAsIs(LICENSES, true, exit);
      await goBack("General");
      await stands(LICENSES, was, `${exit}: while Settings is up, Back is on the row`);
      await app.run(`(__slid.n = 0, globalThis.__PILL_MOTION__ = true)`);
      await out();
      await app.run(`(globalThis.__PILL_MOTION__ = false, true)`);
      const slid = await app.run(`__slid.n`);
      await app.until(`!document.querySelector('.us-page')`, 10_000);
      await wait(500);
      await open("general/snooze", "Snooze intervals");
      await open("general", "General");
      await wait(1_300);
      const [top, onRow] = await app.run(`[${TOP}, document.activeElement === ${LICENSES}]`);
      got[exit] = { slid, top, onRow };
    }
    for (const [exit, { slid }] of Object.entries(got)) assert.ok(slid > 0, `${exit}: the page was seen sliding out: ${J(got)}`);
    for (const [exit, { top, onRow }] of Object.entries(got)) assert.deepEqual([top, onRow], [0, false], `${exit}: General is at its top, the row pressed before without the keyboard: ${J(got)}`);
  } finally {
    await app.run(`(window.__slid?.seen.disconnect(), globalThis.__PILL_MOTION__ = false, true)`);
    await frameAs("desktop");
  }
});

test("a page being put back where it was left gives way to the wheel, and to a row the search brings into view", opts, async () => {
  const last = `${PROJECTS}.at(-1)`;
  await open("notifications", "Notifications");
  await app.until(`!!${last}`, 15_000);
  await wait(600);
  await scrollBy();
  const was = await pressAsIs(last, false, "Notifications");
  await app.run(`(history.back(), true)`);
  await app.until(`document.querySelector('.us-main .u-bar-t')?.textContent.trim() === 'Notifications' && ${TOP} > 400`, 10_000);
  await app.send("Input.dispatchMouseEvent", { type: "mouseWheel", x: 900, y: 450, deltaX: 0, deltaY: -300 });
  await wait(1_500);
  const at = await app.run(TOP);
  assert.ok(at > 0 && at < was - 150, `the wheel's scroll stands: ${at}, left at ${was}`);
  // Picked from a page inside General, a setting of General's opens General afresh (never a step back up to it), on its row.
  await open("general", "General");
  await scrollBy();
  const far = await pressAsIs(LICENSES, false, "General");
  await search("time zone");
  await key("Enter");
  await app.until(`document.querySelector('.us-main .u-bar-t')?.textContent.trim() === 'General'`, 10_000);
  await wait(1_500);
  const zoneNow = () => app.run(`(() => { const r = ${rowOf("Time zone")}.getBoundingClientRect(); return { top: ${TOP}, seen: r.top >= 0 && r.bottom <= innerHeight }; })()`);
  const zone = await zoneNow();
  assert.ok(zone.seen && zone.top < far, `Time zone is in view: ${J(zone)}, General was left at ${far}`);
  // Gone back up to and still held there, a find pressed with no hand heard, as a screen reader presses: a click alone. A
  // row is drawn in the very frame the find is scrolled to (the pane grows before the hold hears that scroll), which the
  // hold would take for the row's doing and put General back over the find: it has let go by then.
  await open("skills", "Skills");
  await open("general", "General");
  await scrollBy();
  const held = await pressAsIs(LICENSES, false, "General again");
  await search("time zone");
  const FIND = `[...document.querySelectorAll('.us-side .us-find button')].find((b) => b.textContent.includes('Time zone'))`;
  await app.until(`!!${FIND}`, 10_000);
  await app.run(`(history.back(), true)`);
  await app.until(`document.querySelector('.us-main .u-bar-t')?.textContent.trim() === 'General' && ${TOP} === ${held}`, 10_000);
  const pressed = await app.run(`(() => {
    const pane = document.querySelector('.us-main'), foot = pane.appendChild(document.createElement('div'));
    foot.style.flex = 'none';
    window.rowsIn = { n: 0, grow: (e) => { if (e.target === pane) foot.style.height = ++rowsIn.n * 10 + 'px'; }, end: () => { removeEventListener('scroll', rowsIn.grow, true); foot.remove(); } };
    addEventListener('scroll', rowsIn.grow, true);
    const holding = pane.style.getPropertyValue('overflow-anchor') === 'none';
    ${FIND}.click();
    return holding;
  })()`);
  assert.equal(pressed, true, "General was still held as the find was pressed");
  // While it would still be held, and after.
  for (const ms of [400, 1_600]) {
    await wait(ms);
    const at = await zoneNow();
    assert.ok(at.seen && at.top < held, `Time zone is in view: ${J(at)}, General was left at ${held}`);
  }
  assert.ok((await app.run(`(rowsIn.end(), rowsIn.n)`)) > 0, "a row was drawn as the find was scrolled to");
  await search("");
});

test("S6 and S7: Sidebar is one section of switches that say what is shown; a short choice is all on its row, one press each", opts, async () => {
  await open("general", "General");
  const sidebar = `document.querySelector('.us-page .us-sec[data-sec-name="Sidebar"]')`;
  await app.until(`${sidebar}?.querySelectorAll('[role=switch]').length === 6`, 15_000);
  assert.equal(await app.run(`document.querySelectorAll('.us-page .us-sec[data-sec-name="Sidebar"]').length`), 1);
  assert.deepEqual(await app.run(`[...${sidebar}.querySelectorAll('.us-row-n')].map((e) => e.textContent.trim()).filter((w) => /^hide/i.test(w))`), [], "none is on to hide");
  const look = `[...document.querySelectorAll('.us-page .us-segrow')].find((r) => r.textContent.trim().startsWith('Appearance'))`;
  await app.until(`!!${look}`, 10_000);
  const parts = `[...${look}.querySelectorAll('.u-seg > button')]`;
  const n = await app.run(`${parts}.length`);
  assert.ok(n === 2 || n === 3, `${n} parts`);
  const MODE = `document.documentElement.dataset.mode`;
  await app.run(`(${parts}.find((b) => b.textContent.trim() === 'Light').click(), true)`);
  await app.until(`${MODE} === 'paper'`, 10_000);
  await app.run(`(${parts}.find((b) => b.textContent.trim() === 'Dark').click(), true)`);
  await app.until(`${MODE} === 'ink'`, 10_000);
});

/** What a control paints: its box less the clear border kept for a finger; its fill, and what it stands on. */
const PAINTED = `((e) => { const s = getComputedStyle(e), r = e.getBoundingClientRect(), clip = s.backgroundClip === 'padding-box'; const n = (v) => (clip ? parseFloat(v) || 0 : 0); return { top: r.top + n(s.borderTopWidth), h: Math.round((r.height - n(s.borderTopWidth) - n(s.borderBottomWidth)) * 10) / 10, box: r.height, bg: s.backgroundColor }; })`;
/** A colour's lightness, 0 to 1, whatever way the browser says it. */
const LIGHTNESS = `((c) => { const x = document.createElement('canvas').getContext('2d', { willReadFrequently: true }); x.fillStyle = c; x.fillRect(0, 0, 1, 1); const [r, g, b] = [...x.getImageData(0, 0, 1, 1).data].map((n) => n / 255).map((n) => (n <= 0.04045 ? n / 12.92 : ((n + 0.055) / 1.055) ** 2.4)); return 0.2126 * r + 0.7152 * g + 0.0722 * b; })`;
const rowNamed = (name) => `[...document.querySelectorAll('.us-page .us-row')].find((r) => r.querySelector('.us-row-n')?.textContent.trim() === ${J(name)})`;

test("S7: a short choice says which is taken in Dark and Light, and stands as high as the pills beside it on every frame", opts, async () => {
  const MODE = `document.documentElement.dataset.mode`;
  const part = (name) => `[...${rowNamed("Appearance")}.querySelectorAll('.u-seg > button')].find((b) => b.textContent.trim() === ${J(name)})`;
  try {
    for (const frame of Object.keys(FRAMES)) {
      await frameAs(frame);
      await app.run(`(location.hash = '#/settings/general', true)`);
      await app.until(`!!${rowNamed("Appearance")}?.querySelector('.u-seg') && !!${rowNamed("Time zone")} && !${rowNamed("Time zone")}.disabled`, 15_000);
      for (const [name, mode] of [["Light", "paper"], ["Dark", "ink"]]) {
        await app.run(`(${part(name)}.click(), true)`);
        await app.until(`${MODE} === ${J(mode)}`, 10_000);
        // The fill glides to the choice, and is the choice's own once it is there.
        await app.until(`!document.querySelector('[data-u-glide]')`, 5_000);
        await wait(200);
        const [taken, track] = await app.run(`[${part(name)}, ${rowNamed("Appearance")}.querySelector('.u-seg')].map((e) => ${LIGHTNESS}(getComputedStyle(e).backgroundColor))`);
        assert.ok((Math.max(taken, track) + 0.05) / (Math.min(taken, track) + 0.05) > 1.6, `${frame}, ${name}: ${taken} on ${track}`);
        assert.equal(taken > track, mode === "ink", `${frame}, ${name}: a step nearer the text than its track`);
      }
      const seg = await app.run(`${PAINTED}(${rowNamed("Appearance")}.querySelector('.u-seg'))`);
      const pressed = await app.run(`[...${rowNamed("Appearance")}.querySelectorAll('.u-seg > button')].map((b) => ${PAINTED}(b))`);
      const pill = FRAMES[frame][2] ? 36 : 32;
      assert.equal(seg.h, pill, `${frame}: the track`);
      for (const b of pressed) assert.deepEqual([b.h, Math.round((b.top - seg.top) * 10) / 10], [pill - 4, 2], `${frame}: each choice 2 inside it`);
      if (FRAMES[frame][2]) assert.ok(pressed.every((b) => b.box >= 44), `${frame}: a finger's 44: ${J(pressed)}`);
      if (frame === "phone") continue;
      const others = await app.run(`[${rowNamed("Merge drafts")}.querySelector('select'), ${rowNamed("Setup guide")}.querySelector('.u-btn'), ${rowNamed("Time zone")}.querySelector('.us-row-e'), ${rowNamed("Days begin in")}.querySelector('.us-row-e')].map((e) => ${PAINTED}(e).h)`);
      assert.deepEqual(others, [pill, pill, pill, pill], `${frame}: a list, a button and the two long choices`);
      // The values beside a chevron end on one line, and every pill, a long choice's too, on the column's edge.
      const rights = (names, sel) => app.run(`${J(names)}.map((n) => [...document.querySelectorAll('.us-page .us-row')].find((r) => r.querySelector('.us-row-n')?.textContent.trim() === n).querySelector(${J(sel)}).getBoundingClientRect().right).map(Math.round)`);
      const [values, pills, row] = [await rights(["Your name", "Assistant name"], ".us-row-v"), await rights(["Time zone", "Days begin in", "Merge drafts"], ".us-row-e"), await app.run(`Math.round(${rowNamed("Your name")}.getBoundingClientRect().right)`)];
      assert.deepEqual(values, [row - 16, row - 16], `${frame}: the values end on one line`);
      assert.deepEqual(pills, [row, row, row], `${frame}: the pills end on the edge`);
    }
  } finally {
    await frameAs("desktop");
  }
});

test("S7: a short choice that cannot be made now is dimmed, as the list it stands for is", opts, async () => {
  await open("notifications", "Notifications");
  const all = `${rowNamed("Allow notifications")}.querySelector('[role=switch]')`;
  const dim = `Number(getComputedStyle(${rowNamed("Lock-screen previews")}.querySelector('.us-row-e')).opacity)`;
  await app.until(`!!${rowNamed("Lock-screen previews")}?.querySelector('.u-seg') && ${all}?.getAttribute('aria-checked') === 'true'`, 15_000);
  assert.equal(await app.run(dim), 1);
  // A switch takes no press while the last one is unanswered, and the row can say it before the answer is in.
  const flip = async () => {
    await app.until(`!${all}.hasAttribute('aria-busy')`, 10_000);
    await app.run(`(${all}.click(), true)`);
  };
  await flip();
  try {
    await app.until(`${all}.getAttribute('aria-checked') === 'false' && ${dim} < 0.6`, 10_000);
  } finally {
    await flip();
  }
  await app.until(`${all}.getAttribute('aria-checked') === 'true' && ${dim} === 1`, 10_000);
});

test("High Contrast: the page shown has its mark in the selection's ink, a project's letter too, and the section being read is underlined", opts, async () => {
  const project = rows("project").find((p) => p.name === "Field notes").id;
  const hc = (on) => app.send("Emulation.setEmulatedMedia", { features: [{ name: "forced-colors", value: on ? "active" : "none" }] });
  const sys = (c) => app.run(`(() => { const e = document.createElement('i'); e.style.cssText = 'forced-color-adjust:none;color:${c}'; document.body.append(e); const v = getComputedStyle(e).color; e.remove(); return v; })()`);
  const under = `[...document.querySelectorAll('.us-side-sub')].filter((b) => getComputedStyle(b).textDecorationLine === 'underline').map((b) => [b.textContent.trim(), b.getAttribute('aria-current')])`;
  await open(`projects/${project}`, "Field notes");
  await app.until(`document.querySelectorAll('.us-side-sub[aria-current]').length === 1`, 10_000);
  const letter = `document.querySelector('.us-side-row[aria-current="page"] > .us-side-ic.ltr')`;
  try {
    assert.deepEqual(await app.run(under), [], "none is without it");
    assert.equal(await app.run(`getComputedStyle(${letter}).color === getComputedStyle(${letter}.parentElement).color`), true, "a letter is in full ink on the page shown");
    await hc(true);
    await app.until(`matchMedia('(forced-colors: active)').matches`, 5_000);
    assert.equal(await app.run(`getComputedStyle(${letter}).color`), await sys("HighlightText"));
    assert.match(await app.run(`getComputedStyle(${letter}).backgroundColor`), /, 0\)$|transparent/, "its tile does not cover the selection");
    const drawn = await app.run(under);
    assert.deepEqual(drawn.map(([, at]) => at), ["location"], J(drawn));
    const canvas = await sys("Canvas");
    const edges = await app.run(`[...document.querySelectorAll('.pjp :is(.sel.pd-sel > select, .chip.ich)')].filter((e) => e.getClientRects().length && parseFloat(getComputedStyle(e).borderTopWidth) > 0).map((e) => getComputedStyle(e).borderTopColor)`);
    assert.ok(edges.length && edges.every((c) => c === canvas), `the room a control keeps for a finger is not drawn: ${J(edges)}`);
    // Under a finger a list's own words lie clear under the smaller ones drawn over them: here too.
    await app.send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 5 });
    await app.send("Emulation.setEmulatedMedia", { features: [{ name: "forced-colors", value: "active" }, { name: "pointer", value: "coarse" }, { name: "any-pointer", value: "coarse" }] });
    await app.until(`matchMedia('(forced-colors: active) and (pointer: coarse)').matches`, 5_000);
    const lists = await app.run(`[...document.querySelectorAll('.pjp .sel.pd-sel > select')].filter((e) => e.getClientRects().length).map((e) => { const s = getComputedStyle(e); return [s.webkitTextFillColor, s.backgroundColor, s.borderTopColor]; })`);
    assert.ok(lists.length && lists.every(([words, fill, edge]) => /, 0\)$/.test(words) && fill === canvas && /, 0\)$/.test(edge)), `a list's own words and its clear edge are not drawn: ${J(lists)}`);
  } finally {
    await hc(false);
    await frameAs("desktop");
  }
});

test("High Contrast: a row that waited for its answer says its name in full ink once it can be pressed", opts, async () => {
  const hc = (on) => app.send("Emulation.setEmulatedMedia", { features: [{ name: "forced-colors", value: on ? "active" : "none" }] });
  const sys = (c) => app.run(`(() => { const e = document.createElement('i'); e.style.cssText = 'forced-color-adjust:none;color:${c}'; document.body.append(e); const v = getComputedStyle(e).color; e.remove(); return v; })()`);
  const row = `[...document.querySelectorAll('.us-main button.us-long')].find((b) => b.querySelector('.us-row-n').textContent.trim() === 'Days begin in')`;
  await open("general", "General");
  await app.until(`${row}?.disabled === false`, 15_000);
  /** The name's ink two frames after the row is made dead, or alive again. */
  const ink = (dead) => app.run(`(async () => { const b = ${row}; b.disabled = ${dead}; for (let i = 0; i < 2; i++) await new Promise(requestAnimationFrame); return getComputedStyle(b.querySelector('.us-row-n')).color; })()`);
  try {
    await hc(true);
    await app.until(`matchMedia('(forced-colors: active)').matches`, 5_000);
    const [full, grey] = [await sys("ButtonText"), await sys("GrayText")];
    assert.notEqual(full, grey);
    assert.deepEqual([await ink(true), await ink(false)], [grey, full]);
    // Chrome says the right ink even while it still draws the old one, so what is held is that the name's is its own: one
    // the row is given does not reach it.
    await app.run(`(${row}.style.cssText = 'forced-color-adjust: none; color: rgb(1, 2, 3)', true)`);
    assert.equal(await app.run(`getComputedStyle(${row}).color`), "rgb(1, 2, 3)");
    assert.equal(await ink(false), full, "the name does not take the row's ink");
  } finally {
    await app.run(`(${row}.disabled = false, ${row}.removeAttribute('style'), true)`);
    await hc(false);
  }
});

test("S8: many places alike are one row that unfolds; the one that differs has its own", opts, async () => {
  const cobalt = rows("project").find((p) => p.name === "Cobalt").id;
  cmd("integration.profile_add", { integration_id: "github", name: "Work", account_label: "octo-work", capability_tier: "standard" });
  cmd("integration.set_access", { place: { kind: "project", project: cobalt }, integration_id: "github", all_profiles: true, max_capability_tier: "standard" });
  await open("integrations/github", "GitHub");
  const names = `[...document.querySelectorAll('ul[aria-label="Access by place"] .us-row-n')].map((e) => e.textContent.trim())`;
  await app.until(`${names}.some((n) => / other projects/.test(n))`, 15_000);
  const folded = await app.run(names);
  assert.equal(folded[0], "Cobalt", J(folded));
  assert.equal(folded.length, 2, J(folded));
  await app.run(`(document.querySelector('.um-int-acc-g').click(), true)`);
  await wait(300);
  const all = await app.run(names);
  assert.equal(all.length, 2 + rows("project").filter((p) => p.state !== "archived").length, `each place once, and the row that folds them: ${J(all)}`);
});

test("S8: the folded row's arrow turns over where it stands, on a desktop, an iPad and a phone", opts, async () => {
  const rest = `document.querySelector('.um-int-acc-g')`;
  const at = `(() => { const r = ${rest}.querySelector('.us-row-e > .ic > use').getBoundingClientRect(); return Math.round(r.left + r.width / 2); })()`;
  const isOpen = `${rest}?.getAttribute('aria-expanded') === 'true'`;
  try {
    for (const frame of Object.keys(FRAMES)) {
      await frameAs(frame);
      await app.run(`(location.hash = '#/settings/integrations/github', true)`);
      await app.until(`!!${rest}?.getClientRects().length`, 15_000);
      if (await app.run(isOpen)) await app.run(`(${rest}.click(), true)`);
      await wait(400);
      const folded = await app.run(at);
      await app.run(`(${rest}.click(), true)`);
      await app.until(isOpen, 5_000);
      await wait(400);
      assert.equal(await app.run(at), folded, frame);
      await app.run(`(${rest}.click(), true)`);
    }
  } finally {
    await frameAs("desktop");
  }
});

test("S8: on a phone a place's access stands on the sheet's own edges, in line with its title", opts, async () => {
  const row = `document.querySelector('ul[aria-label="Access by place"] button[aria-label^="GitHub in Cobalt: "]')`;
  const sheet = `document.querySelector('.um-int-sheet')`;
  try {
    await frameAs("phone");
    await app.run(`(location.hash = '#/settings/integrations/github', true)`);
    await app.until(`!!${row}?.getClientRects().length`, 15_000);
    await app.run(`(${row}.click(), true)`);
    await app.until(`!!${sheet}?.querySelector('.us-row-n')`, 10_000);
    await wait(500);
    const at = await app.run(`(() => { const l = (e) => Math.round(e.getBoundingClientRect().left); return [l(${sheet}.querySelector('h2')), ...[...${sheet}.querySelectorAll('.us-row-n')].map(l)]; })()`);
    assert.ok(at.length > 2 && new Set(at).size === 1, J(at));
    await key("Escape");
    await app.until(`!${sheet}`, 10_000);
  } finally {
    await frameAs("desktop");
  }
});

test("S8: a place's access changed gives the keyboard back to its row, or to the one it folded into", opts, async () => {
  const cobalt = rows("project").find((p) => p.name === "Cobalt").id;
  // What every other place has: the profile the hub made of the demo's Git account, by name. Cobalt is given it too, so
  // that with Every profile off it is as they are.
  const others = rows("integration_access").filter((p) => p.integration_id === "github" && p.place.project !== cobalt);
  const profiles = others[0].profiles.map(({ profile, max_capability_tier }) => ({ profile, max_capability_tier }));
  assert.ok(profiles.length && others.every((p) => !p.all_profiles), J(others[0]));
  const given = (on) => {
    const a = cmd("integration.set_access", { place: { kind: "project", project: cobalt }, integration_id: "github", all_profiles: on, max_capability_tier: "standard", profiles });
    assert.notEqual(a.ok ?? a.result?.ok, false, J(a));
  };
  const ROW = `document.querySelector('ul[aria-label="Access by place"] button[aria-label^="GitHub in Cobalt: "]')`;
  const REST = `document.querySelector('.um-int-acc-g')`;
  const SHEET = `document.querySelector('.um-int-sheet')`;
  const FLIP = `${SHEET}?.querySelector('[role=switch]')`;
  const apart = `!!${ROW} && !${ROW}.closest('.um-int-acc-u')`;
  /** Opens Cobalt's sheet, turns Every profile to `on`, waits until its row moved, and closes. */
  const turn = async (on, close) => {
    await app.run(`(${ROW}.focus(), ${ROW}.click(), true)`);
    await app.until(`${FLIP}?.getAttribute('aria-checked') === ${J(String(!on))}`, 10_000);
    await wait(300);
    await app.run(`(${FLIP}.click(), true)`);
    await app.until(on ? apart : `!(${apart})`, 10_000);
    if (close === "Escape") await key("Escape");
    else await app.run(`([...${SHEET}.querySelectorAll('button')].find((b) => b.textContent.trim() === 'Done').click(), true)`);
    await app.until(`!${SHEET}`, 10_000);
  };
  const lands = async (el, what) => {
    await app.until(`!!${el} && document.activeElement === ${el}`, 5_000).catch(async () => assert.fail(`${what}: the keyboard is on ${await app.run(`document.activeElement?.getAttribute('aria-label') ?? document.activeElement?.tagName`)}`));
    await wait(700);
    assert.ok(await app.run(`document.activeElement === ${el}`), `${what}: and stays`);
  };
  try {
    for (const frame of ["desktop", "iPad"]) {
      given(true);
      await frameAs(frame);
      await open("integrations/github", "GitHub");
      await app.until(`${apart} && !!${REST}`, 15_000);
      if (await app.run(`${REST}.getAttribute('aria-expanded') === 'true'`)) await app.run(`(${REST}.click(), true)`);
      await turn(false, "Done");
      await lands(REST, `${frame}, turned off, folded away`);
      await app.run(`(${REST}.click(), true)`);
      await app.until(`!!${ROW}`, 10_000);
      await turn(true, "Escape");
      await lands(ROW, `${frame}, turned on, on its own again`);
      await turn(false, "Escape");
      await lands(ROW, `${frame}, turned off, in the unfolded rows`);
      // Changed from elsewhere with the keyboard on its row (an answer that comes once the sheet is closed, too).
      given(true);
      await app.until(apart, 10_000);
      await lands(ROW, `${frame}, given access from elsewhere`);
      await app.run(`(${REST}.click(), ${ROW}.focus(), true)`);
      given(false);
      await app.until(`!${ROW}`, 10_000);
      await lands(REST, `${frame}, folded away from elsewhere`);
    }
  } finally {
    given(true);
    await frameAs("desktop");
  }
});

test("S11: Sign in on a harness's row opens its page with the sign-in started; the row itself only opens it", opts, async () => {
  await open("models", "Models");
  const li = `document.querySelector('li.hx-out')`;
  await app.until(`!!${li}`, 10_000);
  const name = await app.run(`${li}.querySelector('.u-row-n').textContent.trim()`);
  const signing = () => rows("account").map((a) => [a.name, a.state, a.sign_in ?? null]);
  const was = J(signing());
  await app.run(`(${li}.querySelector('button.u-row').click(), true)`);
  await app.until(`document.querySelector('.us-page #us-t')?.textContent.trim() === ${J(name)}`, 10_000);
  await wait(800);
  assert.equal(J(signing()), was, "opening the row starts no sign-in");
  await open("models", "Models");
  await app.run(`(${li}.querySelector(':scope > .u-btn').click(), true)`);
  await app.until(`document.querySelector('.us-page #us-t')?.textContent.trim() === ${J(name)}`, 10_000);
  await app.until(`/Finish signing in|Open .*sign-in/.test(document.querySelector('.us-page').innerText)`, 15_000);
});
