// A routine's own threads (a new one each run, or the same one kept) are
// never listed among Home's Threads or a project's Discussions, older ones
// marked listed included: they are read from Routines. The list's row is one
// link to the routine's page (UNIFIED_SPEC 7.11), whose last block, headed
// Threads under its runs, lists its Latest and its History, eight at first and
// the rest a page at a time (Show more). A routine that posts in a thread the
// member named leaves that thread listed, and Goes to opens it. An Assistant
// routine's threads open from its page the same way.

import { test } from "node:test";
import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { resolve, dirname } from "node:path";
import { fileURLToPath } from "node:url";
import { openApp } from "./browser.mjs";

const HUB = resolve(dirname(fileURLToPath(import.meta.url)), "../../../target/release/pill-hub");
const cmd = (hub, name, args) => JSON.parse(execFileSync(HUB, ["cmd", name, JSON.stringify(args), "--data", hub]).toString());
const madeId = (out) => out?.result?.output?.row?.id ?? out?.output?.row?.id ?? out?.result?.row?.id ?? out?.row?.id ?? null;
const rows = (hub, kind) => JSON.parse(execFileSync(HUB, ["get", "rows", JSON.stringify({ kind }), "--data", hub]).toString()).result.map((r) => r.row);
const step = (what) => console.log(`step: ${what}`);
const J = JSON.stringify;
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

/** The names a sidebar list (Threads or Discussions) draws. */
const listed = (label) => `[...document.querySelectorAll('.col section[aria-label=${label}] li')].map((li) => li.querySelector('.row .one')?.textContent.trim() ?? '')`;
/** Shows every row of a sidebar list, past its first few. */
const all = (label) => `document.querySelector('.col section[aria-label=${label}] [data-more-toggle=expand]')?.click(); true`;
const titled = (title) => `document.querySelector('#th-title')?.textContent === ${J(title)}`;
/** The names in a routine's Latest or History list, as drawn. */
const runList = (within, label) =>
  `(() => { const p = [...document.querySelectorAll(${J(within + " .rth > .rtk")})].find((e) => e.textContent.trim() === ${J(label)}); const ul = p && document.querySelector('ul[aria-labelledby="' + p.id + '"]'); return ul ? [...ul.querySelectorAll('.rtr .one')].map((e) => e.textContent) : null; })()`;
const turn = (to) => ({ kind: "turn", text: "Go.", to });

