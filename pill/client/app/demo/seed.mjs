// A workspace to look at: projects, outcomes, discussions with asks, and a
// thread outside any project. Written through the hub's own commands, as
// the member at a terminal. `threads` adds that many more discussions to
// the first project, for measuring. `rich` adds the rich workspace on top
// (demo/rich.mjs); the tests run without it.

import { LEASE, enrich } from "./rich.mjs";

const HARNESSES = [
  { name: "claude-code", models: [["Opus 5.5", ["Low", "Medium", "High", "Max"]], ["Sonnet 5.5", ["Low", "Medium", "High"]], ["Haiku 5.5", ["Low", "Medium"]]] },
  { name: "codex", models: [["GPT-6 Sol", ["Low", "Medium", "High"]], ["GPT-6 Terra", ["Low", "Medium", "High"]]] },
];

const PROJECTS = [
  {
    name: "Cobalt",
    icon: "picture",
    outcomes: ["Companion app v1", "Release paths tested end to end", "Signed artifacts live", "Trustworthy full QA test run", "Alerts only fire for real problems"],
    // Put off for later: in the same lists after the ranked ones, tagged, so every pass over the seed draws one.
    later: ["Offline mode for the field team's tablets"],
    discussions: [
      ["Client address in the dashboard", "The dashboard still logs the load balancer's address, not the client's. Fix it and show me before and after."],
      ["Dev rebuild runbook", "Write the runbook for rebuilding dev from nothing, and test it once."],
      ["Acceptance plan", "Draft the acceptance plan for the companion app."],
      ["Morgan Patel", "Morgan asked about the API change. Draft an answer."],
      ["Manager update", "Prepare Thursday's update for the manager."],
      ["Queue permissions", "Why does the job queue reject the new worker?"],
      ["Rollback plan", "What is our rollback plan for the artifact store?"],
      ["Build queue load test", "Load test the build queue at twice last month's peak.", "Opus 5.5"],
    ],
  },
  { name: "Harbor launch", icon: "anchor", outcomes: ["Launch page live", "Pricing settled"], discussions: [["Launch checklist", "What is left before launch?"], ["Press kit", "Collect what the press kit needs."]] },
  { name: "Security report", icon: "shield", outcomes: ["Findings triaged"], discussions: [["Dependency audit", "Audit the dependencies for known issues."]] },
  { name: "Field notes", outcomes: [], discussions: [["Interview notes", "Summarize this week's interviews."]] },
];

// Cobalt's icon: 16a's drawing (a C on navy), a 64 px PNG.
const COBALT_PNG = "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";

/**
 * Places of every kind the boards draw (10g), with room: the cloud's sandboxes (boat.dev, integrated, its key kept
 * by the hub: a stand-in, as nothing here calls boat.dev). Jobs run on the nodes or in cloud sandboxes, so there is
 * no jobs-only place. This Mac is added above; the Studio
 * server and the Home server are paired nodes (demo/run.mjs pairs them), each given its place by the hub.
 */
/** A place, with its kind where the hub keeps kinds (8c8020c90), and without it on an older hub. */
function addPlace(cmd, args) {
  const out = cmd("place.add", args, true);
  return out?.ok === false ? cmd("place.add", { ...args, kind: undefined }, true) : out;
}

function everyPlace({ cmd }) {
  cmd("sandbox_provider.add", { kind: "integrated", plugin: "boat.dev", name: "Cloud sandboxes", key: "demo-boat-key-0123456789" }, true);
}

/**
 * How each harness gets in, in the states the record keeps beside ok: Claude Code's one sign-in needs signing in,
 * Codex runs on the one API provider that lists it (switched off), Antigravity's sign-in waits on the member.
 */
function everyAccount({ cmd }) {
  // A sign-in with no credential yet needs signing in (an older row's provider name, `Anthropic`, is Claude's). It
  // serves Haiku 5.5 alone: an account on Opus 5.5 would take Build queue load test's turn, which the demo keeps
  // queued behind its model.
  cmd("account.add", { name: "Claude Max", provider: "Anthropic", kind: "sign_in", plan: "Max", format: "messages", address: "https://api.anthropic.com", models: { "Haiku 5.5": "" } }, true);
  // An API provider the hub holds by key, not tried (the demo reaches no provider).
  // Codex runs on OpenRouter (no Codex sign-in here), so OpenRouter serves Codex's two models: a harness on a
  // provider runs that provider's models alone.
  // Switched off once the seed's Codex threads and roles are made (`seed`'s end): the hub makes nothing on a harness
  // with nothing to run on.
  cmd("api_provider.add", { name: "OpenRouter", preset: "openrouter", wire: "openai_compatible", models: { "GPT-6 Sol": "openai/gpt-6-sol", "GPT-6 Terra": "openai/gpt-6-terra" }, harnesses: ["codex", "opencode"], verify: false, key: "demo-openrouter" }, true);
  // A Google sign-in the hub runs itself, waiting on the member: its page to open, the address it lands on to paste.
  cmd("account.add", { name: "Antigravity Ultra", provider: "google-antigravity", kind: "sign_in", plan: "Ultra", format: "gemini", address: "https://daily-cloudcode-pa.googleapis.com", models: { "Gemini 3.8 Flash": "" } }, true);
  cmd("account.sign_in", { account: "Antigravity Ultra" }, true);
}

/** A project's playbooks: one with a role and a check, one plain; another project's, to copy in. */
function everyPlaybook({ cmd, rows }, project, pi) {
  const role = (name) => rows("role").find((r) => r.name === name && (r.scope?.kind !== "project" || r.scope.project === project))?.id;
  const books =
    pi === 0
      ? [
          {
            name: "Release",
            guidance: "Cut from main once the nightly QA run is green. Hold the deploy if a release path test failed in the last day.",
            steps: [
              { title: "Freeze main and tag the release", closes_on: { kind: "manual" } },
              { title: "Run the full QA suite on staging", ...(role("Tester") ? { role: role("Tester") } : {}), closes_on: { kind: "check", name: "qa-suite" } },
              { title: "Sign off the release notes", closes_on: { kind: "answer" } },
              { title: "Deploy to production", closes_on: { kind: "event", pattern: "deploy.finished" } },
            ],
          },
          { name: "Incident follow-up", guidance: "", steps: [{ title: "Write the timeline", closes_on: { kind: "manual" } }, { title: "File the fixes", closes_on: { kind: "manual" } }] },
        ]
      : pi === 1
        ? [{ name: "Launch day", guidance: "Everything ships at 9am Pacific.", steps: [{ title: "Publish the launch page", closes_on: { kind: "manual" } }, { title: "Send the press kit", closes_on: { kind: "manual" } }] }]
        : [];
  for (const b of books) cmd("playbook.create", { scope: { kind: "project", project }, ...b }, true);
}

/**
 * Connections of each kind: a Git forge, a chat channel, an MCP tool, a provider's alerts. The record makes each in
 * test; the hub does not check readers yet (record part 9), so none reaches ok, failing or signed out here.
 */
function everyConnection({ cmd }) {
  const one = (name, what, needs) =>
    cmd("connection.make", { name, reader: `demo/readers/${name.toLowerCase().replace(/\W+/g, "-")}.mjs`, runs_on: { on: "kind", kind: "any" }, declares: { reads: [{ what }], things: [], events: [], does: [], needs } }, true);
  one("Forgejo", "Changes and their checks", [{ kind: "tool", name: "fj" }]);
  one("Cliq", "Direct messages, mentions and channels", [{ kind: "sign_in", name: "Zoho" }]);
  one("Linear", "Issues and their comments", [{ kind: "secret", name: "linear-key" }]);
  one("Better Stack", "Alerts", [{ kind: "secret", name: "betterstack-token" }]);
}

/**
 * The project's wiki (spec 21): three pages as the member wrote them, one of each state the topic list draws beside
 * fresh: one flagged stale, one pinned. Hive Review stays off, as in every project until the member turns it on.
 */
export const WIKI_PAGES = [
  {
    slug: "architecture",
    title: "Architecture",
    summary: "The services, where each runs, and how a request moves between them",
    body: [
      "## Services",
      "",
      "- **Gateway** takes every request from outside, checks the session and passes it on.",
      "- **API** holds the business rules. It is the only service that writes to the main database.",
      "- **Workers** take slow jobs off a queue: exports, emails, nightly reports.",
      "",
      "## A request",
      "",
      "1. The gateway checks the session cookie and adds the caller's address as a header.",
      "2. The API reads and writes the main database inside one transaction.",
      "3. Anything slow is put on the queue, and the API answers at once.",
      "",
      "## Where things run",
      "",
      "| Service | Runs on | Scales by |",
      "| --- | --- | --- |",
      "| Gateway | Edge nodes | Requests a second |",
      "| API | App cluster | CPU |",
      "| Workers | App cluster | Queue length |",
    ].join("\n"),
  },
  {
    slug: "environments",
    title: "Environments",
    summary: "Dev, staging and production: their addresses, how each is deployed and who can reach it",
    body: [
      "## Dev",
      "",
      "Rebuilt from a clean checkout every night. Anyone on the team can deploy to it.",
      "",
      "## Staging",
      "",
      "A copy of production with test data. Deploys go out from `main` after the QA run passes.",
      "",
      "## Production",
      "",
      "Deploys need an approval. Roll back by starting the previous version; nothing else is undone by hand.",
    ].join("\n"),
    stale: "Staging moved to the new cluster, so its address and deploy steps here are out of date.",
  },
  {
    slug: "decisions",
    title: "Decisions",
    summary: "Choices made on purpose, and the reason for each",
    body: [
      "- **One database writer.** Only the API writes to the main database, so every rule lives in one place.",
      "- **Queues for anything slow.** A request never waits on an export or an email.",
      "- **Roll forward first.** A bad deploy is fixed by the next one when that takes under an hour; otherwise roll back.",
    ].join("\n"),
    pinned: true,
  },
];

function projectWiki({ cmd, project }) {
  for (const p of WIKI_PAGES) {
    const out = cmd("wiki.write", { project, slug: p.slug, title: p.title, summary: p.summary, body: p.body, expected_version: 0, change_summary: "New doc" });
    if (out?.ok === false) continue;
    if (p.stale) cmd("wiki.flag_stale", { project, slug: p.slug, reason: p.stale });
    if (p.pinned) cmd("wiki.pin", { project, slug: p.slug, pinned: true });
  }
}

/**
 * Two asks for a gate, which Always is offered on (Wave E follow-up 2): a post on a public page, and a text to one
 * person. Both raised from the second thread's seat (an ask for a gate is a thread's), beside `everyKind`'s:
 * layout-lint's Desk walks only the first two threads (`deskViews`), so it draws the line under Always (`.ask-alw`) on
 * both. Each action is said in words: a send's own key (`channel.send:…`) is Pill's alone, and refused in a thread's ask.
 */
function gatedAsks({ cmd, project, threads }) {
  const [, perms] = threads;
  // An agent's ask needs its context, and an approval where it acts and how it is undone: refused without (said
  // aloud here, never quiet, so the lint never walks on without them).
  if (perms) {
    cmd("ask.raise", {
      title: "Post tonight's rebuild on the status page",
      gate: "outside",
      context: "Dev rebuilds tonight from 22:00 for about 30 minutes, and the team asked for a heads-up on the public status page first. Approve to post the note; decline and the rebuild goes ahead unannounced.",
      parts: [{ kind: "approve", action: "Post a note on the status page", does: "Says dev rebuilds tonight from 22:00, for about 30 minutes", where: "The public status page", undo: "Take the note down" }],
    }, false, perms);
    cmd("ask.raise", {
      title: "Text Jordan the rollback window",
      gate: "outside",
      context: "Jordan runs support tonight and needs the rollback window before 21:00 to warn customers. Approve to text it; decline and they hear it in the morning stand-up.",
      parts: [{ kind: "approve", action: "Text Jordan Lee on iMessage", does: "Sends “The rollback window is 22:00 to 22:30 tonight.”", where: "iMessage, to Jordan Lee", undo: "A sent message can't be taken back" }],
    }, false, perms);
  }
}

/** One ask of each kind the card draws, and a large one with a page (round 32). */
function everyKind({ cmd, made, project, threads }) {
  const [, perms, rollback] = threads;
  // The page's content is kept by the hub; a client reads it with `get` page.
  const report = made(
    cmd("page.create", { project, thread: perms, title: "capacity-report.md", kind: "report", content: "# CI capacity\n\nOver the last 11 runs the 182 jobs used 34,864 s of runner time on average.\n14 shards reserve 29,400 s, so every run went over.\n" }, true),
  );
  cmd("ask.raise", {
    thread: perms,
    title: "14 shards can’t fit the runner budget",
    blocking: true,
    attachments: [
      ...(report ? [{ kind: "page", page: report, note: "The full report" }] : []),
      { kind: "link", at: "https://github.com/example/ci/pull/412", title: "PR #412", note: "Splits the browser suites" },
    ],
    // The brief (round 32): what was measured, and what is not measured yet.
    context: "Over the last 11 runs the 182 jobs used 34,864 s of runner time on average. 14 shards reserve 29,400 s, so every run went over.",
    figures: [
      { label: "Observed", value: "34,864 s", note: "Average of 11 runs" },
      { label: "Reserved", value: "29,400 s", note: "14 shards of 2,100 s" },
      { label: "Fits in 18", value: "Yes", note: "2,936 s to spare" },
    ],
    plan: [
      { text: "Add 4 runners to the pool.", stops_if: "one fails its health check." },
      { text: "Run the full suite once on 18 shards.", stops_if: "the run uses more than 37,800 s." },
    ],
    not_measured: [
      { kind: "projected", text: "Fits in 18 is worked out from the 11 runs, none of which used 18 shards." },
      { kind: "not_checked", text: "AED 900 is the list price; the first invoice hasn’t come in yet." },
    ],
    parts: [
      {
        kind: "choice",
        question: "Which scope should we take?",
        options: [
          { id: "18", label: "Move to 18 shards", consequence: "Fits with 2,936 s to spare. Needs 4 more runners, about AED 900 a month." },
          { id: "budget", label: "Raise the budget", consequence: "Stays on 14 shards at 35,000 s a run. Every run takes about 6 min longer." },
          { id: "drop", label: "Drop 12 slow jobs", consequence: "Fits on 14 shards today. Those jobs run nightly, so a break shows a day later." },
        ],
        recommended: "18",
      },
      { kind: "approve", action: "Move CI to 18 shards", does: "Adds 4 runners, then runs the full suite once on 18 shards", where: "CI on the Studio server", undo: "Switch back to 14 shards" },
    ],
  });
  cmd("ask.raise", { thread: rollback, title: "Keep the old duration field in v1?", parts: [{ kind: "choice", question: "Keep duration in v1 until March?", options: [{ id: "keep", label: "Keep it", consequence: "Old clients keep working until March" }, { id: "drop", label: "Drop it", consequence: "Old clients break on the next release" }], recommended: "keep" }] });
  cmd("ask.raise", { thread: perms, title: "Duration shows on build history", parts: [{ kind: "sign_off", what: "Duration shows on build history", proofs: [{ what: "Review passed", version: "4" }, { what: "Checks passed", version: "4" }] }] });
  cmd("ask.raise", { thread: rollback, title: "Six press photos of the harbour", parts: [{ kind: "spend", vendor: "Northlight Images", item: "Six press photos of the harbour, 12-month licence", amount: 18400, currency: "AED", how_often: "once" }] });
  cmd("ask.raise", { thread: rollback, title: "Who should hear about the rollback?", parts: [{ kind: "pick", question: "Who should hear about the rollback?", from: ["Morgan Patel", "Nadia Brooks", "Owen Park"] }] });
  cmd("ask.raise", { thread: perms, title: "Change Reviewer’s instructions", parts: [{ kind: "change", of: { kind: "rule" }, before: "Read the whole change before judging.", after: "Read the whole change before judging. List every blocking finding in one pass." }] });
  // A large change: two rules, each read before and after in Pierre's diff.
  cmd("ask.raise", {
    thread: perms,
    title: "Tighten how changes are reviewed",
    parts: [
      { kind: "change", of: { kind: "rule" }, before: "Run the tests that touch the change.\nAsk for a second review on release scripts.", after: "Run the whole suite before asking for review.\nAsk for a second review on release scripts and on anything that changes a migration." },
      { kind: "change", of: { kind: "rule" }, before: "Say what changed in the pull request.", after: "Say what changed in the pull request, and how it was tested." },
    ],
  });
}

