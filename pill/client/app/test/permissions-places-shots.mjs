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
      await reload(app, { query: theme === "light" ? "?mode=paper" : "?mode=ink" });
      await app.run(`(() => { const P = __pill.the(), read = P.read.bind(P); P.read = async (name, args) => (name === "files.volumes" ? { node: args.node, os: "macos", home: "/Users/sam", volumes: ${J(DRIVES)}, volumes_rev: 1 } : read(name, args)); return true; })()`);
      const PLACES = ["places", { kind: "settings-page", area: "places", path: [node, "computer-use"] }, ".pcu .u-perm-list > li", ".pcu .u-perms"];
      const pictures = STATES.flatMap(([state, row]) => [[state, row, ...PLACES], [state, row, "ask", { kind: "needs", ask }, ".cua-ap", ".cua-ap"]]);
      // Files' rows are a desktop's and a tablet's, and a narrow window's; a phone has the same drives in Settings alone.
      const drives = view === "phone" ? ["file-access", { ...PLACES[1], path: [node, "file-access"] }, ".u-perms .u-perm", ".u-perms"] : ["files", { kind: "files", node }, ".fx-perm .u-perm", ".fx-perm"];
      if (view === "narrow") pictures.length = 0;
      else pictures.push(["27-3-first", STATES[2][1], "places-folded", ...PLACES.slice(1)]);
      pictures.push(["drive-needs-access", STATES[0][1], ...drives]);
      for (const [state, row, name, screen, there, el] of pictures) {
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
        for (const off of rule.bad) failures.push(`${file}: ${off}`);
        writeFileSync(join(out, `${file}.png`), Buffer.from((await app.send("Page.captureScreenshot", { format: "png" })).data, "base64"));
        count++;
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
