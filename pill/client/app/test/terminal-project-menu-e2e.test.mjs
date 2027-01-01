// A project's Terminal and what Wave 4 put right, in the built app on a real hub and a real `pill-node` with a real PTY
// (spec: wiki architecture/standalone-terminal/wave-4-smoothness-and-project-menu), at a desktop's, a tablet's and a
// phone's size:
// - a project's menu holds Terminal after Message board, for a member who has it alone; pressed, it opens a shell on the
//   machine and in the folder its work runs in; pressed again it goes back to that one, though the page was loaded again
//   and knows of none yet, or its shell has gone to a folder below since; a project with no machine, or whose machine is away, opens the Terminal as Home's menu does;
// - New terminal and an address that names a folder open a new one all the same;
// - 40 keys with nothing between them all reach the shell, in order;
// - the Controls deck is made once and put away: no key of it is reached or heard while it is down;
// - on a narrow pane how a terminal stands has a row of its own, over no line, and how it ended is at its foot; offline,
//   the page's bar is over the tabs and the panes and covers neither, and a toast stands clear of it;
// - a shell closed on another device since is never gone back to: a new one opens in its folder;
// - on a phone's Home Screen app, nothing under the device's own edges; the terminal's lines go down with the deck and
//   never leap; what passes in a moment (Reconnecting) moves no line; a match that comes while Find is open is marked;
// - the line to the hub gone and back (the hub paused, its socket dead) under a full-screen program: every line of it as it
//   was, though its shell heard of no other size; meanwhile its last lines in sight over the foot, a short shell's first;
// - on an iPad's Split the lines of both panes go down with the deck.
// `PILL_TERM_SHOTS=<folder>`: each state in pictures, Dark and Light. `PILL_TERM_DIST=<folder>`: another build of the app.

