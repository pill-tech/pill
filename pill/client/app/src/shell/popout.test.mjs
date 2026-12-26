// Pop-out windows (Wave N3, `shell/popout.ts`): which click asks for one (⌘⇧Click on an Apple device, Ctrl+Shift+Click
// elsewhere) and never ⌘-click's pick or Shift's range, the routes and keys a target opens on, which devices offer one,
// how the desktop shell and a browser are asked, "Open in main", and the windows' theme kept in step.
//
//   node --test src/shell/popout.test.mjs      (in pill/client/app, after `npm ci`)

import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { loadMany } from "../../test/ts.mjs";

const toasts = [];
globalThis.__popoutToasts = toasts;
// Compiled together, so popout.ts's re-export is the one module popoutDesktop.ts is.
const [P, D] = await loadMany(["shell/popout", "shell/popoutDesktop"], {
  "../platform": 'const getPlatform = () => ({ kind: globalThis.__popoutKind ?? "web" }); const isConnectOnly = (k) => k === "ios" || k === "android";',
  "../route": "const phone = () => !!globalThis.__popoutPhone;",
  "../kit/Toast": "const toast = (t) => globalThis.__popoutToasts.push(t);",
});

/** A click: the main button, nothing held, then what `over` says. */
const click = (over = {}) => ({ button: 0, metaKey: false, ctrlKey: false, shiftKey: false, altKey: false, ...over });
const env = (over = {}) => ({ search: "", kind: "web", phone: false, desktop: null, canWindowOpen: true, ...over });

/** A desktop shell that records what it is asked. */
function shell(answer = () => Promise.resolve({ label: "pop-1", reused: false })) {
  const calls = [];
  const d = {
    calls,
    openWindow: (req) => (calls.push(["openWindow", req]), answer(req)),
    focusMainWindow: (hash) => (calls.push(["focusMainWindow", hash]), Promise.resolve()),
    setWindowTheme: (t) => (calls.push(["setWindowTheme", t]), Promise.resolve()),
    onWindowNavigate: (cb) => {
      calls.push(["onWindowNavigate"]);
      d.tell = cb;
      return () => calls.push(["unlisten"]);
    },
  };
  return d;
}

// ------------------------------------------------------------------------------------------------- isPopoutClick

test("isPopoutClick: ⌘⇧Click on an Apple device, Ctrl+Shift+Click elsewhere", () => {
  assert.equal(P.isPopoutClick(click({ metaKey: true, shiftKey: true }), true), true);
  assert.equal(P.isPopoutClick(click({ ctrlKey: true, shiftKey: true }), false), true);
  // The other device's pair is not it.
  assert.equal(P.isPopoutClick(click({ ctrlKey: true, shiftKey: true }), true), false);
  assert.equal(P.isPopoutClick(click({ metaKey: true, shiftKey: true }), false), false);
});

test("isPopoutClick: never ⌘-click (pick), Shift-click (range), Alt or another button", () => {
  for (const apple of [true, false]) {
    assert.equal(P.isPopoutClick(click({ metaKey: true }), apple), false, "⌘-click picks");
    assert.equal(P.isPopoutClick(click({ ctrlKey: true }), apple), false, "Ctrl-click picks");
    assert.equal(P.isPopoutClick(click({ shiftKey: true }), apple), false, "Shift-click is a range");
    assert.equal(P.isPopoutClick(click(), apple), false, "a plain click opens here");
    assert.equal(P.isPopoutClick(click({ metaKey: true, ctrlKey: true, shiftKey: true }), apple), false, "both held");
    assert.equal(P.isPopoutClick(click({ metaKey: apple, ctrlKey: !apple, shiftKey: true, altKey: true }), apple), false, "Alt as well");
    assert.equal(P.isPopoutClick(click({ metaKey: apple, ctrlKey: !apple, shiftKey: true, button: 1 }), apple), false, "the middle button");
  }
});

test("popoutShortcutLabel names the device's own keys", () => {
  assert.equal(P.popoutShortcutLabel(true), "⌘⇧Click");
  assert.equal(P.popoutShortcutLabel(false), "Ctrl+Shift+Click");
});

// ------------------------------------------------------------------------------------------------- targets

