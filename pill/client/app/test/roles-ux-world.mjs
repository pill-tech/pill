// A project's roles as a busy project has them, for the pictures and checks of its Roles (roles-ux-shots.mjs,
// roles-page.test.mjs): eight roles on three harnesses with words that say when to use each, one full with turns
// waiting for its room, some with fallbacks, one on a machine of its own, one that only reads, and an old one Hive no
// longer hands work to, with threads still in it. Made through the hub's own commands on the demo's first project.
// Every name, word and address is made up.

import { execFileSync } from "node:child_process";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { addChain } from "./failover-world.mjs";

const here = dirname(fileURLToPath(import.meta.url));
export const HUB = resolve(here, "../../../target/release/pill-hub");
const J = JSON.stringify;
const wait = (ms) => new Promise((r) => setTimeout(r, ms));

const run = (args) => {
  try {
    return JSON.parse(execFileSync(HUB, args, { stdio: ["ignore", "pipe", "pipe"], maxBuffer: 64 * 1024 * 1024 }).toString());
  } catch (e) {
    return JSON.parse(String(e.stdout || "{}") || "{}");
  }
};
/** A command as the member at a terminal, or from a thread's seat (`as`). What was refused is said once, by name. */
export const cmd = (hub, name, args, as = null) => {
  const out = run(["cmd", name, J(args), ...(as ? ["--as-thread-id", as] : []), "--data", hub]);
  const bad = out?.ok === false || out?.result?.ok === false;
  if (bad) console.log(`refused ${name} ${J(args).slice(0, 140)}: ${J(out).slice(0, 260)}`);
  return out;
};
export const rows = (hub, kind) => run(["get", "rows", J({ kind }), "--data", hub]).result.map((r) => r.row);
export const madeId = (o) => o?.result?.output?.row?.id ?? o?.output?.row?.id ?? o?.result?.row?.id ?? o?.row?.id ?? null;

/** What asks the stand-in node for a reply that is still coming while pictures are taken (demo/seed.mjs `STREAM_ASK`). */
const STREAM = "show me a long stream 1600";

const MODELS = [
  { name: "Opus 5.6", harness: "claude-code", id: "claude-opus-5-6", efforts: ["Low", "Medium", "High", "Max"] },
  { name: "GPT-6.1 Terra", harness: "codex", id: "gpt-6.1-terra", efforts: ["Low", "Medium", "High"] },
  { name: "Gemini 4 Neon", harness: "antigravity", id: "gemini-4-neon", efforts: ["Low", "Medium", "High"] },
];

/** The lean seed's role each one is made from (renamed, so its threads stay its own), or a new one. */
export const ROLES = [
  { from: "hive", name: null, model: "Opus 5.6", harness: "claude-code", effort: "High", at_once: null, text: "Coordinates the project: writes the specs, hands work to the other roles, checks what comes back and brings the owner only what is the owner's to decide." },
  { from: "workhorse", name: null, model: "Opus 5.6", harness: "claude-code", effort: "High", at_once: 6, fallbacks: [["Sonnet 5.5", "claude-code", "High"]], text: "Builds features and fixes in a worktree of its own, with the tests that prove them. Takes any task no other role fits." },
  { from: "Review", name: "Reviewer", model: "Opus 5.6", harness: "claude-code", effort: "Max", at_once: 2, reads_only: true, fallbacks: [["Sonnet 5.5", "claude-code", "High"], ["GPT-6.1 Terra", "codex", "High"]], text: "Reads every change before it merges, against its spec, and sorts what it finds into blockers, should-fixes and notes." },
  { from: "Secops", name: "Gate auditor", model: "Gemini 4 Neon", harness: "antigravity", effort: "High", at_once: 2, reads_only: true, text: "Changes to security, sign-in, payments or the schema: a second audit from another model family, before merge." },
  { from: "E2E", name: "Computer use", model: "GPT-6.1 Terra", harness: "codex", effort: "High", at_once: 4, machine: true, asks_first: "commands", text: "Walks a change through a real browser on a desktop, an iPad and a phone, and brings back pictures against the spec." },
  { from: "Tester", name: "Design master", model: "Opus 5.6", harness: "claude-code", effort: "Max", at_once: 3, text: "Any new screen, or a change to how one looks or reads, before the owner sees it." },
  { from: "Deploy", name: "Writer", model: "Gemini 4 Neon", harness: "antigravity", effort: "High", at_once: 1, text: "Release notes, changelogs and update summaries, from what was merged." },
  { from: null, name: "Launch creative", model: "Sonnet 5.5", harness: "claude-code", effort: "High", at_once: 3, auto_dispatch: false, text: "Landing page and launch pictures. That work moved to the Harbor launch project; kept for its past threads." },
];

/**
 * The world set on `hub`'s first project (`project`). Returns its roles by name, and waits until the full role has
 * turns waiting for its room. `done` on what it returns removes the stand-in providers' files.
 */