/**
 * Hive Mind v2 legibility: what the project's discussions settled (HM-5 decisions), read by a Discussion's provenance
 * chips, and asks that look alike. Cobalt: decisions in four discussions, one replaced by a later one from another
 * discussion (a cross-discussion chain), one retracted, and two alike from different discussions. Harbor launch: both
 * discussions linked to one Outcome, and two open asks worded alike in one discussion (the Inbox says nothing of it).
 * Recorded as the member, naming each discussion.
 */
export function hiveLegibility({ cmd, rows, cobalt, harbor }) {
  // `cmd(name, args, quiet, as)`: `as` a thread's id sends it from that thread's seat (demo/run.mjs).
  const threadOf = (project, title) => rows("thread").find((t) => t.project === project && t.title === title)?.id ?? null;
  const decided = (project, title) => rows("decision").find((d) => d.project === project && d.title === title)?.id ?? null;
  // The owner's decisions as the member; an agent's from its discussion's own seat (a member's is always the owner's).
  const record = (project, thread, title, statement, { decided_by, ...more } = {}) => {
    const at = threadOf(project, thread);
    if (!at) return null;
    if (decided_by === "agent") cmd("decision.record", { title, statement, ...more }, true, at);
    else cmd("decision.record", { project, thread: at, title, statement, ...more }, true);
    return decided(project, title);
  };
  if (cobalt) {
    const first = record(cobalt, "Rollback plan", "Artifact store rollback", "Roll the artifact store back by rebuilding it from the last tag.", { decided_by: "agent", rationale: "A rebuild needs nothing kept." });
    if (first)
      record(cobalt, "Dev rebuild runbook", "Artifact store rollback from snapshots", "Restore the artifact store from its last signed snapshot, then rebuild dev from the runbook.", { decided_by: "owner", supersedes: first, rationale: "A rebuild from the tag took 41 minutes; a snapshot restores in 6." });
    record(cobalt, "Client address in the dashboard", "Client address header", "Read the client's address from X-Forwarded-For at the gateway, never from the load balancer.", { decided_by: "owner" });
    record(cobalt, "Queue permissions", "Job queue worker role", "New job queue workers get the queue-writer role when they are created.", { decided_by: "agent" });
    record(cobalt, "Build queue load test", "Load test job queue worker role", "Load test job queue workers get the queue-writer role when they are created too.", { decided_by: "agent" });
    // Two more Discussions settled alike, so "Queue permissions" hears from three of its siblings.
    record(cobalt, "Acceptance plan", "Acceptance job queue worker role", "Acceptance run job queue workers get the queue-writer role when they are created.", { decided_by: "agent" });
    record(cobalt, "Morgan Patel", "Job queue worker role in the API answer", "Tell Morgan new job queue workers get the queue-writer role when they are created.", { decided_by: "owner" });
    const gone = record(cobalt, "Manager update", "Thursday update format", "Send Thursday's update as a one-page summary.", { decided_by: "agent" });
    if (gone) cmd("decision.retract", { id: gone }, true);
  }
  if (harbor) {
    const launch = rows("outcome").find((o) => o.project === harbor && o.title === "Launch page live")?.id;
    for (const title of ["Launch checklist", "Press kit"]) {
      const thread = threadOf(harbor, title);
      if (launch && thread) cmd("thread.link", { thread, outcome: launch }, true);
    }
    const press = threadOf(harbor, "Press kit");
    if (press) {
      cmd("ask.raise", { thread: press, title: "Hero headline for the launch page", parts: [{ kind: "text", question: "Which headline should the launch page hero use?" }] }, true);
      cmd("ask.raise", { thread: press, title: "Launch page hero headline", parts: [{ kind: "text", question: "Pick the launch page hero headline." }] }, true);
    }
  }
}

export function seed({ cmd, made, rows, threads, long = 0, folders = [], channel = null, scaleOutcomes = 0, rich = false, realistic = false, owner = null }) {
  for (const h of HARNESSES) cmd("harness.add", { name: h.name, version: "1" }, true);
  for (const h of HARNESSES)
    for (const [name, efforts] of h.models) cmd("model.add", { name, names: { harnesses: [{ harness: h.name, name: name.toLowerCase().replace(/\s+/g, "-") }] }, efforts }, true);
  // An account serves Sonnet 5.5 and one GPT-6 Sol (no key is kept: the stand-in node runs every turn).
  // Nothing serves Opus 5.5, so a thread on it is queued.
  cmd("account.add", { name: "Anthropic", kind: "key", format: "anthropic", address: "https://api.anthropic.com", credential: "demo-anthropic", models: { "Sonnet 5.5": "" } }, true);
  cmd("account.add", { name: "OpenAI", kind: "key", format: "openai", address: "https://api.openai.com", credential: "demo-openai", models: { "GPT-6 Sol": "" } }, true);
  // The hub runs the system and never a thread; the same Mac runs threads as a node of its own (the first launch's
  // default). This Mac runs eight at once: the seed's own first turns (some two dozen, its busy discussions among them)
  // take all eight as the demo starts and the rest queue behind them, so This Mac has no room to spare (nor does a Hive
  // check-in find any). A test that wakes a turn and waits on it asks for room (`openApp({ room })`, test/browser.mjs).
  // Build queue load test queues behind Opus 5.5, which nothing serves, not for room.
  addPlace(cmd, { provider: "here", name: "Hub", kind: "hub", where: "here", at_once: 1, when_full: { then: "queue" } });
  addPlace(cmd, { provider: "here", name: "This Mac", kind: "node", where: "here", at_once: 8, when_full: { then: "queue" } });
  const place = rows("place").find((r) => r.name === "This Mac")?.id ?? null;
  // The workspace's assistant goes by Pill-E.
  cmd("workspace.name_assistant", { name: "Pill-E" }, true);
  everyPlace({ cmd });
  everyAccount({ cmd });
  everyConnection({ cmd });
  const out = { projects: [], threads: [], long: [] };
  let agents = null;
  for (const [pi, p] of PROJECTS.entries()) {
    const project = made(cmd("project.create", { name: p.name })) ?? rows("project").find((r) => r.name === p.name)?.id;
    if (!project) continue;
    out.projects.push(project);
    // Icons as 16a draws the rail: a picture, two glyphs, and a project left on its letter.
    if (p.icon === "picture") {
      const at = cmd("picture.upload", { data: COBALT_PNG }, true)?.result?.output?.at;
      if (at) cmd("project.set_icon", { project, icon: { kind: "picture", at } }, true);
    } else if (p.icon) cmd("project.set_icon", { project, icon: { kind: "glyph", glyph: p.icon } }, true);
    const outcomes = p.outcomes.map((title) => made(cmd("outcome.create", { project, title })));
    for (const title of p.later ?? []) {
      const parked = made(cmd("outcome.create", { project, title }));
      // Months away: it never comes back to the ranked ones while the demo runs.
      if (parked) cmd("outcome.park", { outcome: parked, wake: Date.now() + 90 * 86_400_000 });
    }
    for (const [title, first, model] of p.discussions) {
      const thread = made(cmd("thread.create", { project, title, harness: "claude-code", ...(model ? { model } : {}), ...(place ? { place } : {}) }));
      if (!thread) continue;
      out.threads.push(thread);
      cmd("thread.send", { thread, text: first });
      // The board's agents start early, before the other discussions, so the column's latest stay the member's own.
      if (pi === 0 && out.threads.length === 1) agents = boardAgents({ cmd, made, rows, project, hive: thread, outcome: outcomes[0] ?? null });
    }
    // A role of the project's own beside Hive and Workhorse, on another harness (its playbook gives it a step).
    if (pi === 0) cmd("role.create", { scope: { kind: "project", project }, name: "Tester", model: "GPT-6 Sol", harness: "codex", effort: "Medium" }, true);
    everyPlaybook({ cmd, rows }, project, pi);
    if (pi === 0) {
      // What changed: about a thread, the thread is what the line is about.
      const titled = (title) => rows("thread").find((t) => t.project === project && t.title === title)?.id;
      cmd("notice.post", { project, thread: titled("Dev rebuild runbook"), text: "rebuilt dev in 41 min", key: "rebuild" }, true);
      cmd("notice.post", { project, thread: titled("Queue permissions"), text: "found the new worker's role missing", key: "queue" }, true);
      cmd("notice.post", { project, text: "Nightly QA run passed", key: "qa" }, true);
      projectWiki({ cmd, project });
      for (const [name, text, every] of [["Nightly QA run", "Run the full QA suite on dev and report what failed.", 86_400_000], ["Alert review", "Review the alerts that fired today and tune the noisy ones.", 86_400_000]])
        cmd("routine.create", { scope: { kind: "project", project }, name, when: { kind: "every", interval: every }, does: { kind: "turn", text, to: { kind: "same_thread" } }, settings: { ends: { kind: "never" } } }, true);
      for (const r of rows("routine")) if (r.state !== "on") cmd("routine.turn_on", { routine: r.id }, true);
      // RF-2: the first folder bound to This Mac's machine, the rest on any machine (a bare path), so the Folders
      // ledger and Files show both. With no machine known yet, every folder stays on any machine.
      const mac = rows("place").find((r) => r.name === "This Mac")?.node ?? null;
      if (folders.length) cmd("project.set_sent", { project, sent: { folders: folders.map((path, i) => (i === 0 && mac ? { path, node: mac } : path)) } }, true);
      const [caller, , , morgan, manager] = out.threads;
      // The restart holds up work: an item it is about, with three waiting on it.
      const outcome = outcomes[0] ?? rows("outcome").find((o) => o.project === project)?.id;
      if (outcome) cmd("outcome.state", { outcome, text: "Dev rebuild runs end to end from a clean checkout, the dashboard logs the client's real address, and smoke checks pass after the gateway restart." }, true);
      const file = (title, waits = [], more = {}) => cmd("item.file", { project, ...(outcome ? { outcome } : {}), title, closes_on: { kind: "manual" }, waits_on: waits.map((item) => ({ on: { kind: "item", item } })), ...more }, true)?.result?.output?.item ?? null;
      const restart = file("Restart the dashboard proxy on dev", [], { body: "The gateway keeps the old caller header after the config change. Restart it on dev so the smoke test sees the new one.", source: { kind: "thread", thread: caller } });
      // A part of the outcome, with a task of its own held outside.
      const part = outcome && made(cmd("outcome.create", { project, parent: outcome, title: "Dashboard ingress and client IP" }));
      if (part) {
        cmd("item.file", { project, outcome: part, title: "Firewall change by the hosting team", holder: { kind: "outside", who: "Morgan Patel" }, gate: ["outside"], closes_on: { kind: "manual" } }, true);
        cmd("item.file", { project, outcome: part, title: "Confirm the office address ranges", body: "Two ranges from the office network. Say which count as the office.", closes_on: { kind: "manual" } }, true);
      }
      const smoke = restart && file("Smoke test the dashboard on dev", [restart]);
      if (smoke) for (const title of ["Sign off the client address fix", "Rebuild the dev runbook's checks"]) file(title, [smoke]);
      cmd("ask.raise", {
        thread: caller,
        ...(restart ? { item: restart } : {}),
        title: "Restart the dashboard proxy on dev",
        blocking: true,
        parts: [{ kind: "approve", action: "Restart the gateway", does: "Restarts one service for about 40 seconds", where: "dev on Studio server", undo: "Start the previous version" }],
      });
      cmd("ask.raise", {
        thread: morgan,
        title: "Answer Morgan on the API change",
        parts: [{ kind: "draft", recipient: "Morgan Patel", text: "The v2 endpoint keeps the old fields until March. The new duration field is duration_ms.", quoted: "Will v2 break our client?" }],
      });
      cmd("ask.raise", {
        thread: manager,
        title: "Notify partners about the v2 rollout",
        parts: [
          { kind: "draft", recipient: "Morgan Patel", text: "Heads up: v2 goes live on Thursday at 10:00 UTC. The old duration field stays until March." },
          { kind: "draft", recipient: "Nadia Brooks", text: "Hi Nadia, v2 launches Thursday 10:00 UTC. Could your team verify the webhook signature before then?" },
          { kind: "draft", recipient: "Owen Park", text: "Owen, we are cutting over to v2 on Thursday 10:00 UTC. Let us know if you want to hold your account on v1 for a week." },
        ],
      });
      cmd("ask.raise", {
        thread: manager,
        title: "Which name for the duration field in v2?",
        parts: [{ kind: "choice", question: "Which name for the duration field in v2?", options: [{ id: "duration_ms", label: "duration_ms", consequence: "Matches the logs" }, { id: "dur_ms", label: "dur_ms", consequence: "Shorter, matches the old API" }] , recommended: "duration_ms" }],
      });
      cmd("ask.raise", { thread: out.threads[1], title: "Is a nightly rebuild enough?", parts: [{ kind: "text", question: "Is a nightly rebuild of dev enough, or do you want one on every merge?" }] });
      cmd("ask.raise", { thread: out.threads[1], title: "What should the release notes highlight?", parts: [{ kind: "text", multiline: true, question: "List the key changes or caveats you want called out in Friday’s release notes." }] });
      everyKind({ cmd, made, project, threads: out.threads });
      if (agents) board({ cmd, rows, project, a: agents });
      if (agents) rolesAtWork({ cmd, made, rows, project, outcome: outcomes[1] ?? null, roles: agents.roles, threads: out.threads, hive: agents.hive });
    }
    // Threads with a long history (the node tells it once their first turn ends).
    for (let i = 0; pi === 0 && i < long; i++) {
      const t = made(cmd("thread.create", { project, title: `Long history ${i + 1}`, harness: "claude-code" }, true));
      if (!t) continue;
      out.long.push(t);
      cmd("thread.send", { thread: t, text: "Walk me through the artifact store." }, true);
    }
    for (let i = 0; pi === 0 && i < threads; i++) {
      const t = made(cmd("thread.create", { project, title: `Measured thread ${i + 1}`, harness: "claude-code" }, true));
      if (t) out.threads.push(t);
    }
  }
  // A task waiting on another project's task: Cobalt's sign-up waits on Harbor launch's post.
  const [cobalt, harbor] = out.projects;
  if (cobalt && harbor) {
    const at = (project) => rows("outcome").find((o) => o.project === project && !o.parent)?.id;
    const filed = (project, title, waits = []) => cmd("item.file", { project, ...(at(project) ? { outcome: at(project) } : {}), title, closes_on: { kind: "manual" }, waits_on: waits.map((item) => ({ on: { kind: "item", item } })) }, true)?.result?.output?.item ?? null;
    const post = filed(harbor, "Launch post approved");
    if (post) filed(cobalt, "Turn on the new sign-up for everyone", [post]);
  }
  hiveLegibility({ cmd, rows, cobalt, harbor });
  // A few settled outcomes on Cobalt so the Settled fold is immediately visible.
  if (cobalt) {
    for (const title of ["v0 ledger migration completed", "Legacy webhook keys rotated", "Staging cluster right-sized"]) {
      const oid = made(cmd("outcome.create", { project: cobalt, title }));
      if (oid) cmd("outcome.close", { outcome: oid });
    }
  }
  // A large project for testing 500 open outcomes (3-digit ranks, pagination) + settled outcomes.
  if (scaleOutcomes > 0) {
    const big = made(cmd("project.create", { name: "Platform backlog" }));
    if (big) {
      out.projects.push(big);
      const templates = [
        "Artifact cache cleanup",
        "Zero-downtime Postgres upgrade across read replicas",
        "Rate limiter token bucket tuning",
        "Audit log export to cold storage",
        "Fix stale cache invalidation on build history",
        "Automate TLS certificate renewal for edge nodes",
        "Latency budget for order matching engine",
        "Webhook delivery retry backoff policy",
        "Multi-region failover drill and runbook verification",
        "Clean up orphaned sandbox environments",
      ];
      for (let i = 1; i <= scaleOutcomes; i++) {
        const title = `${templates[(i - 1) % templates.length]} #${i}`;
        cmd("outcome.create", { project: big, title });
      }
      const settled = [
        "Migrate CI runners to arm64",
        "Deprecate v1 public REST endpoints",
        "SOC2 Type II evidence collection",
        "Remove legacy Redis session store",
        "Standardize structured JSON logging",
        "Rotate production signing keys",
        "Enable strict CSP headers on the dashboard",
        "Archive 2024 analytics partitions",
        "Consolidate alert routing in PagerDuty",
        "Upgrade Postgres to 18",
        "Harden SSH bastion access rules",
        "Backfill missing fee currency rows",
        "Retire unused staging load balancers",
        "Document incident postmortem template",
      ];
      for (const title of settled) {
        const oid = made(cmd("outcome.create", { project: big, title }));
        if (oid) cmd("outcome.close", { outcome: oid });
      }
    }
  }
  // Hive runs on Sonnet 5.5 at medium in every project.
  for (const role of rows("role").filter((r) => r.name === "hive")) cmd("role.update", { role: role.id, model: "Sonnet 5.5", harness: "claude-code", effort: "Medium" }, true);
  chats({ cmd, made, rows, place, channel });
  if (cobalt) gatedAsks({ cmd, project: cobalt, threads: out.threads });
  assistant({ cmd, rows });
  const outside = made(cmd("thread.create", { title: "Weekend plans", harness: "codex", model: "GPT-6 Sol", ...(place ? { place } : {}) }));
  if (outside) {
    cmd("thread.send", { thread: outside, text: "Find a quiet place for brunch on Saturday near the marina." });
    // An ask outside any project: Home's count.
    cmd("ask.raise", { thread: outside, title: "Which brunch place?", parts: [{ kind: "choice", question: "Which brunch place?", options: [{ id: "wharf", label: "The Wharf", consequence: "Quiet terrace, a table at 11:00" }, { id: "dock", label: "Dock 7", consequence: "Busier, open until 15:00" }], recommended: "wharf" }] });
  }
  // Contact wikis in the rich demo and the realistic one, so realistic-density QA walks them too.
  if (rich || realistic) contactWikis({ cmd, rows });
  // Fine-tuned hive minds beside them (AHM-S4): one shared with you alone, one in the Trusted circle and kept private.
  if (rich || realistic) hiveMinds({ cmd, rows });
  if (rich) out.rich = enrich({ cmd, made, rows, owner: owner ?? rows("member")[0]?.id ?? null, place });
  // Metered media and 3D renders (NI-W7), in the rich demo alone: the tests' lean workspace keeps its counts.
  if (rich) out.renders = mediaRenders({ cmd, made, rows, place });
  // The switched-off provider Codex runs on: its threads and roles stay, and the picker offers none of its models.
  cmd("account.turn_off", { account: "OpenRouter" }, true);
  return out;
}

