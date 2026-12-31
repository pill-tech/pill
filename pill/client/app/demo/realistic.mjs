// The realistic workspace (`demo/run.mjs --realistic`): production density on top of the lean seed (and the rich one,
// when both are asked for), so layout checks and QA walk a workspace as full as a real one. Twelve and more projects
// with short, medium and long names; Home and project lists long enough to fold behind `All N`, with pinned,
// snoozed and settled threads; outcomes open and settled; nested wiki folders; asks and notices across projects;
// routines with runs; roles; threads queued on a model nothing serves; and, once the Studio server is paired, Git
// accounts of both sign-in kinds and three assistant channels with their contacts.
//
// Every name, address, number and token here is made up: people from a fixed list, `example.com` and `example.org`
// addresses, 555-01xx numbers (the range kept for fiction) and `demo-` tokens (test/realistic-seed.test.mjs holds that).
//
// `seedRealistic` runs once, when the folder is seeded; `seedRealisticPostNode` on every start, after the Studio
// server is paired. Both keep what is there (by name and title), so running either again adds nothing twice. Each
// returns what it made and every refusal of a command that should have gone through (`refused`), which the test
// holds at none. demo/run.mjs logs `realistic: settled` once every realistic thread it sent a first message has
// told its first turn (queued and settled threads aside): wait for it before looking, or rows still sit under
// Working and the folds are shorter than they will be.
//
// QA precondition for unread weight: a browser profile with no read marks takes everything older than its first
// page load as read (src/seen.ts). To see the realistic threads unread, above and behind each `All N` fold, set
// `localStorage['pill.seen.threads'] = '{"base":0,"at":{}}'` before the page loads (as test/mobile-composer.test.mjs
// does).

import { createHash } from "node:crypto";

const DAY = 86_400_000;

/** The people the realistic workspace talks about: none of them real. */
export const PEOPLE = ["Alex Rivera", "Maya Lin", "Devon Park", "Priya Nair", "Tariq Mansour", "Elena Novak", "Jonah Reyes", "Lena Fischer"];

/**
 * The projects it adds, beside the lean seed's and the rich seed's (no name shared with either). Three are dense
 * (`dense`): open and settled outcomes and discussions, pinned discussions, roles and a nested wiki. The rest are
 * light: a discussion or two and an outcome, so the rail and the sidebar have many projects to scroll.
 */
