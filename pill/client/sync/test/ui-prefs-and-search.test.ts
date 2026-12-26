// A member's UI preferences and Search over thread text in `@pill/sync`:
// the pure helpers a screen draws them with, then the real hub: prefs set
// from one device reach a second and outlive a reconnect, and
// `searchThreads` finds what a node said, by kind and project, a page at a
// time.

import { test } from "node:test";
import assert from "node:assert/strict";
import { mkdtemp, rm } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";

import { startLocal } from "../src/local.js";
import {
  DEFAULT_MEMBER_UI_PREFS,
  DEFAULT_SEARCH_ORDER,
  DEFAULT_SIDEBAR_ORDER,
  FAVORITE_MODELS_MAX,
  favoriteModelKey,
  isFavoriteModel,
  mergeMemberUiPrefs,
  resolveMemberUiPrefs,
  toggleFavoriteModel,
} from "../src/index.js";
import type { MemberUiPrefs, Row, ThreadsSearchResult } from "../src/index.js";
import { until } from "./hub.js";
import { RealHub, StandInNode } from "./real.js";

const quick = { waitFirst: 20, waitMost: 200, dialMost: 1_000 };

test("the defaults: Discussions first in Search, Outcomes on top of the sidebar, nothing folded or starred", () => {
  assert.deepEqual(DEFAULT_SEARCH_ORDER, ["discussions", "threads", "tasks", "outcomes"]);
  assert.deepEqual(DEFAULT_SIDEBAR_ORDER, ["outcomes", "discussions"]);
  for (const given of [undefined, null, {}, { ui_prefs: null }, { id: "mem_1", name: "Owner" }]) {
    assert.deepEqual(resolveMemberUiPrefs(given as never), DEFAULT_MEMBER_UI_PREFS, JSON.stringify(given));
  }
  assert.ok(Object.isFrozen(DEFAULT_MEMBER_UI_PREFS));
});

test("resolveMemberUiPrefs reads a member row or its prefs, completes orders and drops what it does not know", () => {
  const prefs = { search_order: ["tasks", "inbox", "tasks", "threads"], search_collapsed: { outcomes: true, tasks: false, inbox: true }, sidebar_order: ["discussions"], favorite_models: [{ harness: "codex", model: "gpt:6.1/terra" }, { harness: "codex", model: "gpt:6.1/terra" }, { harness: 3 }] };
  const fromRow = resolveMemberUiPrefs({ id: "mem_1", ui_prefs: prefs } as never);
  const fromPrefs = resolveMemberUiPrefs(prefs as never);
  assert.deepEqual(fromRow, fromPrefs);
  assert.deepEqual(fromRow.searchOrder, ["tasks", "threads", "discussions", "outcomes"]);
  assert.deepEqual(fromRow.searchCollapsed, { discussions: false, threads: false, tasks: false, outcomes: true });
  assert.deepEqual(fromRow.sidebarOrder, ["discussions", "outcomes"]);
  assert.deepEqual(fromRow.sidebarCollapsed, { outcomes: false, discussions: false });
  assert.deepEqual(fromRow.favoriteModels, [{ harness: "codex", model: "gpt:6.1/terra" }]);
});

test("an appearance is resolved and merged as the hub keeps it: what is unknown dropped, one it would refuse left out", () => {
  const start = resolveMemberUiPrefs({ appearance: { theme: "nord", accent: "#a1b2c3", ui_font: "later_sans", later: 1 } } as never);
  assert.deepEqual(start.appearance, { theme: "nord", accent: "#A1B2C3" });
  assert.deepEqual(resolveMemberUiPrefs({ appearance: "later" } as never).appearance, {});
  assert.deepEqual(mergeMemberUiPrefs(start, { appearance: { accent: null, code_wrap: true } }).appearance, { theme: "nord", code_wrap: true });
  assert.deepEqual(mergeMemberUiPrefs(start, { appearance: { theme: "pill", accent: "default" } }).appearance, {});
  assert.deepEqual(mergeMemberUiPrefs(start, { appearance: { theme: "custom:gone" } }).appearance, start.appearance);
  assert.deepEqual(mergeMemberUiPrefs(start, { hide_settled_threads: true }).appearance, start.appearance);
});

