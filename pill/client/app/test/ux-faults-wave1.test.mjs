// UX Faults Wave 1: plain faults the desktop and phone reviews found, each held here.
// - Files: a health beat never reads the folder again or blanks its rows; "No machine is paired yet" only once the
//   machines are in.
// - A file's first open keeps its plain text on screen until its numbered lines are drawn: never blank between.
// - Back steps back one screen in the app: every move to another address is an entry of its own.
// - Light's raised controls stand off the page as Dark's do.
// - An ordered list's number gutter fits "150." and "1000.".
// - The sidebar's Routines count and the Routines screen's count are one number.
// - A command an ask would run is set in the code face.

import { test } from "node:test";
import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { load } from "./ts.mjs";

const live = !!process.env.CHROME;
const step = (what) => console.log(`step: ${what}`);
const HUB = resolve(dirname(fileURLToPath(import.meta.url)), "../../../target/release/pill-hub");
const rows = (hub, kind) => JSON.parse(execFileSync(HUB, ["get", "rows", JSON.stringify({ kind }), "--data", hub]).toString()).result.map((r) => r.row);
const cmd = (hub, name, args) => JSON.parse(execFileSync(HUB, ["cmd", name, JSON.stringify(args), "--data", hub]).toString());

// ---------------------------------------------------------------- units

// What `route.ts` reads of the page when it loads: an address, and a browser's history as a stack of entries, each
// with its state, that `go(n)` moves through and tells of as a hash change (every write logged in `entries`).
const entries = [];
const listeners = {};
const stack = [{ state: null, url: "#/" }];
let at = 0;
globalThis.location = { hash: "#/" };
const moveTo = (i) => {
  at = i;
  globalThis.location.hash = stack[at].url;
  for (const f of listeners.hashchange ?? []) f();
};
globalThis.history = {
  get state() {
    return stack[at].state;
  },
  get length() {
    return stack.length;
  },
  pushState: (s, _t, url) => {
    entries.push(["push", url]);
    stack.splice(at + 1, Infinity, { state: s, url });
    at = stack.length - 1;
    globalThis.location.hash = url;
  },
  replaceState: (s, _t, url) => {
    entries.push(["replace", url]);
    stack[at] = { state: s, url };
    globalThis.location.hash = url;
  },
  go: (n) => (entries.push(["go", n]), moveTo(at + n)),
  back: () => (entries.push(["go", -1]), moveTo(at - 1)),
};
globalThis.window = { matchMedia: () => ({ matches: false, addEventListener() {} }), addEventListener: (type, f) => (listeners[type] ??= []).push(f) };
globalThis.performance ??= { now: () => 0 };

const R = await load("route", { "./sync": "const the = () => ({ view() {} }), warm = () => {};" });
const X = await load("files/explorer");
const L = await load("md/lists");
const T = await load("runs/target");
const N = await load("asks/native");
const F = await load("shell/outcomeFolds");
const { flush } = await import(import.meta.resolve("solid-js"));
const hashOf = (project, screen) => R.hashOf({ project, screen });

test("Back steps back one screen: a move to another place is an entry of its own; the same place, or `replace`, writes over", () => {
  R.go({ project: null, screen: { kind: "none" } });
  entries.length = 0;
  R.go({ project: null, screen: { kind: "needs" } });
  R.go({ project: null, screen: { kind: "runs" } });
  R.go({ project: null, screen: { kind: "runs" } });
  R.go({ project: null, screen: { kind: "usage", range: "7d" } });
  R.go({ project: null, screen: { kind: "usage", range: "30d" } }, { replace: true });
  assert.deepEqual(entries, [
    ["push", "#/inbox"],
    ["push", "#/runs"],
    ["replace", "#/runs"],
    ["push", hashOf(null, { kind: "usage", range: "7d" })],
    ["replace", hashOf(null, { kind: "usage", range: "30d" })],
  ]);
  // Every entry knows the one behind it in this session, a range written over in place included.
  assert.deepEqual(R.previousPlace(), { project: null, screen: { kind: "runs" } });
  assert.equal(history.state.pillAt, hashOf(null, { kind: "usage", range: "30d" }));
});