/** Noor, on iMessage, and what she writes there once the demo is up (`demo/run.mjs` posts it to the channel). */
/**
 * The project's agent board: eight channels, agents of six roles talking in
 * them (each from its own thread's seat: the member never posts), tasks the
 * member seeded and agents claimed, live leases, a hold waiting on the
 * member's approval, two schedules and a bench result with data.
 */
/** The project's role agents: Hive starts each thread (a member names no role), on its role's harness and model. */
function boardAgents({ cmd, made, rows, project, hive, outcome = null }) {
  const roleNamed = (name) => rows("role").find((r) => r.name === name && (r.scope?.project === project || r.scope?.kind === "workspace"))?.id;
  const role = (name, model, harness) => roleNamed(name) ?? made(cmd("role.create", { scope: { kind: "project", project }, name, model, harness, effort: "High" }, true));
  const roles = {
    workhorse: rows("role").find((r) => r.project_role === "workhorse" && r.scope?.project === project)?.id ?? roleNamed("Workhorse"),
    review: role("Review", "Opus 5.5", "claude-code"),
    e2e: role("E2E", "GPT-6 Terra", "codex"),
    secops: role("Secops", "Opus 5.5", "claude-code"),
    deploy: role("Deploy", "GPT-6 Sol", "codex"),
  };
  // Hive's own agents are started from its seat as its helpers, on the project's first outcome, so each is reached
  // from the discussion it began in and from the outcome; a helper's helper names whose helper it is.
  const agent = (title, r, by = hive) =>
    by && roles[r] ? made(cmd("thread.create", { project, title, role: roles[r], parent: { thread: by, as: "helper" }, ...(outcome ? { outcomes: [outcome] } : {}) }, false, by)) : null;
  const a = {
    roles,
    hive,
    w1: agent("Cursor pagination for board reads", "workhorse"),
    w2: agent("FTS5 index on board posts", "workhorse"),
    w3: agent("Virtualised stream in Board.tsx", "workhorse"),
    r1: agent("Review PR #184", "review"),
    r2: agent("Review PR #181", "review"),
    e1: agent("E2E: board burst at 500/s", "e2e"),
    e2: agent("E2E: lease reaper", "e2e"),
    s1: agent("Agent-only post grants", "secops"),
    d1: agent("Prod deploy train", "deploy"),
  };
  // Subagents that start their own: the cursor work hands its migration to a helper, which has it checked on a copy
  // of prod; the burst test has a helper profile the run, and that helper has its numbers reviewed.
  a.w1m = agent("Migration for seq cursors", "workhorse", a.w1);
  a.w1mc = agent("Check the migration on a prod copy", "e2e", a.w1m);
  a.e1p = agent("Profile the 500/s burst", "workhorse", a.e1);
  a.e1pr = agent("Review the burst profile", "review", a.e1p);
  for (const [who, text] of [
    ["w1m", "Write the migration that adds seq to old posts, then have it checked on a copy of prod."],
    ["w1mc", "Run the seq migration on last night's prod copy and time it."],
    ["e1p", "Profile the hub during the 500/s burst and find the slowest step."],
    ["e1pr", "Review the burst profile and say whether the slowest step is real."],
  ])
    if (a[who]) cmd("thread.send", { thread: a[who], text }, true);
  // Their Helper blocks are told with each starter's turns, from the record (demo/run.mjs `helpersOf`).
  return a;
}

function board({ cmd, rows, project, a }) {
  const seqOf = (out) => out?.result?.output?.board?.seq ?? null;
  const by = (who, command, args) => (a[who] ? cmd(command, { ...args }, true, a[who]) : null);
  const post = (who, channel, body, labels = {}, data) => seqOf(by(who, "board.post", { channel, body, labels, ...(data ? { data } : {}) }));
  const reply = (who, thread, body, labels = {}, data) => (thread ? seqOf(by(who, "board.reply", { thread, body, labels, ...(data ? { data } : {}) })) : null);
  const seedTask = (channel, text, labels = {}, more = {}) => seqOf(cmd("board.task_create", { project, channel, text, labels, ...more }, true));
  const claim = (who, seq, lease = 900) => seq && by(who, "board.task_claim", { seq, lease });

  for (const [path, topic] of [
    ["swarm/hive", "Plans, splits and hand-offs from the hive"],
    ["swarm/standup", "One line per agent per hour"],
    ["dev/hub", "Rust hub: board API, leases, reaper"],
    ["dev/record", "Event-sourced record and schema"],
    ["dev/client", "Solid web client"],
    ["qa/e2e", "End-to-end runs and flake reports"],
    ["deploy/prod", "Production deploy train"],
    ["sec/grants", "Tokens, scopes, who may post"],
  ])
    cmd("board.create_channel", { project, path, topic }, true);

  const sprint = seedTask("swarm/hive", "Sprint 14: board v2", { kind: "epic", sprint: "14" });
  claim("hive", sprint, 3600);
  reply("hive", sprint, "Split into four tracks: `board.read` cursor reads, FTS5, the virtualised stream, agent-only grants. Claim from #dev/hub.");
  reply("w1", sprint, "Taking cursor reads. Plan: `seq > ? ORDER BY seq LIMIT ?`, no OFFSET anywhere.");
  reply("w3", sprint, "Taking the stream. Will measure at 500 msg/s before touching layout.");
  reply("s1", sprint, "Grants are mine. Members lose `board.post`; threads keep it on their own project.");
  reply("w2", sprint, "FTS5 here. Contentless table so the index costs no second copy.");
  reply("r1", sprint, "Ack. Ping me with `review=requested`, I watch that label.");

  const cursor = seqOf(by("hive", "board.task_create", { channel: "dev/hub", text: "Cursor pagination for board reads", labels: { kind: "feature", p: "1", pr: "#184" } }));
  claim("w1", cursor, 900);
  reply("w1", cursor, "Claimed. Lease 15m.");
  post("w1", "dev/hub", "`board.read` now takes `after` as an integer seq. No OFFSET anywhere.", { pr: "#184" });
  reply("w1", cursor, "Bench on 120k rows: p50 0.31 ms, p99 1.9 ms per page of 200. Flat from row 1k to 120k.", {}, { rows: 120000, page: 200, p50_ms: 0.31, p99_ms: 1.9 });
  post("hive", "dev/hub", "Reminder for the reaper: an expired lease goes back to `task=ready`, never silently dropped.");
  by("hive", "board.task_create", { channel: "dev/hub", text: "Lease reaper and ready queue", labels: { kind: "feature", p: "1" } });
  reply("r1", cursor, "PR #184 approved. Two nits inline, neither blocks.", { verdict: "approved" });

  const fts = seqOf(by("hive", "board.task_create", { channel: "dev/record", text: "FTS5 over posts", labels: { kind: "feature", pr: "#185", review: "requested" } }));
  claim("w2", fts, 1800);
  reply("w2", fts, "Contentless FTS5 table, written in the same transaction as the post.");
  reply("r1", fts, "One ask: tokenizer `unicode61 remove_diacritics 2`, agents post a lot of paths. Otherwise fine.", { verdict: "changes" });
  reply("w2", fts, "Switched tokenizer, added `tokenchars '_-./='` so `crates/hub/src/board.rs` is one token.");

  const stream = seedTask("dev/client", "Virtualised stream in Board.tsx", { kind: "feature", p: "2" });
  claim("w3", stream, 1800);
  reply("w3", stream, "Rows are measured once, then cached by seq. 500 msg/s holds 60 fps.", {}, { burst_per_s: 500, frame_p95_ms: 11.2, dom_rows: 64 });
  post("w3", "dev/client", "Waiting on #dev/hub for the frame shape before wiring the socket.", { blocked: "dev/hub" });
  post("hive", "dev/client", "Shape is in PR #184: `board_frame {from, to, msgs}`, one frame per 16 to 50 ms.");
  post("w3", "dev/client", "Got it, wiring now.");

  const burst = seedTask("qa/e2e", "Burst test: 50 agents at 10 msg/s for 5 min", { kind: "test" });
  claim("e1", burst, 900);
  reply("e1", burst, "Run 1: 150,000 posts, 0 lost, 0 duplicated seqs. 50 agents on 10 tasks: 10 claims won, 40 got `nothing_ready`.", {}, { posts: 150000, lost: 0, dup_seq: 0, claims_won: 10 });
  post("e2", "qa/e2e", "Flake: `reaper_requeues_after_expiry` fails 1 in 40 on the offbox runner. Clock skew between hub and test.", { kind: "flake" });
  post("hive", "qa/e2e", "Use the hub clock in the test, don't sleep.");
  post("e2", "qa/e2e", "Done, 400/400 green.", { kind: "flake" });

  post("s1", "sec/grants", "Post requires a thread or the hub. A member's session gets read and admin only.", { pr: "#186" });
  post("s1", "sec/grants", "Admin covers channel create, archive, task seed and label edits. No `body` from a member.");
  post("r2", "sec/grants", "Checked the outside-caller path: an outside grant needs `board.post` named. Default is nothing.", { verdict: "ok" });

  const promote = seedTask("deploy/prod", "Promote train 2026.11.27-a to prod", { train: "2026.11.27-a" });
  if (claim("d1", promote, 900)) by("d1", "board.task_block", { seq: promote, kind: "awaiting_approval", text: "Promoting needs a member's yes" });
  post("d1", "deploy/prod", "Train 2026.11.27-a waiting on PR #184 and #186.", { train: "2026.11.27-a" });
  by("d1", "board.schedule", { channel: "deploy/prod", body: "Check the train again", in: 1200 });
  // Keep a live row through the second theme of a long layout audit.
  // The first follow-up still fires at 20 minutes, this one at the end of Hive's hour-long claim.
  if (cursor) by("r1", "board.schedule", { thread: cursor, body: "Re-run review on PR #184 after the migration lands", in: 3600 });

  post("w1", "swarm/standup", "Cursor reads done, migration up next.");
  post("w3", "swarm/standup", "Stream wired, waiting on review.");
  post("e1", "swarm/standup", "Burst run 2 green. Run 3 at 1,000 msg/s next.");
  post("s1", "swarm/standup", "Grants PR up, #186.");
  post("hive", "swarm/hive", "Halfway check: cursor reads done, FTS in review, stream in progress, grants in review.");
}

/**
 * Several roles on one outcome and in one discussion: Release paths tested end to end has a task held by each of
 * Workhorse, Review, E2E, Secops and Deploy, and the Acceptance plan discussion tags Review and E2E to agree it.
 */
function rolesAtWork({ cmd, made, rows, project, outcome, roles, threads, hive }) {
  const tasks = [
    ["workhorse", "Script the release path from tag to store"],
    ["review", "Review the release script"],
    ["e2e", "Run the release path on staging"],
    ["secops", "Check the signing keys the release uses"],
    ["deploy", "Promote the tested build to prod"],
  ];
  if (outcome)
    for (const [r, title] of tasks) {
      if (!roles[r] || rows("item").some((i) => i.project === project && i.title === title)) continue;
      // Filed with `auto_dispatch` off: Hive places it here, or the hub claims it for a worker of its own the moment it
      // is filed (HM-3), and the helper below is refused its claim.
      const item = cmd("item.file", { project, outcome, title, closes_on: { kind: "manual" }, holder: { kind: "agent", role: roles[r] }, auto_dispatch: false }, true)?.result?.output?.item ?? null;
      // Each role's task in progress on a thread of its own, started from Hive's seat as its helper: never claimed by
      // the discussion, so no task shows under Discussions.
      if (!item || !hive) continue;
      const t = made(cmd("thread.create", { project, title, role: roles[r], outcomes: [outcome], parent: { thread: hive, as: "helper" } }, false, hive));
      if (!t) continue;
      cmd("item.claim", { item, thread: t, lease: LEASE }, true);
    }
  const titles = new Map(rows("thread").map((t) => [t.id, t.title]));
  const plan = threads.find((t) => titles.get(t) === "Acceptance plan");
  if (plan && roles.review && roles.e2e)
    cmd("thread.send", { thread: plan, text: "@Review and @E2E, agree the acceptance plan between you: Review owns what must pass, E2E owns how it is run.", mentions: [{ kind: "role", role: roles.review, name: "Review" }, { kind: "role", role: roles.e2e, name: "E2E" }] }, true);
}

/**
 * The Assistant (Slice E): the member is You on iMessage, and Sara is pre-approved there by name alone, so her first
 * message waits for the member to confirm her handle. Quiet: a hub without the Assistant refuses these and the demo
 * goes on without them. Noor and Jordan Lee are left as `chats` made them here; the rich demo's `contactWikis` then sets
 * Noor Trusted and Jordan Read only.
 */
function assistant({ cmd, rows }) {
  if (!rows("channel").some((c) => c.name === "iMessage")) return;
  cmd("assistant.contact.add_owner_line", { line: "iMessage", handle: "+1 415 555 0100" }, true);
  if (!rows("preapproval").some((p) => p.name_hint === "Sara"))
    cmd("assistant.contact.preapprove", { line: "iMessage", name_hint: "Sara", note: "Padel on Saturday", expires_at: Date.now() + 7 * 86_400_000, access: { tier: "read_only" } }, true);
}

