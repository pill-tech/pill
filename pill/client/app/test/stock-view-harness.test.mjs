// The stock Views' harness (stock-view-harness.mjs) held to the kit: every helper kit 3 adds has a stand-in that refuses
// what the kit refuses, in its words, and keeps what it was asked, so a kit 3 stock View's own test runs its bundle.

import { test } from "node:test";
import assert from "node:assert/strict";
import { handClock, runBundle } from "./stock-view-harness.mjs";
import { flush } from "./sidebar-pages-dom.mjs";
import { FakeChannel } from "./sidebar-pages-port.mjs";
import { load } from "./ts.mjs";

const { KIT3_HELPERS } = await load("sidebar-pages/lint");
const { makeUi3 } = await load("sidebar-pages/ui");
const { Bridge } = await load("sidebar-pages/bridge");
const kit = makeUi3({ num: String, windowOf: () => ({}) });
const page = (script) => `<main class="u-page"><h2>Work</h2><div id="a"></div><div id="b"></div></main><script>${script}</script>`;

test("every helper kit 3 adds has a stand-in, and no other", async () => {
  const at = await runBundle(page("window.names = Object.keys(pill.ui);"), {});
  const kit2 = ["filterBar", "splitPane", "diffViewer", "timeline"];
  assert.deepEqual([...at.win.names].filter((n) => !kit2.includes(n)).sort(), [...KIT3_HELPERS].sort());
  assert.deepEqual(Object.keys(kit).sort(), [...KIT3_HELPERS].sort(), "and the kit has each");
});

test("a stand-in refuses what the kit refuses, in its words", async () => {
  const { win, doc } = await runBundle(page(""), {});
  const said = (call) => {
    try {
      call();
      return null;
    } catch (e) {
      return e.message;
    }
  };
  for (const name of KIT3_HELPERS.filter((n) => n !== "ago")) {
    for (const opts of [undefined, {}, { label: "" }, ...(["splitButton", "agentActivity"].includes(name) ? [] : [{ label: "Work" }])]) {
      const why = said(() => kit[name](doc.body, opts));
      assert.match(why, new RegExp(`^pill\\.ui: ${name}\\(`), name);
      assert.equal(said(() => win.pill.ui[name](doc.body, opts)), why, `${name} ${JSON.stringify(opts)}`);
    }
  }
});

test("ago says what the kit's does, from the test's own clock", async () => {
  const clock = handClock();
  const { win } = await runBundle(page(""), {}, { clock });
  const now = clock.now();
  for (const back of [-5, 0, 59, 60, 3599, 3600, 86_400, 604_800, 31_536_000, 90_000_000]) {
    const at = now - back * 1000;
    assert.equal(win.pill.ui.ago(at), kit.ago(at, now), `${back}s`);
    assert.equal(win.pill.ui.ago(new Date(at).toISOString()), kit.ago(at, now), `${back}s, as text`);
  }
  for (const at of ["never", null, undefined, NaN]) assert.equal(win.pill.ui.ago(at), "–");
  await clock.advance(120_000);
  assert.equal(win.pill.ui.ago(now), "2m", "it moves with the clock");
});

test("what a View asked of each is kept, and driven as a person would", async () => {
  const { ui, doc } = await runBundle(
    page(`
      const el = (id) => document.getElementById(id);
      const list = pill.ui.groupedList(el("a"), { label: "Work", groups: [], onSelect: (id) => { document.body.setAttribute("data-on", id); } });
      list.update({ groups: [{ id: "g", label: "Open", rows: [{ id: "r1", title: "One", icon: { name: "check", label: "Done" } }] }] });
      pill.ui.tabs(document.body, { label: "Detail", tabs: [{ id: "one", label: "One", panel: el("a") }, { id: "two", label: "Two", panel: el("b") }], onChange: (id) => { document.body.setAttribute("data-tab", id); } });
      pill.ui.splitButton(el("a"), { label: "Merge", menuLabel: "More", items: [] });
      pill.ui.checksLedger(el("a"), { label: "Checks", checks: [] });
      pill.ui.agentActivity(el("a"), { label: "Agent", thread: null }).destroy();
      pill.ui.patchViewer(el("b"), { label: "Files", files: [] }).goTo("src/a.rs");
    `),
    {},
  );
  const [list] = ui.groupedLists;
  assert.equal(list.groups[0].rows[0].title, "One", "the groups it was last given");
  assert.equal(list.selected, null);
  list.select("r1");
  assert.deepEqual([list.selected, doc.body.getAttribute("data-on")], ["r1", "r1"]);
  assert.throws(() => list.select("gone"), /no row "gone" in the list "Work"/);
  list.update({ selected: null });
  assert.deepEqual([list.selected, list.groups.length], [null, 1], "an update that names no groups keeps them");

  const [tabs] = ui.tabs;
  const hidden = () => ["a", "b"].map((id) => doc.getElementById(id).hidden);
  assert.deepEqual([tabs.active, hidden()], ["one", [false, true]], "the first is chosen when none is said");
  tabs.pick("two");
  assert.deepEqual([tabs.active, hidden(), doc.body.getAttribute("data-tab")], ["two", [true, false], "two"]);
  tabs.update({ label: "Detail of One" });
  assert.equal(tabs.active, "two", "an update keeps the tab chosen");
  tabs.update({ active: "one" });
  assert.deepEqual([tabs.active, hidden()], ["one", [false, true]]);

  assert.deepEqual([ui.splitButtons.length, ui.checksLedgers.length, ui.agentActivities[0].destroyed, ui.patchViewers[0].wentTo], [1, 1, true, "src/a.rs"]);
});

