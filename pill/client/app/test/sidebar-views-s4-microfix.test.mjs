// Sidebar Pages S4, Step 4b micro-fix round (#21329): the CUA pass's P2s and Review 2c's Minors, held with no page.
//   P2-1: Refresh says "Refreshed" only when every action ran: one waiting for its machine says the hub's words, one
//         waiting for approval leaves the Needs approval banner alone, a failure says so.
//   P2-2: a file beside the thread offers Pin to sidebar / Unpin from sidebar as Expanded and Files do.
//   m2:   the View's host gets the device's sign-in calls through a typed adapter, never a double cast.
//   m3:   a View on an older hub is told `pill.auth` is not there (`pageAuth`), beside `memberStore`.
// P2-3 (Not sent on a phone) is held in a real browser: sidebar-views-s4-screen.test.mjs.

import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { load } from "./ts.mjs";

const M = await load("views/model");
const read = (rel) => readFileSync(new URL(`../src/${rel}`, import.meta.url), "utf8");

/** A Refresh run against answers by action name: a value is returned, an Error thrown. */
async function refreshWith(answers) {
  const asked = [];
  const ran = [];
  const said = await M.runRefresh(
    Object.keys(answers).map((name) => ({ name })),
    {
      run: async (name) => {
        ran.push(name);
        const a = answers[name];
        if (a instanceof Error) throw a;
        return a;
      },
      notApproved: (e) => /not approved to run/i.test(String(e?.message ?? e)),
      asked: (name) => asked.push(name),
    },
  );
  return { said, asked, ran };
}

const waiting = (words) => ({ state: "waiting", ...(words === undefined ? {} : { waiting: words }) });
const notApproved = () => new Error("this action is not approved to run on Studio Mac");

test("P2-1: every action ran: Refreshed", async () => {
  const r = await refreshWith({ pull: { state: "done", rows: 3 }, sync: null });
  assert.equal(r.said, "Refreshed");
  assert.deepEqual(r.ran, ["pull", "sync"], "each action, in turn");
  assert.deepEqual(r.asked, []);
});

test("P2-1: an action waiting for its machine says so, never Refreshed", async () => {
  assert.equal((await refreshWith({ pull: waiting("Will refresh when Studio Mac is back") })).said, "Will refresh when Studio Mac is back");
  assert.equal((await refreshWith({ pull: waiting() })).said, "Will refresh when the machine is back", "no words from the hub");
  assert.equal((await refreshWith({ pull: waiting("  ") })).said, "Will refresh when the machine is back", "blank words from the hub");
  const mixed = await refreshWith({ pull: { state: "done" }, sync: waiting("Will refresh when Laptop is back") });
  assert.equal(mixed.said, "Will refresh when Laptop is back", "one ran, one waits");
  assert.notEqual(mixed.said, "Refreshed");
});

test("P2-1: an action waiting for approval shows its banner and toasts nothing", async () => {
  const r = await refreshWith({ pull: notApproved() });
  assert.equal(r.said, null);
  assert.deepEqual(r.asked, ["pull"], "the Needs approval banner names it");
  const mixed = await refreshWith({ pull: { state: "done" }, sync: notApproved() });
  assert.equal(mixed.said, null, "one ran, one waits for approval: no Refreshed");
  assert.deepEqual(mixed.asked, ["sync"]);
});

test("P2-1: a failure says so first", async () => {
  assert.equal((await refreshWith({ pull: new Error("boom") })).said, "Some data could not be refreshed. Try again.");
  const all = await refreshWith({ a: waiting("Will refresh when Laptop is back"), b: notApproved(), c: new Error("boom"), d: { state: "done" } });
  assert.equal(all.said, "Some data could not be refreshed. Try again.");
  assert.deepEqual(all.asked, ["b"]);
  assert.deepEqual(all.ran, ["a", "b", "c", "d"], "a failure does not stop the rest");
  assert.equal((await refreshWith({ a: waiting("Will refresh when Laptop is back"), b: notApproved() })).said, "Will refresh when Laptop is back", "waiting outranks approval");
});

