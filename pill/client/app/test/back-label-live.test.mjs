// The names a Back says, kept current (`shell/backLabel.ts` `liveNames`): a row read by a screen is watched while that
// screen reads it, so "Back to Contact" drawn before the contact's row arrives becomes "Back to Noor" once it lands; the
// watch is shared by every reader, kept across a reader's own runs, and let go once the last reader is gone (no listener
// left behind, nothing kept of the row). The owner's own lines (`you-N`) are "You", and a conversation's Back with
// nothing behind it says the page it goes up to (`chat/ChannelChat.tsx` `contactPlace`).

import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { loadMany } from "./ts.mjs";

const SRC = resolve(dirname(fileURLToPath(import.meta.url)), "../src");
// The browser build of Solid (the package's `node` export is its server build, which tracks nothing).
const SOLID = import.meta.resolve("solid-js").replace(/server(\.dev)?\.js$/, "solid.js");
const solid = await import(SOLID);
const { createEffect, createMemo, createRoot, createSignal, flush } = solid;

/** A device's copy as `Pill` keeps it: rows told to watchers, each watch counted and stopped. */
function copy() {
  const rows = new Map();
  const watchers = new Map();
  const log = { watched: 0, stopped: 0 };
  return {
    log,
    watchers: (kind, id) => watchers.get(`${kind}:${id}`)?.size ?? 0,
    put(kind, id, row) {
      rows.set(`${kind}:${id}`, row);
      for (const fn of watchers.get(`${kind}:${id}`) ?? []) fn(row, false);
    },
    row: (kind, id) => rows.get(`${kind}:${id}`),
    list: () => [],
    watchRow(kind, id, fn) {
      const key = `${kind}:${id}`;
      const set = watchers.get(key) ?? new Set();
      watchers.set(key, set);
      set.add(fn);
      log.watched++;
      if (rows.has(key)) fn(rows.get(key), false);
      return () => {
        log.stopped++;
        set.delete(fn);
        if (!set.size) watchers.delete(key);
      };
    },
  };
}

const STUBS = {
  "solid-js": `import { createEffect, createMemo, createSignal, getObserver, onCleanup, runWithOwner } from ${JSON.stringify(SOLID)};`,
  "../route": "const previousPlace = () => null, nextPlace = () => null, place = () => ({ project: null, screen: { kind: 'none' } }), upOf = () => null;",
  "../sync": "const the = () => { if (!globalThis.__copy) throw new Error('not started'); return globalThis.__copy; };",
};
const fresh = async () => (await loadMany(["shell/backLabel"], STUBS))[0];
const microtasks = () => new Promise((r) => setTimeout(r, 0));
const P = (project, screen) => ({ project, screen });
const contactPage = (sel) => P(null, { kind: "assistant", tab: "approved", sel });

/** A screen drawing a Back's words for `to`, as an aria-label does: what it said each time, and its disposal. */
function draw(L, to) {
  const said = [];
  let dispose;
  createRoot((d) => {
    dispose = d;
    const label = createMemo(() => L.backLabelFor(to(), L.liveNames));
    createEffect(label, (v) => void said.push(v));
  });
  flush();
  return { said, last: () => said.at(-1), dispose: () => (dispose(), flush()) };
}

test("a row that arrives after the Back is drawn is said once it lands, and its renames after", async () => {
  const L = await fresh();
  const c = (globalThis.__copy = copy());
  const back = draw(L, () => contactPage("ctc_1"));
  assert.equal(back.last(), "Back to Contact", "nothing held yet: the kind of page");
  assert.equal(c.watchers("contact", "ctc_1"), 1, "the row is asked for while the Back reads it");

  c.put("contact", "ctc_1", { id: "ctc_1", name: "Noor" });
  flush();
  assert.equal(back.last(), "Back to Noor", "drawn again once the row lands");
  c.put("contact", "ctc_1", { id: "ctc_1", name: " Noor A. " });
  flush();
  assert.equal(back.last(), "Back to Noor A.", "and again when it is renamed");

  // A thread's title, a project's name and the assistant's own name the same way.
  const t = draw(L, () => P(null, { kind: "thread", id: "thr_1" }));
  assert.equal(t.last(), "Back to Thread");
  c.put("thread", "thr_1", { id: "thr_1", title: "Lisbon flights" });
  flush();
  assert.equal(t.last(), "Back to Lisbon flights");
  const pr = draw(L, () => P("prj_1", { kind: "none" }));
  assert.equal(pr.last(), "Back to Project");
  c.put("project", "prj_1", { id: "prj_1", name: "pill" });
  flush();
  assert.equal(pr.last(), "Back to pill");
  back.dispose();
  t.dispose();
  pr.dispose();
  await microtasks();
  assert.equal(c.watchers("contact", "ctc_1") + c.watchers("thread", "thr_1") + c.watchers("project", "prj_1"), 0, "every watch let go");
  delete globalThis.__copy;
});

