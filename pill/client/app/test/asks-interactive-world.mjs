// The asks of interactive asks (slice 2), raised against a real hub the way agents raise them: a `model` part, a `text`
// part that starts filled, one proposed rule, a bundle of proposed settings, and two whole new projects (accounting, on
// the default models, handing its setup discussion what was learned; engineering, its team's models picked). Read by the real-hub test (test/asks-interactive-e2e.test.mjs)
// and the real surfaces' contact sheet (test/asks-interactive-real-shots.mjs). Every name here is made up.

import { execFileSync } from "node:child_process";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";

export const HUB = resolve(dirname(fileURLToPath(import.meta.url)), "../../../target/release/pill-hub");
export const rows = (hub, kind) => JSON.parse(execFileSync(HUB, ["get", "rows", JSON.stringify({ kind }), "--data", hub]).toString()).result.map((r) => r.row);
/** A command, as the member, or as a thread (`thread`): what an agent sends. */
export const cmd = (hub, name, args, thread) =>
  JSON.parse(execFileSync(HUB, ["cmd", name, JSON.stringify(args), ...(thread ? ["--as-thread-id", thread] : []), "--data", hub], { stdio: ["ignore", "pipe", "pipe"] }).toString());
export const madeId = (out) => out?.result?.output?.row?.id ?? out?.output?.row?.id ?? out?.result?.row?.id ?? out?.row?.id ?? null;
export const askOf = (out) => out?.result?.output?.ask ?? out?.output?.ask ?? null;
export const J = JSON.stringify;
export const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
export async function waitFor(what, get, ms = 20_000) {
  const end = Date.now() + ms;
  for (;;) {
    const v = get();
    if (v) return v;
    if (Date.now() > end) throw new Error(`timed out: ${what}`);
    await sleep(150);
  }
}

/** Long enough that a thread's card offers Read it all (more than 80 words: `AskCard.tsx` `large`). */
const LONG_CONTEXT =
  "Reviews have slipped for three weeks: changes merge with nobody reading them, and two broke the billing page. This sets up how reviews go from now on. " +
  "A rule says every change gets one reviewer before it merges, so nothing lands unread. A reviewer role runs those reviews on a strong model, two at once, " +
  "so the queue never waits more than a few hours. Edit the rule's words or the role before you confirm: what you leave is what is made, and nothing is made until you say yes. " +
  "If the team is small this week, set the reviewer to one at once.";

/**
 * Raises every ask, each from a thread of its own (Home's, or the project's for settings), and says each one's id and
 * the thread it is in. `project`: the project the settings are proposed in.
 */