test("a revisit is an entry of its own: nothing steps silently back; a close onto the screen behind steps back to it", () => {
  const project = "prj_1";
  const outcome = { kind: "outcome", id: "out_1" };
  R.go({ project, screen: { kind: "none" } });
  entries.length = 0;
  // Opened, then closed onto the screen it was opened from (written over in place): stepped back to, so the stack
  // never holds the project twice in a row.
  R.go({ project, screen: outcome });
  R.go({ project, screen: { kind: "none" } }, { replace: true });
  assert.deepEqual(entries, [["push", hashOf(project, outcome)], ["go", -1]]);
  assert.equal(location.hash, hashOf(project, { kind: "none" }));
  // Opened, a task in it opened, then the outcome closed from there (`closeTo`, as Outcome's Close runs it): both are
  // stepped back over at once, so Back never opens the closed outcome again.
  entries.length = 0;
  const depth = at;
  R.go({ project, screen: outcome });
  R.go({ project, screen: { ...outcome, item: "itm_1" } });
  R.closeTo({ project, screen: { kind: "none" } }, (p) => p.project === project && p.screen.kind === "outcome" && p.screen.id === "out_1");
  flush();
  assert.deepEqual(entries.map((e) => e[0]), ["push", "push", "go"]);
  assert.deepEqual(entries.at(-1), ["go", -2]);
  assert.equal(location.hash, hashOf(project, { kind: "none" }));
  assert.equal(at, depth, "back on the project's own entry");
  assert.notEqual(R.previousPlace()?.screen.kind, "outcome", "Back never reopens the closed outcome");
  // A thread, an ask opened from it, then the thread again by a press: a new entry (the pillTrail rewind is gone), so
  // Back from it goes to the ask, and Back again to the thread, as the browser's own Back does.
  entries.length = 0;
  R.go({ project, screen: { kind: "thread", id: "thr_1" } });
  R.go({ project, screen: { kind: "needs", ask: "ask_1" } });
  R.go({ project, screen: { kind: "thread", id: "thr_1" } });
  assert.deepEqual(entries.map((e) => e[0]), ["push", "push", "push"], "three presses, three entries");
  assert.deepEqual(R.previousPlace(), { project, screen: { kind: "needs", ask: "ask_1" } });
  R.goBack();
  flush();
  assert.equal(location.hash, hashOf(project, { kind: "needs", ask: "ask_1" }));
  R.goBack();
  flush();
  assert.equal(location.hash, hashOf(project, { kind: "thread", id: "thr_1" }));
});

test("Back and Forward leave a screen as a press does: the drawer put away, a brief dropped", () => {
  R.go({ project: "prj_1", screen: { kind: "runs" } });
  // A brief for a new discussion, opened from Routines, then Back.
  R.discussBrief({ project: "prj_1", kind: "New role", title: "A role", facts: [], instruction: "Make it." });
  flush();
  assert.equal(R.brief()?.title, "A role");
  history.back();
  flush();
  assert.equal(location.hash, hashOf("prj_1", { kind: "runs" }));
  assert.equal(R.brief(), null, "the brief is dropped with the screen it was for");
  // On a phone: the drawer open over a screen; Back puts it away.
  R.go({ project: "prj_1", screen: { kind: "wiki" } });
  R.setDrawer(true);
  flush();
  assert.equal(R.drawer(), true);
  history.back();
  flush();
  assert.equal(location.hash, hashOf("prj_1", { kind: "runs" }));
  assert.equal(R.drawer(), false, "the screen Back went to is the one seen");
});

test("Files: a folder already listed or being read is kept; another folder or machine is read; rows kept through a blip", () => {
  const listed = { node: "n1", asked: "~", path: "/home/me", loading: false };
  // The same machine and folder again (a health beat, a redraw): kept, whether asked by `~` or by where it resolved.
  assert.equal(X.folderRead(listed, "n1", "~"), "keep");
  assert.equal(X.folderRead(listed, "n1", "/home/me"), "keep");
  // Still being read: kept, never asked twice.
  assert.equal(X.folderRead({ ...listed, loading: true }, "n1", "~"), "keep");
  // Another folder, another machine, nothing yet: read.
  assert.equal(X.folderRead(listed, "n1", "/srv"), "read");
  assert.equal(X.folderRead(listed, "n2", "~"), "read");
  assert.equal(X.folderRead(null, "n1", "~"), "read");
  // Rows listed before the machine went away for a moment: read again with them kept.
  assert.equal(X.folderRead({ ...listed, stale: true }, "n1", "~"), "refresh");
  assert.equal(X.folderRead({ ...listed, stale: true }, "n1", "/srv"), "read");
});