export const PROJECTS = [
  {
    name: "Billing Engine",
    glyph: "chart",
    dense: true,
    outcomes: ["Invoices render in every currency", "Usage metering is exact to the cent"],
    settledOutcomes: ["Tax rates moved to config", "Proration on plan changes"],
    discussions: [
      ["Invoice PDF layout", "The invoice PDF wraps long line items badly. Fix the layout and show me three samples."],
      ["Dunning emails", "Draft the three dunning emails for a failed card, plain and short."],
      ["Credit notes", "How should a credit note show on the next invoice?"],
      ["Metering drift", "Usage counts drift by a few events a day. Find where they go."],
      ["Currency rounding", "Check rounding for JPY and KWD invoices against the ledger."],
      ["Annual plan upgrade", "Walk me through what happens when a monthly customer moves to annual."],
      ["Invoice numbering", "Are invoice numbers still gapless after last week's retry change?"],
      ["Refund ledger entries", "Check that refunds write their ledger entries in the same transaction."],
      ["Seat-based pricing", "Sketch how seat-based pricing would fit the current plan catalog."],
    ],
    pinned: [
      ["Billing roadmap", "Keep a running list of what billing ships this quarter."],
      ["Pricing page sync", "Make sure the pricing page and the plan catalog never disagree."],
    ],
    settled: ["Old Stripe webhook cleanup", "Trial length experiment"],
    roles: ["Builder", "Reviewer", "QA"],
    wiki: [
      { slug: "architecture/overview", title: "Overview", summary: "How usage turns into an invoice", body: "## From event to invoice\n\n1. Each metered event lands in the usage stream.\n2. A nightly job rolls events up per customer and plan.\n3. The invoice job prices the rollup and writes the PDF.\n", pinned: true },
      { slug: "architecture/data-flow", title: "Data flow", summary: "Where usage events go and who reads them", body: "## Streams\n\n- `usage.raw` keeps every event for 30 days.\n- `usage.daily` keeps one row per customer per day.\n" },
      { slug: "runbooks/rollback", title: "Rollback", summary: "Rolling back a bad invoice run", body: "## Steps\n\n1. Pause the invoice job.\n2. Void the invoices it wrote in the last run.\n3. Start the previous version and run it again.\n", stale: "The void step moved into the admin page; these steps still say to use the script." },
    ],
  },
  {
    name: "Design System",
    glyph: "star",
    dense: true,
    outcomes: ["Every component has dark and light tokens", "Docs site lists every component"],
    settledOutcomes: ["Icon set redrawn on a 20 px grid"],
    discussions: [
      ["Button sizes", "We have five button sizes. Propose three and map the old ones."],
      ["Focus rings", "Audit focus rings on every interactive component."],
      ["Spacing scale", "Is the 4 px spacing scale still right for dense tables?"],
      ["Date picker", "Spec a date picker that works with a keyboard alone."],
      ["Token naming", "Rename the colour tokens so they say what they are for, not what they look like."],
      ["Tooltip delays", "Pick one tooltip delay and apply it everywhere."],
      ["Empty states", "Collect every empty state we ship and suggest a shared pattern."],
      ["Icon sizes", "Which icon sizes do the components actually use?"],
      ["Motion tokens", "Propose duration and easing tokens for the components that animate."],
    ],
    pinned: [
      ["Component inventory", "Keep the list of components, their owners and their status."],
      ["Contribution guide", "Draft how a team proposes a new component."],
    ],
    settled: ["Legacy grid removal", "Font licence check"],
    roles: ["Designer", "Reviewer"],
    wiki: [
      { slug: "product/roadmap", title: "Roadmap", summary: "What the design system ships next", body: "## Next\n\n- Date picker\n- Dense table variant\n- Motion tokens\n", pinned: true },
      { slug: "product/principles", title: "Principles", summary: "What every component holds to", body: "- Keyboard first.\n- One way to do each thing.\n- Tokens, never raw values.\n" },
    ],
  },
  {
    name: "Observability & Incident Response",
    glyph: "bolt",
    dense: true,
    outcomes: ["Every service has an SLO dashboard", "On-call pages under five a week"],
    settledOutcomes: ["Log retention cut to 30 days", "Trace sampling at the edge"],
    discussions: [
      ["Noisy disk alerts", "The disk alerts page twice a night for nothing. Tune them."],
      ["Incident template", "Write a short incident template people will actually fill in."],
      ["SLO for search", "Propose an SLO for search latency and how we would measure it."],
      ["Trace gaps", "Some requests lose their trace at the queue. Find where."],
      ["On-call handover", "Draft a handover note format for the weekly rotation."],
      ["Status page wording", "Rewrite the status page messages so customers understand them."],
      ["Error budget policy", "What happens when a team burns its error budget?"],
      ["Dashboard sprawl", "We have 140 dashboards. Which ones does anyone open?"],
      ["Runbook links in alerts", "Add a runbook link to every paging alert."],
    ],
    pinned: [
      ["Open incidents", "Track every open incident and its next step here."],
      ["Alert catalog", "List every alert, its owner and what it means."],
    ],
    settled: ["October outage review", "Pager rotation swap"],
    roles: ["Security", "QA"],
    wiki: [
      { slug: "runbooks/deploys", title: "Deploys", summary: "How a deploy goes out and how to stop one", body: "## A deploy\n\n1. Merge to main.\n2. The pipeline builds and runs smoke checks.\n3. Traffic moves 10%, 50%, 100%.\n" },
      { slug: "runbooks/incidents/first-hour", title: "First hour", summary: "What the first responder does", body: "1. Acknowledge the page.\n2. Open an incident thread.\n3. Post the first status update within 15 minutes.\n", pinned: true },
    ],
  },
  { name: "Ops", glyph: "gear", outcomes: ["Backups tested monthly"], discussions: [["Backup restore drill", "Restore last night's backup to a scratch box and time it."]] },
  { name: "API", glyph: "code", outcomes: ["v3 endpoints documented"], discussions: [["Pagination style", "Cursor or page numbers for the v3 list endpoints?"], ["Rate limit headers", "Which rate limit headers should v3 return?"]], queued: ["Load test the v3 gateway"] },
  { name: "Customer Onboarding & Compliance", glyph: "shield", outcomes: ["Identity checks under two minutes"], discussions: [["Document upload errors", "Why do some document uploads fail on mobile?"]] },
  { name: "Distributed Cache & Edge Routing", glyph: "arrows", outcomes: ["Cache hit rate above 95%"], discussions: [["Purge latency", "Purges take up to a minute to reach every edge. Why?"]], queued: ["Edge failover rehearsal"] },
  { name: "Data Platform", glyph: "box", outcomes: ["Warehouse loads finish by 06:00"], discussions: [["Late loads", "Last night's warehouse load finished at 07:40. What slowed it?"]], queued: ["Backfill last quarter's events"] },
  { name: "Growth Experiments", glyph: "leaf", outcomes: ["Two experiments live a month"], discussions: [["Onboarding checklist test", "Set up an experiment for the onboarding checklist."]] },
  { name: "Partner Integrations", glyph: "briefcase", outcomes: ["Three partners on the new API"], discussions: [["Partner sandbox", "What does a partner need to try the API in a sandbox?"]] },
];