test("a tab that is not there cannot be pressed, and tells the View nothing", async () => {
  const { ui, doc } = await runBundle(
    page(`
      const el = (id) => document.getElementById(id);
      pill.ui.tabs(document.body, { label: "Detail", tabs: [{ id: "one", label: "One", panel: el("a") }, { id: "two", label: "Two", panel: el("b") }], active: "two", onChange: (id) => { document.body.setAttribute("data-tab", id); } });
    `),
    {},
  );
  const [tabs] = ui.tabs;
  assert.throws(() => tabs.pick("tow"), /no tab "tow" in the tabs "Detail"/);
  assert.deepEqual([tabs.active, doc.body.getAttribute("data-tab")], ["two", null]);
  assert.deepEqual(["a", "b"].map((id) => doc.getElementById(id).hidden), [true, false], "the panels stay as they were");
});

test("tabs put a panel back as the kit does: once no tab holds it, and all of them as they are destroyed", async () => {
  // The stand-in, then the kit's own tabs, over the same panels: `b` hidden by the View's own markup.
  const steps = async (tabsOf) => {
    const { doc, win } = await runBundle(`<main class="u-page"><div id="bar"></div><div id="a"></div><div id="b" hidden></div><div id="c"></div></main><script></script>`, {});
    const el = (id) => doc.getElementById(id);
    const hidden = () => ["a", "b", "c"].map((id) => el(id).hidden);
    const all = ["a", "b", "c"].map((id) => ({ id, label: id, panel: el(id) }));
    const seen = [hidden()];
    const h = tabsOf(win)(el("bar"), { label: "Detail", tabs: all, active: "b" });
    seen.push(hidden());
    h.update({ tabs: all.slice(0, 2) });
    seen.push(hidden());
    h.destroy();
    seen.push(hidden());
    return seen;
  };
  const mine = await steps((win) => win.pill.ui.tabs);
  assert.deepEqual(mine, [
    [false, true, false],
    [true, false, true],
    [true, false, false],
    [false, true, false],
  ]);
  assert.deepEqual(await steps(() => kit.tabs), mine, "and the kit's own say the same");
});

test("menu takes what the app takes, refuses what it refuses, and keeps what it was asked", async () => {
  // The app's own side, given the same menus.
  const got = [];
  const win = {};
  const b = new Bridge({ token: "ab".repeat(16), source: () => win, host: { menu: (...a) => (got.push(a), "b") }, onHello() {}, onReady() {}, onFault() {}, onDirty() {}, onScroll() {}, onLeave() {} });
  const ch = new FakeChannel();
  b.handle({ source: win, data: { pill: "ab".repeat(16), t: "hello", kit: 1 }, ports: [ch.port2] });
  const app = async (id, given) => {
    const before = got.length;
    ch.port2.onmessage({ data: structuredClone({ t: "call", id, m: "menu", a: [given] }) });
    await flush();
    await flush();
    const r = ch.port2.sent.find((m) => m.t === "reply" && m.id === id);
    return r.ok ? { items: got[before][0], anchor: got[before][1] ?? null } : { code: r.error.code, message: r.error.message };
  };
  const one = [{ id: "b", label: "Archive" }];
  const given = [
    one,
    { items: ["-", { id: "a", label: "Newest", checked: true, hint: " 3\u202e\n of  9 ", icon: "x" }, "-", "-", { id: "b", label: "Bin", checked: false, danger: true }, { id: "c", label: "No", disabled: true }, "-"], anchor: { x: 1, y: 2, w: -3, h: 4, top: 5 } },
    [{ id: "b", label: "Archive", checked: "yes", hint: 4, danger: 1 }, { id: "c", label: "Bin", hint: "\u{1f600}".repeat(60) }],
    { items: one, anchor: { x: 1, y: 2 } },
    { items: one, anchor: null },
    { items: one, at: 1 },
    { items: [] },
    {},
    undefined,
    ["-", "-"],
    ["--"],
    [{ id: "b" }],
    [{ id: "b", label: "x".repeat(81) }],
    Array.from({ length: 41 }, (_, i) => ({ id: `i${i}`, label: "One" })),
  ];
  const { win: page1, ui } = await runBundle(page(""), { menu: () => "b" });
  for (const [i, g] of given.entries()) {
    const before = ui.menus.length;
    const mine = await page1.pill.menu(g).then((id) => (assert.equal(id, "b"), ui.menus[before]), (e) => ({ code: e.code, message: e.message }));
    assert.deepEqual(mine, await app(i + 1, g), JSON.stringify(g));
  }
  // An element is what it opens under; the test's own `menu` hears both, and only what can be pressed is chosen.
  const asked = [];
  let pick = "c";
  const at = await runBundle(page(`window.go = () => pill.menu({ items: [{ id: "a", label: "One" }, "-", { id: "c", label: "Two", disabled: true }], anchor: document.getElementById("a") });`), { menu: (...a) => (asked.push(a), pick) });
  assert.equal(await at.win.go(), null, "a disabled one");
  pick = "gone";
  assert.equal(await at.win.go(), null, "one that is not there");
  pick = "a";
  assert.equal(await at.win.go(), "a");
  assert.equal(at.ui.menus[2].anchor, at.doc.getElementById("a"));
  assert.deepEqual(asked[2], [at.ui.menus[2].items, at.ui.menus[2].anchor]);
  assert.equal(await (await runBundle(page(`window.go = () => pill.menu(${JSON.stringify(one)});`), {})).win.go(), null, "no `menu` of the test's: dismissed");
});
