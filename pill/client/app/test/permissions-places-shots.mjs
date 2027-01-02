// A Mac's permissions as Settings, Places and a computer use ask have them (cua/access.ts, cua/CuaAccessPanel.tsx), on
// the real app and a demo's hub, the Mac stood in (mac-layer.mjs): macOS 27.2 before and after its question, and 27.3.
// Run on two builds, it is what a change to either looks like, before and after. Places with its steps folded, as they
// are first seen, too; and Files with a drive that needs access, whose rows are the same ones (`settings/PermissionRow.tsx`):
// the demo's machines answer no `files.volumes`, so the drives are stood in on the page.
//
//   CHROME=… node test/permissions-places-shots.mjs <folder> <label> [<built app>]
//
// `label` begins each picture's name. `--node-before`: the machine says what one says from before macOS 27.3 was known
// to it (no `asked`, no version, and one app allowed on 27.3 read as granted). `--rtl`: the page reads right to left.
// Either way, the rule between two rows starts under the name and ends with the list (or its panel), or the run fails.
// So it does when a row's line leaves one word alone on its last line or, in a stacked row, breaks where the row has room
// for it on one, when computer use's "Needs permissions" is in the fault colour or its page's first title touches the
// line over it, and when a locked drive in Files is off the edges of the drive above it. So it does when File access has
// a line over its drives that says to turn on a switch one of them has not (27.3), or a drive whose steps are open folds
// them while it is checked again. What was measured is printed either way, so a build from before a change has its
// numbers too.

import { mkdirSync, writeFileSync } from "node:fs";
import { join, resolve } from "node:path";
import { openApp } from "./browser.mjs";
import { cmd, rows } from "./deliverables-seed.mjs";
import { macRow, reload, standIn } from "./mac-layer.mjs";

const args = process.argv.slice(2).filter((a) => !a.startsWith("--"));
const OLD = process.argv.includes("--node-before");
const RTL = process.argv.includes("--rtl");
const out = resolve(args[0] ?? "shots/permissions-places");
const label = args[1] ?? "after";
const dist = args[2] ? resolve(args[2]) : "";
mkdirSync(out, { recursive: true });
const wait = (ms) => new Promise((r) => setTimeout(r, ms));
const J = JSON.stringify;

const denied = (asked) => ({ state: "denied", asked, can_request: true });
/** What the machine says in each state; an older one's words for the same Mac. */
const said = (how) => {
  const row = macRow(how);
  if (!OLD) return row;
  const p = row.computer_use.permissions;
  delete p.extra;
  for (const item of p.items) (delete item.asked, delete item.detail);
  if (how.some) p.items.find((x) => x.name === "accessibility").state = "granted";
  return row;
};
const STATES = [
  ["27-2-first", said({ macos: "27.2" })],
  ["27-2-asked", said({ macos: "27.2", items: { accessibility: denied(true), screen_recording: denied(true) } })],
  ["27-3-first", said({ macos: "27.3" })],
  ["27-3-asked", said({ macos: "27.3", items: { accessibility: denied(true), screen_recording: "granted" } })],
  ["27-3-some-apps", said({ macos: "27.3", some: true, items: { accessibility: { ...denied(true), detail: "Allowed for some apps only" }, screen_recording: "granted" } })],
];
const DRIVES = [
  { id: "vol:disk", name: "Macintosh HD", path: "/", kind: "internal", status: "ready", index: "off" },
  { id: "vol:sandisk", name: "SANDISK", path: "/Volumes/SANDISK", kind: "removable", status: "needs_permission", permission_kind: "macos_removable_volumes", permission_subject: "Pill", index: "off" },
  { id: "vol:archive", name: "Archive", path: "/Volumes/Archive", kind: "external", status: "needs_permission", permission_kind: "macos_full_disk_access", permission_subject: "Pill", index: "off" },
];
const VIEWS = [["desktop", 1440, 900, false], ["tablet", 834, 1194, true], ["phone", 390, 844, true], ["narrow", 700, 900, false]];
const failures = [];
let count = 0, rulesRead = 0;
/** Each rule between two rows, against the name under it and the list it ends with: the distance off, from the start and
 *  the end of the page's own direction. A list that is a panel of its own (stacked) has its rule run to the panel's edge. */