test("one watch however many read a row, kept across a reader's runs, let go once the last is gone", async () => {
  const L = await fresh();
  const c = (globalThis.__copy = copy());
  c.put("contact", "ctc_1", { id: "ctc_1", name: "Noor" });
  const [tick, setTick] = createSignal(0, { ownedWrite: true });
  const a = draw(L, () => (tick(), contactPage("ctc_1")));
  assert.equal(a.last(), "Back to Noor", "a row the copy holds is said at once");

  // Its one reader run again for something else keeps the watch it had: never let go and asked for again.
  setTick(1);
  flush();
  await microtasks();
  assert.equal(a.said.length, 1, "the same words: nothing drawn again");
  assert.equal(c.log.watched, 1, "not watched again");
  assert.equal(c.log.stopped, 0, "not let go between runs");

  const b = draw(L, () => contactPage("ctc_1"));
  assert.equal(b.last(), "Back to Noor");
  assert.equal(c.watchers("contact", "ctc_1"), 1, "two readers, one watch");
  assert.equal(c.log.watched, 1);

  a.dispose();
  await microtasks();
  assert.equal(c.watchers("contact", "ctc_1"), 1, "still read by the other");
  b.dispose();
  await microtasks();
  assert.equal(c.watchers("contact", "ctc_1"), 0, "no listener left once nobody reads it");
  assert.equal(c.log.stopped, 1);

  // Nothing kept of it: read again, it is asked for afresh and says the row as the copy has it now.
  c.put("contact", "ctc_1", { id: "ctc_1", name: "Noor B." });
  const again = draw(L, () => contactPage("ctc_1"));
  assert.equal(again.last(), "Back to Noor B.");
  assert.equal(c.log.watched, 2, "a fresh watch");
  again.dispose();
  await microtasks();
  assert.equal(c.watchers("contact", "ctc_1"), 0);
  delete globalThis.__copy;
});

test("a reader moving to another row lets go of the one it left", async () => {
  const L = await fresh();
  const c = (globalThis.__copy = copy());
  c.put("contact", "ctc_1", { id: "ctc_1", name: "Noor" });
  c.put("contact", "ctc_2", { id: "ctc_2", name: "Jordan Lee" });
  const [sel, setSel] = createSignal("ctc_1", { ownedWrite: true });
  const back = draw(L, () => contactPage(sel()));
  assert.equal(back.last(), "Back to Noor");
  setSel("ctc_2");
  flush();
  await microtasks();
  assert.equal(back.last(), "Back to Jordan Lee");
  assert.equal(c.watchers("contact", "ctc_1"), 0, "the row left is let go");
  assert.equal(c.watchers("contact", "ctc_2"), 1);
  back.dispose();
  await microtasks();
  assert.equal(c.watchers("contact", "ctc_2"), 0);
  delete globalThis.__copy;
});

test("read untracked (a click, a screen's body), or before the app starts: the copy as it is, nothing watched", async () => {
  const L = await fresh();
  delete globalThis.__copy;
  assert.equal(L.backLabelFor(contactPage("ctc_1"), L.liveNames), "Back to Contact", "not started: the kind of page");
  const c = (globalThis.__copy = copy());
  c.put("contact", "ctc_1", { id: "ctc_1", name: "Noor" });
  assert.equal(L.backLabelFor(contactPage("ctc_1"), L.liveNames), "Back to Noor");
  // Nor read untracked inside a screen (its body, an `untrack`): nothing held for the screen's whole life.
  let dispose;
  createRoot((d) => ((dispose = d), assert.equal(solid.untrack(() => L.backLabelFor(contactPage("ctc_1"), L.liveNames)), "Back to Noor")));
  dispose();
  assert.equal(c.log.watched, 0, "untracked, no watch to let go of");
  delete globalThis.__copy;
});