/**
 * Contact wikis (the rich and the realistic demo, and the pictures of them): your own wiki, Noor's (set Trusted) and Jordan Lee's (Read
 * only), each with docs; Lisbon trip, a Trusted group of the three of you, which reads and writes yours and Noor’s (Jordan’s, Read only, is walled off); and
 * Building chat, a Read-only group of the same people, which reads Jordan's alone. Quiet: a hub without contact wikis
 * refuses these and the demo goes on. Returns the ids it made or found.
 */
export function contactWikis({ cmd, rows }) {
  const byName = (name) => rows("contact").find((c) => c.name === name)?.id ?? null;
  const owner = rows("contact").find((c) => c.access?.tier === "owner")?.id ?? null;
  const noor = byName(NOOR.name);
  const jordan = byName("Jordan Lee");
  if (!owner || !noor || !jordan) return null;
  cmd("assistant.contact.set_tier", { contact: noor, access: { tier: "trusted" } }, true);
  cmd("assistant.contact.set_tier", { contact: jordan, access: { tier: "read_only" } }, true);
  const group = (name, address, tier) => {
    let id = byName(name);
    if (!id) id = cmd("contact.add", { name, addresses: [{ channel: "iMessage", address, kind: "group_id" }] }, true)?.result?.output?.contact ?? byName(name);
    if (!id) return null;
    cmd("assistant.contact.set_tier", { contact: id, access: { tier } }, true);
    cmd(
      "assistant.contact.update",
      {
        contact: id,
        member_names: [
          { channel: "iMessage", address: "+1 415 555 0100", kind: "phone", name: "Me" },
          { channel: "iMessage", address: NOOR.address, kind: "phone", name: "Noor" },
          { channel: "iMessage", address: "+1 415 555 0187", kind: "phone", name: "Jordan" },
        ],
      },
      true,
    );
    return id;
  };
  const trustedGroup = group("Lisbon trip", "lisbon-trip", "trusted");
  const readOnlyGroup = group("Building chat", "building-chat", "read_only");
  const docs = [
    [owner, "preferences/food", "Food", "Oat milk, no cilantro, dinner after 20:00", "## Breakfast\n\nOat milk flat white, eggs on weekdays.\n\n## Dinner\n\nAfter 20:00. No cilantro. See [[routines/mornings]]."],
    [owner, "routines/mornings", "Mornings", "Gym at 07:00 on weekdays, coffee after", "Gym at 07:00 Monday to Friday, then coffee. Nothing booked before 09:30."],
    [owner, "people/family", "Family", "Birthdays and who to call first", "Mum: 14 March. Sam: 2 June. Call Sam first for anything about the flat."],
    [owner, "rules", "Rules", "How the assistant answers for you", "Short replies. Never confirm a booking without asking first."],
    [noor, "trips/lisbon", "Lisbon", "21 May, two nights, window seat", "Flies out 21 May, back 23 May. Window seat, carry-on only."],
    [noor, "preferences/food", "Food", "Vegetarian, loves pastel de nata", "Vegetarian. Coffee black. Pastel de nata on any trip."],
    [jordan, "work/hours", "Hours", "Weekdays 09:00 to 17:00, slow to reply after", "Weekdays 09:00 to 17:00. Replies the next morning after that."],
  ];
  for (const [contact, slug, title, summary, body] of docs)
    cmd("wiki.write", { contact, slug, title, summary, body: `# ${title}\n\n${body}`, expected_version: 0, change_summary: "New doc" }, true);
  return { owner, trusted: noor, readOnly: jordan, trustedGroup, readOnlyGroup };
}

/**
 * Fine-tuned hive minds (AHM-S4), beside contact wikis' Noor (Trusted: the Trusted circle) and Jordan Lee (Read only:
 * Off): Ali Karim, Fine-tuned to share his assistant's mind with you alone; and Priya Nair, Fine-tuned into the Trusted
 * circle and kept private from other contacts. On iMessage, quiet: a hub without the hive mind refuses these and the
 * demo goes on. Returns their ids.
 */
export function hiveMinds({ cmd, rows }) {
  if (!rows("channel").some((c) => c.name === "iMessage")) return null;
  const person = (name, address) =>
    rows("contact").find((c) => c.name === name)?.id ?? cmd("contact.add", { name, addresses: [{ channel: "iMessage", address, kind: "phone" }] }, true)?.result?.output?.contact ?? rows("contact").find((c) => c.name === name)?.id ?? null;
  const ali = person("Ali Karim", "+1 415 555 0163");
  const priya = person("Priya Nair", "+1 415 555 0171");
  const fine = { auto_reply: true, public_lookups: true, memory: "read_store", run_tools: true, a2a_enabled: true, wiki: "all_read_own_write" };
  if (ali) cmd("assistant.contact.set_tier", { contact: ali, access: { tier: "custom", caps: { ...fine, memory: "read", a2a_enabled: false, wiki: "own", hive_mind: "with_owner", private_from_contacts: false } } }, true);
  if (priya) cmd("assistant.contact.set_tier", { contact: priya, access: { tier: "custom", caps: { ...fine, hive_mind: "trusted_circle", private_from_contacts: true } } }, true);
  return { withOwner: ali, privateCircle: priya };
}

export const NOOR = { name: "Noor", address: "+1 415 555 0142", text: "Morning! Found two flights for 21 May. Can you check which one works with Sam’s Friday?" };

/**
 * A channel and its people (board 10k): iMessage, written in Texting, run by the demo's channel plugin; Noor, who
 * has a conversation there, and Jordan Lee, who has none yet. Her conversation opens on the member's own word to it,
 * a turn that went out nowhere; what she writes on the channel comes in later (`channel.received`), and the thread
 * answers her by sending (`channel.send`, recorded as `channel.sent`): nothing a turn ends with is sent by itself.
 */
function chats({ cmd, made, rows, place, channel }) {
  if (channel) cmd("plugin.install", channel.install, true);
  cmd("channel.add", channel ? { name: "iMessage", plugin: channel.install.id, secrets: channel.secrets } : { name: "iMessage", kind: "imessage" }, true);
  cmd("channel.style_set", { channel: "iMessage", style: { preset: "texting" } }, true);
  const contact = (name, address) => {
    const had = rows("contact").find((c) => c.name === name);
    if (had) return had.id;
    return cmd("contact.add", { name, addresses: [{ channel: "iMessage", address, kind: "phone" }] }, true)?.result?.output?.contact ?? rows("contact").find((c) => c.name === name)?.id ?? null;
  };
  const noor = contact(NOOR.name, NOOR.address);
  contact("Jordan Lee", "+1 415 555 0187");
  // A contact's conversation runs only where they are set to run: Noor runs on this Mac, which only a trusted contact may.
  if (noor && place) {
    cmd("assistant.contact.set_tier", { contact: noor, access: { tier: "trusted" } }, true);
    cmd("assistant.contact.update", { contact: noor, runs_at: `place:${place}` }, true);
  }
  if (!noor || rows("thread").some((t) => t.origin?.kind === "channel" && t.origin.contact === noor)) return;
  const t = made(cmd("thread.create", { title: "Lisbon flights", harness: "claude-code", origin: { kind: "channel", channel: "iMessage", contact: noor }, ...(place ? { place } : {}) }, true));
  if (t) cmd("thread.send", { thread: t, text: NOOR_BRIEF }, true);
}

/** The member's own word to Noor's conversation: a turn of the thread's, never an answer to her. */
export const NOOR_BRIEF = "Noor’s booking Lisbon for 21 May. Help her pick a flight when she asks.";

/** What the thread sends back to a contact on the channel, with `channel.send` (`demo/run.mjs`). */
export const CHAT_ANSWER = "found two. the 6pm one’s $64 cheaper and Sam’s free by then, want me to hold it?";

/** The hub's own words to a turn taken up again after a cut, as its config says them: never the contact's. */
export const CHAT_CARRY_ON = "Your last turn was cut short: the harness or the machine it ran on went down. Carry on from where it stopped.";

/**
 * A turn on a contact's conversation that their message on the channel began: it, the steps, and the hub's carry-on
 * after a cut. Each as a node writes it: the hub hands a contact's message to their thread as the thread's own, from
 * the line it came in on (`via`); its own carry-on is the thread's too, from no line. Its answer goes back with
 * `channel.send`.
 */
export function chatReply(text, thread) {
  return [
    { kind: "message", from: { kind: "thread", thread }, text: String(text ?? ""), via: "iMessage" },
    { kind: "action", label: "Read Flights-21-May.pdf", state: "done" },
    { kind: "action", label: "Checked your calendar", state: "done" },
    { kind: "message", from: { kind: "thread", thread }, text: CHAT_CARRY_ON },
  ];
}

/** A turn the member began in a contact's conversation: its words stay in the thread. */
export function chatNote(text, member) {
  return [
    { kind: "message", from: { kind: "member", member }, text: String(text ?? ""), in_app: true },
    { kind: "text", text: "I’ll keep Sam’s Friday in mind and check both fares when she writes." },
  ];
}

/** The discussions the demo keeps busy: one in Cobalt and one in Harbor launch, so All projects' queue has two projects running. Two at most: their slow turns are streamed one after another, ahead of every other thread's. */
export const BUSY = ["Queue permissions", "Launch checklist"];

/** What the stand-in node says for a turn: a thought, actions, words. */
/** The member's words that ask a demo thread for a reply the app draws itself (charts, a table, a view, commands). */
export const CANVAS_ASK = "Show me the canvas";

/** A reply with every block the app draws: a bar chart, a line chart, a table, an interactive view and a command to run. */
export function canvasReply(t, member) {
  const block = (lang, body) => `\`\`\`${lang}\n${typeof body === "string" ? body : JSON.stringify(body)}\n\`\`\``;
  return [
    { kind: "message", from: { kind: "member", member }, text: t },
    {
      kind: "text",
      text: [
        "Here is how the week went.",
        block("chart", { kind: "bar", title: "Orders by day", labels: ["Mon", "Tue", "Wed", "Thu", "Fri"], series: [{ name: "Web", values: [120, 140, 98, 160, 175] }, { name: "App", values: [80, 95, 110, 90, 130] }] }),
        block("chart", { kind: "line", title: "Latency", unit: "ms", labels: ["Mon", "Tue", "Wed", "Thu", "Fri"], series: [{ name: "p95", values: [210, 190, 230, 180, 170] }] }),
        block("table", { title: "Slowest routes", columns: [{ key: "route", label: "Route" }, { key: "p95", label: "p95 ms" }, { key: "calls", label: "Calls" }], rows: [{ route: "/orders", p95: 240, calls: 1200 }, { route: "/health", p95: 12, calls: 9000 }, { route: "/cart", p95: 180, calls: 3100 }] }),
        block("html-view", { id: "tiers", title: "Pick a tier", height: 160, html: "<main><p id=said>Pick one</p><button id=team onclick=\"pill.send('chose',{tier:'team'});pill.save({tier:'team'});document.getElementById('said').textContent='Team'\">Team</button> <button id=solo onclick=\"pill.send('chose',{tier:'solo'})\">Solo</button></main>" }),
        "To check it yourself:",
        block("sh", "$ npm test\nok 12 tests"),
      ].join("\n\n"),
    },
  ];
}

/** The message that asks for the lamp, word for word: the files a turn made, linked in its reply (`filesReply`). Only it, so no other demo message that names a lamp gets them. */
export const FILES_ASK = "draw me a lamp";

/**
 * A turn that made files and links them: a picture, a PDF, a page and a note, each a link to its path the app opens,
 * a thought whose reasoning summary opens with its subject in bold, and the directive Codex's Visualize plugin writes
 * for a page (from before it was turned off for pill), which the app shows in its own view.
 */
export function filesReply(text, member, dir, node) {
  const at = (name) => `${dir}/${name}`;
  // As the hub writes a file on a node (docs/record.md): `pill-file://<node>/<percent-encoded path>`, the path keeping
  // its own leading `/`.
  const onNode = (name) => `pill-file://${node ?? ""}/${at(name).split("/").map(encodeURIComponent).join("/")}`;
  return [
    { kind: "message", from: { kind: "member", member }, text: String(text ?? "") },
    { kind: "thinking", text: "**Drawing the lamp**\n\nThe shade first, then the stand, then a *soft* glow under it." },
    { kind: "action", label: "Wrote lamp.svg", state: "done" },
    { kind: "action", label: "Wrote wave-lab.html", state: "done" },
    {
      kind: "text",
      text:
        `Here's the lamp: [lamp.svg](${at("lamp.svg")}). The notes are in [lamp-notes.pdf](${at("lamp-notes.pdf")}) and \`${at("README.md")}\`. The shots are in [Shot list.txt](${onNode("Shot list.txt")}).\n\n` +
        `The glow, as a page you can play with:\n\n\uE200visualize\uE202{"path":"${at("wave-lab.html")}"}\uE201`,
    },
  ];
}

/** The message that asks for a turn whose words come before more work, word for word (`timesReply`). */
export const TIMES_ASK = "show me the times";

/**
 * A turn that says something, then works, then says more: words the turn went on from (a time of their own on hover),
 * a thought streamed in pieces the client joins as the hub would, a call, and its last words.
 */
export function setupReply(text) {
  const name = /^Project setup started for ([^\n]+?)\./.exec(String(text ?? ""))?.[1] ?? "your project";
  return [
    { kind: "message", from: { kind: "system", summary: "Project setup started" }, text: String(text ?? "") },
    { kind: "text", text: `Hi, I'm the Hive for ${name}. Three quick questions and we can start:\n\n1. What is ${name} for, in a line?\n2. What would you like done first?\n3. Is there a folder, a site or a document I should read before I begin?` },
  ];
}