test("a routine's own threads stay out of the sidebar and open from Routines: Latest, History and Show more", async (t) => {
  const app = await openApp({ signal: t.signal });
  try {
    const project = app.world.projects[0];
    const hive = new Set(rows(app.hub, "role").filter((r) => r.project_role === "hive").map((r) => r.id));
    const discussion = rows(app.hub, "thread").find((t) => t.project === project && hive.has(t.role) && t.state !== "archived" && !(Number(t.snoozed_until ?? 0) > Date.now()) && t.origin?.kind !== "routine" && t.parent?.as !== "helper");
    assert.ok(discussion, "the seed has a discussion");
    const routine = (scope, name, to) => cmd(app.hub, "routine.create", { scope, name, when: { kind: "manual" }, does: turn(to) }).result.output.row.id;
    const made = (args) => {
      const id = madeId(cmd(app.hub, "thread.create", args));
      assert.ok(id, `made ${args.title}`);
      return id;
    };
    const HOME = { kind: "workspace" };
    const IN = { kind: "project", project };

    const journal = made({ title: "Journal", harness: "claude-code" });
    const homeNew = routine(HOME, "Daily digest", { kind: "new_thread" });
    const homeSame = routine(HOME, "Standup notes", { kind: "same_thread" });
    const homeNamed = routine(HOME, "Write the journal", { kind: "thread", thread: journal });
    const projNew = routine(IN, "Weekly review", { kind: "new_thread" });
    const projSame = routine(IN, "Release check", { kind: "same_thread" });
    const projNamed = routine(IN, "Plan in the discussion", { kind: "thread", thread: discussion.id });

    // Eleven runs of a new thread each, oldest first: eight shown, then Show more.
    const daily = [];
    for (let n = 1; n <= 11; n++) daily.push(made({ title: `Digest ${n}`, harness: "claude-code", origin: { kind: "routine", routine: homeNew } }));
    // One an older record kept listed, at Home and in the project.
    const standup = made({ title: "Standup thread", harness: "claude-code", origin: { kind: "routine", routine: homeSame, listed: true } });
    const weekly1 = made({ project, title: "Weekly review 1", origin: { kind: "routine", routine: projNew } });
    const weekly2 = made({ project, title: "Weekly review 2", origin: { kind: "routine", routine: projNew } });
    const release = made({ project, title: "Release discussion", origin: { kind: "routine", routine: projSame, listed: true } });
    for (const id of [daily.at(-1), standup, weekly2, release]) cmd(app.hub, "thread.send", { thread: id, text: "Go" });
    const routineThreads = ["Standup thread", "Weekly review 1", "Weekly review 2", "Release discussion", ...daily.map((_, i) => `Digest ${i + 1}`)];

    // The sidebar's checks below say what is not there: first the device must hold every routine's newest thread,
    // read from each routine's page (its Latest), or they would pass before the threads came in.
    step("the device holds each routine's newest thread");
    // One routine's page at a time (`#/runs/<routine>`), read once the address names it.
    const onPage = (id) => `location.hash.endsWith(${J("/runs/" + id)})`;
    const row = () => ".main .rt-pg";
    const link = (id) => `[...document.querySelectorAll('.main ul.rl a.rt-row')].find((a) => a.getAttribute('href').endsWith(${J("/runs/" + id)}))`;
    const latestRow = `(() => { const p = [...document.querySelectorAll('.main .rth > .rtk')].find((e) => e.textContent.trim() === 'Latest'); return p ? document.querySelector('ul[aria-labelledby="' + p.id + '"] .rtr') : null; })()`;
    const latestId = `${latestRow}?.dataset.threadId`;
    const open = async (where, id) => {
      await app.run(`__pill.go({ project: ${J(where)}, screen: { kind: "runs", id: ${J(id)} } })`);
      await app.until(`${onPage(id)} && !!document.querySelector('.main .rt-pg')`, 20_000);
    };
    const latestIs = async (where, id, thread) => {
      await open(where, id);
      await app.until(`(${latestId}) === ${J(thread)}`, 20_000);
    };
    await latestIs(null, homeNew, daily.at(-1));
    await latestIs(null, homeSame, standup);
    await latestIs(project, projNew, weekly2);
    await latestIs(project, projSame, release);

    step("Threads at Home: no routine's own thread, the named one kept");
    await app.run(`__pill.go({ project: null, screen: { kind: "none" } })`);
    await app.until(`(${listed("Threads")}).includes("Journal")`, 20_000);
    await app.run(all("Threads"));
    await sleep(300);
    const home = await app.run(listed("Threads"));
    for (const name of routineThreads) assert.ok(!home.includes(name), `${name} is not among Threads: ${J(home)}`);
    assert.ok(home.includes("Journal"), "the thread a routine posts in stays listed");

    step("Discussions: no routine's own discussion, the named one kept");
    await app.run(`__pill.go({ project: ${J(project)}, screen: { kind: "none" } })`);
    // A discussion is under Working, not here, while a turn of it runs, and the one looked for may be the demo's Project
    // setup, whose Hive is still saying its first words: that turn over by the hub's word, then the row back in the list.
    const quiet = () => {
      const now = rows(app.hub, "thread").find((x) => x.id === discussion.id);
      return !now.turn && !["queued", "running"].includes(now.state) && (!now.project_setup || !!now.last_turn);
    };
    const till = Date.now() + 90_000;
    while (!quiet() && Date.now() < till) await sleep(250);
    assert.ok(quiet(), `${discussion.title}'s turn is over: ${J(rows(app.hub, "thread").find((x) => x.id === discussion.id))}`);
    await app.until(`(${listed("Discussions")}).includes(${J(discussion.title)}) || !!document.querySelector('.col section[aria-label=Discussions] [data-more-toggle=expand]')`, 20_000);
    await app.run(all("Discussions"));
    await app.until(`(${listed("Discussions")}).includes(${J(discussion.title)})`, 20_000);
    await sleep(300);
    const discussions = await app.run(listed("Discussions"));
    for (const name of routineThreads) assert.ok(!discussions.includes(name), `${name} is not a discussion: ${J(discussions)}`);
    assert.ok(discussions.includes(discussion.title), `the discussion a routine posts in stays: ${J(discussions)}`);

    step("Routines at Home: the row is one link to its page, where Latest opens the newest");
    // UNIFIED_SPEC 7.11: a row of the list is one link (no Latest of its own); the threads are the page's last block.
    await app.run(`__pill.go({ project: null, screen: { kind: "runs" } })`);
    await app.until(`!!${link(homeNew)}`, 20_000);
    assert.equal(await app.run(`document.querySelectorAll('.main ul.rl .rtr, .main ul.rl .rth').length`), 0, "no thread on the list's rows");
    await app.run(`${link(homeNew)}.click()`);
    await app.until(`${onPage(homeNew)} && (${latestId}) === ${J(daily.at(-1))}`, 20_000);
    assert.equal(await app.run(`document.querySelector('.main .rth > .rt-th-h')?.textContent`), "Threads", "its threads headed Threads, under its runs");
    assert.equal(await app.run(`!!document.querySelector('.main .rt-sec[data-sec=runs] .rth')`), true, "in the Runs section");
    await open(null, homeNamed);
    await app.until(`!!document.querySelector('.main .tgo')`, 20_000);
    assert.equal(await app.run(`document.querySelector('.main .rth')`), null, "no Latest for a routine that posts in a named thread");
    await latestIs(null, homeSame, standup);
    await open(null, homeNew);
    await app.until(`(${latestId}) === ${J(daily.at(-1))}`, 20_000);
    assert.deepEqual(await app.run(runList(row(homeNew), "Latest")), ["Digest 11"], "its Latest says whose");
    await app.run(`${latestRow}.click()`);
    await app.until(titled("Digest 11"), 20_000);

    step("opened: Latest, then History, eight at first and the rest with Show more");
    await open(null, homeNew);
    await app.until(`document.querySelectorAll(${J(row(homeNew) + " .rth .rtr")}).length === 8`, 20_000);
    assert.deepEqual(await app.run(runList(row(homeNew), "Latest")), ["Digest 11"]);
    assert.deepEqual(await app.run(runList(row(homeNew), "History")), ["Digest 10", "Digest 9", "Digest 8", "Digest 7", "Digest 6", "Digest 5", "Digest 4"]);
    // Pressed from the keyboard's focus: the list stays on screen while the next page is read (never unmounted),
    // and with every thread then in, Show more goes and the focus moves to the first thread it brought.
    assert.ok(
      await app.run(`(() => {
        const box = document.querySelector(${J(row(homeNew) + " .rth")});
        window.__rth = { box, gone: false };
        new MutationObserver((recs) => { for (const r of recs) for (const n of r.removedNodes) if (n === box || n.contains?.(box)) window.__rth.gone = true; }).observe(document.body, { childList: true, subtree: true });
        const more = [...box.querySelectorAll('.rmo')].find((b) => b.textContent.trim() === 'Show more');
        more.focus();
        more.click();
        return document.activeElement === more;
      })()`),
      "Show more holds the focus when pressed",
    );
    await app.until(`(${runList(row(homeNew), "History")})?.length === 10`, 15_000);
    await app.until(`document.activeElement?.dataset?.threadId === ${J(daily[2])}`, 5_000);
    assert.deepEqual(
      await app.run(`({ gone: window.__rth.gone, connected: window.__rth.box.isConnected, inside: window.__rth.box.contains(document.activeElement) })`),
      { gone: false, connected: true, inside: true },
      "the same list stayed on screen and the focus stayed in it",
    );
    assert.deepEqual(await app.run(runList(row(homeNew), "History")), ["Digest 10", "Digest 9", "Digest 8", "Digest 7", "Digest 6", "Digest 5", "Digest 4", "Digest 3", "Digest 2", "Digest 1"]);
    assert.equal(await app.run(`!!document.querySelector(${J(row(homeNew) + " .rth .rmo")})`), false, "every one shown: no Show more");
    await app.run(`document.querySelector(${J(`${row(homeNew)} .rtr[data-thread-id="${daily[0]}"]`)}).click()`);
    await app.until(titled("Digest 1"), 20_000);

    step("a routine that posts in a named thread: Goes to opens it");
    await open(null, homeNamed);
    await app.until(`!!document.querySelector(${J(row(homeNamed) + " .tgo")})`, 20_000);
    assert.equal(await app.run(`document.querySelector(${J(row(homeNamed) + " .tgo")}).textContent.trim()`), "Journal");
    assert.equal(await app.run(`!!document.querySelector(${J(row(homeNamed) + " .rth")})`), false, "no threads of its own to list");
    await app.run(`document.querySelector(${J(row(homeNamed) + " .tgo")}).click()`);
    await app.until(titled("Journal"), 20_000);

    step("Routines in the project: Latest, History, and Goes to its discussion");
    await latestIs(project, projSame, release);
    await latestIs(project, projNew, weekly2);
    await app.run(`${latestRow}.click()`);
    await app.until(titled("Weekly review 2"), 20_000);
    await open(project, projNew);
    await app.until(`document.querySelectorAll(${J(row(projNew) + " .rth .rtr")}).length === 2`, 20_000);
    assert.deepEqual(await app.run(runList(row(projNew), "Latest")), ["Weekly review 2"]);
    assert.deepEqual(await app.run(runList(row(projNew), "History")), ["Weekly review 1"]);
    assert.equal(await app.run(`!!document.querySelector(${J(row(projNew) + " .rth .rmo")})`), false, "two threads: no Show more");
    await open(project, projNamed);
    await app.until(`!!document.querySelector(${J(row(projNamed) + " .tgo")})`, 20_000);
    await app.run(`document.querySelector(${J(row(projNamed) + " .tgo")}).click()`);
    await app.until(titled(discussion.title), 20_000);
    assert.ok(weekly1);
  } finally {
    await app.close();
  }
});