test("targets: their route, their key and their window's name", () => {
  assert.deepEqual(P.deliverablePopoutTarget("dlv_1", null, "Q4 plan"), { kind: "deliverable", id: "dlv_1", key: "deliverable:dlv_1", hash: "#/deliverable/dlv_1", title: "Q4 plan", project: null });
  assert.deepEqual(P.askPopoutTarget("ask_1", "prj_1", "Approve the spend"), { kind: "ask", id: "ask_1", key: "ask:ask_1", hash: "#/p/prj_1/inbox/ask_1", title: "Approve the spend", project: "prj_1" });
  assert.deepEqual(P.threadPopoutTarget("thr_1", "prj_1", "Wave N3"), { kind: "thread", id: "thr_1", key: "thread:thr_1", hash: "#/p/prj_1/t/thr_1", title: "Wave N3", project: "prj_1" });
  assert.equal(P.threadPopoutTarget("thr_1").hash, "#/t/thr_1");
  // No title: the kind's own word.
  assert.equal(P.deliverablePopoutTarget("d", null, "  ").title, "Deliverable");
  assert.equal(P.askPopoutTarget("a").title, "Inbox Ask");
  assert.equal(P.threadPopoutTarget("t", null, null).title, "Thread");
  // An id or project that needs it is encoded: a route never breaks out of its part.
  assert.equal(P.threadPopoutTarget("a/b?c", "p q").hash, "#/p/p%20q/t/a%2Fb%3Fc");
});

test("popoutKeyOf reads the key back from a route, and nothing else is one", () => {
  for (const t of [P.deliverablePopoutTarget("dlv_1", "prj"), P.askPopoutTarget("ask_1", "prj"), P.threadPopoutTarget("thr_1"), P.threadPopoutTarget("a/b", "p q")]) {
    assert.equal(P.popoutKeyOf(t.hash), t.key, t.hash);
  }
  assert.equal(P.popoutKeyOf("#/deliverable/x?rev=3&note=n"), "deliverable:x");
  assert.equal(P.popoutKeyOf("#/page/x"), "deliverable:x");
  assert.equal(P.popoutKeyOf("#/t/thr_1/lineage"), "thread:thr_1");
  for (const h of ["", "#/", "#/inbox", "#/inbox/notice/n1", "#/p/prj/board", "#/settings", "#/t/"]) assert.equal(P.popoutKeyOf(h), null, h);
  assert.equal(P.popoutKindOf("#/p/x/inbox/a"), "ask");
  assert.equal(P.popoutKindOf("#/files"), null);
  assert.deepEqual(P.POPOUT_KIND_WORD, { deliverable: "Deliverable", ask: "Inbox Ask", thread: "Thread" });
});

test("a pop-out's address: the app's own page, ?popout=1, the route", () => {
  assert.equal(P.popoutUrl(P.threadPopoutTarget("t1"), "http://127.0.0.1:7420"), "http://127.0.0.1:7420/?popout=1#/t/t1");
  assert.equal(P.popoutUrl(P.askPopoutTarget("a1", "p"), "https://pill.tail", "/app/"), "https://pill.tail/app/?popout=1#/p/p/inbox/a1");
  assert.equal(P.isPopoutSearch("?popout=1"), true);
  assert.equal(P.isPopoutSearch("?mode=paper&popout=1"), true);
  for (const s of ["", "?popout=0", "?popout", "?popout=true", "?x=popout=1"]) assert.equal(P.isPopoutSearch(s), false, s);
});

// ------------------------------------------------------------------------------------------------- who offers it

test("canOpenNewWindowIn: the desktop app with windows of its own, a browser or PWA; never a phone or the mobile app", () => {
  assert.equal(P.canOpenNewWindowIn(env({ kind: "desktop", desktop: shell() })), true, "the desktop app");
  assert.equal(P.canOpenNewWindowIn(env({ kind: "desktop", desktop: {} })), false, "an older shell, with no windows of its own");
  assert.equal(P.canOpenNewWindowIn(env({ kind: "desktop", desktop: null })), false, "a Tauri page with no bridge");
  assert.equal(P.canOpenNewWindowIn(env()), true, "a browser or a PWA");
  assert.equal(P.canOpenNewWindowIn(env({ canWindowOpen: false })), false, "a browser that cannot open a window");
  assert.equal(P.canOpenNewWindowIn(env({ phone: true })), false, "a phone's frame");
  assert.equal(P.canOpenNewWindowIn(env({ phone: true, kind: "desktop", desktop: shell() })), false, "a desktop window narrowed to a phone's frame");
  for (const kind of ["ios", "android"]) assert.equal(P.canOpenNewWindowIn(env({ kind })), false, kind);
});

// ------------------------------------------------------------------------------------------------- opening