/** Threads outside any project (Home): open ones, two pinned, one snoozed, three settled, two queued. */
export const HOME = {
  open: [
    ["Flat viewing questions", "List what to ask at Saturday's flat viewing."],
    ["Running plan", "Make me a 10-week plan for a half marathon."],
    ["Book club pick", "Suggest three short novels for the book club."],
    ["Laptop upgrade", "Is it worth upgrading my laptop this year?"],
    ["Recipe for Sunday", "A dinner for six that can be made ahead."],
    ["Insurance renewal", "Compare the two home insurance quotes I got."],
    ["Conference talk", "Outline a 20-minute talk on running small teams."],
    ["Garden layout", "Plan a small balcony garden that survives the summer."],
    ["Thank-you note", "Draft a thank-you note to Elena Novak for the intro."],
    ["Weekend trip ideas", "Three weekend trips within four hours by train."],
    ["Tax documents", "Which documents do I need for this year's return?"],
  ],
  pinned: [
    ["Personal goals", "Keep my goals for the quarter and check in every Monday."],
    ["Reading list", "Keep a reading list and what I thought of each."],
  ],
  snoozed: [["Gym membership", "Should I switch gyms when the contract ends?"]],
  settled: ["Moving checklist", "Concert tickets", "Old phone trade-in"],
  queued: ["Summarize the year in photos", "Plan next year's trips"],
};

/** Extra threads in Cobalt (the lean seed's first project): more open, two pinned, two settled. */
export const COBALT = {
  open: [
    ["Artifact retention", "How long should we keep build artifacts?"],
    ["Flaky login test", "The login test fails one run in twenty. Find out why."],
    ["Runner costs", "Break down last month's CI runner costs."],
  ],
  pinned: [
    ["Cobalt release train", "Track what goes into each Cobalt release."],
    ["Cobalt open questions", "Keep the open questions for the team here."],
  ],
  settled: ["Old dashboard sunset", "Q3 retro notes"],
};

/** Roles a dense project can have beside Hive and Workhorse. */
export const ROLES = {
  Builder: { text: "Writes the change and its tests, then hands it to review.", effort: "Medium" },
  Reviewer: { text: "Reads every change before it merges and lists what blocks it in one pass.", effort: "High" },
  QA: { text: "Runs the change end to end on staging and files what breaks.", effort: "Medium" },
  Designer: { text: "Shapes the screens and checks them against the design system.", effort: "Medium" },
  Security: { text: "Checks each change for leaked secrets and unchecked input.", effort: "High" },
};

/** Routines: on, and the first two run once so their history has rows. */
export const ROUTINES = [
  { project: null, name: "Weekly planning nudge", text: "List what is due this week across every project.", every: 7 * DAY, runNow: true },
  { project: "Observability & Incident Response", name: "Alert noise report", text: "Count the pages from the last day and flag the noisy alerts.", every: DAY, runNow: true },
  { project: "Billing Engine", name: "Invoice run check", text: "Check last night's invoice run for errors.", every: DAY },
  { project: "Ops", name: "Backup freshness", text: "Say whether every backup ran in the last day.", every: DAY },
];

/**
 * Notices: project ones and Home ones, each posted from a realistic thread's seat (`thread`, by title): the Inbox
 * lists a notice from a thread or a routine, never one the member posted. The hub keeps each under its poster's name
 * (`@thread:<id>/<key>`) and drops a repeat by the same poster.
 */
export const NOTICES = [
  { project: "Billing Engine", thread: "Billing roadmap", text: "Invoice run finished with no errors", key: "realistic-billing-run" },
  { project: "Design System", thread: "Date picker", text: "Date picker spec is ready for review", key: "realistic-ds-datepicker" },
  { project: "Observability & Incident Response", thread: "SLO for search", text: "Error budget for search is at 40%", key: "realistic-obs-budget" },
  { project: null, thread: "Flat viewing questions", text: "Flat viewing moved to 11:00", key: "realistic-home-viewing" },
  { project: null, thread: "Insurance renewal", text: "Insurance quotes compared", key: "realistic-home-insurance" },
];