test("mergeMemberUiPrefs applies a patch as the hub does", () => {
  const start: MemberUiPrefs = resolveMemberUiPrefs({ search_collapsed: { tasks: true }, favorite_models: [{ harness: "codex", model: "a" }] });
  const merged = mergeMemberUiPrefs(start, { search_collapsed: { threads: true, tasks: false }, sidebar_order: ["discussions"] });
  assert.deepEqual(merged.searchCollapsed, { discussions: false, threads: true, tasks: false, outcomes: false });
  assert.deepEqual(merged.sidebarOrder, ["discussions", "outcomes"]);
  assert.deepEqual(merged.searchOrder, DEFAULT_SEARCH_ORDER, "left out, kept");
  assert.deepEqual(merged.favoriteModels, [{ harness: "codex", model: "a" }], "left out, kept");
  assert.deepEqual(start.searchCollapsed.tasks, true, "the current prefs are not changed");
  const favorites = mergeMemberUiPrefs(merged, { favorite_models: [{ harness: " claude-code ", model: " opus " }, { harness: "claude-code", model: "opus" }] });
  assert.deepEqual(favorites.favoriteModels, [{ harness: "claude-code", model: "opus" }], "trimmed, once");
  assert.deepEqual(mergeMemberUiPrefs(favorites, { favorite_models: [] }).favoriteModels, [], "cleared");
});

test("a starred model is its harness and model, even when the model holds ':' or '/'", () => {
  const a = { harness: "codex", model: "gpt:6.1/terra" };
  const b = { harness: "codex:gpt", model: "6.1/terra" };
  assert.notEqual(favoriteModelKey(a), favoriteModelKey(b));
  assert.equal(favoriteModelKey(a), "codex\u0001gpt:6.1/terra");
  let prefs = resolveMemberUiPrefs({});
  assert.equal(isFavoriteModel(prefs, "codex", "gpt:6.1/terra"), false);
  prefs = { ...prefs, favoriteModels: toggleFavoriteModel(prefs, a) };
  assert.equal(isFavoriteModel(prefs, "codex", "gpt:6.1/terra"), true);
  assert.equal(isFavoriteModel(prefs, "codex:gpt", "6.1/terra"), false);
  prefs = { ...prefs, favoriteModels: toggleFavoriteModel(prefs, b) };
  assert.deepEqual(prefs.favoriteModels, [a, b], "starred at the end");
  prefs = { ...prefs, favoriteModels: toggleFavoriteModel(prefs, a) };
  assert.deepEqual(prefs.favoriteModels, [b], "unstarred");
});

test("a member row is told from the prefs themselves by its id, even with no prefs and keys like theirs", () => {
  // A row with no `ui_prefs`: every default, whatever else it holds.
  const row = { id: "mem_1", name: "Owner", search_order: ["tasks"] };
  assert.deepEqual(resolveMemberUiPrefs(row as never), DEFAULT_MEMBER_UI_PREFS);
  assert.deepEqual(resolveMemberUiPrefs({ search_order: ["tasks"] }).searchOrder, ["tasks", "discussions", "threads", "outcomes"]);
});

test("an empty order in a patch leaves the order as it was (the hub refuses one)", () => {
  const start = resolveMemberUiPrefs({ search_order: ["outcomes"], sidebar_order: ["discussions"] });
  const merged = mergeMemberUiPrefs(start, { search_order: [], sidebar_order: [] });
  assert.deepEqual(merged.searchOrder, start.searchOrder);
  assert.deepEqual(merged.sidebarOrder, start.sidebarOrder);
});

test("toggleFavoriteModel trims, never stars a blank one, and stops at the most the hub keeps", () => {
  assert.equal(FAVORITE_MODELS_MAX, 100);
  let prefs = resolveMemberUiPrefs({});
  prefs = { ...prefs, favoriteModels: toggleFavoriteModel(prefs, { harness: " codex ", model: " gpt:6.1/terra " }) };
  assert.deepEqual(prefs.favoriteModels, [{ harness: "codex", model: "gpt:6.1/terra" }]);
  // The same, written with spaces: unstarred.
  assert.deepEqual(toggleFavoriteModel(prefs, { harness: "codex ", model: "gpt:6.1/terra" }), []);
  for (const blank of [{ harness: "", model: "m" }, { harness: "h", model: "   " }]) {
    assert.deepEqual(toggleFavoriteModel(prefs, blank), prefs.favoriteModels, JSON.stringify(blank));
  }
  const full: MemberUiPrefs = { ...prefs, favoriteModels: Array.from({ length: FAVORITE_MODELS_MAX }, (_, n) => ({ harness: "codex", model: `m-${n}` })) };
  assert.equal(toggleFavoriteModel(full, { harness: "codex", model: "one more" }).length, FAVORITE_MODELS_MAX, "never past the most");
  assert.equal(toggleFavoriteModel(full, { harness: "codex", model: "m-7" }).length, FAVORITE_MODELS_MAX - 1, "unstarring still works when full");
});

