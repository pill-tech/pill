// Views: the rules behind All views' groups and field, the age of a View's data, the shapes New view starts from, and
// the host an earlier version is looked at through, and what waits for the hub's word (`views_ux_v2`). Held with no page;
// in the running app: views-ux-v2-browser.test.mjs; the pictures are ux-views-shots.mjs's.

import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { load } from "./ts.mjs";

const M = await load("views/model");
const read = (rel) => readFileSync(new URL(`../src/${rel}`, import.meta.url), "utf8");
const row = (id, rank, over = {}) => M.viewOf({ id, project: "prj_1", slug: id, title: id, rank, status: "pinned", version: 1, ...over });

test("All views' groups are what the sidebar draws (every pinned row), then suggested, hidden", () => {
  const rows = [row("g", "7"), row("a", "1"), row("b", "2"), row("c", "3"), row("d", "4"), row("e", "5"), row("f", "6"), row("h", "0", { status: "archived" }), row("s", "0", { status: "draft" }), row("x", "0", { project: null })];
  const groups = M.groupsOf(rows, "prj_1");
  assert.deepEqual(groups.map((g) => [g.group, g.rows.map((v) => v.id).join("")]), [["sidebar", "abcdefg"], ["draft", "s"], ["archived", "h"]]);
  // The first group is the sidebar's own slot, row for row.
  assert.deepEqual(groups[0].rows, M.slotOf(rows, "prj_1", false, true).rows);
  assert.deepEqual(M.groupsOf([], "prj_1"), []);
  // A pinned row moves a step at a time, and straight to the top from the third place on (from the second, that is a step up).
  const index = read("views/ViewsIndex.tsx");
  assert.match(index, /at > 1 \? \[\{ value: "top", label: t\("views\.list\.moveToTop"\), icon: "i-v-top" \}/, "its own icon, not a step up's");
  assert.match(index, /at > 0 \? \[\{ value: "up", label: t\("views\.list\.moveUp"\)/);
  assert.match(index, /at < order\(\)\.length - 1 \? \[\{ value: "down", label: t\("views\.list\.moveDown"\)/);
  for (const lang of ["en", "zh-CN", "zh-TW"]) assert.doesNotMatch(read(`i18n/catalogs/${lang}/views.ts`), /morePinned/, `${lang}: no words for a group that is gone`);
});

test("a row is found by every word typed, in its name or its address, within the kind picked", () => {
  const board = row("release-board", "1", { title: "Release board" });
  const pin = row("launch-plan", "2", { title: "Launch plan", deliverable: "del_1" });
  assert.ok(M.viewMatches(board, ""));
  assert.ok(M.viewMatches(board, "  BOARD rel "));
  assert.ok(!M.viewMatches(board, "release plan"));
  assert.ok(M.viewMatches(pin, "plan", "deliverable"));
  assert.ok(!M.viewMatches(pin, "plan", "view"));
  assert.equal(M.kindOf(row("w", "1", { wiki_page: "wik_1" })), "wiki");
});

test("a View's data is as old as its oldest dataset and as well as its worst", () => {
  const set = (name, state, at, waiting) => ({ name, state, last_good: at ? { at, sha256: "x", bytes: 1 } : null, ...(waiting ? { waiting } : {}) });
  assert.deepEqual(M.datasetsOf({ datasets: [set("a", "fresh", 50), { state: "fresh" }, set("b", "odd", 0)] }), [{ name: "a", state: "fresh", at: 50, waiting: false }, { name: "b", state: "never-ran", at: 0, waiting: false }]);
  for (const bad of [null, undefined, "x", {}, { datasets: {} }]) assert.deepEqual(M.datasetsOf(bad), []);
  const now = (...sets) => M.dataNow(M.datasetsOf({ datasets: sets }));
  assert.equal(now(), null, "nothing is said of a View that keeps no data");
  assert.deepEqual(now(set("a", "fresh", 90), set("b", "fresh", 40)), { state: "fresh", at: 40 });
  assert.deepEqual(now(set("a", "fresh", 90), set("b", "stale", 40), set("c", "failed", 60)), { state: "failed", at: 40 });
  assert.deepEqual(now(set("a", "never-ran", 0)), { state: "never-ran", at: 0 });
});

test("a dataset only an earlier version filled is told of no more; the live version's and an agent's own stay", () => {
  const act = (dataset) => ({ name: `pull-${dataset}`, dataset });
  const sets = M.datasetsOf({ datasets: [{ name: "builds", state: "failed", last_good: { at: 5 } }, { name: "ci-builds", state: "fresh", last_good: { at: 90 } }, { name: "pushed", state: "fresh", last_good: { at: 80 } }] });
  const names = (v) => M.liveDatasets(sets, v).map((d) => d.name);
  const v1 = { version: 1, at: 1, actions: [act("builds")] };
  const v2 = { version: 2, at: 2, actions: [act("ci-builds")] };
  // v1 filled `builds`, v2 renamed it: the bar speaks of v2's alone, never of the old one's failure or its age.
  const renamed = row("a", "1", { version: 2, actions: v2.actions, versions: [v1, v2] });
  assert.deepEqual(names(renamed), ["ci-builds", "pushed"]);
  assert.deepEqual(M.dataNow(sets), { state: "failed", at: 5 }, "with it, it would say so for good");
  assert.deepEqual(M.dataNow(M.liveDatasets(sets, renamed)), { state: "fresh", at: 80 });
  // Reverted: v1's are live again, v2's not.
  assert.deepEqual(names(row("a", "1", { version: 3, actions: v1.actions, versions: [v1, v2, { version: 3, at: 3, actions: v1.actions }] })), ["builds", "pushed"]);
  // Named by no version: an agent pushes each.
  assert.deepEqual(names(row("a", "1", { versions: [{ version: 1, at: 1 }] })), ["builds", "ci-builds", "pushed"]);
});

test("the bar's data age is the datasets' own, never when the View was edited (#50508)", () => {
  const src = read("views/DataAge.tsx");
  assert.doesNotMatch(src, /updated_at|freshnessOf/);
  assert.match(read("views/ViewScreen.tsx"), /<DataAge sets=\{data\.sets\(\)\}/);
});

test("an earlier version is looked at through a host that can only read", async () => {
  const H = await load("views/viewHost", {
    "../sync": "const read = () => { throw new Error('no read'); }; const send = read; const the = read;",
    "../kit/Toast": "const toast = () => {};",
  });
  const wrote = [];
  const w = (name) => () => (wrote.push(name), null);
  const live = {
    call: w("call"), data: { list: () => 1, subscribe: () => () => {} }, files: { list: () => 1, read: () => 1 },
    actions: { cached: () => 1, run: w("run"), subscribe: () => () => {} },
    store: { get: () => 1, set: w("set"), delete: w("delete"), subscribe: () => () => {} },
    route: { get: () => ({ week: "12" }), set: w("route"), subscribe: () => () => {} },
    contract: { call: w("contract"), subscribe: w("contract feed") }, auth: { status: w("status"), connect: w("connect"), disconnect: w("disconnect") },
    discuss: w("discuss"), open: () => 1, menu: () => 1, confirm: () => 1, select: () => 1, toast: () => 1,
  };
  const h = H.readOnlyHost(live);
  for (const gone of ["call", "contract", "auth", "discuss"]) assert.equal(h[gone], undefined, `${gone} is left out`);
  assert.equal(h.actions.run, undefined);
  assert.equal(h.store.set, undefined);
  assert.equal(h.store.delete, undefined);
  assert.equal(h.route.set({ week: "13" }), null);
  assert.deepEqual(wrote, [], "the address is not written either");
  assert.equal(h.store.get("k"), 1);
  assert.deepEqual(h.route.get(), { week: "12" });
});

test("an earlier version copies, exports and opens only from a press made after it was opened, and is given only the methods named", async () => {
  const H = await load("views/viewHost", {
    "../sync": "const read = () => { throw new Error('no read'); }; const send = read; const the = read;",
    "../kit/Toast": "const toast = () => {};",
  });
  const did = [];
  const does = (name) => (...a) => (did.push([name, ...a]), true);
  // Each has a method more than a live View's host does today.
  const live = {
    data: { list: () => 1, subscribe: () => () => {}, write: does("data.write") },
    files: { list: () => 1, read: () => 1, pick: does("files.pick"), write: does("files.write") },
    export: { csv: does("csv"), all: does("export.all") },
    clipboard: { write: does("copy"), read: does("clipboard.read") },
    open: does("open"),
  };
  const was = Object.getOwnPropertyDescriptor(globalThis, "navigator");
  const press = { isActive: false };
  Object.defineProperty(globalThis, "navigator", { configurable: true, value: { userActivation: press } });
  try {
    let at = 1000;
    const tries = async (h) => {
      did.length = 0;
      const said = {};
      for (const [name, fn] of [["csv", () => h.export.csv({ filename: "a.csv", rows: [], csv: "" })], ["open", () => h.open({ kind: "thread", id: "t" })], ["copy", () => h.clipboard.write("x")]]) {
        try {
          said[name] = await fn();
        } catch (e) {
          said[name] = /only from a tap or a key press/.test(e.message) ? "refused" : e.message;
        }
      }
      return [said, did.map(([n]) => n)];
    };
    const refused = [{ csv: "refused", open: "refused", copy: false }, []];
    const done = [{ csv: true, open: true, copy: true }, ["csv", "open", "copy"]];
    const quiet = H.readOnlyHost(live, () => at);
    assert.deepEqual(Object.fromEntries(["data", "files", "export", "clipboard"].map((k) => [k, Object.keys(quiet[k])])), { data: ["list", "subscribe"], files: ["list", "read"], export: ["csv"], clipboard: ["write"] });
    assert.deepEqual(await tries(quiet), refused, "with no press");
    press.isActive = true;
    assert.deepEqual(await tries(quiet), done, "from a press in it");
    // Opened by a press, still active as its code starts: that one is not its own.
    const pressed = H.readOnlyHost(live, () => at);
    assert.deepEqual(await tries(pressed), refused, "the press that opened it");
    at += 4999;
    assert.deepEqual(await tries(pressed), refused);
    at += 1;
    assert.deepEqual(await tries(pressed), done, "a later one");
    press.isActive = false;
    assert.deepEqual(await tries(pressed), refused, "and none, later");
  } finally {
    if (was) Object.defineProperty(globalThis, "navigator", was);
    else delete globalThis.navigator;
  }
});

test("an earlier version looked at is never acked, reported or leased", () => {
  const src = read("views/ViewScreen.tsx");
  const between = (a, b) => src.slice(src.indexOf(a), src.indexOf(b, src.indexOf(a)));
  const ready = between("onReady: () => {", "onFault: (f) => {");
  assert.ok(ready.indexOf("untrack(preview) !== null) return;") > 0 && ready.indexOf("untrack(preview) !== null) return;") < ready.indexOf("readyAck("), "no ready_ack for one looked at");
  const fault = between("onFault: (f) => {", "onDirty:");
  assert.ok(fault.indexOf("return endPreview();") > 0 && fault.indexOf("return endPreview();") < fault.indexOf("reportError("), "no report against one looked at");
  assert.match(between("const prime = () => {", "};"), /if \(untrack\(preview\) !== null\) return;[\s\S]*contracts\?\.prime\(\)/);
  assert.match(between("onDirty: (d) => {", "onPicked:"), /^onDirty: \(d\) => \{\s*(?:\/\/[^\n]*\n\s*)*if \(untrack\(preview\) !== null\) return;/, "what is typed in one holds no reload");
  assert.match(src, /pageAuth: untrack\(preview\) === null && /, "no sign-in on its bridge either");
  // The live one's lease goes with its frame, before the earlier one is read; a live read under way never lands in it.
  assert.ok(between("const startPreview = async", "void start({").indexOf("contracts?.drop();") < between("const startPreview = async", "void start({").indexOf("bundleAt("));
  assert.match(between("bundleOf(view).then(", "show({ html, version });"), /if \(untrack\(preview\) !== null\) return;/);
  // What was typed and not saved is never lost to a look at an old version.
  const look = between("const startPreview = async", "void start({");
  assert.ok(look.indexOf("mount?.dirty") > 0 && look.indexOf("mount?.dirty") < look.indexOf("drop();"));
  assert.match(src, /host: untrack\(preview\) === null \? host : readOnlyHost\(host\)/);
  // Drawn with the kit of the version shown, not the live one's: as it is mounted, and as a new one takes its frame.
  assert.match(src, /mounted = ready \? ready\.version : view\.version;[\s\S]*kit: kitAt\(at, mounted\),/);
  assert.match(src, /mount\.reload\(\{ html: next\.html, kit: kitAt\(untrack\(v\), next\.version\), force: true \}\);/);
});

test("the sandbox host page's policy is the one it had: a preview asks for nothing more", () => {
  const front = readFileSync(new URL("../../../crates/hub/src/front.rs", import.meta.url), "utf8");
  assert.equal(
    /pub const SANDBOX_FRAME_CSP: &str = "([^"]+)";/.exec(front)?.[1],
    "sandbox allow-scripts allow-forms; default-src 'none'; script-src 'unsafe-inline'; style-src 'unsafe-inline'; img-src data: blob:; font-src data:; media-src data: blob:; connect-src 'none'; object-src 'none'; base-uri 'none'; form-action 'none'; frame-src 'none'; frame-ancestors 'self'",
  );
});

test("a kept version says whether it declared Data sources, so History offers no preview of it", () => {
  const v = row("a", "1", { versions: [{ version: 1, at: 1, contracts: [{ slot: "tasks", contract: "work.items@1", mode: "read_only" }] }, { version: 2, at: 2 }] });
  assert.deepEqual(v.versions.map((x) => [x.version, x.slots]), [[1, true], [2, false]]);
  assert.match(read("views/HistorySheet.tsx"), /<Show when=\{props\.onPreview && !v\.slots\}>/);
});

test("the switcher, the data's age, the preview and the shapes each wait for the hub's word; the rest asks nothing of it", () => {
  const screen = read("views/ViewScreen.tsx");
  assert.match(screen, /const viewsV2 = createMemo\(\(\) => hasFeature\("views_ux_v2"\)\);/);
  assert.match(screen, /<Show when=\{viewsV2\(\)\}>\s*<ViewSwitcher /);
  assert.equal((screen.match(/<DataAge /g) ?? []).length, 2);
  assert.match(screen, /<Show when=\{viewsV2\(\) && !phone\(\)\}>\s*<DataAge /);
  assert.match(screen, /<Show when=\{viewsV2\(\) && phone\(\) && dataNow\(data\.sets\(\)\)\?\.state === "failed"\}>\s*<div class="vw-dataline">\s*<DataAge /);
  assert.match(screen, /useDatasets\(v, viewsV2\)/);
  assert.match(read("views/DataAge.tsx"), /const reload = async \(\) => \{\s*if \(!untrack\(on\)\) return;/, "not one read of its datasets without it");
  assert.match(screen, /sets=\{viewsV2\(\) \? data\.sets\(\) : null\}/);
  assert.match(screen, /onPreview=\{viewsV2\(\) \? /);
  assert.match(screen, /const startPreview = async \(version: number\) => \{\s*if \(!untrack\(viewsV2\)\) return;/);
  assert.match(screen, /createEffect\(viewsV2, \(on\) => \{\s*if \(!on && untrack\(preview\) !== null\) endPreview\(\);/, "a welcome that takes the word back ends a preview");
  const index = read("views/ViewsIndex.tsx");
  assert.match(index, /const shapes = createMemo\(\(\) => hasFeature\("views_ux_v2"\)\);/);
  assert.deepEqual([...index.matchAll(/hasFeature\("(\w+)"\)/g)].map((m) => m[1]), ["views_ux_v2", "view_customize"], "groups, the field and the moves are on every hub");
  assert.doesNotMatch(read("views/MoveSheet.tsx"), /hasFeature/);
});
