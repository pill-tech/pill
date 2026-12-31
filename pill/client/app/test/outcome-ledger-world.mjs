// A project with as many outcomes as a busy one has, for the checks and pictures of its Overview
// (project-overview-v2.test.mjs, project-overview-v2-shots.mjs): 47 open, titles from 12 to 117 characters and one in Chinese, 15 parts
// in seven of them, two put off for later, 21 settled, about 340 open tasks (one outcome alone has more than a page of them),
// 40 in no outcome, 30 an agent works on, three stuck and two on the member. With `now`, five asks, three notices and twelve
// threads at work too, each saying what it does. Made through the hub's own commands, as a project of its own beside the
// demo's. Every name and word is made up.

import { execFile } from "node:child_process";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { promisify } from "node:util";
import { TOUR_HELPERS } from "../demo/discussionTour.mjs";
import { roomOnThisMac } from "./browser.mjs";

const HUB = resolve(dirname(fileURLToPath(import.meta.url)), "../../../target/release/pill-hub");
const J = JSON.stringify;
const exec = promisify(execFile);
const run = async (args) => {
  try {
    return JSON.parse((await exec(HUB, args, { maxBuffer: 64 * 1024 * 1024 })).stdout);
  } catch (e) {
    return JSON.parse(String(e.stdout || "{}") || "{}");
  }
};
/** A command as the member at a terminal, or from a thread's seat (`as`). What was refused is said once, by name. */
export const cmd = async (hub, name, args, as = null) => {
  const out = await run(["cmd", name, J(args), ...(as ? ["--as-thread-id", as] : []), "--data", hub]);
  if (out?.ok === false || out?.result?.ok === false) console.log(`refused ${name} ${J(args).slice(0, 140)}: ${J(out).slice(0, 260)}`);
  return out;
};
export const rows = async (hub, kind) => (await run(["get", "rows", J({ kind }), "--data", hub])).result.map((r) => r.row);
const madeId = (o) => o?.result?.output?.row?.id ?? o?.output?.row?.id ?? o?.result?.output?.item ?? null;

