// Views Hardening W1: one `window.pill`, said four ways that must never drift apart. The app's frame (frame.ts) is the
// SDK; the publish smoke check's stub (sidebar_page_smoke.rs `BOOT`) must offer exactly its methods and refuse exactly
// what the app's bridge (bridge.ts) refuses, its forgiving forms included; the guide's TypeScript contract
// (sidebar_pages.rs `GUIDE`) must declare exactly those methods; every bridged call must have its dispatch case; and the
// hub's lint rules (sidebar_page_lint.rs `RULES`) must be the app's (lint.ts `RULE_IDS`), one for one, in order, with
// the same caps; and the `window.pill` both linters hold `kit-api` to (`KIT_API`) must be the frame's own, exactly.
//
// Both the frame and the stub are run here, each in a context of its own, on the same calls: the frame through the real
// bridge to a host that offers everything, the stub on its own. A call one accepts and the other refuses (or a
// subscribe one throws for and the other does not) is drift, and fails here before it can pass a publish's smoke check
// and crash in the app (the `Links` View's `pill.store.subscribe("links_v1")`).

import { test } from "node:test";
import assert from "node:assert/strict";
import vm from "node:vm";
import { readFileSync } from "node:fs";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { load } from "./ts.mjs";
import { Doc, Target, El } from "./sidebar-pages-dom.mjs";
import { FakeChannel, FakePort } from "./sidebar-pages-port.mjs";

const HERE = dirname(fileURLToPath(import.meta.url));
const APP = resolve(HERE, "../src/sidebar-pages");
const HUB = resolve(HERE, "../../../crates/hub/src");
const read = (path) => readFileSync(path, "utf8");

const FRAME_TS = read(resolve(APP, "frame.ts"));
const BRIDGE_TS = read(resolve(APP, "bridge.ts"));
const SMOKE_RS = read(resolve(HUB, "sidebar_page_smoke.rs"));
const PAGES_RS = read(resolve(HUB, "sidebar_pages.rs"));
const PROTO_RS = read(resolve(HUB, "../../proto/src/sidebar_page.rs"));
const LINT_TS = read(resolve(APP, "lint.ts"));
const LINT_RS = read(resolve(HUB, "sidebar_page_lint.rs"));
const VIEW_HOST_TS = read(resolve(APP, "../views/viewHost.ts"));

const { frameScript } = await load("sidebar-pages/frame");
const { Bridge, MAX_FEEDS } = await load("sidebar-pages/bridge");
const { CALLS, CONTRACT_FEEDS_MOST, FEEDS } = await load("sidebar-pages/types");
const { RULE_IDS, KIT_API, KIT_TOKENS, KIT3_CLASSES, KIT3_HELPERS, KIT3_TOKENS, MOST_PER_RULE, MOST_FINDINGS } = await load("sidebar-pages/lint");
const C = await load("sidebar-pages/customize");
const { ICON_NAMES, KIT_ICON_NAMES } = await load("sidebar-pages/icons");
const M = await load("views/model");

/** The text between `open` and the first `close` after it, said exactly once in `src`. */
function between(src, open, close, what) {
  assert.equal(src.split(open).length - 1, 1, `${what}: ${open} once`);
  const from = src.indexOf(open) + open.length;
  const to = src.indexOf(close, from);
  assert.ok(to > from, `${what}: ${close} after ${open}`);
  return src.slice(from, to);
}

/** The collections `pill.data` reads (`viewHost.ts` `COLLECTIONS`; the hub's `ALLOWED_RECORD_COLLECTIONS`, held to it). */
const COLLECTIONS = JSON.parse(between(VIEW_HOST_TS, "export const COLLECTIONS: readonly string[] = ", ";", "viewHost.ts COLLECTIONS"));
/** The code the app host refuses a query with (`viewHost.ts` `QueryRefused`), read from it: never said again here. */
const REFUSED = between(VIEW_HOST_TS, 'class QueryRefused extends Error {\n  readonly code = "', '"', "viewHost.ts QueryRefused");
/** The app host's refusal of any other (`viewHost.ts` `rows`), or null. */
const unread = (collection) => (COLLECTIONS.includes(collection) ? null : Object.assign(new Error(`pill.data reads ${COLLECTIONS.join(", ")}`), { code: REFUSED }));

/** The smoke stub's source, as the hub writes it into a check's frame for a page that needs `kit` (`boot`). */
const bootOf = (kit) =>
  between(SMOKE_RS, 'const BOOT: &str = r#"', '"#;', "the smoke stub")
    .replace("%HELLO%", "ab".repeat(16))
    .replace("%KIT%", String(kit))
    .replace("%ICONS%", String(ICON_NAMES.length))
    .replace("%COLLECTIONS%", JSON.stringify(COLLECTIONS));

/** A port that delivers each message as its own task, as a browser does: what one starts on microtasks is done before the next. */
class TaskPort extends FakePort {
  postMessage(m) {
    if (this.closed) return;
    const data = structuredClone(m);
    this.sent.push(data);
    const to = this.other;
    setImmediate(() => {
      if (to && !to.closed && !this.closed) to.onmessage?.({ data });
    });
  }
}

class TaskChannel extends FakeChannel {
  constructor() {
    super();
    this.port1 = new TaskPort();
    this.port2 = new TaskPort();
    this.port1.other = this.port2;
    this.port2.other = this.port1;
  }
}

/** A frame's world: its window (the global), its document, its parent (the app) that records what it is told. */
function world() {
  const doc = new Doc();
  const script = doc.createElement("script");
  doc.documentElement.append(script);
  doc.currentScript = script;
  const posts = [];
  const events = new Target();
  const defined = new Map();
  const con = { error: () => {}, warn: () => {}, log: () => {} };
  const g = {
    document: doc,
    parent: { postMessage: (m, o, transfer) => posts.push({ m: structuredClone(m), transfer }) },
    console: con,
    scrollY: 0,
    innerWidth: 390,
    innerHeight: 800,
    scrollTo: () => {},
    requestAnimationFrame: (f) => (setTimeout(f, 0), 1),
    CSS: { escape: (s) => s },
    Element: El,
    HTMLElement: class {},
    customElements: { get: (n) => defined.get(n), define: (n, c) => defined.set(n, c) },
    MessageChannel: TaskChannel,
    MessagePort: TaskPort,
    addEventListener: (t, f, o) => events.addEventListener(t, f, o),
    removeEventListener: (t, f) => events.removeEventListener(t, f),
    dispatchEvent: (e) => events.dispatchEvent(e),
    setTimeout,
    clearTimeout,
    DOMException,
    URL,
    structuredClone,
    Event,
  };
  const ctx = vm.createContext(g);
  vm.runInContext("window = globalThis;", ctx);
  return { ctx, posts };
}

/** Every key of `window.pill`, nested, as `a.b`: `fn` for a method, `value` for anything else. */
function shape(obj, at = "", out = new Map()) {
  for (const k of Object.keys(obj)) {
    const v = obj[k];
    const path = at ? `${at}.${k}` : k;
    if (typeof v === "function") out.set(path, "fn");
    else if (v && typeof v === "object" && !Array.isArray(v)) shape(v, path, out);
    else out.set(path, "value");
  }
  return out;
}

const sorted = (m) => [...m.entries()].map(([k, v]) => `${k}:${v}`).sort();

