// Unified Back navigation (spec #31374): one in-session Back/Forward stack in `route.ts` (no silent rewind), Back
// origin-first and up to `parentOf` with no loop, siblings stepped in place, the phone's ghost address gone, truthful
// labels (`shell/backLabel.ts`), the sidebar's one Back, and the keyboard's (`shell/navKeys.ts`). Pure modules
// are run over a browser history stood in for; the wiring is read as source, as the app's other unit tests read it.

import { test } from "node:test";
import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { readFileSync, readdirSync, statSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { loadMany } from "./ts.mjs";

const SRC = resolve(dirname(fileURLToPath(import.meta.url)), "../src");
const source = (path) => readFileSync(resolve(SRC, path), "utf8");

// What `route.ts` reads of the page: an address, a window (phone-wide or not), and a browser's history as a stack of
// entries that `go(n)` moves through, telling of it as a popstate and a hash change (every write logged in `entries`).
const entries = [];
const listeners = {};
let stack = [{ state: null, url: "#/" }];
let at = 0;
let phoneWide = false;
globalThis.location = { hash: "#/" };
const moveTo = (i) => {
  at = Math.max(0, Math.min(stack.length - 1, i));
  globalThis.location.hash = stack[at].url;
  for (const f of listeners.popstate ?? []) f();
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
  forward: () => (entries.push(["go", 1]), moveTo(at + 1)),
};
globalThis.window = { matchMedia: () => ({ matches: phoneWide, addEventListener() {} }), addEventListener: (type, f) => (listeners[type] ??= []).push(f) };
globalThis.performance ??= { now: () => 0 };

const STUBS = {
  "./sync": "const the = () => ({ view() {} }), warm = () => {};",
  "../sync": "const the = () => ({ row: (kind, id) => (globalThis.__rows ?? {})[`${kind}:${id}`] ?? null, list: (spec) => (globalThis.__lists ?? {})[spec.kind] });",
  "./focusQueue": "const markOpened = (id) => void (globalThis.__openedFromList = id);",
};
const { flush } = await import(import.meta.resolve("solid-js"));

/** `route.ts` (with the label and keyboard modules sharing it) loaded afresh at `hash`, with no history of its own. */
async function at_(hash, opts = {}) {
  for (const k of Object.keys(listeners)) delete listeners[k];
  phoneWide = !!opts.phone;
  stack = [{ state: null, url: hash }];
  at = 0;
  globalThis.location.hash = hash;
  const [R, L, K, A, Q, U] = await loadMany(["route", "shell/backLabel", "shell/navKeys", "asks/openAsk", "asks/askPage", "shell/unsaved"], STUBS);
  entries.length = 0;
  return { R, L, K, A, Q, U };
}
const P = (project, screen) => ({ project, screen });
const H = (R, project, screen) => R.hashOf(P(project, screen));
/** The app's Back (or goBack), then its step landed. */
const backed = (R, how = "back") => {
  const went = how === "back" ? R.back() : R.goBack();
  flush();
  return went;
};

// ------------------------------------------------------------------ 1. the stack

test("a revisit is an entry of its own: A → B → C → A, then Back goes C, B, A (no pillTrail rewind)", async () => {
  const { R } = await at_("#/");
  const A = P("prj_1", { kind: "thread", id: "thr_a" });
  const B = P("prj_1", { kind: "needs" });
  const C = P(null, { kind: "settings-page", area: "models" });
  for (const p of [A, B, C, A]) R.go(p);
  flush();
  assert.deepEqual(entries.map((e) => e[0]), ["push", "push", "push", "push"], "four presses, four entries");
  assert.ok(!entries.some((e) => e[0] === "go"), "nothing stepped back through the history");
  assert.equal(R.canGoBackHistory(), true);
  for (const want of [C, B, A]) {
    assert.equal(backed(R), true);
    assert.equal(location.hash, R.hashOf(want));
  }
  assert.ok(!source("route.ts").includes("pillTrail"), "the trail is gone from the router");
});

test("Forward after Back, and Forward let go once another screen is opened", async () => {
  const { R } = await at_("#/");
  const A = P(null, { kind: "needs" });
  const B = P(null, { kind: "runs" });
  const C = P(null, { kind: "usage" });
  R.go(A);
  R.go(B);
  backed(R);
  assert.equal(location.hash, R.hashOf(A));
  assert.equal(R.canGoForwardHistory(), true);
  assert.deepEqual(R.nextPlace(), B);
  assert.equal(R.goForward(), true);
  flush();
  assert.equal(location.hash, R.hashOf(B));
  assert.equal(R.canGoForwardHistory(), false);
  assert.equal(R.goForward(), false, "nothing ahead");
  // Back, then somewhere new: what was ahead is let go.
  backed(R);
  R.go(C);
  flush();
  assert.equal(R.canGoForwardHistory(), false, "Forward truncated by a new screen");
  assert.deepEqual(R.previousPlace(), A);
});

test("the stack follows the browser's own Back and Forward (popstate), and a step in flight takes no second Back", async () => {
  const { R } = await at_("#/");
  R.go(P(null, { kind: "needs" }));
  R.go(P(null, { kind: "runs" }));
  history.back();
  flush();
  assert.equal(location.hash, "#/inbox");
  assert.deepEqual(R.nextPlace(), P(null, { kind: "runs" }), "the browser's Back moved the cursor");
  history.forward();
  flush();
  assert.equal(location.hash, "#/runs");
  // Two Backs before the first lands are one step (stepping), never two.
  const realGo = history.go;
  const asked = [];
  history.go = (n) => asked.push(n);
  try {
    R.back();
    R.back();
    R.goBack();
    assert.deepEqual(asked, [-1]);
  } finally {
    history.go = realGo;
  }
});

test("an address typed into the bar (no stamp of this load) is a stack of one (spec 1.2): no Back the app cannot keep", async () => {
  const { R, L } = await at_("#/");
  R.go(P(null, { kind: "needs" }));
  // The browser pushes an entry with no state of the app's, then tells of the hash change.
  stack.splice(at + 1, Infinity, { state: null, url: "#/usage" });
  moveTo(at + 1);
  flush();
  assert.equal(R.previousPlace(), null);
  assert.equal(R.canGoBackHistory(), false);
  assert.equal(L.backLabel(), "Back", "never a Back to the Inbox it could not step to");
  assert.equal(history.state.pillIdx > 0, true, "stamped as this load's own where it stands");
});

test("a link of the app's own is taken by go (stamped), a jump from a screen's column, never from the sidebar", async () => {
  const { R } = await at_("#/");
  // A word inside a link: `closest("a[href]")` finds the link, and the link's own `closest(".main")` says where it stands.
  const inLink = (main = true) => {
    const anchor = { target: "", getAttribute: () => "#/p/prj_1/t/thr_1", hasAttribute: () => false, closest: (sel) => (sel === ".main" && main ? {} : null) };
    return { closest: (sel) => (sel === "a[href]" ? anchor : null) };
  };
  const click = (over = {}) => ({ defaultPrevented: false, button: 0, metaKey: false, ctrlKey: false, shiftKey: false, altKey: false, target: inLink(), ...over });
  assert.deepEqual(R.linkMove(click()), { to: P("prj_1", { kind: "thread", id: "thr_1" }), via: "jump" });
  assert.deepEqual(R.linkMove(click({ target: inLink(false) })), { to: P("prj_1", { kind: "thread", id: "thr_1" }) }, "the sidebar's rows are no jump");
  assert.equal(R.linkMove(click({ metaKey: true })), null, "a new tab is the browser's");
  assert.equal(R.linkMove(click({ defaultPrevented: true })), null, "taken nearer");
  assert.equal(R.linkMove(click({ button: 1 })), null);
  // The app's other hash writers go through the router too.
  assert.match(source("main.tsx"), /takeOpenedLink\(location, \(url\) => replaceAddress\(url\)\)/);
  assert.doesNotMatch(source("shell/BridgeRuntime.tsx"), /location\.hash = hash/);
  assert.match(source("shell/BridgeRuntime.tsx"), /setHashOpener\(\(hash\) => go\(parseHash\(hash\), \{ under: null \}\)\)/);
  assert.match(source("platform/web.ts"), /if \(hashOpener\) hashOpener\(hash\)/);
});

// ------------------------------------------------------------------ 2. cross-jumps: Back returns where it came from

test("cross-jumps: Back returns to the screen it came from, not the screen's parent", async () => {
  const { R } = await at_("#/");
  const thread = P("prj_1", { kind: "thread", id: "thr_1" });
  const pairs = [
    [thread, P("prj_1", { kind: "wiki", slug: "architecture/sync" })],
    [thread, P(null, { kind: "files", node: "nod_1", path: "/srv/app/main.rs" })],
    [P("prj_1", { kind: "needs", ask: "ask_1" }), thread],
    [P(null, { kind: "usage" }), P(null, { kind: "settings-page", area: "models", path: ["prices"] })],
    [P("prj_1", { kind: "none" }), P(null, { kind: "settings-page", area: "projects", path: ["prj_1"] })],
    [P(null, { kind: "none" }), P(null, { kind: "chat", channel: "iMessage", contact: "con_1" })],
  ];
  for (const [from, to] of pairs) {
    R.go(from);
    R.go(to);
    flush();
    entries.length = 0;
    assert.equal(R.goBack(), true);
    flush();
    assert.equal(location.hash, R.hashOf(from), `${R.hashOf(to)} → Back → ${R.hashOf(from)}`);
    assert.deepEqual(entries, [["go", -1]], "a step back, never a push");
  }
});

// ------------------------------------------------------------------ 3. no loops

test("cold deep links climb parentOf written over the entry, never down again: no child ↔ parent loop", async () => {
  const deep = [
    "#/settings/integrations/int_1/setup",
    "#/p/prj_1/o/out_1/i/itm_1",
    "#/assistant/approved/con_1",
    "#/p/prj_1/board/waves%2Factive/31374",
    "#/p/prj_1/wiki/architecture%2Fsync",
    "#/files/nod_1/%2Fsrv%2Fapp%2Fsrc",
    "#/p/prj_1/t/thr_1/in/run_1/lineage",
    "#/assistant/wiki/con_1/notes%2Ftrip",
  ];
  for (const hash of deep) {
    const { R } = await at_(hash);
    const seen = [location.hash];
    for (let i = 0; i < 12 && R.back(); i++) {
      flush();
      assert.ok(!seen.includes(location.hash), `${hash}: ${location.hash} seen twice (${seen.join(" → ")})`);
      seen.push(location.hash);
    }
    assert.ok(entries.length > 0 && entries.every(([k]) => k === "replace"), `${hash}: written over only, ${JSON.stringify(entries)}`);
    assert.equal(R.canGoBack(), false, `${hash}: ends at a root (${seen.join(" → ")})`);
  }
});

test("goBack(fallback) with nothing behind goes to the fallback written over; a close onto the screen behind steps back", async () => {
  const { R } = await at_("#/p/prj_1/runs/rtn_1");
  assert.equal(R.goBack(P("prj_1", { kind: "runs" })), true);
  flush();
  assert.deepEqual(entries, [["replace", "#/p/prj_1/runs"]]);
  entries.length = 0;
  R.go(P("prj_1", { kind: "runs", id: "rtn_2" }));
  R.go(P("prj_1", { kind: "runs" }), { replace: true });
  flush();
  assert.deepEqual(entries, [["push", "#/p/prj_1/runs/rtn_2"], ["go", -1]], "never the list twice in a row");
  assert.equal(R.canGoBackHistory(), false);
});

test("parentOf: every screen of the 22 has its place above, or none at a top", async () => {
  const { R } = await at_("#/");
  const up = (p) => R.parentOf(p);
  const none = (project) => P(project, { kind: "none" });
  // Settings.
  assert.deepEqual(up(P(null, { kind: "settings-page", path: ["nope"], unknown: true })), R.settingsAt());
  assert.deepEqual(up(R.settingsAt("models", "prices")), R.settingsAt("models"));
  assert.deepEqual(up(R.settingsAt("models")), R.settingsAt());
  assert.equal(up(R.settingsAt()), null);
  assert.deepEqual(up(R.settingsAt("projects", "prj_1")), R.settingsAt(), "a project's page: the list of areas (no Projects page is drawn)");
  // The Inbox.
  assert.deepEqual(up(P("prj_1", { kind: "needs", ask: "ask_1" })), P("prj_1", { kind: "needs" }));
  assert.deepEqual(up(P(null, { kind: "needs", notice: "ntc_1" })), P(null, { kind: "needs" }));
  assert.deepEqual(up(P("prj_1", { kind: "needs" })), none("prj_1"));
  assert.equal(up(P(null, { kind: "needs" })), null);
  // Routines.
  assert.deepEqual(up(P("prj_1", { kind: "runs", id: "rtn_1" })), P("prj_1", { kind: "runs" }));
  assert.deepEqual(up(P("prj_1", { kind: "runs" })), none("prj_1"));
  assert.equal(up(P(null, { kind: "runs" })), null);
  // Threads and new ones.
  assert.deepEqual(up(P("prj_1", { kind: "thread", id: "t", run: "r", lineage: true })), P("prj_1", { kind: "thread", id: "t", run: "r" }));
  assert.deepEqual(up(P("prj_1", { kind: "thread", id: "t", run: "r" })), P("prj_1", { kind: "thread", id: "t" }));
  assert.deepEqual(up(P("prj_1", { kind: "thread", id: "t" })), none("prj_1"));
  assert.deepEqual(up(P(null, { kind: "thread", id: "t" })), none(null));
  assert.deepEqual(up(P("prj_1", { kind: "new" })), none("prj_1"));
  // Outcomes and the board.
  assert.deepEqual(up(P("prj_1", { kind: "outcome", id: "out_1", item: "itm_1" })), P("prj_1", { kind: "outcome", id: "out_1" }));
  assert.deepEqual(up(P("prj_1", { kind: "outcome", id: "out_1" })), none("prj_1"));
  assert.deepEqual(up(P("prj_1", { kind: "board", channel: "c", post: "1" })), P("prj_1", { kind: "board", channel: "c" }));
  assert.deepEqual(up(P("prj_1", { kind: "board", channel: "c" })), P("prj_1", { kind: "board" }));
  assert.deepEqual(up(P("prj_1", { kind: "board" })), none("prj_1"));
  // Wikis: a project's and a contact's.
  assert.deepEqual(up(P("prj_1", { kind: "wiki", slug: "a/b/c" })), P("prj_1", { kind: "wiki", folder: "a/b" }));
  assert.deepEqual(up(P("prj_1", { kind: "wiki", slug: "intro" })), P("prj_1", { kind: "wiki" }));
  assert.deepEqual(up(P("prj_1", { kind: "wiki", folder: "a/b" })), P("prj_1", { kind: "wiki", folder: "a" }));
  assert.deepEqual(up(P("prj_1", { kind: "wiki", folder: "a" })), P("prj_1", { kind: "wiki" }));
  assert.deepEqual(up(P("prj_1", { kind: "wiki" })), none("prj_1"));
  assert.deepEqual(up(P(null, { kind: "wiki", contact: "con_1", slug: "notes/trip" })), P(null, { kind: "wiki", contact: "con_1", folder: "notes" }));
  assert.deepEqual(up(P(null, { kind: "wiki", contact: "con_1" })), P(null, { kind: "assistant", tab: "approved", sel: "con_1" }));
  // Files.
  assert.deepEqual(up(P(null, { kind: "files", node: "n", path: "/a/b.md", view: "expanded" })), P(null, { kind: "files", node: "n", path: "/a/b.md" }));
  assert.deepEqual(up(P(null, { kind: "files", node: "n", path: "/a/b.md" })), P(null, { kind: "files", node: "n", path: "/a" }));
  assert.deepEqual(up(P(null, { kind: "files", node: "n", path: "~" })), P(null, { kind: "files", node: "n" }));
  assert.deepEqual(up(P(null, { kind: "files", node: "n" })), P(null, { kind: "files" }));
  assert.equal(up(P(null, { kind: "files" })), null);
  // Deliverables.
  assert.deepEqual(up(P("prj_1", { kind: "deliverable", id: "d", view: "compare" })), P("prj_1", { kind: "deliverable", id: "d" }));
  assert.deepEqual(up(P("prj_1", { kind: "deliverable", id: "d" })), none("prj_1"));
  // The Assistant and chats.
  assert.deepEqual(up(P(null, { kind: "assistant", tab: "lines", sel: "iMessage" })), P(null, { kind: "assistant", tab: "lines" }));
  assert.deepEqual(up(P(null, { kind: "assistant", tab: "lines", add: true })), P(null, { kind: "assistant", tab: "lines" }));
  assert.equal(up(P(null, { kind: "assistant", tab: "lines" })), null);
  assert.deepEqual(up(P(null, { kind: "chat", channel: "iMessage", contact: "c" })), P(null, { kind: "assistant", tab: "approved" }));
  // Views, and the project's own lists.
  assert.deepEqual(up(P("prj_1", { kind: "view", slug: "week" })), P("prj_1", { kind: "views" }));
  assert.deepEqual(up(P("prj_1", { kind: "views" })), none("prj_1"));
  assert.equal(up(P(null, { kind: "views" })), null);
  for (const kind of ["roles", "queue", "agent-discussions"]) assert.deepEqual(up(P("prj_1", { kind })), none("prj_1"), kind);
  for (const screen of [{ kind: "none" }, { kind: "usage" }, { kind: "onboarding", step: "welcome" }]) assert.equal(up(P(null, screen)), null, screen.kind);
});

// ------------------------------------------------------------------ 4. siblings stepped in place

test("asks stepped with J/K or after an answer are written over: one Back goes straight back to the Inbox", async () => {
  const { R } = await at_("#/");
  R.go(P("prj_1", { kind: "needs" }));
  R.go(P("prj_1", { kind: "needs", ask: "ask_1" }));
  R.go(P("prj_1", { kind: "needs", ask: "ask_2" }), { replace: true });
  R.go(P("prj_1", { kind: "needs", ask: "ask_3" }), { replace: true });
  flush();
  assert.equal(backed(R), true);
  assert.equal(location.hash, "#/p/prj_1/inbox", "never the answered asks again");
  // The wiring: openAsk takes `replace`, and AskView's steps (J/K, the stepper, the next after an answer) pass it.
  const open = source("asks/openAsk.ts");
  assert.match(open, /replace/, "openAsk can write over the entry");
  const view = source("asks/AskView.tsx");
  assert.match(view, /replace: true/, "AskView steps in place");
  // The Assistant's tabs are siblings too.
  assert.match(source("assistant/Assistant.tsx"), /replace: true/);
});

// ------------------------------------------------------------------ 5. the phone: no ghost address

test("phone: thread → Back → the list (its own address) → another thread → Back → the list, never the first thread", async () => {
  const { R } = await at_("#/p/prj_1/", { phone: true });
  R.go(P("prj_1", { kind: "thread", id: "thr_a" }));
  flush();
  assert.equal(backed(R), true);
  assert.equal(location.hash, "#/p/prj_1/");
  assert.equal(R.drawer(), false, "the list is the address's own screen, not a drawer over a thread");
  R.go(P("prj_1", { kind: "thread", id: "thr_b" }));
  flush();
  assert.equal(backed(R), true);
  assert.equal(location.hash, "#/p/prj_1/", "back to the list, never thread A");
  assert.equal(R.canGoBack(), false, "the list is a root: Android's own Back");
  // Opened cold (a notification): Back climbs to the list written over, the same.
  const cold = await at_("#/p/prj_1/t/thr_a", { phone: true });
  assert.equal(backed(cold.R), true);
  assert.equal(location.hash, "#/p/prj_1/");
  assert.deepEqual(entries, [["replace", "#/p/prj_1/"]]);
});

test("phone: no screen opens the drawer as its Back any more; Project Routines and Project Wiki have a Back", () => {
  const files = [];
  const walk = (dir) => {
    for (const name of readdirSync(dir)) {
      const p = join(dir, name);
      if (statSync(p).isDirectory()) walk(p);
      else if (/\.(ts|tsx)$/.test(name)) files.push(p);
    }
  };
  walk(SRC);
  const trapped = files.filter((f) => /setDrawer\(true\)/.test(readFileSync(f, "utf8"))).map((f) => f.slice(SRC.length + 1));
  assert.deepEqual(trapped, [], "setDrawer(true) left a ghost address behind");
  assert.match(source("runs/Runs.tsx"), /backLabel/, "Routines says where its Back goes");
  assert.match(source("wiki/Wiki.tsx"), /backLabel/, "the Wiki says where its Back goes");
});

// ------------------------------------------------------------------ 6. the keyboard

test("keys: Cmd+[ / Cmd+] and Alt+Left / Alt+Right; never typing, under a sheet, a key already taken or with Shift", async () => {
  const { K } = await at_("#/");
  const key = (over) => ({ key: "", code: "", metaKey: false, ctrlKey: false, altKey: false, shiftKey: false, defaultPrevented: false, ...over });
  assert.equal(K.navKeyOf(key({ metaKey: true, key: "[" })), "back");
  assert.equal(K.navKeyOf(key({ metaKey: true, key: "]" })), "forward");
  assert.equal(K.navKeyOf(key({ metaKey: true, key: "ü", code: "BracketLeft" })), "back", "by the key's place on another layout");
  assert.equal(K.navKeyOf(key({ altKey: true, key: "ArrowLeft" })), "back");
  assert.equal(K.navKeyOf(key({ altKey: true, key: "ArrowRight" })), "forward");
  assert.equal(K.navKeyOf(key({ key: "ArrowLeft" })), null, "an arrow alone is the screen's");
  assert.equal(K.navKeyOf(key({ ctrlKey: true, key: "[" })), null);
  assert.equal(K.navKeyOf(key({ metaKey: true, shiftKey: true, key: "[" })), null, "Cmd+Shift+[ is a tab's");
  assert.equal(K.navKeyOf(key({ altKey: true, key: "ArrowLeft", defaultPrevented: true })), null, "taken nearer");
  assert.equal(K.navKeyOf(key({ altKey: true, key: "ArrowLeft", isComposing: true })), null, "mid-composition");
  // Typing and overlays.
  const el = (match) => ({ closest: (sel) => (match && sel.includes(match) ? {} : null) });
  const doc = (open = []) => ({ querySelectorAll: () => open, activeElement: null });
  assert.equal(K.navKeyBlocked(el("textarea"), doc()), true, "in a field");
  assert.equal(K.navKeyBlocked(el('[role="textbox"]'), doc()), true, "in a text box");
  assert.equal(K.navKeyBlocked(el(null), doc()), false);
  assert.equal(K.navKeyBlocked(el(null), doc([{ getClientRects: () => [1], closest: () => null }])), true, "a sheet open");
  // Installed: the app's Back and Forward, the browser's own kept when the app goes nowhere.
  const on = {};
  const win = { addEventListener: (t, f) => (on[t] = f), removeEventListener: (t) => delete on[t] };
  const did = [];
  let goes = true;
  const stop = K.installNavKeys(win, doc(), { back: () => (did.push("back"), goes), forward: () => (did.push("forward"), goes) });
  const press = (over) => {
    const e = { ...key(over), target: el(null), repeat: false, prevented: false, preventDefault() { this.prevented = true; } };
    on.keydown(e);
    return e.prevented;
  };
  assert.equal(press({ metaKey: true, key: "[" }), true);
  assert.equal(press({ altKey: true, key: "ArrowRight" }), true);
  goes = false;
  assert.equal(press({ altKey: true, key: "ArrowLeft" }), false, "nowhere to go: the browser's Back is the member's");
  assert.deepEqual(did, ["back", "forward", "back"]);
  stop();
  assert.equal(on.keydown, undefined);
  // Wired once in the app, over the app's own Back and Forward, paused under the first sync and the lock.
  const app = source("App.tsx");
  assert.match(app, /stopNavKeys = installNavKeys\(window, document, \{ back, forward: goForward, canBack: canGoBack, canForward: canGoForwardHistory, paused:/);
  assert.match(app, /onCleanup\(\(\) => stopNavKeys\?\.\(\)\)/, "the listener goes with the app (M2)");
});

// ------------------------------------------------------------------ 7. truthful labels and the sidebar's Back

test("labels: Back and Forward say where they go, by name, never an id", async () => {
  const { R, L } = await at_("#/");
  globalThis.__rows = { "thread:thr_1": { title: "Ship the router" }, "project:prj_1": { name: "Pill" }, "contact:con_1": { name: "Ada" } };
  try {
    const say = (p) => L.backLabelFor(p, L.liveNames);
    assert.equal(say(P(null, { kind: "needs" })), "Back to Inbox");
    assert.equal(say(P(null, { kind: "none" })), "Back to Home");
    assert.equal(say(P("prj_1", { kind: "none" })), "Back to Pill");
    assert.equal(say(P("prj_1", { kind: "thread", id: "thr_1" })), "Back to Ship the router");
    assert.equal(say(P("prj_1", { kind: "thread", id: "thr_unknown" })), "Back to Thread", "never an id");
    assert.equal(say(R.settingsAt("models")), "Back to Models");
    assert.equal(say(R.settingsAt("models", "prices")), "Back to Prices");
    assert.equal(say(R.settingsAt("integrations", "int_01ABCDEFGH")), "Back to Integrations", "an id part reads as its area");
    assert.equal(say(R.settingsAt("projects", "prj_1")), "Back to Pill");
    assert.equal(say(P(null, { kind: "chat", channel: "iMessage", contact: "con_1" })), "Back to Ada");
    assert.equal(say(P(null, { kind: "files", node: "n", path: "/srv/app" })), "Back to app");
    assert.equal(say(null), "Back");
    assert.equal(L.forwardLabelFor(P(null, { kind: "usage" })), "Forward to Usage");
    assert.equal(L.forwardLabelFor(null), "Forward");
    // The live label follows the stack: what Back does is what it says.
    R.go(P(null, { kind: "needs" }));
    R.go(P("prj_1", { kind: "thread", id: "thr_1" }));
    flush();
    assert.equal(L.backLabel(), "Back to Inbox");
    // A page of Settings by the title its own bar draws, as Settings names its areas' pages (`nameSettingsPages`):
    // "Claude Code" and "pill-router", never the address's "Claude code" and "Router". An address its area does not
    // know ("Not found"), or a name not known yet, reads as its words; an area's own page keeps the area's name.
    const titles = { "models/claude-code": "Claude Code", "models/provider/router": "pill-router", "models/provider/add/router": "Connect pill-router", "models/prices": "Model prices", "places/nope": "Not found" };
    L.nameSettingsPages((area, path) => titles[[area, ...path].join("/")] ?? "");
    try {
      assert.equal(say(R.settingsAt("models", "claude-code")), "Back to Claude Code");
      assert.equal(say(R.settingsAt("models", "provider", "router")), "Back to pill-router");
      assert.equal(say(R.settingsAt("models", "provider", "add", "router")), "Back to Connect pill-router");
      assert.equal(say(R.settingsAt("models", "prices")), "Back to Model prices");
      assert.equal(say(R.settingsAt("places", "nope")), "Back to Nope", "an address its area does not know: its words");
      assert.equal(say(R.settingsAt("models", "opencode")), "Back to Opencode", "a name not known yet: its words");
      assert.equal(say(R.settingsAt("models")), "Back to Models");
      L.nameSettingsPages(() => {
        throw new Error("not loaded");
      });
      assert.equal(say(R.settingsAt("models", "prices")), "Back to Prices", "a resolver that throws: the address's words");
    } finally {
      L.nameSettingsPages(() => "");
    }
  } finally {
    delete globalThis.__rows;
  }
});

test("sidebar: one Back in the header on a desktop and an iPad, never on a phone, drawn only with somewhere to go; no Forward button", () => {
  const sb = source("shell/Sidebar.tsx");
  // #53300 Part A: none left of the lockup on a phone; wider, one after the lockup, Search beside it.
  assert.equal(sb.match(/<SidebarBack\b/g)?.length, 1, "drawn in one place");
  assert.match(sb, /<header class="sh"[^\n]*>\s*<a ref=\{home\} class="wmk"/, "the lockup leads the header: nothing before it");
  assert.match(sb, /<Show when=\{!phone\(\) && canGoBackHistory\(\)\}>\s*<SidebarBack focusTo=\{focusTo\} \/>\s*<\/Show>\s*<button ref=\{search\} type="button" class="ib tn" aria-label="Search"/);
  assert.doesNotMatch(source("design/sidebar-ux.css"), /\.r27\.phn[^{},\n]*\.sh-back/, "no phone rule of its own");
  assert.doesNotMatch(source("design/sidebar-ux.css"), /\.sh-back\{order:/, "never drawn out of its page order");
  // Its focus, once it is out, goes to Search, or where the phone's dock hides Search, to the lockup beside it.
  assert.match(sb, /const focusTo = \(\) => \(search && search\.getClientRects\(\)\.length > 0 \? search : home\);/);
  assert.match(sb, /const to = \(\) => previousPlace\(\);/);
  assert.doesNotMatch(sb, /swipePeek|peeking|peekBehind/);
  assert.match(sb, /<button ref=\{el\} type="button" class="ib tn sh-back" aria-label=\{backLabelFor\(to\(\), liveNames\)\} title=\{`\$\{backLabelFor\(to\(\), liveNames\)\} \(\$\{BACK_KEY\}\)`\} onFocus=\{\(\) => \(held = true\)\} onBlur=\{\(\) => \(\(held = false\), handOff\(\)\)\} onClick=\{\(\) => void goBack\(\)\}>\s*<Ic i="i-back" \/>/, "saying where it goes");
  // #35548 M1: taken out while it holds the focus (its own press back to the first screen), the focus goes to Search.
  assert.match(sb, /onCleanup\(\(\) => \{\s*if \(held\) handOff\(\);\s*\}\)/);
  assert.match(sb, /if \(el && !el\.isConnected && \(!at \|\| at === document\.body\)\) props\.focusTo\(\)\?\.focus\(\);/);
  assert.doesNotMatch(sb, /sh-nav|i-forward|FORWARD_KEY|goForward|canGoForwardHistory|forwardLabel/, "no Forward button, no muted pair");
  assert.doesNotMatch(sb, /disabled=\{!canGoBackHistory\(\)\}/, "never drawn muted");
  const sprite = source("design/sprite.svg");
  assert.match(sprite, /<symbol id="i-back" viewBox="0 0 24 24"><path d="m14\.5 5\.5-6\.5 6\.5 6\.5 6\.5"\/><\/symbol>/);
  // #35548 M3: no Forward button in the sidebar, so no reactive Forward label (the pure one stays). The arrow stays in
  // the sprite: other screens draw it (Quick review's Next ask, the palette's Move thread to…).
  assert.match(sprite, /id="i-forward"/);
  assert.doesNotMatch(source("shell/backLabel.ts"), /export function forwardLabel\(\)/);
  const css = source("design/sidebar-ux.css");
  assert.doesNotMatch(css, /\.sh-nav/, "the pair's rules are gone");
  assert.match(css, /\.sh>\.sh-back\{flex:none;margin-inline-end:4px\}/);
  // Fine: the lockup gives way below 212, 252 with Back (a mouse's alone); Back at every width. No count beside search
  // (#45478), so no step reads one. The steps read the head's width as tokens shell/viewport.ts `watchPane` writes
  // (`data-pw`): beside a sidebar the head is no query container (WebKit restyles one whole on every frame of a drag,
  // waves/active #30331).
  assert.doesNotMatch(css, /@container sh\b/, "no query reads the head");
  const on = (...t) => t.map((x) => `\\[data-pw~="${x}"\\]`).join("");
  const tok = (steps, has = "") => new RegExp(`\\.bd \\.app\\.r27:not\\(\\.phn\\)>\\.sh:where\\(${steps}\\)${has}>\\.wmk>svg\\{display:none\\}`);
  // Coarse: 44px buttons need more room; Back at every width here too. The block is found and closed, and the
  // fine steps stand outside it (a mouse's frame reads them).
  const at = css.indexOf('@media (pointer:coarse){\n  .bd .app.r27:not(.phn)>.sh:where([data-pw~="lt236"])');
  assert.ok(at >= 0, "coarse: 44px buttons need more room");
  const end = css.indexOf("\n}", at);
  assert.ok(end > at, "the coarse block is closed");
  const block = css.slice(at, end);
  const fine = css.slice(0, at) + css.slice(end);
  assert.match(fine, tok(on("lt212")));
  // A mouse's step with Back alone, in its own block (#35548): under a finger the steps below say the rest.
  const mouse = css.indexOf('@media not all and (pointer:coarse){\n  .bd .app.r27:not(.phn)>.sh:where([data-pw~="lt252"])');
  assert.ok(mouse >= 0 && css.indexOf("\n}", mouse) > mouse, "a mouse's Back step in its own block");
  assert.match(css.slice(mouse, css.indexOf("\n}", mouse)), tok(on("lt252"), "\\[data-sh-back\\]"));
  for (const w of [212, 252]) assert.doesNotMatch(block, new RegExp(`lt${w}"`), `the fine ${w} step is no finger's`);
  assert.match(block, tok(on("lt236")));
  // The header says whether it holds Back, drawn on Back's own guard, for the lockup's steps below.
  assert.match(sb, /<header class="sh" data-sh-back=\{!phone\(\) && canGoBackHistory\(\) \? "" : undefined\}>/);
  // Without the count (#45478) the buddy, Back, search and New thread fit the narrowest row (204): no width hides Back.
  assert.match(block, tok(on("lt288"), "\\[data-sh-back\\]"));
  assert.doesNotMatch(css, /\.app\.r27:not\(\.phn\)>\.sh[^{}]*>\.sh-back\{[^}]*display:none/, "beside a sidebar no step hides Back");
  // #45478: the header draws no count, so no step reads one, nor a token the count's steps alone read.
  assert.doesNotMatch(css, /\.sh[^{]*:has\(>\.np\)/, "no header step reads a count");
  assert.doesNotMatch(css, /data-sh-np/, "no header step reads the count's attribute");
  const header = sb.slice(sb.indexOf("export function Header()"), sb.indexOf("\n}\n", sb.indexOf("export function Header()")));
  assert.ok(header.length > 0 && !/data-sh-np|class="np|useInbox/.test(header), "the header draws no count");
  assert.doesNotMatch(sb, /data-sh-np/, "nothing says the header holds a count");
  for (const w of [260, 284, 300, 336]) assert.doesNotMatch(css, new RegExp(`data-pw~="lt${w}"`), `no lt${w} step`);
});

// ------------------------------------------------------------------ #45371: mobile swipe-back and Back parity

/** A tab's `sessionStorage` stood in for: what the router keeps across a reload. */
function tabStorage() {
  const m = new Map();
  return { getItem: (k) => (m.has(k) ? m.get(k) : null), setItem: (k, v) => void m.set(k, String(v)), removeItem: (k) => void m.delete(k), clear: () => m.clear(), map: m };
}
/** The router loaded again over the same history, as a reload does (no new entry, the shown entry's state kept). */
async function reload() {
  for (const k of Object.keys(listeners)) delete listeners[k];
  globalThis.location.hash = stack[at].url;
  entries.length = 0;
  const [R, L] = await loadMany(["route", "shell/backLabel"], STUBS);
  return { R, L };
}

test("#45371: the stack is kept for the tab across a reload (sessionStorage): Back and Forward the browser still holds", async () => {
  globalThis.sessionStorage = tabStorage();
  try {
    const { R } = await at_("#/");
    const A = P("prj_1", { kind: "thread", id: "thr_a" });
    const B = P(null, { kind: "needs" });
    const C = P("prj_1", { kind: "thread", id: "thr_c" });
    R.go(A);
    R.asJump(() => R.go(B));
    R.go(C);
    backed(R);
    flush();
    assert.ok(sessionStorage.getItem("pill.nav.stack.v1"), "kept as it changes");
    // A reload on B: B's Back is A (never B's parent), its Forward C, and it was a jump.
    const { R: R2, L: L2 } = await reload();
    assert.deepEqual(R2.place(), B);
    assert.equal(R2.canGoBackHistory(), true, "Back survives the reload");
    assert.deepEqual(R2.previousPlace(), A);
    assert.deepEqual(R2.nextPlace(), C);
    assert.equal(R2.currentEntryIsJump(), true, "its jump kept on its entry");
    assert.deepEqual(R2.backTarget(), A, "the one Back goes to A");
    assert.deepEqual(entries, [], "hydrated without writing over the browser's entry");
    assert.equal(L2.backLabelFor(R2.previousPlace(), L2.liveNames), "Back to Thread");
    truthful(R2, "hydrated");
    // Every step after it stays truthful, and a new move stamps past every index the kept stack used.
    for (const m of [-1, 1, 1, -1, "go", -1, -1, 1]) {
      if (m === "go") R2.go(P(null, { kind: "usage" }));
      else moveTo(at + m);
      flush();
      truthful(R2, `after ${m}`);
    }
    const mine = stack.map((e) => e.state).filter((st) => st && st.pillLoad === stack[at].state.pillLoad);
    assert.equal(new Set(mine.map((st) => st.pillIdx)).size, mine.length, `no two entries share an index: ${mine.map((st) => st.pillIdx)}`);
    // Back with the app's own Back after the reload: a step through the browser's history, not a climb to a parent.
    const before = at;
    assert.equal(backed(R2), true);
    assert.equal(at, before - 1, "the browser's own entry behind");
  } finally {
    delete globalThis.sessionStorage;
  }
});

test("#45371 Review 1 note: come back to by the browser's Back (no back-forward cache), the kept stack lets Forward go", async () => {
  globalThis.sessionStorage = tabStorage();
  const perf = globalThis.performance;
  try {
    const { R } = await at_("#/");
    R.go(P(null, { kind: "needs" }));
    R.go(P(null, { kind: "runs" }));
    backed(R);
    flush();
    assert.equal(R.canGoForwardHistory(), true);
    globalThis.performance = { now: () => 0, getEntriesByType: (t) => (t === "navigation" ? [{ type: "back_forward" }] : []) };
    const { R: R2 } = await reload();
    assert.equal(R2.canGoBackHistory(), true, "Back kept: the browser's own entries behind");
    assert.equal(R2.canGoForwardHistory(), false, "Forward let go: what is ahead may be the page it came back from");
    globalThis.performance = { now: () => 0, getEntriesByType: () => [{ type: "reload" }] };
    const { R: R3 } = await reload();
    assert.equal(R3.canGoBackHistory(), true);
  } finally {
    globalThis.performance = perf;
    delete globalThis.sessionStorage;
  }
});

test("#45371: a kept stack is read back only for its own entry: an address from outside, a wiped or moved stamp is a stack of one", async () => {
  globalThis.sessionStorage = tabStorage();
  try {
    const { R } = await at_("#/");
    R.go(P(null, { kind: "needs" }));
    R.go(P(null, { kind: "runs" }));
    flush();
    // An address typed into the bar, then a reload: no stamp of the kept stack's on the entry shown.
    stack.splice(at + 1, Infinity, { state: null, url: "#/usage" });
    at = stack.length - 1;
    let { R: R2 } = await reload();
    assert.equal(R2.canGoBackHistory(), false, "typed address: a stack of one");
    assert.equal(R2.previousPlace(), null);
    truthful(R2, "typed");
    // The kept stack's own stamp at an address that is not the one it stamped (written by something else).
    const fresh = await at_("#/");
    fresh.R.go(P(null, { kind: "needs" }));
    fresh.R.go(P(null, { kind: "runs" }));
    flush();
    stack[at] = { state: stack[at].state, url: "#/usage" };
    ({ R: R2 } = await reload());
    assert.equal(R2.canGoBackHistory(), false, "a stamp for another address: a stack of one");
    // A stamp out of the kept stack's range (an index it let go of) or of another load.
    const third = await at_("#/");
    third.R.go(P(null, { kind: "needs" }));
    flush();
    stack[at] = { state: { ...stack[at].state, pillIdx: 999 }, url: stack[at].url };
    ({ R: R2 } = await reload());
    assert.equal(R2.canGoBackHistory(), false, "out of range: a stack of one");
    const fourth = await at_("#/");
    fourth.R.go(P(null, { kind: "needs" }));
    flush();
    stack[at] = { state: { ...stack[at].state, pillLoad: "someone-else" }, url: stack[at].url };
    ({ R: R2 } = await reload());
    assert.equal(R2.canGoBackHistory(), false, "another load's stamp: a stack of one");
    // Garbage kept: a stack of one, never a throw.
    sessionStorage.setItem("pill.nav.stack.v1", "{not json");
    ({ R: R2 } = await reload());
    assert.equal(R2.canGoBackHistory(), false);
    sessionStorage.setItem("pill.nav.stack.v1", JSON.stringify({ opened: 1, entries: "x" }));
    ({ R: R2 } = await reload());
    assert.equal(R2.canGoBackHistory(), false);
  } finally {
    delete globalThis.sessionStorage;
  }
  // No storage at all (a private window, a refused one): a stack of one, and nothing breaks.
  globalThis.sessionStorage = { getItem() { throw new Error("denied"); }, setItem() { throw new Error("denied"); } };
  try {
    const { R } = await at_("#/");
    R.go(P(null, { kind: "needs" }));
    flush();
    assert.equal(R.canGoBackHistory(), true);
    const { R: R2 } = await reload();
    assert.equal(R2.canGoBackHistory(), false);
  } finally {
    delete globalThis.sessionStorage;
  }
});

test("#45371: a popstate puts the screen up at once (WebKit paints before its hashchange); the hashchange after it does nothing twice", async () => {
  const { R } = await at_("#/");
  const A = P(null, { kind: "needs" });
  const B = P(null, { kind: "runs" });
  R.go(A);
  R.go(B);
  flush();
  const left = [];
  const off = R.onLeave((next) => left.push(R.hashOf(next)));
  try {
    // The browser's Back, told by its popstate alone.
    at -= 1;
    globalThis.location.hash = stack[at].url;
    for (const f of listeners.popstate ?? []) f();
    flush();
    assert.deepEqual(R.place(), A, "the screen it landed on, before any hashchange");
    assert.deepEqual(R.nextPlace(), B);
    assert.deepEqual(left, ["#/inbox"], "left once");
    for (const f of listeners.hashchange ?? []) f();
    flush();
    assert.deepEqual(R.place(), A);
    assert.deepEqual(left, ["#/inbox"], "its hashchange leaves nothing a second time");
    // The app's own Back in flight: landed on the popstate, and a move asked meanwhile runs from the entry it landed on.
    R.go(B);
    flush();
    const realGo = history.go;
    history.go = (n) => {
      at += n;
      globalThis.location.hash = stack[at].url;
      for (const f of listeners.popstate ?? []) f();
    };
    try {
      R.back();
      flush();
      assert.equal(R.stepInFlight(), false, "landed on its popstate");
      assert.deepEqual(R.place(), A);
    } finally {
      history.go = realGo;
    }
  } finally {
    off();
  }
  assert.match(source("route.ts"), /window\.addEventListener\("popstate", \(e\?: Event\) => applyLocation\(true, e\)\);\s*window\.addEventListener\("hashchange", \(\) => applyLocation\(false\)\);/);
});

test("#45371: backTarget is where the one Back lands: the entry behind, else the screen above, else the phone's list; none under the drawer", async () => {
  const { R } = await at_("#/");
  const A = P("prj_1", { kind: "thread", id: "thr_a" });
  R.go(A);
  R.go(P(null, { kind: "needs" }));
  flush();
  assert.deepEqual(R.backTarget(), A, "the entry behind");
  // Opened cold: the screen above.
  const cold = await at_("#/p/prj_1/t/thr_a");
  assert.deepEqual(cold.R.backTarget(), P("prj_1", { kind: "none" }));
  assert.equal(cold.R.back(), true);
  flush();
  assert.equal(location.hash, cold.R.hashOf(P("prj_1", { kind: "none" })), "and the one Back lands there");
  // The phone: a screen no list holds goes to its project's list; the drawer on screen goes nowhere.
  const phone = await at_("#/p/prj_1/t/thr_a", { phone: true });
  assert.deepEqual(phone.R.backTarget(), P("prj_1", { kind: "none" }));
  phone.R.setDrawer(true);
  flush();
  assert.equal(phone.R.backTarget(), null, "the drawer: a root, nothing behind");
  assert.equal(phone.R.canGoBack(), false);
  const home = await at_("#/", { phone: true });
  assert.equal(home.R.backTarget(), null, "Home: nowhere");
  // Every Back the app has agrees with it: a step behind, a climb above, the phone's list.
  const cases = [
    ["#/", [P(null, { kind: "needs" }), P("prj_1", { kind: "thread", id: "thr_b" })]],
    ["#/p/prj_1/o/out_1/i/itm_1", []],
    ["#/p/prj_1/t/thr_1/in/run_1/lineage", []],
    ["#/settings/integrations/int_1/setup", []],
  ];
  for (const [hash, moves] of cases) {
    for (const wide of [true, false]) {
      const { R: X } = await at_(hash, { phone: wide });
      for (const m of moves) X.go(m);
      flush();
      const want = X.backTarget();
      assert.ok(want, `${hash}: somewhere to go`);
      assert.equal(X.back(), true);
      flush();
      assert.equal(location.hash, X.hashOf(want), `Back from ${hash} (${wide ? "phone" : "desktop"}) landed where backTarget said`);
    }
  }
});

test("#45371 + #53300: a peek says only whether the list is drawn under the pane, and whether a swipe draws it (the list has no Back to say)", async () => {
  const [S] = await loadMany(["shell/swipePeek"], STUBS);
  assert.equal(S.peeking(), false);
  S.setPeeking(true);
  flush();
  assert.equal(S.peeking(), true);
  // A swipe's unless said: the dock comes in under the pane with the list. The first of the two holds until it ends.
  assert.equal(S.swipePeeking(), true);
  S.setPeeking(true, "push");
  flush();
  assert.equal(S.swipePeeking(), true);
  S.setPeeking(false);
  flush();
  assert.deepEqual([S.peeking(), S.swipePeeking()], [false, false]);
  // A push from the list: drawn under the pane, the dock left as it was.
  S.setPeeking(true, "push");
  flush();
  assert.deepEqual([S.peeking(), S.swipePeeking()], [true, false]);
  S.setPeeking(false);
  flush();
  assert.equal(S.peeking(), false);
  // The frame still counts the column as shown under a peek, so its scroll is put back (`sidebarScroll.ts`).
  assert.match(source("App.tsx"), /const sideShown = \(\) => !pop && \(!phone\(\) \|\| side\(\) \|\| peeking\(\)\);/);
  for (const f of ["shell/swipePeek.ts", "route.ts"]) assert.doesNotMatch(source(f), /peekBehind|placeBehindBack/, f);
});

test("#62368: the phone's root screens draw no Back (phone-root-back.test.mjs); a pushed page's is drawn on a phone always", () => {
  assert.match(source("kit/Page.tsx"), /const showBack = \(\) => props\.back !== undefined && \(phone\(\) \|\| !!props\.deskBack\);/, "the phone draws a page's Back; a desktop only its deskBack");
  assert.match(source("design/sidebar-ux.css"), /\.bd \.app\.r27\.phn\.dock>\.sh>\.tn\{display:none\}/, "the dock hides Search and New");
});

// ------------------------------------------------------------------ 8. Step 4 (Review 1 P2-1 … P2-6, M1, M4–M6)

/** Whatever the app says is behind or ahead is the browser's own entry there: never a Back or Forward it lacks. */
const truthful = (R, why) => {
  const prev = R.previousPlace();
  if (prev) assert.equal(stack[at - 1]?.url, R.hashOf(prev), `${why}: Back says ${R.hashOf(prev)}, the browser has ${stack[at - 1]?.url}`);
  const next = R.nextPlace();
  if (next) assert.equal(stack[at + 1]?.url, R.hashOf(next), `${why}: Forward says ${R.hashOf(next)}, the browser has ${stack[at + 1]?.url}`);
};

test("P2-1: closing an outcome with a task open steps back over both; Back never reopens it", async () => {
  const { R } = await at_("#/p/prj_1/");
  const out = { kind: "outcome", id: "out_1" };
  const owns = (p) => p.project === "prj_1" && p.screen.kind === "outcome" && p.screen.id === "out_1";
  R.go(P("prj_1", out));
  R.go(P("prj_1", { ...out, item: "itm_1" }));
  flush();
  entries.length = 0;
  R.closeTo(P("prj_1", { kind: "none" }), owns);
  flush();
  assert.deepEqual(entries, [["go", -2]], "one step over the outcome and its task");
  assert.equal(location.hash, "#/p/prj_1/");
  assert.equal(R.canGoBackHistory(), false, "nothing of the closed outcome behind");
  // Opened cold (its task's address): nothing to step over, the project written over it, once.
  const cold = await at_("#/p/prj_1/o/out_1/i/itm_1");
  cold.R.closeTo(P("prj_1", { kind: "none" }), owns);
  flush();
  assert.deepEqual(entries, [["replace", "#/p/prj_1/"]]);
  assert.equal(cold.R.back(), false, "the project's page is the top");
  // The wiring: Outcome's Close runs closeTo over the outcome's own entries.
  assert.match(source("outcome/Outcome.tsx"), /closeTo\(\{ project: at, screen: up \?/);
});

test("P2-2: Settings' Leave and a contact wiki's Back step back over their pages: no ping-pong", async () => {
  const { R } = await at_("#/");
  const inSettings = (p) => p.screen.kind === "settings-page" || p.screen.kind === "settings";
  R.go(R.settingsAt("general"));
  R.go(R.settingsAt("models"));
  R.go(R.settingsAt("models", "prices"));
  flush();
  entries.length = 0;
  R.closeTo(P(null, { kind: "none" }), inSettings);
  flush();
  assert.deepEqual(entries, [["go", -3]]);
  assert.equal(location.hash, "#/");
  assert.equal(R.back(), false, "Home is the top: never Settings again");
  // Settings opened cold: Home written over it, and Back from Home goes nowhere.
  const cold = await at_("#/settings/models/prices");
  cold.R.closeTo(P(null, { kind: "none" }), inSettings);
  flush();
  assert.deepEqual(entries, [["replace", "#/"]]);
  assert.equal(cold.R.back(), false);
  // A contact's page, two of its docs, then the wiki's "← Contact": back on the contact's own entry.
  const w = await at_("#/assistant/approved/ctc_1");
  const contact = P(null, { kind: "assistant", tab: "approved", sel: "ctc_1" });
  w.R.go(P(null, { kind: "wiki", contact: "ctc_1" }));
  w.R.go(P(null, { kind: "wiki", contact: "ctc_1", slug: "notes" }));
  flush();
  entries.length = 0;
  w.R.closeTo(contact, (p) => p.screen.kind === "wiki" && p.screen.contact === "ctc_1");
  flush();
  assert.deepEqual(entries, [["go", -2]]);
  assert.equal(location.hash, w.R.hashOf(contact));
  // The contact's Back (up to Approved) and the doc's are one flow: they never send each other round.
  const seen = [location.hash];
  for (let i = 0; i < 6 && w.R.back(); i++) {
    flush();
    assert.ok(!seen.includes(location.hash), `seen twice: ${seen.join(" → ")} → ${location.hash}`);
    seen.push(location.hash);
  }
  assert.match(source("settings/Settings.tsx"), /closeTo\(leaveTarget\(\), inSettings\)/);
  assert.match(source("wiki/Wiki.tsx"), /closeTo\(to, \(p\) => p\.screen\.kind === "wiki"/);
});

test("P2-3: an ask opened from a thread goes Back to the thread, and is not the Inbox list's", async () => {
  const { R, A } = await at_("#/p/prj_1/t/thr_1");
  A.openAsk("ask_1");
  flush();
  assert.equal(globalThis.__openedFromList, null, "not list-opened: Back is the app's one Back, an answer steps nowhere");
  assert.equal(R.currentEntryIsJump(), true, "a jump across the app");
  assert.equal(backed(R, "goBack"), true);
  assert.equal(location.hash, "#/p/prj_1/t/thr_1");
  // From the Inbox list: the list's own (Back returns to the list, an answer steps on).
  R.go(P("prj_1", { kind: "needs" }));
  flush();
  A.openAsk("ask_2");
  flush();
  assert.equal(globalThis.__openedFromList, "ask_2");
  assert.equal(R.currentEntryIsJump(), false);
  // A sibling stepped to in place keeps the list's.
  A.openAsk("ask_3", { replace: true });
  flush();
  assert.equal(globalThis.__openedFromList, "ask_3");
  assert.deepEqual(R.previousPlace(), P("prj_1", { kind: "needs" }));
});

test("P2-4a: the pairing link's cleanup keeps the first entry the app's own: no Back at the start", async () => {
  const { R, L } = await at_("#/");
  R.replaceAddress("#/");
  assert.equal(history.state?.pillIdx > 0, true, "still stamped");
  assert.equal(R.canGoBackHistory(), false);
  R.go(P(null, { kind: "needs" }));
  assert.equal(backed(R), true);
  assert.equal(location.hash, "#/");
  assert.equal(R.canGoBackHistory(), false, "the first entry: nothing behind it");
  assert.equal(L.backLabel(), "Back");
  // An entry whose stamp something else wiped is read as from outside: a stack of one, never a Back it lacks.
  R.go(P(null, { kind: "needs" }));
  stack[at - 1].state = null;
  assert.equal(backed(R), true);
  assert.equal(R.canGoBackHistory(), false);
  truthful(R, "wiped stamp");
});

test("P2-4b: after a reload, and past the cap of 200, the stack never claims a Back or Forward the browser lacks", async () => {
  const { R } = await at_("#/");
  const hashes = ["#/inbox", "#/runs", "#/usage"];
  for (const h of hashes) R.go(R.parseHash(h));
  flush();
  // A reload: the same history, a new load of the router.
  for (const k of Object.keys(listeners)) delete listeners[k];
  const [R2] = await loadMany(["route", "shell/backLabel"], STUBS);
  const moves = [-1, -1, 1, 1, "go:#/queue", -1, -1, 1, 1, 1];
  for (const m of moves) {
    if (m === "go:#/queue") R2.go(R2.parseHash("#/queue"));
    else moveTo(at + m);
    flush();
    truthful(R2, `after ${m}`);
  }
  const ours = stack.map((e) => e.state).filter((s) => s && s.pillLoad === stack[at].state.pillLoad);
  assert.equal(new Set(ours.map((s) => `${s.pillIdx}`)).size, ours.length, `no two entries of one load share an index: ${ours.map((s) => s.pillIdx)}`);
  // Past the cap: the oldest are let go, and a Back onto one is a stack of one, never another entry's.
  const big = await at_("#/");
  for (let i = 0; i < 205; i++) big.R.go(P("prj_1", { kind: "thread", id: `thr_${i}` }));
  flush();
  for (let i = 0; i < 210; i++) {
    moveTo(at - 1);
    flush();
    truthful(big.R, `back ${i}`);
  }
  for (let i = 0; i < 20; i++) {
    moveTo(at + 1);
    flush();
    truthful(big.R, `forward ${i}`);
  }
});

test("P2-5 + M5: labels never an id, the locked glossary, titles from the device's copy", async () => {
  const { R, L } = await at_("#/");
  globalThis.__rows = { "wiki_page:wpg_1": { slug: "architecture/sync", title: "Sync architecture" }, "sidebar_page:spg_1": { slug: "week", project: "prj_1", title: "This week" } };
  globalThis.__lists = { wiki_page: ["wpg_1"], sidebar_page: ["spg_1"] };
  try {
    const say = (p) => L.backLabelFor(p, L.liveNames);
    assert.equal(say(P("prj_1", { kind: "board", channel: "bch_01M97JDN156SG6Y6BCW7BDJDYG" })), "Back to Board");
    assert.equal(say(P("prj_1", { kind: "board", channel: "waves/active" })), "Back to waves/active");
    assert.equal(say(P("prj_1", { kind: "agent-discussions" })), "Back to Agent Activity");
    assert.equal(say(P(null, { kind: "assistant", tab: "approved", sel: "you-0" })), "Back to You");
    assert.equal(say(P(null, { kind: "wiki", contact: "you-0" })), "Back to Your wiki");
    assert.equal(say(P("prj_1", { kind: "wiki", slug: "architecture/sync" })), "Back to Sync architecture");
    assert.equal(say(P("prj_1", { kind: "wiki", slug: "intro" })), "Back to Intro", "no title held: the slug's words");
    assert.equal(say(P("prj_1", { kind: "view", slug: "week" })), "Back to This week");
    assert.equal(say(P(null, { kind: "view", slug: "week" })), "Back to View", "another project's View is not this one");
    const ID = /\b[a-z]{2,5}_[0-9A-Z]{6,}/;
    for (const p of [
      P("prj_01MA7A4YAGXA5GKSCP8CPH9SFS", { kind: "none" }),
      P("prj_1", { kind: "thread", id: "thr_01MA7A4YAGXA5GKSCP8CPH9SFS" }),
      P("prj_1", { kind: "needs", ask: "ask_01MA7A4YAGXA5GKSCP8CPH9SFS" }),
      R.settingsAt("integrations", "int_01MA7A4YAGXA5GKSCP8CPH9SFS"),
      P("prj_1", { kind: "outcome", id: "out_01MA7A4YAGXA5GKSCP8CPH9SFS" }),
      P("prj_1", { kind: "board", channel: "bch_01MA7A4YAGXA5GKSCP8CPH9SFS", post: "12" }),
      P("prj_1", { kind: "board", channel: "bch_01MA7A4YAGXA5GKSCP8CPH9SFS" }),
    ]) assert.doesNotMatch(say(p), ID, `never an id: ${R.hashOf(p)} said "${say(p)}"`);
  } finally {
    delete globalThis.__rows;
    delete globalThis.__lists;
  }
});

test("P2-6: a jump across the app is kept on its entry, and brings no Back of its own to a desktop's pane (#38479)", async () => {
  const { R } = await at_("#/");
  const thread = P("prj_1", { kind: "thread", id: "thr_1" });
  // Search (or a link in a thread) over a thread: the entry says it was a jump.
  R.go(P("prj_1", { kind: "thread", id: "thr_0" }));
  R.asJump(() => R.go(thread));
  flush();
  assert.equal(R.currentEntryIsJump(), true, "Search → thread over a thread");
  R.go(P("prj_1", { kind: "thread", id: "thr_2" }));
  flush();
  assert.equal(R.currentEntryIsJump(), false, "a sidebar pick after it");
  backed(R);
  assert.equal(R.currentEntryIsJump(), true, "kept on its entry through Back");
  // A jump no longer brings a desktop's in-pane Back beside the sidebar's (#38479): only the sidebar's not being drawn does.
  const wide = source("shell/wideBack.ts");
  // Read from the screen shown (`shell/shownPlace`): a screen still drawn while a move waits on its thread keeps its Back.
  assert.match(wide, /const behind = \(\): boolean => !!shownPreviousPlace\(\);/);
  assert.match(wide, /return !phone\(\) && somewhere\(\) && \(sidebarOff\(\) \|\| wentOn\(\)\);/);
  assert.match(wide, /return !phone\(\) && somewhere\(\) && \(sidebarOff\(\) \|\| !behind\(\) \|\| isPopoutWindow\(\)\);/);
  assert.doesNotMatch(wide, /currentEntryIsJump|shownEntryIsJump|crossJump/);
  assert.match(source("search/Search.tsx"), /asJump\(f\)/);
  assert.match(source("attach/entities.ts"), /go\(to, \{ via: "jump", under: null \}\)/);
  assert.match(source("wiki/WikiBody.tsx"), /\{ via: "jump" \}/);
  assert.match(source("asks/NoticeView.tsx"), /\{ via: "jump" \}/);
  assert.match(source("thread/Thread.tsx"), /\{ via: "jump" \}/);
});

test("#54540 M1: a close's screen has its own entry behind it from the start, before its step back lands", async () => {
  const { R } = await at_("#/p/prj_1/inbox");
  const now = globalThis.history.go;
  const inbox = P("prj_1", { kind: "needs" });
  const ask = P("prj_1", { kind: "needs", ask: "ask_1" });
  const settings = (area) => P(null, { kind: "settings-page", area });
  const owns = (p) => p.screen.kind === "settings-page";
  // A browser's step lands a task later: held here until it is let go.
  let land = () => {};
  globalThis.history.go = (n) => void (land = () => now(n));
  try {
    R.go(ask);
    R.go(settings("notifications"));
    R.asJump(() => R.go(settings("models")));
    flush();
    assert.deepEqual(R.shownEntry(), { previous: settings("notifications"), jump: true });
    R.closeTo(ask, owns);
    flush();
    assert.deepEqual(R.place(), ask, "the ask is up before the history lands");
    assert.deepEqual(R.previousPlace(), inbox, "the cursor went with the screen");
    assert.deepEqual(R.shownEntry(), { previous: inbox, jump: false }, "the ask's own entry");
    land();
    flush();
    assert.deepEqual([R.place(), R.previousPlace(), R.shownEntry()], [ask, inbox, { previous: inbox, jump: false }], "landed: the same");
    // Closed to a screen written over the flow's first entry, itself opened by a jump: what is behind the flow, no jump.
    R.asJump(() => R.go(settings("models")));
    R.go(settings("voice"));
    flush();
    R.closeTo(P(null, { kind: "none" }), owns);
    flush();
    assert.deepEqual(R.shownEntry(), { previous: ask, jump: false });
    land();
    flush();
    assert.deepEqual([R.previousPlace(), R.shownEntry()], [ask, { previous: ask, jump: false }]);
    // A plain Back puts its screen up in its own turn, with its own entry behind it, before the history lands.
    R.back();
    flush();
    assert.deepEqual([R.place(), R.shownEntry()], [ask, { previous: inbox, jump: false }]);
    land();
    flush();
    assert.deepEqual([R.place(), R.shownEntry()], [ask, { previous: inbox, jump: false }]);
  } finally {
    globalThis.history.go = now;
  }
});


test("#38479: a pane's own Back stands beside the sidebar's never: pushed screens folded only, details folded or cold", async () => {
  // `route.ts`, the labels and `wideBack.ts` compiled together (one stack), the sidebar's fold stood in for.
  const load = async (hash, phone) => {
    for (const k of Object.keys(listeners)) delete listeners[k];
    phoneWide = phone;
    stack = [{ state: null, url: hash }];
    at = 0;
    globalThis.location.hash = hash;
    const [R, W] = await loadMany(["route", "shell/wideBack"], { ...STUBS, "./SidebarResize": "const sidebarOff = () => !!globalThis.__sbOff;" });
    return { R, W };
  };
  const ask = P(null, { kind: "needs", ask: "ask_1" });
  const thread = P("prj_1", { kind: "thread", id: "thr_1" });
  const says = (W) => ({ wide: W.wideBack(), detail: W.detailBack(), wideDetail: W.wideDetailBack(), pane: W.paneBack(), list: W.listBack() });
  try {
    // Desktop, the sidebar open, a screen behind (the sidebar's `.sh-back` is drawn): no Back of the pane's own.
    for (const to of [thread, ask]) {
      globalThis.__sbOff = false;
      const { R, W } = await load("#/inbox", false);
      R.go(to, { via: "jump" });
      flush();
      assert.equal(R.canGoBackHistory(), true);
      assert.deepEqual(says(W), { wide: false, detail: false, wideDetail: false, pane: false, list: false }, `${R.hashOf(to)}: beside .sh-back`);
      // The sidebar folded away (its Back gone with it): the pane's own Back, on every kind.
      globalThis.__sbOff = true;
      assert.deepEqual(says(W), { wide: true, detail: true, wideDetail: true, pane: true, list: true }, `${R.hashOf(to)}: .sb-off`);
    }
    // Desktop, the sidebar open, a detail opened cold (a reload, a deep link: nothing behind, no `.sh-back`): the
    // detail's own Back goes up to its list; a pushed screen's stays with the sidebar.
    globalThis.__sbOff = false;
    {
      const { R, W } = await load("#/inbox/ask_1", false);
      assert.equal(R.canGoBackHistory(), false);
      assert.deepEqual(says(W), { wide: false, detail: true, wideDetail: true, pane: false, list: false }, "cold ask beside the sidebar");
    }
    // A screen still drawn while a move waits on its thread (`shell/shownPlace`): an ask opened cold keeps its own Back
    // until it is swapped, though the live address has moved on and has the ask behind it.
    {
      const [R, W, S] = await (async () => {
        for (const k of Object.keys(listeners)) delete listeners[k];
        phoneWide = false;
        stack = [{ state: null, url: "#/inbox/ask_1" }];
        at = 0;
        globalThis.location.hash = "#/inbox/ask_1";
        return loadMany(["route", "shell/wideBack", "shell/shownPlace"], { ...STUBS, "./SidebarResize": "const sidebarOff = () => !!globalThis.__sbOff;" });
      })();
      const owner = {};
      S.publishShownFrame(owner, () => ({ place: ask, previous: null, jump: false }));
      flush();
      R.go(thread);
      flush();
      assert.equal(R.canGoBackHistory(), true, "the live address has moved on");
      assert.deepEqual([W.wideDetailBack(), W.wideBack()], [true, false], "the ask still drawn keeps its Back");
      S.clearShownFrame(owner);
      flush();
      assert.deepEqual([W.wideDetailBack(), W.wideBack()], [false, false], "the thread drawn: the sidebar's alone");
    }
    // A pop-out window (`?popout=1`): no sidebar there, so no `.sh-back`, though the sidebar is not folded (Review 1 P2-1).
    globalThis.__sbOff = false;
    globalThis.location.search = "?popout=1";
    {
      const { R, W } = await load("#/p/prj_1/t/thr_1", false);
      assert.equal(R.canGoBackHistory(), false);
      assert.deepEqual([W.wideBack(), W.paneBack(), W.listBack()], [false, false, false], "a pop-out's own thread: no Back");
      const own = { wide: true, detail: true, wideDetail: true, pane: true, list: true };
      const run = P("prj_1", { kind: "thread", id: "thr_1", run: "run_1" });
      for (const to of [run, P("prj_1", { kind: "thread", id: "thr_2" }), P(null, { kind: "views" })]) {
        R.go(to);
        flush();
        assert.deepEqual(says(W), own, `${R.hashOf(to)}: gone on to in a pop-out`);
        backed(R);
        assert.deepEqual([R.place(), W.wideBack(), W.listBack()], [thread, false, false], `back from ${R.hashOf(to)}: none again`);
      }
    }
    {
      // An ask's pop-out, and the thread opened from it: Back returns to the ask.
      const { R, W } = await load("#/inbox/ask_1", false);
      R.go(thread, { via: "jump" });
      flush();
      assert.deepEqual([W.wideBack(), R.previousPlace()], [true, ask], "Open thread from an ask's pop-out");
    }
    // Any other window's address is no pop-out, nor is a page with no address at all (a server's).
    for (const search of ["", "?popout=0", undefined]) {
      if (search === undefined) delete globalThis.location.search;
      else globalThis.location.search = search;
      const { R, W } = await load("#/inbox", false);
      R.go(thread);
      flush();
      assert.equal(W.wideBack(), false, `not a pop-out: ${search}`);
    }
    {
      const [D] = await loadMany(["shell/popoutDesktop"]);
      const kept = globalThis.location;
      delete globalThis.location;
      try {
        assert.equal(D.isPopoutWindow(), false);
      } finally {
        globalThis.location = kept;
      }
    }
    // The phone: every screen's own Back, always (no `.sh-back` there); the desktop-only helpers stay off.
    {
      const { R, W } = await load("#/inbox", true);
      R.go(thread);
      flush();
      assert.deepEqual(says(W), { wide: false, detail: true, wideDetail: false, pane: true, list: false }, "phone");
    }
  } finally {
    delete globalThis.location.search;
    delete globalThis.__sbOff;
  }
});

test("#54212: the sidebar's Back is drawn at every column width under a finger, so no pane's stands in for it", () => {
  const css = source("design/sidebar-ux.css");
  assert.doesNotMatch(css, /\.sh-back\{display:none\}/);
  for (const f of ["shell/wideBack.ts", "shell/SidebarResize.tsx", "shell/sidebarResize.ts"]) assert.doesNotMatch(source(f), /squeezed|touchHeadWidth|TOUCH_BACK_MIN_W/i, f);
});

test("#53300 Parts B and C: the screens' own Backs ask the one rule; New discussion has none off a phone", () => {
  const app = source("App.tsx");
  assert.match(app, /<Show when=\{phone\(\)\}>\s*<button type="button" class=\{\{ ib: true, bk: true, "bk-on": true \}\} aria-label=\{backLabel\(\)\}/, "New discussion: a phone's Back alone");
  assert.doesNotMatch(app, /paneBack|wideBack/);
  assert.match(source("asks/InboxHistory.tsx"), /deskBack=\{wideDetailBack\(\)\}/);
  assert.match(source("asks/AskView.tsx"), /<Show when=\{wideDetailBack\(\)\}>\s*<button type="button" class="lk akv-bk"/);
  assert.match(source("asks/AskView.tsx"), /<header class="pgh">\s*<button type="button" class="ib akv-bk"/, "a phone's, always");
  assert.match(source("asks/NoticeView.tsx"), /<Show when=\{inboxBeside\(\) \|\| wideDetailBack\(\)\}>\s*<nav class="akv-nav"/, "beside the Inbox's list, its Close");
  assert.match(source("asks/NoticeView.tsx"), /<Show when=\{phone\(\)\}>\s*<header class="pgh">\s*<button type="button" class="ib akv-bk"/, "a phone's, always");
  assert.match(source("settings/integrations/AccessRequestCard.tsx"), /<Show when=\{wideDetailBack\(\)\}>\s*<nav class="akv-nav"/);
  assert.equal(source("runs/Runs.tsx").match(/deskBack=\{wideDetailBack\(\)\}/g)?.length, 2, "a routine, loading and drawn");
  assert.equal(source("runs/Runs.tsx").match(/ deskBack(?:>| )/g)?.length, 3, "a run, the form and the review step the screen's own state: always");
  assert.match(source("outcome/Outcome.tsx"), /<Show when=\{wideDetailBack\(\)\}>\s*<button type="button" class="ib bk" aria-label=\{taskBack\(\)\}/);
  // An ask's empty nav takes no row, but for the offline bar's slot after it; with no row the ask leads by the pane's 12px.
  assert.match(source("design/asks-focus.css"), /\.bd \.akv-nav:not\(:has\(>:not\(\.akv-end\),>\.akv-end>\*\)\):not\(:has\(\+\.sy-off\)\)\{display:none\}/);
  assert.match(source("asks/ask-view.css"), /\.bd \.app\.r27:not\(\.phn,\.popout\)>\.main\.akv\[data-ask\]:not\(:has\(>\.akv-nav>:not\(\.akv-end\),>\.akv-nav>\.akv-end>\*,>\.akv-nav\+\.sy-off\)\)\{--akv-lead:12px\}/);
  // The Assistant's list takes the focus back only while it is lost (#40091 P2-2): never from a toast's Undo.
  const as = source("assistant/Assistant.tsx");
  assert.match(as, /if \(ifLost && at && at !== document\.body && !at\.matches\("\.sh-back"\)\) return;/);
  assert.match(as, /if \(!own && now && left\?\.sel && !now\.sel && now\.tab === left\.tab\) refocus\(left\.sel, true\);/);
});

test("M4: a screen's own up-place is every Back's when nothing is behind: header, swipe, Android and keys agree", async () => {
  const { R, L } = await at_("#/p/prj_1/o/out_child");
  const parent = P("prj_1", { kind: "outcome", id: "out_parent" });
  R.setUpPlace(parent);
  assert.deepEqual(R.upOf(R.place()), parent);
  assert.equal(L.backLabel(), "Back to Outcome");
  assert.equal(backed(R), true);
  assert.equal(location.hash, R.hashOf(parent));
  assert.deepEqual(R.upOf(R.place()), P("prj_1", { kind: "none" }), "said for its own address only");
  // Each screen says it for its own address and takes it back with itself (Review 2 M-d).
  for (const f of ["outcome/Outcome.tsx", "deliverables/DeliverablePage.tsx", "files/Files.tsx"]) assert.match(source(f), /setUpPlace\(up, at\);[\s\S]{0,160}return \(\) => setUpPlace\(null, at\);/, f);
  // Taken back: the address's own parent again, and a clear for another address leaves this one's standing.
  R.setUpPlace(parent, P("prj_1", { kind: "outcome", id: "out_child" }));
  R.setUpPlace(null, P("prj_1", { kind: "outcome", id: "out_other" }));
  assert.deepEqual(R.upOf(P("prj_1", { kind: "outcome", id: "out_child" })), parent);
  R.setUpPlace(null, P("prj_1", { kind: "outcome", id: "out_child" }));
  assert.deepEqual(R.upOf(P("prj_1", { kind: "outcome", id: "out_child" })), P("prj_1", { kind: "none" }));
});

test("M1 + M3 + M6: keys under IME, shadow fields and popovers; no muted arrow to hover; Assistant rows in place", async () => {
  const { K } = await at_("#/");
  const key = (over) => ({ key: "[", code: "", metaKey: true, ctrlKey: false, altKey: false, shiftKey: false, defaultPrevented: false, ...over });
  assert.equal(K.navKeyOf(key({ keyCode: 229 })), null, "Safari's composition");
  const plain = { closest: () => null };
  const field = { closest: (sel) => (sel.includes("input") ? {} : null) };
  const doc = (over = {}) => ({ querySelectorAll: () => [], activeElement: null, ...over });
  assert.equal(K.navKeyBlocked(plain, doc({ activeElement: { shadowRoot: { activeElement: field }, closest: () => null } })), true, "a field in a shadow root");
  // Review 2 P1-1: only a popover the member is in blocks the keys; the toast host (a manual popover open for good after
  // the first toast), the rail's tip, a tooltip, a hidden or an inert one never do.
  const layer = (passive, { rects = 1, inert = false } = {}) => ({ matches: (sel) => passive && sel === K.PASSIVE_LAYERS, getClientRects: () => Array(rects).fill({}), closest: (sel) => (sel === "[inert]" && inert ? {} : null) });
  const popovers = (...els) => doc({ querySelectorAll: (sel) => (sel.includes(":popover-open") ? els : []) });
  assert.equal(K.navKeyBlocked(plain, popovers(layer(false))), true, "a menu popover open: the keys are the menu's");
  assert.equal(K.navKeyBlocked(plain, popovers(layer(true))), false, "the toast host or the rail's tip: the keys stay the app's");
  assert.equal(K.navKeyBlocked(plain, popovers(layer(false, { rects: 0 }))), false, "an open popover with no box (emptied)");
  assert.equal(K.navKeyBlocked(plain, popovers(layer(false, { inert: true }))), false, "a popover under a modal");
  assert.equal(K.navKeyBlocked(plain, popovers(layer(true), layer(false))), true, "a menu over the toast host still blocks");
  for (const sel of [".u-toasts", ".rail-tip"]) assert.ok(K.PASSIVE_LAYERS.includes(sel), sel);
  assert.match(source("kit/Toast.tsx"), /export const TOAST_HOST = "\.u-toasts";/, "the toast host's selector is the one passed over");
  assert.match(source("shell/Sidebar.tsx"), /class="rail-tip" popover="manual"/);
  // A held key with nowhere to go is the browser's.
  const on = {};
  const win = { addEventListener: (t, f) => (on[t] = f), removeEventListener() {} };
  K.installNavKeys(win, doc(), { back: () => false, forward: () => false, canBack: () => false, canForward: () => false });
  const e = { ...key({}), target: plain, repeat: true, prevented: false, preventDefault() { this.prevented = true; } };
  on.keydown(e);
  assert.equal(e.prevented, false);
  // Review 2 M-b (Probe D): a hold whose first press the app took keeps its repeats, even once the steps reach the start,
  // so holding Cmd+[ never falls through to a browser tab's own Back; letting go ends the hold.
  const on2 = {};
  const win2 = { addEventListener: (t, f) => (on2[t] = f), removeEventListener() {} };
  let steps = 1;
  K.installNavKeys(win2, doc(), { back: () => steps-- > 0, forward: () => false, canBack: () => steps > 0, canForward: () => false });
  const press = (repeat) => {
    const ev = { ...key({}), target: plain, repeat, prevented: false, preventDefault() { this.prevented = true; } };
    on2.keydown(ev);
    return ev.prevented;
  };
  assert.equal(press(false), true, "the first press steps back");
  assert.equal(press(true), true, "its repeat, at the start now, is still the app's");
  assert.equal(press(true), true);
  on2.keyup({});
  assert.equal(press(false), false, "a new press with nowhere to go is the browser's");
  assert.equal(press(true), false, "and so are its repeats");
  const css = source("design/sidebar-ux.css");
  assert.doesNotMatch(css, /\.sh-back:disabled|\.sh-nav/, "no muted arrow to take a hover: Back is drawn only when it goes somewhere");
  assert.doesNotMatch(css, /:has\(>\.np\)>\.sh-back\{display:none\}/, "Back never comes and goes with the count");
  assert.match(source("assistant/Assistant.tsx"), /const sibling = /);
});

// ------------------------------------------------------------------ 9. Step 4b (Review 2 P1-1, P2-1, M-a…M-d)

test("P2-1 (Probes A, A2): closing a flow opened from elsewhere leaves none of it behind to reopen", async () => {
  const out = { kind: "outcome", id: "out_1" };
  const owns = (p) => p.project === "prj_1" && p.screen.kind === "outcome" && p.screen.id === "out_1";
  // A: a thread → the outcome → a task → Close.
  const { R } = await at_("#/p/prj_1/t/thr_1");
  let left = 0;
  R.onLeave(() => left++);
  R.go(P("prj_1", out));
  R.go(P("prj_1", { ...out, item: "itm_1" }));
  flush();
  entries.length = 0;
  left = 0;
  R.closeTo(P("prj_1", { kind: "none" }), owns);
  flush();
  assert.deepEqual(entries, [["go", -1], ["replace", "#/p/prj_1/"]], "one step back over the task, the outcome's entry written over");
  assert.equal(location.hash, "#/p/prj_1/");
  assert.deepEqual(R.place(), P("prj_1", { kind: "none" }), "the outcome is never drawn on the way");
  assert.equal(left, 1, "the task is left once");
  assert.deepEqual(R.previousPlace(), P("prj_1", { kind: "thread", id: "thr_1" }), "Back goes to the thread, never the closed outcome");
  truthful(R, "probe A");
  assert.equal(backed(R), true);
  assert.equal(location.hash, "#/p/prj_1/t/thr_1");
  // A2: [project, thread, outcome, task] → Close: Back never reopens the outcome.
  const a2 = await at_("#/p/prj_1/");
  a2.R.go(P("prj_1", { kind: "thread", id: "thr_1" }));
  a2.R.go(P("prj_1", out));
  a2.R.go(P("prj_1", { ...out, item: "itm_1" }));
  flush();
  a2.R.closeTo(P("prj_1", { kind: "none" }), owns);
  flush();
  assert.equal(location.hash, "#/p/prj_1/");
  for (let i = 0; i < 4 && a2.R.back(); i++) {
    flush();
    assert.ok(!location.hash.includes("/o/out_1"), `Back reopened the closed outcome: ${location.hash}`);
  }
  // A contact's docs reached by a link from a thread, then "← Contact": Back from the contact never enters a doc again.
  const w = await at_("#/p/prj_1/t/thr_1");
  const contact = P(null, { kind: "assistant", tab: "approved", sel: "ctc_1" });
  w.R.go(P(null, { kind: "wiki", contact: "ctc_1", slug: "notes" }));
  w.R.go(P(null, { kind: "wiki", contact: "ctc_1", slug: "trip" }));
  flush();
  w.R.closeTo(contact, (p) => p.screen.kind === "wiki" && p.screen.contact === "ctc_1");
  flush();
  assert.equal(location.hash, w.R.hashOf(contact));
  assert.deepEqual(w.R.previousPlace(), P("prj_1", { kind: "thread", id: "thr_1" }));
  assert.equal(backed(w.R), true);
  assert.ok(!location.hash.includes("/wiki/"), `Back from the contact entered a doc again: ${location.hash}`);
});

test("M-a (Probe B): Settings' Back names and goes to the screen just before its pages, one place for both", async () => {
  const { R } = await at_("#/p/prj_1/t/thr_b");
  const inSettings = (p) => p.screen.kind === "settings-page" || p.screen.kind === "settings";
  R.go(P("prj_1", { kind: "thread", id: "thr_a" }));
  R.go(R.settingsAt("models"));
  R.go(R.settingsAt("models", "prices"));
  flush();
  assert.deepEqual(R.beforeFlow(inSettings), P("prj_1", { kind: "thread", id: "thr_a" }));
  R.closeTo(R.beforeFlow(inSettings), inSettings);
  flush();
  assert.equal(location.hash, "#/p/prj_1/t/thr_a", "Leave lands where its words said");
  // Opened cold: nothing before the pages; Settings falls back to the last place outside it, or Home.
  const cold = await at_("#/settings/models");
  assert.equal(cold.R.beforeFlow(inSettings), null);
  const settings = source("settings/Settings.tsx");
  assert.match(settings, /const leaveTarget = \(\): Place => beforeFlow\(inSettings\) \?\? outside \?\? \{ project: null, screen: \{ kind: "none" \} \};/);
  assert.match(settings, /closeTo\(leaveTarget\(\), inSettings\)/);
  assert.match(settings, /placeLabel\(leaveTarget\(\), liveNames\)/);
});

test("M-c (Probe E): a screen written over a jump's entry is a jump only if its own move is", async () => {
  const { R } = await at_("#/p/prj_1/");
  const sub = { kind: "outcome", id: "out_sub" };
  R.asJump(() => R.go(P("prj_1", sub)));
  flush();
  assert.equal(R.currentEntryIsJump(), true, "Search → a sub-outcome");
  R.closeTo(P("prj_1", { kind: "outcome", id: "out_parent" }), (p) => p.screen.kind === "outcome" && p.screen.id === "out_sub");
  flush();
  assert.equal(location.hash, R.hashOf(P("prj_1", { kind: "outcome", id: "out_parent" })));
  assert.equal(R.currentEntryIsJump(), false, "its parent, written over it by Close, is no jump");
  R.go(P("prj_1", { kind: "outcome", id: "out_other" }), { replace: true, via: "jump" });
  flush();
  assert.equal(R.currentEntryIsJump(), true, "a replace that is itself a jump");
});

// ------------------------------------------------------------------ 10. rebase onto main 8a9d3eb: the In-app chat

test("the In-app chat (#31450): named as its sidebar row; its phone Back is the app's one Back, never Home pushed", async () => {
  const { R, L } = await at_("#/");
  globalThis.__rows = { "workspace:ws_1": { assistant_name: "Juno" } };
  globalThis.__lists = { workspace: ["ws_1"] };
  try {
    assert.equal(L.backLabelFor(P(null, { kind: "in-app" }), L.liveNames), "Back to Juno");
  } finally {
    delete globalThis.__rows;
    delete globalThis.__lists;
  }
  assert.equal(L.backLabelFor(P(null, { kind: "in-app" })), "Back to Pill-E", "no name held: the assistant's default");
  assert.equal(R.parentOf(P(null, { kind: "in-app" })), null, "a top screen of its own");
  // Opened from a thread and Back: the thread; opened cold and Back: Home written over it, so Back from Home goes nowhere.
  R.go(P("prj_1", { kind: "thread", id: "thr_1" }));
  R.go(P(null, { kind: "in-app" }));
  flush();
  assert.equal(backed(R, "goBack"), true);
  assert.equal(location.hash, "#/p/prj_1/t/thr_1");
  const chat = source("chat/InAppChat.tsx");
  assert.match(chat, /const home = \(\) => void goBack\(homePlace\);/);
  assert.match(chat, /label=\{backSays\(\)\} class="iac-back"/);
  assert.doesNotMatch(chat, /go\(\{ project: null, screen: \{ kind: "none" \} \}, \{ replace: false \}\)/, "Home is never pushed as a Back");
  // The deep-link opener keeps In-app's own address, through the router.
  // Its code alone, comments dropped, so a reworded note never reads as a broken opener.
  const opener = source("shell/BridgeRuntime.tsx").match(/function openTarget\(t: DeepLinkTarget\) \{\n([\s\S]*?)\n\}\n/)?.[1];
  assert.ok(opener, "the shell's link opener is found");
  const code = opener.replace(/^\s*\/\/.*$/gm, "").replace(/\n\s*\n/g, "\n");
  assert.match(
    code,
    /const hash = inAppHashOf\(t\) \?\? hashFor\(t\);\s*const route = linkRoute\(t, hash\);\s*if \(route\?\.to === "hash"\) \{\s*go\(parseHash\(route\.hash\), \{ under: null \}\);/,
    "In-app's address first, through linkRoute, then the router",
  );
  // And linkRoute keeps that address as it is: a broken route can't quietly lose In-app's deep link.
  const [W] = await loadMany(["shell/widgetLaunch"]);
  assert.deepEqual(W.linkRoute({ kind: "thread", id: "thr_1" }, "#/in-app"), { to: "hash", hash: "#/in-app" });
  assert.deepEqual(W.linkRoute({ kind: "task", id: "itm_1", project: "prj_1" }, "#/in-app"), { to: "hash", hash: "#/in-app" });
});

// ------------------------------------------------------------------ 11. a nested run's Back (waves/active #36323)

test("a nested run: every Back climbs to the run above it, named by its task, never the thread its address gives", async () => {
  const { R, L } = await at_("#/");
  globalThis.__rows = { "thread:thr_1": { title: "Timestamps code" } };
  const top = P(null, { kind: "thread", id: "thr_1", run: "run_rt1" });
  const nested = P(null, { kind: "thread", id: "thr_1", run: "run_rt2" });
  try {
    const say = (p) => L.backLabelFor(p, L.liveNames);
    assert.equal(say(top), "Back to Timestamps code", "a run no screen has named: its thread's title, never an id");
    assert.equal(L.backLabelFor(top, { run: () => "Check the times" }), "Back to Check the times");
    assert.equal(L.backLabelFor(P(null, { kind: "thread", id: "thr_1", run: "run_rt1", lineage: true }), { run: () => "Check the times" }), "Back to Lineage");
    // Named while the nested run is shown; a sibling shown after it names it again, and the first's leaving keeps that.
    const off = L.nameRun("thr_1", "run_rt1", "Check the times");
    flush();
    assert.equal(say(top), "Back to Check the times");
    const sibling = L.nameRun("thr_1", "run_rt1", "Check the times");
    off();
    flush();
    assert.equal(say(top), "Back to Check the times", "the sibling's name stands");
    sibling();
    flush();
    assert.equal(say(top), "Back to Timestamps code", "taken back with the last screen that named it");

    // Opened by its address (nothing behind it): its address alone gives the thread; the run screen's say gives the run.
    R.go(nested, { replace: true });
    flush();
    assert.equal(R.previousPlace(), null);
    assert.deepEqual(R.parentOf(nested), P(null, { kind: "thread", id: "thr_1" }), "the address alone skips the run above");
    R.setUpPlace(top, nested);
    const unname = L.nameRun("thr_1", "run_rt1", "Check the times");
    flush();
    assert.deepEqual(L.backTarget(), top);
    assert.equal(L.backLabel(), "Back to Check the times", "the pane header's Back says the run it climbs to");
    assert.equal(backed(R), true);
    assert.equal(location.hash, R.hashOf(top), "Cmd+[, a swipe and Android's Back: the run above, written over");
    unname();
    R.setUpPlace(null, nested);
    // Opened from the run above it: Back steps to it, saying its task.
    R.go(nested);
    const again = L.nameRun("thr_1", "run_rt1", "Check the times");
    flush();
    assert.deepEqual(R.previousPlace(), top);
    assert.equal(L.backLabelFor(R.previousPlace(), L.liveNames), "Back to Check the times");
    again();
  } finally {
    delete globalThis.__rows;
  }
  const run = source("thread/Thread.tsx");
  assert.match(run, /\n {4}setUpPlace\(parentIn\(up\.project, up\.run\), at\);\s*const unname = up\.run \? nameRun\(props\.thread, up\.run, up\.name\) : undefined;\s*return \(\) => \{\s*setUpPlace\(null, at\);\s*unname\?\.\(\);/, "the run screen says its parent while shown, and takes it back");
  assert.doesNotMatch(run, /if \(!up\.lineage\) setUpPlace/, "`/lineage` off the phone climbs straight up too (#49607)");
  // Said again only when what it says changes (#36323 M1): a memo kept by its four values, never a fresh object a sync.
  assert.match(run, /\{ equals: \(a, b\) => a === b \|\| \(!!a && !!b && a\.project === b\.project && a\.lineage === b\.lineage && a\.run === b\.run && a\.name === b\.name\) \}/);
  assert.match(run, /createEffect\(upSaid, \(up\) => \{/);
  // Only this screen's own run (#36323 M3): the keyed Show's address, never any run of the thread.
  assert.match(run, /s\.kind === "thread" && s\.id === props\.thread && s\.run === props\.address \? s : null/);
  assert.match(run, /\{\(address\) => <RunView thread=\{props\.id\} address=\{address\}/);
  // The header's Back goes straight up, `/lineage` in the address or not: off the phone the panel is latched by its visit.
  assert.match(run, /const back = \(\) => void goBack\(parentPlace\(\)\);/);
  assert.match(run, /return !prev \|\| isParentRun\(prev\) \? `Back to \$\{parentName\(\)\}` : backLabelFor\(prev, liveNames\);/, "its header's Back names the run above it, else where it goes");
});

// ------------------------------------------------------------------ 12. a cold `/lineage` off the phone (waves/active #49607)

test("a cold /lineage off the phone: every Back climbs straight up in one press; the phone's lineage screen keeps parentOf", async () => {
  const { R, L } = await at_("#/");
  globalThis.__rows = { "thread:thr_1": { title: "Timestamps code" }, "project:prj_1": { name: "Atlas" } };
  try {
    // A run's lineage opened by its address (desktop, tablet): RunView says the run's parent for it, `/lineage` or not.
    const runLin = P("prj_1", { kind: "thread", id: "thr_1", run: "run_rt2", lineage: true });
    const runUp = P("prj_1", { kind: "thread", id: "thr_1", run: "run_rt1" });
    R.go(runLin, { replace: true });
    flush();
    assert.equal(R.previousPlace(), null, "nothing behind it");
    assert.deepEqual(R.parentOf(runLin), P("prj_1", { kind: "thread", id: "thr_1", run: "run_rt2" }), "the address alone strips `/lineage` first (the phone's LineageScreen)");
    R.setUpPlace(runUp, runLin);
    const unname = L.nameRun("thr_1", "run_rt1", "Check the times");
    flush();
    assert.deepEqual(L.backTarget(), runUp, "straight to the run above, never the same run without `/lineage`");
    assert.equal(L.backLabel(), "Back to Check the times");
    assert.equal(backed(R), true);
    assert.equal(location.hash, R.hashOf(runUp), "one press: Cmd+[, a swipe, Android's Back and the header's");
    unname();
    R.setUpPlace(null, runLin);
    // A top run's lineage: up to the thread itself.
    const topLin = P("prj_1", { kind: "thread", id: "thr_1", run: "run_rt1", lineage: true });
    const thread = P("prj_1", { kind: "thread", id: "thr_1" });
    R.go(topLin, { replace: true });
    R.setUpPlace(thread, topLin);
    flush();
    assert.deepEqual(L.backTarget(), thread);
    assert.equal(backed(R), true);
    assert.equal(location.hash, R.hashOf(thread));
    R.setUpPlace(null, topLin);

    // A project thread's lineage opened by its address: ThreadPane says its project for it.
    const lin = P("prj_1", { kind: "thread", id: "thr_1", lineage: true });
    const project = P("prj_1", { kind: "none" });
    R.go(lin, { replace: true });
    flush();
    assert.equal(R.previousPlace(), null);
    assert.deepEqual(R.parentOf(lin), thread, "the address alone steps to the thread first (the phone's LineageScreen)");
    R.setUpPlace(project, lin);
    flush();
    assert.deepEqual(L.backTarget(), project, "straight to the project");
    assert.equal(L.backLabel(), L.backLabelFor(project, L.liveNames), "named as the project it climbs to");
    assert.notEqual(L.backLabel(), L.backLabelFor(thread, L.liveNames), "never the thread it already shows");
    assert.equal(backed(R), true);
    assert.equal(location.hash, R.hashOf(project), "one press, never a no-op step to the same thread");
    R.setUpPlace(null, lin);

    // A Home thread's lineage: straight to Home.
    const homeLin = P(null, { kind: "thread", id: "thr_1", lineage: true });
    const home = P(null, { kind: "none" });
    R.go(homeLin, { replace: true });
    R.setUpPlace(home, homeLin);
    flush();
    assert.deepEqual(L.backTarget(), home);
    assert.equal(L.backLabel(), "Back to Home");
    assert.equal(backed(R), true);
    assert.equal(location.hash, R.hashOf(home));
    R.setUpPlace(null, homeLin);

    // Taken back (the phone, the second pane, Hide lineage): the address's own parent stands again.
    R.go(lin, { replace: true });
    R.setUpPlace(project, lin);
    R.setUpPlace(null, lin);
    flush();
    assert.deepEqual(L.backTarget(), thread, "with nothing said, `/lineage` steps to the thread as before");
  } finally {
    delete globalThis.__rows;
  }
  // The wiring: ThreadPane says it only off the phone, for its own thread's lineage with no run, never from the second
  // pane; kept by the project alone, so a sync never says it again; taken back on its way out.
  const th = source("thread/Thread.tsx");
  assert.match(th, /if \(secondPane\(\) \|\| phone\(\)\) return null;\s*const \{ project, screen: s \} = shownPlace\(\);\s*return s\.kind === "thread" && s\.id === props\.id && !!s\.lineage && !s\.run \? \{ project \} : null;/);
  assert.match(th, /\{ equals: \(a, b\) => a === b \|\| \(!!a && !!b && a\.project === b\.project\) \}/);
  assert.match(th, /createEffect\(threadLineageUp, \(up\) => \{\s*if \(!up\) return;\s*const at: Place = \{ project: up\.project, screen: \{ kind: "thread", id: props\.id, lineage: true \} \};\s*setUpPlace\(\{ project: up\.project, screen: \{ kind: "none" \} \}, at\);\s*return \(\) => \{\s*setUpPlace\(null, at\);\s*\};/);
});

// ------------------------------------------------------------------ zero-delay Back (RC3)

/**
 * `run` with a history that lands each `go` only when `land()` is called, as WebKit lands it some 150ms after it is
 * asked: `asked` are the steps not landed yet.
 */
async function slowly(run) {
  const real = history.go;
  const asked = [];
  history.go = (n) => void asked.push(n);
  const land = () => {
    while (asked.length) moveTo(at + asked.shift());
    flush();
  };
  try {
    await run(asked, land);
  } finally {
    history.go = real;
  }
}
const N = P(null, { kind: "needs" });
const TA = P("prj_1", { kind: "thread", id: "thr_a" });
const TB = P("prj_1", { kind: "thread", id: "thr_b" });

test("RC3: Back puts its screen up in the press's own turn, said once, with that screen's own Back; the history lands on it unmoved", async () => {
  const { R } = await at_("#/", { phone: true });
  for (const p of [N, TA, TB]) R.go(p);
  flush();
  const said = [];
  const left = [];
  R.onNavTransition((_dir, from, to) => said.push(`${R.hashOf(from)} > ${R.hashOf(to)}`));
  R.onLeave((to) => left.push(R.hashOf(to)));
  await slowly((asked, land) => {
    const before = Date.now();
    assert.equal(R.back(), true);
    flush();
    assert.deepEqual(R.place(), TA, "up before the history has moved");
    assert.equal(location.hash, R.hashOf(TB), "the address still the one left");
    assert.deepEqual(asked, [-1]);
    assert.equal(R.stepInFlight(), true);
    assert.equal(R.stepAhead(), -1, "one entry from where the browser still stands (Inbox History names its entry by it)");
    assert.deepEqual(R.previousPlace(), N, "its own Back from the first frame, never itself");
    assert.deepEqual(R.nextPlace(), TB);
    assert.ok(R.lastTraversalAt() >= before, "stamped before the screen mounts (Usage, Inbox History)");
    land();
    assert.equal(R.stepInFlight(), false);
    assert.equal(R.stepAhead(), 0);
    assert.equal(location.hash, R.hashOf(TA));
    assert.deepEqual([R.place(), R.previousPlace(), R.nextPlace()], [TA, N, TB]);
    assert.deepEqual(said, [`${R.hashOf(TB)} > ${R.hashOf(TA)}`], "said once");
    assert.deepEqual(left, [R.hashOf(TA)], "left once");
    // Forward the same.
    assert.equal(R.goForward(), true);
    flush();
    assert.deepEqual([R.place(), R.previousPlace()], [TB, TA]);
    land();
    assert.deepEqual([R.place(), location.hash], [TB, R.hashOf(TB)]);
    assert.equal(said.length, 2);
  });
});

test("each move says the entry behind the screen left, the browser's own Forward too, whose cursor has gone on already", async () => {
  const { R } = await at_("#/", { phone: true });
  const list = P("prj_1", { kind: "none" });
  const heard = [];
  R.onNavTransition((_dir, from, _to, behind) => heard.push([R.hashOf(from), behind && R.hashOf(behind)]));
  const said = () => (flush(), heard.splice(0));
  const [home, l, a] = [P(null, { kind: "none" }), list, TA].map((p) => R.hashOf(p));
  R.go(list);
  assert.deepEqual(said(), [[home, null]]);
  R.go(TA);
  assert.deepEqual(said(), [[l, null]], "a press: the list is a root, nothing behind it");
  R.back();
  assert.deepEqual(said(), [[a, l]], "the app's Back");
  R.goForward();
  assert.deepEqual(said(), [[l, null]], "the app's Forward");
  history.go(-1);
  assert.deepEqual(said(), [[a, l]], "the browser's Back");
  history.go(1);
  assert.deepEqual(said(), [[l, null]], "the browser's Forward: never the list itself");
  // Off a phone the list keeps the entry it was opened from.
  const desk = await at_("#/");
  desk.R.onNavTransition((_dir, from, _to, behind) => heard.push([desk.R.hashOf(from), behind && desk.R.hashOf(behind)]));
  desk.R.go(list);
  desk.R.go(TA);
  assert.deepEqual(said(), [[home, null], [l, home]]);
});

test("RC3: the browser's Back, then the app's before that one's hashchange: the late event neither pulls the screen back nor ends the step", async () => {
  const { R } = await at_("#/", { phone: true });
  for (const p of [N, TA, TB]) R.go(p);
  flush();
  await slowly((asked, land) => {
    // The browser's own Back, as a browser tells it: its popstate now, its hashchange a task later.
    at -= 1;
    location.hash = stack[at].url;
    for (const f of listeners.popstate) f();
    flush();
    assert.deepEqual(R.place(), TA);
    assert.equal(R.back(), true);
    flush();
    assert.deepEqual([R.place(), asked], [N, [-1]], "up at once, the browser still on the thread");
    for (const f of listeners.hashchange) f();
    flush();
    assert.deepEqual([R.place(), R.stepInFlight(), R.nextPlace()], [N, true, TA], "nothing moved by it");
    land();
    assert.deepEqual([R.place(), R.stepInFlight(), location.hash], [N, false, R.hashOf(N)]);
  });
});

test("RC3: Backs pressed while one is on its way are that one; a screen picked meanwhile opens from where it lands", async () => {
  const { R } = await at_("#/");
  for (const p of [N, TA, TB]) R.go(p);
  flush();
  await slowly((asked, land) => {
    R.back();
    R.back();
    R.goBack();
    assert.deepEqual(asked, [-1]);
    const C = P(null, { kind: "usage" });
    R.go(C);
    flush();
    assert.deepEqual(R.place(), TA, "waits for the step");
    land();
    assert.deepEqual([R.place(), R.previousPlace(), R.nextPlace()], [C, TA, null]);
    assert.deepEqual(stack.map((e) => e.url), ["#/", R.hashOf(N), R.hashOf(TA), R.hashOf(C)]);
  });
});

test("RC3: a Back a leave guard holds moves nothing; one it lets go later goes then, at once", async () => {
  const { R } = await at_("#/");
  R.go(N);
  R.go(TA);
  flush();
  await slowly(async (asked, land) => {
    let off = R.beforeLeave(() => false);
    assert.equal(R.back(), true, "handled here all the same");
    flush();
    assert.deepEqual([R.place(), asked.length, R.stepInFlight()], [TA, 0, false]);
    off();
    let yes;
    off = R.beforeLeave(() => new Promise((r) => (yes = r)));
    R.back();
    flush();
    assert.deepEqual([R.place(), asked.length], [TA, 0]);
    yes(true);
    await new Promise((r) => setImmediate(r));
    flush();
    assert.deepEqual([R.place(), asked], [N, [-1]]);
    off();
    land();
    assert.deepEqual([R.place(), location.hash], [N, "#/inbox"]);
  });
});

test("RC3: a screen that says its address better as it mounts writes it over the entry gone to, never the one left", async () => {
  const { R } = await at_("#/");
  const F = P(null, { kind: "files" });
  const Full = P(null, { kind: "files", node: "nod_1", path: "src" });
  R.go(F, { via: "jump" });
  R.go(TA);
  flush();
  await slowly((_asked, land) => {
    R.back();
    flush();
    entries.length = 0;
    R.replacePlace(Full);
    flush();
    assert.deepEqual(R.place(), Full, "the place at once");
    assert.deepEqual(entries, [], "the entry left is not written over");
    land();
    assert.deepEqual([R.place(), location.hash], [Full, R.hashOf(Full)]);
    assert.deepEqual(stack.map((e) => e.url), ["#/", R.hashOf(Full), R.hashOf(TA)]);
    assert.deepEqual(R.nextPlace(), TA, "Forward still goes where it did");
    assert.equal(R.currentEntryIsJump(), true, "opened by a jump still");
  });
});

test("RC3: a step the browser drops leaves the stack where the history stands", async (t) => {
  t.mock.timers.enable({ apis: ["setTimeout"] });
  const { R } = await at_("#/");
  for (const p of [N, TA, TB]) R.go(p);
  flush();
  await slowly((asked, land) => {
    R.back();
    flush();
    asked.length = 0;
    t.mock.timers.tick(1500);
    flush();
    assert.equal(R.stepInFlight(), false);
    assert.deepEqual(R.previousPlace(), TA, "the entry behind the one the browser is on");
    // Back again finds the screen already up, and the history catches up with it.
    R.back();
    land();
    assert.deepEqual([R.place(), location.hash, R.previousPlace()], [TA, R.hashOf(TA), N]);
  });
});

// ------------------------------------------------------------------ an ask attached to a new discussion, read in full

/** A thread, then an ask discussed from it: the new discussion with the ask attached (`discuss`), at `project`. */
async function discussing(project = "prj_1") {
  const m = await at_("#/");
  m.R.go(P(project, { kind: "thread", id: "thr_a" }));
  m.R.discuss("ask_1", project);
  flush();
  assert.deepEqual(m.R.attached(), { ask: "ask_1", project });
  return m;
}
const NEW = (project = "prj_1") => P(project, { kind: "new" });

for (const project of ["prj_1", null]) {
  test(`the ask a new discussion carries, read in full and Back: still attached (${project ?? "Home"})`, async () => {
    const { R, A, U } = await discussing(project);
    for (const back of [() => backed(R), () => backed(R, "goBack"), () => (history.back(), flush()), () => (R.go(NEW(project), { replace: true }), flush())]) {
      A.openAsk("ask_1");
      flush();
      assert.equal(location.hash, H(R, project, { kind: "needs", ask: "ask_1" }));
      assert.equal(R.attached(), null, "nothing attached while the ask is read");
      assert.equal(U.unsaved(), true, "no reload of the app's own meanwhile: it would lose the ask");
      back();
      assert.equal(location.hash, R.hashOf(NEW(project)));
      assert.deepEqual(R.attached(), { ask: "ask_1", project }, "given back with its discussion");
      assert.equal(U.unsaved(), false, "the hold let go");
    }
    history.forward();
    flush();
    assert.equal(R.attached(), null, "Forward to the ask again");
    history.back();
    flush();
    assert.deepEqual(R.attached(), { ask: "ask_1", project }, "and Back again");
  });
}

test("an ask read in full from its new discussion turns up on no other discussion", async () => {
  const cases = {
    "a new discussion opened from the ask's screen": (R) => R.go(NEW()),
    "another project's new discussion": (R) => R.go(NEW("prj_2")),
    "a new discussion written over the ask's screen": (R) => (R.go(P("prj_1", { kind: "needs", ask: "ask_2" }), { replace: true }), flush(), R.go(P("prj_1", { kind: "runs" }), { replace: true }), flush(), R.go(P(null, { kind: "new" }))),
    "another screen, then Back and Back": (R) => (R.go(P("prj_1", { kind: "runs" })), backed(R), backed(R)),
    "another ask stepped to in place, then Back": (R) => (R.go(P("prj_1", { kind: "needs", ask: "ask_2" }), { replace: true }), backed(R)),
    "two steps back at once, then Forward": (R) => (history.go(-2), flush(), history.forward(), flush()),
  };
  for (const [how, move] of Object.entries(cases)) {
    const { R, A, U } = await discussing();
    A.openAsk("ask_1");
    flush();
    move(R);
    flush();
    assert.match(location.hash, /new$/, how);
    assert.equal(R.attached(), null, how);
    assert.equal(U.unsaved(), false, `${how}: nothing held`);
  }
});

test("leaving a new discussion for any screen but its own ask still drops the ask, and removed it stays removed", async () => {
  for (const to of [P("prj_1", { kind: "runs" }), P("prj_1", { kind: "needs", ask: "ask_2" }), P(null, { kind: "needs", ask: "ask_1" }), P("prj_1", { kind: "needs" })]) {
    const { R } = await discussing();
    R.go(to);
    flush();
    assert.equal(R.attached(), null);
    backed(R);
    assert.equal(location.hash, R.hashOf(NEW()));
    assert.equal(R.attached(), null, `${R.hashOf(to)}, then Back`);
  }
  const { R, A } = await discussing();
  A.openAsk("ask_1");
  backed(R);
  R.setAttached(null);
  flush();
  A.openAsk("ask_1");
  backed(R);
  assert.equal(R.attached(), null, "removed, then the ask read: nothing comes back");
  // Another ask discussed from the ask's screen: that one alone.
  const m = await discussing();
  m.A.openAsk("ask_1");
  flush();
  m.R.discuss("ask_2", "prj_1");
  flush();
  assert.deepEqual(m.R.attached(), { ask: "ask_2", project: "prj_1" });
});

test("a Back still landing gives the ask back at once; a move pressed meanwhile drops it, or keeps it for the ask read again", async () => {
  for (const flushed of [true, false]) {
    const { R, A, U } = await discussing();
    A.openAsk("ask_1");
    flush();
    // The step lands later, as a browser's does: the move pressed meanwhile runs in the tick it lands, settled or not.
    await slowly((_asked, land) => {
      assert.equal(R.back(), true);
      if (flushed) {
        flush();
        assert.deepEqual([R.place(), R.attached()], [NEW(), { ask: "ask_1", project: "prj_1" }], "with its screen, before the history has moved");
      }
      A.openAsk("ask_1");
      land();
      assert.equal(location.hash, H(R, "prj_1", { kind: "needs", ask: "ask_1" }));
      assert.deepEqual([R.attached(), U.unsaved()], [null, true], "read again: kept for the way back");
      R.back();
      if (flushed) flush();
      R.go(P("prj_1", { kind: "runs" }));
      land();
      assert.equal(location.hash, H(R, "prj_1", { kind: "runs" }));
      assert.deepEqual([R.attached(), U.unsaved()], [null, false], "left with its discussion");
      R.go(NEW());
      flush();
      assert.equal(R.attached(), null, "never on the next discussion");
    });
  }
});

test("a page asked for with its ask is asked for only as the move is taken", async () => {
  const { R, Q } = await at_("#/p/prj_1/t/thr_a");
  let says = false;
  const off = R.beforeLeave(() => says);
  Q.openAskPage("ask_1", "pag_1");
  flush();
  assert.equal(location.hash, "#/p/prj_1/t/thr_a", "held");
  assert.equal(Q.askedPage("ask_1"), null, "a guard's no leaves no page asked for");
  let answer;
  says = new Promise((r) => (answer = r));
  Q.openAskPage("ask_1", "pag_1");
  Q.openAskPage("ask_1", "pag_2");
  flush();
  assert.equal(Q.askedPage("ask_1"), null, "nor one still asked, nor one dropped meanwhile");
  answer(false);
  await new Promise((r) => setTimeout(r, 0));
  flush();
  assert.equal(Q.askedPage("ask_1"), null, "a later no");
  says = Promise.resolve(true);
  Q.openAskPage("ask_1", "pag_3");
  await new Promise((r) => setTimeout(r, 0));
  flush();
  assert.equal(location.hash, H(R, "prj_1", { kind: "needs", ask: "ask_1" }));
  assert.equal(Q.askedPage("ask_1"), "pag_3", "a later yes: the page of the move taken");
  Q.tookAskPage();
  off();
  flush();
  assert.equal(Q.askedPage("ask_1"), null);
});

// The app ships Solid's browser build, whose sets settle later; Node takes its server build, which reads one back at once.
test("the ask a new discussion carries, over Solid's browser build", { skip: process.execArgv.includes("--conditions=browser") && "this run is it" }, () => {
  const env = { ...process.env };
  delete env.NODE_TEST_CONTEXT;
  const run = spawnSync(process.execPath, ["--conditions=browser", "--test", "--test-reporter=tap", "--test-name-pattern=(ask a new discussion carries, read|ask read in full from its new|leaving a new discussion|a Back still landing)", fileURLToPath(import.meta.url)], { env, encoding: "utf8" });
  assert.equal(run.status, 0, run.stdout + run.stderr);
  assert.match(run.stdout, /^# pass 5$/m, run.stdout);
});