test("an Assistant routine's threads open from its page: Latest and History", async (t) => {
  const app = await openApp({ signal: t.signal });
  try {
    const asId = (prefix, n) => `${prefix}_01JDAS${String(n).padStart(20, "0")}`;
    const morning = asId("rtn", 1);
    const made = (title) => madeId(cmd(app.hub, "thread.create", { title, harness: "claude-code", origin: { kind: "routine", routine: morning } }));
    const first = made("Brief on Monday");
    const second = made("Brief on Tuesday");
    assert.ok(first && second, "made");
    await app.send("Page.navigate", { url: `http://127.0.0.1:${app.port}/#/` });
    await app.until(`typeof __pill !== 'undefined' && !!__pill.assistant`, 30_000);
    await app.run(`__pill.assistant.fixture({})`);
    await app.run(`__pill.go({ project: null, screen: ${J({ kind: "assistant", tab: "lines", sel: morning })} })`);
    // Both in from the hub before reading them.
    await app.until(`document.querySelectorAll('.asx .adp .rth .rtr').length === 2`, 20_000);
    assert.deepEqual(await app.run(runList(".asx .adp", "Latest")), ["Brief on Tuesday"]);
    assert.deepEqual(await app.run(runList(".asx .adp", "History")), ["Brief on Monday"]);
    const text = await app.run(`document.querySelector('.asx .adp .rth').innerText`);
    assert.doesNotMatch(text, /[·•]|rtn_|thr_/, "plain words, no ids");
    await app.run(`document.querySelector('.asx .adp .rtr[data-thread-id="${second}"]').click()`);
    await app.until(titled("Brief on Tuesday"), 20_000);
  } finally {
    await app.close();
  }
});