test("Files: a read that failed for a moment is asked again; one the folder refused is kept", () => {
  const failed = (error) => ({ node: "n1", asked: "/srv", path: "/srv", loading: false, error });
  for (const error of ["offline", "the line dropped", "the machine did not answer", "the machine went away", "Studio is away", "no machine is connected", "files.read: timed out after 30s", "/srv: Operation timed out (os error 60)", "/srv is on none of the connected machines (Box: not found; Pi: the machine did not answer)"]) {
    assert.equal(X.transientError(error), true, error);
    assert.equal(X.folderRead(failed(error), "n1", "/srv"), "read", error);
  }
  // `#24949` R1: a folder whose path holds "timeout" or "did not answer", refused or gone for good, is kept.
  for (const error of ["ls: /srv: Permission denied", "No such file or directory (os error 2)", "/srv is not a folder", "that machine isn't paired any more", "refused: /srv/timeouts/.env holds secrets, which are never read", "/srv/did not answer is outside the folders this thread may read", "/srv/timeout: No such file or directory (os error 2)", "/srv is on none of the connected machines (Box: not found)"]) {
    assert.equal(X.transientError(error), false, error);
    assert.equal(X.folderRead(failed(error), "n1", "/srv"), "keep", error);
  }
  // Still being read again: never asked twice.
  assert.equal(X.folderRead({ ...failed("offline"), loading: true }, "n1", "/srv"), "keep");
});

test("Files: the machine going away keeps the rows on screen, a read of them in flight included; nothing else", () => {
  const rows = [{ name: "a" }, { name: "b" }];
  const listed = { node: "n1", asked: "/srv", path: "/srv", entries: rows, after: null, error: "", loading: false };
  assert.deepEqual(X.offlineListing(listed, "n1"), { ...listed, stale: true });
  // A refresh in flight, its rows still on screen: kept, no longer loading.
  assert.deepEqual(X.offlineListing({ ...listed, loading: true }, "n1"), { ...listed, loading: false, stale: true });
  // A first read with nothing on screen yet, a failed read, another machine, no machine: nothing kept.
  assert.equal(X.offlineListing({ ...listed, entries: [], loading: true }, "n1"), null);
  assert.equal(X.offlineListing({ ...listed, error: "offline" }, "n1"), null);
  assert.equal(X.offlineListing(listed, "n2"), null);
  assert.equal(X.offlineListing(listed, ""), null);
  assert.equal(X.offlineListing(null, "n1"), null);
});

test("Outcomes: how far the list was opened outlives the list drawn anew for the same project; another project starts at a page", () => {
  const open = () => F.heldFolds(() => "prj_1");
  const a = open();
  a.setLimit((n) => n + 20);
  a.setShowDone(true);
  flush();
  // The list drawn anew (its project's row read again): as it was left.
  const b = open();
  assert.equal(b.limit(), 8 + 20);
  assert.equal(b.showDone(), true);
  assert.equal(b.doneLimit(), 8);
  // Another project, then back: each starts at a page.
  const other = F.heldFolds(() => "prj_2");
  assert.equal(other.limit(), 8);
  assert.equal(other.showDone(), false);
  const again = open();
  assert.equal(again.limit(), 8);
});

test("an ordered list's gutter: its longest number's digits, from its start, either way it counts", () => {
  assert.equal(L.olDigits(1, 9), 1);
  assert.equal(L.olDigits(1, 99), 2);
  assert.equal(L.olDigits(1, 100), 3);
  assert.equal(L.olDigits(1, 150), 3);
  assert.equal(L.olDigits(1, 1000), 4);
  assert.equal(L.olDigits(95, 10), 3);
  assert.equal(L.olDigits(100, 1), 3);
  assert.equal(L.olDigits(1000, 3, true), 4);
  assert.equal(L.olDigits(-5, 3), 2);
  assert.equal(L.olDigits(Number.NaN, 120), 3);
});

test("Routines: the sidebar's count and the screen's count read one test", () => {
  const at = (project, state, scope = project ? { kind: "project", project } : { kind: "workspace" }) => ({ state, scope });
  // At Home: the routines outside projects, on or off, never a proposal.
  assert.equal(T.listedRoutine(at(null, "on"), null), true);
  assert.equal(T.listedRoutine(at(null, "off"), null), true);
  assert.equal(T.listedRoutine(at(null, "proposed"), null), false);
  assert.equal(T.listedRoutine(at("prj_1", "on"), null), false);
  assert.equal(T.listedRoutine({ state: "on", scope: { kind: "project" } }, null), false);
  // In a project: its own, on or off.
  assert.equal(T.listedRoutine(at("prj_1", "on"), "prj_1"), true);
  assert.equal(T.listedRoutine(at("prj_1", "off"), "prj_1"), true);
  assert.equal(T.listedRoutine(at("prj_1", "proposed"), "prj_1"), false);
  assert.equal(T.listedRoutine(at("prj_2", "on"), "prj_1"), false);
});