/** The app's frame, joined by the real bridge to a host that offers every call and feed. */
function appPill(extraHost = {}) {
  const w = world();
  vm.runInContext(frameScript({ token: "cd".repeat(16), kit: 1, mode: "dark", frame: "phone", pointer: "coarse", scrollY: 0 }), w.ctx);
  const pill = vm.runInContext("window.pill", w.ctx);
  const feeds = {};
  const answer = (v) => () => v;
  const follow = (name) => (...a) => {
    feeds[name] = a.find((x) => typeof x === "function");
    return () => {};
  };
  const host = {
    call: answer(null),
    // As `viewHost.ts` reads them: its collections alone. A feed of another ends as its first read is refused.
    data: {
      list: (c) => {
        const no = unread(c);
        if (no) throw no;
        return [];
      },
      subscribe: (c, q, emit, fail) => {
        const no = unread(c);
        if (!no) return follow("data")(c, q, emit, fail);
        // On microtasks, as `follow`'s first read fails there: before the page's next message is taken.
        let gone = false;
        void (async () => {
          throw no;
        })().catch((e) => gone || fail(e));
        return () => {
          gone = true;
        };
      },
    },
    files: { list: answer([]), read: answer(null), pick: answer([]) },
    actions: { cached: (name) => ({ name, state: "never-ran" }), run: (name) => ({ name, state: "never-ran" }), subscribe: follow("actions") },
    store: { get: (key) => ({ key, value: null, entry_rev: 0 }), set: (key) => ({ key, entry_rev: 1 }), delete: answer(null), subscribe: follow("store") },
    auth: { status: answer({ connected: false }), connect: answer({ connected: false }), disconnect: answer({ connected: false }), subscribe: follow("auth") },
    contract: { call: answer({ ok: true, data: [], rev: null }), subscribe: follow("contract") },
    export: { csv: answer(null) },
    clipboard: { write: () => true },
    route: { get: answer({}), set: answer(null), subscribe: follow("route") },
    open: answer(null),
    menu: answer(null),
    confirm: answer(false),
    select: answer(null),
    toast: answer(null),
    badge: { set: answer(null), clear: answer(null) },
    discuss: answer(null),
    ...extraHost,
  };
  const source = {};
  const bridge = new Bridge({ token: "cd".repeat(16), source: () => source, host, coalesceMs: 1 });
  const hello = w.posts[0];
  assert.equal(bridge.handle({ source, data: hello.m, ports: hello.transfer }), true, "the frame's hello is taken");
  return { pill, bridge, host, feeds };
}

/** The smoke check's stub, on its own, for a page that needs `kit`. */
function smokePill(kit = 3) {
  const w = world();
  vm.runInContext(bootOf(kit), w.ctx);
  assert.equal(w.posts.length, 1, "the stub says one hello");
  // `said`: what it told the check of errors, as the driver hears them.
  return { pill: vm.runInContext("window.pill", w.ctx), said: () => w.posts[0].transfer[0].other.sent.filter((m) => m.t === "error") };
}

const settle = (ms) => new Promise((r) => setTimeout(r, ms));

/** How a call came out: `ok` (answered), `reject`, `throw` (at once), or `pending` (no answer in time). */
async function outcome(fn) {
  let r;
  try {
    r = fn();
  } catch (e) {
    return { kind: "throw", why: String(e?.message ?? e) };
  }
  if (!r || typeof r.then !== "function") return { kind: "ok" };
  return Promise.race([r.then(() => ({ kind: "ok" }), (e) => ({ kind: "reject", why: String(e?.message ?? e) })), settle(400).then(() => ({ kind: "pending" }))]);
}

const at = (pill, path) => {
  const parts = path.split(".");
  const name = parts.pop();
  const owner = parts.reduce((o, k) => o[k], pill);
  return (...a) => owner[name](...a);
};

const cb = () => {};