test("openInNewWindow on the desktop: the shell is asked with the target and the theme chosen", async () => {
  const d = shell();
  const t = P.askPopoutTarget("ask_1", "prj_1", "Approve");
  assert.equal(await P.openInNewWindow(t, env({ kind: "desktop", desktop: d })), true);
  assert.deepEqual(d.calls, [["openWindow", { kind: "ask", targetKey: "ask:ask_1", hash: "#/p/prj_1/inbox/ask_1", title: "Approve", theme: "dark" }]]);
});

test("openInNewWindow: a refusal is said in one line (the cap in its own words), never thrown", async () => {
  toasts.length = 0;
  const full = shell(() => Promise.reject(new Error("at most 12 windows are open at once")));
  assert.equal(await P.openInNewWindow(P.threadPopoutTarget("t"), env({ kind: "desktop", desktop: full })), false);
  const other = shell(() => Promise.reject("not allowed"));
  assert.equal(await P.openInNewWindow(P.threadPopoutTarget("t"), env({ kind: "desktop", desktop: other })), false);
  assert.deepEqual(toasts, ["Close a window to open another", "Couldn't open a new window"]);
  assert.equal(P.popoutRefusal(undefined), "Couldn't open a new window");
});

test("openInNewWindow: nothing where it is not offered", async () => {
  const d = shell();
  assert.equal(await P.openInNewWindow(P.threadPopoutTarget("t"), env({ phone: true, kind: "desktop", desktop: d })), false);
  assert.equal(await P.openInNewWindow(P.threadPopoutTarget("t"), env({ kind: "ios" })), false);
  assert.deepEqual(d.calls, []);
});

test("openInNewWindow in a browser: window.open, noopener, a window of the kind's size", async () => {
  const opened = [];
  const was = { window: globalThis.window, location: globalThis.location };
  globalThis.window = { open: (...a) => (opened.push(a), null) };
  globalThis.location = { origin: "https://pill.tail", pathname: "/", search: "", hash: "" };
  try {
    assert.equal(await P.openInNewWindow(P.deliverablePopoutTarget("dlv_1"), env()), true);
    assert.equal(await P.openInNewWindow(P.askPopoutTarget("a"), env()), true);
  } finally {
    globalThis.window = was.window;
    globalThis.location = was.location;
  }
  assert.deepEqual(opened, [
    ["https://pill.tail/?popout=1#/deliverable/dlv_1", "_blank", "noopener,popup,width=1040,height=780"],
    ["https://pill.tail/?popout=1#/inbox/a", "_blank", "noopener,popup,width=760,height=820"],
  ]);
});

test("openInMainWindow: the desktop's main window on the route; a browser's pop-out becomes the app itself", async () => {
  const d = shell();
  await P.openInMainWindow("#/t/thr_1", env({ kind: "desktop", desktop: d }));
  await P.openInMainWindow("javascript:alert(1)", env({ kind: "desktop", desktop: d }));
  assert.deepEqual(d.calls, [
    ["focusMainWindow", "#/t/thr_1"],
    ["focusMainWindow", null],
  ]);
  const went = [];
  const was = globalThis.location;
  globalThis.location = { pathname: "/", assign: (u) => went.push(u) };
  try {
    await P.openInMainWindow("#/p/x/inbox/a", env());
  } finally {
    globalThis.location = was;
  }
  assert.deepEqual(went, ["/#/p/x/inbox/a"]);
});

// ------------------------------------------------------------------------------------------------- navigation, theme

test("usePopoutNavigation: a route the shell tells goes through `go`; anything else does not", () => {
  const d = shell();
  const went = [];
  const off = P.usePopoutNavigation((h) => went.push(h), d);
  d.tell("#/deliverable/x?rev=2");
  d.tell("pill://pair/abc");
  d.tell(42);
  off();
  assert.deepEqual(went, ["#/deliverable/x?rev=2"]);
  assert.deepEqual(d.calls, [["onWindowNavigate"], ["unlisten"]]);
  // No shell, or an older one: nothing to stop.
  assert.equal(typeof P.usePopoutNavigation(() => {}, null), "function");
  assert.equal(typeof P.usePopoutNavigation(() => {}, {}), "function");
});

test("syncDesktopWindowTheme: Dark and Light by name, the system's otherwise; never a throw", () => {
  const d = shell();
  for (const t of ["dark", "light", "system", "neon"]) D.syncDesktopWindowTheme(t, d);
  assert.deepEqual(d.calls, [["setWindowTheme", "dark"], ["setWindowTheme", "light"], ["setWindowTheme", null], ["setWindowTheme", null]]);
  D.syncDesktopWindowTheme("dark", null);
  D.syncDesktopWindowTheme("dark", { setWindowTheme: () => { throw new Error("old"); } });
  D.syncDesktopWindowTheme("dark", { setWindowTheme: () => Promise.reject(new Error("refused")) });
  assert.equal(P.syncDesktopWindowTheme, D.syncDesktopWindowTheme, "popout.ts gives the same one");
});