test("a job's change said in words: the command apart, to set as code; any other change is left whole", () => {
  const job = (command) => ({ spec: { of: { kind: "setting", command: { name: "job.start", args: { command } } } } });
  assert.deepEqual(N.jobCommandWords(job("bash boat-run.sh"), "bash boat-run.sh\nRuns in a new boat.dev sandbox\nStops after 90 minutes"), {
    command: "bash boat-run.sh",
    rest: "Runs in a new boat.dev sandbox\nStops after 90 minutes",
  });
  assert.deepEqual(N.jobCommandWords(job("  ls -la "), "ls -la"), { command: "ls -la", rest: "" });
  assert.equal(N.jobCommandWords(job("ls"), "Something else"), null);
  assert.equal(N.jobCommandWords({ spec: { of: { kind: "setting", command: { name: "rule.add", args: { command: "x" } } } } }, "x"), null);
  assert.equal(N.jobCommandWords({}, "ls"), null);
});

// ---------------------------------------------------------------- in the app

test("in the app: Back, Light's raised controls, a 150-item list, a file's first open, Routines' count, Files", { skip: !live && "CHROME is not set" }, async (t) => {
  const { openApp } = await import("./browser.mjs");
  const app = await openApp({ width: 1440, height: 900, signal: t.signal });
  try {
    step("Back steps back one screen at a time, inside the app");
    await app.run(`__pill.go({ project: null, screen: { kind: "none" } })`);
    const len0 = await app.run(`history.length`);
    for (const kind of ["needs", "runs", "usage"]) {
      await app.run(`__pill.go({ project: null, screen: { kind: ${JSON.stringify(kind)} } })`);
      await app.until(`location.hash === '#/${kind === "needs" ? "inbox" : kind}'`);
    }
    assert.equal(await app.run(`history.length`), len0 + 3, "three moves, three entries");
    await app.run(`history.back()`);
    await app.until(`location.hash === '#/runs' && !!document.querySelector('.main h1#b-h')`, 10_000);
    await app.run(`history.back()`);
    await app.until(`location.hash === '#/inbox'`, 10_000);
    await app.run(`history.forward()`);
    await app.until(`location.hash === '#/runs'`, 10_000);

    step("Light: a raised control stands off the page; Dark unchanged");
    const tokens = `(() => { const s = getComputedStyle(document.querySelector('.scr')); return { ground: s.getPropertyValue('--ground').trim(), control: s.getPropertyValue('--control').trim(), mode: document.querySelector('.scr').dataset.mode }; })()`;
    const ink = await app.run(tokens);
    assert.equal(ink.mode, "ink");
    assert.equal(ink.control.toUpperCase(), "#2A2B27", JSON.stringify(ink));
    await app.send("Page.navigate", { url: `http://127.0.0.1:${app.port}/?mode=paper#/` });
    await app.until(`document.querySelector('.scr')?.dataset.mode === 'paper'`, 20_000);
    const paper = await app.run(tokens);
    assert.notEqual(paper.control.toUpperCase(), paper.ground.toUpperCase(), `Light's control is not the ground: ${JSON.stringify(paper)}`);
    assert.equal(paper.control.toUpperCase(), "#DEDED9");

    step("a file's first open: its plain text stays on screen until its numbered lines are drawn");
    // A fresh page, the code library not yet loaded: every frame from the mount until drawn has something on screen.
    const text = Array.from({ length: 96 }, (_, i) => `export const line${i} = ${i}; // ${"x".repeat(i % 40)}`).join("\n");
    await app.run(`(() => {
      const host = document.createElement('div');
      host.className = 'th wf-code';
      host.style.cssText = 'position:fixed;inset:0;overflow:auto;z-index:50;padding:16px;background:var(--ground)';
      (document.querySelector('.pd') ?? document.body).append(host);
      const el = document.createElement('div'); host.append(el);
      window.__wfFrames = { blank: 0, plain: 0, drawn: 0, both: 0 };
      window.__wfStop = __pillCode.code(el, 'route.ts', ${JSON.stringify(text)});
      const look = () => {
        const box = el.querySelector('.pz-d');
        const plain = !!box?.querySelector(':scope > pre.out') && box.querySelector(':scope > pre.out').getBoundingClientRect().height > 100;
        const lines = box?.querySelector('diffs-container')?.shadowRoot?.querySelectorAll('[data-line]').length ?? 0;
        const f = window.__wfFrames;
        if (plain && lines) f.both++;
        else if (plain) f.plain++;
        else if (lines) f.drawn++;
        else f.blank++;
        if (f.drawn < 5) requestAnimationFrame(look);
      };
      requestAnimationFrame(look);
      return true;
    })()`);
    await app.until(`window.__wfFrames.drawn >= 5`, 30_000);
    const frames = await app.run(`window.__wfFrames`);
    assert.equal(frames.blank, 0, `never blank between the plain text and the drawn lines: ${JSON.stringify(frames)}`);
    assert.equal(await app.run(`!!document.querySelector('.wf-code .pz-d > pre.out')`), false, "the plain text goes once the lines are drawn");
    await app.run(`(window.__wfStop?.(), document.querySelector('.wf-code').remove(), true)`);

    step("a 150-item ordered list: its numbers start inside the text's own edge");
    const md = Array.from({ length: 150 }, (_, i) => `${i + 1}. Item ${i + 1}`).join("\n");
    await app.run(`(() => {
      const host = document.createElement('div');
      host.className = 'th wf-list';
      host.style.cssText = 'position:fixed;inset:0;overflow:auto;z-index:50;padding:0 16px;background:var(--ground);width:390px';
      (document.querySelector('.pd') ?? document.body).append(host);
      window.__wfList = __pillWords.mount(host, { text: ${JSON.stringify(md)} });
      return true;
    })()`);
    await app.until(`document.querySelectorAll('.wf-list ol > li').length === 150 && document.querySelector('.wf-list ol')?.hasAttribute('data-ol-wide')`, 20_000);
    const list = await app.run(`(() => {
      const ol = document.querySelector('.wf-list ol'), li = ol.querySelector(':scope > li:last-child'), root = document.querySelector('.wf-list .pz-w');
      const c = document.createElement('canvas').getContext('2d'); c.font = getComputedStyle(li).font;
      const marker = c.measureText('150. ').width;
      const pad = parseFloat(getComputedStyle(ol).paddingInlineStart);
      return { d: ol.style.getPropertyValue('--ol-d'), pad, marker, start: li.getBoundingClientRect().left - marker, edge: root.getBoundingClientRect().left };
    })()`);
    assert.equal(list.d, "3");
    assert.ok(list.pad >= list.marker, `the gutter holds "150. ": ${JSON.stringify(list)}`);
    assert.ok(list.start >= list.edge - 0.5, `the marker starts inside the text's own edge: ${JSON.stringify(list)}`);
    await app.run(`(document.querySelector('.wf-list').remove(), true)`);

    step("Routines: one turned off, the sidebar's count and the screen's count still agree");
    const routines = rows(app.hub, "routine").filter((r) => r.scope?.project && r.state !== "proposed");
    assert.ok(routines.length >= 2, "the seed's project has routines");
    const project = routines[0].scope.project;
    cmd(app.hub, "routine.turn_off", { routine: routines[0].id });
    await app.run(`__pill.go({ project: ${JSON.stringify(project)}, screen: { kind: "runs" } })`);
    const counts = `(() => {
      const side = [...document.querySelectorAll('.col button.row')].find((b) => b.querySelector('.one')?.textContent.trim().startsWith('Routines'));
      // The Unified list (U6-R2, UNIFIED_SPEC 7.11) has no count in its bar: the screen's count is the routines it lists.
      return { side: parseInt(side?.querySelector('.rc')?.textContent ?? 'NaN', 10), rows: document.querySelectorAll('.main ul.rl > li').length };
    })()`;
    await app.until(`(() => { const c = ${counts}; return c.rows > 0 && c.side === c.rows; })()`, 15_000).catch(async (e) => assert.fail(`${e.message.slice(0, 120)}: ${JSON.stringify(await app.run(counts))}`));

    step("Files: never 'No machine is paired yet' while the machines load, and listed rows never blank or read again");
    await app.send("Page.addScriptToEvaluateOnNewDocument", {
      source: `window.__nil = false; new MutationObserver(() => { for (const p of document.querySelectorAll('.fx-b > .nil')) if (p.textContent.includes('No machine is paired yet')) window.__nil = true; }).observe(document, { childList: true, subtree: true, characterData: true });`,
    });
    // A folder with files in it whatever the machine's home holds (a sandbox's home has only dotfiles): this app's own.
    const node = rows(app.hub, "node").map((r) => r.id)[0];
    assert.ok(node, "the demo has a machine");
    const folder = resolve(dirname(fileURLToPath(import.meta.url)), "..");
    await app.send("Page.navigate", { url: `http://127.0.0.1:${app.port}/#/files/${encodeURIComponent(node)}/${encodeURIComponent(folder)}` });
    const rowsShown = `document.querySelectorAll('.fx-t tbody tr').length`;
    await app.until(`${rowsShown} > 0`, 30_000).catch(async (e) => assert.fail(`${e.message.slice(0, 120)}: ${await app.run(`location.hash + ' | ' + (document.querySelector('.fx-b')?.innerText ?? '(no Files)').slice(0, 400)`)}`));
    assert.equal(await app.run(`window.__nil`), false, "the empty state never showed while the machines were loading");
    await app.run(`(() => { const p = __pill.the(); const o = p.files.bind(p); window.__folderReads = 0; window.__blank = 0; p.files = (a) => (a?.what === 'folder' && window.__folderReads++, o(a)); window.__watch = setInterval(() => { if (!document.querySelectorAll('.fx-t tbody tr').length || document.querySelector('.fx-list .tk')) window.__blank++; }, 50); return true; })()`);
    // Long enough for the health beats the stand-in sends.
    await app.run(`new Promise((r) => setTimeout(r, 8000))`);
    const after = await app.run(`(clearInterval(window.__watch), { reads: window.__folderReads, blank: window.__blank })`);
    assert.deepEqual(after, { reads: 0, blank: 0 }, "the folder was neither read again nor blanked");
  } finally {
    await app.close();
  }
});