/** Whether a notice row is one of NOTICES' `key`: kept as given, or under its poster's name (`@thread:<id>/<key>`). */
export const noticeKeyIs = (row, key) => row?.key === key || String(row?.key ?? "").endsWith(`/${key}`);

/** How far ahead the snoozed Home thread is snoozed: a reused folder keeps its Snoozed fold (renewed on every start). */
export const SNOOZE_MS = 365 * DAY;

/** An extra provider account beside the lean seed's, serving a model of its own. */
export const ACCOUNTS = [{ name: "Mistral", kind: "key", format: "openai", address: "https://api.mistral.example/v1", credential: "demo-mistral", models: { "Mistral Large 3": "" } }];

/**
 * The secret the self-hosted forge's account names: a Git secret's name starts `git:` (the hub refuses others). No
 * value is kept under it, so the hub's check of the account fails at once, on the hub, with the same reason every
 * run: no lookup of git.example.com and no request to it.
 */
export const GIT_TOKEN_SECRET = "git:demo-forge-token";

/** The Git accounts: GitHub through the `gh` CLI on the Studio server, and a self-hosted Forgejo by token. */
export const GIT_ACCOUNTS = [
  { forge: "github", login: "dev-sam", cli: "gh" },
  { forge: "forgejo", host: "git.example.com", base_url: "https://git.example.com", login: "ops-bot", secret: GIT_TOKEN_SECRET },
];

/**
 * The assistant channels beside the lean seed's iMessage: each a copy of the plugin fixture (demo/run.mjs builds it,
 * no network, no --plugins), with its writing style, the member's own handle on it, and contacts.
 */
export const CHANNELS = [
  {
    id: "dev.example.demo.telegram",
    name: "Telegram",
    kind: "username",
    style: "casual",
    owner: "@sam_example",
    contacts: [["Maya Lin", "@maya_lin"], ["Devon Park", "@devon_park"]],
  },
  {
    id: "dev.example.demo.whatsapp",
    name: "WhatsApp",
    kind: "phone",
    style: "texting",
    owner: "+1 415 555 0199",
    contacts: [["Priya Nair", "+1 415 555 0151"], ["Tariq Mansour", "+1 415 555 0152"]],
  },
];

/** The asks the realistic workspace raises: by the title of the thread they come from. */
export const ASKS = [
  ["Invoice PDF layout", { title: "Ship the new invoice layout?", parts: [{ kind: "approve", action: "Ship the new layout", does: "Renders every invoice from tomorrow with the new layout", where: "Invoice job in production", undo: "Switch back to the old template" }] }],
  ["Button sizes", { title: "Which button sizes do we keep?", parts: [{ kind: "choice", question: "Which three sizes do we keep?", options: [{ id: "sml", label: "Small, medium, large", consequence: "Two old sizes map to medium" }, { id: "ml", label: "Medium and large only", consequence: "Dense tables lose their small buttons" }], recommended: "sml" }] }],
  ["Noisy disk alerts", { title: "Who reviews the alert changes?", parts: [{ kind: "pick", question: "Who reviews the alert changes?", from: ["Alex Rivera", "Maya Lin", "Devon Park"] }] }],
  ["Status page wording", { title: "Pay for the status page upgrade?", parts: [{ kind: "spend", vendor: "Status Example Inc.", item: "Status page, team plan, 12 months", amount: 29_000, currency: "USD", how_often: "once" }] }],
  ["Pagination style", { title: "Anything else for v3 lists?", parts: [{ kind: "text", question: "Anything else the v3 list endpoints must support?" }] }],
  ["Running plan", { title: "How many runs a week?", parts: [{ kind: "choice", question: "How many runs a week?", options: [{ id: "3", label: "Three", consequence: "Easier to keep up; slower progress" }, { id: "4", label: "Four", consequence: "Faster progress; one more early morning" }], recommended: "3" }] }],
];

/**
 * Secret asks (Secret ask T5), by the title of the thread they come from: a new name with where to get one, a key of
 * several lines, one answered (its value kept by the hub, which makes a saved name), then one asking for that saved
 * name. The value kept is made up and put together here, so no file holds a string a scanner would match.
 */