test("parity: the smoke stub's window.pill has exactly the app frame's methods, and the guide's contract declares them", () => {
  const app = shape(appPill().pill);
  const smoke = shape(smokePill().pill);
  assert.deepEqual(sorted(smoke), sorted(app), "the stub offers what the frame offers, no more and no less");
  for (const must of ["store.subscribe", "auth.subscribe", "contract.call", "contract.subscribe", "clipboard.write", "export.csv", "menu", "confirm"]) assert.equal(app.get(must), "fn", must);

  // The guide's `.d.ts`: the `pill` object's members, by name and nesting, as a hub that offers `kit` gives it
  // (`kit_said`: `{{2}}…{{/2}}` is kit 2's alone, `{{3}}…{{/3}}` kit 3's).
  const whole = between(PAGES_RS, "pub const GUIDE: &str = r#\"", '"#;', "the guide");
  const guideOf = (kit) => whole.replace(/\{\{([23])\}\}([\s\S]*?)\{\{\/\1\}\}/g, (_, own, said) => (own === String(kit) ? said : ""));
  const contractOf = (kit) => between(guideOf(kit), "```ts\n", "\n```", `the guide's contract, kit ${kit}`);
  const declaredIn = (dts) => {
    const declared = new Map();
    const stack = [];
    let inside = false;
    for (const line of dts.split("\n")) {
      if (!inside) {
        if (line === "declare const pill: {") inside = true;
        continue;
      }
      const code = line.replace(/\s*\/\/.*$/, "");
      if (/^\s*\};$/.test(code)) {
        if (!stack.length) break;
        stack.pop();
        continue;
      }
      const ns = /^\s*(\w+): \{$/.exec(code);
      if (ns) {
        stack.push(ns[1]);
        continue;
      }
      const method = /^\s*(\w+)\s*[<(]/.exec(code);
      const value = /^\s*readonly (\w+):/.exec(code);
      const name = method?.[1] ?? value?.[1];
      assert.ok(name, `a member the check reads: ${line}`);
      declared.set([...stack, name].join("."), method ? "fn" : "value");
    }
    return declared;
  };
  assert.deepEqual(sorted(declaredIn(contractOf(3))), sorted(app), "kit 3's guide declares every method of window.pill and nothing it lacks");
  // Where the hub offers kit 2, the page it checks is given kit 2's helpers alone (`bootOf(2)`), and the guide says those.
  assert.deepEqual(sorted(declaredIn(contractOf(2))), sorted(shape(smokePill(2).pill)), "kit 2's guide declares what a kit 2 page is given");
  const guide = guideOf(2);
  const dts = contractOf(2);
  // What the guide must say outright (the postmortem's gaps).
  for (const said of ['state: DatasetState', '"fresh" | "stale" | "refreshing" | "failed" | "never-ran"', "dataset?: string; bytes?: number; ms?: number; data?: Json", "entry_rev: number; rev: number", "expectedRev: entry_rev as read", "subscribe(key: string, cb:", "rows: Json[][] | Record<string, Json>[]", "confirmLabel?: string", "{ items: MenuItem[]; anchor?: Json }", "write(text: string): Promise<boolean>"])
    assert.ok(dts.includes(said), said);
  assert.ok(!guide.includes("freshness"), "a dataset's `state`, never `freshness`");
  assert.ok(!/pill\.(menu|confirm|toast|select)\(\)/.test(guide), "no host overlay said with empty parentheses");
});

test("parity: every bridged call and feed of the frame has its dispatch case in the bridge, and nothing else is dispatched", () => {
  const called = new Set([...FRAME_TS.matchAll(/\bcall\("([a-z.]+)"/g)].map((m) => m[1]));
  const followed = new Set([...FRAME_TS.matchAll(/\bfollow\("([a-z]+)"/g)].map((m) => m[1]));
  assert.deepEqual([...called].sort(), [...CALLS].sort(), "the frame makes every call the bridge answers, and only those");
  assert.deepEqual([...followed].sort(), [...FEEDS].sort(), "the frame follows every feed the bridge opens, and only those");
  const route = between(BRIDGE_TS, "function route(", "\n/** Which app feed", "bridge.ts route");
  const feed = between(BRIDGE_TS, "function feed(", "\nexport interface BridgeOpts", "bridge.ts feed");
  for (const c of CALLS) assert.ok(route.includes(`case "${c}":`), `bridge.ts route() answers ${c}`);
  for (const f of FEEDS) assert.ok(feed.includes(`case "${f}":`), `bridge.ts feed() opens ${f}`);
});

test("parity: the hub's lint rules are the app's, one for one and in order, each with its own fix and named in the guide", () => {
  const rust = between(LINT_RS, "pub const RULES: &[&str] = &[", "];", "sidebar_page_lint.rs RULES")
    .split("\n")
    .map((l) => l.trim().replace(/,$/, ""))
    .filter(Boolean)
    .map((l) => JSON.parse(l));
  assert.deepEqual(rust, [...RULE_IDS]);
  assert.ok(rust.includes("clipboard-api"));
  const fixes = between(LINT_RS, "pub fn fix_of(rule: &str, kit: u32) -> &'static str {", "\n}\n", "fix_of");
  const guide = between(PAGES_RS, "## Lint rules (a publish is refused on any)", '"#;', "the guide's rules");
  for (const r of rust) {
    assert.ok(fixes.includes(`"${r}" =>`), `fix_of says how to fix ${r}`);
    assert.ok(guide.includes(r), `the guide names ${r}`);
  }
  // Kit 2's six in order, then a View's settings; the caps the same on both sides: 5 of a rule, 30 in all.
  assert.deepEqual(rust.slice(19), ["kit-api", "undeclared-port", "port-escape", "unlabelled-control", "status-dot", "drag-only", "customize"]);
  assert.equal(rust.length, 26);
  assert.equal(MOST_PER_RULE, 5);
  assert.equal(MOST_FINDINGS, 30);
  assert.match(LINT_RS, /\nconst PER_RULE_MOST: usize = 5;\n/);
  assert.match(LINT_RS, /\nconst TOLD_MOST: usize = 30;\n/);
});

test("parity: an emoji is the same pattern in the hub's lint and the app's", () => {
  const app = between(LINT_TS, "const EMOJI = /", "/u;", "lint.ts EMOJI");
  const hub = between(LINT_RS, 'static EMOJI: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"', '")', "sidebar_page_lint.rs EMOJI");
  assert.equal(hub.replace(/\\u\{([0-9A-F]{4})\}/g, "\\u$1"), app);
});

test("parity: a settings block is held to the same tag and the same limits on both sides", () => {
  const rust = read(resolve(HUB, "sidebar_page_customize.rs"));
  const said = Object.fromEntries([...rust.matchAll(/^pub const (\w+): (?:&str|usize) = (.+);$/gm)].map((m) => [m[1], m[2].startsWith('"') ? JSON.parse(m[2]) : m[2].split(" * ").reduce((n, x) => n * Number(x), 1)]));
  assert.deepEqual(said, { BLOCK_ID: C.BLOCK_ID, BLOCK_OPEN: C.BLOCK_OPEN, BLOCK_CLOSE: C.BLOCK_CLOSE, BLOCK_MOST: C.BLOCK_MOST, CONTROLS_MOST: C.CONTROLS_MOST, LABEL_MOST: C.LABEL_MOST, OPTIONS_MOST: C.OPTIONS_MOST, OPTION_MOST: C.OPTION_MOST, FROM_MOST: C.FROM_MOST });
  assert.deepEqual([C.CONTROLS_MOST, C.BLOCK_MOST, C.LABEL_MOST, C.OPTIONS_MOST], [12, 16384, 40, 24], "the settings contract's");
});

test("parity: kit-api holds a page to exactly the frame's window.pill, the hub's KIT_API and the app's one", () => {
  const body = between(LINT_RS, "pub const KIT_API: &[(&str, &[&str])] = &[", "\n];", "sidebar_page_lint.rs KIT_API");
  const rust = [...body.matchAll(/\("(\w+)", &\[([^\]]*)\]\),/g)].map((m) => [m[1], m[2] ? m[2].split(",").map((x) => JSON.parse(x.trim())) : []]);
  assert.equal(rust.length, body.split("\n").filter((l) => l.trim()).length, "every entry of KIT_API read");
  assert.deepEqual(rust, Object.entries(KIT_API).map(([k, v]) => [k, [...v]]), "the hub's KIT_API is the app's, in order");
  const paths = rust.flatMap(([k, inner]) => (inner.length ? inner.map((m) => `${k}.${m}`) : [k])).sort();
  assert.deepEqual(paths, [...shape(appPill().pill).keys()].sort(), "KIT_API is the frame's window.pill, member for member");
});

/** A list of strings the hub's source keeps under `name`. */
const rustList = (src, name) => [...between(src, `${name}: &[&str] = &[`, "];", name).matchAll(/"([^"]+)"/g)].map((m) => m[1]);

test("parity: kit 3's names are one list on both sides: its helpers, its tokens and its classes", () => {
  assert.deepEqual(rustList(LINT_RS, "const KIT3_HELPERS"), [...KIT3_HELPERS]);
  assert.deepEqual(KIT_API.ui.slice(-KIT3_HELPERS.length), [...KIT3_HELPERS], "last in pill.ui");
  assert.deepEqual(rustList(LINT_RS, "const KIT_TOKENS").map((t) => `--u-${t}`), [...KIT_TOKENS]);
  assert.deepEqual(rustList(LINT_RS, "const KIT3_TOKENS").map((t) => `--u-${t}`), [...KIT3_TOKENS]);
  assert.deepEqual(rustList(LINT_RS, "const KIT3_CLASSES"), [...KIT3_CLASSES]);
});

test("parity: the icons are the hub's two lists: 27 for a View's row and badge, 54 more inside a View alone", () => {
  const row = rustList(PROTO_RS, "const SIDEBAR_PAGE_ICONS");
  const inside = rustList(PROTO_RS, "const SIDEBAR_PAGE_KIT_ICONS");
  assert.deepEqual([row.length, inside.length], [27, 54]);
  assert.deepEqual(row, [...ICON_NAMES]);
  assert.deepEqual([...row, ...inside], [...KIT_ICON_NAMES]);
  assert.deepEqual([...appPill().pill.icons], [...KIT_ICON_NAMES], "pill.icons, in the app");
  assert.deepEqual([...smokePill().pill.icons], [...KIT_ICON_NAMES], "and in the smoke check");
  for (const icon of row) assert.equal(M.badgeOf({ tone: "attention", icon })?.icon, icon, icon);
  for (const icon of inside) assert.equal(M.badgeOf({ tone: "attention", icon }), null, `${icon} is no badge's`);
});

test("parity: the stub and the app hold kit 3's helpers to the same options, in the same words, and say the same short times", () => {
  const { ui } = smokePill().pill;
  const app = appPill().pill.ui;
  const needs = { groupedList: "groups", tabs: "tabs", checksLedger: "checks", patchViewer: "files", agentActivity: null, splitButton: null };
  assert.deepEqual([...Object.keys(needs), "ago"].sort(), [...KIT3_HELPERS].sort());
  for (const [name, list] of Object.entries(needs)) {
    const good = { label: "Work", ...(list ? { [list]: [] } : {}) };
    const said = `pill.ui: ${name}(element, { label${list ? `, ${list}` : ""} })`;
    const handle = ui[name]({}, good);
    for (const m of ["update", "focus", "destroy", ...(name === "patchViewer" ? ["goTo"] : [])]) assert.equal(typeof handle[m], "function", `${name}.${m}`);
    for (const bad of [[], [{}], [null, good], [{}, { ...good, label: "" }], ...(list ? [[{}, { label: "Work" }]] : [])]) for (const [who, at] of [["stub", ui], ["app", app]]) assert.throws(() => at[name](...bad), (e) => e.message === said, `${who} ${name}: ${said}`);
  }
  const now = 1_900_000_000_000;
  for (const at of [ui, app]) {
    const ago = (s) => at.ago(now - s * 1000, now);
    assert.deepEqual([0, 59, 60, 1500, 3600, 86_399, 86_400, 604_800, 31_536_000].map(ago), ["now", "now", "1m", "25m", "1h", "23h", "1d", "1w", "1y"]);
    assert.deepEqual([ago(-60), at.ago(new Date(now - 120_000).toISOString(), now), at.ago("soon", now)], ["now", "2m", "–"]);
    for (const bad of [NaN, Infinity, -Infinity, "2026-01-01", null, new Date(now)]) assert.equal(at.ago(now, bad), "–", `now: ${String(bad)}`);
    assert.equal(at.ago(Date.now() - 1000), "now", "now, when none is said");
  }
});

test("parity: a page that needs kit 2 is checked with kit 2's names alone, as an older app has them", () => {
  const { pill } = smokePill(2);
  assert.equal(pill.kit, 2);
  assert.deepEqual([...pill.icons], [...ICON_NAMES]);
  assert.deepEqual(Object.keys(pill.ui), KIT_API.ui.filter((name) => !KIT3_HELPERS.includes(name)));
  assert.equal(smokePill(3).pill.kit, 3);
  assert.deepEqual(Object.keys(smokePill(3).pill.ui), [...KIT_API.ui]);
});

// The same calls, on the app and on the stub: `ok` (answered), `reject` or `throw`, as the app does it.
const CASES = [
  // Feeds: a callback, or `frame.ts`'s TypeError at once.
  ["store.subscribe", [cb], "ok"],
  ["store.subscribe", [cb, { scope: "member" }], "ok"],
  ["store.subscribe", ["links_v1", cb], "ok"],
  ["store.subscribe", ["links_v1", cb, { scope: "member" }], "ok"],
  ["store.subscribe", ["links_v1"], "throw"],
  ["store.subscribe", [], "throw"],
  ["store.subscribe", ["", cb], "throw"],
  ["store.subscribe", [{ scope: "member" }], "throw"],
  ["data.subscribe", ["items", {}, cb], "ok"],
  ["data.subscribe", ["items", cb], "ok"],
  ["data.subscribe", ["items", null, cb], "ok"],
  ["data.subscribe", ["items", {}], "throw"],
  ["data.subscribe", ["items"], "throw"],
  ["actions.subscribe", ["prices", cb], "ok"],
  ["actions.subscribe", ["prices"], "throw"],
  ["route.subscribe", [cb], "ok"],
  ["route.subscribe", [], "throw"],
  ["auth.subscribe", ["github", cb], "ok"],
  ["auth.subscribe", ["github", { scope: "page" }, cb], "ok"],
  ["auth.subscribe", ["github", { scope: "page" }], "throw"],
  ["contract.subscribe", ["tasks", cb], "ok"],
  ["contract.subscribe", ["tasks"], "throw"],
  // Calls: answered, or refused as the bridge refuses them.
  ["call", ["thread.list", {}], "ok"],
  ["call", ["thread.list", null], "ok"],
  ["call", ["Thread"], "reject"],
  ["call", ["thread.list", 5], "reject"],
  ["data.list", ["items", { limit: 20 }], "ok"],
  ["data.list", ["items", { limit: 0 }], "reject"],
  ["data.list", ["items", { bogus: 1 }], "reject"],
  ["data.list", ["items", { fields: ["id", "body"] }], "ok"],
  ["data.list", ["items", { fields: [] }], "reject"],
  ["data.list", ["items", { fields: "id" }], "reject"],
  ["data.list", ["items", { fields: ["id", ""] }], "reject"],
  ["data.list", ["items", { fields: [" id"] }], "reject"],
  ["data.list", ["items", { fields: Array.from({ length: 64 }, (_, i) => `k${i}`) }], "ok"],
  ["data.list", ["items", { fields: Array.from({ length: 65 }, (_, i) => `k${i}`) }], "reject"],
  ["data.list", ["", {}], "reject"],
  ["data.list", ["tasks", {}], "reject"],
  ["data.list", ["channels"], "reject"],
  ["files.list", ["node_1", "/srv"], "ok"],
  ["files.list", ["node_1"], "reject"],
  ["files.read", ["node_1", "/srv/a"], "ok"],
  ["files.read", [5, "/srv/a"], "reject"],
  ["files.pick", [], "ok"],
  ["files.pick", [{ accept: ["text/csv"], multiple: true }], "ok"],
  ["files.pick", [{ accept: "text/csv" }], "reject"],
  ["actions.cached", ["prices"], "ok"],
  ["actions.cached", [""], "reject"],
  ["actions.run", ["prices", { force: true }], "ok"],
  ["actions.run", ["prices", 5], "reject"],
  ["store.get", ["k"], "ok"],
  ["store.get", ["k", { scope: "member" }], "ok"],
  ["store.get", ["k", null], "reject"],
  ["store.get", ["k", { scope: "all" }], "reject"],
  ["store.get", ["k", { scop: "member" }], "reject"],
  ["store.get", [""], "reject"],
  ["store.set", ["k", { a: 1 }], "ok"],
  ["store.set", ["k", 1, { expectedRev: 0 }], "ok"],
  ["store.set", ["k", 1, null], "ok"],
  ["store.set", ["k", 1, { expectedRev: -1 }], "reject"],
  ["store.set", ["k", 1, { expectedRev: "3" }], "reject"],
  ["store.set", ["k", 1, { rev: 3 }], "reject"],
  ["store.set", [5, 1], "reject"],
  ["store.delete", ["k"], "ok"],
  ["store.delete", ["k", { scope: "page" }], "ok"],
  ["store.delete", ["k", 3], "reject"],
  ["auth.status", ["github"], "ok"],
  ["auth.status", ["github", { scope: "workspace" }], "ok"],
  ["auth.status", ["GitHub"], "reject"],
  ["auth.status", ["github", { scope: "everyone" }], "reject"],
  ["auth.connect", ["github", { kind: "oauth" }], "ok"],
  ["auth.connect", ["github", { kind: "oauth", loginUrl: "https://github.com/settings/tokens", label: "GitHub" }], "ok"],
  ["auth.connect", ["github"], "reject"],
  ["auth.connect", ["github", { kind: "password" }], "reject"],
  ["auth.connect", ["github", { kind: "oauth", loginUrl: "http://github.com/login" }], "reject"],
  ["auth.connect", ["github", { kind: "oauth", extra: 1 }], "reject"],
  ["auth.disconnect", ["github"], "ok"],
  ["auth.disconnect", ["github", null], "reject"],
  ["contract.call", ["tasks", "list"], "ok"],
  ["contract.call", ["Bad Slot", "list"], "ok"],
  ["contract.call", ["tasks", "set_state", { id: "a" }, { key: "k1", expectedRev: "r1" }], "ok"],
  ["export.csv", [{ filename: "ledger.csv", rows: [["a", 1]] }], "ok"],
  ["export.csv", [{ filename: "ledger.csv", rows: [] }], "ok"],
  ["export.csv", [{ filename: "ledger.csv", rows: [{ a: 1 }, { b: 2 }] }], "ok"],
  ["export.csv", [{ filename: "ledger.csv", rows: [{}] }], "reject"],
  ["export.csv", [{ filename: "ledger.csv", rows: [{ a: 1 }, ["x"]] }], "reject"],
  ["export.csv", [{ filename: "ledger.csv", rows: "a,b" }], "reject"],
  ["export.csv", [{ filename: "ledger.csv", rows: [[1]], extra: true }], "reject"],
  ["export.csv", [{ rows: [[1]] }], "reject"],
  ["export.csv", [], "reject"],
  ["clipboard.write", ["https://example.invalid/a"], "ok"],
  ["clipboard.write", ["é".repeat(131072)], "ok"],
  ["clipboard.write", [""], "reject"],
  ["clipboard.write", [5], "reject"],
  ["clipboard.write", ["x".repeat(262145)], "reject"],
  ["clipboard.write", ["é".repeat(131073)], "reject"],
  ["route.get", [], "ok"],
  ["route.set", [{ tab: "done", page: 2, open: true }], "ok"],
  ["route.set", [{ "a b": 1 }], "reject"],
  ["route.set", [{ a: null }], "reject"],
  ["route.set", ["tab=done"], "reject"],
  ["route.set", [Object.fromEntries(Array.from({ length: 33 }, (_, i) => [`k${i}`, "v"]))], "reject"],
  ["open", [{ kind: "thread", id: "thr_1" }], "ok"],
  ["open", ["thr_1"], "reject"],
  ["open", [{ kind: "thread" }], "reject"],
  // A web page: its address is looked at first, then whether a press is behind it (none is, as a View starts).
  ["open", [{ kind: "url", id: "https://github.com/pill-tech/pill/pull/1?tab=files#diff" }], "reject"],
  ["open", [{ kind: "url", id: "https://gіthub.com/" }], "reject"],
  ...["http://github.com", "javascript:alert(1)", "https://a:b@github.com", "https://@github.com", " https://github.com", "https://github.com/\u202e", "https:\\\\github.com", "https:///github.com", "https://[::1", `https://e.com/${"a".repeat(1987)}`, `https://e.com/${"é".repeat(1000)}`, 5, ""].map((id) => ["open", [{ kind: "url", id }], "reject"]),
  ["open", [{ kind: "thread", id: "x".repeat(201) }], "reject"],
  ["menu", [[{ id: "a", label: "Archive", danger: true }]], "ok"],
  ["menu", [{ items: [{ id: "a", label: "Archive" }], anchor: { x: 1, y: 2 } }], "ok"],
  ["menu", [{ items: [{ id: "a", label: "Archive" }] }], "ok"],
  ["menu", [[]], "reject"],
  ["menu", [{ items: [] }], "reject"],
  ["menu", [{ items: [{ id: "a", label: "A" }], at: 1 }], "reject"],
  ["menu", [[{ id: "a" }]], "reject"],
  ["menu", ["Archive"], "reject"],
  // Kit 3's: rules between groups, under the button pressed.
  ["menu", [[{ id: "a", label: "Archive" }, "-", { id: "b", label: "Delete", danger: true, hint: "For good" }]], "ok"],
  ["menu", [{ items: [{ id: "a", label: "Archive", checked: true }, "-", { id: "b", label: "Delete" }], anchor: { x: 1, y: 2, w: 3, h: 4 } }], "ok"],
  ["menu", [["-", "-"]], "reject"],
  ["menu", [[{ id: "a", label: "Archive" }, "--"]], "reject"],
  ["menu", [Array.from({ length: 41 }, (_, i) => ({ id: `i${i}`, label: "x" }))], "reject"],
  ["confirm", [{ title: "Delete row?" }], "ok"],
  ["confirm", [{ title: "Delete row?", confirmLabel: "Delete", danger: true }], "ok"],
  ["confirm", [{ title: "Delete row?", confirm: "Delete", confirmLabel: "" }], "ok"],
  ["confirm", [{ title: "Delete row?", confirmLabel: "" }], "reject"],
  ["confirm", [{ body: "no title" }], "reject"],
  ["confirm", ["Delete row?"], "reject"],
  ["select", [{ options: [{ id: "x", label: "X" }], title: "Pick", multiple: true }], "ok"],
  ["select", [{ options: [] }], "reject"],
  ["select", [{ options: [{ id: "x" }] }], "reject"],
  ["badge.set", [{ count: 4 }], "ok"],
  ["badge.set", [{ count: 0 }], "ok"],
  ["badge.set", [{ count: 999999, tone: "neutral", label: "Open findings" }], "ok"],
  ["badge.set", [{ icon: "inbox", tone: "attention" }], "ok"],
  ["badge.set", [{}], "ok"],
  ["badge.set", [], "reject"],
  ["badge.set", [4], "reject"],
  ["badge.set", [{ count: -1 }], "reject"],
  ["badge.set", [{ count: 1.5 }], "reject"],
  ["badge.set", [{ count: "4" }], "reject"],
  ["badge.set", [{ count: 1000000 }], "reject"],
  ["badge.set", [{ count: 1, tone: "danger" }], "reject"],
  ["badge.set", [{ count: 1, tone: "neutral", icon: "inbox" }], "reject"],
  ["badge.set", [{ count: 1, icon: "" }], "reject"],
  // One the kit draws inside a View alone, and one nobody has.
  ["badge.set", [{ count: 1, icon: "check-circle" }], "reject"],
  ["badge.set", [{ icon: "rocket", tone: "attention" }], "reject"],
  ["badge.set", [{ count: 1, label: "x".repeat(81) }], "reject"],
  ["badge.set", [{ count: 1, page: "spg_other" }], "reject"],
  ["badge.clear", [], "ok"],
  ["discuss", [{ title: "FND-014" }], "ok"],
  ["discuss", [{ title: "FND-014", subject: "OpenSSL", kind: "Finding", facts: [["Severity", "Critical"]], instruction: "Decide.", prompt: "More?", context: "rcpt" }], "ok"],
  ["discuss", ["FND-014"], "reject"],
  ["discuss", [{}], "reject"],
  ["discuss", [{ title: "x", project: "prj_1" }], "reject"],
  ["discuss", [{ title: "x".repeat(121) }], "reject"],
  ["discuss", [{ title: "x", facts: [["a"]] }], "reject"],
  ["discuss", [{ title: "x", facts: Array.from({ length: 13 }, () => ["a", "b"]) }], "reject"],
  ["discuss", [{ title: "x", context: "c".repeat(8001) }], "reject"],
  ["toast", ["Saved"], "ok"],
  ["toast", ["Saved", { label: "Undo" }], "ok"],
  ["toast", [42], "ok"],
  ["toast", [""], "reject"],
  ["toast", ["Saved", {}], "reject"],
  ["toast", ["Saved", "Undo"], "reject"],
  // What the frame's port cannot clone (Review 1 P2-2): refused before anything is checked, in the frame's words.
  ["menu", [[{ id: "a", label: "Archive", onSelect() {} }]], "reject"],
  ["store.set", ["state", { open: true, onChange: () => {} }], "reject"],
  ["export.csv", [{ filename: "ledger.csv", rows: [["a", () => 1]] }], "reject"],
  ["toast", ["Saved", { label: "Undo", run() {} }], "reject"],
  ["call", ["thread.list", { project: Symbol("p") }], "reject"],
  ["contract.call", ["tasks", "list", { filter: () => true }], "ok"],
  // Only what the frame forwards is looked at (Review 2): a trailing callback it drops is never cloned.
  ["menu", [[{ id: "a", label: "Archive" }], cb], "ok"],
  ["confirm", [{ title: "Delete row?" }, cb], "ok"],
  ["call", ["thread.list", {}, cb], "ok"],
  ["store.get", ["k", { scope: "member" }, cb], "ok"],
  ["store.set", ["k", 1, {}, cb], "ok"],
  ["clipboard.write", ["https://example.invalid/a", cb], "ok"],
  ["toast", ["Saved", { label: "Undo" }, cb], "ok"],
  // A feed's arguments the port cannot clone throw at once, as `frame.ts`'s `send` does (Review 2).
  ["data.subscribe", ["items", { filter: (r) => r.open }, cb], "throw"],
  ["store.subscribe", ["links_v1", cb, { scope: () => "member" }], "throw"],
  ["auth.subscribe", ["github", { scope: () => "page" }, cb], "throw"],
];

test("parity: the smoke stub accepts and refuses exactly what the app's frame and bridge do", async () => {
  const app = appPill();
  const smoke = smokePill();
  const drift = [];
  for (const [path, args, want] of CASES) {
    const a = await outcome(() => at(app.pill, path)(...args));
    const s = await outcome(() => at(smoke.pill, path)(...args));
    const said = `${path}(${JSON.stringify(args).slice(0, 80)})`;
    if (a.kind !== want) drift.push(`${said}: the app ${a.kind}s (${a.why ?? ""}), the case wants ${want}`);
    if (s.kind !== a.kind) drift.push(`${said}: the app ${a.kind}s (${a.why ?? ""}), the smoke stub ${s.kind}s (${s.why ?? ""})`);
    // A refusal is told the same way on both: the bridge's `pill.<call>: expected …`, or the frame's TypeError.
    if (a.kind === "reject" && s.kind === "reject") assert.equal(s.why, a.why, said);
    if (a.kind === "throw" && s.kind === "throw") assert.equal(s.why, a.why, said);
  }
  assert.deepEqual(drift, []);
  // The refusal says what the frame says, and a contract call is answered `invalid` on both.
  const why = await outcome(() => smoke.pill.menu([{ id: "a", label: "Archive", onSelect() {} }]));
  assert.match(why.why, /^pill: menu takes plain data \(DataCloneError: /);
  for (const pill of [app.pill, smoke.pill]) assert.deepEqual({ ...(await pill.contract.call("tasks", "list", { filter: () => true })) }, { ok: false, code: "invalid" });
  // Every call and feed is tried, both ways.
  const tried = new Set(CASES.map(([p]) => p));
  for (const c of CALLS) assert.ok(tried.has(c), `a case for ${c}`);
  for (const f of FEEDS) assert.ok(tried.has(`${f}.subscribe`), `a case for ${f}.subscribe`);
  for (const [p] of CASES.filter(([, , w]) => w !== "ok")) assert.ok(tried.has(p));
});

test("the smoke stub takes a menu's rules from a View of kit 3 alone, and never a menu of rules", async () => {
  const [a, b] = [{ id: "a", label: "Archive", checked: true }, { id: "b", label: "Delete", danger: true, hint: "Cannot be undone" }];
  const said = async (kit, menu) => {
    const { kind, why } = await outcome(() => smokePill(kit).pill.menu(menu));
    return why ? `${kind}: ${why}` : kind;
  };
  for (const menu of [[a, "-", b], { items: [a, "-", b], anchor: { x: 1, y: 2, w: 3, h: 4 } }, ["-", a, "-", "-", b, "-"]]) {
    assert.equal(await said(3, menu), "ok", JSON.stringify(menu));
    // An app from before kit 3 takes no such item, so a View stamped 2 is held to what it takes.
    assert.equal(await said(2, menu), "reject: pill.menu: expected menu items as { id, label }", JSON.stringify(menu));
  }
  assert.equal(await said(3, ["-", "-"]), "reject: pill.menu: expected a menu with an item to choose");
  assert.equal(await said(3, [a, "--", b]), "reject: pill.menu: expected menu items as { id, label }");
  assert.equal(await said(3, [a, "-", { id: "b" }]), "reject: pill.menu: expected a menu item label");
});

test("parity: a menu's anchor may be an element, whose box is sent for it; from a View of kit 3 alone, and nowhere else in a call", async () => {
  const items = [{ id: "a", label: "Archive" }];
  const element = (w, h) => Object.assign(new El(new Doc(), "button"), { onclick() {}, box: { left: 10, top: 20, width: w, height: h } });
  const own = El.prototype.getBoundingClientRect;
  El.prototype.getBoundingClientRect = function () {
    return this.box;
  };
  try {
    const got = [];
    const app = appPill({ menu: (...a) => (got.push(a), null) }).pill;
    for (const [what, menu, sent] of [
      ["the button pressed", { items, anchor: element(30, 40) }, [items, { x: 10, y: 20, w: 30, h: 40 }]],
      ["one not drawn", { items, anchor: element(0, 0) }, [items]],
    ]) {
      assert.deepEqual([await outcome(() => app.menu(menu)), await outcome(() => smokePill(3).pill.menu(menu))], [{ kind: "ok" }, { kind: "ok" }], what);
      assert.deepEqual(got.pop(), sent, what);
      // An app from before kit 3 cannot send one, so a View stamped 2 is refused it here.
      assert.match((await outcome(() => smokePill(2).pill.menu(menu))).why, /^pill: menu takes plain data \(/, what);
    }
    // Refused alike: what else it is given is still looked at, and an element anywhere else cannot be sent.
    for (const menu of [{ items: [], anchor: element(1, 1) }, { items, anchor: element(1, 1), at: 1 }, { anchor: element(1, 1) }, { items, anchor: { of: element(1, 1) } }, { items: [{ ...items[0], el: element(1, 1) }] }]) {
      const [a, s] = [await outcome(() => app.menu(menu)), await outcome(() => smokePill(3).pill.menu(menu))];
      assert.equal(a.kind, "reject", Object.keys(menu).join());
      assert.deepEqual(s, a);
    }
    assert.deepEqual(got, []);
  } finally {
    if (own) El.prototype.getBoundingClientRect = own;
    else delete El.prototype.getBoundingClientRect;
  }
});

test("parity: a data feed the app refuses is told to its callback the same way by the smoke stub, and a stopped one is not", async () => {
  const app = appPill();
  const smoke = smokePill();
  const FEED_CASES = [
    [["tasks", {}], [{ error: { code: "bad_args", message: `pill.data reads ${COLLECTIONS.join(", ")}` } }]],
    [["channels", (r) => r], null],
    [["items", { limit: 0 }], [{ error: { code: "bad_args", message: "pill.data.subscribe: expected `limit` from 1 to 10000" } }]],
    [["", {}], [{ error: { code: "bad_args", message: "pill.data.subscribe: expected a collection name" } }]],
    [["items", {}], []],
    [["items"], []],
  ];
  for (const [args, want] of FEED_CASES) {
    const heard = { app: [], smoke: [] };
    for (const [side, pill] of [["app", app.pill], ["smoke", smoke.pill]]) {
      const push = (v) => heard[side].push(JSON.parse(JSON.stringify(v)));
      // `subscribe(collection, cb)` when the second is a callback.
      if (typeof args[1] === "function") pill.data.subscribe(args[0], push);
      else pill.data.subscribe(args[0], args[1], push);
    }
    await settle(60);
    const said = `data.subscribe(${JSON.stringify(args)})`;
    assert.deepEqual(heard.smoke, heard.app, said);
    if (want) assert.deepEqual(heard.app, want, said);
    else assert.equal(heard.app.length, 1, said);
  }
  // A malformed query is wrong in every app, so the check is told of it too (and the publish refused); a collection the
  // host does not read is refused by the same code, and is not.
  assert.deepEqual(smoke.said().map((m) => [m.kind, m.message]), [
    ["rejection", "Error: pill.data.subscribe: expected `limit` from 1 to 10000"],
    ["rejection", "Error: pill.data.subscribe: expected a collection name"],
  ]);
  // Stopped before the refusal arrives: never heard, on either.
  const late = { app: 0, smoke: 0 };
  for (const [side, pill] of [["app", app.pill], ["smoke", smoke.pill]]) pill.data.subscribe("tasks", {}, () => late[side]++)();
  await settle(60);
  assert.deepEqual(late, { app: 0, smoke: 0 });
  // A list of another collection rejects with the host's words, on both.
  for (const pill of [app.pill, smoke.pill]) await assert.rejects(pill.data.list("tasks"), { message: `pill.data reads ${COLLECTIONS.join(", ")}`, code: "bad_args" });
});

test("parity: a feed of any kind with malformed arguments is told to its callback as the app tells it, and fails the check", async () => {
  const app = appPill();
  const smoke = smokePill();
  const error = (message) => [{ error: { code: "bad_args", message } }];
  const SCOPE = '`scope` as "page" or ';
  // Each with `cb` where its callback goes.
  const SHAPED_FEEDS = [
    ["actions", ["", cb], error("pill.actions.subscribe: expected an action name")],
    ["actions", ["x".repeat(129), cb], error("pill.actions.subscribe: expected an action name")],
    ["actions", [undefined, cb], error("pill.actions.subscribe: expected an action name")],
    ["store", [cb, { scope: "everyone" }], error(`pill.store.subscribe: expected ${SCOPE}"member"`)],
    ["store", ["links_v1", cb, { scope: "workspace" }], error(`pill.store.subscribe: expected ${SCOPE}"member"`)],
    ["store", ["links_v1", cb, { key: "a" }], error("pill.store.subscribe: expected options with only `scope` (not `key`)")],
    ["store", [cb, null], error("pill.store.subscribe: expected an object")],
    ["store", [cb, "member"], error("pill.store.subscribe: expected an object")],
    ["auth", ["Git Hub", cb], error("pill.auth.subscribe: expected a provider (1 to 64 of a-z, 0-9, `_` and `-`)")],
    ["auth", [undefined, {}, cb], error("pill.auth.subscribe: expected a provider (1 to 64 of a-z, 0-9, `_` and `-`)")],
    ["auth", ["github", { scope: "member" }, cb], error(`pill.auth.subscribe: expected ${SCOPE}"workspace"`)],
    ["auth", ["github", { kind: "oauth" }, cb], error("pill.auth.subscribe: expected options with only `scope` (not `kind`)")],
    ["auth", ["github", null, cb], error("pill.auth.subscribe: expected an object")],
    // The frame hands a contract's listener `{ seq, kind }` alone: a refusal is a reset.
    ["contract", ["Tasks", cb], [{ seq: 0, kind: "reset" }]],
    ["contract", [undefined, cb], [{ seq: 0, kind: "reset" }]],
    // Well formed: nothing is told.
    ["actions", ["prices", cb], []],
    ["store", [cb], []],
    ["store", ["links_v1", cb, { scope: "member" }], []],
    ["auth", ["github", cb], []],
    ["auth", ["github", { scope: "workspace" }, cb], []],
    ["contract", ["tasks", cb], []],
    ["route", [cb], []],
  ];
  for (const [feed, args, want] of SHAPED_FEEDS) {
    const said = `${feed}.subscribe(${JSON.stringify(args)})`;
    const heard = { app: [], smoke: [] };
    const stopped = { app: 0, smoke: 0 };
    const told = smoke.said().length;
    for (const [side, pill] of [["app", app.pill], ["smoke", smoke.pill]]) {
      pill[feed].subscribe(...args.map((a) => (a === cb ? (v) => heard[side].push(JSON.parse(JSON.stringify(v))) : a)));
      // Stopped before its refusal arrives: never heard.
      pill[feed].subscribe(...args.map((a) => (a === cb ? () => stopped[side]++ : a)))();
    }
    await settle(30);
    assert.deepEqual(heard, { app: want, smoke: want }, said);
    assert.deepEqual(stopped, { app: 0, smoke: 0 }, said);
    // Wrong in every app, so the check is told of each, by its message; one it takes says nothing.
    const why = smoke.said().slice(told).map((m) => `${m.kind}: ${m.message}`);
    const message = feed === "contract" ? "pill.contract.subscribe: expected a slot's name" : want[0]?.error.message;
    assert.deepEqual(why, want.length ? Array(2).fill(`rejection: Error: ${message}`) : [], said);
  }
});

test("parity: a page holds as many feeds in the smoke stub as in the app, and one past them is told the same way", async () => {
  const numbers = /var MAX_FEEDS=(\d+),CONTRACT_FEEDS_MOST=(\d+),/.exec(bootOf(3));
  assert.deepEqual(numbers?.slice(1).map(Number), [MAX_FEEDS, CONTRACT_FEEDS_MOST]);
  const tooMany = [{ error: { code: "too_many_feeds", message: `a page holds at most ${MAX_FEEDS} subscriptions` } }];
  const reset = [{ seq: 0, kind: "reset" }];
  const sides = { app: appPill(), smoke: smokePill() };
  /** Subscribes on both: what each hears, and its stop. */
  const open = (feed, ...args) => {
    const heard = { app: [], smoke: [] };
    const stops = Object.keys(heard).map((side) => sides[side].pill[feed].subscribe(...args.map((a) => (a === cb ? (v) => heard[side].push(JSON.parse(JSON.stringify(v))) : a))));
    return { heard, stop: () => stops.forEach((s) => s()) };
  };
  const hears = async (feed, want, said) => {
    await settle(40);
    assert.deepEqual(feed.heard, { app: want, smoke: want }, said);
  };
  const told = (from) => sides.smoke.said().slice(from).map((m) => `${m.kind}: ${m.message}`);

  // Contract slots first: eight, and the ninth is refused though the page has room for other feeds.
  const slots = Array.from({ length: CONTRACT_FEEDS_MOST }, () => open("contract", "tasks", cb));
  await hears(open("contract", "tasks", cb), reset, "a contract feed too many");
  for (const s of slots) assert.deepEqual(s.heard, { app: [], smoke: [] });
  assert.deepEqual(told(0), [`rejection: Error: a page follows at most ${CONTRACT_FEEDS_MOST} contract slots`]);
  // One let go of makes room for one, however often it is stopped.
  slots[0].stop();
  slots[0].stop();
  slots[0] = open("contract", "tasks", cb);
  await hears(slots[0], [], "a contract feed in a stopped one's place");
  await hears(open("contract", "tasks", cb), reset, "and no more");

  // The rest of the page's: a malformed one holds no place, nor does one of a collection the host does not read.
  await hears(open("actions", "", cb), [{ error: { code: "bad_args", message: "pill.actions.subscribe: expected an action name" } }], "malformed, with room");
  await hears(open("data", "tasks", {}, cb), [{ error: { code: "bad_args", message: `pill.data reads ${COLLECTIONS.join(", ")}` } }], "unread, with room");
  const rest = Array.from({ length: MAX_FEEDS - CONTRACT_FEEDS_MOST }, () => open("actions", "prices", cb));
  await settle(40);
  for (const r of rest) assert.deepEqual(r.heard, { app: [], smoke: [] });
  const before = sides.smoke.said().length;
  await hears(open("route", cb), tooMany, "a feed too many");
  // How many is looked at before what it was given, and before whose it is.
  await hears(open("actions", "", cb), tooMany, "a malformed feed too many");
  await hears(open("data", "tasks", {}, cb), tooMany, "an unread feed too many");
  await hears(open("contract", "tasks", cb), reset, "a contract feed too many of the page's");
  // Wrong in every app, so the check is told of each.
  assert.deepEqual(told(before), Array(4).fill(`rejection: Error: ${tooMany[0].error.message}`));
  // Stopped before its refusal arrives: never heard, and its stop frees nobody else's place.
  const late = open("route", cb);
  late.stop();
  await hears(late, [], "stopped at once");
  await hears(open("route", cb), tooMany, "still full");
  rest[0].stop();
  await hears(open("store", cb), [], "a feed in a stopped one's place");
  await hears(open("store", cb), tooMany, "full again");
});

test("parity: a feed of a collection the host does not read holds no place, even for the feeds opened in the same tick", async () => {
  const no = [{ error: { code: "bad_args", message: `pill.data reads ${COLLECTIONS.join(", ")}` } }];
  const tooMany = [{ error: { code: "too_many_feeds", message: `a page holds at most ${MAX_FEEDS} subscriptions` } }];
  const sides = { app: appPill(), smoke: smokePill() };
  const open = (feed, ...args) => {
    const heard = { app: [], smoke: [] };
    for (const side of Object.keys(heard)) sides[side].pill[feed].subscribe(...args, (v) => heard[side].push(JSON.parse(JSON.stringify(v))));
    return heard;
  };
  // All at once: as many unread ones as a page holds feeds, among as many it does hold, then one more of each.
  const unreads = [];
  const held = [];
  for (let i = 0; i < MAX_FEEDS; i++) {
    unreads.push(open("data", "tasks", {}));
    held.push(open("actions", "prices"));
  }
  const past = [open("actions", "prices"), open("data", "tasks", {})];
  await settle(40);
  for (const h of unreads) assert.deepEqual(h, { app: no, smoke: no });
  for (const h of held) assert.deepEqual(h, { app: [], smoke: [] });
  for (const h of past) assert.deepEqual(h, { app: tooMany, smoke: tooMany });
  assert.equal(sides.app.bridge.openFeeds, MAX_FEEDS);
  // The check fails a page for the two too many, never for the unread ones.
  assert.deepEqual(sides.smoke.said().map((m) => m.message), Array(2).fill(`Error: ${tooMany[0].error.message}`));
});

test("parity: store.subscribe(key, cb) hears that key's changes and a refusal, never another key's", async () => {
  // Two keys changed inside one window (Review 1 P2-1): the key's feed still hears its own.
  {
    const two = appPill();
    const got = [];
    two.pill.store.subscribe("a", (c) => got.push(c));
    await settle(20);
    two.feeds.store({ page: "spg_1", scope: "page", key: "a", value: 1, entry_rev: 1, removed: false, updated_at: 1 });
    two.feeds.store({ page: "spg_1", scope: "page", key: "b", value: 2, entry_rev: 1, removed: false, updated_at: 1 });
    await settle(30);
    assert.deepEqual(got.map((c) => [c.key, c.value]), [["a", 1]]);
  }
  // One key's feed alone: another key passes it by; its own key and a refusal reach it.
  const one = appPill();
  const mine = [];
  one.pill.store.subscribe("links_v1", (c) => mine.push(c), { scope: "page" });
  await settle(20);
  one.feeds.store({ page: "spg_1", scope: "page", key: "other", value: 1, entry_rev: 1, removed: false, updated_at: 1 });
  await settle(30);
  one.feeds.store({ page: "spg_1", scope: "page", key: "links_v1", value: [1], entry_rev: 2, removed: false, updated_at: 2 });
  await settle(30);
  assert.deepEqual(mine.map((c) => [c.key, c.entry_rev]), [["links_v1", 2]]);
  // A feed the bridge refuses (a scope it does not know) is told to the key's callback too.
  const refused = [];
  one.pill.store.subscribe("links_v1", (c) => refused.push(c), { scope: "everyone" });
  await settle(30);
  assert.equal(refused.length, 1);
  assert.equal(refused[0].error.code, "bad_args");
});

test("parity: what the app's host is handed for the forgiving forms", async () => {
  const got = [];
  const rec = (name, v) => (...a) => (got.push([name, ...a]), v);
  const { pill } = appPill({ menu: rec("menu", "a"), confirm: rec("confirm", true), export: { csv: rec("csv", null) }, clipboard: { write: rec("clip", true) } });
  assert.equal(await pill.menu({ items: [{ id: "a", label: "Archive", danger: true }], anchor: { x: 4 } }), "a");
  assert.equal(await pill.confirm({ title: "Delete?", confirmLabel: "Delete" }), true);
  await pill.export.csv({ filename: "links", rows: [{ url: "a", n: 1 }, { tag: "x", url: "b" }] });
  assert.equal(await pill.clipboard.write("copied"), true);
  const by = Object.fromEntries(got.map(([n, ...a]) => [n, a]));
  assert.deepEqual(by.menu, [[{ id: "a", label: "Archive", danger: true }]], "the items alone; the anchor is the host's");
  assert.deepEqual(by.confirm, [{ title: "Delete?", confirm: "Delete" }], "confirmLabel is taken as confirm");
  assert.deepEqual(by.csv, [{ filename: "links.csv", rows: [["url", "n", "tag"], ["a", 1, null], ["b", null, "x"]], csv: "url,n,tag\r\na,1,\r\nb,,x\r\n" }]);
  assert.deepEqual(by.clip, ["copied"]);
  // An app with no clipboard answers false, never a refusal.
  const bare = appPill({ clipboard: undefined });
  assert.equal(await bare.pill.clipboard.write("copied"), false);
});
