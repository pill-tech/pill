// The Inbox's reading pane and Home's way to the Queue in the real app (UI Quality Gate L2): pictures for looking at by
// eye. A seeded hub (demo/run.mjs) with a project whose Inbox holds seven notices and asks of several threads.
//
//   Desktop 1440x900 (a mouse), tablet 834x1194 and phone 390x844 (a finger), Ink (dark) and Paper (light):
//     01  the Inbox's list alone       02  an ask opened from its row (beside the list on the desktop)
//     07  a notice opened the same way 13  Home, its Working now       14  the Queue it opens, All projects on
//   iPad on its side, 1366x1024 (a finger): 01, 02 and 07, both side by side
//   Desktop only:
//     03  that ask's Snooze menu       04  a snoozed ask's (Unsnooze, until when)
//     05  the ask as the window is made 1200 wide, and 06 wide again
//     08  the last notice, stepped to with J past the list's fold     09  that notice at 1200
//     10  an answer on its way (the hub held still)                    11  the last ask answered: the list alone
//     12  the last notice dismissed: nothing left                      15  a project's own Queue, from its Working now
//
// CHROME=… node test/inbox-split-queue-shots.mjs <folder>   (JPEG files; SHOT_Q their quality, 70; ONLY=desktop,dark)
// Each desktop shot says what a look could miss: the keys' hint, the open row's room, the switch's edge (`facts.json`).

import { mkdirSync, writeFileSync } from "node:fs";
import { join, resolve } from "node:path";
import { openApp } from "./browser.mjs";
import { cmd, rows } from "./deliverables-seed.mjs";
import { hubPid } from "./hub-pid.mjs";

const J = JSON.stringify;
const out = resolve(process.argv[2] ?? "shots/inbox-split-queue");
mkdirSync(out, { recursive: true });
const quality = Number(process.env.SHOT_Q ?? 70);
const only = (process.env.ONLY ?? "").split(",").filter(Boolean);
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const idOf = (o, kind) => J(o).match(new RegExp(`${kind}_[0-9A-HJKMNP-TV-Z]{26}`))?.[0];

const DEVICES = [
  { name: "desktop", size: { width: 1440, height: 900, deviceScaleFactor: 0, mobile: false }, touch: false },
  // The split under a finger: an iPad on its side is wide enough for both.
  { name: "ipad", size: { width: 1366, height: 1024, deviceScaleFactor: 0, mobile: false }, touch: true, split: true },
  { name: "tablet", size: { width: 834, height: 1194, deviceScaleFactor: 0, mobile: false }, touch: true },
  { name: "phone", size: { width: 390, height: 844, deviceScaleFactor: 0, mobile: true }, touch: true },
];

/** Each its thread, then the ask: its title, why, what it does, where, how it is undone. */
const ASKS = [
  ["Staging upkeep", "Restart the staging worker", "The worker has held an old build since Monday, so staging shows last week's screens.", "Restarts one worker, about 20 seconds.", "Staging", "Nothing to undo."],
  ["Release 2.4", "Publish the release notes", "The build is out and the notes are ready; support links to them from the first reply.", "Publishes one page.", "The changelog", "Take the page down."],
  ["Quarterly key rotation", "Rotate the deploy key", "The current key is 90 days old on Friday, and the next deploy is planned for Thursday.", "Swaps the key, then runs one test deploy.", "The deploy host", "The old key works for a day."],
  ["Docs site move", "Move the docs to the new domain", "Both addresses answer now. Moving today keeps the links in the launch post right.", "Points the docs at the new address.", "DNS", "Point it back, about 5 minutes."],
];
const NOTICES = [
  "Search index rebuilt\n\nAll 48,210 pages are in, and the first search after a deploy is no longer slow.",
  "Load test passed\n\n500 requests a second for an hour, with no errors and the slowest answer at 240 ms.",
  "Backup restored in a drill\n\nThe whole workspace came back in 11 minutes, 4 under the target.",
  "Two flaky tests fixed\n\nBoth waited on a clock. The suite has been green for 60 runs.",
  "Launch checklist ready for the team\n\nEvery step names who does it and what it waits for.",
  "Invoices reconciled for November\n\nAll 32 match the ledger. The export is with accounting.",
  "New icons are in every size\n\nDark and light, down to 16 px, drawn on the pixel grid.",
];

