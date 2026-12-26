// The Terminal in a cloud thread sandbox (Wave 2.1b), in the built app against a real hub, a real sandbox link and a real
// `pill-node sandbox-server` with a real PTY (`live-sandbox.mjs`; only the provider is stood in for), beside a machine:
// - Settings, a sandbox's page, reached by its row in a provider's Active list (which says nothing of a terminal): its
//   Terminal row leads there where its link takes terminals, by the link's own id (two threads of one name, each its own),
//   and says Disconnected on one that runs with its link away; a phone's row has Open in Terminal in its More too;
// - `#/terminal`: the picker's Cloud sandboxes, by name, project and kind, only those a terminal opens in now; a shell
//   opened there runs in the sandbox, its tab by the sandbox's name, whole while there is room, and never an id;
// - its link dropped: Reconnecting, off the picker, its tab kept; back, what it missed is drawn, and copies nothing (M2);
//   a tab closed while its machine is away goes at once, with no error, and its shell is ended once that is back, with
//   the Terminal open or left (N2);
// - a terminal closed on another device keeps its tab and how it ended, past the lists read every 15 s and tab to tab (M4);
// - a sandbox that is away says Offline by its name when its address is opened, and a machine that does not answer No answer.
// With PILL_TERMINAL_SHOTS set, pictures of Settings and the picker (Desktop 1440x900, Tablet 834x1194 and Phone 390x844
// by a finger, Dark and Light) are written there.