export const SECRET_ASKS = [
  ["Invoice PDF layout", { title: "Add the Stripe test key", parts: [{ id: "s", kind: "secret", name: "stripe-test-key", what: "The Stripe test-mode secret key the invoice job charges test cards with", service: "Stripe", setup_url: "https://payments.example.com/test/apikeys", env: "STRIPE_SECRET_KEY" }] }],
  ["Noisy disk alerts", { title: "Add the alert host's deploy key", parts: [{ id: "s", kind: "secret", name: "deploy-key-alerts", what: "The SSH deploy key for the alert host: a key file of several lines", service: "Alert host" }] }],
  ["Pagination style", { title: "Add the example API token", answer: true, parts: [{ id: "s", kind: "secret", name: "demo-api-token", what: "The token the v3 list endpoints are tested against", service: "Example API" }] }],
  ["Button sizes", { title: "Which token for the design system?", parts: [{ id: "s", kind: "secret", name: "demo-api-token", what: "The token the design system's package publishes with", service: "Example API" }] }],
];
/** The made-up value the answered secret ask keeps. */
const DEMO_SECRET = ["demo", "value", "not", "a", "real", "secret"].join("-");

/** The model nothing serves, so a thread on it waits in the queue. */
export const UNSERVED = "Opus 5.5";

/**
 * The realistic workspace. `cmd(name, args, quiet, as)`, `made(out)` and `rows(kind)` are the seed's own; `owner` the
 * member's id; `place` the place threads run on. Keeps what is there. Returns, beside what it made, `settleWait`: the
 * threads it sent a first message that runs (queued and settled ones aside), which demo/run.mjs waits on.
 */