export const OPEN = [
  "Release calendar for the public and internal builds",
  "One design for the desktop, the tablet and the phone",
  "Sandboxes that start in under a second",
  "Integrations people already sign in to, built in",
  "Fewer tokens for the same work: shorter contexts, warm caches and checks that wake a thread only when something changed",
  "Native computer use",
  "Coordinators that keep a hundred threads moving without two of them ever touching the same file at once",
  "Search across every machine",
  "Payout retries that never pay twice",
  "Offline first",
  "Sign-in that survives a new phone",
  "Bank files by region, checked against each bank's own rules before they are sent and again once the receipt is back",
  "Voice notes in every composer",
  "Docs people can edit together",
  "Release notes written from what was merged",
  "把发布说明翻译成中文并在每个版本里保持一致",
  "A model picker with one list for every harness",
  "Backups that are restored every week",
  "Views: small pages an agent keeps up to date",
  "Crash-free sessions above 99.9%",
  "Calendar, mail and reminders the assistant can act on",
  "Spend limits per project",
  "Keyboard paths for every screen",
  "Slides, sheets and documents opened, edited and saved without leaving the thread they were made in",
  "Two people in one workspace",
  "Store listings in twelve languages",
  "Terminal in the browser",
  "Faster cold start on old phones",
  "Vault items shared by approval, once, for one site",
  "Import from the tools people come from",
  "Audit trail for approvals",
  "Images made, edited and upscaled in place",
  "Reviews that read only what changed since the last one",
  "Video calls: notes and follow-ups filed as tasks by themselves",
  "Self-hosted relay",
  "Right-to-left layouts",
  "High contrast, reduced motion and screen readers held to the same bar as every other part of the app",
  "Playbooks that improve",
  "Status page",
  "Usage by model, role and day",
  "Old threads found by meaning",
  "Windows build",
  "Linux packages for the three big families",
  "Public roadmap",
  "Help inside the app",
  "Partner programme",
  "Conference demo",
];
/** The parts of some of them, by their place in `OPEN`. */
const PARTS = {
  1: ["Phone", "Tablet", "Desktop", "Icons and type"],
  2: ["Warm pool", "Snapshots", "Failover between hosts"],
  3: ["Mail", "Calendar"],
  6: ["Claims", "Handoffs"],
  13: ["Comments and suggestions"],
  20: ["Calendar", "Mail"],
  23: ["Sheets"],
};
const LATER = ["Watch app", "Marketplace for shared playbooks"];
const SETTLED = ["First public release", "Sign-in with a passkey", "Dark mode", "Mobile push", "Signed updates", "Daily brief", "Inbox history", "Thread search", "Role pages", "Wiki", "Routines", "Status colours", "Task ranks", "Shared drafts", "Undo for every settle", "Device list", "Rate limits", "Crash reports kept on the device", "Test hub", "Colour tokens", "Settings search"];
/** The threads of the project, and what each says it is doing while it works. */
const WORK = [
  ["Bank files for the north region", "Checked 18 of the 31 files against the new validator."],
  ["Tablet layout, second pass", "Measuring the sidebar at 834 wide."],
  ["Sandbox start times", "Compared cold and warm starts on both hosts."],
  ["Release calendar for January", "Drafting the January calendar from the last four releases."],
  ["Phone dock: badge placement", "Taking the pictures in both themes."],
  ["Payout retries: what is left", "Running the retry tests a third time."],
  ["Calendar parts in one thread", "Read the notes from the last review."],
  ["Icons at 14 and 16 pixels", "Redrawing the grip so its dots land on whole pixels."],
  ["Warm pool sizing", "Read a week of queue times."],
  ["Claims that outlive their thread", "Writing a test for a claim whose thread was archived."],
  ["Import from a spreadsheet", "Matched 212 of 240 rows by name."],
  ["Which outcomes come first this week", "Reading what closed since Monday."],
];
const ASKS = [
  { title: "Approve the January release calendar", parts: [{ kind: "sign_off", what: "The January release calendar", proofs: [{ what: "Review passed", version: "4" }] }] },
  { title: "Which two regions get the new bank files first?", parts: [{ kind: "pick", question: "Which two regions get the new bank files first?", from: ["North", "South", "Islands"] }] },
  { title: "Approve the new phone dock before it merges", parts: [{ kind: "sign_off", what: "The new phone dock", proofs: [{ what: "Checks passed", version: "2" }] }] },
  { title: "Keep the old start-up path for one more release?", parts: [{ kind: "choice", question: "Keep the old start-up path for one more release?", options: [{ id: "keep", label: "Keep it", consequence: "Two paths to test until February" }, { id: "drop", label: "Drop it", consequence: "Old hosts must update first" }], recommended: "keep" }] },
  { title: "What should the partner page say first?", parts: [{ kind: "text", question: "What should the partner page say first?" }] },
];
const NOTICES = ["The warm pool held through the night: every sandbox started in under a second", "Bank files for the south region are in", "The icon sheet is redrawn at both sizes"];
const DOES = ["Write the spec", "Build it behind a flag", "Test on a real device", "Fix what the review found", "Measure it before and after", "Take the pictures", "Read the logs", "Agree the wording", "Remove the old path", "Check it in both themes", "Move the callers over", "Write the tests"];
/** Open tasks each open outcome has in itself, by its place: none in some, more than a page in the second. */
const owedAt = (i) => (i === 1 ? 64 : i === 0 ? 14 : i % 9 === 8 ? 0 : 2 + ((i * 7) % 9));

/**
 * `open`, `loose`: how many outcomes, and tasks in none, for a check that needs fewer. `now`: the demo's port (`app.port`),
 * for one that needs asks, notices and threads at work: the demo's node holds each thread's turn for an hour. `small`: none
 * settled, put off or in parts.
 */