export function seedAsks(hub, project, tag = "") {
  const home = (title) => madeId(cmd(hub, "thread.create", { title: `${title}${tag}` }));
  const inProject = (title) => madeId(cmd(hub, "thread.create", { project, title: `${title}${tag}` }));
  const raised = (what, out) => {
    const ask = askOf(out);
    if (!ask?.id) throw new Error(`${what} was not asked: ${J(out).slice(0, 800)}`);
    return ask;
  };
  const out = {};

  const writer = home("Release notes");
  out.model = raised(
    "the model part",
    cmd(
      hub,
      "ask.raise",
      {
        title: `Pick a model for the release writer${tag}`,
        context: "The writer drafts the weekly release notes from merged work. Long, careful drafts read best on a strong model.",
        parts: [{ id: "writer", kind: "model", question: "Which model should the writer run on?", suggested: { model: "claude-opus-5-5", effort: "high" }, why: "Strongest at long, careful drafts", allow_clear: true }],
      },
      writer,
    ),
  );
  out.text = raised(
    "the text proposal",
    cmd(
      hub,
      "ask.raise",
      {
        title: `This week's release note${tag}`,
        context: "Drafted from the changes merged this week. Edit it as you like: what you send is published.",
        parts: [{ id: "note", kind: "text", question: "Publish this release note?", multiline: true, initial: "Faster sync on slow connections.\nAsk cards let you edit a proposal before you approve it.", placeholder: "One line per change" }],
      },
      writer,
    ),
  );

  // Settings are proposed by the project's Hive: a discussion of its own (as `outcome.propose` is in asks-v2-native-ux).
  const lead =
    madeId(cmd(hub, "discussion.create", { project, title: `Weekly review${tag}`, first_message: "Set up how reviews go." })) ??
    rows(hub, "thread").find((t) => t.project === project && t.kind === "discussion")?.id ??
    inProject("Weekly review");
  const scope = { kind: "project", project };
  out.rule = raised(
    "the proposed rule",
    cmd(hub, "settings.propose", { title: `Add the review rule${tag}`, context: "One reviewer for every change, so nothing merges unread.", changes: [{ change: { name: "rule.add", args: { scope, text: "Every change gets one reviewer before it merges." } }, why: "Nothing merges unread" }] }, lead),
  );
  out.bundle = raised(
    "the bundle",
    cmd(
      hub,
      "settings.propose",
      {
        title: `Set up the weekly review${tag}`,
        context: LONG_CONTEXT,
        together: true,
        changes: [
          { change: { name: "rule.add", args: { scope, text: "Two reviewers for anything that touches billing." } }, why: "Billing broke twice" },
          { change: { name: "role.create", args: { scope, name: `reviewer${tag.replace(/\W+/g, "-").toLowerCase()}`, text: "Reads each change before it merges and says what to fix.", at_once: 2 } }, why: "Someone has to run the reviews" },
        ],
      },
      lead,
    ),
  );

  const planner = home("Plan the books");
  out.accounting = raised(
    "the accounting project",
    cmd(
      hub,
      "project.propose",
      {
        name: `Bookkeeping${tag}`,
        icon: { kind: "glyph", glyph: "book" },
        context: "You said you want help with the studio's monthly close. This makes a project for it, with its team.",
        metadata: { covers: "Monthly close, receipts and invoices for the studio", goals: ["Close November by the 5th"], ways: ["Never pay an invoice without asking first"] },
      },
      planner,
    ),
  );
  const builder = home("Plan the dashboard");
  out.engineering = raised(
    "the engineering project",
    cmd(
      hub,
      "project.propose",
      {
        name: `Atlas Web${tag}`,
        context: "You asked for a project for the customer dashboard. This makes it, with its team.",
        hive: { model: { model: "Opus 5.5", harness: "claude-code", effort: "High" }, why: "Coordinates reviews and releases" },
        workhorse: { model: { model: "Sonnet 5.5", harness: "claude-code", effort: "Medium" }, why: "Builds and tests changes", at_once: 6 },
      },
      builder,
    ),
  );
  return out;
}

/**
 * Raises the asks about one role (a proposed role's own card, `asks/ProposalCard.tsx`), in the discussion `lead` of
 * `project`: a new role with every kind of grant and limit set, a change to a role there (its model, how many at once,
 * what it may do), and one like it the member has answered. `kept`: a role in OpenCode on Medium given another model, which
 * two harnesses run, and a fallback in a harness with no mark of its own. `elsewhere`: a bundle about another project's
 * role and rule, which the asker's own words never say.
 */