test("hiding Settled sections: off by default, only `true` hides, a patch sets one switch and keeps the rest", () => {
  assert.equal(DEFAULT_MEMBER_UI_PREFS.hideSettledOutcomes, false);
  assert.equal(DEFAULT_MEMBER_UI_PREFS.hideSettledThreads, false);
  assert.equal(DEFAULT_MEMBER_UI_PREFS.hideSettledDiscussions, false);
  // Only `true` reads as on: missing, null, strings, numbers or a later shape read as off.
  for (const odd of [undefined, null, "true", 1, {}, [true]]) {
    const prefs = resolveMemberUiPrefs({ hide_settled_outcomes: odd, hide_settled_threads: odd, hide_settled_discussions: odd } as never);
    assert.equal(prefs.hideSettledOutcomes || prefs.hideSettledThreads || prefs.hideSettledDiscussions, false, JSON.stringify(odd));
  }
  const fromRow = resolveMemberUiPrefs({ id: "mem_1", ui_prefs: { hide_settled_threads: true, sidebar_order: ["discussions"] } } as never);
  assert.equal(fromRow.hideSettledThreads, true);
  assert.equal(fromRow.hideSettledOutcomes, false);
  assert.equal(fromRow.hideSettledDiscussions, false);
  assert.deepEqual(fromRow.sidebarOrder, ["discussions", "outcomes"]);

  const start = resolveMemberUiPrefs({ hide_settled_discussions: true, favorite_models: [{ harness: "codex", model: "a" }], search_collapsed: { tasks: true } });
  const merged = mergeMemberUiPrefs(start, { hide_settled_outcomes: true });
  assert.equal(merged.hideSettledOutcomes, true);
  assert.equal(merged.hideSettledDiscussions, true, "left out, kept");
  assert.equal(merged.hideSettledThreads, false, "left out, kept");
  assert.deepEqual(merged.favoriteModels, [{ harness: "codex", model: "a" }], "never clobbered");
  assert.equal(merged.searchCollapsed.tasks, true, "never clobbered");
  assert.equal(start.hideSettledOutcomes, false, "the current prefs are not changed");
  // Back off, one at a time: every default again.
  const off = mergeMemberUiPrefs(mergeMemberUiPrefs(merged, { hide_settled_outcomes: false }), { hide_settled_discussions: false });
  assert.equal(off.hideSettledOutcomes || off.hideSettledThreads || off.hideSettledDiscussions, false);
  // Another pref's patch never touches the switches.
  assert.equal(mergeMemberUiPrefs(merged, { sidebar_order: ["discussions"] }).hideSettledOutcomes, true);
});

test("sidebar sections: Working and Snoozed shown, Waiting not, by default; only `true` turns a switch on; a patch sets one and keeps the rest", () => {
  assert.equal(DEFAULT_MEMBER_UI_PREFS.showWaitingSection, false);
  assert.equal(DEFAULT_MEMBER_UI_PREFS.hideWorkingSection, false);
  assert.equal(DEFAULT_MEMBER_UI_PREFS.hideSnoozedThreads, false);
  for (const odd of [undefined, null, "true", 1, {}, [true]]) {
    const prefs = resolveMemberUiPrefs({ show_waiting_section: odd, hide_working_section: odd, hide_snoozed_threads: odd } as never);
    assert.equal(prefs.showWaitingSection || prefs.hideWorkingSection || prefs.hideSnoozedThreads, false, JSON.stringify(odd));
  }
  const fromRow = resolveMemberUiPrefs({ id: "mem_1", ui_prefs: { show_waiting_section: true, hide_settled_threads: true } } as never);
  assert.equal(fromRow.showWaitingSection, true);
  assert.equal(fromRow.hideWorkingSection, false);
  assert.equal(fromRow.hideSnoozedThreads, false);
  assert.equal(fromRow.hideSettledThreads, true);

  const start = resolveMemberUiPrefs({ hide_snoozed_threads: true, hide_settled_outcomes: true });
  const merged = mergeMemberUiPrefs(start, { show_waiting_section: true, hide_working_section: true });
  assert.equal(merged.showWaitingSection, true);
  assert.equal(merged.hideWorkingSection, true);
  assert.equal(merged.hideSnoozedThreads, true, "left out, kept");
  assert.equal(merged.hideSettledOutcomes, true, "a hide-settled switch is never clobbered");
  assert.equal(start.showWaitingSection, false, "the current prefs are not changed");
  const off = mergeMemberUiPrefs(merged, { show_waiting_section: false, hide_working_section: false, hide_snoozed_threads: false });
  assert.equal(off.showWaitingSection || off.hideWorkingSection || off.hideSnoozedThreads, false);
  assert.equal(mergeMemberUiPrefs(merged, { hide_settled_threads: true }).showWaitingSection, true, "another switch's patch never touches it");
});