test("the Assistant at a phone's 390 to a finger: no view scrolls sideways, New senders and a channel's page included", { skip: !live && "CHROME is not set" }, async (t) => {
  const { openApp } = await import("./browser.mjs");
  const asId = (prefix, n) => `${prefix}_01JDAS${String(n).padStart(20, "0")}`;
  const app = await openApp({ width: 390, height: 844, signal: t.signal });
  try {
    await app.send("Emulation.setDeviceMetricsOverride", { width: 390, height: 844, deviceScaleFactor: 2, mobile: true });
    await app.send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 5 });
    await app.send("Emulation.setEmulatedMedia", { features: [{ name: "hover", value: "none" }, { name: "pointer", value: "coarse" }, { name: "any-hover", value: "none" }, { name: "any-pointer", value: "coarse" }] });
    for (const mode of ["ink", "paper"]) {
      await app.send("Page.navigate", { url: `http://127.0.0.1:${app.port}/${mode === "paper" ? "?mode=paper" : ""}#/` });
      await app.until(`!!window.__pill && !!document.querySelector('.scr')`, 30_000);
      await app.run(`window.__pill.assistant.fixture()`);
      const views = [["requests", "new-senders"], ["lines", "line:iMessage"], ["requests", null], ["requests", asId("arq", 1)], ["approved", asId("ctc", 2)], ["lines", asId("rtn", 1)]];
      for (const [tab, sel] of views) {
        step(`${mode} 390: ${tab}/${sel ?? "list"}`);
        await app.run(`window.__pill.go({ project: null, screen: ${JSON.stringify({ kind: "assistant", tab, ...(sel ? { sel } : {}) })} })`);
        await app.until(`!!document.querySelector('.asx .alp') && ${sel ? "!!document.querySelector('.asx .adp .adh')" : "true"}`, 10_000);
        await app.run(`new Promise((r) => setTimeout(r, 300))`);
        const sideways = await app.run(
          `[document.documentElement, ...document.querySelectorAll('.asx, .asx *')].filter((e) => e === document.documentElement || /(auto|scroll)/.test(getComputedStyle(e).overflowX)).filter((e) => e.scrollWidth > e.clientWidth + 2).map((e) => (e.className || e.tagName) + ' +' + (e.scrollWidth - e.clientWidth))`,
        );
        assert.deepEqual(sideways, [], `${mode} ${tab}/${sel ?? "list"}: nothing scrolls sideways`);
      }
      step(`${mode} 390: a switch beside a long name stays at the row's end, on its first line`);
      await app.run(`window.__pill.go({ project: null, screen: { kind: "assistant", tab: "lines", sel: "line:iMessage" } })`);
      // A channel's page is a ledger of rows (U4-A, UNIFIED_SPEC 7.8): each its name (`.lnk`) and its value (`.lnv`).
      await app.until(`[...document.querySelectorAll('.asx .adp .lnl>.lnr')].some((r) => r.querySelector(':scope>.lnv .u-switch'))`, 10_000);
      const sw = await app.run(`(async () => {
        const row = [...document.querySelectorAll('.asx .adp .lnl>.lnr')].find((r) => r.querySelector(':scope>.lnv .u-switch'));
        row.querySelector(':scope>.lnk').textContent = 'Routines on this channel, with a name long enough to take two lines here';
        await new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(r)));
        // The switch itself: its value cell may run the row's width, the switch at its end.
        const rr = row.getBoundingClientRect(), s = row.querySelector(':scope>.lnv .u-switch').getBoundingClientRect(), k = row.querySelector(':scope>.lnk').getBoundingClientRect();
        return { endGap: Math.round(rr.right - s.right), left: Math.round(s.left - rr.left), half: Math.round(rr.width / 2), beside: s.top < k.bottom && s.left >= k.right - 1 };
      })()`);
      assert.ok(sw.endGap <= 2 && sw.left > sw.half && sw.beside, `${mode}: the switch stays beside its name at the row's end: ${JSON.stringify(sw)} ${await app.run(`(() => { const row = [...document.querySelectorAll('.asx .adp .lnl>.lnr')].find((r) => r.querySelector(':scope>.lnv .u-switch')); const cs = getComputedStyle(row); return JSON.stringify({ display: cs.display, cols: cs.gridTemplateColumns, flex: cs.flexDirection, wrap: cs.flexWrap, lnv: getComputedStyle(row.querySelector(':scope>.lnv')).display }); })()`)}`);
      await app.run(`window.__pill.assistant.clear()`);
    }
  } finally {
    await app.close();
  }
});