export function seedRoleAsks(hub, project, lead) {
  const named = (kind, name) => {
    const id = rows(hub, kind).find((r) => r.name === name && (kind !== "role" || r.scope?.project === project))?.id;
    if (!id) throw new Error(`the demo has no ${kind} ${name}`);
    return id;
  };
  const raised = (what, out) => {
    const ask = askOf(out);
    if (!ask?.id) throw new Error(`${what} was not asked: ${J(out).slice(0, 800)}`);
    return ask;
  };
  const place = named("place", "Studio server");
  const node = rows(hub, "node").find((n) => n.name === "Studio server")?.id;
  const out = {};
  out.grants = raised(
    "the role with grants",
    cmd(
      hub,
      "settings.propose",
      {
        title: "Audit every release",
        context: "Two releases went out last month with a check still failing. This adds a role that audits each one before it ships.",
        changes: [
          {
            change: {
              name: "role.create",
              args: {
                scope: { kind: "project", project },
                name: "auditor",
                text: "Audits a release once its checks pass, and holds it when one does not.",
                model: "Opus 5.5",
                harness: "claude-code",
                effort: "High",
                fallbacks: [{ model: "Sonnet 5.5", harness: "claude-code", effort: "Medium" }, { model: "Haiku 5.5", harness: "claude-code", effort: "Medium" }],
                reads_only: true,
                may_use: { connections: [named("connection", "Better Stack")], places: [place] },
                may_decide: ["deploy"],
                asks_first: "commands",
                at_once: 1,
                ...(node ? { target: `node:${node}` } : {}),
              },
            },
            why: "It holds a release itself, so it needs to approve deploys",
          },
        ],
      },
      lead,
    ),
  );
  out.update = raised(
    "the role's change",
    cmd(hub, "role.update", { role: named("role", "Tester"), model: "Opus 5.5", harness: "claude-code", effort: "High", at_once: 4, reads_only: true }, lead),
  );
  // Sonnet 5.5 and Haiku 5.5 run in OpenCode too (on a provider of its own: the demo's is switched off), and Haiku in
  // the studio's own runner: Claude Code, first by name, is the one the catalogue gives for either named alone.
  for (const harness of ["opencode", "studio-runner"]) cmd(hub, "harness.add", { name: harness, version: "1" });
  const runs = (model, harnesses) => cmd(hub, "model.update", { model, names: { harnesses: harnesses.map((harness) => ({ harness, name: model.toLowerCase().replace(/\s+/g, "-") })) } });
  cmd(hub, "api_provider.add", { name: "Studio router", preset: "custom", base_url: "https://router.example/v1", wire: "openai_compatible", models: { "Sonnet 5.5": "studio/sonnet-5.5", "Haiku 5.5": "studio/haiku-5.5" }, harnesses: ["opencode"], verify: false, key: "demo-studio-router" });
  runs("Sonnet 5.5", ["claude-code", "opencode"]);
  runs("Haiku 5.5", ["claude-code", "opencode", "studio-runner"]);
  const researcher = madeId(cmd(hub, "role.create", { scope: { kind: "project", project }, name: "Researcher", text: "Long reading and careful summaries.", model: "Haiku 5.5", harness: "opencode", effort: "Medium" }));
  if (!researcher) throw new Error("the role Researcher was not made");
  out.kept = raised("the kept harness", cmd(hub, "role.update", { role: researcher, model: "Sonnet 5.5", fallbacks: [{ model: "Haiku 5.5", harness: "studio-runner", effort: "Low" }] }, lead));
  const harbor = rows(hub, "project").find((p) => p.name === "Harbor launch")?.id;
  const inHarbor = { kind: "project", project: harbor };
  const press = madeId(cmd(hub, "role.create", { scope: inHarbor, name: "Press", text: "Writes to the press and places the ads.", model: "Opus 5.5", harness: "claude-code", effort: "High" }));
  const venue = madeId(cmd(hub, "rule.add", { scope: inHarbor, text: "Every invitation names the old pier." }));
  if (!harbor || !press || !venue) throw new Error(`Harbor launch, its role and its rule: ${J([harbor, press, venue])}`);
  out.elsewhere = raised(
    "the bundle about another project",
    cmd(
      hub,
      "settings.propose",
      {
        title: "Get launch week moving",
        context: "Ads are bought the day they run, and nobody can say yes to one. The invitations also still name the wrong venue.",
        together: true,
        changes: [
          { change: { name: "role.update", args: { role: press, may_decide: ["spends"], at_once: 2 } }, why: "An ad slot is gone within the hour" },
          { change: { name: "rule.edit", args: { rule: venue, text: "Every invitation names the harbor hall." } }, why: "The launch moved indoors" },
        ],
      },
      lead,
    ),
  );
  const workhorse = rows(hub, "role").find((r) => r.project_role === "workhorse" && r.scope?.project === project)?.id;
  out.answered = raised("the answered change", cmd(hub, "role.update", { role: workhorse, at_once: 6, text: "Builds and tests each change in its own worktree.", drafts_outward: true }, lead));
  const said = cmd(hub, "ask.answer", { ask: out.answered.id, part: out.answered.parts[0].id, value: { kind: "yes" }, through: "web" });
  if (said?.ok === false) throw new Error(`the change was not answered: ${J(said).slice(0, 400)}`);
  return out;
}

/** The projects of a rollout besides the one it is proposed in, each with the glyph it wears. */
export const ROLLOUT_PROJECTS = [
  ["Harbor Books", "book"], ["Tide Router", "arrows"], ["Lantern Studio", "star"], ["Quiet Ledger", "page"], ["Field Notes", "flag"], ["Atlas Crypto Desk", "shield"],
  ["Northwind Support", "heart"], ["Paper Wallet", "folder"], ["Orchard Site", "house"], ["Signal Lab", "bolt"], ["Studio Servers", "server"], ["Release Room and Night Shift", "gear"],
];

/**
 * A rollout proposed by `lead` (a discussion of `project`): one role's model changed in thirteen projects, `project` its
 * own among them, and a rule for the whole workspace, last. `few`: three changes in three places, read whole on a card.
 */