export function seedRealistic({ cmd, made, rows, owner = null, place = null }) {
  const refused = [];
  /** A command that should go through, as the member or (`as`, a thread's id) from that thread's seat. */
  const must = (name, args, as = null) => {
    const out = cmd(name, args, true, as);
    if (!out || out.ok === false) refused.push({ name, why: String(out?.error ?? JSON.stringify(out?.result ?? out ?? "no answer")).slice(0, 300) });
    return out;
  };
  // Each kind's rows read once, and what is made here added to them as it is made: no `pill-hub get rows` per item.
  const seen = new Map();
  const snap = (kind) => {
    if (!seen.has(kind)) seen.set(kind, rows(kind));
    return seen.get(kind);
  };
  const now = Date.now();
  const out = { projects: {}, threads: {}, made: { projects: 0, threads: 0 }, settleWait: [] };
  const at = place ? { place } : {};

  // Room on this Mac for the realistic threads' first turns at once (the rich seed's 96 is kept, never lowered).
  if (place) {
    const here = snap("place").find((p) => p.id === place);
    if (here && Number(here.at_once ?? 0) < 48) must("place.update", { place, at_once: 48 });
  }

  // An extra provider, serving a model of its own.
  for (const a of ACCOUNTS) if (!snap("account").some((r) => r.name === a.name)) must("account.add", a);

  const projectNamed = (name) => snap("project").find((p) => p.name === name)?.id ?? null;
  /** A thread, by its project (null: Home) and title: the one there, or a new one; `fresh` when made now. */
  const thread = (project, title, extra = {}) => {
    const had = snap("thread").find((t) => (t.project ?? null) === project && t.title === title && !t.parent);
    if (had) return { id: had.id, fresh: false };
    const id = made(must("thread.create", { ...(project ? { project } : {}), title, harness: "claude-code", ...at, ...extra }));
    if (id) {
      out.made.threads++;
      snap("thread").push({ id, project, title });
    }
    return { id, fresh: !!id };
  };
  /** An open discussion with its first message; one that runs is waited on until its first turn is told. */
  const talk = (project, title, first, extra = {}) => {
    const t = thread(project, title, extra);
    if (t.fresh) must("thread.send", { thread: t.id, text: first });
    if (t.id) {
      out.threads[title] = t.id;
      if (!extra.model) out.settleWait.push(t.id);
    }
    return t;
  };
  const pinned = (project, title, first) => {
    const t = talk(project, title, first);
    if (t.fresh) must("thread.pin", { thread: t.id, on: true });
    return t;
  };
  /** A settled thread: archived with no turn open. */
  const settled = (project, title) => {
    const t = thread(project, title);
    if (t.fresh) must("thread.archive", { thread: t.id });
    if (t.id) out.threads[title] = t.id;
    return t;
  };
  /** A thread on the model nothing serves: queued. */
  const queued = (project, title) => talk(project, title, `${title}.`, { model: UNSERVED });
  const outcome = (project, title, close = false) => {
    const had = snap("outcome").find((o) => o.project === project && o.title === title && !o.parent);
    if (had) return had.id;
    const id = made(must("outcome.create", { project, title }));
    if (id) snap("outcome").push({ id, project, title });
    if (id && close) must("outcome.close", { outcome: id });
    return id;
  };

  // ------------------------------------------------------------------ projects
  for (const p of PROJECTS) {
    let project = projectNamed(p.name);
    if (!project) {
      project = made(must("project.create", { name: p.name }));
      if (!project) continue;
      out.made.projects++;
      snap("project").push({ id: project, name: p.name });
      if (p.glyph) must("project.set_icon", { project, icon: { kind: "glyph", glyph: p.glyph } });
    }
    out.projects[p.name] = project;
    for (const title of p.outcomes ?? []) outcome(project, title);
    for (const title of p.settledOutcomes ?? []) outcome(project, title, true);
    for (const [title, first] of p.discussions ?? []) talk(project, title, first);
    for (const [title, first] of p.pinned ?? []) pinned(project, title, first);
    for (const title of p.settled ?? []) settled(project, title);
    for (const title of p.queued ?? []) queued(project, title);
    for (const name of p.roles ?? []) {
      if (snap("role").some((r) => r.scope?.kind === "project" && r.scope.project === project && r.name === name)) continue;
      if (made(must("role.create", { scope: { kind: "project", project }, name, text: ROLES[name].text, model: "Sonnet 5.5", harness: "claude-code", effort: ROLES[name].effort })))
        snap("role").push({ scope: { kind: "project", project }, name });
    }
    for (const page of p.wiki ?? []) {
      if (snap("wiki_page").some((w) => w.project === project && w.slug === page.slug)) continue;
      const wrote = must("wiki.write", { project, slug: page.slug, title: page.title, summary: page.summary, body: page.body, expected_version: 0, change_summary: "New doc" });
      if (wrote?.ok === false) continue;
      snap("wiki_page").push({ project, slug: page.slug });
      if (page.stale) must("wiki.flag_stale", { project, slug: page.slug, reason: page.stale });
      if (page.pinned) must("wiki.pin", { project, slug: page.slug, pinned: true });
    }
  }

  // ------------------------------------------------------------------ Cobalt
  const cobalt = projectNamed("Cobalt");
  if (cobalt) {
    out.projects.Cobalt = cobalt;
    for (const [title, first] of COBALT.open) talk(cobalt, title, first);
    for (const [title, first] of COBALT.pinned) pinned(cobalt, title, first);
    for (const title of COBALT.settled) settled(cobalt, title);
  }

  // ------------------------------------------------------------------ Home
  for (const [title, first] of HOME.open) talk(null, title, first);
  for (const [title, first] of HOME.pinned) pinned(null, title, first);
  for (const [title, first] of HOME.snoozed) {
    const t = talk(null, title, first);
    if (t.fresh) must("thread.snooze", { thread: t.id, until: now + SNOOZE_MS });
  }
  for (const title of HOME.settled) settled(null, title);
  for (const title of HOME.queued) queued(null, title);

  // ------------------------------------------------------------------ asks and notices
  const raised = new Set(snap("ask").map((a) => a.title));
  for (const [title, spec] of ASKS) {
    const id = out.threads[title];
    if (!id || raised.has(spec.title)) continue;
    must("ask.raise", { thread: id, ...spec });
  }
  // Secret asks, in order: the answered one keeps its value first, so the last finds its name saved already.
  for (const [title, spec] of SECRET_ASKS) {
    const id = out.threads[title];
    if (!id || raised.has(spec.title)) continue;
    const { answer, ...ask } = spec;
    must("ask.raise", { thread: id, ...ask });
    if (!answer) continue;
    const row = rows("ask").find((a) => a.title === spec.title && a.state === "open");
    if (row) must("ask.answer", { ask: row.id, part: "s", value: { kind: "given", secret: DEMO_SECRET }, through: "web" });
    else refused.push({ name: "ask.answer", why: `${spec.title}: not raised` });
  }
  for (const n of NOTICES) {
    const project = n.project ? (out.projects[n.project] ?? projectNamed(n.project)) : null;
    const from = out.threads[n.thread];
    if ((n.project && !project) || !from) {
      refused.push({ name: "notice.post", why: `${n.key}: no ${n.project ? `project ${n.project} or ` : ""}thread ${n.thread}` });
      continue;
    }
    if (snap("notice").some((r) => noticeKeyIs(r, n.key))) continue;
    // From the thread's seat, so the Inbox lists it (a notice the member posted is not listed).
    must("notice.post", { ...(project ? { project } : {}), thread: from, text: n.text, key: n.key }, from);
  }

  // ------------------------------------------------------------------ routines
  for (const r of ROUTINES) {
    const project = r.project ? (out.projects[r.project] ?? projectNamed(r.project)) : null;
    if (r.project && !project) continue;
    const scope = project ? { kind: "project", project } : { kind: "workspace" };
    if (snap("routine").some((x) => x.name === r.name)) continue;
    const id = made(must("routine.create", { scope, name: r.name, when: { kind: "every", interval: r.every }, does: { kind: "turn", text: r.text, to: { kind: "same_thread" } }, settings: { ends: { kind: "never" } } })) ?? rows("routine").find((x) => x.name === r.name)?.id;
    if (!id) continue;
    const row = rows("routine").find((x) => x.id === id);
    if (row && row.state !== "on") must("routine.turn_on", { routine: id });
    if (r.runNow) must("routine.run_now", { routine: id });
  }

  // ------------------------------------------------------------------ Views and pinned Deliverables (Sidebar Pages S4)
  // Seven rows in Cobalt, all on its sidebar, and four on Home. Kept apart from `refused`: a View's
  // publish is smoke checked, and a hub that cannot even run the static check says so here without failing the seed.
  out.views = seedRealisticViews({ cmd, rows, project: cobalt });

  // Hive on Sonnet 5.5 in the new projects too, as in the lean seed's.
  for (const role of rows("role").filter((r) => r.name === "hive" && Object.values(out.projects).includes(r.scope?.project)))
    if (role.model !== "Sonnet 5.5") must("role.update", { role: role.id, model: "Sonnet 5.5", harness: "claude-code", effort: "Medium" });

  return { ...out, owner, refused };
}