test("a copy started since (signed in again, another hub) is watched afresh, the old copy's watch stopped", async () => {
  const L = await fresh();
  const one = (globalThis.__copy = copy());
  one.put("contact", "ctc_1", { id: "ctc_1", name: "Noor" });
  const a = draw(L, () => contactPage("ctc_1"));
  assert.equal(a.last(), "Back to Noor");
  const two = (globalThis.__copy = copy());
  two.put("contact", "ctc_1", { id: "ctc_1", name: "Noor (work)" });
  const b = draw(L, () => contactPage("ctc_1"));
  assert.equal(b.last(), "Back to Noor (work)", "the new copy's row, never the old one's");
  assert.equal(one.watchers("contact", "ctc_1"), 0, "the old copy holds no listener");
  assert.equal(two.watchers("contact", "ctc_1"), 1);
  a.dispose();
  b.dispose();
  await microtasks();
  assert.equal(two.watchers("contact", "ctc_1"), 0);
  delete globalThis.__copy;
});

test("the owner's own lines, every `you-N`, are You", async () => {
  const L = await fresh();
  delete globalThis.__copy;
  for (const sel of ["you-0", "you-1", "you-12"]) {
    assert.equal(L.placeLabel(contactPage(sel), L.liveNames), "You", sel);
    assert.equal(L.backLabelFor(contactPage(sel), L.liveNames), "Back to You", sel);
    assert.equal(L.placeLabel(P(null, { kind: "chat", channel: "iMessage", contact: sel })), "You", `chat ${sel}`);
    assert.equal(L.placeLabel(P(null, { kind: "wiki", contact: sel })), "Your wiki", `wiki ${sel}`);
  }
  // Only an owner line's address is: never one that merely starts the same way.
  for (const sel of ["you-", "you-x", "yours-1", "you-1a"]) assert.equal(L.placeLabel(contactPage(sel), { contact: () => "" }), "Contact", sel);
});

test("a conversation's Back with nothing behind it says the page it goes up to: a contact's, yours, or Approved", async () => {
  const L = await fresh();
  const c = (globalThis.__copy = copy());
  c.put("contact", "ctc_1", { id: "ctc_1", name: "Noor" });
  // What `contactPlace()` gives: the contact's page, the owner's own line's page, and Approved for a contact removed.
  const said = (to) => L.backLabelFor(to, L.liveNames);
  assert.equal(said(contactPage("ctc_1")), "Back to Noor");
  assert.equal(said(contactPage("you-1")), "Back to You", "the owner's second line: You, never their own name");
  assert.equal(said(P(null, { kind: "assistant", tab: "approved" })), "Back to Approved", "removed: where Back lands, never 'Removed contact'");
  delete globalThis.__copy;

  const cc = readFileSync(resolve(SRC, "chat/ChannelChat.tsx"), "utf8");
  assert.match(cc, /const back = \(\) => void goBack\(contactPlace\(\)\);/, "Back goes back, else up to the contact's page");
  assert.match(cc, /const backWhere = \(\) => placeLabel\(previousPlace\(\) \?\? contactPlace\(\), liveNames\);/, "and says the very place it goes to");
  assert.doesNotMatch(cc, /backNames/, "no local stand-in for the copy's names: they are kept current");
  assert.match(cc, /label=\{`Back to \$\{backWhere\(\)\}`\}/);
});