export async function rolesWorld(hub, project) {
  const c = (name, args, as) => cmd(hub, name, args, as);
  // Every model its roles run on, served: a role's chip then names it as a live one, and its threads run.
  c("account.turn_on", { account: "OpenRouter" });
  for (const m of MODELS) c("model.add", { name: m.name, names: { harnesses: [{ harness: m.harness, name: m.id }] }, efforts: m.efforts });
  c("account.add", { name: "Team key", kind: "key", format: "anthropic", address: "https://api.anthropic.com", credential: "demo-anthropic", models: { "Opus 5.6": "" } });
  c("account.add", { name: "Gemini key", kind: "key", format: "gemini", address: "https://generativelanguage.googleapis.com", credential: "demo-gemini", models: { "Gemini 4 Neon": "" } });
  c("api_provider.set_model", { name: "OpenRouter", model: "GPT-6.1 Terra", id: "openai/gpt-6.1-terra" });
  for (const p of rows(hub, "place")) if (Number(p.at_once ?? 0) < 200) c("place.update", { place: p.id, at_once: 200 });

  const mine = () => rows(hub, "role").filter((r) => r.scope?.project === project);
  const node = rows(hub, "node").find((n) => !n.revoked && /studio/i.test(String(n.name))) ?? rows(hub, "node").find((n) => !n.revoked);
  const byName = {};
  for (const r of ROLES) {
    const was = mine().find((x) => (r.from === "hive" || r.from === "workhorse" ? x.project_role === r.from : x.name === (r.from ?? r.name)));
    const id = was?.id ?? madeId(c("role.create", { scope: { kind: "project", project }, name: r.name }));
    if (!id) continue;
    byName[r.name ?? r.from] = id;
    c("role.update", {
      role: id,
      ...(r.name && r.name !== was?.name ? { name: r.name } : {}),
      text: r.text,
      model: r.model,
      harness: r.harness,
      effort: r.effort,
      ...(r.at_once ? { at_once: r.at_once } : { clear: ["at_once"] }),
      ...(r.reads_only ? { reads_only: true } : {}),
      ...(r.fallbacks ? { fallbacks: r.fallbacks.map(([model, harness, effort]) => ({ model, harness, effort })) } : {}),
      ...(r.asks_first ? { asks_first: r.asks_first } : {}),
      ...(r.auto_dispatch === false ? { auto_dispatch: false } : {}),
      ...(r.machine && node ? { target: `node:${node.id}` } : {}),
    });
  }

  // The demo's own first turns told and at rest before any of these is asked: a place still full of them would be what a
  // turn waits for (it keeps the first reason it is given), and the counts would move under the pictures.
  const ours = new Set(Object.values(byName));
  const counted = () => rows(hub, "thread").some((t) => t.state === "running" && ours.has(t.role) && !(t.role === byName.hive && t.turn_by?.kind === "member"));
  let quiet = 0;
  for (let i = 0; i < 600 && quiet < 10; i++) {
    quiet = counted() ? 0 : quiet + 1;
    await wait(300);
  }
  // Threads at work, started from a Hive discussion as its helpers, each still replying while the pictures are taken:
  // one asked, then seen to run, before the next.
  const discussion = rows(hub, "thread").find((t) => t.project === project && t.role === byName.hive && t.state !== "archived");
  const start = (role, title, text) => {
    const id = discussion && byName[role] ? madeId(c("thread.create", { project, title, role: byName[role] }, discussion.id)) : null;
    if (id && text) c("thread.send", { thread: id, text });
    return id;
  };
  const stateOf = (id) => rows(hub, "thread").find((t) => t.id === id)?.state;
  const works = async (role, title) => {
    const id = start(role, title, STREAM);
    for (let i = 0; i < 100 && stateOf(id) !== "running"; i++) await wait(200);
    if (stateOf(id) !== "running") console.log(`note: ${title} is ${stateOf(id)}, not running`);
  };
  // Past work, in a role in use and in the one Hive no longer hands work to: said once, then at rest.
  const past = [["Design master", "Inbox on an iPad held upright"], ["Design master", "Contrast of quiet words in light mode"], ["Launch creative", "Launch page, second look"], ["Launch creative", "Press kit pictures"], ["Launch creative", "Launch film stills"]].map(([role, title]) => start(role, title, `${title}.`));
  for (let i = 0; i < 200 && past.some((id) => ["running", "queued"].includes(stateOf(id))); i++) await wait(300);
  for (const title of ["Retry a failed payout within the hour", "Bank file names by region", "Cursor reads for the board"]) await works("workhorse", title);
  for (const title of ["Review: payout retries", "Review: board cursor reads"]) await works("Reviewer", title);
  await works("Computer use", "Walk the new sign-in on an iPad");
  await works("Design master", "Empty states for Outcomes");
  // Two more than Reviewer has room for.
  for (const title of ["Review: bank file names", "Review: sign-in on a new device"]) start("Reviewer", title, STREAM);
  const held = () => rows(hub, "queue_entry").filter((e) => e.waits_for?.kind === "role" && e.waits_for.role === byName.Reviewer).length;
  for (let i = 0; i < 100 && held() < 2; i++) await wait(200);
  if (held() < 2) {
    const theirs = rows(hub, "thread").filter((t) => t.role === byName.Reviewer);
    console.log(`note: ${held()} turns wait for Reviewer's room, not 2: ${J(theirs.map((t) => [t.title, t.state, rows(hub, "queue_entry").find((e) => e.who?.thread === t.id)?.waits_for ?? null, t.last_turn?.how ?? t.last_turn ?? null]))}`.slice(0, 1600));
  }
  // Where a role with no place of its own runs, named: an order of cloud sandboxes. Set once the threads above are at
  // work or waiting, as none of these providers runs anything.
  const chain = addChain(hub);
  c("workspace.set_target", { target: "sandbox:auto" });
  for (const r of mine()) console.log(`role ${r.name}: ${J({ model: r.model, harness: r.harness, effort: r.effort, at_once: r.at_once, auto_dispatch: r.auto_dispatch, target: !!r.target, fallbacks: r.fallbacks?.length ?? 0 })}`);
  Object.defineProperty(byName, "done", { value: chain.done, enumerable: false });
  return byName;
}