const app = await openApp({ width: 1440, height: 900, hover: true });
const facts = {};
let held = 0;
const letGo = () => {
  if (held) process.kill(held, "SIGCONT");
  held = 0;
};
try {
  const seeded = (name) => {
    const project = idOf(cmd(app.hub, "project.create", { name }), "prj");
    const thread = (title) => idOf(cmd(app.hub, "thread.create", { project, title }), "thr");
    const ask = (t, [title, context, does, where, undo]) => idOf(cmd(app.hub, "ask.raise", { title, context, parts: [{ kind: "approve", action: title, does, where, undo }] }, t), "ask");
    const notice = (t, text, key) => idOf(cmd(app.hub, "notice.post", { project, thread: t, text, key }, t), "ntc");
    return { project, thread, ask, notice };
  };
  const main = seeded("Atlas Launch");
  const { project } = main;
  const asks = ASKS.map(([t, ...a]) => main.ask(main.thread(t), a));
  const later = main.thread("Vendor review");
  const asleep = main.ask(later, ["Sign the vendor renewal", "The contract renews on 15 January at last year's price.", "Signs for one more year.", "The vendor's page", "Cancel within 14 days."]);
  cmd(app.hub, "thread.snooze", { thread: later, until: Date.now() + 7 * 86_400_000 });
  const news = main.thread("Release news");
  const notices = NOTICES.map((t, i) => main.notice(news, t, `shots-${i}`));

  const go = (screen, p = project) => app.run(`__pill.go({ project: ${J(p)}, screen: ${J(screen)} })`);
  const list = `document.querySelector('.main.akn:not([hidden])')`;
  const row = (id) => `document.querySelector(${J(`.main.akn li:is([data-ask-id="${id}"], [data-notice-id="${id}"])`)})`;
  const view = (id) => `document.querySelector(${J(`.main.akv:is([data-ask="${id}"], [data-notice="${id}"])`)})`;
  const FACTS = `(() => {
    const r = (e) => { if (!e || !e.getClientRects().length) return null; const b = e.getBoundingClientRect(); return [b.left, b.top, b.right, b.bottom].map((n) => Math.round(n * 10) / 10); };
    const v = document.querySelector('.main.akv'), q = (s) => v?.querySelector(s);
    const t = q('.akv-a h1.akv-t'), sw = document.querySelector('.mhs [role=switch]'), sec = document.querySelector('.q-sec');
    return { at: location.hash, keys: q(':is(.akv-kh, .rq-kh)')?.getClientRects().length ? q(':is(.akv-kh, .rq-kh)').textContent.trim() : null, keysAt: r(q(':is(.akv-kh, .rq-kh)')), nav: r(q('.akv-nav')), title: t && [getComputedStyle(t).font, r(t)], head: r(q('.akv-h')), chip: r(q('.akn-chip')), ways: r(q('.akn-ways')), facts: r(q('.akv-m')), words: r(q('.akn-words')), open: r(document.querySelector('.main.akn .akr-op')), list: r(${list}), switch: r(sw), section: r(sec), sideways: document.documentElement.scrollWidth - innerWidth };
  })()`;
  const shot = async (name) => {
    await sleep(700);
    facts[name] = await app.run(FACTS);
    writeFileSync(join(out, `${name}.jpg`), Buffer.from((await app.send("Page.captureScreenshot", { format: "jpeg", quality })).data, "base64"));
    console.log(`shot ${name}`);
  };
  const press = async (key) => {
    const code = `Key${key.toUpperCase()}`, windowsVirtualKeyCode = key.toUpperCase().charCodeAt(0);
    await app.send("Input.dispatchKeyEvent", { type: "keyDown", key, code, windowsVirtualKeyCode, text: key });
    await app.send("Input.dispatchKeyEvent", { type: "keyUp", key, code, windowsVirtualKeyCode });
  };
  const pointer = (type, x, y) => app.send("Input.dispatchMouseEvent", { type, x, y, ...(type === "mouseMoved" ? {} : { button: "left", clickCount: 1 }) });
  const click = async (el) => {
    const [x, y] = await app.run(`(() => { const r = ${el}.getBoundingClientRect(); return [r.left + r.width / 2, r.top + r.height / 2]; })()`);
    for (const type of ["mouseMoved", "mousePressed", "mouseReleased"]) await pointer(type, x, y);
  };
  /** Away from everything, so no picture is of a hover. */
  const rest = () => pointer("mouseMoved", 1439, 450);
  /** The place's list, then the row pressed as a person presses it; the ask or the notice drawn. */
  const openRow = async (id, p = project) => {
    await go({ kind: "needs" }, p);
    await app.until(`!!${list} && !document.querySelector('.main.akv') && !!${row(id)}`, 20_000);
    await sleep(600);
    await app.run(`${row(id)}.querySelector(':scope > .ar').click()`);
    await app.until(`!!${view(id)}?.querySelector('.akv-a h1, .pgh h1')`, 20_000);
  };

  for (const d of DEVICES)
    for (const mode of ["ink", "paper"]) {
      const theme = mode === "ink" ? "dark" : "light";
      if (only.length && !(only.includes(d.name) || !only.some((o) => DEVICES.some((x) => x.name === o)))) continue;
      if (only.length && !(only.includes(theme) || !only.some((o) => ["dark", "light"].includes(o)))) continue;
      const at = `${d.name}-${theme}`;
      const desk = d.name === "desktop";
      const width = (w) => app.send("Emulation.setDeviceMetricsOverride", { ...d.size, width: w });
      await app.send("Emulation.setDeviceMetricsOverride", d.size);
      await app.send("Emulation.setTouchEmulationEnabled", { enabled: d.touch, maxTouchPoints: d.touch ? 5 : 1 });
      await app.send("Page.navigate", { url: `http://127.0.0.1:${app.port}/?mode=${mode}` });
      await app.until(`typeof __pill !== 'undefined' && !!document.querySelector('.app')`, 30_000);
      await go({ kind: "needs" });
      await app.until(`!!${list}`, 20_000);
      if (desk) await rest();
      await shot(`${at}-01-inbox`);

      if (!desk) {
        await go({ kind: "needs", ask: asks[1] });
        await app.until(`!!${view(asks[1])}?.querySelector('.akb')`, 20_000);
        await shot(`${at}-02-ask`);
        await go({ kind: "needs" });
        await app.until(`!!${list} && !document.querySelector('.main.akv')`, 20_000);
        await go({ kind: "needs", notice: notices[6] });
        await app.until(`!!${view(notices[6])}?.querySelector('.akv-a h1')`, 20_000);
        await shot(`${at}-07-notice`);
        // The split alone is what an iPad on its side is here for.
        if (d.split) continue;
      } else {
        await openRow(asks[1]);
        await rest();
        await shot(`${at}-02-ask`);
        await click(`${view(asks[1])}.querySelector('.akv-sz')`);
        await app.until(`!!document.querySelector('.snz .mi')`, 5_000);
        await shot(`${at}-03-snooze-menu`);
        await app.send("Input.dispatchKeyEvent", { type: "keyDown", key: "Escape", code: "Escape", windowsVirtualKeyCode: 27 });
        await app.send("Input.dispatchKeyEvent", { type: "keyUp", key: "Escape", code: "Escape", windowsVirtualKeyCode: 27 });
        await app.until(`!document.querySelector('.snz .mi') && !!${view(asks[1])}`, 5_000);
        await rest();
        await width(1200);
        await shot(`${at}-05-ask-at-1200`);
        await width(1440);
        await shot(`${at}-06-ask-wide-again`);

        await go({ kind: "needs", ask: asleep });
        await app.until(`/^Snoozed until/.test(document.querySelector('.akv-sz')?.getAttribute('aria-label') ?? '')`, 20_000);
        await sleep(400);
        await click(`document.querySelector('.akv-sz')`);
        await app.until(`!!document.querySelector('.snz .mi')`, 5_000);
        await shot(`${at}-04-snoozed-menu`);
        await app.send("Input.dispatchKeyEvent", { type: "keyDown", key: "Escape", code: "Escape", windowsVirtualKeyCode: 27 });
        await app.send("Input.dispatchKeyEvent", { type: "keyUp", key: "Escape", code: "Escape", windowsVirtualKeyCode: 27 });
        await rest();

        await openRow(notices[5]);
        await shot(`${at}-07-notice`);
        for (let i = 4; i >= 0; i--) {
          await press("j");
          await app.until(`!!${view(notices[i])}?.querySelector('.akv-a h1')`, 10_000);
        }
        await shot(`${at}-08-notice-last`);
        await width(1200);
        await shot(`${at}-09-notice-at-1200`);
        await width(1440);
        await sleep(300);

        // The end of the queue, in a project of this look's own: an answer held on its way, the last ask answered, the
        // last notice dismissed.
        const end = seeded("Northwind Site");
        const t = end.thread("November close");
        const lastAsk = end.ask(end.thread(ASKS[1][0]), ASKS[1].slice(1));
        const lastNotice = end.notice(t, NOTICES[5], "shots-end");
        const settling = end.ask(end.thread(ASKS[2][0]), ASKS[2].slice(1));
        await go({ kind: "needs" }, end.project);
        await app.until(`[${[lastAsk, lastNotice, settling].map(row).join(", ")}].every(Boolean)`, 20_000);
        // Opened by its address, never from its row, it stays as it is answered: its answer is seen on its way.
        await go({ kind: "needs", ask: settling }, end.project);
        await app.until(`!!${view(settling)}?.querySelector('.akb')`, 15_000);
        await sleep(700);
        held = hubPid(app.hub);
        process.kill(held, "SIGSTOP");
        await app.run(`[...${view(settling)}.querySelectorAll('.akb button')].find((b) => b.textContent.trim() === 'Approve').click()`);
        await shot(`${at}-10-answer-on-its-way`);
        letGo();
        await app.until(`!${row(settling)} && !__pill.the().pending("ask", ${J(settling)})`, 15_000);
        await openRow(lastAsk, end.project);
        await sleep(700);
        await app.run(`[...${view(lastAsk)}.querySelectorAll('.akb button')].find((b) => b.textContent.trim() === 'Approve').click()`);
        await app.until(`!document.querySelector('.main.akv') && !!${list} && !${row(lastAsk)}`, 15_000);
        await shot(`${at}-11-last-ask-answered`);
        await app.run(`${row(lastNotice)}.querySelector(':scope > .ar').click()`);
        await app.until(`!!${view(lastNotice)}?.querySelector('.akn-actions')`, 15_000);
        await sleep(400);
        await app.run(`[...${view(lastNotice)}.querySelectorAll('.akn-actions button')].find((b) => b.textContent.trim() === 'Dismiss').click()`);
        await app.until(`!document.querySelector('.main.akv') && !!${list} && !${row(lastNotice)}`, 15_000);
        await shot(`${at}-12-nothing-left`);
        // The toast away: it stands over the Queue's switch.
        await app.until(`(() => { const x = document.querySelector('.u-toast-x'); x?.click(); return !x; })()`, 15_000);
      }

      await go({ kind: d.name === "phone" ? "overview" : "none" }, null);
      await app.until(`!!document.querySelector('section[aria-labelledby="gl-now"] .gl-more')`, 20_000);
      await shot(`${at}-13-home`);
      await app.run(`document.querySelector('section[aria-labelledby="gl-now"] .gl-more').click()`);
      await app.until(`!!document.querySelector('.main .q-sec')`, 20_000);
      await shot(`${at}-14-queue`);
      if (desk) {
        const busy = rows(app.hub, "thread").find((t) => t.state === "running" && t.project)?.project;
        if (busy) {
          await go({ kind: "overview" }, busy);
          await app.until(`!!document.querySelector('section[aria-labelledby="gl-now"] .gl-more')`, 20_000);
          await app.run(`document.querySelector('section[aria-labelledby="gl-now"] .gl-more').click()`);
          await app.until(`!!document.querySelector('.main .q-sec') && location.hash.includes(${J(busy)})`, 20_000);
          await shot(`${at}-15-project-queue`);
        }
      }
    }
} finally {
  letGo();
  writeFileSync(join(out, "facts.json"), JSON.stringify(facts, null, 1));
  await app.close();
}