test("theme.ts follows another window's choice (`storage`) and keeps the shell's windows in step", () => {
  const src = readFileSync(new URL("../theme.ts", import.meta.url), "utf8");
  assert.match(src, /import \{ syncDesktopWindowTheme \} from "\.\/shell\/popoutDesktop";/);
  assert.match(src, /window\.addEventListener\("storage", \(e\) => \{\n\s+if \(e\.key !== KEY \|\| e\.storageArea !== localStorage\) return;/);
  // Set here: this page, then every window's title bar; at boot: the choice held.
  assert.match(src, /take\(t\);\n\s+\/\/ [^\n]*\n\s+syncDesktopWindowTheme\(t\);/);
  assert.match(src, /syncNative\(shown\);\nsyncDesktopWindowTheme\(chosen\);/);
  // The module theme.ts reads at boot imports nothing: no router, sync or toast before the page is up.
  assert.doesNotMatch(readFileSync(new URL("./popoutDesktop.ts", import.meta.url), "utf8"), /^import /m);
});

// ------------------------------------------------------------------------------------------------- the triggers, as written

test("every thread row, Home's list and an Inbox row check ⌘⇧Click before ⌘-click's pick and Shift's range", () => {
  const read = (p) => readFileSync(new URL(p, import.meta.url), "utf8");
  const sidebar = read("./Sidebar.tsx");
  const rowClick = sidebar.slice(sidebar.indexOf("onClick={(e) => {\n          // ⌘⇧Click"));
  assert.ok(rowClick.indexOf("takePopoutClick(e") < rowClick.indexOf("props.onRowClick"), "Sidebar's ThreadRow");
  const app = read("../App.tsx");
  const home = app.slice(app.indexOf('class="htr"'));
  assert.ok(home.indexOf("takePopoutClick(e") > 0 && home.indexOf("takePopoutClick(e") < home.indexOf("e.metaKey || e.ctrlKey || toggling()"), "Home's threads");
  const inbox = read("../asks/NeedsYou.tsx");
  assert.match(inbox, /const open = \(e: MouseEvent\) => void \(takePopoutClick\(e, popout\) \|\| openAsk\(id\(\)\)\);/);
  assert.match(inbox, /<button [^\n]*data-ask=\{id\(\)\} onClick=\{open\}>/, "and the row is opened by that alone");
});

test("the Deliverable Surface's menu reaches popout.ts through popoutDesktop.ts, never the router", () => {
  // Registered as popout.ts loads (above): offered by the browser's rules here, a phone's frame none.
  assert.equal(D.popoutMenu.shortcut(), P.popoutShortcutLabel());
  globalThis.__popoutPhone = true;
  assert.equal(D.popoutMenu.offers("deliverable:x"), false);
  globalThis.__popoutPhone = false;
  const surface = readFileSync(new URL("../deliverables/DeliverableSurface.tsx", import.meta.url), "utf8");
  assert.match(surface, /import \{ popoutMenu \} from "\.\.\/shell\/popoutDesktop";/);
  assert.doesNotMatch(surface, /from "\.\.\/shell\/popout";/);
});

// ------------------------------------------------------------------------------------------------- Step 4 fixes, as written

test("a pop-out's Ask and Deliverable have no way out of themselves but back to where they were opened from there; their links and sheets name the right place", () => {
  const read = (p) => readFileSync(new URL(p, import.meta.url), "utf8");
  const ask = read("../asks/AskView.tsx");
  // The stepper through the Inbox and the queue are the main window's alone. Back is too, but for an ask opened over
  // another screen of the same window (a popped-out thread's Read it all): nothing behind it, no Back, wide or narrow.
  const pop = ask.match(/<Show\s+when=\{!isPopoutWindow\(\)\}\s+fallback=\{([\s\S]*?<\/header>\s*<\/Show>)\s*\}\s*>/)?.[1] ?? "";
  const [wide, narrow] = pop.split(/<header class="pgh">/);
  assert.match(wide, /<Show when=\{canGoBackHistory\(\)\} fallback=\{<SyncChromeStatus \/>\}>\s*<nav class="akv-nav" aria-label="Back">\s*\{backWords\(\)\}\s*<SyncChromeStatus \/>\s*<\/nav>\s*<\/Show>/, "wide");
  assert.match(narrow, /^\s*<Show when=\{canGoBackHistory\(\)\}>\{backIcon\(\)\}<\/Show>\s*<h1 class="tt who one akv-t"/, "narrow, ahead of the title");
  assert.doesNotMatch(pop, /stepper\(\)|queueBar\(\)|keys\(\)/, "never a stepper or the queue");
  assert.equal((pop.match(/back(?:Words|Icon)\(\)/g) ?? []).length, 2, "no Back outside what canGoBackHistory shows");
  assert.match(ask, /const backIcon = \(\) => \(\s*<button type="button" class="ib akv-bk" aria-label=\{backName\(\)\} title=\{backName\(\)\} onClick=\{back\}>\s*<Ic i="i-back" \/>/);
  assert.match(ask, /const backWords = \(\) => \(\s*<button type="button" class="lk akv-bk" aria-label=\{backName\(\)\} title=\{backName\(\)\} onClick=\{back\}>/);
  assert.match(ask, /<Show when=\{rqOn\(\) && !phone\(\) && !isPopoutWindow\(\)\}>/);
  const page = read("../deliverables/DeliverablePage.tsx");
  assert.match(page, /onClose=\{pop \? undefined : back\}/);
  assert.match(page, /canShowBeside=\{!pop && !phone\(\) && !!thread\(\)\}/);
  assert.match(page, /if \(pop\) return;\n\s+setUpPlace\(up, at\);/);
  assert.match(page, /copyText\(shareableHref\(location\.href\)\)/);
  assert.match(page, /url\.searchParams\.delete\("popout"\);/);
  // Every menu's Open in new window says its shortcut.
  assert.match(read("../asks/DismissAsk.tsx"), /<span class="u-menu-l">Open in new window<\/span>\s*<span class="mt num">\{popoutShortcutLabel\(\)\}<\/span>/);
  // A thread's sheet pops out into its own project: every list hands it over.
  const settle = read("./settle.tsx");
  assert.match(settle, /threadPopoutTarget\(props\.id, props\.project \?\? null, props\.name\)/);
  assert.doesNotMatch(settle, /the\(\)\.row\("thread", props\.id\)/);
  for (const [file, given] of [
    ["./Sidebar.tsx", "project={props.project}"],
    ["../App.tsx", "project={null}"],
    ["../asks/NeedsYou.tsx", "project={pid() || null}"],
    ["../asks/MobileInbox.tsx", "project={pid() || null}"],
    ["../agents/AgentDiscussions.tsx", "project={str(row().project) || null}"],
    ["../runs/Runs.tsx", "project={str(t().project) || null}"],
  ]) {
    const src = read(file);
    const calls = src.match(/<ThreadActions\b[\s\S]*?\/>/g) ?? [];
    assert.ok(calls.length > 0, `${file}: a ThreadActions`);
    for (const c of calls) assert.ok(c.includes(given), `${file}: ThreadActions without its project: ${c.slice(0, 120)}`);
  }
  // A token is a flat pill in both modes: a tone of its own on the bar's ground, never an outline.
  const tok = read("../design/popout.css").match(/\.pob \.pob-tok\{([^}]*)\}/)[1];
  assert.match(tok, /border:0;border-radius:var\(--u-r-pill\);background:var\(--u-panel\);/);
  assert.doesNotMatch(tok, /box-shadow|outline|1px solid/);
  // A letter's tile is a step off that tone (the boards' own is the same one), at a weight the boards' `.pd .pic` cannot tie.
  assert.match(read("../design/popout.css"), /\.popout>\.pob \.pob-pi\.ltr\{background:var\(--u-control\)/);
});

test("a pop-out shows its one target alone: no split pane, Dock or mini pill, and no Finder interop the shell refuses it", () => {
  const read = (p) => readFileSync(new URL(p, import.meta.url), "utf8");
  // The split (Wave N12) is never offered in a pop-out, through the import-free check.
  assert.match(read("./splitPane.ts"), /import \{ isPopoutWindow \} from "\.\/popoutDesktop";/);
  assert.match(read("./splitPane.ts"), /export const canSplitPane = \(\): boolean => !isPopoutWindow\(\) && /);
  assert.match(read("../App.tsx"), /<Show when=\{!pop\}>\s*(?:\{\/\*[^]*?\*\/\}\s*)?<SplitWorkspace primary=\{[^]*?<Dock \/>[^]*?<MiniActivityPill \/>\s*<\/Show>/);
  // Finder interop (Wave N4) is `main`'s alone: a pop-out draws none of it.
  assert.match(read("../files/desktopNative.ts"), /if \(isPopoutSearch\(g\.location\?\.search \?\? ""\)\) return null;/);
});