test("a view made again (Unified to Split, writing to code and back): its plain text goes once the lines are drawn, every time", { skip: !live && "CHROME is not set" }, async (t) => {
  const { openApp } = await import("./browser.mjs");
  const app = await openApp({ width: 1440, height: 900, signal: t.signal });
  try {
    const host = (cls) => `(() => { const h = document.createElement('div'); h.className = 'th ${cls}'; h.style.cssText = 'position:fixed;inset:0;overflow:auto;z-index:50;padding:16px;background:var(--ground)'; (document.querySelector('.pd') ?? document.body).append(h); return h; })()`;
    // Drawn: its lines in the view, and no plain text left beside them, a few frames on.
    const drawn = (sel) =>
      `(() => { const box = document.querySelector('${sel} .pz-d'); const lines = box?.querySelector('diffs-container')?.shadowRoot?.querySelectorAll('[data-line]').length ?? 0; return lines > 0 && !box.querySelector(':scope > pre.out'); })()`;
    const settled = async (sel, what) => {
      await app.until(drawn(sel), 20_000).catch(() => assert.fail(`${what}: the plain text never went`));
      await app.run(`new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(() => setTimeout(r, 200))))`);
      assert.equal(await app.run(drawn(sel)), true, `${what}: still drawn, no plain text came back`);
    };

    step("a change, Unified, then Split, then Unified again");
    const before = Array.from({ length: 30 }, (_, i) => `line ${i}`).join("\n");
    const after = before.replace("line 7", "line seven").replace("line 20", "line twenty");
    await app.run(`(window.__wfDiff = __pillCode.diffLive(${host("wf-diff")}, 'notes.txt', ${JSON.stringify(before)}, ${JSON.stringify(after)}), true)`);
    await settled(".wf-diff", "Unified");
    await app.run(`(window.__wfDiff.style('split'), true)`);
    await settled(".wf-diff", "Split");
    await app.run(`(window.__wfDiff.style('unified'), true)`);
    await settled(".wf-diff", "Unified again");
    await app.run(`(window.__wfDiff.stop(), document.querySelector('.wf-diff').remove(), true)`);

    step("a file whose name turns from writing to code and back");
    const text = Array.from({ length: 40 }, (_, i) => `const line${i} = ${i};`).join("\n");
    await app.run(`(window.__wfLive = __pillCode.live(${host("wf-live")}, 'plan.md', ${JSON.stringify(text)}), true)`);
    await settled(".wf-live", "writing");
    await app.run(`(window.__wfLive.set('route.ts'), true)`);
    await settled(".wf-live", "code");
    await app.run(`(window.__wfLive.set('plan.md'), true)`);
    await settled(".wf-live", "writing again");
    await app.run(`(window.__wfLive.stop(), document.querySelector('.wf-live').remove(), true)`);
  } finally {
    await app.close();
  }
});