export async function outcomesWorld(hub, { name = "Harbor", open = OPEN.length, loose = 40, now = 0, small = false } = {}) {
  const c = (...a) => cmd(hub, ...a);
  const project = madeId(await c("project.create", { name }));
  const member = (await rows(hub, "member"))[0].id;
  const threads = [];
  const roles = (await rows(hub, "role")).filter((r) => r.project === project && r.project_role !== "hive").map((r) => r.id);
  for (const [i, [title]] of WORK.entries()) threads.push(madeId(await c("thread.create", { project, title, ...(i % 3 !== 2 && roles.length ? { role: roles[i % roles.length] } : {}) })));
  // In their order: a rank is given as each is made.
  const make = async (title, parent) => madeId(await c("outcome.create", { project, title, ...(parent ? { parent } : {}) }));
  const ids = [];
  for (const title of OPEN.slice(0, open)) ids.push(await make(title));
  const parts = [];
  for (const [i, titles] of Object.entries(PARTS)) if (ids[i] && !small) for (const title of titles) parts.push({ of: Number(i), id: await make(title, ids[i]) });
  const later = [];
  for (const title of small ? [] : LATER) {
    const id = await make(title);
    await c("outcome.park", { outcome: id });
    later.push(id);
  }
  const settled = [];
  for (const title of small ? [] : SETTLED) {
    const id = await make(title);
    await c("outcome.close", { outcome: id });
    settled.push(id);
  }
  const file = [];
  const task = (outcome, n, more = {}) => file.push({ outcome, title: `${DOES[n % DOES.length]}${n >= DOES.length ? `, part ${Math.floor(n / DOES.length) + 1}` : ""}`, more });
  ids.forEach((id, i) => {
    for (let n = 0; n < owedAt(i); n++) task(id, n);
  });
  for (const p of parts) for (let n = 0; n < 3 + (p.of % 3); n++) task(p.id, n);
  if (later[0]) task(later[0], 0);
  for (let n = 0; n < loose; n++) task(null, n);
  // On the member, in two of them.
  if (ids[8]) task(ids[8], 9, { holder: { kind: "member", member } });
  if (ids[21]) task(ids[21], 9, { holder: { kind: "member", member } });
  const made = new Map();
  const queue = [...file];
  await Promise.all(
    Array.from({ length: 8 }, async () => {
      for (let t = queue.shift(); t; t = queue.shift()) {
        const id = madeId(await c("item.file", { project, ...(t.outcome ? { outcome: t.outcome } : {}), title: t.title, closes_on: { kind: "manual" }, auto_dispatch: false, ...t.more }));
        if (id && !t.more.holder) made.set(t.outcome, [...(made.get(t.outcome) ?? []), id]);
      }
    }),
  );
  // At work: more of them near the top, as agents go to the highest first. And three stuck.
  // Each outcome's by the threads (their place in WORK) that work on it: one works on two, one on none.
  const work = [[0, 3, 3, 3], [1, 1, 1, 4, 4, 7, 7, 7, 1], [2, 2, 2, 8], [3, 6, 6], [4, 8, 8], [5, 4, 4], [6, 9, 9], [7, 9], [8, 5, 5], [11, 0, 0], [12, 6], [14, 3], [18, 10]].flatMap(([i, ...by]) => (ids[i] ? (made.get(ids[i]) ?? []).slice(0, by.length).map((item, n) => [item, by[n]]) : []));
  for (const p of parts.slice(0, 2)) work.push(...(made.get(p.id) ?? []).slice(0, 1).map((item) => [item, 1]));
  await Promise.all(work.map(([item, by]) => c("item.claim", { item, thread: threads[by], lease: 6 * 3_600_000 })));
  for (const [i, reason] of [[1, "The tablet has no room for both"], [1, "Waits on the new icons"], [4, "The cache is cold after each deploy"]]) {
    const item = ids[i] && (made.get(ids[i]) ?? []).pop();
    if (item) await c("item.stuck", { item, reason });
  }
  let asks = [];
  /** The five asks, raised again as an agent does. */
  const raise = async () => {
    for (const [i, ask] of ASKS.entries()) await c("ask.raise", { thread: threads[i], ...ask });
    return (asks = (await rows(hub, "ask")).filter((a) => a.state === "open" && threads.includes(a.thread)).map((a) => a.id));
  };
  if (now) {
    const busy = async () => (await rows(hub, "thread")).filter((x) => threads.includes(x.id) && x.state === "running").map((x) => x.id);
    roomOnThisMac(hub, 40);
    // The words the demo's node holds a turn on for an hour (demo/discussionTour.mjs).
    for (const thread of threads) await c("thread.send", { thread, text: TOUR_HELPERS["Replay March bank files"] });
    for (let n = 0; n < 120 && (await busy()).length < threads.length; n++) await new Promise((r) => setTimeout(r, 1000));
    for (const [i, [, text]] of WORK.entries())
      await fetch(`http://127.0.0.1:${now}/__demo/say`, { method: "POST", body: J({ thread: threads[i], entries: [{ kind: "text", text }], every_ms: 1, chunk: 200 }) }).then(async (r) => r.ok || console.log(`say: ${await r.text()}`));
    // Each from a thread's seat: raised as the agent does, and a notice the Inbox lists.
    await raise();
    for (const [i, text] of NOTICES.entries()) await c("notice.post", { project, thread: threads[i], text, key: `n${i}` }, threads[i]);
    console.log(`world now: ${(await busy()).length} at work, ${asks.length} asks, ${NOTICES.length} notices`);
  }
  const all = (await rows(hub, "item")).filter((x) => x.project === project && (x.state === "open" || x.state === "later"));
  console.log(`world: ${ids.length} open, ${parts.length} parts, ${later.length} later, ${settled.length} settled, ${all.length} tasks, ${all.filter((x) => x.claim).length} claimed, ${all.filter((x) => x.stuck).length} stuck`);
  return { project, member, threads, ids, parts, later, settled, asks, raise };
}