test("P2-1: the View's bar toasts what runRefresh says, and nothing when it says nothing", () => {
  const src = read("views/ViewScreen.tsx");
  const body = src.slice(src.indexOf("const refresh = async"), src.indexOf("const copyLink"));
  assert.match(body, /await runRefresh\(refreshable\(v\(\)\)/);
  assert.match(body, /if \(said\) toast\(said\)/);
  assert.doesNotMatch(body, /toast\([^)]*"Refreshed"/, "no Refreshed of its own");
});

test("P2-2: a Deliverable's Pin to sidebar state, wherever it is seen", () => {
  assert.deepEqual(M.deliverablePinState(null, false), { pinned: false, disabled: false });
  assert.deepEqual(M.deliverablePinState({ status: "pinned" }, false), { pinned: true, disabled: false });
  assert.deepEqual(M.deliverablePinState({ status: "archived" }, false), { pinned: false, disabled: false }, "a hidden pin is pinned again in place");
  assert.deepEqual(M.deliverablePinState(null, true), { pinned: false, disabled: true }, "an archived file is never pinned anew");
  assert.deepEqual(M.deliverablePinState({ status: "draft" }, true), { pinned: false, disabled: true });
  assert.deepEqual(M.deliverablePinState({ status: "pinned" }, true), { pinned: true, disabled: false }, "an archived file pinned already is always unpinned");
});

test("P2-2: the Side Panel's shared surface gets the pin props", () => {
  const src = read("thread/Thread.tsx");
  const at = src.indexOf("<Show when={besideKey()} keyed>");
  assert.ok(at > 0, "no file beside the thread");
  const block = src.slice(at, src.indexOf("</Show>", src.indexOf("<SharedSurface", at)));
  const surface = block.slice(block.indexOf("<SharedSurface"));
  for (const prop of ["onLoaded={(l) => setRecord(l.deliverable)}", "sidebarPin={sidebarPin()}", "onToggleSidebarPin={toggleSidebarPin}", "onUnpinSidebar={"]) {
    assert.ok(surface.includes(prop), `SharedSurface beside the thread has no ${prop}`);
  }
  // A Deliverable: its pin on its own project's sidebar, once read (archived known), with the shared rule.
  assert.match(block, /deliverablePinState\(deliverablePin\(\), r\.archived\)/);
  assert.match(block, /pinOf\(views\(\), t\.id, pinScope\(\)\)/);
  assert.match(block, /toggleDeliverablePin\(views, t\.id, pinScope\(\), pinned\)/);
  // A machine's file: on Home's sidebar, as Files pins it.
  assert.match(block, /filePin\(views\(\), at\.node, at\.path, null\)/);
  assert.match(block, /toggleFilePin\(views, \{ node: at\.node, path: at\.path, name: [^}]+\}, null, pinned\)/);
  // Expanded keeps the same rule.
  assert.match(read("deliverables/DeliverablePage.tsx"), /deliverablePinState\(pin\(\), r\.archived\)/);
});

test("m2 + m3: a typed sign-in adapter, and pageAuth told to the View", () => {
  const src = read("views/ViewScreen.tsx");
  assert.doesNotMatch(src, /as unknown as AuthClient/);
  assert.match(src, /const authClient: AuthClient = \{/);
  for (const call of ["pageAuthStatus", "pageAuthConnect", "pageAuthDisconnect", "onSidebarPageAuthChanged"]) assert.match(src, new RegExp(`${call}: \\([^)]*\\) => the\\(\\)\\.${call}\\(`));
  assert.match(src, /createHostAuth\(\{ client: authClient,/);
  // Never told of an earlier version looked at: it is offered no sign-in at all.
  assert.match(src, /memberStore: member,\s*pageAuth: untrack\(preview\) === null && the\(\)\.hasFeature\("sidebar_page_auth"\),/);
});

// #50508: the View screen's bar says no "Updated … ago" under its title. That was the View's own edit time, read as
// the age of the live data it shows. All views' rows keep it (`freshnessOf`), as About this view keeps Last updated.
test("the View screen's bar has no freshness subtitle; All views' rows keep theirs", () => {
  const screen = read("views/ViewScreen.tsx");
  const open = screen.indexOf('class="vw-screen"\n');
  assert.ok(open > 0, "the View screen's <Page class=\"vw-screen\"> is there");
  // The whole file, not just the <Page> props before one named prop: a sub= anywhere (either <Page>, any prop order) fails.
  assert.doesNotMatch(screen, /\bsub=/, "the View screen's bars pass no sub line");
  assert.doesNotMatch(screen, /\bfreshnessOf\b/, "ViewScreen.tsx never says how long ago the View was edited");
  assert.match(read("views/ViewsIndex.tsx"), /freshnessOf\(v\(\)\.updated_at, now\(\)\)/, "All views' rows keep it");
  assert.equal(typeof M.freshnessOf, "function");
  assert.equal(typeof M.whenWords, "function");
});
