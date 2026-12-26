// Wave S3c (#25211, #25528): Access's "Which threads" reads Home's listed threads a page at a time on a working set, and
// only while that list is open, so a page that is closed reads nothing (reach.test.mjs's refusal flow, which picks no
// threads, sends no page). The list offers the latest 40 until a page is read, then every one held, with a quiet
// "Load more" (the page's own label, a count, never a sentence; 44px to a finger) while the hub has more. A thread chosen
// long ago that the working set lacks is asked for by id, so it is named, never "Untitled". Read from the sources, the
// pure part run, and (S3c-FU M7) the whole of it driven in a browser past two pages of Home threads.

import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { execFileSync } from "node:child_process";
import ts from "typescript";
import { openApp } from "./browser.mjs";
import { reloadCold } from "./cold-device.mjs";

const SRC = resolve(dirname(fileURLToPath(import.meta.url)), "../src");
const source = (path) => readFileSync(resolve(SRC, path), "utf8");
const reach = source("settings/Reach.tsx");
const lreach = source("settings/LReach.tsx");
const form = source("settings/Form.tsx");

/** A function of a source, by its name, to the brace that closes it: its text alone. */
function fnText(text, name) {
  const at = text.indexOf(`export function ${name}(`);
  assert.ok(at >= 0, `${name} is not in the source`);
  let depth = 0;
  for (let i = text.indexOf("{", text.indexOf(")", at)); i < text.length; i++) {
    if (text[i] === "{") depth++;
    else if (text[i] === "}" && --depth === 0) return text.slice(at, i + 1);
  }
  throw new Error(`${name} never closes`);
}

test("the latest 40 Home threads until a page is read, then every one held: Load more always adds to the list", () => {
  const THREADS_OFFERED = Number(reach.match(/export const THREADS_OFFERED = (\d+);/)?.[1]);
  assert.equal(THREADS_OFFERED, 40);
  const js = ts.transpileModule(fnText(reach, "offeredThreads"), { compilerOptions: { target: ts.ScriptTarget.ES2022, module: ts.ModuleKind.ESNext } }).outputText;
  const offeredThreads = new Function("THREADS_OFFERED", `${js.replace(/^export /m, "")}; return offeredThreads;`)(THREADS_OFFERED);
  const roots = Array.from({ length: 130 }, (_, i) => ({ id: `thr_${i}` }));
  assert.equal(offeredThreads(roots, false).length, 40, "no page read: the latest 40, as before");
  assert.equal(offeredThreads(roots, true).length, 130, "a page read: the cap lifts to every one held");
  assert.equal(offeredThreads(roots.slice(0, 12), true).length, 12);
  assert.equal(offeredThreads(roots.slice(0, 12), false).length, 12);
  assert.deepEqual(offeredThreads(roots, true).slice(0, 3), roots.slice(0, 3), "in the list's order");
  assert.doesNotMatch(reach, /\.slice\(0, 40\)/, "no fixed cap left");
});