test("a phone: a screen's own Back goes to the screen before it, seen; never a drawer over a ghost address", { skip: !live && "CHROME is not set" }, async (t) => {
  const { openApp } = await import("./browser.mjs");
  const app = await openApp({ width: 390, height: 844, signal: t.signal });
  try {
    await app.send("Emulation.setDeviceMetricsOverride", { width: 390, height: 844, deviceScaleFactor: 2, mobile: true });
    await app.send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 5 });
    const seen = `(() => { const m = document.querySelector('.app.phn > .main'); return !document.querySelector('.app.side') && !!m && getComputedStyle(m).display !== 'none'; })()`;
    await app.run(`__pill.go({ project: null, screen: { kind: "needs" } })`);
    await app.until(`location.hash === '#/inbox' && ${seen}`, 15_000);
    // The Queue is a screen pushed over the list: its Back is the app's one Back, back to where it was opened from.
    const BACK = `document.querySelector('.main .pgh button[aria-label^="Back"]')`;
    await app.run(`__pill.go({ project: null, screen: { kind: "queue" } })`);
    await app.until(`location.hash === '#/queue' && ${seen} && !!${BACK}`, 15_000);
    assert.equal(await app.run(`${BACK}.getAttribute('aria-label')`), "Back to Inbox", "it says where it goes");
    step("the screen's own Back: the Inbox, seen, with its own address");
    await app.run(`${BACK}.click()`);
    await app.until(`location.hash === '#/inbox' && ${seen}`, 10_000).catch(async () =>
      assert.fail(`Back left a ghost address or the drawer up: ${JSON.stringify(await app.run(`({ hash: location.hash, side: !!document.querySelector('.app.side') })`))}`),
    );
    step("the system's Forward: the Queue again");
    await app.run(`history.forward()`);
    await app.until(`location.hash === '#/queue' && ${seen}`, 10_000);
  } finally {
    await app.close();
  }
});