/** A View's page as the kit takes it: tokens only, no h1, no address outside, `pill.ready()` once drawn. */
export function viewPage(title, lines) {
  const items = lines.map(([k, v]) => `<li class="u-row"><span class="u-main">${k}</span><span class="u-num">${v}</span></li>`).join("");
  return `<main class="u-page"><ul class="u-list">${items}</ul></main><script>pill.ready();</script>`;
}

/** Views on Cobalt's sidebar (six, and a pinned Deliverable) and on Home's, each `[slug, title, icon, lines]`. */
export const VIEWS = {
  cobalt: [
    ["release-board", "Release board", "kanban", [["Ready", "4"], ["In review", "2"], ["Blocked", "1"]]],
    ["open-bugs", "Open bugs", "bug", [["P1", "1"], ["P2", "6"], ["P3", "14"]]],
    ["build-times", "Build times", "bar-chart", [["Mean", "7 min"], ["P95", "12 min"]]],
    ["pull-requests", "Pull requests", "git-pull-request", [["Open", "9"], ["Merged today", "3"]]],
    ["on-call", "On-call", "users", [["This week", "Devon Park"], ["Next week", "Priya Nair"]]],
    ["deploy-log", "Deploy log", "terminal", [["Gateway", "Tue 09:14"], ["Hub", "Thu 16:02"]]],
  ],
  home: [
    ["habits", "Habits", "check-square", [["Walk", "5 of 7"], ["Read", "3 of 7"]]],
    ["cash-flow", "Cash flow", "wallet", [["In", "12,400"], ["Out", "9,860"]]],
    ["workouts", "Workouts", "activity", [["Monday", "Run 5 km"], ["Friday", "Swim"]]],
  ],
  /** A Deliverable kept by the hub, pinned on each sidebar: `[slug, title, file name, text]`. */
  pins: {
    cobalt: ["launch-plan", "Launch plan", "Launch plan.md", "# Launch plan\n\n- Beta on the 3rd\n- Launch on the 17th\n"],
    home: ["reading-list", "Reading list", "Reading list.md", "# Reading list\n\n1. Field notes on pricing\n2. The onboarding study\n"],
  },
};

/**
 * The realistic Views: Cobalt's six and a pinned Deliverable (seven rows, all drawn), Home's
 * three and a pinned Deliverable. Keeps what is there, by slug. Returns what it made and what the hub refused.
 */