test("answers only: off by default; only `true` turns it on; a patch sets it and keeps the rest", () => {
  assert.equal(DEFAULT_MEMBER_UI_PREFS.answersOnly, false);
  for (const odd of [undefined, null, false, "true", 1, {}, [true]]) assert.equal(resolveMemberUiPrefs({ answers_only: odd } as never).answersOnly, false, JSON.stringify(odd));
  const start = resolveMemberUiPrefs({ id: "mem_1", ui_prefs: { answers_only: true, hide_settled_threads: true } } as never);
  assert.equal(start.answersOnly, true);
  assert.equal(mergeMemberUiPrefs(start, { hide_snoozed_threads: true }).answersOnly, true, "left out, kept");
  const off = mergeMemberUiPrefs(start, { answers_only: false });
  assert.equal(off.answersOnly, false);
  assert.equal(off.hideSettledThreads, true, "another switch is never touched");
  assert.equal(start.answersOnly, true, "the current prefs are not changed");
});

test("through the real hub: prefs set on one device reach a second and outlive a reconnect, and thread text is searched", async () => {
  const dir = await mkdtemp(join(tmpdir(), "pill-ui-prefs-"));
  const hub = await RealHub.start(dir);
  let node: StandInNode | null = null;
  try {
    hub.cmd("harness.add", { name: "a-harness", version: "1" });
    hub.cmd("project.create", { name: "Launch" });
    const project = hub.rows("project").find((p) => p.name === "Launch")!.id as string;
    hub.cmd("thread.create", { title: "Launch talk", project, harness: "a-harness" });
    hub.cmd("thread.create", { title: "At home", harness: "a-harness" });
    const threads = hub.rows("thread");
    const talk = threads.find((t) => t.title === "Launch talk")!.id as string;
    const home = threads.find((t) => t.title === "At home")!.id as string;
    const owner = hub.rows("member")[0]!.id as string;

    node = await StandInNode.start(hub);
    for (const [thread, words] of [
      [talk, "The osprey nests by the launch pad. Another osprey later."],
      [home, "An osprey seen from home."],
    ] as const) {
      hub.cmd("thread.send", { thread, text: "Go on" });
      await node.ask("turn", { thread });
      await node.ask("say", { thread, entries: [{ kind: "text", text: words }], chunk: 1000, every_ms: 5 });
      await node.ask("streamed", { thread });
    }

    const one = hub.device("First device");
    const two = hub.device("Second device");
    const first = await startLocal({ url: hub.url, token: one.token, ...quick });
    let second = await startLocal({ url: hub.url, token: two.token, ...quick });
    try {
      await first.pill.until((s) => s.caughtUp);
      await second.pill.until((s) => s.caughtUp);
      // A row is read through a watch, as a screen reads it.
      const held: { first: Row | null | undefined; second: Row | null | undefined } = { first: undefined, second: undefined };
      const stopFirst = first.pill.watchRow("member", owner, (row) => (held.first = row));
      let stopSecond = second.pill.watchRow("member", owner, (row) => (held.second = row));
      await until(() => !!held.first && !!held.second, 10_000, "both devices holding the member row");
      assert.deepEqual(resolveMemberUiPrefs(held.first), DEFAULT_MEMBER_UI_PREFS);

      const set = await first.pill.setMemberUiPrefs({ sidebar_order: ["discussions"], search_collapsed: { tasks: true }, favorite_models: [{ harness: "codex", model: "gpt:6.1/terra" }] }).answer;
      assert.equal(set.ok, true, JSON.stringify(set));
      const want = { ...DEFAULT_MEMBER_UI_PREFS, sidebarOrder: ["discussions", "outcomes"], searchCollapsed: { ...DEFAULT_MEMBER_UI_PREFS.searchCollapsed, tasks: true }, favoriteModels: [{ harness: "codex", model: "gpt:6.1/terra" }] };
      await until(() => JSON.stringify(resolveMemberUiPrefs(held.second)) === JSON.stringify(want), 10_000, "the second device holding the prefs");
      // A patch from the second keeps what the first set.
      const more = await second.pill.setMemberUiPrefs({ search_collapsed: { tasks: false, outcomes: true } }).answer;
      assert.equal(more.ok, true, JSON.stringify(more));
      await until(() => resolveMemberUiPrefs(held.first).searchCollapsed.outcomes, 10_000, "the first device holding the patch");
      const both = resolveMemberUiPrefs(held.first);
      assert.equal(both.searchCollapsed.tasks, false);
      assert.deepEqual(both.sidebarOrder, ["discussions", "outcomes"]);
      // Refused: nothing changes.
      const bad = await first.pill.setMemberUiPrefs({ search_order: [] }).answer;
      assert.equal(bad.ok, false);
      // A Settled section hidden on one device is hidden on the other; shown again, nothing of it is kept.
      const hidden = await second.pill.setMemberUiPrefs({ hide_settled_threads: true }).answer;
      assert.equal(hidden.ok, true, JSON.stringify(hidden));
      await until(() => resolveMemberUiPrefs(held.first).hideSettledThreads, 10_000, "the first device holding the hidden section");
      assert.equal(resolveMemberUiPrefs(held.first).searchCollapsed.outcomes, true, "kept beside it");
      const shown = await first.pill.setMemberUiPrefs({ hide_settled_threads: false }).answer;
      assert.equal(shown.ok, true, JSON.stringify(shown));
      await until(() => !resolveMemberUiPrefs(held.second).hideSettledThreads, 10_000, "the second device showing it again");
      const notBool = await first.pill.setMemberUiPrefs({ hide_settled_threads: "yes" } as never).answer;
      assert.equal(notBool.ok, false, "only true or false");
      // Two quick changes from one revision: each drawn at once, and neither flips back while the hub catches up.
      const flips: Array<[boolean, boolean]> = [];
      const stopFlips = first.pill.watchRow("member", owner, (row) => {
        const p = resolveMemberUiPrefs(row);
        flips.push([p.hideSettledOutcomes, p.hideSettledThreads]);
      });
      await until(() => flips.length > 0, 10_000, "the member row watched");
      const from = flips.length;
      const outcomesOn = first.pill.setMemberUiPrefs({ hide_settled_outcomes: true });
      const threadsOn = first.pill.setMemberUiPrefs({ hide_settled_threads: true });
      assert.equal((await outcomesOn.answer).ok, true);
      assert.equal((await threadsOn.answer).ok, true);
      await until(() => !first.pill.pending("member", owner) && JSON.stringify(flips.at(-1)) === "[true,true]", 10_000, "both kept");
      const drawn = flips.slice(from);
      assert.ok(drawn.length > 0 && drawn.every(([outcomes]) => outcomes), `Outcomes never flips back: ${JSON.stringify(drawn)}`);
      const on = drawn.findIndex(([, threads]) => threads);
      assert.ok(on >= 0 && drawn.slice(on).every(([, threads]) => threads), `Threads never flips back: ${JSON.stringify(drawn)}`);
      assert.deepEqual(hub.rows("member")[0]!.ui_prefs, { search_collapsed: { outcomes: true }, sidebar_order: ["discussions", "outcomes"], favorite_models: [{ harness: "codex", model: "gpt:6.1/terra" }], hide_settled_outcomes: true, hide_settled_threads: true });
      // Both off again at once: nothing of them kept.
      const offs = [first.pill.setMemberUiPrefs({ hide_settled_outcomes: false }), first.pill.setMemberUiPrefs({ hide_settled_threads: false })];
      for (const off of offs) assert.equal((await off.answer).ok, true);
      await until(() => !first.pill.pending("member", owner) && JSON.stringify(flips.at(-1)) === "[false,false]", 10_000, "both off");
      stopFlips();
      // A switch left on is read again by a device that comes back.
      const kept = await first.pill.setMemberUiPrefs({ hide_settled_discussions: true }).answer;
      assert.equal(kept.ok, true, JSON.stringify(kept));
      await until(() => resolveMemberUiPrefs(held.second).hideSettledDiscussions, 10_000, "the second device holding Discussions hidden");
      // Answers only, chosen on one device, is every device's; off again, nothing of it is kept.
      const answers = await second.pill.setMemberUiPrefs({ answers_only: true }).answer;
      assert.equal(answers.ok, true, JSON.stringify(answers));
      await until(() => resolveMemberUiPrefs(held.first).answersOnly, 10_000, "the first device reading answers only");
      assert.equal((hub.rows("member")[0]!.ui_prefs as Row).answers_only, true);
      const whole = await first.pill.setMemberUiPrefs({ answers_only: false }).answer;
      assert.equal(whole.ok, true, JSON.stringify(whole));
      await until(() => !resolveMemberUiPrefs(held.second).answersOnly, 10_000, "the second device reading everything again");
      assert.equal("answers_only" in (hub.rows("member")[0]!.ui_prefs as Row), false);
      // A device that comes back reads them from the hub.
      stopSecond();
      await second.close();
      second = await startLocal({ url: hub.url, token: two.token, ...quick });
      await second.pill.until((s) => s.caughtUp);
      held.second = undefined;
      stopSecond = second.pill.watchRow("member", owner, (row) => (held.second = row));
      await until(() => !!held.second, 10_000, "the reconnected device holding the member row");
      assert.deepEqual(resolveMemberUiPrefs(held.second), { ...both, hideSettledDiscussions: true });
      stopSecond();
      stopFirst();
      assert.deepEqual(hub.rows("member")[0]!.ui_prefs, { search_collapsed: { outcomes: true }, sidebar_order: ["discussions", "outcomes"], favorite_models: [{ harness: "codex", model: "gpt:6.1/terra" }], hide_settled_discussions: true });

      // Search over what the node said.
      const all: ThreadsSearchResult = await first.pill.searchThreads({ query: "osprey", project: null, kind: undefined, limit: 50 });
      assert.equal(all.query, "osprey");
      assert.deepEqual(new Set(all.hits.map((h) => h.thread_id)), new Set([talk, home]), JSON.stringify(all));
      const hit = all.hits.find((h) => h.thread_id === talk)!;
      assert.equal(hit.title, "Launch talk");
      assert.equal(hit.project, project);
      assert.equal(hit.project_name, "Launch");
      assert.equal(hit.kind, "discussions");
      assert.equal(hit.message_kind, "text");
      assert.equal(hit.speaker, "Agent");
      assert.match(hit.snippet, /\[osprey\]/);
      assert.ok(hit.seq > 0 && hit.last_seq >= hit.seq && hit.at > 0, JSON.stringify(hit));
      const discussions = await first.pill.searchThreads({ query: "osprey", kind: "discussions" });
      assert.deepEqual(discussions.hits.map((h) => h.thread_id), [talk]);
      const others = await first.pill.searchThreads({ query: "osprey", kind: "threads" });
      assert.deepEqual(others.hits.map((h) => h.thread_id), [home]);
      const inLaunch = await first.pill.searchThreads({ query: "osprey", project });
      assert.deepEqual(inLaunch.hits.map((h) => h.thread_id), [talk]);
      // A page at a time.
      const page = await first.pill.searchThreads({ query: "osprey", limit: 1 });
      assert.equal(page.hits.length, 1);
      assert.equal(page.has_more, true);
      assert.ok(page.next_cursor);
      const next = await first.pill.searchThreads({ query: "osprey", limit: 1, cursor: page.next_cursor });
      assert.equal(next.hits.length, 1);
      assert.equal(next.has_more, false);
      assert.equal(next.next_cursor, null);
      assert.notEqual(next.hits[0]!.thread_id, page.hits[0]!.thread_id);
      const none = await first.pill.searchThreads({ query: "   " });
      assert.deepEqual(none, { query: "", hits: [], has_more: false, next_cursor: null });
      await assert.rejects(first.pill.searchThreads({ query: "osprey", cursor: "not a cursor" }));
    } finally {
      await first.close();
      await second.close();
    }
  } finally {
    await node?.stop();
    await hub.stop();
    await rm(dir, { recursive: true, force: true });
  }
});