test("the sidebar's outcomes: Show more stays opened when the list is drawn anew for its project, and starts at a page for another", { skip: !live && "CHROME is not set" }, async (t) => {
  const { openApp } = await import("./browser.mjs");
  const app = await openApp({ width: 1440, height: 900, signal: t.signal });
  try {
    const project = app.world.projects[0];
    for (let i = 1; i <= 12; i++) cmd(app.hub, "outcome.create", { project, title: `Extra outcome ${i}` });
    const rowsShown = `document.querySelectorAll('.col li.og').length`;
    const more = `document.querySelector('.col .og-pg .row[data-more-toggle=expand]')`;
    await app.run(`__pill.go({ project: ${JSON.stringify(project)}, screen: { kind: "none" } })`);
    await app.until(`${rowsShown} === 8 && !!${more}`, 20_000);
    // Open and later both: those put off for later are rows of the same list.
    const total = rows(app.hub, "outcome").filter((o) => o.project === project && !o.parent && (o.state === "open" || o.state === "later")).length;
    assert.ok(total > 8, `more outcomes than a page: ${total}`);
    await app.run(`${more}.click()`);
    await app.until(`${rowsShown} === ${Math.min(total, 28)}`, 10_000);
    step("the list drawn anew for the same project (Home, then the project again): as it was left");
    await app.run(`__pill.go({ project: null, screen: { kind: "none" } })`);
    await app.until(`${rowsShown} === 0`, 10_000);
    await app.run(`__pill.go({ project: ${JSON.stringify(project)}, screen: { kind: "none" } })`);
    await app.until(`${rowsShown} === ${Math.min(total, 28)}`, 10_000);
    step("another project, then back: a page again");
    const other = app.world.projects[1];
    await app.run(`__pill.go({ project: ${JSON.stringify(other)}, screen: { kind: "none" } })`);
    await app.until(`${rowsShown} <= 8`, 10_000);
    await app.run(`__pill.go({ project: ${JSON.stringify(project)}, screen: { kind: "none" } })`);
    await app.until(`${rowsShown} === 8`, 10_000);
  } finally {
    await app.close();
  }
});