export function seedRealisticViews({ cmd, rows, project }) {
  const refused = [];
  const out = { made: 0, pins: 0, refused };
  const must = (name, args) => {
    const got = cmd(name, args, true);
    if (!got || got.ok === false) refused.push({ name, why: String(got?.error ?? JSON.stringify(got?.result ?? got ?? "no answer")).slice(0, 300) });
    return got;
  };
  const idIn = (v, prefix) => (JSON.stringify(v ?? null).match(new RegExp(`"(${prefix}_[0-9A-HJKMNP-TV-Z]{26})"`)) ?? [])[1] ?? null;
  const had = rows("sidebar_page");
  const there = (scope, slug) => had.some((v) => (v.project ?? null) === (scope ?? null) && v.slug === slug);
  const sides = [
    [project, VIEWS.cobalt, VIEWS.pins.cobalt],
    [null, VIEWS.home, VIEWS.pins.home],
  ];
  for (const [scope, views, pin] of sides) {
    // Cobalt's only once it is there (a null project is Home's).
    if (views === VIEWS.cobalt && !scope) continue;
    const where = scope ? { project: scope } : { home: true };
    for (const [slug, title, icon, lines] of views) {
      if (there(scope, slug)) continue;
      const got = must("sidebar_page.upsert", { ...where, slug, title, icon, html: viewPage(title, lines) });
      if (got?.ok !== false) out.made++;
    }
    const [slug, title, name, text] = pin;
    if (there(scope, slug)) continue;
    const bytes = Buffer.from(text, "utf8");
    const att = idIn(must("attachment.upload", { name, mime: "text/markdown", data: bytes.toString("base64") }), "att");
    if (!att) continue;
    const deliverable = idIn(must("deliverable.register", { ...(scope ? { project: scope } : {}), name, media_type: "text/markdown", source: { kind: "artifact", attachment: att } }), "del");
    if (!deliverable) continue;
    must("deliverable.commit_revision", { deliverable, content_ref: { kind: "attachment", attachment: att }, sha256: createHash("sha256").update(bytes).digest("hex"), byte_size: bytes.length, summary: "First cut" });
    const got = must("sidebar_page.upsert", { deliverable, ...where, slug, title });
    if (got?.ok !== false) out.pins++;
  }
  return out;
}

/**
 * What needs the Studio server paired first (`nodeId`): the Git accounts (a CLI sign-in names its node) and the
 * channels beside iMessage (`channels`: each of CHANNELS with the `install` and `secrets` demo/run.mjs built for its
 * plugin). Keeps what is there, so it runs on every start.
 */
export function seedRealisticPostNode({ cmd, rows, nodeId, channels = [] }) {
  const refused = [];
  const must = (name, args) => {
    const out = cmd(name, args, true);
    if (!out || out.ok === false) refused.push({ name, why: String(out?.error ?? JSON.stringify(out?.result ?? out ?? "no answer")).slice(0, 300) });
    return out;
  };
  const out = { git_accounts: 0, channels: 0, contacts: 0, snoozed_again: 0 };

  // ------------------------------------------------------------------ the snooze
  // Snoozed far ahead at seed time; one a reused folder has outlived is snoozed again, so the Snoozed fold stays.
  const snoozed = new Set(HOME.snoozed.map(([title]) => title));
  for (const t of rows("thread")) {
    if (t.project || t.parent || !snoozed.has(t.title) || t.state === "archived") continue;
    if (Number(t.snoozed_until ?? 0) > Date.now()) continue;
    must("thread.snooze", { thread: t.id, until: Date.now() + SNOOZE_MS });
    out.snoozed_again++;
  }

  // ------------------------------------------------------------------ Git accounts
  for (const g of GIT_ACCOUNTS) {
    const host = g.host ?? (g.forge === "github" ? "github.com" : "");
    if (rows("git_account").some((r) => r.host === host && r.login.toLowerCase() === g.login.toLowerCase())) continue;
    if (g.cli && !nodeId) {
      refused.push({ name: "git_account.add", why: `${g.login}: no node to sign in on` });
      continue;
    }
    const sign_in = g.cli ? { kind: "cli", node: nodeId, program: g.cli } : { kind: "app", secret_ref: g.secret, how: "token" };
    const got = must("git_account.add", { forge: g.forge, ...(g.host ? { host: g.host } : {}), ...(g.base_url ? { base_url: g.base_url } : {}), login: g.login, sign_in });
    if (got?.ok !== false) out.git_accounts++;
  }

  // ------------------------------------------------------------------ channels
  for (const c of channels) {
    if (!rows("plugin").some((p) => p.id === c.id)) {
      if (!c.install) {
        refused.push({ name: "plugin.install", why: `${c.name}: no package built` });
        continue;
      }
      must("plugin.install", c.install);
    }
    if (!rows("channel").some((r) => r.name === c.name)) {
      const added = must("channel.add", { name: c.name, plugin: c.id, secrets: c.secrets });
      if (added?.ok === false) continue;
      out.channels++;
      must("channel.style_set", { channel: c.name, style: { preset: c.style } });
    }
    must("assistant.contact.add_owner_line", { line: c.name, handle: c.owner });
    for (const [name, address] of c.contacts) {
      if (rows("contact").some((r) => r.name === name)) continue;
      const got = must("contact.add", { name, addresses: [{ channel: c.name, address, kind: c.kind }] });
      if (got?.ok !== false) out.contacts++;
    }
  }
  return { ...out, refused };
}