/** A project it proposed was said yes to: what its agent says next. */
export function madeReply(text) {
  const name = /so the project ([^\n(]+?) \(/.exec(String(text ?? ""))?.[1] ?? "The project";
  return [
    { kind: "message", from: { kind: "system", summary: "Ask was answered" }, text: String(text ?? "") },
    { kind: "text", text: `${name} is made. Its Hive is waiting for you in Project setup.` },
  ];
}

export function timesReply(text, member) {
  return [
    { kind: "message", from: { kind: "member", member }, text: String(text ?? "") },
    { kind: "text", text: "First I'll read the log, then rerun the failing test so we know where it stands." },
    { kind: "thinking", text: "**Reading the log**\n\nThe failure is in the transcript detail; one rerun will say whether it holds or was a stale fixture." },
    { kind: "action", label: "Read crates/hub/src/transcripts.rs", state: "done" },
    { kind: "text", text: "The rerun passes: it was the old fixture. Nothing else to change." },
  ];
}

/**
 * The number a message names (its first run of digits), or `fallback` when it names none; never more than `max`, so a
 * typo'd or hostile count (`99999999999`) cannot hold the demo server in a loop building the turn.
 */
function askedCount(text, fallback, max) {
  return Math.min(Number(/(\d+)/.exec(String(text ?? ""))?.[1] ?? fallback), max);
}

/** The most actions a long run of work is told with (`longRun`): past any test's ask (thread-earlier's 2,600). */
const MAX_LONG_RUN = 10_000;
/** The most parts a long stream is told in (`longStream`): past any test's ask (600, about eleven minutes). */
const MAX_LONG_STREAM = 2_000;

/** The message that asks for a long run of work, word for word; a number in it says how many actions (`longRun`). */
export const LONG_RUN_ASK = "show me a long run of work";

/**
 * A turn that is mostly work: the member's message, a thought, then `count` actions (240 unless the message names a
 * number, never more than `MAX_LONG_RUN`), the context compacted after the first 100 and 200, and a last word. Each
 * action is a piece of its own, so the actions alone outnumber a thread's first window while they fold into a few rows.
 * With `tall` in the message, the last word is several paragraphs: two such turns are taller than a pane, and still
 * all drawn at once.
 */
export function longRun(text, member) {
  const t = String(text ?? "");
  const count = askedCount(t, 240, MAX_LONG_RUN);
  const out = [
    { kind: "message", from: { kind: "member", member }, text: t },
    { kind: "thinking", text: "Read every part, one file at a time." },
  ];
  for (let i = 1; i <= count; i++) {
    out.push({ kind: "action", label: `Read src/part${i}.rs`, state: "done" });
    if (i % 100 === 0 && i <= 200 && i < count) out.push({ kind: "compaction", before: 180_000, after: 20_000, state: "done", summary: `Read parts 1 to ${i}.` });
  }
  const last = `Read all ${count} parts. Nothing in them needs changing.`;
  const tall = Array.from({ length: 8 }, (_, i) => `Part ${i + 1}: read through, its tests still pass, and nothing it calls has moved since the last time it was looked at.`);
  out.push({ kind: "text", text: /\btall\b/.test(t) ? [last, ...tall].join("\n\n") : last });
  return out;
}

/** The message that asks for a turn of many steps, word for word; a number in it says how many (`manySteps`). */
export const MANY_STEPS_ASK = "show me many steps";

/**
 * One turn of many steps, as a long agent session reads: words, then the action they led to, over and over (2,000 steps
 * unless the message names a number, never more than `MAX_LONG_RUN`). Words stand between the actions, so none fold away
 * and the turn draws about a hundred steps, some 4,000 elements, in one turn the list cannot cut (style-recalc-bench.mjs).
 */
export function manySteps(text, member) {
  const count = askedCount(text, 2_000, MAX_LONG_RUN);
  const out = [{ kind: "message", from: { kind: "member", member }, text: String(text ?? "") }];
  for (let i = 1; i <= count; i++) {
    out.push({ kind: "text", text: `Step ${i}: \`part${i}.rs\` reads its rows **twice**, so the second read goes.\n\n- its callers in \`src/run${i}.rs\` keep their order\n- its *tests* still pass\n- nothing it logs moves` });
    out.push({ kind: "action", label: `Edited src/part${i}.rs`, state: "done" });
  }
  out.push({ kind: "text", text: `All ${count} steps are done.` });
  return out;
}

/** The message that asks for a turn whose context is compacted on the way, word for word (`compactionWork`). */
export const COMPACTION_ASK = "show me a compaction";

/**
 * A turn whose context the harness compacts on the way (compaction-row-shots): a few reads, the context brought down
 * from 437,000 tokens to 23,000 by itself (`auto`), with the summary it went on from, then an edit; compacted again at
 * 263,000 with what it left not known yet (`after` 0, as Antigravity and Codex say it), then a run and a last word.
 */
export function compactionWork(text, member) {
  return [
    { kind: "message", from: { kind: "member", member }, text: String(text ?? "") },
    { kind: "thinking", text: "Read the transcript store before changing how it pages." },
    { kind: "action", label: "Read crates/hub/src/transcripts.rs", state: "done" },
    { kind: "action", label: "Read crates/hub/src/paging.rs", state: "done" },
    { kind: "compaction", before: 437_000, after: 23_000, state: "done", trigger: "auto", summary: "Paging reads the transcript store a window at a time; the cut is kept per reader. Next: move the window's edge onto the block, not the seq." },
    { kind: "action", label: "Edited crates/hub/src/paging.rs", state: "done" },
    { kind: "compaction", before: 263_000, after: 0, state: "done", trigger: "auto", summary: "" },
    { kind: "action", label: "Ran cargo test -p pill-hub paging", state: "done" },
    { kind: "text", text: "Moved the window's edge onto the block, so a piece said again keeps its place." },
  ];
}

/** The message that asks for a long reply streamed a few characters at a time, word for word (`longStream`). */
export const STREAM_ASK = "show me a long stream";

/**
 * A reply as a model streams it: a thought, then words, lists and code, many screens of them, said a few characters
 * at a time (run.mjs tells it 12 characters every 60 ms: 48 parts, about a minute). For a reader to scroll up
 * through, or away from, while it is still coming. A number in the message asks for that many parts instead: a test
 * that must see it still coming asks for more than it can read in its time, and stops it (`thread.interrupt`). Never
 * more than `MAX_LONG_STREAM` parts.
 */
export function longStream(text, member) {
  const count = askedCount(text, 48, MAX_LONG_STREAM);
  const parts = [];
  for (let i = 1; i <= count; i++) {
    parts.push(`### Part ${i}\n\nRead through part ${i}: its tests still pass, nothing it calls has moved since the last time it was looked at, and the one change it needs is small.`);
    if (i % 3 === 0) parts.push(`- checked the callers of part ${i}\n- checked its error paths\n- checked what it logs`);
    if (i % 4 === 0) parts.push("```rust\nfn part_" + i + "(input: &str) -> Result<usize, Error> {\n    let n = input.trim().parse::<usize>()?;\n    Ok(n * " + i + ")\n}\n```");
  }
  return [
    { kind: "message", from: { kind: "member", member }, text: String(text ?? "") },
    { kind: "thinking", text: "Read every part in order, and say what each needs." },
    { kind: "text", text: parts.join("\n\n") },
  ];
}

/** The message that asks for a reply that is one long code block, at its start: how many lines (`codeReply`). */
export const CODE_ASK = /^show me (\d+) lines of code\b/i;

/**
 * A reply that ends in one code block of as many lines as asked for, right after a line of words; "with the reasons
 * first" puts nine short paragraphs before it instead (code-fold-prompt-to-top-browser.test.mjs).
 */
export function codeReply(text, member) {
  const t = String(text ?? "");
  const count = Math.min(Number(CODE_ASK.exec(t)?.[1] ?? 48), MAX_LONG_STREAM);
  const steps = ["fetch", "verify", "unpack", "migrate", "warm", "swap", "probe", "settle", "announce", "watch", "compare", "drain", "archive", "index", "replicate", "rotate", "resume", "report", "prune", "seal", "mirror", "audit", "notify", "release", "close"];
  const lines = ['import { Failed, type Host, log, plan } from "./rollout";'];
  for (let i = 0; lines.length < count; i++) {
    const step = steps[i % steps.length];
    const name = i < steps.length ? step : `${step}${Math.floor(i / steps.length) + 1}`;
    lines.push(`/** Step ${i + 1}: ${step}, one host at a time. */`, `export async function ${name}(host: Host): Promise<void> {`, `  const { from, retries } = plan.step("${name}");`, `  const took = await host.run("${name}", { from, retries });`, `  if (!took.ok) throw new Failed("${name}", took.why);`, `  log.info("${name}", { host: host.name, ms: took.ms });`, "}", "");
  }
  const reasons = ["One host goes first.", "The rest wait for it.", "Each step can run twice.", "A step that fails stops there.", "Nothing is deleted on the way.", "The old release stays beside the new one.", "The swap is one rename.", "The probe asks what a person would.", "Then the next host starts."];
  const before = /\bwith the reasons first\b/i.test(t) ? reasons.join("\n\n") : "Here is the rollout, step by step:";
  return [
    { kind: "message", from: { kind: "member", member }, text: t },
    { kind: "text", text: `${before}\n\n\`\`\`ts\n${lines.slice(0, count).join("\n")}\n\`\`\`` },
  ];
}

/** The message that asks for live work, word for word: a turn played piece by piece and held open (`liveWork`). */
export const LIVE_ASK = "show me live work";

/** How long a played turn stays open after its last piece, for a reader (or a test) to watch it live. */
export const LIVE_HOLD_MS = 20_000;

/**
 * A turn as a harness's node sends it while it works (the stand-in's `play`): a thought, a command said running and
 * then failed in the same block, a file read, a subagent of the harness's own that moves on as it works, and a last
 * command left running. Held open for `LIVE_HOLD_MS` by its own last step (played with no hold after it), so every line
 * can be watched before the turn ends: that step closes the subagent's call, which never returned, as a node closes it
 * at the turn's end (`entries.rs` `end_turn`).
 */
export function liveWork(text, member) {
  const spawn = { kind: "unknown", name: "Agent: Scan the repo for TODOs", input: { description: "Scan the repo for TODOs", prompt: "Find every TODO in src and say which are stale.", subagent_type: "Explore" } };
  const agent = (state, steps, failed, last) => ({ kind: "action", label: "Agent: Scan the repo for TODOs", state, subagent: { task: "Scan the repo for TODOs", steps, failed, ...(last ? { last } : {}) } });
  return [
    { block: "m", entry: { kind: "message", from: { kind: "member", member }, text: String(text ?? "") } },
    { block: "t", wait_ms: 200, entry: { kind: "thinking", text: "**Checking the build**\n\nRun the tests first, then read the log." } },
    { block: "c1", open: true, wait_ms: 300, entry: { kind: "action", label: "cargo test -p hub", state: "running" }, detail: { tool: "exec", input: { kind: "exec", command: "cargo test -p hub" } } },
    { block: "c1", wait_ms: 400, entry: { kind: "action", label: "cargo test -p hub", state: "failed" }, detail: { tool: "exec", output: "running 12 tests\ntest live ... ok\nerror: test transcripts::detail failed, to rerun pass `--lib`", exit_code: 101 } },
    { block: "c2", open: true, wait_ms: 300, entry: { kind: "action", label: "Read crates/hub/src/transcripts.rs", state: "running" }, detail: { tool: "readFile", input: { kind: "readFile", path: "crates/hub/src/transcripts.rs" } } },
    { block: "c2", wait_ms: 300, entry: { kind: "action", label: "Read crates/hub/src/transcripts.rs", state: "done" }, detail: { tool: "readFile", output: JSON.stringify({ lines: 2406, ok: true }) } },
    { block: "c4", open: true, wait_ms: 200, entry: { kind: "action", label: "npm run lint", state: "running" }, detail: { tool: "exec", input: { kind: "exec", command: "npm run lint" } } },
    { block: "c4", wait_ms: 200, entry: { kind: "action", label: "npm run lint", state: "failed" }, detail: { tool: "exec", output: "src/a.ts\n  3:1  error  'x' is never used\n\n✖ 1 problem (1 error, 0 warnings)", exit_code: 1 } },
    // A call that runs on beside what comes next, and returns well after.
    { block: "c5", open: true, wait_ms: 200, entry: { kind: "action", label: "sleep 6", state: "running" }, detail: { tool: "exec", input: { kind: "exec", command: "sleep 6" } } },
    { block: "a", open: true, wait_ms: 300, entry: agent("running", 0, 0), detail: { tool: "unknown", input: spawn } },
    { block: "a", open: true, wait_ms: 400, entry: agent("running", 2, 0, "Read src/lib.rs") },
    { block: "a", open: true, wait_ms: 400, entry: agent("running", 3, 1, "Search for TODO") },
    { block: "c3", open: true, wait_ms: 300, entry: { kind: "action", label: "cargo build", state: "running" }, detail: { tool: "exec", input: { kind: "exec", command: "cargo build" } } },
    { block: "c5", wait_ms: 6000, entry: { kind: "action", label: "sleep 6", state: "done" }, detail: { tool: "exec", output: "", exit_code: 0 } },
    { block: "a", wait_ms: LIVE_HOLD_MS, entry: agent("done", 3, 1, "Search for TODO") },
  ];
}

/** What the agent says in the review's two threads (demo/polish-review.mjs), by how the message to it begins. */
const REVIEW_SAID = [
  ["set the spring launch poster", [["Read brand-type.md", "read_file"], ["Read print-spec.md", "read_file"]], "Three sails over a low sun, with one line under them. It is set in our own type, so nothing else on the sheet has to say who it is from.\n\nThere are two prints: one at night, and one by day on paper white. I'd print the day one: it holds up from across a street. The launch brief goes with it."],
  ["plan the spring launch", [["Read last-spring.md", "read_file"], ["Read partners.md", "read_file"]], "The launch comes in three steps:\n\n1. The early list hears the evening before\n2. The poster, the site and the store go up together at 09:00\n3. The two partners announce an hour later\n\nThree things in it are yours to decide, so I've asked."],
];
export function reviewSaid(text, member) {
  const said = REVIEW_SAID.find(([start]) => String(text ?? "").trim().toLowerCase().startsWith(start));
  if (!said) return null;
  return [
    { block: "m", entry: { kind: "message", from: { kind: "member", member }, text: String(text) } },
    ...said[1].map(([label, tool_id], i) => ({ block: `r${i}`, wait_ms: 100, entry: { kind: "action", label, state: "done", category: "read", tool_id } })),
    { block: "w", wait_ms: 100, entry: { kind: "text", text: said[2] } },
  ];
}

/** The message that asks for a turn told in the action language (AN-3), word for word (`actionLanguageWork`). */
export const ACTION_LANGUAGE_ASK = "show me the action language";

/**
 * A turn as a node that narrates its actions sends it (AN-2 labels, `category`, `tool_id`, `visibility`): a run of
 * reads, edits and tests with plumbing tucked among them and a task filed by a narrated line (its id the one the
 * message names, so its chip resolves); a sub-agent whose trace carries its steps' kinds, plumbing among them; a run
 * of one action; and a run of plumbing alone. Each action's input is as its harness gave it, boilerplate and all.
 */
export function actionLanguageWork(text, member, thread = "thr_01ARZ3NDEKTSV4RRFFQ69G5FAV") {
  const t = String(text ?? "");
  const task = /\bitm_[0-9A-HJKMNP-TV-Z]{26}\b/.exec(t)?.[0] ?? "itm_01ARZ3NDEKTSV4RRFFQ69G5FAV";
  // The thread's own folder, as its node would name it: a drawer never shows it as a field.
  const ws = `/home/user/.pill/node/threads/${thread}/tree`;
  const a = (label, category, tool_id, more = {}) => ({ kind: "action", label, state: "done", category, tool_id, ...more });
  const read = (n, path) => ({ block: `r${n}`, wait_ms: 60, entry: a(`Read ${path.split("/").pop()}`, "read", "read_file"), detail: { tool: "readFile", input: { kind: "readFile", path }, output: `${path}: 240 lines` } });
  const edit = (n, path) => ({ block: `e${n}`, wait_ms: 60, entry: a(`Edited ${path.split("/").pop()}`, "edit", "edit_file"), detail: { tool: "editFile", input: { kind: "editFile", path, old_string: "Ran 1 action", new_string: "the action's own line" }, output: "Edited 1 place" } });
  const plumbing = (block, label, tool_id) => ({ block, wait_ms: 40, entry: a(label, "other", tool_id, { visibility: "internal" }), detail: { tool: "mcp", input: { kind: "mcp", server: "pill", tool: tool_id, input: { ServerName: "pill", ToolName: tool_id } }, output: "ok" } });
  const spawn = { kind: "unknown", name: "Agent", input: { description: "Audit the summaries", prompt: "Read blocks.ts and say whether any folded line still counts actions.", subagent_type: "Explore" } };
  const trace = [
    { kind: "prompt", text: "Read blocks.ts and say whether any folded line still counts actions." },
    { kind: "tool_call", callId: "s1", label: "Loaded the file tools", tool: "ToolSearch", category: "other", visibility: "internal", input: { query: "select:Read" } },
    { kind: "tool_result", callId: "s1", text: "Read" },
    { kind: "tool_call", callId: "s2", label: "Read blocks.ts", tool: "read_file", category: "read", input: { kind: "readFile", path: "src/thread/blocks.ts" } },
    { kind: "tool_result", callId: "s2", text: "1464 lines" },
    { kind: "tool_call", callId: "s3", label: "Searched for Ran N actions", tool: "search", category: "search", input: { kind: "search", pattern: "Ran \\d+ action" } },
    { kind: "tool_result", callId: "s3", text: "No matches" },
    { kind: "thinking", text: "Nothing left counts actions; the trace screen says what it did." },
    { kind: "tool_call", callId: "s4", label: "Ran node tests", tool: "exec", category: "run", input: { kind: "exec", command: "node --test test/action-language.test.mjs", description: "Run node tests", cwd: ws } },
    { kind: "tool_result", callId: "s4", text: "# tests 15\n# pass 15\n# fail 0" },
    { kind: "reply", text: "No folded line counts actions any more. Each says what it did, by kind." },
    { kind: "done", status: "completed", text: "" },
  ];
  return [
    { block: "m", entry: { kind: "message", from: { kind: "member", member }, text: t } },
    { block: "t", wait_ms: 80, entry: { kind: "thinking", text: "**Checking the release**\n\nRead the changed files, fix the two edits, then run the tests." } },
    plumbing("p1", "Loaded the Pill tools", "tool_find"),
    read(1, "src/thread/blocks.ts"),
    read(2, "src/thread/Thread.tsx"),
    read(3, "src/design/app.css"),
    read(4, "src/thread/actionLanguage.ts"),
    edit(1, "src/thread/blocks.ts"),
    edit(2, "src/thread/Thread.tsx"),
    {
      block: "x1",
      wait_ms: 60,
      entry: a("Ran node tests", "run", "exec"),
      detail: { tool: "exec", input: { kind: "unknown", name: "run_command", input: { CommandLine: "node --test test/action-language.test.mjs", Cwd: ws, toolSummary: "Run the unit tests", toolAction: "Running node tests", WaitMsBeforeAsync: 500, RunPersistent: true, RequestedTerminalID: "t1", SafeToAutoRun: true } }, output: "# tests 15\n# pass 15\n# fail 0", exit_code: 0 },
    },
    plumbing("p2", "Renewed the claim", "item_renew"),
    {
      block: "f1",
      wait_ms: 60,
      entry: a('Filed task "Ship the action language"', "task", "item_file"),
      detail: { tool: "mcp", input: { kind: "mcp", server: "pill", tool: "item_file", input: { title: "Ship the action language", allowMultiple: false, toolSummary: "File the task" } }, output: JSON.stringify({ output: { kind: "done", row: { id: task } } }) },
    },
    { block: "w1", wait_ms: 60, entry: { kind: "text", text: "Reads, edits and tests are done; the task is filed." } },
    {
      block: "a",
      wait_ms: 60,
      entry: { kind: "action", label: "Agent: Audit the summaries", state: "done", category: "agent", tool_id: "Agent", subagent: { id: "run_al1", task: "Audit the summaries", steps: 3, failed: 0, last: "Ran node tests", state: "done" } },
      detail: { tool: "unknown", input: spawn, output: "No folded line counts actions any more.", subagent_trace: trace },
    },
    { block: "w2", wait_ms: 60, entry: { kind: "text", text: "Posting where the wave is tracked." } },
    { block: "b1", wait_ms: 60, entry: a("Posted to waves/active", "board", "board_post"), detail: { tool: "mcp", input: { kind: "mcp", server: "pill", tool: "board_post", input: { channel: "waves/active", body: "Step 1 done.", ServerName: "pill", ToolName: "board_post" } }, output: "Posted #15400" } },
    { block: "w3", wait_ms: 60, entry: { kind: "text", text: "Keeping my claim while the shots render." } },
    plumbing("p3", "Renewed the claim", "item_renew"),
    plumbing("p4", "Waited on the build", "wait_on_background"),
    { block: "w4", wait_ms: 60, entry: { kind: "text", text: "All set." } },
  ];
}

/** The message that asks for a turn whose actions used integrations (integration-icons shots), word for word. */
export const INTEGRATION_ICONS_ASK = "show me integration icons";
/** The message that asks for the same, held open on an integration that still runs (`integrationIconsLive`). */
export const INTEGRATION_ICONS_LIVE_ASK = "show me an integration at work";
/** How long the live one holds its running integration open: long enough for every frame's shot. */
export const INTEGRATION_ICONS_HOLD_MS = 600_000;

/**
 * A turn as a node that says which integration each action used (`integration`): built-ins through `integration_exec`
 * (Cloudflare, Stripe), a built-in's own program run as a command (`gh`), built-in MCP servers (Better Stack, Exa), one
 * from a transcript from before that says none (Perplexity, read by its tool), a custom plugin with an icon of its own
 * (Weatherdesk) and one without (Shipyard, the plug), one that failed (its fault mark stays), and a subagent whose steps
 * used them too. The custom plugins' rows (and Weatherdesk's icon) are the catalog's: the shots give them.
 */
export function integrationIconsWork(text, member) {
  const a = (label, tool_id, integration, more = {}) => ({ kind: "action", label, state: "done", category: "integration", tool_id, ...(integration ? { integration } : {}), ...more });
  const step = (block, entry, input, output) => ({ block, wait_ms: 50, entry, detail: { tool: input.kind === "mcp" ? `${input.server}: ${input.tool}` : input.kind, input, output } });
  const exec = (integration, args) => ({ kind: "mcp", server: "pill", tool: "integration_exec", input: { integration, args } });
  const mcp = (server, tool, input = {}) => ({ kind: "mcp", server, tool, input });
  const spawn = { kind: "unknown", name: "Agent", input: { description: "Check the deploy", prompt: "Check yesterday's deploy across Cloudflare, Better Stack and the weather desk.", subagent_type: "general-purpose" } };
  const trace = [
    { kind: "prompt", text: "Check yesterday's deploy across Cloudflare, Better Stack and the weather desk." },
    { kind: "tool_call", callId: "i1", label: "Listed Cloudflare zones", tool: "pill: integration_exec", category: "integration", integration: "cloudflare", input: exec("cloudflare", ["zones", "list"]) },
    { kind: "tool_result", callId: "i1", text: "3 zones" },
    { kind: "tool_call", callId: "i2", label: "Queried Better Stack logs", tool: "better-stack: query", category: "integration", input: mcp("better-stack", "query", { query: "level:error" }) },
    { kind: "tool_result", callId: "i2", text: "No errors since the deploy" },
    { kind: "tool_call", callId: "i3", label: "Checked the forecast", tool: "weatherdesk: forecast", category: "integration", integration: "com.example.weatherdesk", input: mcp("weatherdesk", "forecast", { city: "Tallinn" }) },
    { kind: "tool_result", callId: "i3", text: "Clear" },
    { kind: "tool_call", callId: "i4", label: "Read deploy.md", tool: "read_file", category: "read", input: { kind: "readFile", path: "docs/deploy.md" } },
    { kind: "tool_result", callId: "i4", text: "48 lines" },
    { kind: "reply", text: "The deploy is healthy." },
    { kind: "done", status: "completed", text: "" },
  ];
  return [
    { block: "m", entry: { kind: "message", from: { kind: "member", member }, text: String(text ?? "") } },
    { block: "w0", wait_ms: 60, entry: { kind: "text", text: "Checking the release across the integrations." } },
    step("c1", a("Listed Cloudflare zones", "integration_exec", "cloudflare"), exec("cloudflare", ["zones", "list"]), "3 zones"),
    step("g1", a("Checked pull requests", "exec", "github"), { kind: "exec", command: "gh pr list --repo pill-tech/pill" }, "2 open"),
    step("s1", a("Checked the Stripe balance", "integration_exec", "stripe"), exec("stripe", ["balance", "retrieve"]), "Available: 1,204.00 EUR"),
    step("b1", a("Queried Better Stack logs", "mcp:better-stack:query", "better-stack"), mcp("better-stack", "query", { query: "level:error" }), "No errors"),
    step("x1", a("Searched the web with Exa", "mcp:exa:web_search_exa", "exa"), mcp("exa", "web_search_exa", { query: "release notes" }), "8 results"),
    step("p1", a("Searched Perplexity", "mcp:perplexity:perplexity_search", null), mcp("perplexity", "perplexity_search", { query: "status page" }), "5 results"),
    step("u1", a("Checked the forecast", "mcp:weatherdesk:forecast", "com.example.weatherdesk"), mcp("weatherdesk", "forecast", { city: "Tallinn" }), "Clear"),
    step("y1", a("Listed Shipyard releases", "integration_exec", "com.example.shipyard"), exec("com.example.shipyard", ["releases", "list"]), "4 releases"),
    step("f1", a("Purged the Cloudflare cache", "integration_exec", "cloudflare", { state: "failed" }), exec("cloudflare", ["cache", "purge"]), "403: the token cannot purge"),
    { block: "w1", wait_ms: 60, entry: { kind: "text", text: "Handing the deploy check to a subagent." } },
    {
      block: "a",
      wait_ms: 60,
      entry: { kind: "action", label: "Agent: Check the deploy", state: "done", category: "agent", tool_id: "Agent", subagent: { id: "run_ii1", task: "Check the deploy", steps: 4, failed: 0, last: "Read deploy.md", state: "done" } },
      detail: { tool: "unknown", input: spawn, output: "The deploy is healthy.", subagent_trace: trace },
    },
    { block: "w2", wait_ms: 60, entry: { kind: "text", text: "All set." } },
  ];
}

/** The same turn's start, its last integration still running and held open (`INTEGRATION_ICONS_HOLD_MS`). */
export function integrationIconsLive(text, member) {
  const a = (label, state, tool_id, integration) => ({ kind: "action", label, state, category: "integration", tool_id, integration });
  return [
    { block: "m", entry: { kind: "message", from: { kind: "member", member }, text: String(text ?? "") } },
    { block: "w0", wait_ms: 60, entry: { kind: "text", text: "Checking the release across the integrations." } },
    { block: "c1", wait_ms: 60, entry: a("Listed Cloudflare zones", "done", "integration_exec", "cloudflare"), detail: { tool: "mcp", input: { kind: "mcp", server: "pill", tool: "integration_exec", input: { integration: "cloudflare", args: ["zones", "list"] } }, output: "3 zones" } },
    { block: "u1", wait_ms: 60, entry: a("Checked the forecast", "done", "mcp:weatherdesk:forecast", "com.example.weatherdesk"), detail: { tool: "weatherdesk: forecast", input: { kind: "mcp", server: "weatherdesk", tool: "forecast", input: {} }, output: "Clear" } },
    { block: "s1", open: true, wait_ms: 60, entry: a("Checking the Stripe balance", "running", "integration_exec", "stripe"), detail: { tool: "mcp", input: { kind: "mcp", server: "pill", tool: "integration_exec", input: { integration: "stripe", args: ["balance", "retrieve"] } } } },
  ];
}

/** The message that asks for a turn of Code Mode scripts (code-mode shots), word for word; the pictures' folder follows `in`. */
export const CODE_MODE_ASK = "show me code mode";
/** The same words for a long script still at work, held open (`codeModeLive`). */
export const CODE_MODE_LIVE_ASK = "show me a long script at work";
/** How long the live one is held open: long enough for every frame's shot. */
export const CODE_MODE_HOLD_MS = 600_000;

/** A script's reads, as its entry says them: the first 32 of a longer run. */
const scriptReads = (n) =>
  Array.from({ length: n }, (_, i) => ({ id: `s${i}`, toolId: "read_file", label: `Read chapter-${String(i + 1).padStart(2, "0")}.md`, category: "read", ok: true, durationMs: 12, path: `docs/chapter-${String(i + 1).padStart(2, "0")}.md` }));
const scriptOf = (code) => ({ kind: "unknown", name: "codemode", input: { code } });

/**
 * A turn of Code Mode scripts, as a node says them: one past the 32 steps an entry keeps (`inner_past`), one whose
 * step took a screenshot and that showed two pictures itself, one that only showed a picture, and one whose picture is
 * gone. The pictures are real files on the thread's machine, in `<dir>/Application Support` (a folder with a space).
 */
export function codeModeWork(text, member) {
  const t = String(text ?? "");
  const dir = `${/\bin\s+(\/\S+)/.exec(t)?.[1] ?? "/tmp/pill-code-mode"}/Application Support`;
  const say = (block, words) => ({ block, wait_ms: 40, entry: { kind: "text", text: words } });
  const ran = (block, label, category, code, more, calls = []) => ({
    block,
    wait_ms: 40,
    entry: { kind: "action", label, state: "done", category, tool_id: "codemode", ...more },
    detail: { tool: "unknown", input: scriptOf(code), output: "Script completed\nOutput:\ndone", code_mode_calls: calls },
  });
  const steps = [
    { id: "p1", toolId: "mcp:dia:navigate", label: "Opened the preview", category: "browser", ok: true, durationMs: 420 },
    { id: "p2", toolId: "mcp:dia:screenshot", label: "Took a screenshot of Home", category: "browser", ok: true, durationMs: 310, images: [`${dir}/tool-1-image.png`] },
    { id: "p3", toolId: "read_file", label: "Read home.css", category: "read", ok: true, durationMs: 9, path: "src/home.css" },
  ];
  return [
    { block: "m", entry: { kind: "message", from: { kind: "member", member }, text: t } },
    say("t1", "Reading the whole manual first."),
    ran("c1", "Read 32 files", "read", "for (const f of files) await tools.read({ path: f });", { inner_tools: ["read_file"], inner_calls: scriptReads(32), inner_past: 9 }, scriptReads(32).map((s) => ({ ...s, input: { kind: "readFile", path: s.path }, output: "# Chapter" }))),
    say("t2", "Now the preview, on each screen."),
    ran("c2", "Took a screenshot of Home", "browser", "await tools.dia.navigate({ url });\nconst home = await tools.dia.screenshot();\nimage(tablet);\nimage(phone);", { inner_tools: ["screenshot", "read_file"], inner_calls: steps, images: [`${dir}/tool-2-image.png`, `${dir}/tool-3-image.png`] }, steps),
    say("t3", "One more look at the finished page."),
    ran("c3", "Checked the finished page", "browser", "image(await capture());", { images: [`${dir}/tool-1-image.png`] }),
    say("t4", "And the one from the last build."),
    ran("c4", "Checked the last build", "browser", "image(old);", { images: [`${dir}/tool-9-image.png`] }),
    say("t5", "All set."),
  ];
}

/** A script past the steps its entry keeps, still at work: its newest steps are the counted ones. */
export function codeModeLive(text, member) {
  const run = (more, open) => ({ block: "c1", open, wait_ms: 80, entry: { kind: "action", label: "Reading 32 files", state: "running", category: "read", tool_id: "codemode", inner_tools: ["read_file"], inner_calls: scriptReads(32), ...more }, detail: { tool: "unknown", input: scriptOf("for (const f of files) await tools.read({ path: f });") } });
  return [
    { block: "m", entry: { kind: "message", from: { kind: "member", member }, text: String(text ?? "") } },
    { block: "t1", wait_ms: 40, entry: { kind: "text", text: "Reading the whole manual." } },
    run({}, true),
    run({ inner_past: 4 }, true),
    run({ inner_past: 9 }, true),
  ];
}

/** The message that asks for a turn of file actions (action-file-open shots), word for word; the folder follows `in`. */
export const FILE_OPEN_ASK = "show me file actions";

/**
 * A turn of file actions, as the owner's screenshot has them (Step 0 spec `waves/active #36612`): reads of five stills
 * and two recordings and an edit, each a line of its own between the agent's words; a run that reads, writes, runs
 * tests, fails a lint and keeps its plumbing; and a sub-agent whose steps read a still and edit a file. Every file is in
 * `dir` (named after `in` in the message), on the thread's own machine, so a press opens the real thing.
 */
export function fileOpenWork(text, member) {
  const t = String(text ?? "");
  const dir = /\bin\s+(\/\S+)/.exec(t)?.[1] ?? "/tmp/pill-action-files";
  const a = (label, category, tool_id, more = {}) => ({ kind: "action", label, state: "done", category, tool_id, ...more });
  const say = (block, words) => ({ block, wait_ms: 40, entry: { kind: "text", text: words } });
  const read = (block, name) => ({ block, wait_ms: 40, entry: a(`Read ${name}`, "read", "read_file"), detail: { tool: "readFile", input: { kind: "readFile", path: `${dir}/${name}` }, output: `${name}: read` } });
  const plumbing = (block, label, tool_id) => ({ block, wait_ms: 30, entry: a(label, "other", tool_id, { visibility: "internal" }), detail: { tool: "mcp", input: { kind: "mcp", server: "pill", tool: tool_id, input: {} }, output: "ok" } });
  const spawn = { kind: "unknown", name: "Agent", input: { description: "Check the stills", prompt: "Look at contact-03.jpg and fix its caption in captions.md.", subagent_type: "general-purpose" } };
  const trace = [
    { kind: "prompt", text: "Look at contact-03.jpg and fix its caption in captions.md." },
    { kind: "tool_call", callId: "f1", label: "Read contact-03.jpg", tool: "read_file", category: "read", input: { kind: "readFile", path: `${dir}/contact-03.jpg` } },
    { kind: "tool_result", callId: "f1", text: "A still, 1200x800" },
    { kind: "tool_call", callId: "f2", label: "Edited captions.md", tool: "edit_file", category: "edit", input: { kind: "editFile", path: `${dir}/captions.md`, old_string: "Frame 3", new_string: "Frame 3, harbour at dawn" } },
    { kind: "tool_result", callId: "f2", text: "Edited 1 place" },
    { kind: "tool_call", callId: "f3", label: "Searched for TODO", tool: "search", category: "search", input: { kind: "search", pattern: "TODO" } },
    { kind: "tool_result", callId: "f3", text: "No matches" },
    { kind: "reply", text: "Caption fixed." },
    { kind: "done", status: "completed", text: "" },
  ];
  return [
    { block: "m", entry: { kind: "message", from: { kind: "member", member }, text: t } },
    say("w0", "Checking the contact sheet frame by frame."),
    read("r1", "contact-01.jpg"),
    say("w1", "Frame one is sharp."),
    read("r2", "contact-02.jpg"),
    say("w2", "Two is fine."),
    read("r3", "contact-03.jpg"),
    say("w3", "Three needs a caption."),
    read("r4", "contact-04.jpg"),
    say("w4", "Four is the hero."),
    read("r5", "contact-05.jpg"),
    say("w5", "Now the score."),
    read("s1", "score-r2.mp3"),
    say("w6", "And the master."),
    {
      block: "s2",
      wait_ms: 40,
      entry: a("Read master.mp3", "read", "mcp__pill__files_read_from_node"),
      detail: { tool: "mcp", input: { kind: "mcp", server: "pill", tool: "files_read_from_node", input: { path: `${dir}/master.mp3` } }, output: "master.mp3: 412 KB" },
    },
    say("w7", "Fixing the thread view."),
    { block: "e1", wait_ms: 40, entry: a("Edited Thread.tsx", "edit", "edit_file"), detail: { tool: "editFile", input: { kind: "editFile", path: `${dir}/src/thread/Thread.tsx`, old_string: "class=\"alh\"", new_string: "class=\"alh alh-file\"" }, output: "Edited 1 place" } },
    say("w8", "Now the release notes and the tests."),
    plumbing("p1", "Loaded the Pill tools", "tool_find"),
    read("m1", "notes.md"),
    // A read whose call names no file the app can place: its chip says it couldn't open it.
    { block: "g1", wait_ms: 40, entry: a("Read ghost.md", "read", "read_file"), detail: { tool: "unknown", input: { kind: "unknown", name: "read_file", input: { offset: 0 } }, output: "ghost.md: gone" } },
    { block: "m2", wait_ms: 40, entry: a("Wrote spec.md", "edit", "write_file"), detail: { tool: "writeFile", input: { kind: "writeFile", path: `${dir}/spec.md`, content: "# Spec" }, output: "Wrote 1 file" } },
    { block: "m3", wait_ms: 40, entry: a("Read walkthrough.mp4", "read", "exec"), detail: { tool: "exec", input: { kind: "exec", command: "cat walkthrough.mp4", cwd: dir }, output: "", exit_code: 0 } },
    { block: "m4", wait_ms: 40, entry: a("Ran node tests", "run", "exec"), detail: { tool: "exec", input: { kind: "exec", command: "node --test test/action-file-open.test.mjs", cwd: dir }, output: "# tests 12\n# pass 12\n# fail 0", exit_code: 0 } },
    { block: "m5", wait_ms: 40, entry: { kind: "action", label: "npm run lint", state: "failed", category: "run", tool_id: "exec" }, detail: { tool: "exec", input: { kind: "exec", command: "npm run lint", cwd: dir }, output: "src/a.ts\n  3:1  error  'x' is never used", exit_code: 1 } },
    plumbing("p2", "Renewed the claim", "item_renew"),
    say("w9", "A sub-agent checks the stills."),
    {
      block: "a",
      wait_ms: 40,
      entry: { kind: "action", label: "Agent: Check the stills", state: "done", category: "agent", tool_id: "Agent", subagent: { id: "run_fo1", task: "Check the stills", steps: 3, failed: 0, last: "Searched for TODO", state: "done" } },
      detail: { tool: "unknown", input: spawn, output: "Caption fixed.", subagent_trace: trace },
    },
    say("w10", "All set."),
  ];
}

/**
 * A turn that opened a discussion with a project's Hive (`discussion_create`), for the line a thread draws after it
 * (`withDiscussions`): the discussion itself is made apart (as Wave S3c's shots do, settled in another project), so the
 * line is paired once the device reads the threads this one started.
 */
export const DISCUSSION_LINE_ASK = "show me a discussion line";
export function discussionLineWork(text, member) {
  return [
    { block: "m", entry: { kind: "message", from: { kind: "member", member }, text } },
    {
      block: "d1",
      wait_ms: 60,
      entry: { kind: "action", label: "Started a discussion with Hive", state: "done", category: "board", tool_id: "discussion_create" },
      detail: { tool: "mcp", input: { kind: "mcp", server: "pill", tool: "discussion_create", input: { title: "Cobalt launch review", ServerName: "pill", ToolName: "discussion_create" } }, output: "Opened" },
    },
    { block: "w", wait_ms: 60, entry: { kind: "text", text: "Opened it with Cobalt's Hive." } },
  ];
}

/** The message that asks for a turn whose words end in code, around a sub-agent's run, word for word (`runTimesWork`). */
export const RUN_TIMES_ASK = "show me run times";
/** The sub-agent's run, and the run nested in it, by id. */
export const RUN_TIMES_RUNS = { top: "run_rt1", nested: "run_rt2" };

/**
 * A turn for the hover times of filled blocks and of a sub-agent's run screen (timestamps.test.mjs): words that end in
 * a code block and go on to a run, a sub-agent, and last words that end in a code block. The sub-agent's trace keeps
 * a time on its first reply, on a prompt that follows up and on the reply to it, and none on a second follow-up or on
 * its last reply; the run nested in it keeps no time at all, a follow-up prompt included. `now` is when the trace's
 * kept times count from: each a second apart, so a time borrowed from the call (its start or end) reads apart.
 */
export function runTimesWork(text, member, now = Date.now()) {
  const asked = "Check which trace rows keep their time.";
  const nestedAsked = "Read the trace rows and say which keep no time.";
  const at = (s) => now + s * 1000;
  const spawn = { kind: "unknown", name: "Agent", input: { description: "Check the times", prompt: asked, subagent_type: "Explore" } };
  const trace = [
    { kind: "prompt", text: asked, at: at(1) },
    { kind: "tool_call", callId: RUN_TIMES_RUNS.nested, label: "Agent: Read the trace", tool: "Agent", category: "agent", input: { description: "Read the trace", prompt: nestedAsked }, at: at(2) },
    { kind: "tool_result", callId: RUN_TIMES_RUNS.nested, text: "Two rows keep no time.", at: at(3) },
    { kind: "reply", text: "First pass done: two rows keep no time.", at: at(4) },
    { kind: "prompt", text: "Now check the follow-up too.", at: at(5) },
    { kind: "reply", text: "The follow-up keeps its time.", at: at(6) },
    { kind: "prompt", text: "And one more, with no time kept." },
    { kind: "reply", text: "Checked: nothing borrowed." },
    { kind: "done", status: "completed", text: "" },
    { kind: "prompt", subagentId: RUN_TIMES_RUNS.nested, text: nestedAsked },
    { kind: "tool_call", subagentId: RUN_TIMES_RUNS.nested, callId: "n1", label: "Read trace.json", tool: "read_file", category: "read", input: { kind: "readFile", path: "trace.json" } },
    { kind: "tool_result", subagentId: RUN_TIMES_RUNS.nested, callId: "n1", text: "12 rows" },
    { kind: "reply", subagentId: RUN_TIMES_RUNS.nested, text: "Two rows keep no time." },
    { kind: "prompt", subagentId: RUN_TIMES_RUNS.nested, text: "Which two?" },
    { kind: "reply", subagentId: RUN_TIMES_RUNS.nested, text: "The prompt and the last reply." },
    { kind: "done", subagentId: RUN_TIMES_RUNS.nested, status: "completed", text: "" },
  ];
  const code = (lines) => "```ts\n" + lines.join("\n") + "\n```";
  return [
    { block: "m", entry: { kind: "message", from: { kind: "member", member }, text: String(text ?? "") } },
    { block: "w1", wait_ms: 60, entry: { kind: "text", text: "The run screen read its times like this:\n\n" + code(["const at = knownAt(r.at) ? r.at : item().at;", "return at;"]) } },
    { block: "r1", wait_ms: 60, entry: { kind: "action", label: "Read Thread.tsx", state: "done", category: "read", tool_id: "read_file" }, detail: { tool: "readFile", input: { kind: "readFile", path: "src/thread/Thread.tsx" }, output: "1800 lines" } },
    {
      block: "a",
      wait_ms: 60,
      entry: { kind: "action", label: "Agent: Check the times", state: "done", category: "agent", tool_id: "Agent", subagent: { id: RUN_TIMES_RUNS.top, task: "Check the times", steps: 1, failed: 0, last: "Read the trace", state: "done", children: [{ id: RUN_TIMES_RUNS.nested, task: "Read the trace", steps: 1, failed: 0, last: "Read trace.json", state: "done" }] } },
      detail: { tool: "unknown", input: spawn, output: "Checked: nothing borrowed.", subagent_trace: trace },
    },
    { block: "w2", wait_ms: 60, entry: { kind: "text", text: "Now each row says only the time it kept:\n\n" + code(["const at = knownAt(r.at) ? r.at : undefined;", "return at;"]) } },
  ];
}

/** The message that asks for plumbing at the live end, word for word (`plumbingAtWork`). */
export const PLUMBING_ASK = "show me plumbing at work";

/**
 * A turn held open with a command running and, after it, the harness's own plumbing running too (AN-3): the live strip
 * draws the command and its Stop, never the plumbing, which waits in the run's "1 internal step".
 */
export function plumbingAtWork(text, member) {
  return [
    { block: "m", entry: { kind: "message", from: { kind: "member", member }, text: String(text ?? "") } },
    { block: "t", wait_ms: 150, entry: { kind: "thinking", text: "**Running the tests**\n\nThe suite takes a while; keep the claim meanwhile." } },
    { block: "r1", wait_ms: 120, entry: { kind: "action", label: "Read blocks.ts", state: "done", category: "read", tool_id: "read_file" }, detail: { tool: "readFile", input: { kind: "readFile", path: "src/thread/blocks.ts" }, output: "1464 lines" } },
    { block: "x1", open: true, wait_ms: 120, entry: { kind: "action", label: "Running Rust tests", state: "running", category: "run", tool_id: "exec" }, detail: { tool: "exec", input: { kind: "exec", command: "cargo test -p pill-hub --lib", description: "Run Rust tests" } } },
    { block: "p1", open: true, wait_ms: 120, entry: { kind: "action", label: "Waiting on the build", state: "running", category: "other", tool_id: "wait_on_background", visibility: "internal" } },
  ];
}

/** The message that asks for a run that grows from one action, word for word (`growingRun`). */
export const GROWING_ASK = "show me a growing run";

/** A turn whose run is one action for a while (its own line), then grows into a fold as a thought and an edit come. */
export function growingRun(text, member) {
  return [
    { block: "m", entry: { kind: "message", from: { kind: "member", member }, text: String(text ?? "") } },
    { block: "a1", wait_ms: 150, entry: { kind: "action", label: "Read blocks.ts", state: "done", category: "read", tool_id: "read_file" }, detail: { tool: "readFile", input: { kind: "readFile", path: "src/thread/blocks.ts" }, output: "1464 lines" } },
    { block: "t", wait_ms: 6000, entry: { kind: "thinking", text: "**One change left**\n\nThe fold line needs its words." } },
    { block: "e1", wait_ms: 300, entry: { kind: "action", label: "Edited blocks.ts", state: "done", category: "edit", tool_id: "edit_file" }, detail: { tool: "editFile", input: { kind: "editFile", path: "src/thread/blocks.ts" }, output: "Edited 1 place" } },
  ];
}

/** The message that asks for a subagent at work, word for word: a turn whose last line is a subagent, held open (`liveAgent`). */
export const LIVE_AGENT_ASK = "show me a subagent at work";

/**
 * A turn that is only a subagent of the harness's own, working: its call, and its steps as they come. Held open for
 * `LIVE_HOLD_MS` by its own last step (played with no hold after it): its call never returned, so the turn's end closes
 * it first, as a node does (`entries.rs` `end_turn`); only a subagent whose call returned works on past its turn.
 */
export function liveAgent(text, member, from = null) {
  const spawn = { kind: "unknown", name: "Agent: Map the module", input: { description: "Map the module", prompt: "List every public fn in src/lib.rs." } };
  const agent = (steps, last, state = "running") => ({ kind: "action", label: "Agent: Map the module", state, subagent: { task: "Map the module", steps, failed: 0, ...(last ? { last } : {}) } });
  return [
    { block: "m", entry: { kind: "message", from: from ?? { kind: "member", member }, text: String(text ?? "") } },
    { block: "a", open: true, wait_ms: 200, entry: agent(0), detail: { tool: "unknown", input: spawn } },
    ...[1, 2, 3, 4].map((n) => ({ block: "a", open: true, wait_ms: 500, entry: agent(n, `Read src/part${n}.rs`) })),
    { block: "a", wait_ms: LIVE_HOLD_MS, entry: agent(4, "Read src/part4.rs", "done") },
  ];
}

/** The message that asks for a turn that waits on its background group, word for word (`backgroundWait`). */
export const BACKGROUND_WAIT_ASK = "show me a background wait";
/** How long the turn is held on the sub-agent that holds it, then how long it runs on once that one is done. */
export const BACKGROUND_WAIT_HOLD_MS = 25_000;
export const BACKGROUND_WAIT_RUN_MS = 20_000;

/**
 * A turn that waits on its background group (the combined group line): a sub-agent that holds the turn ("Map the
 * module": its call runs) beside one in the background ("Audit the tests": its call is done, its run goes on). The
 * group says "Waiting on 2 in the background" and nothing at the live end; once the first is done the turn thinks on
 * and the group says "1 in the background"; once the turn ends, the second still running, "Waiting on 1 in the
 * background". Asked from another thread's seat (`from`), it plays in a helper thread, which has no composer.
 */
export function backgroundWait(text, member, from = null) {
  const call = (task, prompt) => ({ tool: "unknown", input: { kind: "unknown", name: `Agent: ${task}`, input: { description: task, prompt } } });
  const agent = (id, task, state, run, steps, last) => ({ kind: "action", label: `Agent: ${task}`, state, subagent: { id, task, steps, failed: 0, state: run, ...(last ? { last } : {}) } });
  return [
    { block: "m", entry: { kind: "message", from: from ?? { kind: "member", member }, text: String(text ?? "") } },
    { block: "t", wait_ms: 120, entry: { kind: "thinking", text: "**Two sub-agents**\n\nOne maps the module while this turn waits; the other audits the tests beside it." } },
    { block: "b", wait_ms: 150, entry: agent("run_bw_b", "Audit the tests", "done", "running", 1, "Read test/blocks.test.mjs"), detail: call("Audit the tests", "Say which tests no longer run.") },
    { block: "a", open: true, wait_ms: 150, entry: agent("run_bw_a", "Map the module", "running", "running", 1, "Read src/lib.rs"), detail: call("Map the module", "List every public fn in src/lib.rs.") },
    { block: "a", wait_ms: BACKGROUND_WAIT_HOLD_MS, entry: agent("run_bw_a", "Map the module", "done", "done", 4, "Read src/part3.rs") },
    { block: "t2", wait_ms: 150, entry: { kind: "thinking", text: "**The module is mapped**\n\nThe audit still runs; carry on with the map." } },
  ];
}

/**
 * For tests: a member's message starting with these words is answered with an interactive view (`html-view`) whose page
 * is the rest of the message, word for word (a hostile page, a tall one), in a real reply drawn as any is.
 */
export const VIEW_ASK = "show me this view:";

/** The reply to `VIEW_ASK`: a line of words and the view, its height said first (the page may say another). */
export function viewReply(t, member) {
  const html = t.slice(VIEW_ASK.length).trim();
  const spec = { id: "probe", title: "Probe", height: 900, html };
  return [
    { kind: "message", from: { kind: "member", member }, text: t },
    { kind: "text", text: `Here is the view.\n\n\`\`\`html-view\n${JSON.stringify(spec)}\n\`\`\`` },
  ];
}

/**
 * For tests: a member's message starting with these words is answered with work and no words, its row Fork alone
 * (message-actions-geometry.test.mjs): `WORK_ONLY_ASK` a run of a thought and two actions (a fold), `ONE_ACTION_ASK` one
 * action alone (its own line, no fold), `THOUGHT_ONLY_ASK` a run of a thought alone (a "Thought" fold whose line draws
 * no mark).
 */
export const WORK_ONLY_ASK = "show me work only";
export const ONE_ACTION_ASK = "show me one action";
export const THOUGHT_ONLY_ASK = "show me a thought only";

/**
 * For the Findings built-in View's live shots (test/findings-live-shots.mjs): a security triage conversation, word for
 * word, so the thread a suggested Findings view lands in reads as a real one. All of it made up.
 */
export const FINDINGS_ASKS = [
  "Reconcile the Trivy and CodeQL SARIF imports for the gateway release and tell me what is still open.",
  "Which of those need an owner today?",
];

function findingsReply(t, member) {
  const said = { kind: "message", from: { kind: "member", member }, text: t };
  if (t === FINDINGS_ASKS[0])
    return [
      said,
      { kind: "thinking", text: "Two imports of the same release: fold the observations by package and fix before counting." },
      { kind: "action", label: "Read 2 imports", state: "done" },
      { kind: "action", label: "Matched 18 observations to 13 clusters", state: "done" },
      {
        kind: "text",
        text:
          "Reconciled. **18 observations** from Trivy 0.56 and CodeQL SARIF fold into **13 clusters**: 10 open, 1 with no impact assessment, 2 refuted.\n\n" +
          "One is a disputed alias. **FND-014**, the OpenSSL name-constraint bypass, is CVE-2026-4102 to Trivy (fixed in 3.0.14) and GHSA-8f2p-9x4q to CodeQL (fixed in 3.0.15). Both receipts are kept, redacted, until you confirm or split it.",
      },
    ];
  return [
    said,
    { kind: "action", label: "Checked owners and exposure", state: "done" },
    {
      kind: "text",
      text:
        "Two today. **FND-014** needs a call on the alias before the gateway ships, and **FND-011** (zlib) has no impact assessment yet. **FND-009** looks loud but is internal with low impact, so it can wait for the next train.\n\n" +
        "You run this triage every release, so I suggested the built-in **Findings** view to keep the register in one place.",
    },
  ];
}

/**
 * For the pictures of a reply's chips (test/inbox-copy-id-chips.test.mjs): asked of an ask and a notice named in the
 * message, the agent names both back as agents do, an ID in backticks, in a paragraph and in a list.
 */
export const CHIPS_ASK = "What do you need from me on";

function chipsReply(t, member) {
  const [ask] = t.match(/\bask_[0-9A-HJKMNP-TV-Z]{26}\b/) ?? [];
  const [notice] = t.match(/\bntc_[0-9A-HJKMNP-TV-Z]{26}\b/) ?? [];
  if (!ask || !notice) return null;
  return [
    { kind: "message", from: { kind: "member", member }, text: t },
    { kind: "action", label: "Checked the Inbox", state: "done" },
    { kind: "text", text: `Your yes or no: \`${ask}\` holds the release until you answer.\n\n- \`${notice}\` is done, and every check passed\n- Nothing else waits on you` },
  ];
}

export function reply(text, member) {
  const t = String(text ?? "");
  if (t.startsWith(CHIPS_ASK)) {
    const named = chipsReply(t, member);
    if (named) return named;
  }
  if (FINDINGS_ASKS.includes(t)) return findingsReply(t, member);
  if (t.includes(CANVAS_ASK)) return canvasReply(t, member);
  if (t.startsWith(VIEW_ASK)) return viewReply(t, member);
  if (t.startsWith(WORK_ONLY_ASK))
    return [
      { kind: "message", from: { kind: "member", member }, text: t },
      { kind: "thinking", text: "Read the gateway's config, then try a request through it." },
      { kind: "action", label: "Read 6 files", state: "done" },
      { kind: "action", label: "Ran a request through the gateway", state: "done" },
    ];
  if (t.startsWith(ONE_ACTION_ASK))
    return [
      { kind: "message", from: { kind: "member", member }, text: t },
      { kind: "action", label: "Read gateway.yaml", state: "done" },
    ];
  if (t.startsWith(THOUGHT_ONLY_ASK))
    return [
      { kind: "message", from: { kind: "member", member }, text: t },
      { kind: "thinking", text: "The edge sets the header; the gateway only has to trust it." },
    ];
  const short = t.length > 60 ? `${t.slice(0, 57)}...` : t;
  return [
    { kind: "message", from: { kind: "member", member }, text: t },
    { kind: "thinking", text: `The ask is: ${short}\nStart by reading what is there, then check it on dev.` },
    { kind: "action", label: "Read 6 files", state: "done" },
    { kind: "action", label: "Ran a request through the gateway", state: "done" },
    { kind: "thinking", text: "The second hop drops the address. One setting fixes it." },
    { kind: "action", label: "Changed 3 files", state: "done" },
    { kind: "changes", summary: "Changed 3 files", restore_point: "before-turn" },
    {
      kind: "text",
      text:
        "Done. The gateway now trusts the address the edge passes on, and only the edge's, so a caller can't fake one.\n\n" +
        "### What changed\n\n" +
        "- `gateway.yaml`: `trusted_proxies` is the edge's range, nothing wider\n" +
        "- the request log writes **the caller's address**, not the balancer's\n\n" +
        "```yaml\ngateway:\n  trusted_proxies: [10.20.0.0/16]\n  log:\n    client_ip: x-forwarded-for\n```\n\n" +
        "| Request | Logged before | Logged now |\n|---|---|---|\n| /health | 10.20.4.7 | 83.110.12.9 |\n| /orders | 10.20.4.7 | 83.110.12.9 |\n\n" +
        "All five test requests log the caller's address. Dev shows it once its gateway restarts.",
    },
  ];
}

/**
 * Remote commands (RC-1, drawn by RC-2), once both machines are paired: the Home server takes them, with two standing
 * approvals (Cobalt's, used by three runs; threads outside a project's, unused), and the Studio server does not. Cobalt
 * runs its three on the Home server unasked; Harbor launch's command there waits on an ask (Always + where it holds),
 * and a Cobalt thread asks to turn them on on the Studio server. `run.mjs --remote-commands` (`openApp({ remoteCommands })`).
 * What it made is said back: the machines, the remote jobs and the two asks.
 */
export function remoteCommands({ cmd, rows, studio, home }) {
  const project = (name) => rows("project").find((p) => p.name === name)?.id ?? null;
  const thread = (title) => rows("thread").find((t) => t.title === title)?.id ?? null;
  const cobalt = project("Cobalt");
  const harbor = project("Harbor launch");
  const rule = (place, text) => ({ scope: place === "-" ? { kind: "workspace" } : { kind: "project", project: place }, text, kind: { kind: "standing", standing: { gate: `job.remote:${home}:${place}` } } });
  // A machine takes them unless turned off: the Studio server is, by the member.
  cmd("node.remote_commands_configure", { node: home, enabled: true }, true);
  cmd("node.remote_commands_configure", { node: studio, enabled: false }, true);
  const kept = rows("rule").filter((r) => r.state === "active" && String(r.kind?.standing?.gate ?? "").startsWith(`job.remote:${home}:`));
  if (cobalt && !kept.some((r) => r.kind.standing.gate.endsWith(`:${cobalt}`))) cmd("rule.add", rule(cobalt, "Run remote commands on Home server without asking"), true);
  if (!kept.some((r) => r.kind.standing.gate.endsWith(":-"))) cmd("rule.add", rule("-", "Run remote commands on Home server from threads outside a project without asking"), true);
  // Each command from a thread of its own that holds no message yet: one not running a turn on the member's word, so
  // its command is weighed as the thread's (covered by a standing approval, else asked), never as the member's direct
  // instruction, and its job is the thread's (drawn in its activity).
  const quiet = (project, title) => thread(title) ?? (project ? cmd("thread.create", { project, title, harness: "claude-code" }, true)?.result?.output?.thread ?? thread(title) : null);
  const checks = quiet(cobalt, "Home server checks");
  const site = quiet(harbor, "Harbor site build");
  const runbook = thread("Dev rebuild runbook");
  const jobs = [];
  const asked = new Set(rows("ask").map((a) => a.id));
  if (checks) {
    for (const [command, folder] of [["git status --short", "~/code/cobalt"], ["make dev-rebuild", "~/code/cobalt"], ["df -h /", null]]) {
      const out = cmd("job.start", { thread: checks, command, node: home, ...(folder ? { folder } : {}) }, true, checks);
      const job = out?.result?.output?.job ?? out?.result?.output?.id ?? null;
      if (job) jobs.push(job);
    }
  }
  if (site) cmd("job.start", { thread: site, command: "npm run build", node: home, folder: "~/code/harbor-site" }, true, site);
  if (runbook) cmd("node.remote_commands_configure", { node: studio, enabled: true }, true, runbook);
  const fresh = rows("ask").filter((a) => !asked.has(a.id) && a.record_raised);
  const job = fresh.find((a) => String(a.gate ?? "").startsWith("job.remote:"))?.id ?? null;
  const configure = fresh.find((a) => !String(a.gate ?? "").startsWith("job.remote:"))?.id ?? null;
  const remoteJobs = rows("job").filter((j) => j.node === home).map((j) => j.id);
  return { studio, home, cobalt, harbor, jobs: remoteJobs.length ? remoteJobs : jobs, asks: { job, configure } };
}

// ------------------------------------------------------------------ metered media and 3D renders (NI-W7)

const CROCKFORD = "0123456789ABCDEFGHJKMNPQRSTVWXYZ";
/** A ULID for `at`: a render's id is minted the way the hub mints its own (`rnd_<ulid>`). */
function ulid(at) {
  let time = "";
  for (let t = Math.floor(at), i = 0; i < 10; i++, t = Math.floor(t / 32)) time = CROCKFORD[t % 32] + time;
  let rest = "";
  for (let i = 0; i < 16; i++) rest += CROCKFORD[Math.floor(Math.random() * 32)];
  return time + rest;
}

/**
 * A launch film's renders in Harbor launch (NI-W7): a Blender 3D render running (a working asset, frame by frame), a
 * Runway multi-clip batch waiting in Pre-flight for Approve (its cost over the threshold), an ElevenLabs SFX stem done
 * (a working asset made for the film's master, kept off the Deliverables menu), and a Replicate key art done (a
 * Deliverable). Each render is the hub's own (`media_render.upsert`, the member's alone); each output a deliverable
 * with its role. Quiet: an older hub without renders seeds the rest as before.
 */
function mediaRenders({ cmd, made, rows, place }) {
  const project = rows("project").find((r) => r.name === "Harbor launch")?.id;
  if (!project) return null;
  const thread = made(cmd("thread.create", { project, title: "Launch film renders", harness: "claude-code", ...(place ? { place } : {}) }, true));
  if (!thread) return null;
  const now = Date.now();
  const del = (out) => out?.result?.output?.deliverable?.deliverable ?? out?.output?.deliverable?.deliverable ?? null;
  const register = (args) => del(cmd("deliverable.register", { project, thread, ...args }, true));
  const master = register({ name: "Harbor launch film master.mp4", media_type: "video/mp4", source: { kind: "provider", provider: "runway", external_id: "demo-harbor-master", url: "https://app.runwayml.com/" } });
  const ids = { blender: `rnd_${ulid(now - 252_000)}`, runway: `rnd_${ulid(now - 40_000)}`, stem: `rnd_${ulid(now - 900_000)}`, art: `rnd_${ulid(now - 1_800_000)}` };
  const stem = register({ name: "Harbor horn SFX stem.wav", media_type: "audio/wav", source: { kind: "provider", provider: "elevenlabs", external_id: "demo-harbor-horn" }, role: "working_asset", ...(master ? { parent_deliverable: master } : {}), render_job_id: ids.stem });
  const art = register({ name: "Harbor key art.png", media_type: "image/png", source: { kind: "provider", provider: "replicate", external_id: "demo-harbor-key-art" }, render_job_id: ids.art });
  const base = { project, thread, created_at: now, updated_at: now };
  const jobs = [
    {
      ...base,
      id: ids.art,
      provider: "replicate",
      operation: "text_to_image",
      model: "flux-1.1-pro",
      label: "Harbor key art",
      state: "succeeded",
      output_role: "final_deliverable",
      ...(art ? { deliverable_id: art } : {}),
      deliverable_name: "Harbor key art.png",
      media_type: "image/png",
      cost_estimate: { provider: "replicate", operation: "text_to_image", model: "flux-1.1-pro", batch_count: 1, usd_min: 0.04, usd_max: 0.04, currency: "USD", billing_unit: "credits", local_compute: false, requires_confirmation: false, confirmation_reasons: [], quote_source: "catalog_model", warnings: [], ask_figures: [] },
      actual_usd: 0.04,
      progress: { stage: "complete", percent: 100, elapsed_ms: 14_000 },
      created_at: now - 1_800_000,
      updated_at: now - 1_786_000,
      finished_at: now - 1_786_000,
    },
    {
      ...base,
      id: ids.stem,
      provider: "elevenlabs",
      operation: "sound_effects",
      model: "eleven_text_to_sound_v2",
      label: "Harbor horn SFX stem",
      state: "succeeded",
      output_role: "working_asset",
      ...(master ? { parent_deliverable: master } : {}),
      ...(stem ? { deliverable_id: stem } : {}),
      deliverable_name: "Harbor horn SFX stem.wav",
      media_type: "audio/wav",
      cost_estimate: { provider: "elevenlabs", operation: "sound_effects", batch_count: 1, duration_s: 6, character_count: 120, credits_est: 120, currency: "USD", billing_unit: "credits", local_compute: false, requires_confirmation: false, confirmation_reasons: [], quote_source: "catalog_model", warnings: [], ask_figures: [] },
      actual_credits: 120,
      progress: { stage: "complete", percent: 100, elapsed_ms: 9_000 },
      created_at: now - 900_000,
      updated_at: now - 891_000,
      finished_at: now - 891_000,
    },
    {
      ...base,
      id: ids.blender,
      provider: "blender",
      operation: "render",
      model: "Cycles",
      label: "Pier lookdev stills, 24 frames",
      state: "running",
      output_role: "working_asset",
      ...(master ? { parent_deliverable: master } : {}),
      media_type: "image/png",
      cost_estimate: { provider: "blender", operation: "render", model: "Cycles", batch_count: 1, frame_count: 24, duration_est_s: 112, currency: "USD", billing_unit: "local-gpu", local_compute: true, requires_confirmation: true, confirmation_reasons: ["frames"], quote_source: "local_estimate", warnings: [], ask_figures: [] },
      progress: { stage: "rendering", percent: 64, frame_current: 16, frame_total: 24, elapsed_ms: 72_000, eta_s: 40 },
      created_at: now - 252_000,
      updated_at: now - 2_000,
    },
    {
      ...base,
      id: ids.runway,
      provider: "runway",
      operation: "image_to_video",
      model: "gen4_turbo",
      label: "Harbor teaser, 3 clips",
      state: "awaiting_approval",
      output_role: "final_deliverable",
      media_type: "video/mp4",
      cost_estimate: {
        provider: "runway",
        operation: "image_to_video",
        model: "gen4_turbo",
        batch_count: 3,
        duration_s: 10,
        credits_est: 150,
        usd_min: 1.5,
        usd_max: 1.5,
        currency: "USD",
        billing_unit: "credits",
        duration_est_s: 150,
        local_compute: false,
        requires_confirmation: true,
        confirmation_reasons: ["cost", "credits", "batch"],
        quote_source: "catalog_model",
        warnings: [],
        ask_figures: [],
      },
      created_at: now - 40_000,
      updated_at: now - 40_000,
    },
  ];
  for (const job of jobs) cmd("media_render.upsert", { job }, true);
  return { thread, master, stem, art, renders: jobs.map((j) => j.id) };
}