test("a Back to a group's page says its name as the page draws it: Group chat for a number, an id or none (G44)", async () => {
  const L = await fresh();
  const c = (globalThis.__copy = copy());
  const group = (id, name, address = "group:crew") => c.put("contact", id, { id, name, addresses: [{ channel: "iMessage", address, kind: "group_id" }] });
  group("ctc_phone", "+1 (555) 010-0199");
  group("ctc_tg", "-1001234567890", "-1001234567890");
  group("ctc_named", "Design team");
  group("ctc_blank", "  ");
  group("ctc_own_id", "chat123456", "chat123456");
  c.put("contact", "ctc_person", { id: "ctc_person", name: "+1 (555) 010-0100", addresses: [{ channel: "iMessage", address: "+15550100100", kind: "phone" }] });
  const said = (id) => L.backLabelFor(contactPage(id), L.liveNames);
  assert.equal(said("ctc_phone"), "Back to Group chat", "a member's phone number is no group title");
  assert.equal(said("ctc_tg"), "Back to Group chat", "a provider's numeric id is no group title");
  assert.equal(said("ctc_named"), "Back to Design team", "a group's own title");
  assert.equal(said("ctc_blank"), "Back to Group chat", "a group with no title");
  assert.equal(said("ctc_own_id"), "Back to Group chat", "a group named only by its own address");
  assert.equal(said("ctc_person"), "Back to +1 (555) 010-0100", "a person's name is theirs, a number or not");
  // Kept current the same way: a group drawn before its row says Group chat once it lands, and its title once named.
  const back = draw(L, () => contactPage("ctc_late"));
  assert.equal(back.last(), "Back to Contact");
  group("ctc_late", "+44 20 7946 0958");
  flush();
  assert.equal(back.last(), "Back to Group chat");
  group("ctc_late", "Weekend crew");
  flush();
  assert.equal(back.last(), "Back to Weekend crew");
  back.dispose();
  await microtasks();
  assert.equal(c.watchers("contact", "ctc_late"), 0);
  delete globalThis.__copy;

  // One rule, one home: the chat's parts pass on the pure module's, and the Back reads that module, never the UI's.
  const parts = readFileSync(resolve(SRC, "chat/parts.ts"), "utf8");
  assert.match(parts, /export \{ GROUP_CHAT, chatTitle, isGroup, nameShown \} from "\.\/names";/);
  assert.doesNotMatch(parts, /const numberLike =|export function nameShown\(|export function chatTitle\(/, "no twin left in parts.ts");
  const bl = readFileSync(resolve(SRC, "shell/backLabel.ts"), "utf8");
  assert.match(bl, /import \{ chatTitle \} from "\.\.\/chat\/names";/);
  assert.doesNotMatch(readFileSync(resolve(SRC, "chat/names.ts"), "utf8"), /from "\.\.?\/(ui|chat\/parts)"/, "names.ts pulls in no screen");
});

test("an ask by its title, a notice by its first line, in plain words; a kind's word while neither is here", async () => {
  const L = await fresh();
  const c = (globalThis.__copy = copy());
  const to = (screen) => () => P(null, { kind: "needs", ...screen });
  const ask = draw(L, to({ ask: "ask_1" }));
  const notice = draw(L, to({ notice: "ntc_1" }));
  assert.deepEqual([ask.last(), notice.last()], ["Back to Ask", "Back to Notice"]);
  c.put("ask", "ask_1", { id: "ask_1", title: "Sign off `shots.pdf`" });
  c.put("notice", "ntc_1", { id: "ntc_1", text: "**Wave 1** is in\n\nWhat changed." });
  flush();
  assert.deepEqual([ask.last(), notice.last()], ["Back to Sign off shots.pdf", "Back to Wave 1 is in"]);
  ask.dispose();
  notice.dispose();
});

test("what no device holds, or holds no longer, by the name its own screen said: a deliverable, an answered ask, a closed task", async () => {
  const [L, N, H] = await loadMany(["shell/backLabel", "shell/crumbNames", "shell/hubSwitch"], STUBS);
  const c = (globalThis.__copy = copy());
  const places = { file: P("prj_1", { kind: "deliverable", id: "del_1" }), ask: P(null, { kind: "needs", ask: "ask_1" }), task: P("prj_1", { kind: "outcome", id: "out_1", item: "itm_1" }) };
  const said = Object.fromEntries(Object.entries(places).map(([k, p]) => [k, draw(L, () => p)]));
  const all = () => Object.values(said).map((d) => d.last());
  // A synced row that is no deliverable of the app's: never read for one.
  c.put("deliverable", "del_1", { id: "del_1", title: "Not this" });
  flush();
  assert.deepEqual(all(), ["Back to Deliverable", "Back to Ask", "Back to Task"]);
  const back = N.nameCrumb(places.file, "shots.pdf");
  N.nameCrumb(P(null, { kind: "needs", ask: "ask_1" }), "  Sign \n off ");
  N.nameCrumb(P(null, { kind: "outcome", id: "", item: "itm_1" }), "Step 1");
  N.nameCrumb(places.task, "");
  flush();
  assert.deepEqual(all(), ["Back to shots.pdf", "Back to Sign off", "Back to Step 1"], "one line each; an empty name says nothing");
  // The row, while the device holds it, over what was said before.
  c.put("ask", "ask_1", { id: "ask_1", title: "Sign off again" });
  flush();
  assert.equal(said.ask.last(), "Back to Sign off again");
  // Taken back only by who said it last.
  N.nameCrumb(places.file, "shots v2.pdf");
  back();
  flush();
  assert.equal(said.file.last(), "Back to shots v2.pdf");
  H.hubSwitched();
  flush();
  assert.equal(said.file.last(), "Back to Deliverable", "another hub's names are none of this one's");
  for (const d of Object.values(said)) d.dispose();
});

test("the names said are bounded: the oldest goes first", async () => {
  const [N] = await loadMany(["shell/crumbNames"], STUBS);
  const at = (i) => P(null, { kind: "deliverable", id: `del_${i}` });
  for (let i = 0; i <= N.NAMES_KEPT_MOST; i++) N.nameCrumb(at(i), `File ${i}`);
  flush();
  assert.equal(N.saidName(at(0)), "");
  assert.equal(N.saidName(at(1)), "File 1");
  assert.equal(N.saidName(at(N.NAMES_KEPT_MOST)), `File ${N.NAMES_KEPT_MOST}`);
});

test("a surface names what it shows by the row's own id: said again as either changes, never the next one by the last", async () => {
  const [N] = await loadMany(["shell/crumbNames"], STUBS);
  const file = (id) => ({ kind: "deliverable", id });
  const name = (id) => N.saidName(P(null, file(id)));
  const [row, setRow] = createSignal({ id: "del_1", name: "Budget" });
  let dispose;
  createRoot((d) => {
    dispose = d;
    N.useCrumbName(file, () => [row()?.id ?? "", row()?.name ?? ""]);
  });
  flush();
  assert.equal(name("del_1"), "Budget");
  // The next file in the same place, called just the same.
  setRow({ id: "del_2", name: "Budget" });
  flush();
  assert.deepEqual([name("del_1"), name("del_2")], ["Budget", "Budget"]);
  setRow({ id: "del_2", name: "Budget v2" });
  flush();
  assert.deepEqual([name("del_1"), name("del_2")], ["Budget", "Budget v2"]);
  setRow(null);
  flush();
  dispose();
  flush();
  assert.equal(name("del_2"), "Budget v2", "kept once it is gone");
  const says = { "deliverables/DeliverableView.tsx": /\(\) => \[record\(\)\?\.id \?\? "", record\(\)\?\.name \?\? ""\]/, "asks/AskView.tsx": /\(\) => \[str\(ask\(\)\?\.id\), ask\(\) \?/, "asks/NoticeView.tsx": /\(\) => \[str\(notice\(\)\?\.id\), parts\(\)\.title\]/, "outcome/Task.tsx": /\(\) => \[str\(i\(\)\?\.id\), parseTaskTitle\(str\(i\(\)\?\.title\)\)\.title\]/ };
  for (const [path, rule] of Object.entries(says)) assert.match(readFileSync(resolve(SRC, path), "utf8"), rule, path);
});

test("a task by its title without the code it opens with, as its page's own title is", async () => {
  const L = await fresh();
  const c = (globalThis.__copy = copy());
  const back = draw(L, () => P("prj_1", { kind: "outcome", id: "out_1", item: "itm_1" }));
  c.put("item", "itm_1", { id: "itm_1", title: "[DUR-4] Fix the reconnect" });
  flush();
  assert.equal(back.last(), "Back to Fix the reconnect");
  c.put("item", "itm_1", { id: "itm_1", title: "[x] Done" });
  flush();
  assert.equal(back.last(), "Back to [x] Done", "a list's mark is no code");
  back.dispose();
});