import { test } from "node:test";
import assert from "node:assert/strict";
import { mkdirSync, rmSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { openApp } from "./browser.mjs";
import { cmd, liveNode, missing, rows, sleep } from "./integrations-live-node.mjs";
import { keptAway, listed, liveSandbox, serverLog, withSandboxHub } from "./live-sandbox.mjs";
import { activeKey, addressed, frame, key, press, sees, sized, tap, textOf, themed, typeLine, until } from "./terminal-page.mjs";

const J = JSON.stringify;
const why = missing();
const step = (what) => console.log(`step: ${what}`);
const SHOTS = process.env.PILL_TERMINAL_SHOTS || "";
if (SHOTS) mkdirSync(SHOTS, { recursive: true });
const TITLE = "Build the landing page";
const NOD = /nod_[0-9A-Z]{6,}/;

test("a cloud sandbox: opened from Settings and the picker by its link alone, Disconnected while it is away, back with nothing copied, a close while it is away, one closed elsewhere kept", { skip: why || false, timeout: 900_000 }, async (t) => {
  const ground = await withSandboxHub(() => openApp({ signal: t.signal, width: 1440, height: 900, listen: true, webgl: true }));
  const { app } = ground;
  let live;
  let node;
  const shots = [];
  const picture = async (name, facts) => {
    if (!SHOTS) return;
    await sleep(500);
    const file = join(SHOTS, `sbx-${String(shots.length + 1).padStart(2, "0")}-${name}.png`);
    await app.shot(file);
    shots.push({ file, ...facts });
  };
  const go = (screen) => app.run(`(__pill.go({ project: null, screen: ${J(screen)} }), true)`);
  const strip = () => app.run(`document.querySelector('.tm-strip')?.innerText.replace(/\\s+/g, ' ').trim() ?? ''`);
  const tabs = () => app.run(`[...document.querySelectorAll('.tm-tab .tm-tab-b')].map((b) => b.getAttribute('title'))`);
  /** What a toast says of a terminal that could not be asked (a turn of the demo's own may say something else meanwhile). */
  const toasts = () => app.run(`[...document.querySelectorAll('.u-toast-item')].map((t) => t.textContent.trim()).filter((t) => /offline|answer|dropped|went away|not found|Closed/i.test(t))`);
  try {
    node = await liveNode(app);
    assert.notEqual(cmd(app.hub, "node.remote_commands_configure", { node: node.id, enabled: true })?.ok, false, "remote commands on");
    const project = rows(app.hub, "project").find((p) => app.world.projects?.includes(p.id)) ?? rows(app.hub, "project")[0];
    step("a thread's turn makes its sandbox; the hub lists its link");
    live = await liveSandbox(ground, { title: TITLE, project: project.id });
    // Of the same name as the live one, so only the link tells them apart; and one asleep.
    const away = keptAway(app.hub, { provider: live.provider, title: TITLE, project: project.id });
    const items = listed(app.hub, live.provider);
    const said = (id) => ((s) => s && [s.state, s.node_id, s.terminal_pty, s.can_wake])(items.find((s) => s.id === id));
    assert.deepEqual(said(live.sandbox), ["running", live.node, true, false], `the live one: ${J(items)}`);
    assert.deepEqual(said(away.sandbox), ["running", away.node, false, false], `the one away: ${J(items)}`);

    step("Settings: the list says what each is and how it runs, and nothing of a terminal");
    const provider = { kind: "settings-page", area: "places", path: ["sandboxes", live.provider] };
    const TABLE = "document.querySelector('.us-page table.sbxa')";
    const table = () => app.run(`(() => { const t = ${TABLE}; return t && { head: [...t.querySelectorAll('thead th')].filter((h) => h.getClientRects().length).map((h) => h.textContent.trim()), rows: [...t.querySelectorAll('tbody tr')].map((r) => ({ name: r.querySelector('th').textContent.trim(), whole: r.querySelector('th').scrollWidth <= r.querySelector('th').clientWidth, cells: [...r.querySelectorAll('td:not(.end)')].map((c) => c.textContent.trim()), buttons: r.querySelectorAll('button').length })) }; })()`);
    const listedBoth = (ms = 30_000) => until(async () => ((x) => (x?.rows.length === 2 ? x : null))(await table()), ms);
    const COLS = ["Name", "Type", "State", "CPU", "RAM"];
    await go(provider);
    const got = await listedBoth();
    assert.ok(got, `the Active list: ${J(await table())}`);
    assert.deepEqual(got.head, COLS);
    for (const r of got.rows) assert.deepEqual([r.name, r.cells[0], r.cells[1], r.buttons], [TITLE, "Thread", "Running", 1], `its page is a row's one press: ${J(r)}`);
    assert.doesNotMatch(await app.run("document.querySelector('.us-page').innerText"), NOD, "no link's id is shown");

    step("each one's page");
    await go({ ...provider, path: ["sandboxes", live.provider, away.sandbox] });
    const rowOf = (name) => app.run(`(() => { const l = [...document.querySelectorAll('.us-page .us-rows > li')].find((l) => l.querySelector('.us-row-n')?.textContent.trim() === ${J(name)}); return l && { value: l.querySelector('.us-row-v')?.textContent.trim() ?? '', button: l.querySelector('button')?.textContent.trim() ?? null }; })()`);
    assert.deepEqual(await until(() => rowOf("Terminal"), 15_000), { value: "Disconnected", button: null });
    await go({ ...provider, path: ["sandboxes", live.provider, live.sandbox] });
    const TO_TERMINAL = ".us-page .us-rows button.us-row";
    const ready = () => until(async () => ((r) => r?.value === "Ready" && r.button)(await rowOf("Terminal")), 15_000);
    assert.ok(await ready(), `the live one's page: ${J(await rowOf("Terminal"))}`);
    assert.ok(await press(app, TO_TERMINAL, /^Terminal\s*Ready$/), "pressed on its page");
    const first = await until(() => addressed(app), 60_000);
    assert.equal(first?.node, live.node, `a terminal in that very sandbox: ${await app.run("location.hash")}`);
    const k1 = `${first.node}/${first.id}`;
    assert.ok(await until(async () => (await textOf(app, k1)) !== null, 20_000), "drawn");
    await typeLine(app, "echo HOME_IS_$HOME");
    await sees(app, new RegExp(`HOME_IS_${live.home.replace(/[.*+?^${}()|[\]\\]/g, "\\$&")}`));
    assert.match((await tabs())[0], new RegExp(`^${TITLE}, \\S+, `), `its tab by the sandbox's name: ${J(await tabs())}`);
    assert.doesNotMatch(await app.run("document.querySelector('.tm-host').innerText"), NOD);

    step("from the list: its row, its page, a second shell in the same sandbox");
    await go(provider);
    await listedBoth();
    // Of two with one name, the live one alone has its size read.
    assert.ok(await until(() => app.run(`(() => { const r = [...${TABLE}.querySelectorAll('tbody tr')].find((r) => /%/.test(r.textContent)); r?.querySelector('button').click(); return !!r; })()`), 30_000), "its row");
    assert.ok(await ready(), `its page: ${J(await rowOf("Terminal"))}`);
    assert.ok(await press(app, TO_TERMINAL, /^Terminal\s*Ready$/), "pressed on its page");
    const second = await until(async () => ((a) => (a && a.id !== first.id ? a : null))(await addressed(app)), 60_000);
    assert.equal(second?.node, live.node);

    step("the picker: Machines, then Cloud sandboxes, the live one alone, with its project and, of several, its provider");
    await until(async () => (await tabs()).length === 2, 20_000);
    const names = await app.run(`[...document.querySelectorAll('.tm-tab .tm-words > span:first-child')].map((w) => [w.textContent, w.scrollWidth <= w.clientWidth])`);
    assert.deepEqual(names, [[TITLE, true], [TITLE, true]], `two tabs: each name is read whole: ${J(names)}`);
    const MENU = "[data-slot=menu-content]:popover-open";
    const menu = async () => {
      assert.ok(await press(app, ".tm-new", /New terminal/), "+ New terminal");
      await app.until(`!!document.querySelector('${MENU}')`, 5_000);
      return until(async () => ((l) => (l.some((x) => x.group === "Cloud sandboxes") ? l : null))(await app.run(`[...document.querySelectorAll('${MENU} [role=menuitem]')].map((m) => ({ name: m.querySelector('.u-menu-l').firstChild.textContent.trim(), sub: m.querySelector('.u-menu-s')?.textContent.trim() ?? '', group: m.closest('.u-menu-gp')?.querySelector('.u-menu-g')?.textContent.trim() ?? '' }))`)), 30_000);
    };
    const picks = await menu();
    const boxes = picks?.filter((p) => p.group === "Cloud sandboxes");
    assert.deepEqual(boxes, [{ name: TITLE, sub: `${project.name} \u00b7 Mock Cloud`, group: "Cloud sandboxes" }], `only the one that takes a terminal: ${J(picks)}`);
    assert.ok(picks.findIndex((p) => p.name === "Live studio") < picks.findIndex((p) => p.name === TITLE), "machines first");
    assert.deepEqual(picks.find((p) => p.name === "Live studio"), { name: "Live studio", sub: "", group: "Machines" }, "one that is ready is its name alone");
    assert.deepEqual([...new Set(picks.map((p) => p.group))], ["Machines", "Cloud sandboxes"], `each kind once, a machine with something in the way among the machines: ${J(picks)}`);
    await app.run(`([...document.querySelectorAll('${MENU} [role=menuitem]')].find((m) => /Mock Cloud/.test(m.textContent)).click(), true)`);
    const third = await until(async () => ((a) => (a && ![first.id, second.id].includes(a.id) ? a : null))(await addressed(app)), 60_000);
    assert.equal(third?.node, live.node, "picked: opened there by its link");
    const k3 = `${third.node}/${third.id}`;
    assert.ok(await until(async () => (await textOf(app, k3)) !== null, 20_000), "drawn");

    step("put back, and asked for again before what was kept is drawn: fitted all the same (M2)");
    const cols3 = () => app.run(`globalThis.__pillTerminals?.[${J(k3)}]?.size().cols ?? 0`);
    const wide3 = await until(cols3, 10_000);
    await go({ kind: "terminal", node: first.node, session: first.id });
    assert.ok(await until(async () => (await activeKey(app)) === k1, 1_000, 20), "another tab");
    await app.send("Emulation.setDeviceMetricsOverride", { width: 1000, height: 900, deviceScaleFactor: 0, mobile: false });
    // As its pane has it (the test hook is set in that same step), it is asked for again, and its machine does not answer.
    await app.run(`(() => {
      const p = __pill.the(), real = p.terminalAsk, all = globalThis.__pillTerminals;
      let it;
      globalThis.__unanswered = 0;
      globalThis.__answer = () => { p.terminalAsk = real; p.resubscribeTerminals(); };
      Object.defineProperty(all, ${J(k3)}, { configurable: true, enumerable: true, get: () => it, set: (v) => {
        it = v;
        p.terminalAsk = () => (globalThis.__unanswered++, new Promise(() => {}));
        p.resubscribeTerminals();
      } });
      __pill.go({ project: null, screen: ${J({ kind: "terminal", node: third.node, session: third.id })} });
      return true;
    })()`);
    assert.ok(await until(async () => ((n) => n > 1 && n < wide3 - 20)(await cols3()), 10_000), `fitted with no answer yet: ${wide3} then ${await cols3()}`);
    assert.ok((await app.run("globalThis.__unanswered")) > 0, "it was asked for again");
    assert.equal(await app.run(`globalThis.__pillTerminals[${J(k3)}].replaying()`), true, "and what it missed is still to come");
    await app.run("(globalThis.__answer(), true)");
    assert.ok(await until(() => app.run(`globalThis.__pillTerminals[${J(k3)}].replaying() === false`), 10_000), "answered: live again");
    await app.send("Emulation.setDeviceMetricsOverride", { width: 1440, height: 900, deviceScaleFactor: 0, mobile: false });
    assert.ok(await until(async () => (await cols3()) === wide3, 10_000), `and to the wider one: ${await cols3()}`);

    step("its link dropped: Reconnecting, its tabs kept past the lists; Disconnected in Settings; off the picker");
    await app.run(`(() => { globalThis.__copied = []; Object.defineProperty(navigator, "clipboard", { configurable: true, value: { readText: async () => "", writeText: async (t) => void globalThis.__copied.push(t) } }); return true; })()`);
    const osc = (w) => `printf '\\033]52;c;${Buffer.from(w).toString("base64")}\\007'`;
    await typeLine(app, `${osc("live one")}; echo COPIED_$((40+1))`);
    await sees(app, /COPIED_41/);
    assert.deepEqual(await until(async () => ((c) => (c.length ? c : null))(await app.run("globalThis.__copied")), 5_000), ["live one"], "live, a program may copy");
    await typeLine(app, `sleep 8; ${osc("missed one")}; echo MISSED_$((40+2))`);
    await sleep(500);
    await live.drop();
    assert.ok(await until(async () => /Reconnecting/.test(await strip()), 30_000), `Reconnecting: ${await strip()}`);
    // Past two lists (15 s), which leave out a sandbox that is away.
    await sleep(36_000);
    assert.equal((await tabs()).length, 3, `its tabs stay: ${J(await tabs())}`);
    assert.doesNotMatch((await textOf(app, k3)) ?? "", /MISSED_42/);

    step("put back at once while it is being asked for again, in a narrower window: fitted all the same (R4), and Reconnecting (M3)");
    await app.run("(__pill.the().resubscribeTerminals(), true)");
    await go({ kind: "terminal", node: first.node, session: first.id });
    assert.ok(await until(async () => (await activeKey(app)) === k1, 1_000, 20), "another tab");
    await app.send("Emulation.setDeviceMetricsOverride", { width: 1000, height: 900, deviceScaleFactor: 0, mobile: false });
    await go({ kind: "terminal", node: third.node, session: third.id });
    assert.ok(await until(async () => ((n) => n > 1 && n < wide3 - 20)(await cols3()), 10_000), `fitted while its machine is away: ${wide3} then ${await cols3()}`);
    assert.equal(await strip(), "Reconnecting", "it says its machine is away, as it did before it was put back");
    assert.equal(await app.run(`globalThis.__pillTerminals[${J(k3)}].replaying()`), true, "what it missed is still to come, as output from before");
    await app.send("Emulation.setDeviceMetricsOverride", { width: 1440, height: 900, deviceScaleFactor: 0, mobile: false });
    assert.ok(await until(async () => (await cols3()) === wide3, 10_000), `and to the wider one: ${await cols3()}`);

    step("closed while it is away (N2): asked, then gone at once with no error");
    await go({ kind: "terminal", node: second.node, session: second.id });
    await until(async () => (await activeKey(app)) === `${second.node}/${second.id}`, 10_000);
    assert.ok(await press(app, ".tm-tab[data-on] .tm-tab-x", /Close/), "its ×");
    await app.until("!!document.querySelector('.u-confirm')", 10_000);
    assert.match(await app.run("document.querySelector('.u-confirm').innerText"), new RegExp(`Status\\s+Unknown[\\s\\S]*Sandbox\\s+${TITLE}`));
    assert.ok(await press(app, ".u-confirm button", /^Close$/), "Close");
    assert.ok(await until(async () => (await tabs()).length === 2, 10_000), `its tab went: ${J(await tabs())}`);
    assert.equal(await app.run("!!document.querySelector('.u-confirm')"), false);
    assert.deepEqual(await toasts(), [], "no error said");

    step("back with the thread's next turn: what was missed is drawn once and copies nothing (M2); the closed one is ended there");
    await go({ kind: "terminal", node: third.node, session: third.id });
    await live.dial();
    assert.ok(await until(async () => /MISSED_42/.test((await textOf(app, k3)) ?? "") && (await strip()) === "", 60_000), `back: ${await strip()} ${(await textOf(app, k3))?.slice(-400)}`);
    await sleep(500);
    assert.deepEqual(await app.run("globalThis.__copied"), ["live one"], "a copy from while it was away is not made now");
    await typeLine(app, `${osc("after")}; echo AFTER_$((40+3))`);
    await sees(app, /AFTER_43/);
    assert.deepEqual(await until(async () => ((c) => (c.length > 1 ? c : null))(await app.run("globalThis.__copied")), 5_000), ["live one", "after"], "live again");
    const there = () => app.run(`__pill.the().terminalList(${J(live.node)}).then((g) => g.sessions.map((s) => s.id).sort())`);
    assert.ok(await until(async () => J(await there()) === J([first.id, third.id].sort()), 40_000, 1_000), `the closed one is ended in the sandbox: ${J(await there())}`);
    assert.equal((await tabs()).length, 2, "and its tab never came back");

    step("closed on another device (M4): its tab and how it ended stay past the lists, and tab to tab, with its output");
    await app.run(`(() => { const p = __pill.the(); return p.request({ op: "get", req: p.nextReq++, ask: { what: "terminal_close", node: ${J(third.node)}, terminal_id: ${J(third.id)} } }).then(() => true); })()`);
    await app.until("!!document.querySelector('.tm-exit')", 10_000);
    await sleep(36_000);
    assert.equal((await tabs()).length, 2, `still a tab: ${J(await tabs())}`);
    assert.match(await app.run("document.querySelector('.tm-exit').innerText"), /^\s*Closed\s+Restart\s+Close/, "closed, not a clean exit");
    await go({ kind: "terminal", node: first.node, session: first.id });
    await until(async () => (await activeKey(app)) === k1, 10_000);
    await sleep(3_000);
    await go({ kind: "terminal", node: third.node, session: third.id });
    await app.until("!!document.querySelector('.tm-exit')", 10_000);
    assert.ok(await until(async () => /AFTER_43/.test((await textOf(app, k3)) ?? ""), 10_000), "its output is still there to read");
    assert.equal(await strip(), "", "and nothing over it");

    step("its sandbox away: the ended one asks nothing, and still fits its pane (P2-1)");
    await go({ kind: "terminal", node: live.node });
    const fourth = await until(async () => ((a) => (a && ![first.id, third.id].includes(a.id) ? a : null))(await addressed(app)), 60_000);
    assert.equal(fourth?.node, live.node);
    await until(async () => (await textOf(app, `${fourth.node}/${fourth.id}`)) !== null, 20_000);
    await live.drop();
    assert.ok(await until(async () => /Reconnecting/.test(await strip()), 30_000), `Reconnecting: ${await strip()}`);
    await app.run(`(() => { const p = __pill.the(), real = p.terminalAsk; globalThis.__subs = []; p.terminalAsk = (...a) => (globalThis.__subs.push(a[1]), real.apply(p, a)); return true; })()`);
    await go({ kind: "terminal", node: third.node, session: third.id });
    const cols = () => app.run(`globalThis.__pillTerminals?.[${J(k3)}]?.size().cols ?? 0`);
    const wide = await until(cols, 10_000);
    await app.send("Emulation.setDeviceMetricsOverride", { width: 1000, height: 900, deviceScaleFactor: 0, mobile: false });
    assert.ok(await until(async () => (await cols()) < wide - 20, 10_000), `fitted to the narrower pane: ${wide} then ${await cols()}`);
    await app.send("Emulation.setDeviceMetricsOverride", { width: 1440, height: 900, deviceScaleFactor: 0, mobile: false });
    assert.ok(await until(async () => (await cols()) === wide, 10_000), `and to the wider one: ${await cols()}`);
    await sleep(3_000);
    assert.deepEqual((await app.run("globalThis.__subs")).filter((id) => id === third.id), [], "nothing asked of the ended one");

    step("closed while it is away, then the Terminal left: its shell is ended all the same once the sandbox is back (P2-2)");
    await go({ kind: "terminal", node: fourth.node, session: fourth.id });
    await until(async () => (await activeKey(app)) === `${fourth.node}/${fourth.id}`, 10_000);
    assert.ok(await press(app, ".tm-tab[data-on] .tm-tab-x", /Close/), "its ×");
    await app.until("!!document.querySelector('.u-confirm')", 10_000);
    assert.ok(await press(app, ".u-confirm button", /^Close$/), "Close");
    assert.ok(await until(async () => (await tabs()).length === 2, 10_000), `its tab went: ${J(await tabs())}`);
    await go({ kind: "none" });
    await app.until("!document.querySelector('.tm-host')", 10_000);
    await live.back();
    assert.ok(await until(async () => J(await there()) === J([first.id]), 90_000, 1_000), `ended in the sandbox: ${J(await there())}`);
    assert.equal(await app.run("!!document.querySelector('.tm-host')"), false, "with the Terminal never opened");

    step("the ended one is closed here");
    await go({ kind: "terminal", node: third.node, session: third.id });
    await app.until("!!document.querySelector('.tm-exit')", 10_000);
    if (SHOTS) {
      // Not loaded again: an ended terminal is held by the page it ended on.
      for (const [surface, width, height, finger] of [["phone", 390, 844, true], ["tablet", 834, 1194, true], ["desktop", 1440, 900, false]]) {
        await sized(app, { width, height, finger });
        for (const theme of ["light", "dark"]) {
          await themed(app, theme);
          await app.until("/^\\s*Closed/.test(document.querySelector('.tm-exit')?.innerText ?? '')", 10_000);
          await picture(`${surface}-${theme}-terminal-closed`, { surface, viewport: `${width}x${height}`, theme, screen: "Terminal, closed on another device" });
        }
      }
    }
    assert.ok(await press(app, ".tm-exit button", /^Close$/), "Close");
    assert.ok(await until(async () => (await tabs()).length === 1, 10_000), "closed here, it goes");
    assert.deepEqual(await toasts(), []);

    step("a finger: the row's More on a phone, the sheet's Cloud sandboxes");
    for (const [surface, width, height] of [["phone", 390, 844], ["tablet", 834, 1194]]) {
      const phone = surface === "phone";
      for (const mode of SHOTS ? ["ink", "paper"] : ["ink"]) {
        const facts = { surface, viewport: `${width}x${height}`, theme: mode === "ink" ? "dark" : "light", pointer: "coarse" };
        await frame(app, { width, height, finger: true, mode, hash: `#/settings/places/sandboxes/${live.provider}` });
        const LIST = phone ? "document.querySelector('.us-page .sbxl .us-rows')" : TABLE;
        const words = async () => (await app.run(`${LIST}?.innerText ?? ''`)) ?? "";
        assert.ok(await until(async () => (await words()).match(/Running/g)?.length === 2, 30_000), `${surface}: both listed`);
        assert.doesNotMatch(await words(), /Disconnected|Terminal/, `${surface}: nothing of a terminal`);
        await app.run(`(${LIST}.scrollIntoView({ block: "center" }), true)`);
        await picture(`${surface}-${facts.theme}-settings-sandboxes`, { ...facts, screen: "Settings, a provider's Active list" });
        if (phone) {
          const more = await app.run(`[...${LIST}.querySelectorAll('.us-more')].length`);
          assert.ok(more >= 1, "a More on the row");
          // The live one is listed first or second: the More whose sheet has it.
          let had = false;
          for (let i = 0; i < more && !had; i++) {
            await app.run(`(${LIST}.querySelectorAll('.us-more')[${i}].dataset.nth = "${i}", true)`);
            assert.ok(await tap(app, `.us-more[data-nth="${i}"]`, /./), "its More, by a finger");
            await app.until("!!document.querySelector('.u-menu-sheet [role=menuitem]')", 8_000);
            await sleep(400);
            had = await app.run("[...document.querySelectorAll('.u-menu-sheet [role=menuitem]')].some((m) => m.textContent.trim() === 'Open in Terminal')");
            if (had) await picture(`${surface}-${facts.theme}-settings-more`, { ...facts, screen: "Settings, a sandbox's More" });
            await key(app, "Escape", "Escape", 27);
            await app.until("!document.querySelector('.u-menu-sheet [role=menuitem]')", 5_000).catch(() => {});
          }
          assert.ok(had, "Open in Terminal in the live one's More");
        } else {
          const t = await table();
          assert.deepEqual([t.head, t.rows.map((r) => r.whole)], [COLS, [true, true]], `every column, and each name whole: ${J(t)}`);
        }
        await frame(app, { width, height, finger: true, mode, hash: `#/settings/places/sandboxes/${live.provider}/${live.sandbox}` });
        await app.until("/Terminal\\s+Ready/.test(document.querySelector('.us-page')?.innerText ?? '')", 30_000);
        await picture(`${surface}-${facts.theme}-sandbox-page`, { ...facts, screen: "Settings, a sandbox's page" });
        await frame(app, { width, height, finger: true, mode, hash: `#/terminal/${first.node}/${first.id}` });
        await app.until("!!document.querySelector('.tm-keys')", 30_000);
        await until(() => textOf(app, k1).then((x) => x && /HOME_IS_/.test(x)), 20_000);
        assert.ok(await tap(app, ".tm-sess", /./), "the session pill");
        const START = `document.querySelector('.tm-sheet .tm-start[data-node=${J(live.node)}]')`;
        await app.until(`!!${START}`, 30_000);
        // Measured once it stands still: a sheet still coming in is drawn smaller than it is.
        let was = "";
        await until(async () => {
          const box = J(await app.run(`(() => { const r = ${START}.getBoundingClientRect(); return [r.x, r.y, r.width, r.height]; })()`));
          const still = box === was;
          was = box;
          return still;
        }, 5_000, 150);
        const pill = await app.run(`(() => { const b = ${START}, r = b.getBoundingClientRect(); return { words: b.innerText.replace(/\\s+/g, ' ').trim(), group: b.closest('.tm-group').getAttribute('aria-label'), h: r.height, r: r.right }; })()`);
        assert.equal(pill.group, "Cloud sandboxes");
        assert.equal(pill.words, `${TITLE} ${project.name} \u00b7 Mock Cloud`);
        assert.ok(pill.h >= 44 && pill.r <= width, `in reach: ${J(pill)}`);
        assert.equal(await app.run(`document.querySelectorAll('.tm-sheet .tm-start[data-node=${J(away.node)}]').length`), 0, "the one away is not offered");
        await picture(`${surface}-${facts.theme}-terminal-picker`, { ...facts, screen: "Terminal, the sheet's New terminal" });
        await key(app, "Escape", "Escape", 27);
      }
    }

    if (SHOTS) {
      step("pictures: Desktop, Dark and Light");
      for (const mode of ["ink", "paper"]) {
        const facts = { surface: "desktop", viewport: "1440x900", theme: mode === "ink" ? "dark" : "light" };
        const at = (hash) => frame(app, { width: 1440, height: 900, finger: false, mode, hash });
        await at(`#/settings/places/sandboxes/${live.provider}`);
        await listedBoth();
        await app.run(`(${TABLE}.scrollIntoView({ block: "center" }), true)`);
        await picture(`desktop-${facts.theme}-settings-sandboxes`, { ...facts, screen: "Settings, a provider's Active list" });
        for (const [id, what] of [[live.sandbox, "open"], [away.sandbox, "disconnected"]]) {
          await at(`#/settings/places/sandboxes/${live.provider}/${id}`);
          await until(() => rowOf("Terminal"), 30_000);
          await picture(`desktop-${facts.theme}-sandbox-page-${what}`, { ...facts, screen: "Settings, a sandbox's page" });
        }
        await at(`#/terminal/${first.node}/${first.id}`);
        await until(() => textOf(app, k1).then((x) => x && /HOME_IS_/.test(x)), 20_000);
        assert.ok(await menu(), "the picker lists the sandbox");
        await picture(`desktop-${facts.theme}-terminal-picker`, { ...facts, screen: "Terminal, New terminal" });
        await key(app, "Escape", "Escape", 27);
      }
    }

    step("a place that is away: its name over one token, and the Terminal as it was");
    // A name of its own, unlike the terminal's on screen: the toast says the one asked for.
    const OTHER = "Fix the flaky sandbox wake test";
    const other = keptAway(app.hub, { provider: live.provider, title: OTHER, project: project.id, sandbox: "sb-kept-away-2", link: "nod_01JD0000000000000000000099" });
    for (const [surface, width, height, finger] of SHOTS ? [["desktop", 1440, 900, false], ["phone", 390, 844, true]] : [["desktop", 1440, 900, false]]) {
      for (const mode of SHOTS ? ["ink", "paper"] : ["ink"]) {
        await frame(app, { width, height, finger, mode, hash: `#/terminal/${other.node}` });
        assert.ok(await until(async () => (await toasts()).some((x) => new RegExp(`^${OTHER}\\s*Offline`).test(x)), 20_000), `Offline, by its name: ${J(await toasts())}`);
        await picture(`${surface}-${mode === "ink" ? "dark" : "light"}-terminal-offline`, { surface, viewport: `${width}x${height}`, theme: mode === "ink" ? "dark" : "light", screen: "Terminal, a sandbox that is away opened by its address" });
      }
    }

    if (SHOTS) {
      step("pictures: none open, each kind a group");
      await app.run(`__pill.the().terminalClose({ node: ${J(first.node)}, terminalId: ${J(first.id)} }).then(() => true)`);
      for (const [surface, width, height, finger] of [["desktop", 1440, 900, false], ["tablet", 834, 1194, true], ["phone", 390, 844, true]]) {
        for (const mode of ["ink", "paper"]) {
          await frame(app, { width, height, finger, mode, hash: "#/terminal" });
          await app.until(`!!document.querySelector('.u-empty .tm-start[data-kind=sandbox]')`, 30_000);
          await picture(`${surface}-${mode === "ink" ? "dark" : "light"}-terminal-none-open`, { surface, viewport: `${width}x${height}`, theme: mode === "ink" ? "dark" : "light", screen: "Terminal, none open" });
        }
      }
    }

    step("a machine that does not answer: No answer beside its name");
    await app.run(`__pill.the().terminalClose({ node: ${J(first.node)}, terminalId: ${J(first.id)} }).then(() => true, () => true)`);
    for (const [surface, width, height, finger] of SHOTS ? [["desktop", 1440, 900, false], ["phone", 390, 844, true]] : [["desktop", 1440, 900, false]]) {
      for (const mode of SHOTS ? ["ink", "paper"] : ["ink"]) {
        node.hold();
        try {
          await frame(app, { width, height, finger, mode, hash: "#/terminal" });
          // Loaded again: the one just closed was on this page, which keeps it to read, and an address that differs by its
          // hash alone loads nothing.
          await app.run("(globalThis.__before = true)");
          await app.send("Page.reload", {});
          await app.until("!globalThis.__before && typeof __pill !== 'undefined' && !!document.querySelector('.tm-host')", 30_000);
          const said = () => app.run(`document.querySelector('.u-empty .tm-start[data-node=${J(node.id)}]')?.innerText.replace(/\\s+/g, ' ').trim() ?? ''`);
          assert.ok(await until(async () => (await said()) === "Live studio No answer", 25_000), `No answer: ${J(await said())}`);
          await picture(`${surface}-${mode === "ink" ? "dark" : "light"}-terminal-no-answer`, { surface, viewport: `${width}x${height}`, theme: mode === "ink" ? "dark" : "light", screen: "Terminal, a machine that does not answer" });
        } finally {
          node.free();
        }
        await sleep(2_000);
      }
    }
    if (SHOTS) writeFileSync(join(SHOTS, "sandbox-manifest.json"), J({ shots }, null, 2));
  } catch (e) {
    const facts = await Promise.race([
      app.run(`({ hash: location.hash, toasts: [...document.querySelectorAll('.u-toast-item')].map((t) => t.textContent.trim()), page: (document.querySelector('.tm-host') ?? document.querySelector('.us-page') ?? document.body).innerText.slice(0, 900) })`),
      sleep(5_000).then(() => "the page did not answer in 5 s"),
    ]).catch(String);
    console.log("page:", J(facts));
    console.log("said:", J((app.said ?? []).filter((x) => x.level === "error").slice(-12).map((x) => x.text.slice(0, 300))));
    if (live) console.log("sandbox server:", serverLog(live));
    throw e;
  } finally {
    await live?.stop().catch(() => {});
    await node?.stop().catch(() => {});
    await app.close();
    rmSync(ground.dir, { recursive: true, force: true });
  }
});