const RULES = `(() => {
  const rtl = getComputedStyle(document.documentElement).direction === 'rtl', bad = [];
  let read = 0;
  for (const row of document.querySelectorAll('.u-perm + .u-perm')) {
    if (!row.checkVisibility()) continue;
    read++;
    const r = row.getBoundingClientRect(), s = getComputedStyle(row, '::before'), rule = { left: r.left + parseFloat(s.left), right: r.right - parseFloat(s.right) };
    const name = row.querySelector('.u-perm-t').getBoundingClientRect(), list = row.parentElement.getBoundingClientRect();
    const start = rtl ? name.right - rule.right : rule.left - name.left, end = rtl ? rule.left - list.left : list.right - rule.right;
    if (Math.abs(start) > 0.6 || Math.abs(end) > 0.6) bad.push('the rule over ' + row.querySelector('.u-perm-n').textContent.trim() + ': ' + start.toFixed(1) + 'px off the name, ' + end.toFixed(1) + 'px off the end');
  }
  return { read, bad };
})()`;
/** The rows' lines that end in one word alone. */
const ORPHANS = `(() => {
  const bad = [];
  for (const el of document.querySelectorAll('.u-perm-s, .u-perm-d:not(.code)')) {
    const text = el.firstChild;
    if (!el.checkVisibility() || text?.nodeType !== 3) continue;
    const tops = [...text.data.matchAll(/\\S+/g)].map((w) => { const r = document.createRange(); r.setStart(text, w.index); r.setEnd(text, w.index + w[0].length); return Math.round(r.getBoundingClientRect().top); });
    if (new Set(tops).size > 1 && tops.at(-1) !== tops.at(-2)) bad.push('one word alone on the last line: ' + text.data.trim());
  }
  return bad;
})()`;
/** A stacked row's lines that break though the row has room for them on one: what is beside the name is on its line alone. */
const EARLY = `(() => {
  const bad = [];
  for (const el of document.querySelectorAll('.u-perm-s, .u-perm-d:not(.code)')) {
    const row = el.closest('.u-perm'), state = row.querySelector('.u-state');
    if (!el.checkVisibility() || el.closest('.u-perms').clientWidth >= 520) continue;
    const words = document.createRange();
    words.selectNodeContents(el);
    if (new Set([...words.getClientRects()].map((r) => Math.round(r.top))).size < 2) continue;
    const was = el.style.cssText, rtl = getComputedStyle(el).direction === 'rtl', name = row.querySelector('.u-perm-n').getBoundingClientRect(), end = state.getBoundingClientRect();
    el.style.cssText += ';white-space:nowrap;justify-self:start';
    const needs = words.getBoundingClientRect().width, room = rtl ? name.right - end.left : end.right - name.left;
    el.style.cssText = was;
    if (needs <= room) bad.push('broken with room for it on one line (' + needs.toFixed(0) + ' of ' + room.toFixed(0) + 'px): ' + el.textContent.trim());
  }
  return bad;
})()`;
/** A machine's computer use page: from the line under its name to its first title, and its State's colour beside the fault's. */
const CUA_TOP = `(() => {
  const lead = document.querySelector('.us-lead'), title = document.querySelector('.pcu .us-sec'), state = [...document.querySelectorAll('.pcu .us-row-v')].find((e) => e.textContent.trim() === 'Needs permissions');
  if (!lead || !title || !state) return null;
  const words = (el) => { const r = document.createRange(); r.selectNodeContents(el); return r.getBoundingClientRect(); };
  const probe = document.body.appendChild(Object.assign(document.createElement('i'), { className: 'us-row-v fault' })), fault = getComputedStyle(probe).color;
  probe.remove();
  const head = [...title.querySelectorAll('*')].find((e) => e.firstChild?.nodeType === 3 && e.checkVisibility());
  return { gap: +(words(head).top - words(lead).bottom).toFixed(1), title: head.textContent.trim(), color: getComputedStyle(state).color, fault };
})()`;
/** Files' locked drives beside the drive that opens: how far off its icon and its name are, and where the pill ends. */
const DRIVE_EDGES = `(() => {
  const left = (e) => e.getBoundingClientRect().left, all = [...document.querySelectorAll('.fx-sec .u-row')].find((r) => r.textContent.includes('Macintosh HD'));
  if (!all) return null;
  const words = (root, text) => { const w = document.createTreeWalker(root, NodeFilter.SHOW_TEXT); while (w.nextNode()) if (w.currentNode.data.includes(text)) { const r = document.createRange(); r.selectNodeContents(w.currentNode); return r.getBoundingClientRect().left; } return NaN; };
  const title = document.querySelector('.fx-sec').getBoundingClientRect();
  return [...document.querySelectorAll('.fx-loc > .fx-perm .u-perm')].map((p) => {
    const name = p.querySelector('.u-perm-n').textContent.trim(), pill = p.querySelector('.u-perm-a button')?.getBoundingClientRect();
    return { name, icon: +(left(p.querySelector('.u-ic')) - left(all.querySelector('.u-ic'))).toFixed(1), words: +(words(p, name) - words(all, 'Macintosh HD')).toFixed(1), column: pill ? +(title.right - pill.right).toFixed(1) : null, window: pill ? +(innerWidth - pill.right).toFixed(1) : null, stacked: !!pill && pill.top > p.querySelector('.u-perm-s').getBoundingClientRect().bottom };
  });
})()`;
/** File access's list: the line over it, each locked drive's word, and whether its steps are offered and open. */
const DRIVE_STEPS = `(() => ({
  lead: document.querySelector('.pfab .u-perm-lead')?.textContent.trim() ?? '',
  rows: [...document.querySelectorAll('.pfab .u-perm')].filter((p) => p.querySelector('.u-perm-a')).map((p) => ({ name: p.querySelector('.u-perm-n').textContent.trim(), word: p.querySelector('.u-state').textContent.trim(), steps: !!p.querySelector('.u-perm-how'), open: !!p.querySelector('.u-perm-steps')?.checkVisibility() })),
}))()`;
for (const [view, width, height, finger] of VIEWS) {
  const app = await openApp({ width, height, hover: !finger, quiet: true, dist });
  try {
    // One of the demo's own machines, which says it is a Mac from here on.
    const node = rows(app.hub, "place").find((p) => p.node)?.node;
    if (!node) throw new Error("the demo has no machine");
    const machine = rows(app.hub, "node").find((n) => n.id === node).name;
    const thread = rows(app.hub, "thread")[0].id;
    const title = `Turn on computer use on ${machine}`;
    cmd(app.hub, "ask.raise", { thread, title, context: `The November invoice is in the billing portal, which has no API, so the screen on ${machine} is needed to download it.`, parts: [{ id: "cu", kind: "computer_use", node, what: "Open Safari, sign in to the billing portal and download the November invoice", permissions: ["full_disk_access"] }] }, thread);
    const ask = rows(app.hub, "ask").find((a) => a.title === title).id;
    if (finger) await app.send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 5 });
    await standIn(app, { node, row: STATES[0][1] });
    for (const theme of ["dark", "light"]) {
      // The page from its start, the drives stood in.
      const fresh = async () => {
        await reload(app, { query: theme === "light" ? "?mode=paper" : "?mode=ink" });
        await app.run(`(() => { const P = __pill.the(), read = P.read.bind(P); P.read = async (name, args) => { if (name !== "files.volumes") return read(name, args); if (args.fresh) await new Promise((r) => setTimeout(r, 800)); return { node: args.node, os: "macos", home: "/Users/sam", volumes: ${J(DRIVES)}, volumes_rev: 1 }; }; return true; })()`);
      };
      await fresh();
      const PLACES = ["places", { kind: "settings-page", area: "places", path: [node, "computer-use"] }, ".pcu .u-perm-list > li", ".pcu .u-perms"];
      const pictures = STATES.flatMap(([state, row]) => [[state, row, ...PLACES], [state, row, "ask", { kind: "needs", ask }, ".cua-ap", ".cua-ap"]]);
      // Files' rows are a desktop's and a tablet's, and a narrow window's; a phone has the same drives in Settings alone.
      const drives = view === "phone" ? ["file-access", { ...PLACES[1], path: [node, "file-access"] }, ".u-perms .u-perm", ".u-perms"] : ["files", { kind: "files", node }, ".fx-perm .u-perm", ".fx-perm"];
      if (view === "narrow") pictures.length = 0;
      else pictures.push(["27-3-first", STATES[2][1], "places-folded", ...PLACES.slice(1)]);
      // Full Disk Access has a switch in 27.2 and none in 27.3, where its steps add the app with +.
      pictures.push(["drive-needs-access", STATES[0][1], ...drives], ["drive-needs-access-27-3", STATES[2][1], ...drives]);
      if (view !== "narrow") pictures.push(["27-3-first", STATES[2][1], "places-top", PLACES[1], ".pcu .us-row-v", ".us-lead"]);
      for (const [state, row, name, screen, there, el] of pictures) {
        // Files on a page of its own each time: the demo's machine is from before `files.recent`, which is not stood in, so
        // once Files has asked it the page takes the machine as older and asks it for no drives again.
        if (name === "files") await fresh();
        if (RTL) await app.run(`(document.documentElement.dir = "rtl", true)`);
        await app.run(`window.__mac.set({ row: ${J(row)} })`);
        // away first: what was opened on it is folded again
        await app.run(`(__pill.go({ project: null, screen: { kind: "none" } }), true)`);
        await wait(150);
        await app.run(`(__pill.go({ project: null, screen: ${J(screen)} }), true)`);
        await app.until(`!!document.querySelector(${J(there)})`, 15_000);
        // The steps are folded: opened, as a person who needs them does.
        await wait(500);
        if (name !== "places-folded") await app.run(`(document.querySelectorAll('.u-perm-how [aria-expanded=false], .u-perm-how summary').forEach((b) => b.click()), true)`);
        await wait(700);
        await app.run(`(document.querySelector(${J(el)})?.scrollIntoView({ block: 'center' }), true)`);
        await wait(200);
        const rule = await app.run(RULES);
        rulesRead += rule.read;
        const past = await app.run(`(() => { const r = document.querySelector(${J(el)})?.getBoundingClientRect(); return !r ? 'not drawn' : r.left < 0 || r.right > innerWidth + 1 ? 'past the side' : ''; })()`);
        const file = `14-${label}${RTL ? "-rtl" : ""}-${name}-${state}-${view}-${theme}`;
        if (past) failures.push(`${file}: ${past}`);
        for (const line of await app.run(ORPHANS)) failures.push(`${file}: ${line}`);
        for (const line of await app.run(EARLY)) failures.push(`${file}: ${line}`);
        if (name === "places-top") {
          const top = await app.run(CUA_TOP);
          console.log(`${file}: ${J(top)}`);
          if (!top) failures.push(`${file}: no State that needs permissions`);
          else {
            if (top.gap < 16) failures.push(`${file}: ${top.title} is ${top.gap}px under the line over it`);
            if (top.color === top.fault) failures.push(`${file}: Needs permissions is in the fault colour`);
          }
        }
        if (name === "files") {
          const edges = await app.run(DRIVE_EDGES);
          console.log(`${file}: ${J(edges)}`);
          if (!edges?.length) failures.push(`${file}: no locked drive beside Macintosh HD`);
          for (const d of edges ?? []) {
            if (Math.abs(d.icon) > 0.6 || Math.abs(d.words) > 0.6) failures.push(`${file}: ${d.name} is ${d.icon}px (icon) and ${d.words}px (name) off Macintosh HD`);
            if (!d.stacked && Math.abs(d.column) > 0.6) failures.push(`${file}: ${d.name}'s pill ends ${d.column}px off the column, ${d.window}px from the window`);
          }
        }
        if (name === "files" || name === "file-access") {
          const steps = await app.run(`[...document.querySelectorAll('.u-perm')].find((p) => p.textContent.includes('Archive'))?.querySelector('.u-perm-steps')?.innerText ?? ''`);
          const plus = steps.includes("Click +"), turnOn = steps.includes("Turn on Pill");
          if (state.endsWith("27-3") ? !plus || turnOn : plus) failures.push(`${file}: Archive's steps are another macOS's: ${J(steps)}`);
        }
        for (const off of rule.bad) failures.push(`${file}: ${off}`);
        writeFileSync(join(out, `${file}.png`), Buffer.from((await app.send("Page.captureScreenshot", { format: "png" })).data, "base64"));
        count++;
        if (name === "file-access") {
          const at = await app.run(DRIVE_STEPS), none = state.endsWith("27-3");
          if (none ? at.lead || at.rows.some((r) => !r.steps) : !at.lead || at.rows.some((r) => r.steps)) failures.push(`${file}: one line for every drive, or each its own steps: ${J(at)}`);
          if (!none) continue;
          // Checked again with its steps open: open while the answer is out, and once it is the same.
          await app.run(`([...document.querySelectorAll('.pfab .u-perm')].find((p) => p.textContent.includes('Archive')).querySelector('.u-perm-a button').click(), true)`);
          await wait(400);
          const during = (await app.run(DRIVE_STEPS)).rows.find((r) => r.name === "Archive");
          await app.until(`![...document.querySelectorAll('.pfab .u-state')].some((e) => e.textContent.trim() === 'Checking')`, 5_000);
          await wait(300);
          const back = (await app.run(DRIVE_STEPS)).rows.find((r) => r.name === "Archive");
          console.log(`${file}: checked again ${J({ during, back })}`);
          if (during.word !== "Checking" || !during.open || back.word !== "Needs access" || !back.open) failures.push(`${file}: the open steps fold while the drive is checked again: ${J({ during, back })}`);
        }
      }
    }
    console.log(`places ${label} ${view}`);
  } catch (e) {
    failures.push(`${view}: ${e?.stack ?? e}`);
    writeFileSync(join(out, `FAIL-${label}-${view}.png`), Buffer.from((await app.send("Page.captureScreenshot", { format: "png" })).data, "base64"));
  } finally {
    await app.close();
  }
}
if (!rulesRead) failures.push("no rule between two rows was read");
console.log(`${count} pictures, ${rulesRead} rules read, ${failures.length} with something wrong`);
for (const f of failures) console.error(`FAIL ${f}`);
process.exit(failures.length ? 1 : 0);