import { test } from "node:test";
import assert from "node:assert/strict";
import { mkdirSync, writeFileSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { openApp } from "./browser.mjs";
import { cmd, liveNode, missing, sleep, withHubEnv } from "./integrations-live-node.mjs";
import { hubPid } from "./hub-pid.mjs";
import { activeKey, addressed, focusPane, key, press, sees, sized, tap, textOf, themed, typeLine, until } from "./terminal-page.mjs";
import { KEYBOARD, dismissed, faults, keyTap, still, toDeck } from "./terminal-touch.mjs";

const J = JSON.stringify;
const why = missing();
const DIST = process.env.PILL_TERM_DIST ? resolve(process.env.PILL_TERM_DIST) : "";
const SHOTS = process.env.PILL_TERM_SHOTS ? resolve(process.env.PILL_TERM_SHOTS) : "";
const MENU = ".pj [data-slot=menu-content]:popover-open";
const SIZES = [
  { device: "desktop", width: 1440, height: 900, finger: false },
  { device: "tablet", width: 834, height: 1194, finger: true },
  { device: "phone", width: 390, height: 844, finger: true },
];

async function shot(app, name, wait = 450) {
  if (!SHOTS) return;
  mkdirSync(SHOTS, { recursive: true });
  for (const theme of ["dark", "light"]) {
    await themed(app, theme);
    await sleep(wait);
    await app.shot(join(SHOTS, `${name}-${theme}.png`));
  }
  await themed(app, "dark");
  await sleep(120);
}
/** Find open, the theme changed under it: its marks in the new theme's colours, on the match it was on. */
async function recoloured(app, k) {
  const now = () => app.run(`({ said: document.querySelector(".tm-find")?.textContent, n: __pillTerminals[${J(k)}].marks(), colors: __pillTerminals[${J(k)}].markColors().filter(Boolean).map((c) => c.toUpperCase()) })`);
  const dark = await now();
  assert.ok(dark.n > 1 && dark.colors.includes("#3A3C36") && /1\/\d/.test(dark.said), J(dark));
  await themed(app, "light");
  assert.ok(await until(async () => (await now()).colors.includes("#D6D6D0"), 3_000), `Light's: ${J(await now())}`);
  const light = await now();
  assert.ok(!light.colors.includes("#3A3C36"), `none of Dark's left: ${J(light)}`);
  assert.deepEqual([light.said, light.n], [dark.said, dark.n]);
  await themed(app, "dark");
  assert.ok(await until(async () => (await now()).colors.includes("#3A3C36"), 3_000), `Dark's again: ${J(await now())}`);
}
/** Find stays on its match as the terminal's height changes under it (a phone's keyboard, coming or going). */
async function stays(app, k, size) {
  const now = () => app.run(`({ said: document.querySelector(".tm-find")?.textContent, rows: __pillTerminals[${J(k)}].size().rows })`);
  assert.ok(await until(async () => /1\/\d/.test((await now()).said), 3_000), `on the first: ${J(await now())}`);
  const was = await now();
  for (const height of [size.height - 120, size.height]) {
    const { rows } = await now();
    await sized(app, { ...size, height });
    assert.ok(await until(async () => (await now()).rows !== rows, 3_000), "its height is another");
    // The matches are looked for again a moment after.
    await sleep(500);
    assert.equal((await now()).said, was.said);
  }
  assert.equal((await now()).rows, was.rows);
}
/** Presses it as this size does: a mouse, or a finger. */
const presses = async (app, finger, selector, words) => assert.ok(await (finger ? tap : press)(app, selector, words), `${selector} ${words}`);
/** The project's own menu, opened from its list. */
async function menuOf(app, project, { finger, device }) {
  await app.run(`(__pill.go({ project: ${J(project)}, screen: { kind: "none" } }), true)`);
  await app.until("[...document.querySelectorAll('.col > .pj [data-slot=menu-trigger]')].some((b) => b.getClientRects().length && !/^Home menu$/.test(b.getAttribute('aria-label')))", 15_000);
  await sleep(device === "phone" ? 500 : 250);
  await presses(app, finger, ".col > .pj [data-slot=menu-trigger]", / menu$/);
  await app.until(`!!document.querySelector('${MENU}')?.querySelector('.mi')`, 5_000);
  await sleep(250);
  return app.run(`[...document.querySelectorAll('${MENU} .mi')].map((x) => x.textContent.trim())`);
}
const said = (app) => app.run("__pill.the().terminalList().then((l) => l.sessions.map((s) => ({ node: s.node, id: s.id, cwd: s.cwd, exited: s.exited })))");
/**
 * A program that draws its whole screen once, as vim or less does (`plain`: on the shell's own), and never again: the
 * cursor left mid-screen, or on the last row (`last`). A key has it say where the cursor is, and how often it was told of
 * another size; the next one ends it.
 */
const FULL = `N=0
trap 'N=$((N + 1))' WINCH
read -r R C < <(stty size)
[ "$1" = plain ] || printf '\\e[?1049h'
printf '\\e[2J'
for ((i = 1; i < R; i++)); do printf '\\e[%d;1Hrow %d of %d' "$i" "$i" "$R"; done
printf '\\e[%d;1HSTATUS of %d' "$R" "$R"
[ "$1" = last ] && AT=$R || AT=$((R / 2))
printf '\\e[%d;1H' "$AT"
read -rsn1
printf 'HERE told %d\\e[K' "$N"
read -rsn1
[ "$1" = plain ] && printf '\\e[2J\\e[H' || printf '\\e[?1049l'
`;
/** In `project`'s folder, a home of its own for the machine's shells: what `liveNode` prepares. */
const inHome = (told) => (marks) => {
  const home = join(dirname(marks), "home");
  const put = (at, text) => (mkdirSync(dirname(join(home, at)), { recursive: true }), writeFileSync(join(home, at), text));
  put(".bashrc", "PS1='\\[\\e[32m\\]\\w\\[\\e[0m\\] $ '\n");
  put(".bash_profile", ". ~/.bashrc\n");
  put("full.sh", FULL);
  put("orbit/README.md", "# Orbit\n\nA small job queue.\n");
  put("orbit/package.json", '{ "name": "orbit", "version": "1.4.0" }\n');
  put("orbit/src/queue.js", "export class Queue {}\n");
  told(home);
  return [];
};
const LINES = "clear; for i in $(seq 1 60); do echo \"line $i: the quick brown fox jumps over the lazy dog\"; done";
/** Ended, the pane with the keyboard in it: how, with Restart and Close, at its foot, and its lines over them. */
async function atFoot(app, narrow) {
  await app.until("!!document.querySelector('.tm-view[data-active] .tm-exit')", 10_000);
  await sleep(400);
  const [view, x, exit, close] = await Promise.all([".tm-view[data-active]", ".tm-view[data-active] .tm-x", ".tm-view[data-active] .tm-exit", ".tm-view[data-active] .tm-exit .tm-pill:last-child"].map((q) => boxOf(app, q)));
  const facts = J({ view, x, exit, close });
  if (narrow) assert.ok(view.r - view.l <= 600, `a narrow pane: ${facts}`);
  assert.ok(Math.abs(exit.b - view.b) <= 1 && exit.t >= x.b && x.t - view.t < 40, `at its foot, the lines over it: ${facts}`);
  assert.ok(close.b <= view.b && close.r <= view.r, `whole: ${facts}`);
  if (!(await app.run("'phone' in document.querySelector('.tm-host').dataset"))) return;
  const [how, lines] = await Promise.all([".tm-exit-w", ".xterm-screen"].map((q) => boxOf(app, `.tm-view[data-active] ${q}`)));
  assert.ok(Math.abs(how.l - lines.l) <= 0.5, `it starts where the lines do: ${J({ how, lines })}`);
}
/** Offline: the page's bar under its head, over the tabs and the panes, on none of them. */
async function offBar(app) {
  await app.until("[...document.querySelectorAll('.sy-off')].some((b) => b.getClientRects().length)", 10_000);
  await sleep(400);
  const [bar, head, tabs, panes, foot] = await Promise.all([".sy-off", ".tm-bar", ".tm-tabs", ".tm-panes", ".tm-foot"].map((q) => boxOf(app, q)));
  const facts = J({ bar, head, tabs, panes, foot });
  assert.equal(await app.run("[...document.querySelectorAll('.sy-off')].filter((b) => b.getClientRects().length).length"), 1, "said once");
  assert.ok(bar.t >= head.b - 0.5, `under the page's head: ${facts}`);
  if (tabs) assert.ok(tabs.t >= bar.b - 0.5, `over the tabs: ${facts}`);
  assert.ok(panes.t >= bar.b - 0.5 && panes.b - panes.t > 200, `over the panes: ${facts}`);
  return bar;
}
/** What the page said was wrong, on its own: nothing. */
const wrong = (app) => (app.said ?? []).filter((x) => x.level === "error").map((x) => x.text.slice(0, 300));
const boxOf = (app, sel) => app.run(`(() => { const r = [...document.querySelectorAll(${J(sel)})].find((e) => e.getClientRects().length)?.getBoundingClientRect(); return r ? { t: r.top, b: r.bottom, l: r.left, r: r.right } : null; })()`);

test("a project's Terminal, on each size: in its folder, the same one again, none of its own; keys in a burst; the strip and the toast over nothing", { skip: why || false, timeout: 900_000 }, async (t) => {
  const app = await withHubEnv({ PILL_HUB_FEATURES: "terminal" }, () => openApp({ width: 1440, height: 900, listen: true, webgl: true, dist: DIST, signal: t.signal }));
  let node;
  let home;
  try {
    node = await liveNode(app, {
      env: { SHELL: "/bin/bash" },
      prepare: inHome((at) => (home = at)),
    });
    const folder = join(home, "orbit");
    const remote = (enabled) => assert.notEqual(cmd(app.hub, "node.remote_commands_configure", { node: node.id, enabled })?.ok, false, `remote commands ${enabled}`);
    remote(true);
    const [project, bare] = app.world.projects;
    const sent = (id, folders) => assert.notEqual(cmd(app.hub, "project.set_sent", { project: id, sent: { folders, credentials: [], connections: [] } })?.ok, false, "project.set_sent");
    sent(project, [{ path: folder, node: node.id }]);
    sent(bare, []);
    assert.notEqual(cmd(app.hub, "project.set_target", { project: bare, target: null })?.ok, false, "project.set_target");
    await app.run(KEYBOARD);
    const opened = () => until(async () => ((a) => (a && a.id ? a : null))(await addressed(app)), 30_000);
    const chosen = async (size) => {
      await presses(app, size.finger, `${MENU} .mi`, /^Terminal$/);
      await app.until(`!document.querySelector('${MENU}') && /^#\\/terminal/.test(location.hash)`, 10_000);
    };
    const drawn = async (id) => assert.ok(await until(async () => (await textOf(app, `${node.id}/${id}`)) !== null, 20_000), `terminal ${id} is drawn`);

    for (const size of SIZES) {
      await t.test(size.device, async () => {
        const { device, width, height, finger } = size;
        await sized(app, { width, height, finger });
        await sleep(500);

        // Its place in the menu, on every size.
        const items = await menuOf(app, project, size);
        assert.deepEqual(items.slice(items.indexOf("Settings")), ["Settings", "Message board", "Terminal", "Pause", "Stop"], J(items));
        await shot(app, `${device}-1-project-menu`);

        // In the project's folder; and the one already open there from then on, the page knowing of it or not.
        const before = (await said(app)).length;
        await chosen(size);
        const at = await opened();
        assert.ok(at, `a terminal shown: ${await app.run("location.hash")}`);
        await drawn(at.id);
        const now = await said(app);
        assert.equal(now.length, before + 1, "one shell");
        assert.deepEqual([now.find((s) => s.id === at.id)?.cwd, at.node], [folder, node.id]);
        const first = at.id;
        await sees(app, /orbit \$ $/m);
        await typeLine(app, "ls -l . src; cat README.md package.json");
        await sees(app, /"name": "orbit"/);
        await sleep(300);
        await shot(app, `${device}-2-opened-from-menu`);
        for (const again of ["pressed again", "after a reload"]) {
          if (again === "after a reload") {
            await app.run(`(__pill.go({ project: ${J(project)}, screen: { kind: "none" } }), true)`);
            await app.send("Page.reload", {});
            await app.until("typeof __pill !== 'undefined' && !!document.querySelector('.col') && __pill.the().status.caughtUp", 30_000);
            await app.run(KEYBOARD);
          }
          await menuOf(app, project, size);
          await chosen(size);
          assert.equal((await opened())?.id, first, again);
          await drawn(first);
          assert.equal((await said(app)).length, now.length, `${again}: no second shell`);
        }

        // Gone to a folder below the project's: that shell is still the one.
        const goes = async (to, at) => {
          await typeLine(app, `cd ${to}`);
          assert.ok(await until(async () => (await said(app)).find((s) => s.id === first)?.cwd === at, 15_000), `in ${at}: ${J(await said(app))}`);
        };
        await goes("src", join(folder, "src"));
        await menuOf(app, project, size);
        await chosen(size);
        assert.equal((await opened())?.id, first, "after a cd");
        await drawn(first);
        assert.equal((await said(app)).length, now.length, "after a cd: no second shell");
        await goes("..", folder);

        // None of its own: the Terminal, on the one last shown.
        await menuOf(app, bare, size);
        await chosen(size);
        await app.until("location.hash === '#/terminal'", 5_000);
        await drawn(first);
        assert.equal((await said(app)).length, now.length, "and nothing opened for it");

        // 40 keys with nothing between them.
        await app.run(`(__pill.go({ project: null, screen: { kind: "terminal", node: ${J(node.id)}, session: ${J(first)} } }), true)`);
        await typeLine(app, "clear; stty -icanon -echo; cat");
        await sleep(600);
        await focusPane(app);
        const letters = Array.from({ length: 40 }, (_, i) => String.fromCharCode(97 + (i % 26)));
        for (let run = 0; run < 3; run++) {
          await Promise.all([..."<", ...letters, ">"].flatMap((ch) => {
            const code = /[a-z]/.test(ch) ? { key: ch, code: `Key${ch.toUpperCase()}`, windowsVirtualKeyCode: ch.toUpperCase().charCodeAt(0) } : { key: ch, code: ch === "<" ? "Comma" : "Period", windowsVirtualKeyCode: ch === "<" ? 188 : 190, modifiers: 8 };
            return [app.send("Input.dispatchKeyEvent", { type: "keyDown", ...code, text: ch, unmodifiedText: ch }), app.send("Input.dispatchKeyEvent", { type: "keyUp", ...code })];
          }));
          const got = await until(async () => {
            const lines = [...((await textOf(app, `${node.id}/${first}`)) ?? "").replace(/\n/g, "").matchAll(/<([^<>]*)>/g)];
            return lines.length > run ? lines[run][1] : null;
          }, 10_000);
          assert.equal(got, letters.join(""), `burst ${run + 1}: all 40, in order`);
        }
        await key(app, "c", "KeyC", 67, 2);
        // Stopping `cat` throws away what is typed before its shell has the terminal back.
        await sees(app, /orbit \$ $/m);
        await sleep(200);
        await typeLine(app, "stty sane; clear; ls -l . src; cat README.md package.json");
        await sees(app, /"name": "orbit"/);
        if (!finger) {
          assert.ok(await press(app, ".tm-bar button", /^Split$/));
          await app.until("document.querySelectorAll('.tm-panes[data-split] .tm-pane:not([hidden]) .tm-view').length === 2", 20_000);
          await sleep(900);
          await typeLine(app, "ls -l");
          await sleep(400);
          assert.ok(await press(app, ".tm-bar button", /^Find$/));
          await app.until("document.activeElement?.classList.contains('tm-find-i')", 5_000);
          await app.send("Input.insertText", { text: "orbit" });
          await sleep(300);
          await stays(app, `${node.id}/${first}`, { width, height, finger });
          await recoloured(app, `${node.id}/${first}`);
          await shot(app, `${device}-3-split-find`);
          await key(app, "Escape", "Escape", 27);
          assert.ok(await press(app, ".tm-bar button", /^Split$/));
          await app.until("document.querySelectorAll('.tm-pane:not([hidden]) .tm-view').length === 1", 5_000);
        } else {
          // The deck: made once. Down, nothing of it is on screen, takes the focus or is read out.
          const deck = () => app.run("(() => { const s = document.querySelector('.tm-slot'); if (!s) return null; globalThis.__deck ??= s.querySelector('.tm-deck'); return { shown: s.querySelector('.tm-key').checkVisibility({ contentVisibilityAuto: true }), read: s.getAttribute('aria-hidden') !== 'true', same: globalThis.__deck === s.querySelector('.tm-deck'), left: document.elementsFromPoint(innerWidth / 2, innerHeight - 90).some((e) => e.closest('.tm-slot')) }; })()");
          await app.until("!!document.querySelector('.tm-slot[data-kept]')", 10_000);
          await app.run("(delete globalThis.__deck, true)");
          assert.deepEqual(await deck(), { shown: false, read: false, same: true, left: false }, "made ahead, and put away");
          for (let i = 0; i < 2; i++) {
            await toDeck(app);
            assert.deepEqual(await deck(), { shown: true, read: true, same: true, left: true }, "up");
            assert.deepEqual(await faults(app), []);
            if (i === 1) await shot(app, `${device}-3-controls`);
            await keyTap(app, "lower");
            await app.until("document.querySelector('.tm-foot')?.dataset.panel === 'rest'", 3_000);
            await still(app);
            assert.deepEqual(await deck(), { shown: false, read: false, same: true, left: false }, "down");
          }
          // Its size is its room's once the deck has gone, and not before the shell is told.
          assert.ok(await until(() => app.run(`(() => { const x = document.querySelector('.tm-view[data-active] .tm-x'), z = __pillTerminals[${J(`${node.id}/${first}`)}].size(); return z.rows === Math.floor(x.clientHeight / z.cellH) && z.sent?.rows === z.rows; })()`), 3_000), "fitted to all of it again");
          assert.ok(await tap(app, ".tm-bar button", /^Find$/));
          await app.until("document.activeElement?.classList.contains('tm-find-i')", 5_000);
          await app.send("Input.insertText", { text: "orbit" });
          await sleep(300);
          await stays(app, `${node.id}/${first}`, { width, height, finger });
          await recoloured(app, `${node.id}/${first}`);
          await shot(app, `${device}-4-find`);
          assert.ok(await tap(app, ".tm-find button", /^Close find$/));
          await app.until("!document.querySelector('.tm-find')", 5_000);
          assert.ok(await tap(app, ".tm-bar .tm-sess", /./));
          await app.until("!!document.querySelector('.tm-sheet .tm-sheet-b')", 5_000);
          await sleep(500);
          await shot(app, `${device}-5-sessions`);
          await key(app, "Escape", "Escape", 27);
          await app.until("!document.querySelector('.tm-sheet .tm-sheet-b')?.getClientRects().length", 5_000);
        }

        // Watched only: on a narrow pane, in a row of its own over the first line, and whole.
        const fresh = await app.run(`__pill.the().terminalOpen({ node: ${J(node.id)}, cols: 80, rows: 24, cwd: ${J(folder)} }).then((s) => s.id)`);
        await app.run(`(__pill.go({ project: null, screen: { kind: "terminal", node: ${J(node.id)}, session: ${J(fresh)} } }), true)`);
        await drawn(fresh);
        await sees(app, /\$ $/m);
        await typeLine(app, LINES);
        await sees(app, /line 60:/);
        remote(false);
        await app.until("/Watch only/.test(document.querySelector('.tm-view[data-active] .tm-strip')?.innerText ?? '')", 20_000);
        await sleep(400);
        const [strip, x, view, rows] = await Promise.all([boxOf(app, ".tm-view[data-active] .tm-strip"), boxOf(app, ".tm-view[data-active] .tm-x"), boxOf(app, ".tm-view[data-active]"), boxOf(app, ".tm-view[data-active] .xterm-screen")]);
        const facts = J({ strip, x, view, rows });
        assert.ok(strip.l >= view.l && strip.r <= view.r + 0.5 && strip.t >= view.t && strip.b <= view.b, `whole, in its pane: ${facts}`);
        assert.ok(rows.b <= view.b + 0.5, `the last line whole: ${facts}`);
        if (view.r - view.l <= 600) assert.ok(strip.b <= x.t && strip.b <= rows.t, `over no line: ${facts}`);
        await shot(app, `${device}-6-watch-only`);
        if (device === "phone") {
          // The narrowest phones: what it says and its button, whole, and no room asked for the rest.
          await sized(app, { width: 360, height: 780, finger });
          await sleep(500);
          const [pill, act, pane] = await Promise.all([".tm-view[data-active] .tm-strip", ".tm-view[data-active] .tm-strip .tm-pill", ".tm-view[data-active]"].map((q) => boxOf(app, q)));
          const said = J({ pill, act, pane });
          assert.ok(Math.abs(pill.l - pane.l - (pane.r - pill.r)) <= 1 && act.r <= pill.r, `as far from either edge: ${said}`);
          assert.deepEqual(await app.run("[...document.querySelectorAll('.tm-view[data-active] .tm-strip > *')].filter((e) => e.getClientRects().length && e.scrollWidth > Math.ceil(e.getBoundingClientRect().width)).map((e) => e.textContent)"), [], "nothing of it cut");
          await shot(app, "phone360-6-watch-only");
          await sized(app, { width, height, finger });
          await sleep(500);
        }
        remote(true);
        await app.until("!document.querySelector('.tm-view[data-active] .tm-strip')", 20_000);

        // Offline, the toast with a button (what Get clipboard brought: `getClipboard.ts`) stands clear of its bar. A phone
        // keeps the kit's place for words that go by themselves, over the header.
        await app.run(`__pill.showSync({ phase: "offline", initial: false }).then(() => (__pill.toast({ id: "terminal-clear", text: "Copied from Live studio", subtitle: "1 line · 19 B", icon: "i-copy", action: { label: "Paste", run() {} } }), true))`);
        await app.until("!!document.querySelector('.u-toast-item .u-toast-card') && !!document.querySelector('.sy-off')", 10_000);
        await sleep(700);
        const bar = await offBar(app);
        const card = await boxOf(app, ".u-toast-item .u-toast-card");
        assert.ok(card.t >= bar.b, `the toast under the offline bar: ${J({ card, bar })}`);
        await shot(app, `${device}-7-offline-toast`);
        await dismissed(app);
        await app.run("__pill.showSync(null).then(() => true)");

        // An address that names a folder is a new shell, from anywhere but a project's menu.
        const had = (await said(app)).length;
        await app.run(`(__pill.go({ project: null, screen: { kind: "terminal", node: ${J(node.id)}, cwd: ${J(folder)} } }), true)`);
        assert.ok(await until(async () => (await said(app)).length === had + 1, 15_000), "a new one");
        const made = await opened();
        assert.ok(made && made.id !== first && made.id !== fresh, J(made));

        // Ended: at the pane's foot, on a phone and in a narrow pane of Split as in a wide one.
        await drawn(made.id);
        await sees(app, /\$ $/m);
        if (!finger) {
          assert.ok(await press(app, ".tm-bar button", /^Split$/));
          await app.until("document.querySelectorAll('.tm-panes[data-split] .tm-pane:not([hidden]) .tm-view').length === 2", 20_000);
          await sleep(900);
        }
        await typeLine(app, "cat README.md; exit 3");
        await atFoot(app, device !== "tablet");
        await shot(app, `${device}-8-ended`);
        if (!finger) {
          assert.ok(await press(app, ".tm-bar button", /^Split$/));
          await app.until("document.querySelectorAll('.tm-pane:not([hidden]) .tm-view').length === 1", 5_000);
          await atFoot(app, false);
        }

        // Closed on another device while the page was elsewhere: a new one in the folder, never "No terminal open".
        await app.run(`(__pill.go({ project: null, screen: { kind: "terminal", node: ${J(node.id)}, session: ${J(first)} } }), true)`);
        await drawn(first);
        await menuOf(app, project, size);
        await key(app, "Escape", "Escape", 27);
        const gone = async () => {
          for (const s of await said(app)) await app.run(`__pill.the().terminalClose({ node: ${J(node.id)}, terminalId: ${J(s.id)} })`).catch(() => {});
          assert.ok(await until(async () => (await said(app)).length === 0, 10_000), "all closed");
        };
        await gone();
        await menuOf(app, project, size);
        await chosen(size);
        const anew = await opened();
        assert.ok(anew && ![first, fresh, made.id].includes(anew.id), `a new one: ${J(anew)}`);
        await drawn(anew.id);
        assert.deepEqual((await said(app)).map((s) => [s.id, s.cwd]), [[anew.id, folder]], "in its folder, and one alone");
        // Each size begins with none open, and the page with none listed.
        await gone();
        await app.run(`(__pill.go({ project: null, screen: { kind: "none" } }), true)`);
        await app.send("Page.reload", {});
        await app.until("typeof __pill !== 'undefined' && !!document.querySelector('.col') && __pill.the().status.caughtUp", 30_000);
        await app.run(KEYBOARD);
      });
    }

    assert.deepEqual(wrong(app), [], "nothing went wrong in the page");

    // Its machine away: the Terminal, and nothing asked of the machine.
    await node.stop();
    await app.until(`(__pill.the().row("health", "workspace")?.places ?? []).some((p) => p.id === ${J(node.id)} && !p.up)`, 60_000);
    await menuOf(app, project, SIZES[2]);
    await presses(app, true, `${MENU} .mi`, /^Terminal$/);
    await app.until("location.hash === '#/terminal'", 5_000);
  } catch (e) {
    console.log("page:", J(await app.run(`({ hash: location.hash, tm: document.querySelector('.tm-host')?.innerText.slice(0, 500) ?? null, toasts: [...document.querySelectorAll('.u-toast-item')].map((x) => x.textContent) })`).catch(String)));
    console.log("text:", J(await textOf(app, await activeKey(app).catch(() => null)).then((x) => x?.slice(-600), String)));
    console.log("said:", J((app.said ?? []).filter((x) => x.level === "error").slice(-20).map((x) => x.text.slice(0, 400))));
    throw e;
  } finally {
    await node?.stop().catch(() => {});
    await app.close();
  }
});

/**
 * Where the line that reads `line 60:` is, frame by frame, from now until `__fr.stop()`. As the deck goes down, one of its
 * keys is pressed once: `took` says whether it took the press, or let it have the focus.
 */
const FRAMES = `(() => {
  const fr = (globalThis.__fr = { on: true, seen: [], took: null, stop: () => ((fr.on = false), { seen: fr.seen, took: fr.took }) });
  const look = () => {
    const row = [...document.querySelectorAll('.tm-view[data-active] .xterm-rows > div')].find((d) => d.textContent.startsWith('line 60:'));
    const foot = document.querySelector('.tm-foot'), deck = document.querySelector('.tm-deck');
    fr.seen.push({ y: Math.round((row?.getBoundingClientRect().top ?? -1) * 10) / 10, moving: foot.dataset.moving ?? '' });
    const key = foot.dataset.moving === 'out' && fr.took === null && deck?.querySelector('.tm-set .tm-key[data-k]');
    if (!key) return;
    const at = { bubbles: true, cancelable: true, button: 0, pointerId: 77, pointerType: 'touch' };
    const free = key.dispatchEvent(new PointerEvent('pointerdown', at));
    fr.took = free || 'down' in key.dataset;
    window.dispatchEvent(new PointerEvent('pointerup', at));
  };
  // Once the frame is drawn, with all that was asked for in it.
  const step = () => (setTimeout(look, 0), fr.on && requestAnimationFrame(step));
  requestAnimationFrame(step);
  return true;
})()`;

/**
 * A phone's Home Screen app, as the page reads it before any of its code runs: headless Chrome cannot emulate
 * `display-mode`, so its answer is stood in. The app asks for the mode in code alone, no style sheet does.
 */
const INSTALLED = `(() => {
  const real = window.matchMedia.bind(window);
  window.matchMedia = (q) => (/display-mode:\\s*standalone/.test(q) ? { matches: true, media: q, onchange: null, addListener() {}, removeListener() {}, addEventListener() {}, removeEventListener() {}, dispatchEvent: () => false } : real(q));
  Object.defineProperty(navigator, "standalone", { get: () => true });
})();`;

test("a phone's Home Screen app: clear of the device's edges, no leap as the deck goes, no line moved by Reconnecting, a match as it comes", { skip: why || false, timeout: 400_000 }, async (t) => {
  // As a phone draws it: by the page, not by WebGL.
  const app = await withHubEnv({ PILL_HUB_FEATURES: "terminal" }, () => openApp({ width: 390, height: 844, listen: true, webgl: false, dist: DIST, signal: t.signal }));
  let node;
  let home;
  try {
    node = await liveNode(app, { relay: true, env: { SHELL: "/bin/bash" }, prepare: inHome((at) => (home = at)) });
    const folder = join(home, "orbit");
    const [project] = app.world.projects;
    for (const [name, args] of [["node.remote_commands_configure", { node: node.id, enabled: true }], ["project.set_sent", { project, sent: { folders: [{ path: folder, node: node.id }], credentials: [], connections: [] } }]]) assert.notEqual(cmd(app.hub, name, args)?.ok, false, name);
    const phone = { device: "phone", width: 390, height: 844, finger: true };
    await sized(app, phone);
    await app.send("Emulation.setEmulatedMedia", { features: [{ name: "hover", value: "none" }, { name: "pointer", value: "coarse" }, { name: "any-hover", value: "none" }, { name: "any-pointer", value: "coarse" }] });
    await app.send("Page.addScriptToEvaluateOnNewDocument", { source: INSTALLED });
    const edge = { top: 47, bottom: 34 };
    await app.send("Emulation.setSafeAreaInsetsOverride", { insets: edge });
    await app.send("Page.reload", {});
    await app.until("typeof __pill !== 'undefined' && !!document.querySelector('.col') && __pill.the().status.caughtUp", 30_000);
    await app.run(KEYBOARD);
    await app.run("(globalThis.__PILL_MOTION__ = true, delete document.documentElement.dataset.uStill, true)");
    assert.deepEqual(await app.run("[matchMedia('(display-mode: standalone)').matches, matchMedia('(pointer: coarse)').matches, navigator.standalone]"), [true, true, true]);

    await menuOf(app, project, phone);
    await presses(app, true, `${MENU} .mi`, /^Terminal$/);
    const at = await until(() => addressed(app), 30_000);
    assert.ok(at, "a terminal shown");
    const k = `${at.node}/${at.id}`;
    assert.ok(await until(async () => (await textOf(app, k)) !== null, 20_000));
    assert.equal((await said(app)).find((s) => s.id === at.id)?.cwd, folder);
    await sees(app, /orbit \$ $/m);
    await typeLine(app, LINES);
    await sees(app, /line 60:/);
    await app.run("(__kb.on = true, true)");
    await still(app);
    const rows = () => app.run(`__pillTerminals[${J(k)}].size().rows`);

    // The deck up and down over a full terminal, frame by frame.
    await app.until("!!document.querySelector('.tm-slot[data-kept]')", 10_000);
    const frames = async (press) => {
      await app.run(FRAMES);
      await sleep(80);
      await keyTap(app, press);
      await sleep(700);
      const { seen: all, took } = await app.run("__fr.stop()");
      const seen = all.filter((f) => f.y >= 0);
      const total = seen.at(-1).y - seen[0].y;
      const steps = seen.slice(1).map((f, i) => Math.round((f.y - seen[i].y) * 10) / 10);
      const last = seen.findLastIndex((f) => f.moving);
      return { took, total, steps, moving: seen.filter((f) => f.moving).length, back: Math.max(0, ...steps.map((d) => -d * Math.sign(total))), landing: Math.abs(steps[last] ?? 0) };
    };
    let pressed = 0;
    for (let round = 0; round < 3; round++) {
      const up = await frames("controls");
      await still(app);
      const deckRows = await rows();
      const down = await frames("lower");
      await still(app);
      console.log(`deck ${round + 1}: up ${J(up.steps.filter(Boolean))} down ${J(down.steps.filter(Boolean))}`);
      assert.ok(up.total < -100 && down.total > 100, `the line goes up and down with the deck: ${up.total} ${down.total}`);
      assert.ok((await rows()) > deckRows, "fitted again");
      for (const [way, f] of [["up", up], ["down", down]]) {
        assert.ok(f.back <= 1, `${way}, no frame back the other way: ${J(f.steps)}`);
        // A busy machine may draw a frame or two of a slide, and then has nothing to say of the last.
        if (f.moving >= 4) assert.ok(f.landing <= Math.abs(f.total) * 0.4, `${way}, no leap where it ends: ${f.landing} of ${f.total}: ${J(f.steps)}`);
      }
      assert.notEqual(down.took, true, "a deck on its way down takes no press");
      pressed += down.took === false ? 1 : 0;
    }

    assert.ok(pressed > 0, "a key was pressed as the deck went down");

    // Nothing under the device's own edges, sideways or down.
    const [bar, foot] = await Promise.all([boxOf(app, ".tm-bar .tm-sess"), boxOf(app, ".tm-foot .tm-key")]);
    assert.ok(bar.t >= edge.top && foot.b <= 844 - edge.bottom, `clear of the edges: ${J({ bar, foot })}`);
    assert.deepEqual(await faults(app), []);

    // Its machine away for a moment: said over the lines, and none of them moves.
    const stood = async () => J([await boxOf(app, ".tm-view[data-active] .tm-x"), await rows()]);
    const was = await stood();
    node.cut();
    await app.until("/Reconnecting/.test(document.querySelector('.tm-view[data-active] .tm-strip')?.innerText ?? '')", 60_000);
    await sleep(300);
    assert.equal(await stood(), was, "Reconnecting moves nothing");
    node.mend();
    await app.until("!document.querySelector('.tm-view[data-active] .tm-strip')", 90_000);
    assert.equal(await stood(), was);

    // Offline: the page's bar, in the page.
    await app.run(`__pill.showSync({ phase: "offline", initial: false }).then(() => true)`);
    await offBar(app);
    await app.run("__pill.showSync(null).then(() => true)");
    await app.until("![...document.querySelectorAll('.sy-off')].some((b) => b.getClientRects().length)", 10_000);

    // Looked for before it is there, then said by the shell: marked as any match is.
    await typeLine(app, "clear; sleep 3; echo ze''bra");
    const picked = () => app.run(`({ said: document.querySelector(".tm-find-n")?.textContent.trim(), ...__pillTerminals[${J(k)}].selected() })`);
    assert.ok(await tap(app, ".tm-bar button", /^Find$/));
    await app.until("document.activeElement?.classList.contains('tm-find-i')", 5_000);
    await app.send("Input.insertText", { text: "zebra" });
    await until(async () => (await picked()).said === "0/0", 2_000, 50);
    const none = await picked();
    assert.deepEqual([none.said, none.word ?? null], ["0/0", null], J(none));
    assert.ok(await until(async () => (await picked()).said === "1/1", 10_000), J(await picked()));
    const found = await picked();
    assert.equal(found.text, "zebra");
    assert.ok(found.word && found.ground === found.focused && found.ground !== none.ground, `on Find's blue, in the ground's colour: ${J(found)}`);
    assert.ok(await tap(app, ".tm-find button", /^Close find$/));
    await app.until("!document.querySelector('.tm-find')", 5_000);
    const shut = await picked();
    assert.deepEqual([shut.text, shut.word ?? null, shut.ground], ["", null, none.ground], "and nothing of it left");

    await typeLine(app, "exit");
    await atFoot(app, true);
    assert.deepEqual(wrong(app), [], "nothing went wrong in the page");
  } catch (e) {
    console.log("page:", J(await app.run(`({ hash: location.hash, tm: document.querySelector('.tm-host')?.innerText.slice(0, 500) ?? null })`).catch(String)));
    console.log("said:", J(wrong(app).slice(-20)));
    throw e;
  } finally {
    await node?.stop().catch(() => {});
    await app.close();
  }
});

/**
 * The line to the hub gone for good while `then` runs, and back: the hub's process paused, so its socket hears nothing and
 * none opens in its place. The page is on the hub's own computer (`hubIsThisComputer`, src/shell/link.ts), where the
 * device's word on its network counts for nothing: Offline is said once the line has been down 20 s (`LONG_DOWN_MS`,
 * src/shell/hub.ts), and not before.
 */
async function lineGone(app, then) {
  const says = (event) => app.run(`(window.dispatchEvent(new Event(${J(event)})), true)`);
  const pid = hubPid(app.hub);
  process.kill(pid, "SIGSTOP");
  try {
    // A network back has the page ask the line whether it still answers; one that spoke a moment ago is not asked.
    await sleep(1_800);
    await says("online");
    // Its answer waited for (4 s, at most 15 s on a slow line), then the 20 s.
    await app.until("__pill.the().status.line !== 'open' && [...document.querySelectorAll('.sy-off')].some((b) => b.getClientRects().length)", 45_000);
    await sleep(500);
    await then();
  } finally {
    process.kill(pid, "SIGCONT");
    await says("online").catch(() => {});
  }
  await app.until("__pill.the().status.line === 'open' && ![...document.querySelectorAll('.sy-off')].some((b) => b.getClientRects().length)", 60_000);
  await app.until("!document.querySelector('.tm-view[data-active] .tm-strip')", 60_000);
  await sleep(1_000);
}

test("the line gone and back under a full-screen program: not a line of it lost; its last ones in sight meanwhile, a short shell's first", { skip: why || false, timeout: 900_000 }, async (t) => {
  const app = await withHubEnv({ PILL_HUB_FEATURES: "terminal" }, () => openApp({ width: 1440, height: 900, listen: true, webgl: false, dist: DIST, signal: t.signal }));
  let node;
  try {
    node = await liveNode(app, { env: { SHELL: "/bin/bash" }, prepare: inHome(() => {}) });
    assert.notEqual(cmd(app.hub, "node.remote_commands_configure", { node: node.id, enabled: true })?.ok, false);
    await app.run(KEYBOARD);
    for (const size of SIZES) {
      await t.test(size.device, async () => {
        await sized(app, size);
        await app.run(`(__pill.go({ project: null, screen: { kind: "none" } }), true)`);
        await sleep(400);
        await app.run(`(__pill.go({ project: null, screen: { kind: "terminal", node: ${J(node.id)} } }), true)`);
        const at = await until(() => addressed(app), 30_000);
        assert.ok(at, "a terminal shown");
        const k = `${at.node}/${at.id}`;
        await sees(app, /\$ $/m);
        const lines = () => app.run(`__pillTerminals[${J(k)}].lines()`);
        const cells = () => app.run(`(({ cols, rows, cellH, sent }) => ({ cols, rows, cellH, sent }))(__pillTerminals[${J(k)}].size())`);
        /** Where its rows stand in its pane: how many are over its top, and how much of the last is under its foot. */
        const stands = async () => {
          const [x, screen, { cellH }] = await Promise.all([boxOf(app, ".tm-view[data-active] .tm-x"), boxOf(app, ".tm-view[data-active] .xterm-screen"), cells()]);
          return { room: x.b - x.t, over: Math.round(((x.t - screen.t) / cellH) * 100) / 100, under: Math.round((screen.b - x.b) * 10) / 10, cellH };
        };
        if (size.finger) {
          await app.run("(__kb.on = true, true)");
          await app.until("!!document.querySelector('.tm-slot[data-kept]')", 10_000);
          await still(app);
        }
        await sleep(600);
        for (const how of ["mid", "last", "plain"]) {
          await typeLine(app, `clear; bash ~/full.sh ${how}`);
          await sees(app, /STATUS of \d+$/m);
          await sleep(400);
          const [was, fit, stood] = [await lines(), await cells(), await stands()];
          assert.equal(was.filter((l) => /^(row \d+|STATUS) of/.test(l)).length, fit.rows, `drawn whole: ${J(was)}`);
          assert.equal(stood.over, 0);
          await lineGone(app, async () => {
            const covered = async (when) => {
              const now = await stands();
              assert.deepEqual([await lines(), (await cells()).rows], [was, fit.rows], `${how}, ${when}: as it was`);
              assert.ok(now.room < stood.room - 30, `${how}, ${when}: the bar takes its room: ${J({ stood, now })}`);
              assert.ok(now.over >= 1 && Number.isInteger(now.over) && now.under <= 0.5 && now.under > -now.cellH, `${how}, ${when}: its last rows in sight, whole ones over its top: ${J(now)}`);
            };
            await covered("offline");
            if (!size.finger || how === "plain") return;
            // The deck up and down meanwhile takes and gives back its room, and no line.
            await toDeck(app);
            await covered("the deck up");
            await keyTap(app, "lower");
            await still(app);
            await covered("the deck down");
          });
          assert.deepEqual(await lines(), was, `${how}: every line as it was`);
          assert.deepEqual([await cells(), await stands()], [fit, stood], `${how}: its size, and where it stands`);
          await focusPane(app);
          await key(app, "x", "KeyX", 88, 0, "x");
          await sees(app, /HERE told/);
          const said = await lines();
          const here = said.findIndex((l) => l.includes("HERE told"));
          assert.deepEqual([here - (said.length - fit.rows), said[here]], [how === "last" ? fit.rows - 1 : Math.floor(fit.rows / 2) - 1, "HERE told 0"], `${how}: the cursor where it was, and no other size heard of`);
          await key(app, "x", "KeyX", 88, 0, "x");
          await sees(app, /\$ $/m);
        }
        // A shell with room to spare stands under the bar, its first line in sight.
        await typeLine(app, "clear; echo FIRST");
        await sees(app, /^FIRST$/m);
        await lineGone(app, async () => assert.equal((await stands()).over, 0, "its first line under the bar"));
        // The room really another by the time it is back: fitted to it, and its shell told.
        if (size.device !== "desktop") return;
        const { rows } = await cells();
        await lineGone(app, () => sized(app, { ...size, height: size.height - 200 }));
        assert.ok(await until(async () => ((z) => z.rows < rows && z.sent?.rows === z.rows)(await cells()), 5_000), J(await cells()));
        await typeLine(app, "stty size");
        await sees(app, new RegExp(`^${(await cells()).rows} ${(await cells()).cols}$`, "m"));
      });
    }
    assert.deepEqual(wrong(app).filter((x) => !/WebSocket/.test(x)), [], "nothing went wrong in the page");
  } catch (e) {
    console.log("page:", J(await app.run(`({ hash: location.hash, line: __pill.the().status.line, tm: document.querySelector('.tm-host')?.innerText.slice(0, 700) ?? null })`).catch(String)));
    console.log("said:", J(wrong(app).slice(-20)));
    throw e;
  } finally {
    await node?.stop().catch(() => {});
    await app.close();
  }
});

/** Where the line that reads `line 60:` is in each pane on screen, frame by frame, from now until `__two()`. */
const BOTH = `(() => {
  const seen = [];
  let on = true;
  globalThis.__two = () => ((on = false), seen);
  const look = () => seen.push({ moving: document.querySelector('.tm-foot').dataset.moving ?? '', y: [...document.querySelectorAll('.tm-pane:not([hidden]) .xterm-rows')].map((r) => Math.round(([...r.children].find((d) => d.textContent.startsWith('line 60:'))?.getBoundingClientRect().top ?? -1) * 10) / 10) });
  const step = () => (setTimeout(look, 0), on && requestAnimationFrame(step));
  requestAnimationFrame(step);
  return true;
})()`;
test("an iPad's Split: the lines of both panes go up and down with the deck, frame for frame", { skip: why || false, timeout: 300_000 }, async (t) => {
  const app = await withHubEnv({ PILL_HUB_FEATURES: "terminal" }, () => openApp({ width: 1376, height: 1032, listen: true, webgl: false, dist: DIST, signal: t.signal }));
  let node;
  try {
    node = await liveNode(app, { env: { SHELL: "/bin/bash" }, prepare: inHome(() => {}) });
    assert.notEqual(cmd(app.hub, "node.remote_commands_configure", { node: node.id, enabled: true })?.ok, false);
    await sized(app, { width: 1376, height: 1032, finger: true });
    await app.run(KEYBOARD);
    await app.run("(globalThis.__PILL_MOTION__ = true, delete document.documentElement.dataset.uStill, true)");
    await app.run(`(__pill.go({ project: null, screen: { kind: "terminal", node: ${J(node.id)} } }), true)`);
    assert.ok(await until(() => addressed(app), 30_000), "a terminal shown");
    await sees(app, /\$ $/m);
    await typeLine(app, LINES);
    await sees(app, /line 60:/);
    assert.ok(await tap(app, ".tm-bar button", /^Split$/), "Split is there for a finger");
    await app.until("document.querySelectorAll('.tm-panes[data-split] .tm-pane:not([hidden]) .tm-view').length === 2", 20_000);
    await sleep(900);
    // The keyboard stays in the first one until the second is asked for.
    await app.run("(document.querySelector('.tm-pane[data-slot=\"1\"] .xterm-helper-textarea').focus(), true)");
    await app.until("!!document.querySelector('.tm-pane[data-slot=\"1\"] .tm-view[data-active]')", 5_000);
    await typeLine(app, LINES);
    await app.until("[...document.querySelectorAll('.tm-pane:not([hidden]) .xterm-rows')].every((r) => r.textContent.includes('line 60:'))", 20_000);
    await app.run("(__kb.on = true, true)");
    await app.until("!!document.querySelector('.tm-slot[data-kept]')", 10_000);
    await still(app);
    for (let round = 0; round < 2; round++) {
      for (const [press, way] of [["controls", -1], ["lower", 1]]) {
        await app.run(BOTH);
        await sleep(80);
        await keyTap(app, press);
        await sleep(700);
        const seen = await app.run("__two()");
        console.log(`${press} ${round + 1}: ${J(seen.filter((f) => f.moving).map((f) => f.y))}`);
        assert.ok(seen.every((f) => f.y.length === 2 && f.y.every((y) => y >= 0)), "the line in sight in both");
        assert.ok((seen.at(-1).y[0] - seen[0].y[0]) * way > 100, `it goes with the deck: ${J([seen[0], seen.at(-1)])}`);
        for (const f of seen) assert.ok(Math.abs(f.y[0] - f.y[1]) <= 1, `${press}, the two together: ${J(f)}`);
        await still(app);
      }
    }
    assert.deepEqual(wrong(app), [], "nothing went wrong in the page");
  } finally {
    await node?.stop().catch(() => {});
    await app.close();
  }
});

test("a member whose hub does not offer the Terminal has none of it in a project's menu", { skip: why || false, timeout: 180_000 }, async (t) => {
  const app = await withHubEnv({ PILL_HUB_FEATURES: "-terminal" }, () => openApp({ width: 1440, height: 900, signal: t.signal }));
  try {
    for (const size of SIZES) {
      await sized(app, size);
      await sleep(400);
      const items = await menuOf(app, app.world.projects[0], size);
      assert.deepEqual(items.slice(items.indexOf("Settings")), ["Settings", "Message board", "Pause", "Stop"], `${size.device}: ${J(items)}`);
      await key(app, "Escape", "Escape", 27);
      await app.until(`!document.querySelector('${MENU}')`, 5_000);
    }
  } finally {
    await app.close();
  }
});