test("a picker that is closed reads no page: each list asks Home's listed threads only while it is open", () => {
  assert.match(reach, /export const HOME_LISTED = \{ homeOnly: true, bucket: "listed" as const \};/);
  // The window's picker: only once "Some" threads are picked from (its chips drawn).
  assert.match(reach, /usePage\("threads", \(\) => \(t\(\)\.kind === "only" \? HOME_LISTED : null\), \{ held: \(\) => roots\(\)\.filter\(listedByHub\)\.length \}\)/);
  // The page's Access (sheet and ledger): only while "Which threads" is open.
  assert.match(reach, /const \[threadsOpen, setThreadsOpen\] = createSignal\(false, \{ ownedWrite: true \}\);/);
  assert.match(reach, /usePage\("threads", \(\) => \(threadsOpen\(\) \? HOME_LISTED : null\), \{ held: \(\) => roots\(\)\.filter\(listedByHub\)\.length \}\)/);
  // Every usePage in Reach.tsx is gated: none reads with a query that is always there.
  const pages = [...reach.matchAll(/usePage\("threads", \(\) => \(([^?]+)\?/g)].map((m) => m[1].trim());
  assert.deepEqual(pages, ['t().kind === "only"', "threadsOpen()"]);
  assert.equal((reach.match(/usePage\(/g) ?? []).length, 2, "no other page read");
  // The open state comes from the list's own sheet, and goes false when the list leaves the page.
  for (const [where, text, fn] of [["SubsetRow", reach, "SubsetRow"], ["LSubset", form, "LSubset"]]) {
    const body = fnText(text, fn);
    assert.match(body, /onOpenChange\?: \(open: boolean\) => void;/, `${where} says when it opens`);
    assert.match(body, /createEffect\(open, \(o\) => void props\.onOpenChange\?\.\(o\)\);/, `${where}: an effect keyed on the open signal, returning nothing`);
    assert.match(body, /onCleanup\(\(\) => props\.onOpenChange\?\.\(false\)\);/, `${where}: closed as it leaves`);
  }
  assert.match(fnText(reach, "ReachSection"), /name="Which threads"[\s\S]{0,400}more=\{threadsPage\}\s*onOpenChange=\{setThreadsOpen\}/);
  assert.match(lreach, /name="Which threads"[\s\S]{0,400}more=\{threadsPage\}\s*onOpenChange=\{setThreadsOpen\}/);
  // The other lists (projects, compartments, channels) read no page.
  assert.equal((fnText(reach, "ReachSection").match(/more=\{/g) ?? []).length, 1);
  assert.equal((lreach.match(/more=\{/g) ?? []).length, 1);
});

test("Load more under each thread list: the page's label, busy while read, a 44px target to a finger, no prose", () => {
  const button = /<Show when=\{props\.more\?\.hasMore\(\)\}>\s*(?:<li>\s*)?<button type="button" class="pgm" aria-busy=\{props\.more!\.state\(\)\.loading \? "true" : "false"\} onClick=\{\(\) => props\.more!\.more\(\)\}>\s*\{props\.more!\.label\(\)\}\s*<\/button>/;
  assert.match(fnText(form, "Picks"), button, "the window's chips");
  assert.match(fnText(form, "Picks"), /more\?: PageHandle/);
  assert.match(fnText(reach, "SubsetRow"), button, "the sheet");
  assert.match(fnText(form, "LSubset"), button, "the ledger's sheet");
  assert.match(reach, /options=\{threadOptions\(only\(\)\.threads\)\}\s*more=\{page\}/);
  // `.pgm`: the quiet Load more of every paged list, 44px on a coarse pointer and on a phone.
  const css = source("shell/sync.css");
  assert.match(css, /@media \(pointer:coarse\)\{\.pgm\{height:44px\}\}/);
  assert.match(css, /\.pgm\[aria-busy=true\]\{/);
  for (const text of [reach, form]) assert.doesNotMatch(text, /Showing \d|more threads|older threads/, "a count, never a sentence");
});

test("a thread chosen long ago that the working set lacks is asked for by id, so it is named, never Untitled", () => {
  const hook = fnText(reach, "useChosenThreads");
  assert.match(hook, /useRowsOf\("thread", keys\)/, "kept current as it comes in");
  assert.match(hook, /const want = createMemo\(\(\) => \(workingSetActive\(\) && keys\(\)\.length \? `\$\{link\(\)\}\\u0000\$\{keys\(\)\.join\(","\)\}` : ""\)\);/, "keyed on a memo of the line and the ids");
  assert.match(hook, /createEffect\(want, \(w\) => \{/);
  assert.match(hook, /hydrator\.want\("thread", id\)/);
  assert.match(hook, /equals: \(a, b\) => a\.length === b\.length && a\.every\(\(x, i\) => x === b\[i\]\)/, "the same ids never watch again");
  // Both pickers name a chosen thread from it first.
  assert.equal((reach.match(/chosen(?:Threads)?\(\)\.get\(n\) \?\? the\(\)\.row\("thread", n\)/g) ?? []).length, 2);
  assert.match(reach, /useChosenThreads\(\(\) => \(t\(\)\.kind === "only" \? \(t\(\) as \{ threads: string\[\] \}\)\.threads : \[\]\)\)/);
});

test("what a list held counts only the threads the hub's listed bucket holds (#26706 P2-2)", () => {
  const js = ts.transpileModule(fnText(reach, "listedByHub"), { compilerOptions: { target: ts.ScriptTarget.ES2022, module: ts.ModuleKind.ESNext } }).outputText;
  const listedByHub = new Function(`${js.replace(/^export /m, "")}; return listedByHub;`)();
  assert.equal(listedByHub({ origin: { kind: "member", member: "mem_1" } }), true);
  assert.equal(listedByHub({ origin: { kind: "channel", channel: "iMessage", contact: "ctc_1" } }), true);
  assert.equal(listedByHub({ origin: { kind: "hub", why: "Hive check-in", hidden: true } }), false, "a hidden check-in");
  assert.equal(listedByHub({ origin: { kind: "hub", why: "Work", scope: { kind: "item", item: "itm_1" } } }), false, "a dispatched worker");
  assert.equal(listedByHub({ origin: { kind: "hub", why: "A discussion" } }), true, "a hub discussion shown");
  assert.equal(listedByHub({ origin: { kind: "routine", routine: "rtn_1" } }), false, "a routine's unlisted run");
  assert.equal(listedByHub({ origin: { kind: "routine", routine: "rtn_1", listed: true } }), true);
  assert.equal(listedByHub({ origin: { kind: "thread", thread: "thr_1" }, parent: { thread: "thr_1", as: "helper" } }), false, "a helper");
  // Both pages count it.
  assert.equal((reach.match(/\{ held: \(\) => roots\(\)\.filter\(listedByHub\)\.length \}/g) ?? []).length, 2);
});

const HUB = resolve(dirname(fileURLToPath(import.meta.url)), "../../../target/release/pill-hub");
const J = JSON.stringify;
const hubCmd = (hub, name, args) => JSON.parse(execFileSync(HUB, ["cmd", name, J(args), "--data", hub]).toString());
const hubRows = (hub, kind) => JSON.parse(execFileSync(HUB, ["get", "rows", J({ kind }), "--data", hub]).toString()).result.map((r) => r.row);

/**
 * How many Home threads the test makes: past six of the hub's pages (50 each). A press reads on until one more row than
 * the list holds is read (`atLeast`), and the older Home threads the working set held already count, so a press may
 * read more than one page: this many needs Load more pressed at least twice.
 */
const SEEDED = 300;

test("past two pages of Home threads, Load more in Access's Which threads reads each next page until every one can be picked (S3c-FU M7)", { timeout: 300_000 }, async (t) => {
  const app = await openApp({ width: 1440, height: 900, signal: t.signal });
  const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
  try {
    const title = (i) => `Reach page ${String(i + 1).padStart(3, "0")}`;
    for (let i = 0; i < SEEDED; i++) hubCmd(app.hub, "thread.create", { title: title(i), harness: "claude-code" });
    const project = hubRows(app.hub, "project")[0]?.id;
    assert.ok(project, "the demo holds a project");
    // Cold on a project: the copy this device kept is let go, so the hub sends a working set holding Home's first few.
    await app.run(`__pill.go({ project: ${J(project)}, screen: { kind: "none" } })`);
    await sleep(1000);
    await reloadCold(app);
    await app.until(`!!window.__pill?.the?.().status?.caughtUp`, 60_000);
    assert.equal(await app.run(`window.__pill.the().workingSetActive`), true, "a working set: Home is read a page at a time");
    // The iMessage line's Access: "Personal & Home" set to Some threads asks which, its sheet opened at once.
    await app.run(`__pill.go({ project: null, screen: { kind: "assistant", tab: "lines", sel: "line:iMessage" } })`);
    const home = `[...(document.querySelector('.lnacc')?.querySelectorAll('.u-list > li') ?? [])].find((li) => li.querySelector('.u-row-n')?.textContent.trim() === 'Personal & Home')`;
    await app.until(`!!${home}?.querySelector('select')`, 30_000);
    await app.run(`(() => { const s = ${home}.querySelector('select'); s.value = 'only'; s.dispatchEvent(new Event('change', { bubbles: true })); return true; })()`);
    const TICKS = `document.querySelectorAll('ul.u-set-ticks[aria-label="Which threads"] > li')`;
    const MORE = `[...document.querySelectorAll('button.pgm')].find((b) => b.getBoundingClientRect().height > 0 && b.closest('.u-set-ticks') === null && document.querySelector('ul.u-set-ticks[aria-label="Which threads"]')?.parentElement?.contains(b))`;
    const SEEDED_SHOWN = `[...${TICKS}].filter((li) => /^Reach page \\d{3}$/.test(li.querySelector('.u-row-n')?.textContent.trim() ?? '')).length`;
    // The first page is read as the sheet opens: Load more is offered once it lands, and the list holds less than all.
    await app.until(`${TICKS}.length > 0 && !!${MORE} && ${MORE}.getAttribute('aria-busy') !== 'true'`, 30_000);
    const first = await app.run(SEEDED_SHOWN);
    assert.ok(first > 0 && first < SEEDED, `one page offers some of the seeded threads, not all: ${first}`);
    assert.match(await app.run(`${MORE}.textContent.trim()`), /^Load more( · [\d,]+)?$/, "words and a count, never a sentence");
    let presses = 0;
    let held = await app.run(`${TICKS}.length`);
    for (; presses < 10; presses++) {
      const more = await app.run(`!!${MORE}`);
      if (!more) break;
      await app.run(`${MORE}.click()`);
      // Each press adds rows to the list (a page read lands in the copy, and the list draws it), or ends the hub's list.
      const next = await app.until(`(() => { const n = ${TICKS}.length; const b = ${MORE}; return n > ${held} && (!b || b.getAttribute('aria-busy') !== 'true') ? n : null; })()`, 30_000);
      assert.ok(next > held, `press ${presses + 1}: the list grew (${held} → ${next})`);
      held = next;
      await sleep(300);
    }
    assert.ok(presses >= 2, `Load more was pressed past two pages (${presses})`);
    // Every page read: Load more is gone, and every seeded thread can be picked.
    await app.until(`!${MORE}`, 15_000);
    assert.equal(await app.run(SEEDED_SHOWN), SEEDED, "every seeded Home thread offered");
    const missing = await app.run(`(() => { const names = new Set([...${TICKS}].map((li) => li.querySelector('.u-row-n')?.textContent.trim())); return ${J(Array.from({ length: SEEDED }, (_, i) => title(i)))}.filter((t) => !names.has(t)); })()`);
    assert.deepEqual(missing, []);
  } finally {
    await app.close();
  }
});