export function seedRollout(hub, project, lead, tag = "") {
  const raised = (what, out) => {
    const ask = askOf(out);
    if (!ask?.id) throw new Error(`${what} was not asked: ${J(out).slice(0, 800)}`);
    return ask;
  };
  const made = ROLLOUT_PROJECTS.map(([name, glyph]) => {
    const id = madeId(cmd(hub, "project.create", { name: `${name}${tag}` }));
    cmd(hub, "project.set_icon", { project: id, icon: { kind: "glyph", glyph } });
    return id;
  });
  const roles = [project, ...made].map((id) => madeId(cmd(hub, "role.create", { scope: { kind: "project", project: id }, name: "gate-auditor", text: "Reads the exact reviewed commit and says what blocks it.", model: "Sonnet 5.5", harness: "claude-code", effort: "Medium" })));
  const audit = (role) => ({ change: { name: "role.update", args: { role, model: "Opus 5.5", harness: "claude-code", effort: "High" } }, why: "" });
  const rule = { change: { name: "rule.add", args: { scope: { kind: "workspace" }, text: "An audit names the commit it read, and one that read another commit does not count." } }, why: "Two audits read a stale branch" };
  const context = "Blind audits missed two regressions last week on the smaller model. This moves every project's auditor to the stronger one, and says once for the workspace what an audit has to name.";
  const propose = (title, changes, together) => raised(title, cmd(hub, "settings.propose", { title: `${title}${tag}`, context, together, changes }, lead));
  return {
    projects: [project, ...made],
    roles,
    rollout: propose("Move every auditor to the stronger model", [...roles.map(audit), rule], true),
    few: propose("Try the stronger auditor in two projects", [audit(roles[1]), audit(roles[0]), { ...rule, change: { ...rule.change, args: { ...rule.change.args, text: "An audit is one page at most." } } }], false),
  };
}

/** Longer than the hub says on one line (240 characters: `native_ask_blocks.rs` `LONG`). */
const LONG_RULE =
  "Every invitation names the old pier, the hour the doors open and who to ask for at the gate. It goes out two weeks before the day, in the guest's own language, and says how to get there by tram. Nobody is written to twice: a guest who has answered is left alone until the week itself.";

/**
 * What the cards say of what stays or was, each raised by a thread of its own in `project`: another project's rule, its
 * words changed, short and long; a long one's privacy alone; and a role's model alone beside a long list of fallbacks
 * that stays. A thread each, as the rules' asks are of one title.
 */
export function seedWasAsks(hub, project) {
  const harbor = rows(hub, "project").find((p) => p.name === "Harbor launch")?.id;
  if (!harbor) throw new Error("the demo has no project Harbor launch");
  const raised = (what, name, args) => {
    const out = cmd(hub, name, args, madeId(cmd(hub, "thread.create", { project, title: `Shots: ${what}` })));
    const ask = askOf(out);
    if (!ask?.id) throw new Error(`${what} was not asked: ${J(out).slice(0, 800)}`);
    return ask;
  };
  const rule = (text) => madeId(cmd(hub, "rule.add", { scope: { kind: "project", project: harbor }, text }));
  const [short, long, secret] = [rule("Ads run in the morning paper."), rule(LONG_RULE), rule(LONG_RULE.replace("invitation", "press note"))];
  const out = {};
  out.ruleShort = raised("a short rule's change", "rule.edit", { rule: short, text: "Ads run in the evening paper." });
  out.ruleLong = raised("a long rule's change", "rule.edit", { rule: long, text: LONG_RULE.replace("the old pier", "the harbor hall").replace("two weeks", "three weeks") });
  out.rulePrivate = raised("a long rule's privacy", "rule.edit", { rule: secret, private: true });
  // Haiku 5.5 offers no High.
  const fallbacks = ["Opus 5.5", "Sonnet 5.5", "Haiku 5.5"].flatMap((model) => ["High", "Medium", "Low"].filter((effort) => model !== "Haiku 5.5" || effort !== "High").map((effort) => ({ model, harness: "claude-code", effort })));
  const editor = madeId(cmd(hub, "role.create", { scope: { kind: "project", project }, name: "Editor", text: "Reads what goes out, and sends it back with notes.", model: "Opus 5.5", harness: "claude-code", effort: "High", fallbacks }));
  out.fallbacks = raised("a role with many fallbacks", "role.update", { role: editor, model: "Sonnet 5.5" });
  return out;
}
